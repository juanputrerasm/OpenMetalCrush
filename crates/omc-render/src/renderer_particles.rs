//! "Rich particles" in the renderer (docs/RENDER_HOOKS.md, "The particles and the lamps"): the particles' and the ruts'
//! pipelines made for a race (OpenMTM2 `src/render/scenery.js` `particles`, `src/render/tire-effects.js`), the frame's
//! particles and new ruts sent to the GPU, and the replay's sun shadows held back (`src/ui/screens/replay.js`: with
//! "Replay effects" off a replay is drawn with no sun shadows). The draws themselves are in `Renderer::render`: the ruts
//! in the world's pass after what is seen through, the particles after the lamps and before the passes over the picture.

use super::*;
use crate::particle_pool::ParticlePool;
use crate::particles::{ParticleTarget, Particles};
use crate::tire_tracks::{RutFrame, RutInputs, RutRing, Ruts};

impl Renderer {
    /// Makes the particles' and the ruts' pipelines for the loaded track while "Rich particles" is on (and `wanted`: not
    /// for a fly-by), and the scene's depth readable for them; otherwise lets them go (the picture as it was). Called as
    /// the race loads, after `load_track`. `tread` is the game's `TREAD` art (RGBA, its side), or none.
    pub fn load_particles(&mut self, wanted: bool, tread: Option<(&[u8], u32)>) {
        self.particles = None;
        self.ruts = None;
        // The ground lets go of the soft ground's map the ruts drew (PBR material layers).
        if let Some(g) = self.track.as_mut().and_then(|t| t.ground.as_mut()) {
            g.set_ruts(&self.device, None, [0.0; 4]);
        }
        let on = wanted && self.visuals.on.particles && self.track.is_some();
        if self.depth_read != on {
            self.depth_read = on;
            self.depth = depth_view_read(&self.device, self.config.width, self.config.height, on);
        }
        if !on {
            return;
        }
        if let Some(p) = self.post.as_mut() {
            p.read_depth();
        }
        let surface = self.config.format;
        let target = match &self.post {
            Some(p) => ParticleTarget { format: if p.chain.lens { crate::post::HDR } else { gamma_format(surface) }, samples: p.chain.samples, lens: p.chain.lens },
            None => ParticleTarget { format: gamma_format(surface), samples: 1, lens: false },
        };
        let defines = self.visuals.defines();
        match Particles::new(&self.device, &self.queue, &mut self.shaders, &self.pipelines.view_layout, &defines, target) {
            Ok(p) => self.particles = Some(p),
            Err(e) => eprintln!("rich particles: {e}"),
        }
        let key = &self.pipelines.set.key;
        // The snow's grain and line read the noises the scenery shares (ground.rs `SharedNoise`), made here if nothing
        // else has asked for them.
        if self.shared_noise.is_none() {
            self.shared_noise = Some(crate::ground::SharedNoise::new(&self.device, &self.queue));
        }
        let noise = self.shared_noise.as_ref().expect("made");
        let track = self.track.as_ref();
        let ground = track.and_then(|t| t.ground.as_ref());
        let inputs = RutInputs {
            cloud: &noise.cloud,
            detail: &noise.detail,
            // A rut goes under the puddles where the ground draws them (tire-tracks.js `pools`), and ploughed snow goes by
            // where it draws the snow (`snowLine`).
            puddles: ground.and_then(|g| g.pools()).map(|(puddles, _)| puddles),
            snow_line: ground.is_some_and(|g| g.key().snow),
            ground_tone: track.map_or([0.0; 3], |t| t.ground_tone),
            // With PBR material layers on the ground, ruts in soft ground are its own, pressed down, and ploughed snow
            // reflects its sky (docs/PBR_MATERIALS.md, "Ruts in soft ground").
            pbr_sky: ground.filter(|g| g.key().pbr).map(|g| g.sky_view()),
        };
        match Ruts::new(&self.device, &self.queue, &mut self.shaders, &self.pipelines.view_layout, &defines, key.format, key.samples, tread, inputs) {
            Ok(r) => self.ruts = Some(r),
            Err(e) => eprintln!("rich particles' tracks: {e}"),
        }
    }

