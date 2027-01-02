//! The sun's shadows of the enhanced look, ported from OpenMTM2 `src/render/sun-shadows.js` (`SunShadows`,
//! `enableSunShadows`) with the rules of `src/game/shadow-cache.js`. OpenMTM2 draws them whenever the look is
//! "enhanced" (`race.js`: `if (look === "enhanced") enableSunShadows(...)`), the default, at every graphics preset, Off
//! included. "Natural light" draws them in closer (`SHADOW_CASCADE_ENDS_FT` out to `SHADOW_FAR_FT`, `Cascades::natural`)
//! and lets the ground cast, from behind, in every copy of the world (`SLOT_GROUND`); without it the kept copies hold the
//! placed objects and the ground boxes alone.
//!
//! - Four cascades of 2048 texels, cut from the view at 500, 1700 and 4200 ft (squeezed evenly when the view is
//!   shorter) out to 10240 ft at most (CSM's "custom" split). A fragment reads the cascade whose band of view depth it
//!   lies in; past the last there is no shadow.
//! - Each cascade covers the circle that holds its slice of the view however the camera turns, 12 percent wider
//!   (`SLACK`), snapped to whole texels across the light's way, and is fitted again only once the camera has moved that
//!   far (`_fit`).
//! - What never moves (the placed objects, the ground boxes) is drawn into a kept copy of each cascade; a redraw puts
//!   back only the patches the trucks and the loose objects covered last time and draws them over it (`_drawCascade`,
//!   `_overlay`). While something moves, the near cascade redraws every frame and each further one half as often; once
//!   it stops each gets its turn to draw it stopped (`invalidateIfMoved`). At most one kept copy is drawn afresh a frame,
//!   the nearest first, but a cascade never drawn never waits.
//! - A camera-facing object casts held square to the sun (`facingDepthMaterial`); cut-outs cast their cut-out shape.
//! - The lit materials read cascade 0 as three.js's soft shadow in four compared reads (`softShadowReads`), the others
//!   in one bilinear compared read (`COMPARED_PARS`).
//!
//! Departures. WebGPU copies a depth texture only whole, so a map's patches are put back by a draw that writes the kept
//! depths (`RESTORE`), not by a blit. An object the simulation moves stays in the kept copy's instanced draw, left out
//! of it by a flag on its instance once it has moved (OpenMTM2 takes it out into a mesh of its own): the same casters
//! either way. Only the copy of the world the camera is over casts, as in OpenMTM2 (`centreCopies` keeps the original
//! there).

use glam::{Mat4, Vec3, Vec3Swizzles};

pub const CASCADES: usize = 4;
pub const MAP_SIZE: u32 = 2048;
/// Where the first three cascades end, feet from the eye; the last runs on to `MAX_FAR_FT` (`CASCADE_ENDS`).
const CASCADE_ENDS_FT: [f32; 3] = [500.0, 1700.0, 4200.0];
/// The cascades' reach without Natural light (`maxFar: 10240`).
const MAX_FAR_FT: f32 = 10240.0;
/// How much further than its slice each cascade reaches, as a fraction: the camera's free travel.
const SLACK: f32 = 0.12;
/// A moving caster is drawn into a cascade whose depth band lies within this many of its radii of it.
const CASTER_BAND_MARGIN: f32 = 3.0;
/// Depth room behind a cascade's circle toward the sun, feet, for tall casters.
const DEPTH_MARGIN_FT: f32 = 2500.0;
const LIGHT_NEAR_FT: f32 = 1.0;
/// Normal offset per cascade, as a fraction of that cascade's texel.
const NORMAL_BIAS_PER_TEXEL: f32 = 0.5;
const DEPTH_BIAS: f32 = -0.00002;
/// Depth offset per cascade, feet per foot of that cascade's texel.
const DEPTH_BIAS_PER_TEXEL: f32 = 1.5;
/// Kept copies drawn afresh in one frame (`REBUILDS_PER_FRAME`).
const REBUILDS_PER_FRAME: usize = 1;
/// A change this many of a cascade's texels across, or less, does not redraw that cascade's copy (`SHOWS_TEXELS`).
const SHOWS_TEXELS: f32 = 1.5;
/// Past this share of the map, what moved is put back all at once rather than in patches (`PATCH_SHARE`).
const PATCH_SHARE: f32 = 0.25;
/// The changes to what never moves that are kept (track-scene.js `SHADOW_CHANGES_KEPT`).
const CHANGES_KEPT: usize = 64;
/// How far a caster has to move, feet (or turn, as a matrix entry), to be drawn again (`MOTION_EPSILON`).
pub const MOTION_EPSILON: f32 = 1e-3;

