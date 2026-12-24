//! A race's loading in the renderer (OpenMTM2 `src/render/scenery.js` `createScenery`, `compile`; the GPU side of
//! `src/ui/screens/race.js`'s load): the track uploaded, its static scenery recorded, and the pipelines of what the race
//! draws besides (the culling, the particles, the game's own dust, the tire debris, the mode's scene) built by a
//! `Loader`.
//!
//! OMC only: the loader runs on a thread of its own while the loading board stays drawn (`Renderer::begin_race_load`).
//! The browser builds a race's GPU side on its one thread with the board left as it was; a headset needs frames all the
//! while, and the window's frames stopped for as long as the upload took (two seconds in a debug build). The loader
//! takes the renderer's race state and hands it back when it is done (`Renderer::adopt`); the frames meanwhile draw no
//! world. The menus' truck previews load at once (`Renderer::load_track`).

use super::*;
use std::sync::Arc;

/// What a race loads onto the GPU (`Renderer::begin_race_load`): its track and trucks drawn with `visuals`, and the
/// parts the race draws besides them. Given back once loaded (`Renderer::finish_race_load`).
pub struct RaceLoad {
    pub scene: TrackScene,
    pub trucks: Vec<TruckModel>,
    pub visuals: RenderVisuals,
    /// Skip hidden scenery (`load_occlusion`).
    pub occlusion: bool,
    /// "Rich particles" wanted (`load_particles`: not in a fly-by), and the game's `TREAD` art (RGBA, its side).
    pub particles: bool,
    pub tread: Option<(Vec<u8>, u32)>,
    /// The game's own dust, tracks, sparks and drops with "Rich particles" off, and their art (`load_classic_effects`);
    /// none where they are not drawn.
    pub classic: Option<crate::classic_effects::OwnedClassicArt>,
    /// 4x4 Evolution's and MTM1's tire debris (`load_tire_debris`).
    pub evo_debris: bool,
    pub mtm1_debris: bool,
    /// What the race's mode draws (`load_extension_scene`).
    pub extension: crate::extensions::gpu::Needs,
}

/// A headset's eyes as a race is drawn for them (`XrSession::eye_format`, `eye_samples`, `eye_size`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Eyes {
    format: wgpu::TextureFormat,
    samples: u32,
    size: [u32; 2],
}

impl Eyes {
    pub(super) fn of(xr: &crate::xr::XrSession) -> Eyes {
        Eyes { format: xr.eye_format(), samples: xr.eye_samples(), size: xr.eye_size() }
    }

    pub(super) fn eye_format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub(super) fn eye_samples(&self) -> u32 {
        self.samples
    }

    pub(super) fn eye_size(&self) -> [u32; 2] {
        self.size
    }
}

/// `visuals` as a race on `scene` is drawn with them: the realistic sky takes the place of a dome (docs/SKY.md), and a
/// track with a flat sky (MTM1's ceiling, a level's fixed in the world) or none keeps its own, so what mirrors the sky
/// reads the art as the game has it.
fn sky_kept(mut visuals: RenderVisuals, scene: &TrackScene) -> RenderVisuals {
    visuals.sky &= scene.sky.as_ref().is_some_and(|s| s.flat.is_none());
    visuals
}

/// The renderer's race state while a race loads, and the device's handles it is built with: its fields are the
/// renderer's own (`Renderer::loader`), so the load reads as the renderer's code.
pub(super) struct Loader {
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    sample_counts: [(wgpu::TextureFormat, wgpu::TextureFormatFeatureFlags); 2],
    /// The headset's eyes the race is drawn for; none for the window.
    xr: Option<Eyes>,
    filtered: bool,
    art_sampler: wgpu::Sampler,
    sky_sampler: wgpu::Sampler,
    shadow_sampler: wgpu::Sampler,
    view_buffer: wgpu::Buffer,
    rt_empty: Option<Arc<crate::rt::RtEmpty>>,
    rt_post_layout: Option<wgpu::BindGroupLayout>,
    shaders: Shaders,
    pipelines: Pipelines,
    visuals: RenderVisuals,
    post: Option<crate::post::Post>,
    motion: Option<crate::motion::MotionPass>,
    ssr: Option<crate::ssr::SsrState>,
    pending: Option<Pending>,
    ground_pending: Option<crate::ground::PendingGround>,
    ground_spare: Option<crate::ground::GroundPipelines>,
    shared_noise: Option<crate::ground::SharedNoise>,
    cloud_noise: Option<crate::real_sky::CloudNoise>,
    real_sky: Option<crate::real_sky::RealSky>,
    track: Option<Track>,
    shadow_frames: ShadowFrames,
    particles: Option<crate::particles::Particles>,
    ruts: Option<crate::tire_tracks::Ruts>,
    classic: Option<crate::classic_effects::ClassicEffects>,
    debris: Option<crate::tire_debris::TireDebris>,
    extension: Option<crate::extensions::gpu::ExtensionGpu>,
    /// Whether the window's depth is to be readable (the rich particles read it).
    depth_read: bool,
}

/// A race loading on its thread (`Renderer::begin_race_load`).
pub(super) type RaceLoading = std::thread::JoinHandle<(Loader, RaceLoad)>;

impl Renderer {
    /// Uploads a track and its trucks, and records the static scenery's bundles (the solid world, then what is
    /// blended over it), drawn with `visuals`: the pipelines and the passes over the picture they ask for are built
    /// here, while the track loads, or found built by `prepare_visuals` (scenery.js `createScenery`; a change of the
    /// switches takes effect from the next race). The menus' truck previews pass `RenderVisuals::default()`, the game's
    /// own picture.
    pub fn load_track(&mut self, scene: &TrackScene, trucks: &[TruckModel], visuals: &RenderVisuals) {
        self.settle_race_load();
        self.before_track(scene, visuals);
        let shaders = std::mem::replace(&mut self.shaders, Shaders::none());
        let mut l = self.loader(shaders);
        l.load_track(scene, trucks, visuals);
        self.shaders = self.adopt(l);
    }

    /// Starts loading a race onto the GPU (`load`: its track, trucks and parts) on a thread of its own, so the frames go
    /// on meanwhile (the loading board's, a headset's). They draw no world until it is in: `race_load_ready` says when,
    /// and `finish_race_load` takes it. A race still loading is let go first.
    pub fn begin_race_load(&mut self, load: RaceLoad) {
        self.cancel_race_load();
        self.before_track(&load.scene, &load.visuals);
        let mut l = self.loader(Shaders::none());
        let thread = std::thread::Builder::new().name("race load".into()).spawn(move || {
            l.shaders = Shaders::new().expect("the shared shader modules compose");
            l.load_race(&load);
            (l, load)
        });
        self.race_load = Some(thread.expect("a thread for the race's load"));
    }

    /// Whether a race is loading (`begin_race_load`) and not yet taken (`finish_race_load`).
    pub fn race_loading(&self) -> bool {
        self.race_load.is_some()
    }

    /// Whether the race loading is in (`finish_race_load` takes it without waiting).
    pub fn race_load_ready(&self) -> bool {
        self.race_load.as_ref().is_some_and(|t| t.is_finished())
    }

    /// The race `begin_race_load` started, waited for if it is not in yet: its track and parts are the renderer's, and
    /// its scene and trucks are given back. None where no race was loading. A headset entered or left while it loaded
    /// has it loaded again here, at once, for the picture it is now drawn into.
    pub fn finish_race_load(&mut self) -> Option<RaceLoad> {
        let (l, load) = self.join_race_load()?;
        let drawn_for = (l.xr, l.config.format);
        let _ = self.adopt(l);
        if drawn_for != (self.eyes(), self.config.format) {
            self.before_track(&load.scene, &load.visuals);
            let shaders = std::mem::replace(&mut self.shaders, Shaders::none());
            let mut l = self.loader(shaders);
            l.load_race(&load);
            self.shaders = self.adopt(l);
        }
        Some(load)
    }

    /// Stops a race's load (the window's renderer is about to be made again): waited for, its track let go, its scene
    /// and trucks given back to load once more. None where no race was loading.
    pub fn cancel_race_load(&mut self) -> Option<RaceLoad> {
        let (l, load) = self.join_race_load()?;
        let _ = self.adopt(l);
        self.unload_track();
        Some(load)
    }

    /// A race's load nobody took (its loading board left: a network game that ended as it loaded) let go before the
    /// renderer's race state is touched again: the loader holds it, and would give it back over what came since.
    pub(super) fn settle_race_load(&mut self) {
        if self.race_load.is_some() {
            self.cancel_race_load();
        }
    }

