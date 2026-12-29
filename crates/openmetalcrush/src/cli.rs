//! The command line. Until the asset build is wired in, a race comes from a recorded session (`--fixture`).

pub const USAGE: &str = "Usage: openmetalcrush [--menu <screen>] [options]      the game, from the Start screen
       openmetalcrush --track <SIT> [options]
       openmetalcrush --pod <add-on.pod> [options]
       openmetalcrush --fixture <case> [options]

  --track <SIT>          the track to race: TPARK, TPARK.SIT or WORLD\\TPARK.SIT
  --pod <file.pod>       an add-on archive mounted before the install (may be given more than once); its one level is
                         raced when --track is not given
                         a game folder (4x4 Evolution, CPR) is mounted whole, as the POD manager adds one
  --install <folder>     the MTM2 install, mounted through POD.INI (default: the folder Options keeps, else the
                         executable's folder when it has a POD.INI, else $OPENMTM2_GAMES/mtm2, else ~/games/mtm2)
  --rules <physics>      omtm2 (default), mtm2, mtm1, cp4, ...
  --mode <mode>          the race's mode with --track: circuit (default), drag
  --game-mode <id>       with --track, an extension mode the track takes (race-rumble, hockey, tag...; a dev check):
                         the SIT's grid in its teams and roles by the stored settings
  --difficulty <n>       the computer trucks' difficulty (default 2)
  --truck <file.TRK>     the player's truck (default the SIT's grid truck)
  --weather <n>          0 clear (default), 1 cloudy, 2 foggy, 3 dense fog, 4 rain, 5 snow, 6 dusk, 7 night, 8 pitch black
  --look classic|enhanced  the look (default enhanced, as OpenMTM2's)
  --backdrops            draw the track's backdrops (OpenMTM2's Track backdrops option, off by default)
  --graphics <preset>    this run's Enhanced graphics preset: auto, off, low, high, max (not stored)
  --aa <way>             this run's anti-aliasing: auto, off, msaa, fxaa, smaa, taa (not stored)
  --scale <share>        this run's picture size: 1, 0.85, 0.75, 0.66 or 0.5 (not stored)
  --water-reflections    this run with MTM2 Water reflections on (not stored; a dev check)
  --truck-reflections    this run with MTM2 Truck reflections on (not stored; a dev check)
  --rt-shadows           this run with Ray-traced shadows on, where the graphics card has ray queries (not stored;
                         a dev check)
  --rt-ao                with --rt-shadows, this run with Ray-traced ambient occlusion on (not stored; a dev check)
  --rt-gi                with --rt-shadows, this run with Ray-traced global illumination on (not stored; a dev check)
  --rt-reflections       with --rt-shadows, this run with Ray-traced reflections on (not stored; a dev check)
  --normal-water         this run with Always On Normal-Water (not stored; a dev check)
  --puddles              this run with Rain puddles on (not stored; a dev check)
  --rt <parts>           this run with ray tracing's parts on, where the graphics card traces rays: all, or any of
                         shadows, reflections, ao, lamps, comma separated (not stored; a dev check)
  --realistic-sky        this run with the realistic sky in place of the painted one (not stored; a dev check)
  --clouds <0-3>         this run with the realistic sky and its clouds at that step: 0 none, 1 Low, 2 Medium,
                         3 High (not stored; a dev check)
  --realistic-water      this run with Reflective water and Realistic water on (its default): the world mirrored whole
                         in the water, the crests lit through, the waves' light on the bed (not stored; a dev check)
  --pbr                  this run with physically based material layers over stock models, trucks and terrain
  --material-pack <dir>  an external PBR material layer pack folder layered over stock art (repeatable; implies --pbr)
  --pbr-strength <0-200> surface relief strength percent for PBR material layers (default 100)
  --no-pbr-auto          disable in-memory PBR map synthesis (use pack maps and scalar PBR rules only)
  --dump-materials <file.json>  write a clean-room starter material pack manifest for the loaded track (no game art)
  --dust <0-3>           this run's Dust slider, None to Many (not stored): --dust 3 --settle 0.5 benches thick dust
  --fixture <case>       race a recorded session, fixtures/sim/<case>/init.json (TPARK-omtm2, CHICAGO-omtm2, ...),
                         drawn as the debug view (the dev path)
  --fixtures <dir>       where the cases are (default fixtures/sim, or OMC_SIM_FIXTURES)
  --autopilot            the player's truck on the full autopilot
  --nn-policy <file.json>  drive with an ai-lab NeuralPolicy JSON (overrides the embedded neural autopilot)
  --nn-trucks player|cpu|both  which trucks the neural autopilot drives (default: the Options setting; player with --nn-policy)
  --bench <seconds>      measure that long after settling, print a JSON report and quit
  --settle <seconds>     driving before the measurement starts (default 3)
  --freeze               hold the picture at one frame for the measurement (a steady GPU figure)
  --out <file>           write the report there instead of stdout
  --shot <file.bmp>      with --bench, save the measurement's last picture
  --hidden               never show the window nor take the focus: frames are drawn offscreen (implied by --bench
                         and --shot)
  --show                 with --bench or --shot, show the window after all
  --size <W>x<H>         the window's size in pixels, fixed
  --vsync on|off         wait for the display (default on; off with --bench)
  --fullscreen           start full screen (F11 or Alt+Enter toggles)
  --camera-system <id>   omtm2 (default), mtm2, mtm1, evo
  --view <n>             the view to start in
  --replay <file.rpl>    play a saved replay on its track (replay.js's Open)
  --menu <screen>        open the menus on a screen: start, drivers, races, garage, hall, about, manual,
                         tournament, drag-event, net-connect, rooms (with --shot: a hidden run that saves the screen's
                         picture)
  --panel <name>         with --menu, a panel opened over the screen (a dev check; with --shot, its hidden picture):
                         pod-manager, kpodman-lite, kpodman-lite:lists, kpodman-lite:prefs, kpodman-lite:about
  --invite <link>        an online room's invite link (...?room=CODE&server=address): the room joined at once
  --vr                   start in VR headset mode through OpenXR (PCVR via Vulkan)
  --vr-mock              start in simulated stereo VR mode on the desktop window (for testing without a headset)
  --vr-view <view>       starting VR view for this run: cab, chase-near or chase-far (not stored)";

#[derive(Debug, Clone, Default)]
pub struct Args {
    pub track: Option<String>,
    pub pods: Vec<String>,
    pub install: Option<String>,
    pub rules: Option<String>,
    pub mode: Option<String>,
    /// `--game-mode`: an extension mode for a `--track` run (a dev check).
    pub game_mode: Option<String>,
    pub difficulty: Option<i32>,
    pub truck: Option<String>,
    pub weather: Option<i32>,
    pub look: Option<String>,
    pub backdrops: bool,
    pub fixture: Option<String>,
    pub fixtures: Option<String>,
    pub autopilot: bool,
    /// `--nn-policy`: an ai-lab NeuralPolicy JSON to drive the selected trucks.
    pub nn_policy: Option<String>,
    /// `--nn-trucks player|cpu|both`: who the neural policy drives (empty: Options setting).
    pub nn_trucks: String,
    pub bench: Option<f64>,
    pub settle: f64,
    pub freeze: bool,
    pub out: Option<String>,
    pub shot: Option<String>,
    pub hidden: bool,
    pub show: bool,
    pub size: Option<(u32, u32)>,
    pub vsync: Option<bool>,
    pub fullscreen: bool,
    pub camera_system: String,
    pub view: Option<u32>,
    /// A saved replay to play (`--replay`).
    pub replay: Option<String>,
    /// The menus opened on this screen (`--menu`); with `--shot`, a hidden run that saves its picture.
    pub menu: Option<String>,
    /// An online room's invite link (`--invite`, OpenMTM2's `?room=CODE&server=address`).
    pub invite: Option<String>,
    /// A panel opened over the menus (`--panel`, a dev check): pod-manager, kpodman-lite[:lists|:prefs|:about].
    pub panel: Option<String>,
    /// This run's graphics preset, anti-aliasing and picture size over the stored settings (`--graphics`, `--aa`,
    /// `--scale`), for the harness.
    pub graphics: Option<omc_rules::graphics::GraphicsChoice>,
    pub aa: Option<omc_rules::aa::AaChoice>,
    pub scale: Option<f64>,
    /// Dev checks of switches the presets do not set (`--water-reflections`, `--truck-reflections`, `--normal-water`,
    /// `--puddles`, `--gtao`, `--ssr`, `--taau`, `--sharpness`): this run only, not stored.
    pub water_reflections: bool,
    pub truck_reflections: bool,
    pub rt_shadows: bool,
    pub rt_ao: bool,
    pub rt_gi: bool,
    pub rt_reflections: bool,
    pub normal_water: bool,
    pub puddles: bool,
    pub gtao: bool,
    pub ssr: bool,
    pub taau: bool,
    pub sharpness: Option<u32>,
    /// `--rt`: ray tracing's parts for this run (sun shadows, reflections, ambient occlusion, global illumination, lamp shadows).
    pub rt: [bool; 5],
    /// `--realistic-sky`, `--clouds`: the realistic sky for this run, and its clouds' step.
    pub realistic_sky: bool,
    pub clouds: Option<u32>,
    /// `--realistic-water`: Reflective water with "Realistic water" for this run.
    pub realistic_water: bool,
    /// `--pbr`, `--material-pack`, `--pbr-strength`, `--no-pbr-auto`, `--dump-materials`: PBR material layer overrides.
    pub pbr: bool,
    pub material_packs: Vec<String>,
    pub pbr_strength: Option<u32>,
    pub no_pbr_auto: bool,
    pub dump_materials: Option<String>,
    /// This run's Dust slider, 0 to 3 (`--dust`: Many to bench in thick dust at the start).
    pub dust: Option<u32>,
    /// `--graphics-api auto|dx12|vulkan`: this run's graphics API on Windows over the stored setting.
    pub graphics_api: Option<omc_rules::settings::GraphicsApi>,
    /// `--vr`: start in OpenXR headset mode.
    pub vr: bool,
    /// `--vr-mock`: start in simulated desktop stereo VR mode.
    pub vr_mock: bool,
    /// `--vr-view cab|chase-near|chase-far`: override starting VR view for this run.
    pub vr_view: Option<omc_rules::vr::settings::VrView>,
    /// Filled in when the first frame is shown.
    pub load_ms: Option<f64>,
}

pub fn parse(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args { settle: 3.0, camera_system: "omtm2".into(), ..Default::default() };
    let num = |v: Option<String>, what: &str| -> Result<f64, String> { v.and_then(|s| s.parse().ok()).ok_or(format!("{what} needs a number")) };
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--track" => a.track = Some(it.next().ok_or("--track needs a SIT")?),
            "--pod" => a.pods.push(it.next().ok_or("--pod needs a file")?),
            "--install" => a.install = Some(it.next().ok_or("--install needs a folder")?),
            "--rules" => a.rules = Some(it.next().ok_or("--rules needs a physics")?),
            "--mode" => a.mode = Some(it.next().ok_or("--mode needs a mode")?),
            "--game-mode" => a.game_mode = Some(it.next().ok_or("--game-mode needs a mode")?),
            "--difficulty" => a.difficulty = Some(num(it.next(), "--difficulty")? as i32),
            "--truck" => a.truck = Some(it.next().ok_or("--truck needs a file")?),
            "--weather" => a.weather = Some(num(it.next(), "--weather")? as i32),
            "--look" => a.look = Some(it.next().ok_or("--look needs classic or enhanced")?),
            "--backdrops" => a.backdrops = true,
            "--fixture" => a.fixture = Some(it.next().ok_or("--fixture needs a case")?),
            "--fixtures" => a.fixtures = Some(it.next().ok_or("--fixtures needs a folder")?),
            "--autopilot" => a.autopilot = true,
            "--nn-policy" => a.nn_policy = Some(it.next().ok_or("--nn-policy needs a file")?),
            "--nn-trucks" => {
                let v = it.next().ok_or("--nn-trucks needs player, cpu or both")?;
                if !matches!(v.to_ascii_lowercase().as_str(), "player" | "cpu" | "both") {
                    return Err("--nn-trucks must be player, cpu or both".into());
                }
                a.nn_trucks = v;
            }
            "--bench" => a.bench = Some(num(it.next(), "--bench")?),
            "--settle" => a.settle = num(it.next(), "--settle")?,
            "--freeze" => a.freeze = true,
            "--shot" => a.shot = Some(it.next().ok_or("--shot needs a file")?),
            "--panel" => a.panel = Some(it.next().ok_or("--panel needs a panel")?),
            "--hidden" => a.hidden = true,
            "--show" => a.show = true,
            "--out" => a.out = Some(it.next().ok_or("--out needs a file")?),
            "--size" => {
                let s = it.next().ok_or("--size needs WxH")?;
                let (w, h) = s.split_once('x').ok_or("--size is WxH")?;
                a.size = Some((w.parse().map_err(|_| "--size is WxH")?, h.parse().map_err(|_| "--size is WxH")?));
            }
            "--vsync" => a.vsync = Some(it.next().as_deref() != Some("off")),
            "--fullscreen" => a.fullscreen = true,
            "--graphics-api" => {
                let v = it.next().unwrap_or_default();
                a.graphics_api = Some(omc_rules::settings::GraphicsApi::parse(&v).ok_or("--graphics-api is auto, dx12 or vulkan")?);
            }
            "--camera-system" => a.camera_system = it.next().ok_or("--camera-system needs an id")?,
            "--view" => a.view = Some(num(it.next(), "--view")? as u32),
            "--replay" => a.replay = Some(it.next().ok_or("--replay needs a file")?),
            "--menu" => a.menu = Some(it.next().ok_or("--menu needs a screen")?),
            "--invite" => a.invite = Some(it.next().ok_or("--invite needs a link")?),
            "--graphics" => a.graphics = Some(omc_rules::graphics::GraphicsChoice::parse(&it.next().unwrap_or_default()).ok_or("--graphics is auto, off, low, high, max or custom")?),
            "--aa" => a.aa = Some(omc_rules::aa::AaChoice::parse(&it.next().unwrap_or_default()).ok_or("--aa is auto, off, msaa, fxaa, smaa or taa")?),
            "--scale" => a.scale = Some(num(it.next(), "--scale")?),
            "--water-reflections" => a.water_reflections = true,
            "--truck-reflections" => a.truck_reflections = true,
            "--rt-shadows" => a.rt_shadows = true,
            "--rt-ao" => a.rt_ao = true,
            "--rt-gi" => a.rt_gi = true,
            "--rt-reflections" => a.rt_reflections = true,
            "--normal-water" => a.normal_water = true,
            "--puddles" => a.puddles = true,
            "--gtao" => a.gtao = true,
            "--ssr" => a.ssr = true,
            "--taau" => a.taau = true,
            "--rt" => {
                for part in it.next().unwrap_or_default().split(',').map(str::trim) {
                    match part {
                        "all" => a.rt = [true; 5],
                        "shadows" => a.rt[0] = true,
                        "reflections" => a.rt[1] = true,
                        "ao" => a.rt[2] = true,
                        "gi" => a.rt[3] = true,
                        "lamps" => a.rt[4] = true,
                        _ => return Err("--rt takes all, or shadows, reflections, ao, gi and lamps, comma separated".into()),
                    }
                }
            }
            "--realistic-sky" => a.realistic_sky = true,
            "--realistic-water" => a.realistic_water = true,
            "--clouds" => a.clouds = Some((num(it.next(), "--clouds")? as u32).min(3)),
            "--pbr" => a.pbr = true,
            "--material-pack" => {
                a.material_packs.push(it.next().ok_or("--material-pack needs a folder")?);
                a.pbr = true;
            }
            "--pbr-strength" => {
                a.pbr_strength = Some((num(it.next(), "--pbr-strength")? as u32).min(omc_rules::materials::MAX_PBR_STRENGTH));
                a.pbr = true;
            }
            "--no-pbr-auto" => a.no_pbr_auto = true,
            "--dump-materials" => a.dump_materials = Some(it.next().ok_or("--dump-materials needs a file path")?),
            "--sharpness" => a.sharpness = Some((num(it.next(), "--sharpness")? as u32).min(100)),
            "--dust" => a.dust = Some((num(it.next(), "--dust")? as u32).min(3)),
            "--vr" => a.vr = true,
            "--vr-mock" => a.vr_mock = true,
            "--vr-view" => {
                let v = it.next().unwrap_or_default();
                a.vr_view = Some(omc_rules::vr::settings::VrView::parse(&v).ok_or("--vr-view is cab, chase-near or chase-far")?);
            }
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown option {other}\n\n{USAGE}")),
        }
    }
    Ok(a)
}