/// Where each cascade ends, a share of `far` (CSM's custom split: fixed distances, squeezed evenly when the view is
/// shorter than they are).
pub fn breaks(far: f32) -> [f32; CASCADES] {
    breaks_at(&CASCADE_ENDS_FT, far)
}

fn breaks_at(ends: &[f32; 3], far: f32) -> [f32; CASCADES] {
    let mut b = [1.0; CASCADES];
    for (i, end) in ends.iter().enumerate() {
        b[i] = (end / far).min((i + 1) as f32 / CASCADES as f32);
    }
    b
}

/// The light's own frame: x and y across its way, z back toward the sun (three.js `Matrix4.lookAt(0, direction, up)`).
fn light_basis(direction: Vec3) -> (Vec3, Vec3, Vec3) {
    let mut z = -direction.normalize_or(Vec3::NEG_Y);
    let up = Vec3::Y;
    let mut x = up.cross(z);
    if x.length_squared() < 1e-12 {
        z.z += 1e-4;
        z = z.normalize();
        x = up.cross(z);
    }
    let x = x.normalize();
    (x, z.cross(x), z)
}

/// A right-handed orthographic projection of the square `±half` across, depth 0 at `near` and 1 at `far` (wgpu's).
fn orthographic(half: f32, near: f32, far: f32) -> Mat4 {
    Mat4::from_cols(
        glam::Vec4::new(1.0 / half, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 1.0 / half, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, 1.0 / (near - far), 0.0),
        glam::Vec4::new(0.0, 0.0, near / (near - far), 1.0),
    )
}

/// One cascade's fit: its circle and the light's matrix over it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// The camera where the fit was made, scene feet.
    pub center: Vec3,
    pub radius: f32,
    /// The circle's middle across the light's way.
    pub lx: f32,
    pub ly: f32,
    pub view_proj: Mat4,
    pub normal_bias: f32,
    pub depth_bias: f32,
}

impl Fit {
    /// How far the eye may go before the cascade is fitted again (`Cascades::update`), feet.
    pub fn margin(&self) -> f32 {
        self.radius * SLACK / (1.0 + SLACK)
    }
}

/// Points a cascade's light at a circle of `radius` round `eye`, snapped to texels across the light's way (`_fit`).
pub fn fit(direction: Vec3, eye: Vec3, radius: f32) -> Fit {
    let (x, y, z) = light_basis(direction);
    let texel = 2.0 * radius / MAP_SIZE as f32;
    let lx = (eye.dot(x) / texel).round() * texel;
    let ly = (eye.dot(y) / texel).round() * texel;
    let center = x * lx + y * ly + z * eye.dot(z);
    let far = 2.0 * radius + 2.0 * DEPTH_MARGIN_FT;
    let position = center - direction.normalize_or(Vec3::NEG_Y) * (radius + DEPTH_MARGIN_FT);
    let view = crate::renderer::look_to_rh(position, -z, Vec3::Y);
    let proj = orthographic(radius, LIGHT_NEAR_FT, far);
    Fit {
        center: eye,
        radius,
        lx,
        ly,
        view_proj: proj * view,
        normal_bias: texel * NORMAL_BIAS_PER_TEXEL,
        // In the light's depth range: the texel's feet over the range's.
        depth_bias: DEPTH_BIAS.min(-(texel * DEPTH_BIAS_PER_TEXEL) / (far - LIGHT_NEAR_FT)),
    }
}

/// The square of the map, texels `[x0, y0, x1, y1]`, that a sphere centred at `(u, v)` (0 to 1, v down the map) and
/// `radius_share` of the map wide is drawn within, two texels to spare, cut to the map (`shadowPatch`).
pub fn shadow_patch(u: f32, v: f32, radius_share: f32) -> Option<[u32; 4]> {
    let size = MAP_SIZE as f32;
    let r = radius_share * size + 2.0;
    let (cx, cy) = (u * size, v * size);
    let x0 = (cx - r).floor().max(0.0);
    let y0 = (cy - r).floor().max(0.0);
    let x1 = (cx + r).ceil().min(size);
    let y1 = (cy + r).ceil().min(size);
    (x1 > x0 && y1 > y0).then_some([x0 as u32, y0 as u32, x1 as u32, y1 as u32])
}

/// The patches to put back before the next redraw, or None (the whole map) past `PATCH_SHARE` of it (`patchesToRestore`).
pub fn patches_to_restore(patches: Vec<[u32; 4]>) -> Option<Vec<[u32; 4]>> {
    let area: u64 = patches.iter().map(|p| (p[2] - p[0]) as u64 * (p[3] - p[1]) as u64).sum();
    (area as f32 <= PATCH_SHARE * (MAP_SIZE * MAP_SIZE) as f32).then_some(patches)
}