    /// Makes the game's own dust, tracks, sparks and drops' pipelines for the loaded track while "Rich particles" is
    /// off (`wanted`: not for a fly-by), from the game's art (tire-effects.js with `rich` null); else lets them go.
    pub fn load_classic_effects(&mut self, wanted: bool, art: Option<&crate::classic_effects::ClassicArt>) {
        self.classic = None;
        let (true, false, true, Some(art)) = (wanted, self.visuals.on.particles, self.track.is_some(), art) else { return };
        // The lamps' picture: without the sRGB encoding, or the lens's half floats.
        let (format, samples, linear) = match &self.post {
            Some(p) => (if p.chain.lens { crate::post::HDR } else { gamma_format(self.config.format) }, p.chain.samples, p.chain.lens),
            None => (gamma_format(self.config.format), 1, false),
        };
        match crate::classic_effects::ClassicEffects::new(&self.device, &self.queue, &mut self.shaders, &self.pipelines.view_layout, format, samples, linear, art) {
            Ok(c) => self.classic = Some(c),
            Err(e) => eprintln!("the game's dust: {e}"),
        }
    }

    /// The layers of the puffs' frames (`classic_effects::ClassicEffects::layers`), where the classic effects are made.
    pub fn classic_layers(&self) -> Option<[[Option<u32>; crate::classic_effects::PUFF_FRAMES]; crate::classic_effects::PUFF_KINDS]> {
        self.classic.as_ref().map(|c| c.layers())
    }

    /// The frame's classic effects (`f`), for the next `render`, facing `camera`.
    pub fn upload_classic(&mut self, f: &mut crate::classic_effects::ClassicFrame, camera: &CameraInput) {
        self.upload_classic_of(f, camera, false);
    }

    /// A replay's classic effects (`f`), their tracks into the film's own ring (`film_rings`).
    pub fn upload_film_classic(&mut self, f: &mut crate::classic_effects::ClassicFrame, camera: &CameraInput) {
        self.upload_classic_of(f, camera, true);
    }

    fn upload_classic_of(&mut self, f: &mut crate::classic_effects::ClassicFrame, camera: &CameraInput, film: bool) {
        let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
        if let Some(c) = self.classic.as_mut() {
            let fwd = to_scene(camera.forward).as_vec3().normalize_or(Vec3::NEG_Z);
            let up = to_scene(camera.up).as_vec3().normalize_or(Vec3::Y);
            let right = fwd.cross(up).normalize_or(Vec3::X);
            let up = right.cross(fwd);
            c.upload(&self.queue, f, right.to_array(), up.to_array(), aspect, film);
        }
    }

    /// The frame's particles, moved on for this frame (`ParticlePool::update`), for the next `render`.
    pub fn upload_particles(&mut self, pool: &ParticlePool) {
        if let Some(p) = self.particles.as_mut() {
            p.upload(&self.queue, pool);
        }
    }

    /// The ruts laid since the last frame, for the next `render`, `dt` seconds on (tire-tracks.js `update`): `ice`
    /// whether the level's water is ice; `eye` where the eye is (game feet), which the ploughed snow's map is drawn about.
    pub fn update_ruts(&mut self, ring: &mut RutRing, ice: bool, eye: [f64; 3], dt: f64) {
        self.update_ruts_of(ring, ice, eye, dt, false);
    }

    /// A replay's ruts laid since the last frame, into the film's own ring (`film_rings`).
    pub fn update_film_ruts(&mut self, ring: &mut RutRing, ice: bool, eye: [f64; 3], dt: f64) {
        self.update_ruts_of(ring, ice, eye, dt, true);
    }