impl Args {
    /// This run's graphics preset, anti-aliasing and picture size over `settings` (`--graphics`, `--aa`, `--scale`).
    pub fn override_graphics(&self, settings: &mut omc_rules::settings::Settings) {
        if let Some(g) = self.graphics {
            settings.graphics = g;
        }
        if let Some(aa) = self.aa {
            settings.aa = aa;
        }
        if let Some(s) = self.scale {
            settings.render_scale = s;
        }
        settings.water_reflections |= self.water_reflections;
        settings.truck_reflections |= self.truck_reflections;
        settings.rt_shadows |= self.rt_shadows || self.rt[0];
        settings.rt_reflections |= self.rt_reflections || self.rt[1];
        settings.rt_ambient_occlusion |= self.rt_ao || self.rt[2];
        settings.rt_gi |= self.rt_gi || self.rt[3];
        settings.rt_lamp_shadows |= self.rt[4];
        settings.cp4_water_normal_always |= self.normal_water;
        settings.ambient_occlusion |= self.gtao;
        settings.screen_space_reflections |= self.ssr;
        settings.taau |= self.taau;
        settings.realistic_sky |= self.realistic_sky || self.clouds.is_some();
        if let Some(c) = self.clouds {
            settings.cloud_quality = c;
        }
        settings.realistic_water |= self.realistic_water;
        settings.enhanced_water |= self.realistic_water;
        settings.pbr_materials |= self.pbr || !self.material_packs.is_empty();
        if let Some(s) = self.pbr_strength {
            settings.pbr_material_strength = s;
        }
        if self.no_pbr_auto {
            settings.pbr_auto_maps = false;
        }
        if let Some(sh) = self.sharpness {
            settings.sharpness = sh;
        }
        if let Some(d) = self.dust {
            settings.dust_amount = d;
            settings.dust_effects = d > 0;
        }
    }

