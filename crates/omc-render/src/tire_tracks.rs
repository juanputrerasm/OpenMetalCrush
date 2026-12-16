//! The tires' ruts and the hollows a truck's body leaves in the snow, with "Rich particles", ported from OpenMTM2
//! `src/render/tire-tracks.js` (`createTireTracks`: `edgeAcross`, `lay`, `lift`, `drawOn`, `writePiece`, `writePatch`,
//! `scour`, `update`; `createPloughMap`); the shader is `shaders/tracks.wgsl`, the rules omc-rules `ploughed_snow`,
//! `particles` (`RUT`, `PLOUGH`, `PLOUGH_MAP`) and `snow_scour`. A track is a ribbon `TRACK_WIDTH_FT` wide laid behind a
//! tire, a piece every `TRACK_STEP_FT`, each joined to the last along a shared edge; the pieces are kept in a ring of
//! `TRACK_POOL` and fade over its oldest eighth, and a straight piece is drawn on instead of a new one begun
//! (`TRACK_LONGEST_FT`). Only what was laid or drawn on since the last frame is sent to the GPU.
//!
//! A piece is five strips side by side, six points across it at either end: the rut in the middle and either side of it
//! a ridge of snow in two, its inner face up from the rut's edge to its crest and its outer slope down to its foot. Off
//! snow the ridges have no width and are not drawn: every piece's rut is drawn from indices that never change, and the
//! ridges after them, from indices written as each piece is laid, only while some piece in the ring has them. Each point
//! carries the bare ground's height and how deep the snow settles there, so the snow that is down lifts it.
//!
//! Deep snow is ploughed. Each piece that ploughs it and each hollow a truck's body leaves (`scour`, from game/snow-
//! scour.js's rules) is drawn into the ploughed snow's map about the eye (`PLOUGH_MAP`: a quarter foot a texel, half
//! floats, each number the larger of what is there and what is drawn), which the ruts' lids and the hollows' lids read;
//! beyond it each is drawn by itself. The map is made the first time it is drawn: a race that ploughs no snow has none.
//!
//! Under standing water a rut is seen through it, the less the deeper it lies (`TRACK_POOLS`: the ground's puddle map,
//! ground.rs `Ground::pools`); ploughed snow is drawn only where the ground draws the snow (`TRACK_SNOW_LINE`: the ground's
//! own reckoning, ground.wgsl `snow_shown`) and is lit as the ground lights it.
//!
//! With PBR material layers (OpenMetalCrush's own desktop addition, no OpenMTM2 counterpart: docs/PBR_MATERIALS.md,
//! "Ruts in soft ground", omc-rules `pbr_ruts`), a rut in soft ground (dust, mud) off a bridge's deck is also drawn into
//! the soft ground's map about the eye (`SoftMap`: the ploughed snow's reach and schedule, four bytes a texel), which the
//! ground reads as ground pressed down; within it the rut's ribbon gives way to the ground but for the tread's lugs,
//! which it still draws at the picture's own size (omc-rules `pbr_ruts::lug_dark`). Its outer points, which off the snow
//! nothing draws, lie at its berms' feet for the map. Without PBR the ruts are drawn exactly as OpenMTM2 draws them.
//!
//! Departures: a replay's film has a ring of its own as the race has (replay.js makes another `createTireTracks`), but
//! the two share one map, drawn from the ring that is shown and drawn afresh when the film opens or closes; OpenMTM2
//! makes one with each. Without the map OpenMTM2 lets a tire ride in another's rut in the snow and lay none (`inRut`,
//! `keepPloughed`); OMC always has it, so that is not ported.

use crate::shader::{Shaders, TRACKS};
use bytemuck::{Pod, Zeroable};
use omc_rules::particles::{TrackKind, PLOUGH_MAP, TRACK_FADE_FT, TRACK_WIDTH_FT, TREAD_REPEAT_FT};
use omc_rules::pbr_ruts::{is_soft, SOFT_ACROSS_U, SOFT_MAP_BYTES, SOFT_RUT};
use omc_rules::ploughed_snow::{across_u, patch_drag, patch_points, patch_reach_ft, ploughs, PloughMapClock, ACROSS_U, MARK_SCALE, PART, PATCH_EACH, PATCH_FADE, PATCH_SIDE, SNOW_ACROSS_FT};
use omc_rules::snow_scour::{scour_lid, Scour, SCOUR_POOL};
use omc_rules::tire_effects::{edge_holds, track_level, TRACK_BREAK_FT, TRACK_FADE_PIECES, TRACK_LONGEST_FT, TRACK_POOL, TRACK_PRESS_SAME, TRACK_STEP_FT, TRACK_TRUE_FT};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Each piece is twelve points: six across its near edge, then six across its far edge (`EACH`).
const EACH: usize = 12;
/// A piece's rut is two triangles; its ridges eight (`RIDGES_AT`'s 24 a piece).
const RUT_INDICES: usize = 6;
const RIDGE_INDICES: usize = 24;
/// A hollow's patch is three by three squares (`PATCH_INDICES`).
const PATCH_INDICES: usize = (PATCH_SIDE - 1) * (PATCH_SIDE - 1) * 6;
/// The ploughed snow's map: half floats (`HalfFloatType`), four numbers a texel.
const MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// The soft ground's map: a byte each of four numbers a texel (omc-rules `SOFT_MAP`), its side and reach the ploughed
/// snow's: 16 MiB.
const SOFT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// A piece is drawn into the soft ground's map as one strip from its left berm's foot to its right's: the six points
/// across it lie on one line, its texture's u along it in step.
const SOFT_INDICES: usize = 6;
/// Each soft ground's map made has its own number, so the ground knows when it must bind another (`Ruts::soft_map`).
static NEXT_SOFT_MAP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A piece's flags, the last of `RutVertex::mark`: it lies on the ice over the level's water (`aTrackMark`'s 1); it
/// lies on no ground the ground draws, a bridge's deck or terrain left undrawn (OMC only: a rut there stays a ribbon
/// with PBR material layers, drawn into no map, as nothing there reads the map).
pub const ON_ICE: u16 = 1;
pub const OFF_GROUND: u16 = 2;

/// One point of a piece, 36 bytes as OpenMTM2 keeps it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct RutVertex {
    /// Where the bare ground is under it (scene feet); the snow that is down lifts it on the card.
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    /// The ground's lie under the piece (scene axes) and which of the track's parts the point is of (`PART`), in 127ths
    /// (`aTrackLie`).
    pub lie: [i8; 4],
    /// The way across the track, scene x and z, in 32767ths (`aTrackAcross`).
    pub across: [i16; 2],
    /// What it was laid on (`TrackKind`), how hard the tire pressed and how deep the snow settles there (`MARK_SCALE`ths
    /// of the unit, of a foot), and its flags (`ON_ICE` where the piece lies on the ice: `aTrackMark`; `OFF_GROUND`).
    pub mark: [u16; 4],
}

/// One point of a hollow's patch (`writePatch`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct PatchVertex {
    /// Where the bare ground is under it (scene feet).
    pub pos: [f32; 3],
    /// Its place from the hollow's middle, along it and across it, feet (`aScourAt`).
    pub at: [f32; 2],
    /// The hollow's half length and half width, how deep it went, and how deep the snow settles at the point, feet
    /// (`aScourShape`).
    pub shape: [f32; 4],
    /// The way the body went: scene x and z, then along the hollow and across it (`aScourDrag`).
    pub drag: [f32; 4],
    /// 1 where the hollow has a lid (`aScourLid`).
    pub lid: f32,
}

/// One point of an edge: game x, the bare ground's height, game z, how deep the snow settles there.
type Point = [f64; 4];
/// An edge across a track: six points (`edgeAcross`).
type Edge = [Point; 6];
/// A piece written since the last frame: its place, its points, its ridges' indices.
type Written = (usize, [RutVertex; EACH], [u32; RIDGE_INDICES]);

/// The piece a strip is laying, while it may be drawn on.
#[derive(Debug, Clone)]
struct Open {
    q: usize,
    from: Edge,
    to: Edge,
    passed: Vec<Edge>,
    start: [f64; 2],
    v0: f64,
    kind: TrackKind,
    press: f64,
    flags: u16,
    /// The way across at its near edge (`nearWay`).
    near_way: [f64; 2],
}

/// A tire's own track (`strip`).
#[derive(Debug, Clone, Default)]
pub struct Strip {
    last: Option<[f64; 2]>,
    edge: Option<Edge>,
    edge_flags: u16,
    way: Option<[f64; 2]>,
    along: f64,
    kind: Option<TrackKind>,
    open: Option<Open>,
    tread: f64,
}

/// What the ruts stand on, under a tire at height `y`: `ground(x, z, y)` the height a rut lies at (a bridge's deck it is
/// over, the ice over the water, else the bare ground); `snow_depth(x, z, y)` how deep the drawn ground has the snow
/// settle there (none on a deck or the ice); `on_ice(x, z, y)` whether it is the ice over the level's water;
/// `off_ground(x, z, y)` whether it is on no ground the ground draws: a bridge's deck, or terrain left undrawn, as outside
/// a stadium's footprint (OMC only: a rut there is not the ground's to press down).
pub struct RutGround<'a> {
    pub ground: &'a dyn Fn(f64, f64, f64) -> f64,
    pub snow_depth: &'a dyn Fn(f64, f64, f64) -> f64,
    pub on_ice: &'a dyn Fn(f64, f64, f64) -> bool,
    pub off_ground: &'a dyn Fn(f64, f64, f64) -> bool,
}

/// A body's own chain of hollows (tire-effects.js `scourChain`): where the last lid over its drag was laid (game x, z).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScourChain {
    pub lid: Option<[f64; 2]>,
}