    fn join_race_load(&mut self) -> Option<(Loader, RaceLoad)> {
        let thread = self.race_load.take()?;
        Some(thread.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
    }

    /// The headset's eyes the race is drawn for, or none for the window.
    pub(super) fn eyes(&self) -> Option<Eyes> {
        self.xr.as_ref().map(Eyes::of)
    }

    /// Whether the loaded track was built for another picture than the one drawn now: a headset entered or left since
    /// it loaded. Its pipelines are made for one picture's format and samples, so the race is loaded again for this one
    /// (`begin_race_load` with what `finish_race_load` gave back; OMC only, as WebGPU's materials follow their target).
    pub fn drawn_for_other_picture(&self) -> bool {
        self.track_for.is_some_and(|f| f != (self.eyes(), self.config.format))
    }

    /// A track built for another picture is let go before a frame draws with it (its pipelines would not match the
    /// picture): the world is not drawn until it is loaded again for this one (`drawn_for_other_picture`).
    pub(super) fn drop_track_for_other_picture(&mut self) {
        if self.race_load.is_none() && self.drawn_for_other_picture() {
            eprintln!("world: built for another picture (a headset entered or left), not drawn");
            self.unload_track();
        }
    }

    /// What a track's load does on the renderer's own thread before the loader takes over: the last track's ground
    /// pipelines kept, its passes let go, and the pipelines `visuals` ask for started on threads of their own where the
    /// menus did not start them as the track was built (`prepare_visuals`; the `--track` path).
    fn before_track(&mut self, scene: &TrackScene, visuals: &RenderVisuals) {
        let visuals = &sky_kept(self.traced(visuals), scene);
        self.keep_ground_pipelines();
        self.lit_pending = None;
        self.post = None;
        // A new track's water takes the mirrored picture anew (water.rs `set_mirror`).
        self.water_mirror = None;
        self.truck_parts.dented.clear();
        self.truck_parts.loose.clear();
        self.came_loose.clear();
        let (size, _, _) = self.chain_for(visuals);
        let drawn_for = (self.eyes(), self.config.format);
        if !self.pending.as_ref().is_some_and(|p| p.visuals == *visuals && p.size == size && p.drawn_for == drawn_for) {
            self.prepare_visuals(visuals);
        }
    }

    /// The race state handed to a loader, which builds with `shaders` (`adopt` takes it back).
    fn loader(&mut self, shaders: Shaders) -> Loader {
        Loader {
            device: self.device.clone(),
            queue: self.queue.clone(),
            config: self.config.clone(),
            sample_counts: self.sample_counts,
            xr: self.eyes(),
            filtered: self.filtered,
            art_sampler: self.art_sampler.clone(),
            sky_sampler: self.sky_sampler.clone(),
            shadow_sampler: self.shadow_sampler.clone(),
            view_buffer: self.view_buffer.clone(),
            rt_empty: self.rt_empty.clone(),
            rt_post_layout: self.rt_post_layout.clone(),
            shaders,
            pipelines: self.pipelines.clone(),
            visuals: self.visuals,
            post: self.post.take(),
            motion: self.motion.take(),
            ssr: self.ssr.take(),
            pending: self.pending.take(),
            ground_pending: self.ground_pending.take(),
            ground_spare: self.ground_spare.take(),
            shared_noise: self.shared_noise.take(),
            cloud_noise: self.cloud_noise.take(),
            real_sky: self.real_sky.take(),
            track: self.track.take(),
            shadow_frames: std::mem::take(&mut self.shadow_frames),
            particles: self.particles.take(),
            ruts: self.ruts.take(),
            classic: self.classic.take(),
            debris: self.debris.take(),
            extension: self.extension.take(),
            depth_read: self.depth_read,
        }
    }

    /// The race state back from a loader, and the shaders it built with.
    fn adopt(&mut self, l: Loader) -> Shaders {
        self.track_for = l.track.as_ref().map(|_| (l.xr, l.config.format));
        self.pipelines = l.pipelines;
        self.visuals = l.visuals;
        self.post = l.post;
        self.motion = l.motion;
        self.ssr = l.ssr;
        self.pending = l.pending;
        self.ground_pending = l.ground_pending;
        self.ground_spare = l.ground_spare;
        self.shared_noise = l.shared_noise;
        self.cloud_noise = l.cloud_noise;
        self.real_sky = l.real_sky;
        self.track = l.track;
        self.shadow_frames = l.shadow_frames;
        self.particles = l.particles;
        self.ruts = l.ruts;
        self.classic = l.classic;
        self.debris = l.debris;
        self.extension = l.extension;
        if l.depth_read != self.depth_read {
            self.depth_read = l.depth_read;
            self.depth = renderer_particles::depth_view_read(&self.device, self.config.width, self.config.height, l.depth_read);
        }
        l.shaders
    }
}

impl Loader {
    /// A race's whole load, in the order its screen made it (race.js): the track, then what the race draws besides.
    fn load_race(&mut self, load: &RaceLoad) {
        self.load_track(&load.scene, &load.trucks, &load.visuals);
        self.load_occlusion(load.occlusion);
        self.load_particles(load.particles, load.tread.as_ref().map(|(t, side)| (t.as_slice(), *side)));
        let art = load.classic.as_ref().map(|a| a.art());
        self.load_classic_effects(art.is_some(), art.as_ref());
        self.load_tire_debris(load.evo_debris, load.mtm1_debris);
        self.load_extension_scene(load.extension);
    }

    /// `visuals` as this device draws them (`Renderer::traced`).
    fn traced(&self, visuals: &RenderVisuals) -> RenderVisuals {
        visuals.traced(self.rt_empty.is_some() && self.xr.is_none())
    }

    /// The chain of passes and the world's pipelines `visuals` ask for (`Renderer::chain_for`).
    fn chain_for(&self, visuals: &RenderVisuals) -> ([u32; 2], crate::post::Chain, SetKey) {
        chain_of(self.xr, &self.config, &self.sample_counts, visuals)
    }