/// Something that moves and casts this frame: a truck or a loose object, its bounding sphere in the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caster {
    pub center: Vec3,
    pub radius: f32,
}

/// One cascade's state.
#[derive(Debug, Clone, Default)]
pub struct Cascade {
    pub fit: Option<Fit>,
    /// Its kept copy has been drawn.
    pub built: bool,
    /// The change to what never moves its kept copy was drawn with.
    pub serial: u64,
    /// What moves, as last drawn over the kept copy: patches, or None for the whole map.
    pub drawn: Option<Vec<[u32; 4]>>,
    // Caster indices in the last dynamic overlay, in draw order.
    members: Vec<usize>,
}

/// What a cascade does this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Plan {
    /// Scheduled draw before checking camera-dependent caster membership.
    pub draw: bool,
    /// Its kept copy is drawn afresh first.
    pub rebuild: bool,
}

/// The cascades' bookkeeping (`SunShadows.update`, `invalidateIfMoved`, `changeReaches`), apart from the GPU.
#[derive(Debug, Clone)]
pub struct Cascades {
    pub cascades: [Cascade; CASCADES],
    frame: u64,
    dynamic: bool,
    settle: u32,
    serial: u64,
    /// The changes to what never moves, oldest first: the serial, and the spheres `[x, y, z, r]` it touched as they
    /// stood and stand (scene feet, the world's first copy), or None where it may be anywhere.
    changes: Vec<(u64, Option<Vec<[f32; 4]>>)>,
    pub world_ft: f32,
    /// Where the first three cascades end and how far the last reaches (`cascadeEnds`, `maxFar`).
    ends: [f32; 3],
    max_far: f32,
    /// The way the sunlight travels as the cascades were fitted to it (`lightDirection`).
    direction: Option<Vec3>,
}

impl Default for Cascades {
    fn default() -> Self {
        Cascades::new(8192.0)
    }
}

impl Cascades {
    pub fn new(world_ft: f32) -> Cascades {
        Cascades {
            cascades: Default::default(),
            frame: 0,
            dynamic: false,
            settle: 0,
            serial: 0,
            changes: Vec::new(),
            world_ft,
            ends: CASCADE_ENDS_FT,
            max_far: MAX_FAR_FT,
            direction: None,
        }
    }

    /// Drawn in closer, for Natural light (`enableSunShadows` `natural`: `SHADOW_CASCADE_ENDS_FT`, `SHADOW_FAR_FT`).
    pub fn natural(mut self) -> Cascades {
        self.ends = omc_rules::lighting::SHADOW_CASCADE_ENDS_FT.map(|v| v as f32);
        self.max_far = omc_rules::lighting::SHADOW_FAR_FT as f32;
        self
    }

    fn breaks(&self, far: f32) -> [f32; CASCADES] {
        breaks_at(&self.ends, far)
    }

    /// Cascade `i`'s kept copy as the plants cast into it (vegetation.rs `draw_shadow`).
    pub fn cast_view(&self, i: usize, far: f32, to_sun: Vec3) -> crate::vegetation::CastView {
        let fit = self.cascades[i].fit;
        crate::vegetation::CastView {
            frustum: crate::occlusion::Frustum::new(&fit.map_or(Mat4::IDENTITY, |f| f.view_proj)),
            margin: fit.map_or(0.0, |f| f.margin()),
            band_near: self.band_near(i, far),
            to_sun,
        }
    }

    /// Where cascade `i`'s band of view depth begins, feet from the eye.
    pub fn band_near(&self, i: usize, far: f32) -> f32 {
        let far = self.far(far);
        if i > 0 { self.breaks(far)[i - 1] * far } else { 0.0 }
    }

    /// The reach of the cascades for a camera whose far plane is `far`.
    pub fn far(&self, far: f32) -> f32 {
        far.min(self.max_far)
    }

    /// Something that never moved changed (`bumpShadowStatic`): `spheres` where, or None for anywhere.
    pub fn bump_static(&mut self, spheres: Option<Vec<[f32; 4]>>) {
        self.serial += 1;
        self.changes.push((self.serial, spheres));
        if self.changes.len() > CHANGES_KEPT {
            self.changes.drain(..self.changes.len() - CHANGES_KEPT);
        }
    }