/// The rings of pieces and of hollows (CPU side): where their next places are, and what was written since the last
/// frame.
pub struct RutRing {
    head: usize,
    wrapped: bool,
    /// How many pieces have been begun, and the count when the last that ploughs the snow and the last with ridges were
    /// written (`begun`, `snowBegun`, `ridgedBegun`).
    begun: u64,
    snow_begun: Option<u64>,
    ridged_begun: Option<u64>,
    /// The count when the last rut in soft ground off a deck was written, and where each written since the last frame
    /// lies (game x, z) and how far about it the soft ground's map must reach to hold it (as `ploughed_at`).
    soft_begun: Option<u64>,
    soft_at: Vec<[f64; 3]>,
    dirty: Vec<Written>,
    /// Where each piece or hollow that ploughs the snow written since the last frame lies (game x, z) and how far about
    /// it the map must reach to hold it, feet: the map is drawn again if it is on it (`ploughLaid`).
    ploughed_at: Vec<[f64; 3]>,
    /// The hollows' ring: its next place, whether it has been round, how many laid in all, and those written since the
    /// last frame (`patchHead`, `patchWrapped`, `patchBegun`).
    patch_head: usize,
    patch_wrapped: bool,
    patch_begun: u64,
    patch_dirty: Vec<(usize, [PatchVertex; PATCH_EACH])>,
}

impl Default for RutRing {
    /// Empty rings. The first place is written as a point, over whatever an earlier ring left there (the GPU's buffer
    /// is the race's and its replays' in turn), since it is drawn from the first frame.
    fn default() -> Self {
        RutRing {
            head: 0,
            wrapped: false,
            begun: 0,
            snow_begun: None,
            ridged_begun: None,
            soft_begun: None,
            soft_at: Vec::new(),
            dirty: vec![(0, [RutVertex::default(); EACH], [2; RIDGE_INDICES])],
            ploughed_at: Vec::new(),
            patch_head: 0,
            patch_wrapped: false,
            patch_begun: 0,
            patch_dirty: Vec::new(),
        }
    }
}

/// The six points across a track at game (x, z), going the way (px, pz) is square to (a unit vector, to its left), under
/// a tire at height `y` (`edgeAcross`), and its flags: `ON_ICE` where any lies on the ice, `OFF_GROUND` where any lies
/// off the drawn ground. In snow
/// (`ridges`): a ridge's foot, its crest, the lid's left edge, its right edge, the other ridge's crest and foot; off snow
/// the rut's left edge three times and its right edge three times. `tread` is how wide the tire is against a stock
/// truck's: the whole track is that much narrower.
#[allow(clippy::too_many_arguments)]
fn edge_across(x: f64, z: f64, px: f64, pz: f64, ridges: bool, y: f64, tread: f64, g: &RutGround) -> (Edge, u16) {
    let point = |x: f64, z: f64| [x, (g.ground)(x, z, y), z, (g.snow_depth)(x, z, y)];
    let flags = |at: &[(f64, f64)]| {
        let icy = at.iter().any(|&(x, z)| (g.on_ice)(x, z, y));
        let deck = at.iter().any(|&(x, z)| (g.off_ground)(x, z, y));
        (icy as u16 * ON_ICE) | (deck as u16 * OFF_GROUND)
    };
    if ridges {
        let at = SNOW_ACROSS_FT.map(|out| (x + px * out * tread, z + pz * out * tread));
        return (at.map(|(x, z)| point(x, z)), flags(&at));
    }
    let half = TRACK_WIDTH_FT / 2.0 * tread;
    let (l, r) = ((x + px * half, z + pz * half), (x - px * half, z - pz * half));
    let on = flags(&[l, r]);
    let (l, r) = (point(l.0, l.1), point(r.0, r.1));
    ([l, l, l, r, r, r], on)
}

/// A number to the card as a whole number of `MARK_SCALE`ths (`mark`).
fn mark(value: f64) -> u16 {
    (value.max(0.0) * MARK_SCALE).round().min(65535.0) as u16
}

impl RutRing {
    /// The ring's next place.
    pub fn head(&self) -> usize {
        self.head
    }

    /// How many pieces are drawn: all once the ring has been round, else those laid (at least the first place, which is a
    /// point until a rut is laid there: OpenMTM2's `FIRST_DRAW`).
    pub fn pieces(&self) -> usize {
        if self.wrapped {
            TRACK_POOL
        } else {
            self.head.max(1)
        }
    }

    /// Whether any piece in the ring has ridges, which are drawn only then.
    pub fn ridges(&self) -> bool {
        self.ridged_begun.is_some_and(|b| self.begun - b < TRACK_POOL as u64)
    }

    /// Whether the ploughed snow's map is wanted: some rut in the ring ploughs the snow, or a hollow has been laid.
    pub fn ploughs(&self) -> bool {
        self.snow_begun.is_some_and(|b| self.begun - b < TRACK_POOL as u64) || self.patch_begun > 0
    }

    /// Whether the soft ground's map is wanted (with PBR material layers): some rut in the ring lies in soft ground off
    /// a deck.
    pub fn softens(&self) -> bool {
        self.soft_begun.is_some_and(|b| self.begun - b < TRACK_POOL as u64)
    }

    /// The hollows' ring's next place, and how many hollows are drawn.
    pub fn patch_head(&self) -> usize {
        self.patch_head
    }
    pub fn patches(&self) -> usize {
        if self.patch_wrapped {
            SCOUR_POOL
        } else {
            self.patch_head
        }
    }

    /// A new tire's track.
    pub fn strip(&self) -> Strip {
        Strip { tread: 1.0, ..Default::default() }
    }

    /// The tire of `strip` left the ground, or ground that takes a track (`lift`).
    pub fn lift(strip: &mut Strip) {
        strip.last = None;
        strip.edge = None;
        strip.open = None;
    }

    /// Write the piece at place `q`: from edge `from` to edge `to`, the way across each in `ways`, along the texture from
    /// `v0` to `v1`, laid on `kind` pressing `press`, its `flags` (any of it on the ice, on a deck); `ridged`, a rut in
    /// the snow, whose edges have ridges (`writePiece`).
    #[allow(clippy::too_many_arguments)]
    fn write_piece(&mut self, q: usize, from: &Edge, to: &Edge, ways: [[f64; 2]; 2], v0: f64, v1: f64, kind: TrackKind, press: f64, flags: u16, ridged: bool) {
        // The ground's own lie under the rut, for its light: square to its width and its length (the scene mirrors z).
        let (ax, ay, az) = (from[3][0] - from[2][0], from[3][1] - from[2][1], -(from[3][2] - from[2][2]));
        let (bx, by, bz) = (to[2][0] - from[2][0], to[2][1] - from[2][1], -(to[2][2] - from[2][2]));
        let (mut ux, mut uy, mut uz) = (ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx);
        let size = (ux * ux + uy * uy + uz * uz).sqrt();
        let size = if size > 0.0 { size } else { 1.0 };
        if uy < 0.0 {
            ux = -ux;
            uy = -uy;
            uz = -uz;
        }
        let snorm8 = |v: f64| (v * 127.0).round().clamp(-127.0, 127.0) as i8;
        let snorm16 = |v: f64| (v * 32767.0).round().clamp(-32767.0, 32767.0) as i16;
        let lie = [snorm8(ux / size), snorm8(uy / size), snorm8(uz / size)];
        let pressed = mark(press);
        // OMC only: off the snow a rut in soft ground has its outer points at its berms' feet, out from its edges along
        // the line across them (`SOFT_ACROSS_U`), for the soft ground's map; the ribbon is drawn from its edges alone.
        let soft = !ridged && is_soft(kind);
        let mut points = [RutVertex::default(); EACH];
        for (e, edge) in [from, to].into_iter().enumerate() {
            let (l, r) = (edge[2], edge[3]);
            for (k, p) in edge.iter().enumerate() {
                let mut p = *p;
                if soft && k != 2 && k != 3 {
                    let (side, out) = if k < 2 { (l, -SOFT_RUT.berm_reach) } else { (r, SOFT_RUT.berm_reach) };
                    p = [side[0] + (r[0] - l[0]) * out, side[1], side[2] + (r[2] - l[2]) * out, side[3]];
                }
                let u = if ridged {
                    across_u(SNOW_ACROSS_FT[k])
                } else if soft {
                    SOFT_ACROSS_U[k]
                } else {
                    ACROSS_U[k]
                };
                points[e * 6 + k] = RutVertex {
                    pos: [p[0] as f32, p[1] as f32, -p[2] as f32],
                    uv: [u as f32, if e == 0 { v0 } else { v1 } as f32],
                    lie: [lie[0], lie[1], lie[2], snorm8(PART[k])],
                    across: [snorm16(ways[e][0]), snorm16(ways[e][1])],
                    mark: [kind as u16, pressed, mark(p[3]), flags],
                };
            }
        }
        // While any rut in soft ground off a deck is in the ring the soft ground's map is drawn (with PBR material
        // layers), and drawn again when one is laid on it, as the ploughed snow's.
        if soft && flags & OFF_GROUND == 0 {
            self.soft_begun = Some(self.begun);
            self.soft_at.push([to[2][0], to[2][2], PLOUGH_MAP.redraw_ft + TRACK_LONGEST_FT]);
        }
        // Each strip from its two points on the near edge to its two on the far edge (the far edge's are six on); ridges
        // not drawn are the rut's first point over and over.
        let o = (q * EACH) as u32;
        let strip = |a: u32, b: u32| [o + a, o + b, o + b + 6, o + a, o + b + 6, o + a + 6];
        let mut ridges = [o + 2; RIDGE_INDICES];
        if ridged {
            for (k, (a, b)) in [(0, 1), (1, 2), (3, 4), (4, 5)].into_iter().enumerate() {
                ridges[k * 6..k * 6 + 6].copy_from_slice(&strip(a, b));
            }
            self.ridged_begun = Some(self.begun);
        }
        // A piece that ploughs the snow is drawn into its map: while any is in the ring the map is drawn, and drawn
        // again when one is laid on it (the eye may go some way, and a piece be drawn on, before it is drawn again).
        if kind == TrackKind::Snow && from.iter().chain(to.iter()).any(|p| ploughs(p[3])) {
            self.snow_begun = Some(self.begun);
            self.ploughed_at.push([to[2][0], to[2][2], PLOUGH_MAP.redraw_ft + TRACK_LONGEST_FT]);
        }
        match self.dirty.iter_mut().find(|d| d.0 == q) {
            Some(d) => *d = (q, points, ridges),
            None => self.dirty.push((q, points, ridges)),
        }
    }