    fn load_track(&mut self, scene: &TrackScene, trucks: &[TruckModel], visuals: &RenderVisuals) {
        let visuals = &sky_kept(self.traced(visuals), scene);
        let (_, _, key) = self.chain_for(visuals);
        let mut bytes = 0u64;
        // The noises the scenery shares (ground.rs `SharedNoise`): the fog's banks, "Reflective water" and the ground's
        // detail and weather read them.
        let ground_reads = scene.ground.is_some() && (visuals.on.detail || visuals.on.puddles || visuals.on.snow);
        if (visuals.weather_level > 0 || visuals.on.water || ground_reads) && self.shared_noise.is_none() {
            let n = crate::ground::SharedNoise::new(&self.device, &self.queue);
            bytes += n.bytes;
            self.shared_noise = Some(n);
        }
        let sky = self.upload_sky(scene, &mut bytes);
        // The realistic sky (real_sky.rs, docs/SKY.md) in the painted one's place, where the track has a sky: what
        // mirrors the sky (the water, the puddles, Community Patch 3's materials) reads its round picture instead.
        self.real_sky = None;
        if visuals.sky && sky.is_some() {
            match self.build_real_sky(visuals, &key) {
                Ok(r) => {
                    bytes += r.gpu_bytes() + self.cloud_noise.as_ref().map_or(0, |n| n.bytes);
                    self.real_sky = Some(r);
                }
                Err(e) => eprintln!("realistic sky: {e}"),
            }
        }
        let sky = match &self.real_sky {
            Some(r) => sky.map(|(bg, ub, _)| (bg, ub, r.round_view().clone())),
            None => sky,
        };
        let sky_view = sky.as_ref().map(|s| s.2.clone());
        // The weather's and the water's parts (their pipelines compiled by the driver) on threads of their own beside the
        // world's: `build_parts`.
        let parts_in = |r: &Loader, key: SetKey, mut visuals: RenderVisuals| {
            if r.xr.is_some() {
                visuals.gtao = false;
                visuals.ssr = false;
                visuals.taau = false;
                visuals.sharpness = 0.0;
            }
            PartsInput {
                d: r.device.clone(),
                q: r.queue.clone(),
                view_layout: r.pipelines.view_layout.clone(),
                key,
                visuals,
                screen: r.config.format,
                scene,
                trucks,
                cloud: r.shared_noise.as_ref().map(|n| n.cloud.clone()),
                sky_view: sky_view.clone(),
            }
        };
        let input = parts_in(self, key, *visuals);
        std::thread::scope(|s| {
            let parts = s.spawn(move || build_parts(&input));
            let parts = Box::new(move || parts.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
            self.load_track_with(scene, trucks, visuals, sky, bytes, parts, &parts_in);
        });
    }

    /// The realistic sky for a race drawn with `key`'s pipelines: its clouds' noises made the first time.
    fn build_real_sky(&mut self, visuals: &RenderVisuals, key: &SetKey) -> Result<crate::real_sky::RealSky, String> {
        if self.cloud_noise.is_none() {
            self.cloud_noise = Some(crate::real_sky::CloudNoise::new(&self.device, &self.queue, &mut self.shaders)?);
        }
        let noise = self.cloud_noise.as_ref().ok_or("no cloud noise")?;
        let build = crate::real_sky::SkyBuild { format: key.format, samples: key.samples, both_eyes: self.xr.is_some(), volumetric: key.defines.contains(&"VOLUMETRIC"), cloud_level: visuals.clouds, cloud_options: visuals.cloud_options, view_layout: &self.pipelines.view_layout };
        crate::real_sky::RealSky::new(&self.device, &mut self.shaders, noise, &build)
    }

    /// The sky art's picture, which "Reflective water" mirrors (water_surface.rs), its bind group and uniform.
    fn upload_sky(&self, scene: &TrackScene, bytes: &mut u64) -> Option<(wgpu::BindGroup, wgpu::Buffer, wgpu::TextureView)> {
        let d = &self.device;
        scene.sky.as_ref().map(|s| {
            let art = if s.rgba.len() as u32 == s.width * s.height * 4 && s.width > 0 {
                TextureArray { width: s.width, height: s.height, layers: vec![s.rgba.clone()] }
            } else {
                TextureArray { width: 1, height: 1, layers: vec![[s.cap_color[0], s.cap_color[1], s.cap_color[2], 255].to_vec()] }
            };
            let (view, b, _) = upload_array(d, &self.queue, &art);
            *bytes += b;
            let ub = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sky"),
                size: std::mem::size_of::<SkyUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sky"),
                layout: &self.pipelines.sky_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sky_sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: ub.as_entire_binding() },
                ],
            });
            // A flat sky's horizon colour stands where the dome's cap colour does.
            let cap = s.flat.map_or(s.cap_color, |f| f.horizon).map(|c| srgb_to_linear(c as f32 / 255.0));
            self.queue.write_buffer(&ub, 0, bytemuck::bytes_of(&SkyUniform { radius: [6000.0, 0.0, 0.0, 0.0], cap: [cap[0], cap[1], cap[2], 1.0], flat: flat_uniform(s.flat) }));
            (bg, ub, view)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn load_track_with<'s>(
        &mut self,
        scene: &'s TrackScene,
        trucks: &'s [TruckModel],
        visuals: &RenderVisuals,
        sky: Option<(wgpu::BindGroup, wgpu::Buffer, wgpu::TextureView)>,
        mut bytes: u64,
        parts: Box<dyn FnOnce() -> Parts + '_>,
        parts_in: &dyn Fn(&Loader, SetKey, RenderVisuals) -> PartsInput<'s>,
    ) {
        self.visuals = *visuals;
        let (size, chain, key) = self.chain_for(visuals);
        // The pipelines built ahead while the track loaded (`prepare_visuals`), or built now.
        let drawn_for = (self.xr, self.config.format);
        let ahead = self.pending.take().filter(|p| p.visuals == *visuals && p.size == size && p.drawn_for == drawn_for).map(|p| p.handle.join().unwrap_or_else(|_| Err("the pipelines' thread stopped".into())));
        let built = match ahead {
            Some(Ok((set, post))) => {
                if let Some(set) = set {
                    self.pipelines.adopt(set);
                }
                self.pipelines.activate(&self.device, &mut self.shaders, key).map(|_| post).map_err(|e| e.to_string())
            }
            Some(Err(e)) => Err(e),
            None => self.pipelines.activate(&self.device, &mut self.shaders, key).map_err(|e| e.to_string()).and_then(|_| {
                if chain.direct() {
                    Ok(None)
                } else {
                    crate::post::Post::new(&self.device, &self.queue, &mut self.shaders, chain, self.config.format, visuals.light, visuals.sharpness, self.rt_post_layout.as_ref()).map(Some)
                }
            }),
        };
        match built {
            Ok(post) => self.post = post,
            Err(e) => {
                // A switch whose shaders cannot be built: the game's own picture, straight to the window or the eyes.
                eprintln!("shader: {e}");
                self.visuals = RenderVisuals::default();
                let (format, samples) = self.xr.map_or((self.config.format, 1), |e| (e.format, e.samples));
                let _ = self.pipelines.activate(&self.device, &mut self.shaders, SetKey { format, samples, defines: Vec::new() });
            }
        }
        // Per-object motion vectors for TAAU and screen-space reflections for water/puddles.
        if self.xr.is_none() && self.post.as_ref().is_some_and(|p| p.chain.taau) {
            if let Some(m) = self.motion.as_mut() {
                m.history.reset();
            } else {
                self.motion = crate::motion::MotionPass::new(&self.device, &mut self.shaders, std::mem::size_of::<Vertex>() as u64)
                    .map_err(|e| eprintln!("motion shader: {e}"))
                    .ok();
            }
        } else {
            self.motion = None;
        }
        let ssr_ms = self.post.as_ref().is_some_and(|p| p.chain.samples > 1);
        if self.xr.is_none() && self.visuals.ssr && self.post.as_ref().is_some_and(|p| p.chain.ssr) {
            let reuse = self.ssr.as_ref().is_some_and(|s| s.depth_ms == ssr_ms);
            if reuse {
                if let Some(s) = self.ssr.as_mut() {
                    s.reset();
                }
            } else {
                self.ssr = crate::ssr::SsrState::new(&self.device, &self.queue, &mut self.shaders, ssr_ms)
                    .map_err(|e| eprintln!("ssr shader: {e}"))
                    .ok();
            }
        } else {
            self.ssr = None;
        }
        // The ground's pipelines (ground.rs): built ahead with the world's, kept from a race before, or built now. A
        // ground that cannot be built is drawn as the rest of the world is.
        let ground_key = crate::ground::GroundKey {
            format: self.pipelines.set.key.format,
            samples: self.pipelines.set.key.samples,
            defines: self.pipelines.set.key.defines.clone(),
            detail: self.visuals.on.detail,
            box_grain: self.visuals.on.detail && self.visuals.box_grain,
            puddles: self.visuals.on.puddles,
            snow: self.visuals.on.snow,
            water_bed: self.visuals.on.water,
            water_real: self.visuals.water_real,
            ripples: self.visuals.on.puddles,
            fade: self.visuals.weather_level > 0 && self.visuals.backdrops,
            ssr: self.ssr.is_some() && self.visuals.on.puddles,
            pbr: self.visuals.pbr,
        };
        let mut ground_pipelines = match self.ground_pending.take() {
            Some(p) if p.key == ground_key => p.join().map_err(|e| eprintln!("ground shader: {e}")).ok(),
            _ => None,
        };
        if ground_pipelines.is_none() && self.ground_spare.as_ref().is_some_and(|g| g.key == ground_key) {
            ground_pipelines = self.ground_spare.take();
        }
        if scene.ground.is_some() && ground_pipelines.is_none() {
            ground_pipelines = crate::ground::GroundPipelines::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, world_vertex_layout(), ground_key)
                .map_err(|e| eprintln!("ground shader: {e}"))
                .ok();
        }
        if scene.ground.is_none() {
            self.ground_spare = ground_pipelines.take().or(self.ground_spare.take());
        }
        // The ground's tiles as stacks (ground.rs): the track's own (its HD tiles at their own size), else the atlas's
        // tiles, where the card holds them; the atlas is then not kept on the card, where it holds nothing else.
        let limits = self.device.limits();
        let own_stacks = scene.ground_tiles.as_ref().and_then(|t| t.stacks.as_ref());
        let atlas_stack = if own_stacks.is_none() {
            ground_pipelines.as_ref().and(scene.ground_art).zip(scene.ground_tiles.as_ref()).and_then(|(art, tiles)| crate::ground::stack_layers(scene.textures.arrays.get(art.array as usize)?, tiles))
        } else {
            None
        };
        let ground_stack = ground_pipelines.as_ref().and(own_stacks.or(atlas_stack.as_ref())).filter(|s| crate::ground::stacks_fit(s, &limits));
        let atlas_alone = scene.ground_art.filter(|art| art.layer == 0 && scene.textures.arrays.get(art.array as usize).is_some_and(|a| a.layers.len() == 1));
        // Hardware ray tracing (rt.rs): the race's scenes as the rays see them, where a part of it is on. Its reflections
        // read the ground's colour from the atlas, which is then kept on the card.
        // The scene the rays see is made only where a part traces in this race: the sun's shadows where the look casts
        // them, the lamps' where their pools are summed.
        let switches = self.visuals.rt;
        let rt_shadows = self.rt_empty.is_some() && switches.shadows && scene.sun_shadows;
        let rt_on = self.rt_empty.is_some() && (rt_shadows || switches.reflections || switches.ambient_occlusion || switches.gi || (switches.lamp_shadows && self.visuals.pools));
        let skip_atlas = if ground_stack.is_some() && !(rt_on && (self.visuals.rt.reflections || self.visuals.rt.gi)) { atlas_alone.map(|a| a.array as usize + 1) } else { None };
        let d = &self.device;
        // Texture arrays: an internal white one first, for parts with no texture.
        let white = TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] };
        let mut array_textures = Vec::new();
        // The drag tree's face is sampled point by point from its first mip only (render/drag-tree-lamps.js:
        // NearestFilter, no mipmaps); its array holds nothing else (`track_scene`).
        let tree_array = scene.drag_tree.map(|t| t.array as usize + 1);
        let nearest = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("drag tree"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        // A backdrop's pictures: filtered as the art, but V clamped, so the picture's top row is never filtered into its
        // bottom (render/track-scene.js `createBackdrops`).
        let clamp_v = (!scene.textures.clamp_v.is_empty()).then(|| {
            let (filter, mip) = if self.filtered { (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear) } else { (wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest) };
            d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("backdrop art"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: mip,
                // As the art (track-scene.js `dataTexture`: `anisotropy = 8` in the enhanced look).
                anisotropy_clamp: if self.filtered { ART_ANISOTROPY } else { 1 },
                ..Default::default()
            })
        });
        // Natural light's clean edges (track-scene.js `createModelLibrary` `cleanEdges`): a picture that a cut-out face of
        // the world's models uses (the placed models, Community Patch 4's plants, the forest) has its see-through texels
        // take the colour beside them (omc-rules `cutouts`, game/cutouts.js `bleedCutout`), before its mipmaps are made.
        let bleed: std::collections::HashSet<(u32, u32)> = if self.visuals.light {
            let veg = scene.vegetation.iter().flat_map(|v| v.layers.iter().map(|l| &l.mesh));
            let forest = scene.forest.iter().flat_map(|f| f.models.iter().map(|m| &m.mesh));
            scene
                .objects
                .iter()
                .map(|o| &o.mesh)
                .chain(veg)
                .chain(forest)
                .flat_map(|m| m.parts.iter())
                .filter(|p| p.material.cutout && p.material.frames <= 1)
                .filter_map(|p| p.material.texture.map(|t| (t.array, t.layer)))
                .collect()
        } else {
            Default::default()
        };
        let arrays: Vec<wgpu::BindGroup> = std::iter::once(&white)
            .chain(scene.textures.arrays.iter())
            .enumerate()
            .map(|(k, a)| {
                // A model's see-through picture in the enhanced look with Community Patch 4's mipmaps (`modelTexture`).
                let cp4 = |layer: usize| k > 0 && scene.textures.cp4_mips.binary_search(&((k - 1) as u32, layer as u32)).is_ok();
                let bled = |layer: usize| k > 0 && bleed.contains(&((k - 1) as u32, layer as u32));
                let (view, b, tex) = upload_array_bled(d, &self.queue, if skip_atlas == Some(k) { &white } else { a }, &cp4, &bled);
                bytes += b;
                let (w, h) = (a.width.max(1), a.height.max(1));
                let tree = tree_array == Some(k);
                let view = if tree { tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), mip_level_count: Some(1), ..Default::default() }) } else { view };
                array_textures.push((tex, w, h, 32 - w.max(h).leading_zeros()));
                d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("art"),
                    layout: &self.pipelines.art_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(match clamp_v.as_ref().filter(|_| k > 0 && scene.textures.clamp_v.binary_search(&((k - 1) as u32)).is_ok()) {
                                Some(clamped) => clamped,
                                None if tree => &nearest,
                                None => &self.art_sampler,
                            }),
                        },
                    ],
                })
            })
            .collect();

        let mut geo = Geometry::default();
        // Natural light's clean edges (`cleanEdges`: `alphaToCoverage`): the models' cut-outs take the pipelines with the
        // edge's ramp, which spread it over the samples under MSAA.
        let clean_edges = self.visuals.light;
        let mut instances: Vec<Instance> = Vec::new();
        // Static draws with the instance range each covers (slot base, count).
        let mut statics: Vec<(Draw, u32, u32)> = Vec::new();
        // What casts the sun's shadow into the kept copies (`enableSunShadows`): the ground boxes but not the ground,
        // water or road, and nothing blended; every placed object.
        let mut casters: Vec<(Draw, u32, u32)> = Vec::new();
        let identity = Instance { model: Mat4::IDENTITY.to_cols_array(), info: [0; 4] };
        let identity_slot = instances.len() as u32;
        instances.push(identity);
        // With Natural light the ground casts too, from behind, in every copy of the world (`enableSunShadows`
        // `natural`).
        let mut ground_casters: Vec<Draw> = Vec::new();
        // OMC only (a Windows player's report, 2026-12-05): the drawn ground's fine level casts in the copy the camera is
        // in, so a smoothed hill throws the shadow of its rounded shape; the other copies, always far, cast the
        // game's facets. OpenMTM2 casts each chunk by the level it shows (docs/OPENMTM2_BUGS.md); the static cascades
        // here are recorded once, so the near copy takes the fine level whole.
        let mut ground_fine_casters: Vec<Draw> = Vec::new();
        // The ground and its boxes, drawn by ground.rs where its pipelines are built.
        let mut ground_runs = crate::ground::GroundRuns::default();
        let run_of = |dr: &Draw| crate::ground::IndexRun { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex };
        // What the rays see of it (rt.rs): the solid ground and boxes, the drawn ground's own draws marked.
        let rt_draw = |dr: &Draw, ground: bool| (!dr.key.blended && !dr.key.additive).then_some(crate::rt::RtDraw { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, array: dr.array, ground });
        let rt_draws = |draws: &[Draw]| -> Vec<crate::rt::RtDraw> { draws.iter().filter_map(|dr| rt_draw(dr, false)).collect() };
        let mut rt_terrain: Vec<crate::rt::RtDraw> = Vec::new();
        for (k, m) in scene.terrain.iter().enumerate() {
            let casts = scene.casting_terrain.contains(&k);
            let ground = self.visuals.light && scene.ground == Some(k);
            let own = ground_pipelines.is_some() && (scene.ground == Some(k) || casts);
            // The game's own ground in chunks, so the race camera leaves out those out of view (occlusion.rs); the drawn
            // ground has its own.
            let chunked = (own && scene.ground == Some(k) && scene.ground_levels.is_none()).then(|| crate::ground::chunk_plain(m)).flatten();
            let m = chunked.as_ref().map_or(m, |(c, _)| c);
            for dr in geo.add(m) {
                rt_terrain.extend(rt_draw(&dr, scene.ground == Some(k)));
                if own && !dr.key.blended && !dr.key.double_sided {
                    if scene.ground == Some(k) {
                        match &chunked {
                            Some((_, chunks)) => ground_runs.chunks = chunks.iter().map(|c| crate::ground::ChunkRuns::of(c, run_of(&dr), c, run_of(&dr))).collect(),
                            None => ground_runs.plain = Some(run_of(&dr)),
                        }
                    } else {
                        ground_runs.boxes = Some(run_of(&dr));
                    }
                } else {
                    statics.push((dr, identity_slot, 1));
                }
                if casts && !dr.key.blended {
                    casters.push((dr, identity_slot, 1));
                }
                if ground && !dr.key.blended {
                    ground_casters.push(dr);
                }
            }
        }
        // The drawn ground's two levels (Smooth terrain, snow with depth): the fine level's own mesh, the coarse level the
        // ground's mesh itself, chunk by chunk.
        if let (Some(levels), Some(coarse)) = (scene.ground_levels.as_ref().filter(|_| ground_pipelines.is_some()), ground_runs.plain) {
            let fine_draws = geo.add(&levels.fine.mesh);
            // The rays see the fine level, which the ground near the eye is drawn with, in the coarse one's place.
            if !fine_draws.is_empty() {
                rt_terrain.retain(|r| !r.ground);
                rt_terrain.extend(fine_draws.iter().filter_map(|dr| rt_draw(dr, true)));
            }
            if let Some(fine) = fine_draws.first().map(run_of) {
                // Cast by the fine level only where it covers every chunk of the ground.
                let whole = levels.coarse.chunks.iter().all(|c| levels.fine.chunks.iter().any(|f| f.row == c.row && f.col == c.col));
                if self.visuals.light && whole && !ground_casters.is_empty() {
                    ground_fine_casters = fine_draws.iter().filter(|dr| !dr.key.blended).cloned().collect();
                }
                ground_runs.chunks = levels
                    .fine
                    .chunks
                    .iter()
                    .filter_map(|f| levels.coarse.chunks.iter().find(|c| c.row == f.row && c.col == f.col).map(|c| crate::ground::ChunkRuns::of(f, fine, c, coarse)))
                    .collect();
                ground_runs.plain = None;
            }
        }
        let mut moving = Moving { slots: HashMap::new() };
        let mut object_draws: Vec<(Vec<Draw>, f32)> = Vec::new();
        // Each scene object's first instance, for the shadow shells (shells.rs).
        let mut object_bases: Vec<u32> = Vec::with_capacity(scene.objects.len());
        let mut object_boxes: HashMap<u32, crate::occlusion::Bounds> = HashMap::new();
        // The keyframed placed models (keyframed.rs): each one's frames and run of vertices, and its placements'
        // instances, which cast with what moves (sun-shadows.js: a mesh with `frameCount` is a dynamic caster).
        let mut keyframed_meshes: Vec<crate::keyframed::KeyframedMesh> = Vec::new();
        let mut keyframed_loose: Vec<(u32, Mat4, usize, f32)> = Vec::new();
        // Each placed model as the rays see it: its draws, its placements (slot, matrix), facing, keyframed; and the
        // slots the simulation may move.
        type RtObject = (Vec<crate::rt::RtDraw>, Vec<(u32, Mat4)>, bool, bool);
        let mut rt_objects: Vec<RtObject> = Vec::new();
        let mut rt_movable: std::collections::HashSet<u32> = std::collections::HashSet::new();
        for obj in &scene.objects {
            object_bases.push(instances.len() as u32);
            if obj.placements.is_empty() {
                continue;
            }
            let base = instances.len() as u32;
            let reach = mesh_reach(&obj.mesh);
            let animated = obj.keyframes.as_ref().filter(|k| k.frames.len() > 1);
            for p in &obj.placements {
                let placed = Mat4::from_cols_array(&p.matrix);
                let m = instance_matrix(placed, p.local_scale, obj.facing);
                if let Some(s) = p.sit_index {
                    rt_movable.insert(instances.len() as u32);
                    let ms = MovingSlot { slot: instances.len() as u32, scale: p.local_scale, facing: obj.facing, object: object_draws.len(), placed: m };
                    moving.slots.entry(s).or_default().push(ms);
                }
                if animated.is_some() {
                    keyframed_loose.push((instances.len() as u32, m, object_draws.len(), reach * p.local_scale.iter().fold(1f32, |a, b| a.max(b.abs()))));
                }
                instances.push(Instance { model: m.to_cols_array(), info: [obj.facing as u32, animated.is_some() as u32, 0, 0] });
            }
            // The box round its placements, for Skip hidden scenery (track-scene.js `boundInstances`). Not a keyframed
            // model's: OpenMTM2 places those apart (`placeAnimatedObjects`), where occlusion.js never leaves them out.
            let placed: Vec<Mat4> = instances[base as usize..].iter().map(|i| Mat4::from_cols_array(&i.model)).collect();
            if let Some(b) = crate::occlusion::instances_box(&obj.mesh.positions, &placed, obj.facing).filter(|_| animated.is_none()) {
                object_boxes.insert(base, b);
            }
            // A placed model's cut-outs with Natural light: alpha to coverage (`cleanEdges`).
            geo.coverage = clean_edges;
            let first_vertex = geo.vertices.len() as u32;
            let draws = geo.add(&obj.mesh);
            geo.coverage = false;
            if let Some(k) = animated {
                keyframed_meshes.push(crate::keyframed::KeyframedMesh { keyframes: k, first_vertex, vertices: obj.mesh.vertex_count() as u32 });
            }
            for &dr in &draws {
                statics.push((dr, base, obj.placements.len() as u32));
                casters.push((dr, base, obj.placements.len() as u32));
            }
            if rt_on {
                let placed = instances[base as usize..].iter().enumerate().map(|(k, i)| (base + k as u32, Mat4::from_cols_array(&i.model))).collect();
                rt_objects.push((rt_draws(&draws), placed, obj.facing, animated.is_some()));
            }
            let scale = obj.placements.iter().map(|p| p.local_scale.iter().fold(0f32, |a, b| a.max(b.abs()))).fold(1f32, f32::max);
            object_draws.push((draws, reach * scale));
        }
        // Community Patch 4's trees and grass (vegetation.rs): each layer's mesh with the world's, its instances by chunk
        // after the placed objects' (`info.y` the chunk, `info.w` the band).
        // Community Patch 4's plants and the forest are the world's models too (`createVegetation`, `createForest` with the
        // model library): their cut-outs take the clean edges as the placed models' do.
        geo.coverage = clean_edges;
        let veg_parts = scene.vegetation.as_ref().map(|vs| {
            let draws: Vec<Vec<crate::vegetation::VegDraw>> = vs
                .layers
                .iter()
                .map(|l| {
                    geo.add(&l.mesh)
                        .into_iter()
                        .map(|dr| crate::vegetation::VegDraw { array: dr.array, double_sided: dr.key.double_sided, blended: dr.key.blended, coverage: dr.key.coverage, additive: dr.key.additive, zflip: dr.key.zflip, first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex })
                        .collect()
                })
                .collect();
            let first = instances.len() as u32;
            let chunks = crate::vegetation::chunk_layers(vs, first, &mut |i| instances.push(Instance { model: i.matrix, info: [0, i.chunk, 0, i.band] }));
            (vs, draws, chunks)
        });
        // 4x4 Evolution's trees (forest.rs): each model's mesh with the world's, its instances by chunk (`info.y` the
        // chunk, `info.x` 1 for a card turned to the camera); the models cast into the kept copies as the placed objects.
        let forest_parts = scene.forest.as_ref().map(|fs| {
            let draws: Vec<Vec<Draw>> = fs.models.iter().map(|m| geo.add(&m.mesh)).collect();
            let runs = crate::forest::chunk_runs(fs, instances.len() as u32, &mut |m, facing, chunk| instances.push(Instance { model: m, info: [facing as u32, chunk, 0, 0] }));
            for r in runs.iter().filter(|r| r.lod != crate::forest::ForestLod::Card) {
                for &dr in &draws[r.model] {
                    casters.push((dr, r.first_instance, r.count));
                }
            }
            let draws: Vec<Vec<crate::forest::ForestDraw>> = draws
                .iter()
                .map(|ds| ds.iter().map(|dr| crate::forest::ForestDraw { array: dr.array, double_sided: dr.key.double_sided, blended: dr.key.blended, coverage: dr.key.coverage, additive: dr.key.additive, zflip: dr.key.zflip, first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex }).collect())
                .collect();
            (fs, draws, runs)
        });
        geo.coverage = false;
        // AI life's bird (evo_life.rs), its mesh with the world's.
        let life_draws: Vec<crate::evo_life::LifeDraw> = scene
            .evo_life
            .as_ref()
            .map(|l| geo.add(&l.mesh).into_iter().map(|dr| crate::evo_life::LifeDraw { array: dr.array, double_sided: dr.key.double_sided, blended: dr.key.blended, additive: dr.key.additive, zflip: dr.key.zflip, first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex }).collect())
            .unwrap_or_default();
        // The recovery helicopter, its rotors and the pterodactyl (heli.rs), their meshes with the world's.
        // MTM2's blimp, its mesh with the world's.
        let blimp = scene.blimp.as_ref().map(|m| geo.add(m)).unwrap_or_default();
        let heli_parts = scene.heli.as_ref().map(|h| {
            let life = |dr: Draw| crate::evo_life::LifeDraw { array: dr.array, double_sided: dr.key.double_sided, blended: dr.key.blended, additive: dr.key.additive, zflip: dr.key.zflip, first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex };
            let airframe = h.airframe.as_ref().map(|m| geo.add(m)).unwrap_or_default();
            let rotors = if airframe.is_empty() || h.own_rotors { (Vec::new(), Vec::new()) } else { (geo.add(&crate::heli::blade_mesh()), geo.add(&crate::heli::disc_mesh())) };
            let teryl: Vec<crate::evo_life::LifeDraw> = h.teryl.as_ref().map(|t| geo.add(&t.mesh).into_iter().map(life).collect()).unwrap_or_default();
            (airframe, rotors, teryl)
        });
        let backdrops: Vec<Draw> = scene.backdrops.iter().flat_map(|m| geo.add(m)).collect();
        let loaded: Vec<LoadedTruck> = trucks
            .iter()
            .map(|t| {
                let ribbon_pbr = t.suspension.map_or([None, None], |r| {
                    let mut reg = |mat: &Material| {
                        mat.pbr.map(|p| {
                            let idx = geo.register_pbr(&p);
                            geo.rare.insert(PipeKey { double_sided: true, pbr: true, ..Default::default() });
                            idx
                        })
                    };
                    [reg(&r.bar), reg(&r.shock)]
                });
                let from = geo.vertices.len();
                let body = geo.add(&t.body);
                let body_template = geo.vertices[from..].to_vec();
                LoadedTruck {
                    parts: t.destructible.iter().map(|p| (p.vertices.clone(), crate::truck_parts::part_draws(&body, &p.indices))).collect(),
                    body_template,
                    body,
                    shaft: if t.suspension.is_some() { geo.add(&t.driveshaft) } else { Vec::new() },
                    ribbons: t.suspension,
                    flags: t.flags.clone(),
                    ribbon_pbr,
                    wheels: std::array::from_fn(|i| geo.add(&t.wheels[i])),
                    axles: std::array::from_fn(|i| geo.add(&t.axles[i])),
                    hubs: t.hubs,
                    tire_lift: t.tire_lift,
                    radius: truck_reach(t),
                    lamps: t.lamps.clone(),
                    glows: t.glows.iter().map(|g| geo.add(g)).collect(),
                }
            })
            .collect();
        // The 3D cockpits, each part in the body frame (render/cockpit3d.js `createCockpit3d`).
        let cockpits: Vec<LoadedCockpit> = scene
            .cockpits
            .iter()
            .map(|c| LoadedCockpit {
                bound: cab_bound(&c.cab),
                cab: geo.add(&c.cab),
                lit_cab: geo.add(&c.lit_cab),
                lit_parts: std::array::from_fn(|i| c.lit_parts[i].as_ref().map(|m| geo.add(m))),
                parts: std::array::from_fn(|i| c.parts[i].as_ref().map(|(m, p)| (geo.add(m), Vec3::new(p[0] as f32, p[1] as f32, -p[2] as f32)))),
                gear_lamps: std::array::from_fn(|i| geo.add(&c.gear_lamps[i])),
                shift_light: geo.add(&c.shift_light),
            })
            .collect();
        // Their triangles for the lens flare's cover (cockpit3d.js `covers`), only where the flare is drawn.
        let cab_covers: Vec<crate::sun_flare::CabCover> = if scene.weather.flare.is_some() {
            scene
                .cockpits
                .iter()
                .map(|c| {
                    let parts = c.parts.iter().flatten().map(|(m, p)| (m, Vec3::new(p[0] as f32, p[1] as f32, -p[2] as f32)));
                    crate::sun_flare::CabCover::new(&std::iter::once((&c.cab, Vec3::ZERO)).chain(parts).collect::<Vec<_>>())
                })
                .collect()
        } else {
            Vec::new()
        };
        let drag_beams: Vec<Draw> = scene.drag_beams.as_ref().map(|m| geo.add(m)).unwrap_or_default();
        // The keyframed models' poses are written into the vertices (keyframed.rs); the rays read the vertices and the
        // indices as their models' and for their texels (rt.rs).
        let rays_read = if rt_on { wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::BLAS_INPUT } else { wgpu::BufferUsages::empty() };
        let vertex_usage = if keyframed_meshes.is_empty() { wgpu::BufferUsages::VERTEX } else { wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE };
        let vertices = buffer(d, "vertices", bytemuck::cast_slice(&geo.vertices), vertex_usage | rays_read, &mut bytes);
        let keyframed = crate::keyframed::Keyframed::new(d, &mut self.shaders, &vertices, &keyframed_meshes).unwrap_or_else(|e| {
            eprintln!("keyframed models: {e}");
            None
        });
        bytes += keyframed.as_ref().map(|k| k.bytes).unwrap_or(0);
        let indices = buffer(d, "indices", bytemuck::cast_slice(&geo.indices), wgpu::BufferUsages::INDEX | rays_read, &mut bytes);
        let instance_buf = buffer(d, "instances", bytemuck::cast_slice(&instances), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, &mut bytes);
        // Room for every truck's slots twice over (the loose wheels, the ghost, the helicopters), and its lens groups'
        // glows.
        let glows = trucks.iter().map(|t| t.glows.len()).max().unwrap_or(0);
        // One more for MTM2's blimp.
        let truck_capacity = trucks.len().max(8) * (TRUCK_SLOTS * 2 + glows) + 1;
        let truck_instances = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("truck instances"),
            size: (truck_capacity * std::mem::size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        bytes += truck_instances.size();
        // The race's scenes as the rays see them (rt.rs), each model built now.
        let rt = match (&self.rt_empty, rt_on) {
            (Some(_), true) => {
                let mut b = crate::rt::RtBuilder::new(&geo.vertices, &geo.indices);
                b.terrain(&rt_terrain);
                for (draws, placed, facing, keyframed) in &rt_objects {
                    b.object(draws, placed, *facing, *keyframed, &|slot| rt_movable.contains(&slot));
                }
                let at = |slot: u32| instances.get(slot as usize).map(|i| Mat4::from_cols_array(&i.model)).unwrap_or(Mat4::IDENTITY);
                // Community Patch 4's plants that cast (vegetation.rs `casts`), chunk by chunk.
                if let Some((vs, draws, chunks)) = &veg_parts {
                    let models: Vec<Option<usize>> = vs
                        .layers
                        .iter()
                        .zip(draws)
                        .map(|(l, ds)| {
                            let rd: Vec<crate::rt::RtDraw> = ds.iter().filter(|dr| !dr.blended && !dr.additive).map(|dr| crate::rt::RtDraw { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, array: dr.array, ground: false }).collect();
                            if l.casts { b.model(&rd, false) } else { None }
                        })
                        .collect();
                    for (k, c) in chunks.iter().enumerate() {
                        b.veg_chunk(models.get(c.layer).copied().flatten(), k, (c.first_instance..c.first_instance + c.count).map(at).collect());
                    }
                }
                // 4x4 Evolution's trees as their models (the cards' runs left out: forest.rs `ForestLod`).
                if let Some((fs, draws, runs)) = &forest_parts {
                    let models: Vec<Option<usize>> = draws
                        .iter()
                        .map(|ds| {
                            let rd: Vec<crate::rt::RtDraw> = ds.iter().filter(|dr| !dr.blended && !dr.additive).map(|dr| crate::rt::RtDraw { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, array: dr.array, ground: false }).collect();
                            b.model(&rd, false)
                        })
                        .collect();
                    for (k, r) in runs.iter().enumerate().filter(|(_, r)| r.lod != crate::forest::ForestLod::Card) {
                        let card = fs.models.get(r.model).is_some_and(|m| m.card);
                        b.forest_run(models.get(r.model).copied().flatten(), k, card, (r.first_instance..r.first_instance + r.count).map(at).collect());
                    }
                }
                for t in &loaded {
                    let models = crate::rt::TruckModels {
                        body: b.model(&rt_draws(&t.body), false),
                        wheels: std::array::from_fn(|k| b.model(&rt_draws(&t.wheels[k]), false)),
                        axles: std::array::from_fn(|k| b.model(&rt_draws(&t.axles[k]), false)),
                        parts: t.parts.iter().map(|(_, draws)| b.model(&rt_draws(draws), false)).collect(),
                        body_first_vertex: t.body.first().map_or(0, |dr| dr.base_vertex.max(0) as u32),
                    };
                    b.truck(models);
                }
                if let Some((airframe, _, _)) = &heli_parts {
                    b.heli(&rt_draws(airframe));
                }
                b.moving_room(truck_capacity);
                // The art as the rays read it (rt.rs `Texels`).
                match crate::rt::Texels::new(d, &self.queue, &mut self.shaders, &array_textures) {
                    Ok(texels) => {
                        let mut r = b.finish(d, &self.queue, &vertices, &indices, texels);
                        if switches.lamp_shadows && self.visuals.pools {
                            r.make_beams(d, &mut self.shaders);
                        }
                        bytes += r.bytes;
                        eprintln!("ray tracing: {}, {} MB", r.summary, r.bytes >> 20);
                        Some(r)
                    }
                    Err(e) => {
                        eprintln!("ray tracing: {e}");
                        None
                    }
                }
            }
            _ => None,
        };
        let shadow_tex = |label: &str, size: u32, layers: u32, usage: wgpu::TextureUsages, bytes: &mut u64| {
            *bytes += (size * size * 4) as u64 * layers as u64;
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage,
                view_formats: &[],
            })
        };
        // The cascades are drawn only where the sun's shadows are not traced (rt.rs).
        let shadows_on = scene.sun_shadows && !rt_shadows;
        let map_size = if shadows_on { MAP_SIZE } else { 1 };
        // A 3D cockpit's own map: the layer after the cascades', or the only one where they are traced.
        let cab_layer = (scene.sun_shadows && !scene.cockpits.is_empty()).then_some(if shadows_on { CASCADES } else { 0 });
        let copy = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING;
        let map_count = if shadows_on { CASCADES as u32 + cab_layer.is_some() as u32 } else { 1 };
        let shadow_map = shadow_tex("sun shadow cascades", if cab_layer.is_some() { MAP_SIZE } else { map_size }, map_count, copy | wgpu::TextureUsages::RENDER_ATTACHMENT, &mut bytes);
        let kept = shadow_tex("sun shadow kept copies", map_size, CASCADES as u32, copy, &mut bytes);
        let array_view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let (map_array, kept_array) = (array_view(&shadow_map), array_view(&kept));
        let map_layers: Vec<wgpu::TextureView> = (0..map_count)
            .map(|i| {
                shadow_map.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        // The weather (Volumetric weather, docs/VISUALS.md "Weather"): the fog's state and noises in the view's group
        // (bindings 8 to 14), the rain and snow, the sun's disc and flare in the enhanced look.
        // The weather's and the water's parts, built beside the world's pipelines; a race that fell back to the game's
        // own picture (a switch whose shaders cannot be built) takes them again for it.
        let parts = parts();
        let parts = if self.visuals != *visuals { build_parts(&parts_in(self, self.pipelines.set.key.clone(), self.visuals)) } else { parts };
        let Parts { atmosphere, precipitation, mut flare, water, truck_reflection } = parts;
        let d = &self.device;
        // The flare dims as the realistic sky's clouds hide the sun.
        if let Some(fl) = flare.as_mut() {
            fl.see_sun_through(d, self.real_sky.as_ref().map(|r| r.sun_seen_view()));
        }
        bytes += atmosphere.bytes;
        // The rays' bindings: the race's scene, or an empty one where the device traces and the race does not.
        let rt_entries = || match (&rt, &self.rt_empty) {
            (Some(r), _) => r.view_entries(),
            (None, Some(e)) => e.view_entries(),
            _ => Vec::new(),
        };
        // The ray-traced post passes' group (post.rs: RTAO and RTGI), where the race traces either.
        let rt_post = match (&rt, &self.rt_post_layout) {
            (Some(r), Some(layout)) if self.visuals.rt.ambient_occlusion || self.visuals.rt.gi => Some(d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("rays: post"), layout, entries: &r.entries() })),
            _ => None,
        };
        let view_group = |inst: &wgpu::Buffer| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("view"),
                layout: &self.pipelines.view_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.view_buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: inst.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&map_array) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.shadow_sampler) },
                ]
                .into_iter()
                .chain(atmosphere.entries())
                .chain(rt_entries())
                .collect::<Vec<_>>(),
            })
        };
        let static_group = view_group(&instance_buf);
        let truck_group = view_group(&truck_instances);
        let caster_buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow casters"),
            size: CASTER_SLOTS as u64 * CASTER_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let caster_binding = wgpu::BufferBinding { buffer: &caster_buf, offset: 0, size: std::num::NonZeroU64::new(std::mem::size_of::<CasterUniform>() as u64) };
        let caster_group = |inst: &wgpu::Buffer| {
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow casters"),
                layout: &self.pipelines.caster_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(caster_binding.clone()) },
                    wgpu::BindGroupEntry { binding: 1, resource: inst.as_entire_binding() },
                ],
            })
        };
        let (shadow_static_group, shadow_truck_group) = (caster_group(&instance_buf), caster_group(&truck_instances));
        let restore_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow restore"),
            layout: &self.pipelines.restore_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(caster_binding.clone()) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&kept_array) },
            ],
        });
        // A cascade's kept copy: one bundle, its caster uniform at the cascade's slot.
        casters.sort_by_key(|(dr, _, _)| (dr.key.double_sided, dr.array));
        let shadow_bundles: Vec<(wgpu::RenderBundle, u32)> = if !shadows_on {
            Vec::new()
        } else {
            (0..CASCADES)
                .map(|i| {
                    let mut enc = d.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                        label: Some("shadow kept copy"),
                        color_formats: &[],
                        depth_stencil: Some(wgpu::RenderBundleDepthStencil { format: DEPTH, depth_read_only: false, stencil_read_only: true }),
                        sample_count: 1,
                        multiview: None,
                    });
                    enc.set_bind_group(0, &shadow_static_group, &[((SLOT_STATIC + i) as u64 * CASTER_STRIDE) as u32]);
                    enc.set_vertex_buffer(0, vertices.slice(..));
                    enc.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    let mut last: Option<(bool, usize)> = None;
                    for (dr, base, count) in &casters {
                        if last != Some((dr.key.double_sided, dr.array)) {
                            enc.set_pipeline(&self.pipelines.shadow_casters[dr.key.double_sided as usize]);
                            enc.set_bind_group(1, &arrays[dr.array], &[]);
                            last = Some((dr.key.double_sided, dr.array));
                        }
                        enc.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *base..*base + count);
                    }
                    // The ground in each copy of the world (instance k its copy k), from behind.
                    if !ground_casters.is_empty() {
                        enc.set_bind_group(0, &shadow_static_group, &[((SLOT_GROUND + i) as u64 * CASTER_STRIDE) as u32]);
                        enc.set_pipeline(&self.pipelines.ground_caster);
                        let n_copies = if scene.single_copy { 1 } else { 9 };
                        // The camera's copy (instance 0) by the fine level where there is one, the rest by the facets.
                        let first_coarse = if ground_fine_casters.is_empty() { 0 } else { 1 };
                        for dr in &ground_fine_casters {
                            enc.set_bind_group(1, &arrays[dr.array], &[]);
                            enc.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, 0..1);
                        }
                        for dr in ground_casters.iter().filter(|_| first_coarse < n_copies) {
                            enc.set_bind_group(1, &arrays[dr.array], &[]);
                            enc.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, first_coarse..n_copies);
                        }
                    }
                    (enc.finish(&wgpu::RenderBundleDescriptor { label: None }), (casters.len() + ground_casters.len() + ground_fine_casters.len()) as u32)
                })
                .collect()
        };
        let track_shadows = TrackShadows {
            enabled: shadows_on,
            map: shadow_map,
            map_layers,
            cab_layer,
            kept,
            caster_buf,
            static_group: shadow_static_group,
            truck_group: shadow_truck_group,
            restore_group,
            bundles: shadow_bundles,
        };

        // Lines: a line list.
        let mut line_verts: Vec<LineVertex> = Vec::new();
        for l in &scene.lines {
            let n = l.points.len();
            let segs = if l.closed { n } else { n.saturating_sub(1) };
            for i in 0..segs {
                line_verts.push(LineVertex { pos: l.points[i], color: l.color });
                line_verts.push(LineVertex { pos: l.points[(i + 1) % n], color: l.color });
            }
        }
        let line_buf = (!line_verts.is_empty()).then(|| buffer(d, "lines", bytemuck::cast_slice(&line_verts), wgpu::BufferUsages::VERTEX, &mut bytes));

        // Two bundles: the solid world (terrain, objects, the lines) and, after the sky, what is blended over it.
        statics.sort_by_key(|(dr, _, _)| (dr.key, dr.array));
        let copies = !scene.single_copy;
        let instance_count = instances.len() as u32;
        // With the volume and the backdrop drawn, the far fade dissolves the world into the backdrop
        // (`mtmFogDissolve`): the solid scenery's copies are recorded a second time drawn blended, and each frame a copy
        // reaching the fade is drawn so (`solidWhenNear`, by copy).
        let dissolve = atmosphere.on && scene.weather.backdrops && !scene.backdrops.is_empty();
        self.pipelines.need(d, &mut self.shaders, std::mem::take(&mut geo.rare));
        let fade = if dissolve {
            let key = self.pipelines.set.key.clone();
            let layouts = self.pipelines.world_layouts();
            fade_pipelines(d, &mut self.shaders, &layouts, &key, copies, &self.pipelines.needed).map_err(|e| eprintln!("shader: {e}")).ok()
        } else {
            None
        };
        // Community Patch 3's group (the sky its reflective materials mirror: track-scene.js `setReflectionSky`), where a
        // part has its shading; a white texel stands in where there is no sky (no material then mirrors one).
        let cp3_group = self.pipelines.needed.iter().any(|(_, k)| k.cp3).then(|| {
            let white;
            let view = match sky.as_ref() {
                Some(s) => &s.2,
                None => {
                    white = upload_array(d, &self.queue, &TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] }).0;
                    &white
                }
            };
            let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("cp3 sky"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cp3"),
                layout: &self.pipelines.cp3_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }],
            })
        });
        // Physically based material layers' group (sky IBL with mipmapped sampler + material storage table).
        let pbr_group = self.pipelines.needed.iter().any(|(_, k)| k.pbr).then(|| {
            let white;
            let view = match sky.as_ref() {
                Some(s) => &s.2,
                None => {
                    white = upload_array(d, &self.queue, &TextureArray { width: 1, height: 1, layers: vec![vec![255; 4]] }).0;
                    &white
                }
            };
            let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("pbr sky"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            });
            if geo.pbr_materials.is_empty() {
                geo.pbr_materials.push(pbr_mat_gpu(&crate::scene::PbrMaterial::default()));
            }
            let mat_buf = buffer(d, "pbr materials", bytemuck::cast_slice(&geo.pbr_materials), wgpu::BufferUsages::STORAGE, &mut bytes);
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("pbr"),
                layout: &self.pipelines.pbr_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: mat_buf.as_entire_binding() },
                ],
            })
        });
        let scenery = Scenery { statics, lines: line_buf.map(|b| (b, line_verts.len() as u32)), instance_count, copies, dissolve: fade.is_some(), cp3_group: cp3_group.clone(), pbr_group: pbr_group.clone() };
        let (solid, blend, fading) = scenery.record(d, &self.pipelines.set, &static_group, (&vertices, &indices), &arrays, fade.as_ref());
        let mut atmosphere = atmosphere;
        atmosphere.dissolve = !fading.is_empty();

        let sky_view = sky.as_ref().map(|s| s.2.clone());
        let sky = sky.map(|(bg, ub, _)| (bg, ub));
        let sun = Vec3::from(scene.sun_dir).normalize_or(Vec3::new(-1.0, 1.0, 0.0).normalize());

        bytes += precipitation.as_ref().map(|p| p.bytes).unwrap_or(0) + flare.as_ref().map(|f| f.bytes).unwrap_or(0);
        bytes += water.as_ref().map(|w| w.bytes).unwrap_or(0);
        let key = self.pipelines.set.key.clone();
        // Community Patch 4's fog volumes (track-scene.js `createFogVolumes`), in both looks and at every preset.
        let fog_volumes = match scene.fog_volumes.as_ref().map(|fv| crate::fog_volumes::FogVolumes::new(&self.device, &self.queue, &mut self.shaders, fv, &self.pipelines.view_layout, crate::water::Target { format: key.format, samples: key.samples }, &key.defines.clone())) {
            Some(Ok(v)) => v,
            Some(Err(e)) => {
                eprintln!("fog volumes: {e}");
                None
            }
            None => None,
        };
        bytes += fog_volumes.as_ref().map(|v| v.bytes).unwrap_or(0);
        // Community Patch 4's trees and grass (track-scene.js `createVegetation`), in both looks.
        let vegetation = veg_parts.filter(|(_, _, c)| !c.is_empty()).and_then(|(vs, draws, chunks)| {
            let target = crate::water::Target { format: key.format, samples: key.samples };
            crate::vegetation::Vegetation::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.art_layout, shadows_on.then_some(&self.pipelines.caster_layout), world_vertex_layout(), target, &key.defines.clone(), vs, draws, chunks)
                .map_err(|e| eprintln!("vegetation: {e}"))
                .ok()
        });
        bytes += vegetation.as_ref().map(|v| v.bytes).unwrap_or(0);
        // 4x4 Evolution's trees, grass and birds (track-scene.js `createForest`, render/evo-grass.js, render/evo-life.js).
        let evo_target = || crate::water::Target { format: key.format, samples: key.samples };
        let forest = forest_parts.filter(|(_, _, r)| !r.is_empty()).and_then(|(fs, draws, runs)| {
            crate::forest::Forest::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.art_layout, world_vertex_layout(), evo_target(), &key.defines, fs, draws, runs).map_err(|e| eprintln!("forest: {e}")).ok()
        });
        let evo_grass = scene.evo_grass.as_ref().and_then(|g| {
            crate::evo_grass::EvoGrass::new(&self.device, &self.queue, &mut self.shaders, &self.pipelines.view_layout, evo_target(), &key.defines, g).map_err(|e| eprintln!("evo grass: {e}")).ok()
        });
        let evo_life = scene.evo_life.as_ref().filter(|_| !life_draws.is_empty()).and_then(|l| {
            crate::evo_life::EvoLife::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.art_layout, world_vertex_layout(), evo_target(), &key.defines, l, life_draws).map_err(|e| eprintln!("evo life: {e}")).ok()
        });
        let heli = scene.heli.as_ref().zip(heli_parts).map(|(h, (airframe, (blades, disc), teryl_draws))| {
            let teryl = h.teryl.as_ref().filter(|_| !teryl_draws.is_empty()).and_then(|ts| {
                crate::evo_life::EvoLife::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.art_layout, world_vertex_layout(), evo_target(), &key.defines, ts, teryl_draws).map_err(|e| eprintln!("pterodactyl: {e}")).ok().map(|l| (l, ts.frames.len(), h.teryl_frame_seconds))
            });
            LoadedHeli { airframe, blades, disc, teryl, clock: 0.0, flights: Vec::new() }
        });
        bytes += heli.as_ref().and_then(|h| h.teryl.as_ref()).map(|t| t.0.bytes).unwrap_or(0);
        bytes += forest.as_ref().map(|v| v.bytes).unwrap_or(0) + evo_grass.as_ref().map(|v| v.bytes).unwrap_or(0) + evo_life.as_ref().map(|v| v.bytes).unwrap_or(0);
        // The ground's water group: its bed under "Reflective water", the ripples' field for "Rain puddles".
        let water_bed = (self.visuals.on.water || self.visuals.on.puddles).then(|| crate::water::Bed::new(&self.device, &self.queue, water.as_ref().and_then(|w| w.ripple_view()), self.visuals.water_real));
        // The ground (ground.rs), drawn after the rest of what is opaque.
        if ground_pipelines.as_ref().is_some_and(|p| p.key.detail || p.key.puddles || p.key.snow) && self.shared_noise.is_none() {
            let n = crate::ground::SharedNoise::new(d, &self.queue);
            bytes += n.bytes;
            self.shared_noise = Some(n);
        }
        let ground = ground_pipelines.filter(|_| ground_runs.plain.is_some() || !ground_runs.chunks.is_empty()).map(|pipelines| {
            let atlas_texture = scene.ground_art.filter(|_| ground_stack.is_none()).and_then(|a| array_textures.get(a.array as usize + 1)).map(|t| &t.0);
            let g = crate::ground::Ground::new(
                d,
                &self.queue,
                pipelines,
                crate::ground::GroundInput { scene, runs: ground_runs, classic: !self.filtered, sky: sky_view.as_ref(), atlas_texture, stacks: ground_stack, noise: self.shared_noise.as_ref() },
            );
            bytes += g.bytes;
            g
        });
        self.track = Some(Track {
            gantry: if self.visuals.on.lamps { crate::start_lamps::bars_of(&scene.objects, scene.forest.as_ref()) } else { Vec::new() },
            track_lights: scene.track_lights.clone(),
            ground,
            world_ft: if scene.world_ft > 0.0 { scene.world_ft as f64 } else { 8192.0 },
            copies,
            vertices,
            indices,
            instances: instance_buf,
            static_group,
            identity_slot,
            arrays,
            solid,
            fading,
            blend,
            instance_count,
            scenery,
            backdrops,
            moving,
            trucks: loaded,
            truck_instances,
            truck_group,
            truck_capacity,
            sky,
            sky_plane: scene.sky.as_ref().and_then(|s| s.flat).map(|_| sky_plane_mesh(&self.device)),
            lamp_colours: scene.lamp_colours,
            light_scene: (self.visuals.light || self.visuals.on.gloss || self.visuals.pbr).then(|| crate::light_rig::LightScene::new(scene)),
            light_tint: scene.light_tint.unwrap_or([1.0; 3]),
            ground_casts: !ground_casters.is_empty(),
            ground_tone: scene.ground_weather.ground_tone,
            sun: [sun.x, sun.y, sun.z],
            object_draws,
            shadows: track_shadows,
            bytes,
            array_textures,
            cockpits,
            drag_beams,
            water,
            water_bed,
            fog_volumes,
            vegetation,
            forest,
            evo_grass,
            evo_life,
            heli,
            blimp,
            blimp_at: None,
            cycles: std::mem::take(&mut geo.cycles),
            keyframed,
            collision: None,
            object_boxes,
            occlusion: None,
            // Each shell model's placements (copy 0's: the kept copies draw those) by their instances.
            shells: shadows_on
                .then(|| crate::shells::Shells::new(&scene.shadow_shells, &|o| scene.objects.get(o).map(|obj| (0..obj.placements.len() as u32).map(|k| (object_bases[o] + k, obj.facing as u32)).collect()).unwrap_or_default(), !scene.single_copy, scene.world_ft as f64))
                .flatten(),
            truck_reflection,
            rt_post,
            rt: rt.map(std::cell::RefCell::new),
            rt_shadows,
            weather: TrackWeather { atmosphere, precipitation, flare, last_time: None, cab_covers },
        });
        let cascades = if self.visuals.light { Cascades::new(scene.world_ft).natural() } else { Cascades::new(scene.world_ft) };
        self.shadow_frames = ShadowFrames { cascades, ..Default::default() };
        // The keyframed placements cast with what moves from the start (their instances' `info.y` 1).
        for (slot, m, object, reach) in keyframed_loose {
            self.shadow_frames.loose.insert(slot, (m, object, reach));
        }
    }

    /// The race camera's culling, after `load_track`: the boxes watched, their pipeline and the race camera's culled
    /// bundles. What is wholly out of view is always left out (three.js `frustumCulled`); `on` is Skip hidden scenery
    /// (Options; race.js `createOcclusion` with `occlusionCulling`), which also leaves out what is hidden behind
    /// something. Without indirect draws from a first instance everything is drawn.
    fn load_occlusion(&mut self, on: bool) {
        let Some(t) = self.track.as_mut() else { return };
        t.occlusion = None;
        if !self.device.features().contains(wgpu::Features::INDIRECT_FIRST_INSTANCE) {
            return;
        }
        let statics: Vec<crate::occlusion::StaticDraw> = t
            .scenery
            .statics
            .iter()
            .map(|(dr, base, count)| crate::occlusion::StaticDraw { first_index: dr.first_index, index_count: dr.index_count, base_vertex: dr.base_vertex, first_instance: *base, instance_count: *count, watched: t.object_boxes.get(base).copied() })
            .collect();
        let chunks = t.ground.as_ref().map(|g| g.chunk_boxes()).unwrap_or_default();
        let target = crate::water::Target { format: self.pipelines.set.key.format, samples: self.pipelines.set.key.samples };
        let copies = if t.scenery.copies { 9 } else { 1 };
        match crate::occlusion::Occlusion::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, target, &statics, copies, t.instance_count, &chunks, t.world_ft as f32, on) {
            Ok(o) => {
                let (solid, blend) = t.scenery.record_culled(&self.device, &self.pipelines.set, &t.static_group, (&t.vertices, &t.indices), &t.arrays, &o.args);
                t.bytes += o.bytes();
                t.occlusion = Some((o, solid, blend));
            }
            Err(e) => eprintln!("skip hidden scenery: {e}"),
        }
    }

    /// The picture the passes after the world's draw on (the lamps', the particles', the game's dust), its samples, and
    /// whether it is the lens's half floats: in the headset its eyes without the sRGB encoding, at their samples
    /// (renderer_xr.rs draws these passes on `EyeViews::gamma`), with no chain of passes after them; else the chain's.
    fn after_target(&self) -> (wgpu::TextureFormat, u32, bool) {
        if let Some(xr) = &self.xr {
            return (gamma_format(xr.eye_format()), xr.eye_samples(), false);
        }
        match &self.post {
            Some(p) => (if p.chain.lens { crate::post::HDR } else { gamma_format(self.config.format) }, p.chain.samples, p.chain.lens),
            None => (gamma_format(self.config.format), 1, false),
        }
    }

    /// Makes the particles' and the ruts' pipelines for the loaded track while "Rich particles" is on (and `wanted`: not
    /// for a fly-by), and the scene's depth readable for them; otherwise lets them go (the picture as it was). Called as
    /// the race loads, after `load_track`. `tread` is the game's `TREAD` art (RGBA, its side), or none.
    fn load_particles(&mut self, wanted: bool, tread: Option<(&[u8], u32)>) {
        self.particles = None;
        self.ruts = None;
        // The ground lets go of the soft ground's map the ruts drew (PBR material layers).
        if let Some(g) = self.track.as_mut().and_then(|t| t.ground.as_mut()) {
            g.set_ruts(&self.device, None, [0.0; 4]);
        }
        let on = wanted && self.visuals.on.particles && self.track.is_some();
        // The window's depth is made again for it as the renderer takes the race (`Renderer::adopt`).
        self.depth_read = on;
        if !on {
            return;
        }
        if let Some(p) = self.post.as_mut() {
            p.read_depth();
        }
        let (format, samples, lens) = self.after_target();
        let target = crate::particles::ParticleTarget { format, samples, lens };
        let defines = self.visuals.defines();
        match crate::particles::Particles::new(&self.device, &self.queue, &mut self.shaders, &self.pipelines.view_layout, &defines, target) {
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
        let inputs = crate::tire_tracks::RutInputs {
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
        match crate::tire_tracks::Ruts::new(&self.device, &self.queue, &mut self.shaders, &self.pipelines.view_layout, &defines, key.format, key.samples, tread, inputs) {
            Ok(r) => self.ruts = Some(r),
            Err(e) => eprintln!("rich particles' tracks: {e}"),
        }
    }

    /// Makes the game's own dust, tracks, sparks and drops' pipelines for the loaded track while "Rich particles" is
    /// off (`wanted`: not for a fly-by), from the game's art (tire-effects.js with `rich` null); else lets them go.
    fn load_classic_effects(&mut self, wanted: bool, art: Option<&crate::classic_effects::ClassicArt>) {
        self.classic = None;
        let (true, false, true, Some(art)) = (wanted, self.visuals.on.particles, self.track.is_some(), art) else { return };
        // The lamps' picture: without the sRGB encoding, or the lens's half floats.
        let (format, samples, linear) = self.after_target();
        match crate::classic_effects::ClassicEffects::new(&self.device, &self.queue, &mut self.shaders, &self.pipelines.view_layout, format, samples, linear, self.visuals.rt.shadows, art) {
            Ok(c) => self.classic = Some(c),
            Err(e) => eprintln!("the game's dust: {e}"),
        }
    }

    /// Makes 4x4 Evolution's particles' pipeline (`evo`: "Evo particles" on its tracks) and MTM1's particles' and marks'
    /// (`mtm1`: "MTM1 particles") for the loaded track (race.js `createEvoParticles`, `createMtm1Particles`); with
    /// neither, nothing. Called as the race loads, after `load_track`.
    fn load_tire_debris(&mut self, evo: bool, mtm1: bool) {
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

    /// Makes the extension scene's pipelines for the loaded track (`createExtensionScene`), only what `needs` asks; a race
    /// without a mode that draws builds none. Called as the race loads, after `load_track`.
    fn load_extension_scene(&mut self, needs: crate::extensions::gpu::Needs) {
        self.extension = None;
        if !needs.any() || self.track.is_none() {
            return;
        }
        let key = &self.pipelines.set.key;
        let defines = self.visuals.defines();
        match crate::extensions::gpu::ExtensionGpu::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.world_layout, &defines, &key.defines, key.format, key.samples, needs) {
            Ok(mut g) => {
                g.write_meshes(&self.queue);
                self.extension = Some(g);
            }
            Err(e) => eprintln!("extension scene: {e}"),
        }
    }
}

/// The middle of a cab's box and how far its corners are from it, feet.
fn cab_bound(cab: &SceneMesh) -> (Vec3, f32) {
    let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for p in cab.positions.chunks_exact(3) {
        lo = lo.min(Vec3::from_slice(p));
        hi = hi.max(Vec3::from_slice(p));
    }
    if lo.x > hi.x { (Vec3::ZERO, 1.0) } else { ((lo + hi) / 2.0, (hi - lo).length() / 2.0) }
}

impl Renderer {
    /// Draws the 3D cockpit into its own map of the sun (`shadows::cab_fit`) and returns its light; None on a track
    /// without one. Every solid face casts from both sides: the roof's looks down, away from the sun.
    pub(crate) fn draw_cab_shadow(&self, enc: &mut wgpu::CommandEncoder, t: &Track, to_sun: Vec3, (center, radius): (Vec3, f32), draws: &[(&Draw, u32)], stats: &mut FrameStats) -> Option<crate::shadows::CabFit> {
        use crate::shadows::{self, CasterUniform, CASTER_STRIDE, MODE_TRUCK, SLOT_CAB};
        let sh = &t.shadows;
        let layer = sh.cab_layer?;
        let fit = shadows::cab_fit(to_sun, center, radius);
        let cu = CasterUniform { view_proj: fit.view_proj.to_cols_array(), turn: [0.0, 1.0, 0.0, 0.0], mode: [0, layer as u32, MODE_TRUCK, 0], copies: [[0.0; 4]; 9] };
        let at = SLOT_CAB as u64 * CASTER_STRIDE;
        self.queue.write_buffer(&sh.caster_buf, at, bytemuck::bytes_of(&cu));
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cockpit shadows"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &sh.map_layers[layer],
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: self.timer.as_ref().and_then(|t| t.begin(crate::timing::SHADOWS)),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_vertex_buffer(0, t.vertices.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.set_pipeline(&self.pipelines.shadow_casters[1]);
        pass.set_bind_group(0, &sh.truck_group, &[at as u32]);
        for (dr, slot) in draws.iter().filter(|(dr, _)| !dr.key.blended && !dr.key.additive) {
            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, *slot..*slot + 1);
            stats.draw_calls += 1;
            stats.triangles += (dr.index_count / 3) as u64;
        }
        Some(fit)
    }
}