    /// Once a frame, whether anything that casts moved since the last (`invalidateIfMoved`): the cascades redraw what
    /// moves, the near one now and the far ones in turn, until each has drawn it stopped.
    pub fn moved(&mut self, moved: bool) {
        if moved {
            self.settle = 1 << (CASCADES - 1);
        } else if self.settle > 0 {
            self.settle -= 1;
        } else {
            return;
        }
        self.dynamic = true;
    }

    /// Whether a change since the cascade's kept copy shows in it (`changeReaches`).
    fn change_reaches(&self, c: &Cascade, direction: Vec3) -> bool {
        let Some(fit) = c.fit else { return true };
        if self.changes.first().is_none_or(|(s, _)| *s > c.serial + 1) {
            return true;
        }
        let texel = 2.0 * fit.radius / MAP_SIZE as f32;
        let (bx, by, _) = light_basis(direction);
        let w = self.world_ft;
        for (serial, spheres) in &self.changes {
            if *serial <= c.serial || *serial > self.serial {
                continue;
            }
            let Some(spheres) = spheres else { return true };
            for &[x, y, z, r] in spheres {
                if 2.0 * r <= texel * SHOWS_TEXELS {
                    continue;
                }
                let (wx, wz) = if w > 0.0 { (x + ((fit.center.x - x) / w).round() * w, z + ((fit.center.z - z) / w).round() * w) } else { (x, z) };
                let p = Vec3::new(wx, y, wz);
                if (p.dot(bx) - fit.lx).hypot(p.dot(by) - fit.ly) < fit.radius + r {
                    return true;
                }
            }
        }
        false
    }

    /// Refits and marks for drawing the cascades that need it (`update`). `far` is the camera's far plane, `fov_y` its
    /// vertical field of view (radians), `direction` the way the sunlight travels.
    pub fn update(&mut self, eye: Vec3, fov_y: f32, aspect: f32, far: f32, direction: Vec3) -> [Plan; CASCADES] {
        self.frame += 1;
        // The sun moved (a weather changed in a race, GOLD mode: sun-shadows.js `follow`, `setDirection`): every cascade
        // is fitted and drawn again (`invalidate`).
        if self.direction.is_some_and(|d| d.distance_squared(direction) > 1e-8) {
            for c in &mut self.cascades {
                c.fit = None;
            }
        }
        self.direction = Some(direction);
        let far = self.far(far);
        let ty = (fov_y / 2.0).tan();
        let tx = ty * aspect;
        let spread = (1.0 + tx * tx + ty * ty).sqrt();
        let b = self.breaks(far);
        let mut plans = [Plan::default(); CASCADES];
        let mut rebuilds = 0;
        for i in 0..CASCADES {
            let reach = b[i] * far * spread;
            let radius = reach * (1.0 + SLACK);
            let c = &self.cascades[i];
            let unbuilt = c.fit.is_none() || !c.built;
            let mut stale = c.fit.is_none_or(|f| (f.radius - radius).abs() > radius * 1e-3 || f.center.distance(eye) > reach * SLACK);
            let due = self.dynamic && self.frame.is_multiple_of(1 << i);
            let mut serial_stale = c.serial != self.serial;
            if serial_stale && !self.change_reaches(c, direction) {
                self.cascades[i].serial = self.serial;
                serial_stale = false;
            }
            if !unbuilt && (stale || serial_stale) {
                if rebuilds >= REBUILDS_PER_FRAME {
                    stale = false;
                    serial_stale = false;
                } else {
                    rebuilds += 1;
                }
            }
            if !stale && !due && !serial_stale {
                continue;
            }
            let c = &mut self.cascades[i];
            if stale {
                c.fit = Some(fit(direction, eye, radius));
            }
            let rebuild = stale || serial_stale || unbuilt;
            if rebuild {
                c.built = true;
                c.serial = self.serial;
                c.drawn = Some(Vec::new());
            }
            plans[i] = Plan { draw: true, rebuild };
        }
        self.dynamic = false;
        plans
    }

    /// Update just the dynamic layer on a change of band membership. A camera
    /// turn can change view depth with no caster motion or shadow refit.
    pub fn refresh_overlay(&mut self, i: usize, plan: Plan, shown: &[usize]) -> bool {
        let members = &mut self.cascades[i].members;
        if !plan.draw && members.as_slice() == shown {
            return false;
        }
        members.clear();
        members.extend_from_slice(shown);
        true
    }