    /// Draw the piece `strip` is laying on to (x, z) instead of beginning another, if it may be (`drawOn`): its near
    /// edge stays where it was, shared with the piece before.
    #[allow(clippy::too_many_arguments)]
    fn draw_on(&mut self, strip: &mut Strip, x: f64, z: f64, kind: TrackKind, press: f64, ridges: bool, y: f64, g: &RutGround) -> bool {
        let Some(open) = strip.open.as_mut() else { return false };
        if open.kind != kind || (open.press - press).abs() > TRACK_PRESS_SAME {
            return false;
        }
        // (Never one the ring is coming round to.)
        if (self.head + TRACK_POOL - 1 - open.q) % TRACK_POOL > TRACK_POOL / 2 {
            return false;
        }
        let (lx, lz) = (x - open.start[0], z - open.start[1]);
        let long = lx.hypot(lz);
        if !(long <= TRACK_LONGEST_FT && long > 1e-6) {
            return false;
        }
        let (px, pz) = (-lz / long, lx / long);
        let (to, to_flags) = edge_across(x, z, px, pz, ridges, y, strip.tread, g);
        if !track_level(&to, (g.ground)(x, z, y)) || !edge_holds(&open.from, &to, &open.to, TRACK_TRUE_FT) || !open.passed.iter().all(|e| edge_holds(&open.from, &to, e, TRACK_TRUE_FT)) {
            return false;
        }
        let passed = open.to;
        open.passed.push(passed);
        open.to = to;
        open.flags |= to_flags;
        let v1 = open.v0 + long / TREAD_REPEAT_FT;
        let way = [-px, pz];
        let (q, from, v0, open_press, all_flags, near_way) = (open.q, open.from, open.v0, open.press, open.flags, open.near_way);
        self.write_piece(q, &from, &to, [near_way, way], v0, v1, kind, open_press, all_flags, ridges);
        strip.last = Some([x, z]);
        strip.edge = Some(to);
        strip.edge_flags = to_flags;
        strip.way = Some(way);
        strip.along = v1 % 64.0;
        true
    }

    /// The tire of `strip` stands at game (x, z) on ground that takes a track of `kind`, pressing `press` hard, its hub at
    /// height `y`, `tread` how wide its tire is against a stock truck's; lays a piece when it has gone far enough (`lay`).
    #[allow(clippy::too_many_arguments)]
    pub fn lay(&mut self, strip: &mut Strip, x: f64, z: f64, kind: TrackKind, press: f64, y: f64, tread: f64, g: &RutGround) {
        // A change of width begins a new piece: the last one's edge is the old width.
        if strip.tread != tread {
            strip.tread = tread;
            strip.edge = None;
            strip.open = None;
        }
        let Some(last) = strip.last else {
            strip.last = Some([x, z]);
            strip.edge = None;
            strip.open = None;
            return;
        };
        let (dx, dz) = (x - last[0], z - last[1]);
        let length = dx.hypot(dz);
        if length > TRACK_BREAK_FT {
            strip.last = Some([x, z]);
            strip.edge = None;
            strip.open = None;
            return;
        }
        if length < TRACK_STEP_FT {
            return;
        }
        let (px, pz) = (-dz / length, dx / length);
        let ridges = kind == TrackKind::Snow;
        if self.draw_on(strip, x, z, kind, press, ridges, y, g) {
            return;
        }
        strip.open = None;
        // The piece starts on the last one's far edge, so the two share it; a strip's first starts square to its own way.
        let joined = strip.edge.filter(|_| strip.kind == Some(kind));
        let (from, from_flags) = match joined {
            Some(e) => (e, strip.edge_flags),
            None => edge_across(last[0], last[1], px, pz, ridges, y, tread, g),
        };
        let (to, to_flags) = edge_across(x, z, px, pz, ridges, y, tread, g);
        // Never off a deck's edge or across a ledge: the strip ends, and begins again where the ground is level.
        if !track_level(&to, (g.ground)(x, z, y)) || (joined.is_none() && !track_level(&from, (g.ground)(last[0], last[1], y))) {
            strip.last = Some([x, z]);
            strip.edge = None;
            return;
        }
        let v0 = strip.along;
        let v1 = v0 + length / TREAD_REPEAT_FT;
        let q = self.head;
        self.head = (self.head + 1) % TRACK_POOL;
        if self.head == 0 {
            self.wrapped = true;
        }
        self.begun += 1;
        // Across the piece from its left to its right, the way its texture runs: at its near edge as the last piece had
        // it at its far one, so a track that bends shades without a seam.
        let way = [-px, pz];
        let near_way = match (joined, strip.way) {
            (Some(_), Some(w)) => w,
            _ => way,
        };
        let flags = from_flags | to_flags;
        self.write_piece(q, &from, &to, [near_way, way], v0, v1, kind, press, flags, ridges);
        strip.open = Some(Open { q, from, to, passed: Vec::new(), start: last, v0, kind, press, flags, near_way });
        strip.last = Some([x, z]);
        strip.edge = Some(to);
        strip.edge_flags = to_flags;
        strip.kind = Some(kind);
        strip.way = Some(way);
        strip.along = v1 % 64.0;
    }

    /// A truck's body is in the snow: lay the hollow `shape` it leaves there (game/snow-scour.js `scourSteps`), the body at
    /// height `y` (which says whether it is over a bridge's deck); `chain` the body's own (`scourLid`). A lid reaches ahead
    /// along the way the body went as far as the next will be laid, over the hollows between (`scour`, `writePatch`).
    pub fn scour(&mut self, shape: &Scour, y: f64, chain: &mut ScourChain, g: &RutGround) {
        let lid = scour_lid(shape, chain.lid);
        if lid {
            chain.lid = Some([shape.x, shape.z]);
        }
        let q = self.patch_head;
        self.patch_head = (q + 1) % SCOUR_POOL;
        if self.patch_head == 0 {
            self.patch_wrapped = true;
        }
        self.patch_begun += 1;
        let drag = patch_drag(shape).map(|v| v as f32);
        let verts = patch_points(shape, lid).map(|[u, v, x, z]| PatchVertex {
            pos: [x as f32, (g.ground)(x, z, y) as f32, -z as f32],
            at: [u as f32, v as f32],
            shape: [shape.half_length_ft as f32, shape.half_width_ft as f32, shape.depth_ft as f32, (g.snow_depth)(x, z, y) as f32],
            drag,
            lid: if lid { 1.0 } else { 0.0 },
        });
        match self.patch_dirty.iter_mut().find(|d| d.0 == q) {
            Some(d) => d.1 = verts,
            None => self.patch_dirty.push((q, verts)),
        }
        self.ploughed_at.push([shape.x, shape.z, PLOUGH_MAP.redraw_ft + patch_reach_ft(shape, lid)]);
    }

    /// The pieces written since the last frame, taken.
    pub fn take_dirty(&mut self) -> Vec<Written> {
        std::mem::take(&mut self.dirty)
    }

    /// The hollows written since the last frame, taken.
    pub fn take_patches(&mut self) -> Vec<(usize, [PatchVertex; PATCH_EACH])> {
        std::mem::take(&mut self.patch_dirty)
    }

    /// Where what ploughs the snow was written since the last frame (game x, z, and how far about it the map must reach
    /// to hold it), taken.
    pub fn take_ploughed_at(&mut self) -> Vec<[f64; 3]> {
        std::mem::take(&mut self.ploughed_at)
    }