    fn update_ruts_of(&mut self, ring: &mut RutRing, ice: bool, eye: [f64; 3], dt: f64, film: bool) {
        // How full the puddles a rut goes under are, and how much of the snow is down (the ground's `uGfx.y`, `uGfx.z`).
        let ground = self.track.as_ref().and_then(|t| t.ground.as_ref());
        let gfx = ground.map_or([0.0; 4], |g| g.clock().uniform());
        // A headset draws the map less often (`lite`).
        let f = RutFrame { ice, filled: gfx[1], snow_down: gfx[2], eye: Some(eye), dt, lite: self.xr.is_some(), sky_cap: ground.map_or([0.0; 4], |g| g.sky_cap()) };
        if let Some(r) = self.ruts.as_mut() {
            r.update(&self.device, &self.queue, ring, &f, film);
            // With PBR material layers the ground reads the soft ground's map as it was drawn.
            if let Some(g) = self.track.as_mut().and_then(|t| t.ground.as_mut()) {
                g.set_ruts(&self.device, r.soft_map(), r.soft_uniform());
            }
        }
    }

    /// A replay opens (`open`) or closes: its ruts and the game's treads go into rings of their own, drawn in place of
    /// the race's while it plays (replay.js draws the film in a scene of its own with its own `createTireEffects`), so
    /// closing it leaves the race's as they were.
    pub fn film_rings(&mut self, open: bool) {
        if let Some(r) = self.ruts.as_mut() {
            r.film(&self.device, open);
        }
        if let Some(c) = self.classic.as_mut() {
            c.film(&self.device, open);
        }
    }

    /// Makes 4x4 Evolution's particles' pipeline (`evo`: "Evo particles" on its tracks) and MTM1's particles' and marks'
    /// (`mtm1`: "MTM1 particles") for the loaded track (race.js `createEvoParticles`, `createMtm1Particles`); with
    /// neither, nothing. Called as the race loads, after `load_track`.
    pub fn load_tire_debris(&mut self, evo: bool, mtm1: bool) {
        self.debris = None;
        if !(evo || mtm1) || self.track.is_none() {
            return;
        }
        let key = &self.pipelines.set.key;
        let defines = self.visuals.defines();
        match crate::tire_debris::TireDebris::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &defines, key.format, key.samples, evo, mtm1) {
            Ok(d) => {
                d.write_indices(&self.queue);
                self.debris = Some(d);
            }
            Err(e) => eprintln!("tire debris: {e}"),
        }
    }

    /// The frame's tire debris (`f`), for the next `render`.
    pub fn upload_tire_debris(&mut self, f: &mut crate::tire_debris::DebrisFrame) {
        // The world's picture (the chain's own where it has one).
        let size = self.post.as_ref().map(|p| p.size()).unwrap_or([self.config.width, self.config.height]);
        if let Some(d) = self.debris.as_mut() {
            d.upload(&self.queue, f, size);
        }
    }

    /// The rich effects' marks in the ice this frame (scenery.js `strikeIce`, `dragIce`): each blow (game x, z, the speed
    /// it came down at) stars it, and each truck's points down on it (none ends its band) score it.
    pub fn mark_ice(&mut self, strikes: &[[f64; 3]], drags: &[(usize, Vec<[f64; 2]>)]) {
        if let Some(w) = self.track.as_mut().and_then(|t| t.water.as_mut()) {
            for s in strikes {
                w.strike_ice(s[0], s[1], s[2]);
            }
            for (truck, points) in drags {
                w.drag_ice(*truck, points);
            }
        }
    }

    /// Holds the sun's shadows back (a replay with "Replay effects" off), or lets them be drawn again.
    pub fn hold_sun_shadows(&mut self, held: bool) {
        self.sun_shadows_held = held;
    }
}

/// The world's depth at the window's size, readable as a texture when `read` (for the particles).
pub(super) fn depth_view_read(device: &wgpu::Device, w: u32, h: u32, read: bool) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | if read { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() },
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}