    /// Which of `casters` cascade `i` draws over its kept copy: those its light reaches whose shadow can fall in its
    /// band of view depth (`_overlay`), with the patches of the map they cover. `eye` and `forward` are the camera's.
    pub fn overlay(&self, i: usize, casters: &[Caster], eye: Vec3, forward: Vec3, far: f32) -> (Vec<usize>, Vec<[u32; 4]>) {
        let Some(fit) = self.cascades[i].fit else { return (Vec::new(), Vec::new()) };
        let far = self.far(far);
        let b = self.breaks(far);
        let band_near = self.band_near(i, far);
        let band_far = b[i] * far;
        let mut shown = Vec::new();
        let mut patches = Vec::new();
        for (k, c) in casters.iter().enumerate() {
            // Across the light's way, inside its square (the shadow camera's frustum, whose depth holds the circle).
            let clip = fit.view_proj * c.center.extend(1.0);
            let half = fit.radius;
            let (u, v) = (clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5);
            let reach = c.radius / (2.0 * half);
            if !(-reach..=1.0 + reach).contains(&u) || !(-reach..=1.0 + reach).contains(&v) {
                continue;
            }
            let depth = (c.center - eye).dot(forward);
            let margin = c.radius * CASTER_BAND_MARGIN;
            if depth + margin < band_near || depth - margin > band_far {
                continue;
            }
            shown.push(k);
            if let Some(p) = shadow_patch(u, v, reach) {
                patches.push(p);
            }
        }
        (shown, patches)
    }

    /// The receivers' view of the cascades (view.wgsl `Shadows`): each cascade's matrix, the view depth its band ends
    /// at, its biases; `strength` how dark the shadows are (0: none).
    pub fn uniform(&self, far: f32, strength: f32) -> ShadowUniform {
        let far = self.far(far);
        let b = self.breaks(far);
        let mut u = ShadowUniform::default();
        let mut all = true;
        for (i, c) in self.cascades.iter().enumerate() {
            match c.fit {
                Some(f) => {
                    u.matrices[i] = f.view_proj.to_cols_array();
                    u.normal_bias[i] = f.normal_bias;
                    u.depth_bias[i] = f.depth_bias;
                }
                None => all = false,
            }
            // CSM's bands are in shares of the depth from the near plane (`linearDepth`).
            u.ends[i] = b[i] * (far - crate::renderer::NEAR_FT);
        }
        u.params = [if all { strength } else { 0.0 }, MAP_SIZE as f32, 0.0, 0.0];
        u
    }
}

/// The 3D cockpit's own map of the sun (Community Patch 4 beta 0.55 hotfix 3's cockpit shadows, CP4_EXE_ANALYSIS.md 25.4
/// in OpenMTM2): its light's matrix over the sphere round the cab, and how the cab's faces read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CabFit {
    pub view_proj: Mat4,
    /// The offset off a face, feet, and the depth bias, in the map's own depth.
    pub normal_bias: f32,
    pub depth_bias: f32,
}

/// The cab's map for a sun along `to_sun`, over the sphere of `radius` feet round `center` (scene feet).
pub fn cab_fit(to_sun: Vec3, center: Vec3, radius: f32) -> CabFit {
    let radius = radius.max(1.0);
    let (_, _, z) = light_basis(-to_sun);
    let texel = 2.0 * radius / MAP_SIZE as f32;
    let view = crate::renderer::look_to_rh(center + z * (2.0 * radius), -z, Vec3::Y);
    CabFit { view_proj: orthographic(radius, radius, 3.0 * radius) * view, normal_bias: texel * CAB_NORMAL_TEXELS, depth_bias: -(texel * CAB_DEPTH_TEXELS) / (2.0 * radius) }
}

/// How far off its face a point of the cab is read, and how much nearer the sun, in the map's texels (a hundredth of a
/// foot): over the reach of the nine reads round it.
const CAB_NORMAL_TEXELS: f32 = 3.0;
const CAB_DEPTH_TEXELS: f32 = 2.0;

/// The cascades as the lit materials read them (view.wgsl `Shadows`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShadowUniform {
    pub matrices: [[f32; 16]; CASCADES],
    pub ends: [f32; 4],
    pub normal_bias: [f32; 4],
    pub depth_bias: [f32; 4],
    /// x: strength (0 none), y: the map's size in texels.
    pub params: [f32; 4],
    /// The 3D cockpit's own map (`cab_fit`).
    pub cab_matrix: [f32; 16],
    /// x: 1 where the cab has a map this frame; y, z: its normal offset (feet) and depth bias; w: its layer.
    pub cab: [f32; 4],
}

impl ShadowUniform {
    /// Has the cab's faces read their own map (`cab_shadow`).
    pub fn set_cab(&mut self, fit: &CabFit, layer: usize) {
        self.cab_matrix = fit.view_proj.to_cols_array();
        self.cab = [1.0, fit.normal_bias, fit.depth_bias, layer as f32];
    }
}