    /// Where the ruts in soft ground off a deck written since the last frame lie (as `take_ploughed_at`), taken.
    pub fn take_soft_at(&mut self) -> Vec<[f64; 3]> {
        std::mem::take(&mut self.soft_at)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TracksUniform {
    ring: [f32; 4],
    more: [f32; 4],
    plough: [f32; 4],
    scour: [f32; 4],
    scour_ground: [f32; 4],
    /// With PBR material layers (tracks.wgsl `TRACK_PBR`): the soft ground's map as `plough` has the ploughed snow's,
    /// and the sky's colour over its top (the ground's `sky_cap`).
    soft: [f32; 4],
    sky_cap: [f32; 4],
}

/// What `Ruts::new` reads of the ground (render/scenery.js `particles`).
pub struct RutInputs<'a> {
    /// The noises the scenery shares (ground.rs `SharedNoise`): the cloud noise, which the snow's line reads as the ground
    /// reads it, and the detail noise, the snow's grain (`uTrackGrain`).
    pub cloud: &'a wgpu::TextureView,
    pub detail: &'a wgpu::TextureView,
    /// The ground's puddle map where it draws the puddles (ground.rs `Ground::pools`), which a rut goes under, or none.
    pub puddles: Option<&'a wgpu::TextureView>,
    /// Whether the ground draws the snow (`snowLine`), which ploughed snow goes by.
    pub snow_line: bool,
    /// The level's own colour (game/lighting.js `meanTone`), where a hollow goes down to the ground.
    pub ground_tone: [f32; 3],
    /// With PBR material layers on the ground (ground.rs `GroundKey::pbr`): the sky its PBR light reflects
    /// (`Ground::sky_view`), which ploughed snow reflects too; and then ruts in soft ground are drawn into the soft
    /// ground's map. None without them.
    pub pbr_sky: Option<&'a wgpu::TextureView>,
}

/// What the ruts are drawn with this frame (`update`'s options).
#[derive(Debug, Clone, Copy, Default)]
pub struct RutFrame {
    /// Whether the level's water is ice; how full the puddles are (the ground's `uGfx.y`, 0 while dry); how much of the
    /// snow is down (`uGfx.z`).
    pub ice: bool,
    pub filled: f32,
    pub snow_down: f32,
    /// Where the eye is (game feet), which the ploughed snow's map is drawn about, or none; the frame's step, seconds;
    /// whether a headset draws the picture (the map drawn no more than every other frame).
    pub eye: Option<[f64; 3]>,
    pub dt: f64,
    pub lite: bool,
    /// With PBR material layers, the sky's colour over its top, linear (ground.rs `Ground::sky_cap`).
    pub sky_cap: [f32; 4],
}

/// The ruts on the GPU: each ring's buffers, the indices and pipelines they share, the tread and the ploughed snow's
/// map. While a replay plays the film has a ring of its own (replay.js draws the film in a scene of its own, with its own
/// `createTireEffects`: closing it leaves the race's ruts as they were).
pub struct Ruts {
    ruts: wgpu::RenderPipeline,
    patches: wgpu::RenderPipeline,
    /// What draws the map: the ruts and their ridges, and the hollows.
    plough: wgpu::RenderPipeline,
    patch_plough: wgpu::RenderPipeline,
    rut_indices: wgpu::Buffer,
    patch_indices: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    writer_layout: wgpu::BindGroupLayout,
    /// What the map's drawing binds in the view's place, which it does not read.
    no_view: wgpu::BindGroup,
    resources: RingResources,
    /// The ploughed snow's map, once it has been drawn.
    map: Option<wgpu::TextureView>,
    /// With PBR material layers, what draws the soft ground's map, and the map once it has been drawn.
    soft: Option<SoftMap>,
    race: GpuRing,
    film: Option<GpuRing>,
    pub bytes: u64,
}

/// The soft ground's map (with PBR material layers, omc-rules `pbr_ruts`): what draws it (`vs_soft`, `fs_soft`: the
/// larger of what is there and what is drawn, the last number multiplied), its indices and bind group layout, and the
/// map and its number once it has been made, the first time it is drawn: a race with no rut in soft ground has none.
struct SoftMap {
    writer: wgpu::RenderPipeline,
    indices: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    view: Option<wgpu::TextureView>,
    id: u64,
}

/// What every ring's bind groups share.
struct RingResources {
    tread: wgpu::TextureView,
    tread_sampler: wgpu::Sampler,
    grain: wgpu::TextureView,
    cloud: wgpu::TextureView,
    noise_sampler: wgpu::Sampler,
    plough_sampler: wgpu::Sampler,
    /// Bound in the map's place until it is made.
    no_map: wgpu::TextureView,
    puddles: Option<wgpu::TextureView>,
    scour_ground: [f32; 4],
    /// With PBR material layers, the sky the ground's PBR light reflects, and how it is read (as the ground reads it).
    sky: Option<(wgpu::TextureView, wgpu::Sampler)>,
}

/// A ring on the GPU: its points, its ridges' indices, its hollows, its uniform and bind groups, what is drawn of it, and
/// when the map is drawn from it and about where (scene x, z).
struct GpuRing {
    vertices: wgpu::Buffer,
    ridges: wgpu::Buffer,
    patches: wgpu::Buffer,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    writer_group: wgpu::BindGroup,
    pieces: usize,
    ridged: bool,
    patch_count: usize,
    clock: PloughMapClock,
    corner: [f64; 2],
    /// With PBR material layers: what the soft ground's map's drawing binds, when it is drawn from this ring and about
    /// where.
    soft_group: Option<wgpu::BindGroup>,
    soft_clock: PloughMapClock,
    soft_corner: [f64; 2],
}

/// The tread as a texture: 1 where a lug presses (`treadTexture`), from the game's `TREAD` art (RGBA, `side` square), or
/// chevrons of the port's own without it.
pub fn tread_texels(art: Option<(&[u8], u32)>) -> (Vec<u8>, u32) {
    let side = art.map(|a| a.1).unwrap_or(64);
    let mut data = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let o = ((y * side + x) * 4) as usize;
            let lug = match art {
                Some((rgba, _)) => (rgba[o].max(rgba[o + 1]).max(rgba[o + 2]) as u32 * 3).min(255) as u8,
                None => {
                    if ((y as f64 / side as f64) * 4.0 + (x as f64 / side as f64 - 0.5).abs() * 1.5) % 1.0 < 0.45 {
                        255
                    } else {
                        0
                    }
                }
            };
            data[o] = lug;
            data[o + 1] = lug;
            data[o + 2] = lug;
            data[o + 3] = 255;
        }
    }
    (data, side)
}

/// A square picture and its smaller copies down to one texel, each the mean of four of the last (`generateMipmaps`).
fn tread_mips(texels: &[u8], side: u32) -> Vec<(Vec<u8>, u32)> {
    let mut out = vec![(texels.to_vec(), side)];
    while out.last().is_some_and(|(_, s)| *s > 1) {
        let (px, s) = out.last().expect("one");
        let h = (s / 2).max(1);
        let mut next = vec![0u8; (h * h * 4) as usize];
        for y in 0..h {
            for x in 0..h {
                for c in 0..4 {
                    let at = |xx: u32, yy: u32| px[((yy.min(s - 1) * s + xx.min(s - 1)) * 4 + c) as usize] as u32;
                    next[((y * h + x) * 4 + c) as usize] = ((at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1) + 2) / 4) as u8;
                }
            }
        }
        out.push((next, h));
    }
    out
}

/// The ring buffers' sizes, bytes: points, ridges' indices, hollows.
const VERTEX_BYTES: u64 = (TRACK_POOL * EACH * std::mem::size_of::<RutVertex>()) as u64;
const RIDGE_BYTES: u64 = (TRACK_POOL * RIDGE_INDICES * 4) as u64;
const PATCH_BYTES: u64 = (SCOUR_POOL * PATCH_EACH * std::mem::size_of::<PatchVertex>()) as u64;
const MAP_BYTES: u64 = (PLOUGH_MAP.side * PLOUGH_MAP.side * 8) as u64;

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None }
}

fn uniform_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