    /// The window is never shown nor activated, and every frame is drawn offscreen: asked for, or a test run (`--bench`,
    /// `--shot`) without `--show`, so a measurement never takes the player's mouse and keyboard.
    pub fn hidden(&self) -> bool {
        self.hidden || ((self.bench.is_some() || self.shot.is_some()) && !self.show)
    }
}

/// An invite link's room code and server (main.js: `?room=CODE&server=address`); a bare query works too.
pub fn invite_of(link: &str) -> Option<(String, String)> {
    let query = link.split_once('?').map_or(link, |(_, q)| q);
    let query = query.split('#').next().unwrap_or("");
    let mut room = None;
    let mut server = String::new();
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        match k.as_ref() {
            "room" => room = Some(v.trim().to_uppercase()),
            "server" => server = v.trim().to_string(),
            _ => {}
        }
    }
    room.filter(|r| !r.is_empty()).map(|r| (r, server))
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_invite_link_s_room_and_server() {
        assert_eq!(super::invite_of("https://juanputrerasm.github.io/OpenMTM2/?room=abc123&server=rooms.example.org"), Some(("ABC123".into(), "rooms.example.org".into())));
        assert_eq!(super::invite_of("room=XYZ"), Some(("XYZ".into(), String::new())));
        assert_eq!(super::invite_of("https://x/?server=a"), None);
    }

    #[test]
    fn the_bench_line() {
        let a = super::parse(["--fixture", "TPARK-omtm2", "--autopilot", "--bench", "30", "--size", "1280x720"].map(String::from).into_iter()).unwrap();
        assert_eq!(a.fixture.as_deref(), Some("TPARK-omtm2"));
        assert!(a.autopilot);
        assert_eq!(a.bench, Some(30.0));
        assert_eq!(a.size, Some((1280, 720)));
        assert!(a.hidden(), "a bench run is hidden");
    }

    #[test]
    fn neural_autopilot_options_parse() {
        let a = super::parse(["--track", "TPARK", "--nn-policy", "policy.json", "--nn-trucks", "both"].map(String::from).into_iter()).unwrap();
        assert_eq!(a.nn_policy.as_deref(), Some("policy.json"));
        assert_eq!(a.nn_trucks, "both");
        let b = super::parse(["--track", "TPARK"].map(String::from).into_iter()).unwrap();
        assert!(b.nn_policy.is_none());
        assert_eq!(b.nn_trucks, "");
        assert!(super::parse(["--track", "TPARK", "--nn-trucks", "nobody"].map(String::from).into_iter()).is_err());
    }

    #[test]
    fn hidden_unless_shown() {
        let parse = |v: &[&str]| super::parse(v.iter().map(|s| s.to_string())).unwrap();
        assert!(!parse(&["--track", "TPARK"]).hidden());
        assert!(parse(&["--track", "TPARK", "--hidden"]).hidden());
        assert!(parse(&["--track", "TPARK", "--shot", "x.bmp"]).hidden());
        assert!(!parse(&["--track", "TPARK", "--bench", "3", "--show"]).hidden());
    }
}