/// One draw of a caster pass's uniform (shadow.wgsl `Caster`), at `CASTER_STRIDE` bytes a slot.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CasterUniform {
    pub view_proj: [f32; 16],
    /// xy: the sun's way across the ground (a facing object's turn); zw: the world copy's offset, scene x and z.
    pub turn: [f32; 4],
    /// x: 1 to leave the loose objects out (the kept copy); y: the cascade's layer; z: 1 for the ground in every copy
    /// of the world, w its instance, and `MODE_TRUCK` for the trucks and the cab.
    pub mode: [u32; 4],
    /// The world's copies for the ground (x, z scene offset; w 0 where the cascade cannot reach it).
    pub copies: [[f32; 4]; 9],
}

/// Bytes between caster uniform slots (WebGPU's `minUniformBufferOffsetAlignment`).
pub const CASTER_STRIDE: u64 = 256;
/// The caster slots: the kept copies' draws, then what moves among the objects, then the trucks, then the ground in
/// the kept copies (Natural light), a cascade each.
pub const SLOT_STATIC: usize = 0;
pub const SLOT_LOOSE: usize = CASCADES;
pub const SLOT_TRUCKS: usize = 2 * CASCADES;
pub const SLOT_GROUND: usize = 3 * CASCADES;
/// The 3D cockpit into its own map (`TrackShadows::cab_layer`).
pub const SLOT_CAB: usize = 4 * CASCADES;
pub const CASTER_SLOTS: usize = 4 * CASCADES + 1;
/// `CasterUniform::mode` z for the trucks and the cab, whose instances' second word is not the loose objects' flags.
pub const MODE_TRUCK: u32 = 2;

/// Which of the world's copies (`copies`, scene x and z offsets of each copy's corner, w 1 where drawn) the ground casts
/// from into a cascade fitted at `fit`: those within its square and its depth room of it, a world `world_ft` wide.
pub fn ground_copies(copies: &[[f32; 4]; 9], fit: &Fit, world_ft: f32) -> [[f32; 4]; 9] {
    let reach = fit.radius * std::f32::consts::SQRT_2 + fit.radius + 2.0 * DEPTH_MARGIN_FT;
    copies.map(|[x0, z0, _, _]| {
        // The copy spans scene x from x0 and scene z back from z0 (the game's z mirrored).
        let dx = (x0 - fit.center.x).max(0.0).max(fit.center.x - (x0 + world_ft));
        let dz = (z0 - world_ft - fit.center.z).max(0.0).max(fit.center.z - z0);
        [x0, z0, 0.0, (dx.hypot(dz) <= reach) as u32 as f32]
    })
}