/// The tracks shader's defines: the world's `defines`, and what the ruts read of the ground (`Ruts::new`): its puddles,
/// its snow's line, its PBR material layers.
fn track_defines(defines: &[&'static str], puddles: bool, snow_line: bool, pbr: bool) -> Vec<&'static str> {
    let mut defines = defines.to_vec();
    if puddles {
        defines.push("TRACK_POOLS");
    }
    if snow_line {
        defines.push("TRACK_SNOW_LINE");
    }
    if pbr {
        defines.push("TRACK_PBR");
    }
    defines
}

/// A ring's bind group layout's entries (tracks.wgsl group 1): the uniform, the tread, the noises, the ploughed snow's
/// map; the puddle map where the ground draws the puddles; with PBR material layers the sky and its sampler.
fn ring_entries(puddles: bool, pbr: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = vec![uniform_entry(), texture_entry(1), sampler_entry(2), texture_entry(3), texture_entry(4), sampler_entry(5), texture_entry(6), sampler_entry(7)];
    if puddles {
        entries.push(texture_entry(8));
    }
    if pbr {
        entries.push(wgpu::BindGroupLayoutEntry { ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, ..texture_entry(9) });
        entries.push(sampler_entry(10));
    }
    entries
}

/// The soft ground's map's indices: each piece one strip, from its left berm's foot to its right's (`SOFT_INDICES`).
fn soft_indices() -> Vec<u32> {
    (0..TRACK_POOL as u32)
        .flat_map(|p| {
            let o = p * EACH as u32;
            [o, o + 5, o + 11, o, o + 11, o + 6]
        })
        .collect()
}

impl Ruts {
    /// The ruts' pipelines and buffers for pictures of `format` (with its sRGB encoding, as the world draws) and
    /// `samples`, with the world's `defines`; `tread` the game's `TREAD` art, or none; `inputs` what they read of the
    /// ground.
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, shaders: &mut Shaders, view_layout: &wgpu::BindGroupLayout, defines: &[&'static str], format: wgpu::TextureFormat, samples: u32, tread: Option<(&[u8], u32)>, inputs: RutInputs) -> Result<Ruts, String> {
        let pbr = inputs.pbr_sky.is_some();
        let defines = track_defines(defines, inputs.puddles.is_some(), inputs.snow_line, pbr);
        let module = shaders.module(d, TRACKS, &defines)?;
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("tracks"), entries: &ring_entries(inputs.puddles.is_some(), pbr) });
        // The map's drawing reads only the uniform and the snow's grain: the map it draws is not bound while it draws.
        let writer_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ploughed snow"), entries: &[uniform_entry(), texture_entry(3), sampler_entry(5)] });
        let empty = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ploughed snow: no view"), entries: &[] });
        let no_view = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("ploughed snow: no view"), layout: &empty, entries: &[] });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("tracks"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        let writer_pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("ploughed snow"), bind_group_layouts: &[Some(&empty), Some(&writer_layout)], immediate_size: 0 });
        let rut_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Snorm8x4, 3 => Snorm16x2, 4 => Uint16x4];
        let rut_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<RutVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &rut_attrs })];
        let patch_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4, 4 => Float32];
        let patch_vb = [Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<PatchVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &patch_attrs })];
        // Its own colour plus what is there times its alpha (`OUTPUT`); the alpha left as it was.
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::SrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        // A ribbon's strips all face up, and a ridge is raised out of them: one of its faces seen from behind is hidden by
        // the ridge itself, and is left out (`FrontSide`). The hollows' lids are flat, and drawn from either side.
        let world = |label: &str, vs: &str, fs: &str, vb: &[Option<wgpu::VertexBufferLayout>], cull: Option<wgpu::Face>| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers: vb },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Ccw, cull_mode: cull, ..Default::default() },
                // three.js's polygonOffset(-2, -2): drawn over the ground it lies on.
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: -2, slope_scale: -2.0, clamp: 0.0 },
                }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let ruts = world("tracks", "vs_main", "fs_main", &rut_vb, Some(wgpu::Face::Back));
        let patches = world("snow scours", "vs_patch", "fs_patch", &patch_vb, None);
        // Into the map flat, from above, each number the larger of what is there and what is drawn.
        let max = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Max };
        let writer = |label: &str, vs: &str, fs: &str, vb: &[Option<wgpu::VertexBufferLayout>]| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&writer_pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers: vb },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: MAP_FORMAT, blend: Some(wgpu::BlendState { color: max, alpha: max }), write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            })
        };
        let plough = writer("ploughed snow", "vs_plough", "fs_plough", &rut_vb);
        let patch_plough = writer("ploughed snow: scours", "vs_patch_plough", "fs_patch_plough", &patch_vb);
        // With PBR material layers, the soft ground's map: flat, from above, the cut, the berm and the mud the larger of
        // what is there and what is drawn, the light the ground keeps multiplied by what is drawn (as the ribbons
        // darken it twice over where they cross). It reads the uniform and the tread.
        let soft = pbr.then(|| {
            let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("soft ground"), entries: &[uniform_entry(), texture_entry(1), sampler_entry(2)] });
            let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("soft ground"), bind_group_layouts: &[Some(&empty), Some(&layout)], immediate_size: 0 });
            let times = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::SrcAlpha, operation: wgpu::BlendOperation::Add };
            let writer = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("soft ground"),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_soft"), compilation_options: Default::default(), buffers: &rut_vb },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_soft"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: SOFT_FORMAT, blend: Some(wgpu::BlendState { color: max, alpha: times }), write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: crate::pipeline_cache::get(d),
            });
            let indices = wgpu::util::DeviceExt::create_buffer_init(d, &wgpu::util::BufferInitDescriptor { label: Some("soft ground"), contents: bytemuck::cast_slice(&soft_indices()), usage: wgpu::BufferUsages::INDEX });
            SoftMap { writer, indices, layout, view: None, id: 0 }
        });
        // Every piece's rut: the strip between its lid's edges.
        let rut_index: Vec<u32> = (0..TRACK_POOL as u32)
            .flat_map(|p| {
                let o = p * EACH as u32;
                [o + 2, o + 3, o + 9, o + 2, o + 9, o + 8]
            })
            .collect();
        let rut_indices = wgpu::util::DeviceExt::create_buffer_init(d, &wgpu::util::BufferInitDescriptor { label: Some("tracks"), contents: bytemuck::cast_slice(&rut_index), usage: wgpu::BufferUsages::INDEX });
        let patch_index: Vec<u32> = (0..SCOUR_POOL as u32)
            .flat_map(|q| {
                (0..(PATCH_SIDE - 1) as u32).flat_map(move |j| {
                    (0..(PATCH_SIDE - 1) as u32).flat_map(move |i| {
                        let a = q * PATCH_EACH as u32 + j * PATCH_SIDE as u32 + i;
                        let (b, c) = (a + 1, a + PATCH_SIDE as u32);
                        [a, b, c + 1, a, c + 1, c]
                    })
                })
            })
            .collect();
        let patch_indices = wgpu::util::DeviceExt::create_buffer_init(d, &wgpu::util::BufferInitDescriptor { label: Some("snow scours"), contents: bytemuck::cast_slice(&patch_index), usage: wgpu::BufferUsages::INDEX });
        let (texels, side) = tread_texels(tread);
        // Its smaller copies (`generateMipmaps`), so a track far off does not shimmer.
        let mips = tread_mips(&texels, side);
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("tread"),
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: mips.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, (px, s)) in mips.iter().enumerate() {
            q.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 4), rows_per_image: Some(*s) },
                wgpu::Extent3d { width: *s, height: *s, depth_or_array_layers: 1 },
            );
        }
        let tread_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("tread"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        // The noises and the puddle map as the ground reads them (ground.rs: repeating, filtered).
        let noise_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("tracks' noise"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        // The map: filtered, clamped at its edges (`ClampToEdgeWrapping`).
        let plough_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ploughed snow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let no_map = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("no ploughed snow"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: MAP_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        // The ground where a hollow goes down to it: the level's own colour, darkened wet. (tire-tracks.js reads
        // `meanTone`'s numbers as sRGB.)
        let tone = inputs.ground_tone.map(|c| crate::fog::srgb_to_linear(c) * 0.55);
        let resources = RingResources {
            tread: tex.create_view(&Default::default()),
            tread_sampler,
            grain: inputs.detail.clone(),
            cloud: inputs.cloud.clone(),
            noise_sampler,
            plough_sampler,
            no_map,
            puddles: inputs.puddles.cloned(),
            scour_ground: [tone[0], tone[1], tone[2], 0.0],
            // As the ground reads its sky (ground.rs).
            sky: inputs.pbr_sky.map(|v| {
                let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("tracks' sky"),
                    address_mode_u: wgpu::AddressMode::Repeat,
                    address_mode_v: wgpu::AddressMode::ClampToEdge,
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    mipmap_filter: wgpu::MipmapFilterMode::Linear,
                    ..Default::default()
                });
                (v.clone(), sampler)
            }),
        };
        let soft_layout = soft.as_ref().map(|s| &s.layout);
        let race = gpu_ring(d, &layout, &writer_layout, soft_layout, &resources, None);
        let soft_bytes = if soft.is_some() { (TRACK_POOL * SOFT_INDICES * 4) as u64 } else { 0 };
        let bytes = VERTEX_BYTES + RIDGE_BYTES + PATCH_BYTES + (rut_index.len() * 4 + patch_index.len() * 4) as u64 + texels.len() as u64 + soft_bytes;
        Ok(Ruts { ruts, patches, plough, patch_plough, rut_indices, patch_indices, layout, writer_layout, no_view, resources, map: None, soft, race, film: None, bytes })
    }

    /// A replay's film opens with a ring of its own (`open`), let go as it closes; the race's is kept. The maps are drawn
    /// afresh from the ring then shown.
    pub fn film(&mut self, d: &wgpu::Device, open: bool) {
        self.film = open.then(|| gpu_ring(d, &self.layout, &self.writer_layout, self.soft.as_ref().map(|s| &s.layout), &self.resources, self.map.as_ref()));
        self.race.clock.forget();
        self.race.soft_clock.forget();
    }

    /// Once a frame before the world's pass (`update`): what was laid since the last frame goes to the GPU, into the
    /// race's ring or with `film` the replay's, and the ploughed snow's map is drawn again from the ring shown when it
    /// must be (`createPloughMap`'s `draw`).
    pub fn update(&mut self, d: &wgpu::Device, q: &wgpu::Queue, ring: &mut RutRing, f: &RutFrame, film: bool) {
        let shown = film == self.film.is_some();
        let Some(gpu) = (if film { self.film.as_mut() } else { Some(&mut self.race) }) else { return };
        let stride = std::mem::size_of::<RutVertex>() * EACH;
        for (at, points, ridges) in ring.take_dirty() {
            q.write_buffer(&gpu.vertices, (at * stride) as u64, bytemuck::cast_slice(&points));
            q.write_buffer(&gpu.ridges, (at * RIDGE_INDICES * 4) as u64, bytemuck::cast_slice(&ridges));
        }
        let patch_stride = std::mem::size_of::<PatchVertex>() * PATCH_EACH;
        for (at, points) in ring.take_patches() {
            q.write_buffer(&gpu.patches, (at * patch_stride) as u64, bytemuck::cast_slice(&points));
        }
        gpu.pieces = ring.pieces();
        gpu.ridged = ring.ridges();
        gpu.patch_count = ring.patches();
        // The map is drawn while any rut in the ring ploughs the snow, or any hollow is there; and only from the ring shown.
        let laid = ring.take_ploughed_at().iter().any(|p| gpu.clock.covers(p[0], p[1], p[2]));
        let eye = f.eye.filter(|_| shown);
        let on = eye.is_some() && f.snow_down > 0.0 && ring.ploughs();
        let corner = gpu.clock.draw(eye.unwrap_or_default(), on, f.dt, laid, f.lite);
        if let Some(c) = corner {
            gpu.corner = c;
        }
        // With PBR material layers, the soft ground's map the same way, while any rut in the ring lies in soft ground.
        let soft_laid = ring.take_soft_at();
        let mut soft_corner = None;
        if self.soft.is_some() {
            let laid = soft_laid.iter().any(|p| gpu.soft_clock.covers(p[0], p[1], p[2]));
            soft_corner = gpu.soft_clock.draw(eye.unwrap_or_default(), eye.is_some() && ring.softens(), f.dt, laid, f.lite);
            if let Some(c) = soft_corner {
                gpu.soft_corner = c;
            }
        }
        let u = TracksUniform {
            ring: [ring.head() as f32, f.snow_down, TRACK_FADE_FT[0] as f32, TRACK_FADE_FT[1] as f32],
            more: [f.ice as u8 as f32, TRACK_POOL as f32, TRACK_FADE_PIECES as f32, f.filled],
            plough: [gpu.corner[0] as f32, gpu.corner[1] as f32, gpu.clock.drawn() as u8 as f32, (1.0 / PloughMapClock::WIDTH_FT) as f32],
            scour: [ring.patch_head() as f32, SCOUR_POOL as f32, PATCH_FADE as f32, 0.0],
            scour_ground: self.resources.scour_ground,
            soft: soft_at(gpu),
            sky_cap: f.sky_cap,
        };
        q.write_buffer(&gpu.uniform, 0, bytemuck::bytes_of(&u));
        if corner.is_some() {
            self.draw_map(d, q, film);
        }
        if soft_corner.is_some() {
            self.draw_soft_map(d, q, film);
        }
    }

    /// With PBR material layers, the soft ground's map once it has been made, for the ground to read (ground.rs
    /// `Ground::set_ruts`), and its number (another map, another number).
    pub fn soft_map(&self) -> Option<(&wgpu::TextureView, u64)> {
        self.soft.as_ref().and_then(|s| s.view.as_ref().map(|v| (v, s.id)))
    }

    /// Where the soft ground's map lies as it was last drawn from the ring shown (the film's while a replay plays): its
    /// corner (scene x, z), 1 while it is drawn, 1 over its width (feet).
    pub fn soft_uniform(&self) -> [f32; 4] {
        soft_at(self.film.as_ref().unwrap_or(&self.race))
    }

    /// Draw the soft ground's map from the race's ring or with `film` the replay's: made the first time, cleared to
    /// untouched ground, then every piece in soft ground off a deck. Its own submission, before the frame's.
    fn draw_soft_map(&mut self, d: &wgpu::Device, q: &wgpu::Queue, film: bool) {
        let Some(soft) = self.soft.as_mut() else { return };
        if soft.view.is_none() {
            let side = PLOUGH_MAP.side;
            soft.view = Some(
                d.create_texture(&wgpu::TextureDescriptor {
                    label: Some("soft ground"),
                    size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: SOFT_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default()),
            );
            soft.id = NEXT_SOFT_MAP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.bytes += SOFT_MAP_BYTES;
        }
        let Some(soft) = self.soft.as_ref() else { return };
        let Some(gpu) = (if film { self.film.as_ref() } else { Some(&self.race) }) else { return };
        let (Some(view), Some(group)) = (soft.view.as_ref(), gpu.soft_group.as_ref()) else { return };
        let mut encoder = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("soft ground") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("soft ground"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.no_view, &[]);
            pass.set_bind_group(1, group, &[]);
            pass.set_pipeline(&soft.writer);
            pass.set_vertex_buffer(0, gpu.vertices.slice(..));
            pass.set_index_buffer(soft.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..(gpu.pieces * SOFT_INDICES) as u32, 0, 0..1);
        }
        crate::queue_gate::submit(q, [encoder.finish()]);
    }

    /// The map made the first time it is drawn, and every ring's bind group then reading it.
    fn map(&mut self, d: &wgpu::Device) -> wgpu::TextureView {
        if let Some(m) = &self.map {
            return m.clone();
        }
        let side = PLOUGH_MAP.side;
        let view = d
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("ploughed snow"),
                size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: MAP_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        self.race.group = ring_group(d, &self.layout, &self.resources, &self.race.uniform, Some(&view));
        if let Some(f) = self.film.as_mut() {
            f.group = ring_group(d, &self.layout, &self.resources, &f.uniform, Some(&view));
        }
        self.bytes += MAP_BYTES;
        self.map = Some(view.clone());
        view
    }

    /// Draw the map from the race's ring or with `film` the replay's: cleared, then every piece's rut, every ridge while
    /// any piece has them, and every hollow (`createPloughMap`'s `draw`). Its own submission, before the frame's.
    fn draw_map(&mut self, d: &wgpu::Device, q: &wgpu::Queue, film: bool) {
        let map = self.map(d);
        let Some(gpu) = (if film { self.film.as_ref() } else { Some(&self.race) }) else { return };
        let mut encoder = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("ploughed snow") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ploughed snow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &map,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.no_view, &[]);
            pass.set_bind_group(1, &gpu.writer_group, &[]);
            pass.set_pipeline(&self.plough);
            pass.set_vertex_buffer(0, gpu.vertices.slice(..));
            pass.set_index_buffer(self.rut_indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..(gpu.pieces * RUT_INDICES) as u32, 0, 0..1);
            if gpu.ridged {
                pass.set_index_buffer(gpu.ridges.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..(gpu.pieces * RIDGE_INDICES) as u32, 0, 0..1);
            }
            if gpu.patch_count > 0 {
                pass.set_pipeline(&self.patch_plough);
                pass.set_vertex_buffer(0, gpu.patches.slice(..));
                pass.set_index_buffer(self.patch_indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..(gpu.patch_count * PATCH_INDICES) as u32, 0, 0..1);
            }
        }
        crate::queue_gate::submit(q, [encoder.finish()]);
    }

    /// The ruts, their ridges while any piece has them, and the hollows' lids into the world's pass (the film's while a
    /// replay plays, else the race's); `view_group` the world's view bind group. Returns the triangles and the draws.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, view_group: &wgpu::BindGroup) -> (u64, u32) {
        let gpu = self.film.as_ref().unwrap_or(&self.race);
        pass.set_pipeline(&self.ruts);
        pass.set_bind_group(0, view_group, &[]);
        pass.set_bind_group(1, &gpu.group, &[]);
        pass.set_vertex_buffer(0, gpu.vertices.slice(..));
        pass.set_index_buffer(self.rut_indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..(gpu.pieces * RUT_INDICES) as u32, 0, 0..1);
        let (mut triangles, mut draws) = ((gpu.pieces * RUT_INDICES / 3) as u64, 1);
        if gpu.ridged {
            pass.set_index_buffer(gpu.ridges.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..(gpu.pieces * RIDGE_INDICES) as u32, 0, 0..1);
            triangles += (gpu.pieces * RIDGE_INDICES / 3) as u64;
            draws += 1;
        }
        if gpu.patch_count > 0 {
            pass.set_pipeline(&self.patches);
            pass.set_vertex_buffer(0, gpu.patches.slice(..));
            pass.set_index_buffer(self.patch_indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..(gpu.patch_count * PATCH_INDICES) as u32, 0, 0..1);
            triangles += (gpu.patch_count * PATCH_INDICES / 3) as u64;
            draws += 1;
        }
        (triangles, draws)
    }
}

/// A ring's bind group over the shared tread, noises and pools, and the map where it has been made.
fn ring_group(d: &wgpu::Device, layout: &wgpu::BindGroupLayout, r: &RingResources, uniform: &wgpu::Buffer, map: Option<&wgpu::TextureView>) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&r.tread) },
        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&r.tread_sampler) },
        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&r.grain) },
        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&r.cloud) },
        wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&r.noise_sampler) },
        wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(map.unwrap_or(&r.no_map)) },
        wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::Sampler(&r.plough_sampler) },
    ];
    if let Some(p) = &r.puddles {
        entries.push(wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(p) });
    }
    if let Some((sky, sampler)) = &r.sky {
        entries.push(wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(sky) });
        entries.push(wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::Sampler(sampler) });
    }
    d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("tracks"), layout, entries: &entries })
}

/// The soft ground's map as a ring last drew it (`TracksUniform::soft`): its corner (scene x, z), 1 while it is drawn, 1
/// over its width (feet).
fn soft_at(gpu: &GpuRing) -> [f32; 4] {
    [gpu.soft_corner[0] as f32, gpu.soft_corner[1] as f32, gpu.soft_clock.drawn() as u8 as f32, (1.0 / PloughMapClock::WIDTH_FT) as f32]
}

/// A ring's buffers and bind groups (`Ruts::new`, `Ruts::film`); `soft_layout` the soft ground's map's drawing's, with
/// PBR material layers.
fn gpu_ring(d: &wgpu::Device, layout: &wgpu::BindGroupLayout, writer_layout: &wgpu::BindGroupLayout, soft_layout: Option<&wgpu::BindGroupLayout>, r: &RingResources, map: Option<&wgpu::TextureView>) -> GpuRing {
    let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let vertices = buffer("tracks", VERTEX_BYTES, wgpu::BufferUsages::VERTEX);
    let ridges = buffer("tracks' ridges", RIDGE_BYTES, wgpu::BufferUsages::INDEX);
    let patches = buffer("snow scours", PATCH_BYTES, wgpu::BufferUsages::VERTEX);
    let uniform = buffer("tracks", std::mem::size_of::<TracksUniform>() as u64, wgpu::BufferUsages::UNIFORM);
    let group = ring_group(d, layout, r, &uniform, map);
    let writer_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ploughed snow"),
        layout: writer_layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&r.grain) },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&r.noise_sampler) },
        ],
    });
    let soft_group = soft_layout.map(|layout| {
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("soft ground"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&r.tread) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&r.tread_sampler) },
            ],
        })
    });
    GpuRing { vertices, ridges, patches, uniform, group, writer_group, pieces: 1, ridged: false, patch_count: 0, clock: PloughMapClock::default(), corner: [0.0; 2], soft_group, soft_clock: PloughMapClock::default(), soft_corner: [0.0; 2] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::particles::{PLOUGH, RUT};
    use omc_rules::ploughed_snow::{CREST_FT, FOOT_FT, LID_FT, LID_RAISE, RIM_MOST};
    use omc_rules::snow_cover::SNOW_LINE;
    use omc_rules::snow_scour::SCOUR;

    fn level(_: f64, _: f64, _: f64) -> f64 {
        10.0
    }
    fn dry(_: f64, _: f64, _: f64) -> bool {
        false
    }
    fn bare(_: f64, _: f64, _: f64) -> f64 {
        0.0
    }
    fn ground(_: f64, _: f64, _: f64) -> bool {
        false
    }

    #[test]
    fn a_point_is_36_bytes_and_a_hollows_56() {
        assert_eq!(std::mem::size_of::<RutVertex>(), 36);
        assert_eq!(std::mem::size_of::<PatchVertex>(), 56);
        assert_eq!(PATCH_INDICES, 54);
    }

    #[test]
    fn a_straight_track_is_drawn_on_up_to_15_ft_and_a_bend_begins_a_piece() {
        let (h, s, ice) = (level, bare, dry);
        let g = RutGround { ground: &h, snow_depth: &s, on_ice: &ice, off_ground: &ground };
        let mut ring = RutRing::default();
        let mut st = ring.strip();
        for k in 0..=20 {
            ring.lay(&mut st, 0.0, k as f64, TrackKind::Dust, 1.0, 12.0, 1.0, &g);
        }
        // 20 ft in a straight line: one piece drawn on to 15 ft (from 0, laid at 3), then a second.
        assert_eq!(ring.head(), 2);
        let dirty = ring.take_dirty();
        assert_eq!(dirty.len(), 2);
        let (_, first, ridges) = dirty.iter().find(|d| d.0 == 0).unwrap();
        // The far edge's left lid point (off snow, the rut's left edge).
        assert!((first[8].pos[2] + 15.0).abs() < 1e-4, "{:?}", first[8].pos);
        assert_eq!(first[2].uv[0], 0.0);
        assert_eq!(first[3].uv[0], 1.0);
        assert_eq!(first[2].lie[1], 127);
        // Off snow: no ridges, nothing ploughed, the ridges' indices all one point.
        assert!(ridges.iter().all(|&i| i == 2));
        assert!(!ring.ridges() && !ring.ploughs());
        // A bend begins a new piece every step.
        for k in 0..6 {
            ring.lay(&mut st, (k as f64 * 0.9).powi(2), 21.0 + 3.0 * k as f64, TrackKind::Dust, 1.0, 12.0, 1.0, &g);
        }
        assert!(ring.head() >= 5);
    }

    #[test]
    fn a_jump_or_a_ledge_breaks_the_strip() {
        let (h, s, ice) = (level, bare, dry);
        let g = RutGround { ground: &h, snow_depth: &s, on_ice: &ice, off_ground: &ground };
        let mut ring = RutRing::default();
        let mut st = ring.strip();
        ring.lay(&mut st, 0.0, 0.0, TrackKind::Mud, 1.0, 12.0, 1.0, &g);
        ring.lay(&mut st, 0.0, 30.0, TrackKind::Mud, 1.0, 12.0, 1.0, &g);
        assert_eq!(ring.head(), 0);
        let ledge = |x: f64, _: f64, _: f64| if x.abs() > 1.0 { 20.0 } else { 10.0 };
        let g = RutGround { ground: &ledge, snow_depth: &s, on_ice: &ice, off_ground: &ground };
        ring.lay(&mut st, 0.0, 34.0, TrackKind::Mud, 1.0, 12.0, 1.0, &g);
        assert_eq!(ring.head(), 0);
        RutRing::lift(&mut st);
        assert_eq!(ring.pieces(), 1, "the ring's first place is drawn from the start");
    }

    #[test]
    fn a_rut_in_deep_snow_has_ridges_and_ploughs_it() {
        let (h, ice) = (level, dry);
        let deep = |_: f64, _: f64, _: f64| 1.2;
        let g = RutGround { ground: &h, snow_depth: &deep, on_ice: &ice, off_ground: &ground };
        let mut ring = RutRing::default();
        let mut st = ring.strip();
        for k in 0..=4 {
            ring.lay(&mut st, 0.0, k as f64 * 3.0, TrackKind::Snow, 0.8, 12.0, 1.0, &g);
        }
        assert!(ring.head() >= 1);
        assert!(ring.ridges() && ring.ploughs());
        let ploughed = ring.take_ploughed_at();
        assert!(!ploughed.is_empty() && ploughed.iter().all(|p| p[2] == PLOUGH_MAP.redraw_ft + TRACK_LONGEST_FT));
        let (q, points, ridges) = ring.take_dirty().into_iter().find(|d| d.0 == 0).unwrap();
        // Six points across, a ridge's foot to the other's: the ridges outside the rut's own width, the lid inside it.
        assert!(points[0].uv[0] < 0.0 && points[5].uv[0] > 1.0 && points[2].uv[0] > 0.0 && points[3].uv[0] < 1.0);
        // Going along +z, its left is game -x: the left foot `FOOT_FT` out.
        assert!((points[0].pos[0] as f64 + FOOT_FT).abs() < 1e-5 && (points[2].pos[0] as f64 + LID_FT).abs() < 1e-5);
        assert_eq!(points[0].lie[3], -127);
        assert_eq!(points[1].lie[3], -64);
        assert_eq!(points[2].lie[3], 0);
        assert_eq!(points[5].lie[3], 127);
        // The bare ground's height, the snow's settled depth and how hard it pressed, in ten-thousandths.
        assert_eq!(points[0].pos[1], 10.0);
        assert_eq!(points[0].mark, [TrackKind::Snow as u16, 8000, 12000, 0]);
        // The way across, scene x and z: to the track's right, which is game +x.
        assert_eq!(points[0].across, [-32767, 0].map(|v: i16| -v));
        // Its ridges: four strips, from the near edge to the far one.
        let o = (q * EACH) as u32;
        assert_eq!(&ridges[..6], &[o, o + 1, o + 7, o, o + 7, o + 6]);
        assert_eq!(&ridges[18..], &[o + 4, o + 5, o + 11, o + 4, o + 11, o + 10]);
        // Snow too thin to plough: ridged all the same (the shader leaves thin snow flat), but no map.
        let thin = |_: f64, _: f64, _: f64| 0.05;
        let g = RutGround { ground: &h, snow_depth: &thin, on_ice: &ice, off_ground: &ground };
        let mut ring = RutRing::default();
        let mut st = ring.strip();
        for k in 0..=4 {
            ring.lay(&mut st, 0.0, k as f64 * 3.0, TrackKind::Snow, 1.0, 12.0, 1.0, &g);
        }
        assert!(ring.ridges() && !ring.ploughs() && ring.take_ploughed_at().is_empty());
    }

    #[test]
    fn a_hollow_is_laid_with_a_lid_and_its_drag_lidded_every_few_feet() {
        let (h, ice) = (level, dry);
        let deep = |_: f64, _: f64, _: f64| 1.5;
        let g = RutGround { ground: &h, snow_depth: &deep, on_ice: &ice, off_ground: &ground };
        let mut ring = RutRing::default();
        let mut chain = ScourChain::default();
        let shape = Scour { x: 50.0, z: 80.0, angle: 0.0, half_length_ft: 6.0, half_width_ft: 3.5, depth_ft: 0.6, drag: None };
        ring.scour(&shape, 12.0, &mut chain, &g);
        assert_eq!((ring.patch_head(), ring.patches()), (1, 1));
        assert!(ring.ploughs(), "the map is wanted once a hollow is laid");
        assert_eq!(chain.lid, Some([50.0, 80.0]));
        // Dragged on half a foot: no lid of its own, under the last one's.
        let on = Scour { z: 80.5, drag: Some([0.0, 1.0]), ..shape };
        ring.scour(&on, 12.0, &mut chain, &g);
        let patches = ring.take_patches();
        assert_eq!(patches.len(), 2);
        let first = &patches[0].1;
        assert!(first.iter().all(|p| p.lid == 1.0 && p.pos[1] == 10.0 && p.shape == [6.0, 3.5, 0.6, 1.5]));
        assert!(patches[1].1.iter().all(|p| p.lid == 0.0 && p.drag == [0.0, -1.0, 1.0, 0.0]));
        // Its corners out to the rim's foot, game z mirrored.
        assert!((first[0].pos[2] as f64 + 80.0 - 6.0 - omc_rules::ploughed_snow::PATCH_REACH_FT).abs() < 1e-4);
        let at = ring.take_ploughed_at();
        assert_eq!(at.len(), 2);
        assert!((at[0][2] - PLOUGH_MAP.redraw_ft - patch_reach_ft(&shape, true)).abs() < 1e-12);
    }

    /// The numbers tracks.wgsl writes out are the rules' (`const NAME: f32 = value;`).
    #[test]
    fn the_shader_has_the_rules_numbers() {
        let src = crate::shader::TRACKS.1;
        let get = |name: &str| -> f64 {
            let key = format!("const {name}: ");
            let line = src.lines().find(|l| l.starts_with(&key)).unwrap_or_else(|| panic!("no {name}"));
            let value = line.split('=').nth(1).unwrap().trim().trim_end_matches(';');
            value.trim_end_matches('u').parse().unwrap_or_else(|_| panic!("{name}: {value}"))
        };
        let close = |name: &str, want: f64| assert!((get(name) - want).abs() < 1e-6, "{name}: {} against {want}", get(name));
        close("LIFT_FT", 0.06);
        close("EACH", EACH as f64);
        close("PATCH_EACH", PATCH_EACH as f64);
        close("MARK_SCALE", MARK_SCALE);
        close("EARTH_0", RUT.earth[0]);
        close("EARTH_1", RUT.earth[1]);
        close("MUD_0", RUT.mud[0]);
        close("MUD_1", RUT.mud[1]);
        close("WALL", RUT.wall);
        close("RUBBER", RUT.rubber);
        close("THIN_SNOW_0", RUT.thin_snow_ft[0]);
        close("THIN_SNOW_1", RUT.thin_snow_ft[1]);
        close("UNDER_WATER_0", RUT.under_water[0]);
        close("UNDER_WATER_1", RUT.under_water[1]);
        close("UNDER_WATER_FT", RUT.under_water_ft);
        close("TRACK_WIDTH_FT", TRACK_WIDTH_FT);
        close("TREAD_REPEAT_FT", TREAD_REPEAT_FT);
        close("PACKED_FT", PLOUGH.packed_ft);
        close("PACKED", PLOUGH.packed);
        close("BERM", PLOUGH.berm);
        close("BERM_FT", PLOUGH.berm_ft);
        close("WALL_LEAN", PLOUGH.wall_lean);
        close("LIP_FT", PLOUGH.lip_ft);
        close("TEXEL_FT", PLOUGH_MAP.texel_ft);
        close("CLUMPS_0", PLOUGH_MAP.clumps[0]);
        close("CLUMPS_1", PLOUGH_MAP.clumps[1]);
        close("RIM_FT", PLOUGH_MAP.rim_ft);
        close("RAGGED_FT", PLOUGH_MAP.ragged_ft);
        close("SHOULDER_FT", PLOUGH_MAP.shoulder_ft);
        close("STEPS", PLOUGH_MAP.steps as f64);
        close("REFINE", PLOUGH_MAP.refine as f64);
        close("REACH_FT", PLOUGH_MAP.reach_ft);
        close("EDGE", PLOUGH_MAP.edge);
        close("WALL_LIT", PLOUGH_MAP.wall_lit);
        close("CREST_FT", CREST_FT);
        close("LID_FT", LID_FT);
        close("FOOT_FT", FOOT_FT);
        close("RIM_MOST", RIM_MOST);
        close("LID_RAISE", LID_RAISE);
        close("SCOUR_ROUND_FT", SCOUR.round_ft);
        close("SCOUR_FLOOR_FT", SCOUR.floor_ft);
        close("SCOUR_RIM", SCOUR.rim);
        close("SCOUR_RIM_FT", SCOUR.rim_ft);
        close("SCOUR_PILE", SCOUR.pile);
        close("SHOWS_FROM_FT", SNOW_LINE.shows_from_ft);
        close("SHOWS_TO_FT", SNOW_LINE.shows_to_ft);
        close("WANDER_FT", SNOW_LINE.wander_ft);
        close("FRAY_FT", SNOW_LINE.fray_ft);
        close("FRAY_DEPTH_FT", SNOW_LINE.fray_depth_ft);
        close("SOFT_DEPTH_FT", SNOW_LINE.soft_depth_ft);
        close("CREEPS_UNTIL", SNOW_LINE.creeps_until);
        close("ON_ICE", ON_ICE as f64);
        close("OFF_GROUND", OFF_GROUND as f64);
        use omc_rules::pbr_ruts::{PRESS_MOST, SNOW_PBR, SOFT_MAP};
        close("SOFT_DUST_FT", SOFT_RUT.dust_ft);
        close("SOFT_MUD_FT", SOFT_RUT.mud_ft);
        close("SOFT_DUST_BERM", SOFT_RUT.dust_berm);
        close("SOFT_MUD_BERM", SOFT_RUT.mud_berm);
        close("SOFT_SHOULDER", SOFT_RUT.shoulder);
        close("SOFT_BERM_REACH", SOFT_RUT.berm_reach);
        close("SOFT_BERM_PEAK", SOFT_RUT.berm_peak);
        close("PRESS_MOST", PRESS_MOST);
        close("SOFT_CUT_FT", SOFT_MAP.cut_ft);
        close("SOFT_BERM_FT", SOFT_MAP.berm_ft);
        close("SNOW_ROUGHNESS", SNOW_PBR.roughness);
        close("SNOW_CLEARCOAT", SNOW_PBR.clearcoat);
        close("SNOW_CLEARCOAT_ROUGHNESS", SNOW_PBR.clearcoat_roughness);
        close("SNOW_F0", SNOW_PBR.f0());
        // The soft ground's map is the ploughed snow's reach in four bytes a texel.
        assert_eq!(SOFT_MAP.side, PLOUGH_MAP.side);
        assert_eq!(SOFT_FORMAT.block_copy_size(None), Some(4));
        assert_eq!(SOFT_MAP_BYTES, (PLOUGH_MAP.side * PLOUGH_MAP.side * 4) as u64);
    }

    /// Within the soft ground's map the map holds the trench and the darkening between the lugs, and the ribbon draws
    /// the lugs over it (pbr_ruts.rs `soft_dark`, `lug_dark`): the map never reads the tread, and the ribbon is drawn
    /// there still, darkening what the ground left of its own darkening.
    #[test]
    fn within_the_soft_map_the_ribbon_draws_only_the_lugs() {
        let src = crate::shader::TRACKS.1;
        // A function ends at the first brace in the first column. Windows checks the shader out with CRLF, so the
        // search stops at the brace and asks nothing of the line's end.
        let body = |name: &str| -> &str {
            let at = src.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("no {name}"));
            &src[at..at + src[at..].find("\n}").unwrap_or_else(|| panic!("no end to {name}"))]
        };
        let soft = body("fs_soft");
        assert!(!soft.contains("tread"), "the map holds no lugs");
        assert!(soft.contains("let floor_share = select(EARTH_0, MUD_0, i.cut.w > 0.0);"));
        assert!(soft.contains("dark = min((floor_in * floor_share + WALL * walls) * i.cut.z, 0.9);"));
        assert!(soft.contains("cut = i.cut.x * trench;"));
        let ribbon = body("fs_main");
        assert!(!ribbon.contains("return vec4<f32>(0.0, 0.0, 0.0, 1.0);"), "the ribbon is drawn within the map");
        assert!(ribbon.contains("let ground_dark = min((floor_in * shares.x + WALL * (left + right)) * press, 0.9) * given;"));
        assert!(ribbon.contains("dark = max(dark - ground_dark, 0.0) / (1.0 - ground_dark);"));
        // That is the rules' split, in the ribbon's own terms.
        let (ribbon_dark, ground) = (omc_rules::pbr_ruts::ribbon_dark(TrackKind::Mud, 0.5, 1.0, 1.0), omc_rules::pbr_ruts::soft_dark(TrackKind::Mud, 0.5, 1.0));
        assert!((omc_rules::pbr_ruts::lug_dark(ribbon_dark, ground) - (ribbon_dark - ground) / (1.0 - ground)).abs() < 1e-12);
    }

    /// Without PBR material layers the ruts are drawn as they always were: the same defines and bind group layout, and a
    /// rut in soft ground drawn from its edges alone with no ridges. With them, the soft ground's map and the sky besides.
    #[test]
    fn without_pbr_the_ruts_are_drawn_as_before() {
        assert_eq!(track_defines(&["NATURAL_LIGHT"], true, true, false), ["NATURAL_LIGHT", "TRACK_POOLS", "TRACK_SNOW_LINE"]);
        assert!(track_defines(&[], false, false, false).is_empty());
        assert_eq!(track_defines(&[], false, false, true), ["TRACK_PBR"]);
        let bindings = |puddles: bool, pbr: bool| ring_entries(puddles, pbr).iter().map(|e| e.binding).collect::<Vec<_>>();
        assert_eq!(bindings(false, false), (0..=7).collect::<Vec<u32>>());
        assert_eq!(bindings(true, false), (0..=8).collect::<Vec<u32>>());
        assert_eq!(bindings(true, true), (0..=10).collect::<Vec<u32>>());
        // The ribbon is drawn from points 2, 3, 8 and 9 of each piece (`Ruts::new`'s indices), its ridges not at all,
        // whatever lies outside it.
        let (h, s, ice) = (level, bare, dry);
        let g = RutGround { ground: &h, snow_depth: &s, on_ice: &ice, off_ground: &ground };
        for kind in [TrackKind::Dust, TrackKind::Mud] {
            let mut ring = RutRing::default();
            let mut st = ring.strip();
            for k in 0..=3 {
                ring.lay(&mut st, 0.0, k as f64 * 3.0, kind, 1.0, 12.0, 1.0, &g);
            }
            let (q, points, ridges) = ring.take_dirty().into_iter().find(|d| d.0 == 0).unwrap();
            assert!(ridges.iter().all(|&i| i == (q * EACH) as u32 + 2));
            // Going along +z its left edge is game -x: the edges half the track's width out, at 0 and 1 across.
            for (k, x, u) in [(2, -1.35, 0.0), (3, 1.35, 1.0), (8, -1.35, 0.0), (9, 1.35, 1.0)] {
                assert!((points[k].pos[0] as f64 - x).abs() < 1e-5 && points[k].uv[0] == u, "{kind:?} {k}: {:?}", points[k]);
                assert_eq!(points[k].mark, [kind as u16, 10000, 0, 0]);
                assert_eq!(points[k].pos[1], 10.0);
            }
            // Its outer points, which nothing draws off the snow but the soft ground's map, at its berms' feet.
            let foot = 1.35 + TRACK_WIDTH_FT * SOFT_RUT.berm_reach;
            for (k, x) in [(0, -foot), (1, -foot), (4, foot), (5, foot), (6, -foot), (11, foot)] {
                assert!((points[k].pos[0] as f64 - x).abs() < 1e-4 && points[k].uv[0] as f64 == SOFT_ACROSS_U[k % 6] as f32 as f64, "{k}: {:?}", points[k]);
            }
        }
        // A rut on hard ground keeps the outer points on its edges.
        let mut ring = RutRing::default();
        let mut st = ring.strip();
        for k in 0..=3 {
            ring.lay(&mut st, 0.0, k as f64 * 3.0, TrackKind::Rubber, 1.0, 12.0, 1.0, &g);
        }
        let (_, points, _) = ring.take_dirty().into_iter().find(|d| d.0 == 0).unwrap();
        assert!(points[0].pos == points[2].pos && points[5].pos == points[3].pos && points[0].uv[0] == ACROSS_U[0] as f32);
        assert!(!ring.softens() && ring.take_soft_at().is_empty());
    }

    #[test]
    fn a_rut_in_soft_ground_off_a_deck_wants_the_soft_grounds_map() {
        let (h, s, ice) = (level, bare, dry);
        let g = RutGround { ground: &h, snow_depth: &s, on_ice: &ice, off_ground: &ground };
        let mut ring = RutRing::default();
        let mut st = ring.strip();
        for k in 0..=3 {
            ring.lay(&mut st, 0.0, k as f64 * 3.0, TrackKind::Mud, 1.0, 12.0, 1.0, &g);
        }
        assert!(ring.softens() && !ring.ploughs());
        let at = ring.take_soft_at();
        assert!(!at.is_empty() && at.iter().all(|p| p[2] == PLOUGH_MAP.redraw_ft + TRACK_LONGEST_FT));
        assert!(ring.take_soft_at().is_empty(), "taken");
        // On a bridge's deck, or on terrain left undrawn, it is flagged and stays a ribbon: the map is not wanted for it.
        let deck = |_: f64, _: f64, _: f64| true;
        let g = RutGround { ground: &h, snow_depth: &s, on_ice: &ice, off_ground: &deck };
        let mut ring = RutRing::default();
        let mut st = ring.strip();
        for k in 0..=3 {
            ring.lay(&mut st, 0.0, k as f64 * 3.0, TrackKind::Dust, 1.0, 12.0, 1.0, &g);
        }
        assert!(!ring.softens() && ring.take_soft_at().is_empty());
        let (_, points, _) = ring.take_dirty().into_iter().find(|d| d.0 == 0).unwrap();
        assert!(points.iter().all(|p| p.mark[3] == OFF_GROUND));
        // On the ice: its own flag, as before.
        let wet = |_: f64, _: f64, _: f64| true;
        let g = RutGround { ground: &h, snow_depth: &s, on_ice: &wet, off_ground: &ground };
        let mut ring = RutRing::default();
        let mut st = ring.strip();
        for k in 0..=3 {
            ring.lay(&mut st, 0.0, k as f64 * 3.0, TrackKind::Ice, 1.0, 12.0, 1.0, &g);
        }
        let (_, points, _) = ring.take_dirty().into_iter().find(|d| d.0 == 0).unwrap();
        assert!(points.iter().all(|p| p.mark[3] == ON_ICE) && !ring.softens());
        // One strip a piece, from the left berm's foot to the right's.
        assert_eq!(&soft_indices()[6..12], &[12, 17, 23, 12, 23, 18]);
        assert_eq!(soft_indices().len(), TRACK_POOL * SOFT_INDICES);
    }

    #[test]
    fn the_tread_without_art_is_chevrons() {
        let (t, side) = tread_texels(None);
        assert_eq!(side, 64);
        assert!(t.chunks(4).any(|p| p[0] == 255) && t.chunks(4).any(|p| p[0] == 0));
    }
}