/// The sun's way across the ground as the sine and cosine of a facing object's turn toward it (`shadowTurn`).
pub fn sun_turn(to_sun: Vec3) -> [f32; 2] {
    let across = to_sun.xz().length();
    if across > 1e-6 {
        [to_sun.x / across, to_sun.z / across]
    } else {
        [0.0, 1.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cab's map holds the whole sphere round the cab, the side toward the sun nearest, whatever the sun's way.
    #[test]
    fn the_cabs_map_holds_the_cab() {
        for to_sun in [Vec3::new(0.3, 0.8, -0.5).normalize(), Vec3::Y, Vec3::new(1.0, 0.05, 0.0).normalize()] {
            let (center, radius) = (Vec3::new(4000.0, 120.0, -2500.0), 6.0);
            let f = cab_fit(to_sun, center, radius);
            let at = |p: Vec3| f.view_proj * p.extend(1.0);
            assert!((at(center).truncate() - Vec3::new(0.0, 0.0, 0.5)).length() < 1e-2);
            let near = at(center + to_sun * (radius * 0.99)).z;
            let far = at(center - to_sun * (radius * 0.99)).z;
            assert!((0.0..0.02).contains(&near) && (0.98..1.0).contains(&far), "{near} {far}");
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                let p = at(center + axis * (radius * 0.99));
                assert!(p.x.abs() <= 1.0 && p.y.abs() <= 1.0 && (0.0..=1.0).contains(&p.z), "{p}");
            }
        }
    }

    /// With Natural light the cascades end at 150, 560 and 1900 ft and reach 6400 (tests/lighting.test.mjs).
    #[test]
    fn natural_light_draws_them_in_closer() {
        let c = Cascades::new(8192.0).natural();
        assert_eq!(c.far(20000.0), 6400.0);
        let b = c.breaks(6400.0);
        assert!((b[0] * 6400.0 - 150.0).abs() < 1e-3 && (b[2] * 6400.0 - 1900.0).abs() < 1e-3);
        assert_eq!(Cascades::new(8192.0).far(20000.0), 10240.0);
    }

    /// The ground casts from the copies of the world a cascade can reach, not from those far off.
    #[test]
    fn the_ground_casts_from_the_copies_in_reach() {
        let w = 8192.0;
        let f = fit(Vec3::new(1.0, -1.0, 0.0).normalize(), Vec3::new(100.0, 0.0, -100.0), 160.0);
        let mut copies = [[0.0f32; 4]; 9];
        for (k, [i, j]) in [[0, 0], [-1, -1], [-1, 0], [-1, 1], [0, -1], [0, 1], [1, -1], [1, 0], [1, 1]].iter().enumerate() {
            copies[k] = [*i as f32 * w, -*j as f32 * w, 0.0, 1.0];
        }
        let on = ground_copies(&copies, &f, w);
        assert_eq!(on[0][3], 1.0, "the copy the eye is over");
        // Near the corner (100, -100): the copies across x = 0 and z = 0 are in reach, those across the far sides not.
        assert_eq!(on[2][3], 1.0);
        assert_eq!(on[7][3], 0.0);
    }

    #[test]
    fn the_splits() {
        let b = breaks(4096.0);
        assert!((b[0] - 500.0 / 4096.0).abs() < 1e-6);
        assert!((b[1] - 1700.0 / 4096.0).abs() < 1e-6);
        // 4200 ft is past a 4096 ft view: the third cascade ends at three quarters.
        assert_eq!(b[2], 0.75);
        assert_eq!(b[3], 1.0);
    }

    #[test]
    fn a_fit_is_snapped_and_holds_its_circle() {
        let dir = Vec3::new(1.0, -1.0, 0.3).normalize();
        let f = fit(dir, Vec3::new(100.3, 20.0, -55.7), 560.0);
        let texel = 2.0 * 560.0 / MAP_SIZE as f32;
        assert!((f.lx / texel - (f.lx / texel).round()).abs() < 1e-3);
        // The eye is inside the square, at mid depth.
        let c = f.view_proj * Vec3::new(100.3, 20.0, -55.7).extend(1.0);
        assert!(c.x.abs() < 0.01 && c.y.abs() < 0.01, "{c}");
        assert!(c.z > 0.0 && c.z < 1.0);
        // A point toward the sun is nearer the light.
        let up = f.view_proj * (Vec3::new(100.3, 20.0, -55.7) - dir * 50.0).extend(1.0);
        assert!(up.z < c.z);
        assert!(f.depth_bias <= DEPTH_BIAS);
    }

    #[test]
    fn patches() {
        assert_eq!(shadow_patch(0.5, 0.5, 0.0), Some([1022, 1022, 1026, 1026]));
        assert_eq!(shadow_patch(-1.0, 0.5, 0.0), None);
        assert!(patches_to_restore(vec![[0, 0, 2048, 600]]).is_none());
        assert!(patches_to_restore(vec![[0, 0, 100, 100]]).is_some());
    }

    #[test]
    fn the_plan() {
        let dir = Vec3::new(-0.5, -0.8, 0.2).normalize();
        let mut c = Cascades::new(8192.0);
        let eye = Vec3::new(1000.0, 50.0, -1000.0);
        let fov = 60f32.to_radians();
        // The first frame draws every cascade's copy.
        let p = c.update(eye, fov, 16.0 / 9.0, 4096.0, dir);
        assert!(p.iter().all(|p| p.draw && p.rebuild));
        // A still camera and nothing moving: nothing.
        let p = c.update(eye, fov, 16.0 / 9.0, 4096.0, dir);
        assert!(p.iter().all(|p| !p.draw));
        // Something moves: the near cascade now, the further ones in turn, none of them rebuilt.
        c.moved(true);
        let p = c.update(eye, fov, 16.0 / 9.0, 4096.0, dir);
        assert!(p.iter().all(|p| !p.rebuild));
        assert!(p[0].draw);
        // A change anywhere redraws one copy a frame, nearest first.
        c.bump_static(None);
        let p = c.update(eye, fov, 16.0 / 9.0, 4096.0, dir);
        assert_eq!(p.iter().filter(|p| p.rebuild).count(), 1);
        assert!(p[0].rebuild);
        let p = c.update(eye, fov, 16.0 / 9.0, 4096.0, dir);
        assert!(p[1].rebuild && !p[0].rebuild);
        // A change far from the near cascade's circle leaves it alone.
        for _ in 0..4 {
            c.update(eye, fov, 16.0 / 9.0, 4096.0, dir);
        }
        c.bump_static(Some(vec![[eye.x + 3000.0, 0.0, eye.z, 20.0]]));
        let p = c.update(eye, fov, 16.0 / 9.0, 4096.0, dir);
        assert!(!p[0].rebuild);
    }

    /// When the weather changes in a race (GOLD mode) the sun moves, and every cascade is fitted to it again and drawn
    /// (sun-shadows.js `follow`: `setDirection`, `invalidate`).
    #[test]
    fn a_new_sun_refits_every_cascade() {
        let dir = Vec3::new(-0.5, -0.8, 0.2).normalize();
        let mut c = Cascades::new(8192.0);
        let eye = Vec3::new(1000.0, 50.0, -1000.0);
        let fov = 60f32.to_radians();
        c.update(eye, fov, 16.0 / 9.0, 4096.0, dir);
        assert!(c.update(eye, fov, 16.0 / 9.0, 4096.0, dir).iter().all(|p| !p.draw));
        let dusk = Vec3::new(-0.98, -0.19, 0.05).normalize();
        let p = c.update(eye, fov, 16.0 / 9.0, 4096.0, dusk);
        assert!(p.iter().all(|p| p.draw && p.rebuild));
        let (bx, _, _) = light_basis(dusk);
        let fit = c.cascades[0].fit.unwrap();
        assert!((fit.lx - eye.dot(bx)).abs() < fit.radius * 0.01, "fitted to the new sun's way");
        assert!(c.update(eye, fov, 16.0 / 9.0, 4096.0, dusk).iter().all(|p| !p.draw));
    }

    #[test]
    fn camera_turn_updates_stationary_casters_and_clears_old_shadows() {
        let eye = Vec3::ZERO;
        let mut c = Cascades::new(8192.0).natural();
        let caster = Caster { center: Vec3::NEG_Z * 160.0, radius: 1.0 };
        for (step, (forward, visible, redraw)) in [
            (Vec3::NEG_Z, false, true),
            (Vec3::new(0.6, 0.0, -0.8), true, true),
            (Vec3::new(0.6, 0.0, -0.8), true, false),
            (Vec3::NEG_Z, false, true),
        ].into_iter().enumerate() {
            let plan = c.update(eye, 1.2, 1.8, 4096.0, Vec3::NEG_Y)[0];
            assert_eq!(plan.rebuild, step == 0);
            let (shown, _) = c.overlay(0, &[caster], eye, forward, 4096.0);
            assert_eq!(!shown.is_empty(), visible);
            assert_eq!(c.refresh_overlay(0, plan, &shown), redraw, "step {step}");
        }
    }

    #[test]
    fn camera_turn_swaps_casters_without_changing_the_count() {
        let mut c = Cascades::new(8192.0);
        let casters = [
            Caster { center: Vec3::new(-120.0, 0.0, -560.0), radius: 4.0 },
            Caster { center: Vec3::new(120.0, 0.0, -560.0), radius: 4.0 },
        ];
        for (step, (x, expected, redraw)) in [(0.6, 0, true), (-0.6, 1, true), (-0.6, 1, false)].into_iter().enumerate() {
            c.moved(false);
            let plan = c.update(Vec3::ZERO, 1.2, 1.8, 4096.0, Vec3::NEG_Y)[0];
            assert_eq!(plan.rebuild, step == 0);
            let (shown, _) = c.overlay(0, &casters, Vec3::ZERO, Vec3::new(x, 0.0, -0.8), 4096.0);
            assert_eq!(shown, [expected]);
            assert_eq!(c.refresh_overlay(0, plan, &shown), redraw, "step {step}");
        }
    }

    #[test]
    fn overlay_by_band() {
        let dir = Vec3::new(-0.5, -0.8, 0.2).normalize();
        let mut c = Cascades::new(8192.0);
        let eye = Vec3::new(1000.0, 50.0, -1000.0);
        c.update(eye, 60f32.to_radians(), 16.0 / 9.0, 4096.0, dir);
        let fwd = Vec3::NEG_Z;
        let near = Caster { center: eye + fwd * 30.0, radius: 12.0 };
        let far = Caster { center: eye + fwd * 1500.0, radius: 12.0 };
        let (s0, p0) = c.overlay(0, &[near, far], eye, fwd, 4096.0);
        assert_eq!(s0, vec![0]);
        assert_eq!(p0.len(), 1);
        let (s1, _) = c.overlay(1, &[near, far], eye, fwd, 4096.0);
        assert_eq!(s1, vec![1]);
    }
}
