//! Options. Ports OpenMTM2 `src/ui/options-panel.js` (the panel) and `src/ui/screens/options.js` (the Options route
//! and the dialog opened from each menu screen, which share it), with `src/ui/display-mode.js`'s Fullscreen button.
//!
//! The controls edit a draft. Save puts it to use and stores it (`PanelAction::Use`); Close asks first when the draft
//! differs from what is stored, then leaves without it. Every tab and control is OpenMTM2's, in its order, except the
//! browser's (docs/PARITY.md): the Headset tab, the Touch controls, "Start without the server", "Copy the game's
//! videos" (the videos are read from the install in place) and "Clear browser game data". The enhanced graphics' parts
//! are shown and kept as OpenMTM2 shows them; the renderer honours them from Phase 5.

use super::widgets::{button, choose, heading, muted, option_columns, percent, row, slider, slider_u32, toggle, toggle_enabled, toggle_number, Tr};
use super::{FileFilter, PanelAction, PanelHost, Screen};
use egui::{Align2, Context, Id, Ui};
use omc_rules::aa::{AaChoice, AA_HINT};
use omc_rules::about::{build_kind, resolve_skin};
use omc_rules::cameras::{camera_display_name, short_view_choices, short_views, shortcut_views, CameraMode, CAMERA_SYSTEMS};
use omc_rules::extension_settings::{clamp_number, extension_by_id, json_number, set_extension_setting, settings_for_extension, ExtKind, EXTENSIONS};
use omc_rules::graphics::{apply_graphics, detect_graphics, GraphicsChoice, Hardware, GRAPHICS_HINT, GRAPHICS_PRESETS, RENDER_SCALES};
use omc_rules::input::bindings::{code_label, merge_bindings, ActionGroup, Bindings, ACTIONS};
use omc_rules::input::pad_bindings::{bind_pad_button, merge_pad_bindings, new_press, pad_actions, pad_button_label};
use omc_rules::options_lists::*;
use omc_rules::race_setup::{cpu_names, ordinal, CPU_NAMES, CPU_NAME_MAX, START_PLACES};
use omc_rules::settings::*;
use omc_rules::strings::{loc_name, Strings};
use omc_rules::visuals::VISUAL_OPTIONS;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The tabs, in OpenMTM2's order (the Headset tab is the browser's).
/// Why a button is greyed in a race.
const RACE_OFF: &str = "Not while a race is on";

/// A setting's label, with "(from the next race)" in a race: the race keeps what it started with.
fn next_race(t: &Tr, label: &str, in_race: bool) -> String {
    if in_race {
        format!("{} ({})", t.s(label), t.s("from the next race"))
    } else {
        t.s(label)
    }
}

/// A button greyed in a race (`RACE_OFF`); true when clicked.
fn race_button(ui: &mut Ui, t: &Tr, label: &str, hint: Option<&str>, in_race: bool) -> bool {
    let r = ui.add_enabled(!in_race, egui::Button::new(t.s(label)));
    let r = match hint {
        Some(h) => r.on_hover_text(t.s(h)),
        None => r,
    };
    r.on_disabled_hover_text(t.s(RACE_OFF)).clicked()
}

pub const TABS: [&str; 8] = ["Game", "Display", "Sound", "Keys", "Multiplayer", "Extensions", "Advanced", "Data"];
const KEY_TABS: [&str; 7] = ["Keyboard", "Gamepad", "Mouse", "System", "Replay", "Free Camera", "GOLD / Z-mode"];
const CONTROL_BOLD_FONT: &str = "omc-control-bold";

/// How long the pad waits for a button to bind (`PAD_WAIT_MS`).
const PAD_WAIT: Duration = Duration::from_millis(8000);
/// After a bound button, the pad stays the panel's this long so the menus do not take the press.
const PAD_RELEASE: Duration = Duration::from_millis(300);

/// A question waiting for OK or Cancel.
enum Confirm {
    /// Close with unsaved changes; with an action, leave for it after.
    Close(Option<PanelAction>),
    /// Replace the settings with an imported file's.
    Import(Box<Settings>, String),
}

struct PadListen {
    action: &'static str,
    until: Instant,
    before: Vec<bool>,
}

/// The Options dialog. Kept by the app between openings, so the tab shown last is shown again (`context.optionsTab`).
pub struct OptionsPanel {
    open: bool,
    /// Opened from a race's pause menu: what would leave or replace the race, or change the mounted archives, is
    /// greyed, and the settings a race reads at its start say "from the next race" (user 2026-12-15).
    pub in_race: bool,
    draft: Settings,
    stored: Settings,
    tab: usize,
    sub: HashMap<&'static str, usize>,
    only_extension: Option<String>,
    listening: Option<&'static str>,
    note: String,
    escape_at: Option<Instant>,
    pad: Option<PadListen>,
    pad_until: Option<Instant>,
    pad_note: String,
    rumble_said: Option<String>,
    hardware: Hardware,
    detected: GraphicsChoice,
    loc_files: Vec<String>,
    exe_version: Option<String>,
    has_videos: bool,
    /// The graphics card has ray queries, and this run's renderer was started with them (`PanelHost::ray_query`).
    rt: (bool, bool),
    /// Ray tracing is off because Direct3D 12 draws without dxcompiler.dll (`PanelHost::rt_needs_dxc`).
    rt_needs_dxc: bool,
    tournament_ai_speed: Option<f64>,
    confirm: Option<Confirm>,
    alert: Option<String>,
    names: Option<Vec<String>>,
    views: Option<Vec<(u32, String, bool)>>,
    out: Vec<PanelAction>,
}

impl Default for OptionsPanel {
    fn default() -> Self {
        OptionsPanel {
            open: false,
            in_race: false,
            draft: Settings::default(),
            stored: Settings::default(),
            tab: 0,
            sub: HashMap::new(),
            only_extension: None,
            listening: None,
            note: String::new(),
            escape_at: None,
            pad: None,
            pad_until: None,
            pad_note: String::new(),
            rumble_said: None,
            hardware: Hardware::default(),
            detected: GraphicsChoice::High,
            loc_files: Vec::new(),
            exe_version: None,
            has_videos: false,
            rt: (false, false),
            rt_needs_dxc: false,
            tournament_ai_speed: None,
            confirm: None,
            alert: None,
            names: None,
            views: None,
            out: Vec::new(),
        }
    }
}

const KEYS_NOTE: &str = "Pick an action, then press the key to use for it. Escape cancels.";
const PAD_NOTE: &str = "The left stick steers and the triggers or the left stick work the pedals (Gamepad pedals). Pick an action, then press the gamepad button to use for it.";

impl OptionsPanel {
    pub fn new() -> OptionsPanel {
        OptionsPanel::default()
    }

    /// Register a real bold font in the window's egui context before the first frame.
    /// egui's strong text alone changes emphasis colour, not font weight.
    pub fn install_fonts(ctx: &Context) {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            CONTROL_BOLD_FONT.into(),
            egui::FontData::from_static(include_bytes!("../../../../assets/fonts/open-sans-bold.ttf")).into(),
        );
        let mut family = vec![CONTROL_BOLD_FONT.to_string()];
        // Fall back to the ordinary fonts for scripts not covered by the bold font.
        if let Some(defaults) = fonts.families.get(&egui::FontFamily::Proportional) {
            family.extend(defaults.iter().cloned());
        }
        fonts.families.insert(egui::FontFamily::Name(CONTROL_BOLD_FONT.into()), family);
        ctx.set_fonts(fonts);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open on the live settings (`openOptionsModal`): `tab` by its English name, `extension` to show only that
    /// extension's settings on the Extensions tab (the Races screen's button beside Mode).
    pub fn open(&mut self, live: &Settings, host: &mut dyn PanelHost, tab: Option<&str>, extension: Option<&str>) {
        if self.open {
            return;
        }
        self.open = true;
        self.draft = live.clone();
        self.stored = live.clone();
        if let Some(i) = tab.and_then(|n| TABS.iter().position(|t| *t == n)) {
            self.tab = i;
        }
        self.only_extension = extension.map(String::from);
        self.listening = None;
        self.pad = None;
        self.note = KEYS_NOTE.into();
        self.pad_note = PAD_NOTE.into();
        self.rumble_said = None;
        self.hardware = host.hardware();
        self.detected = detect_graphics(&self.hardware);
        self.loc_files = host.loc_files();
        self.exe_version = host.exe_version();
        self.has_videos = host.has_videos();
        self.rt = host.ray_query();
        self.rt_needs_dxc = host.rt_needs_dxc();
        self.tournament_ai_speed = host.tournament_ai_speed();
        self.confirm = None;
        self.alert = None;
    }

    /// Show a message over the panel (the result of an action the app carried out).
    pub fn alert(&mut self, text: impl Into<String>) {
        self.alert = Some(text.into());
    }

    /// The draft differs from what is stored.
    pub fn unsaved(&self) -> bool {
        self.draft != self.stored
    }

    /// While a key is being bound every key goes to the panel: the app gives it here first, by its `KeyboardEvent.code`
    /// name. True when the panel took it.
    pub fn capture_key(&mut self, code: &str) -> bool {
        if !self.open {
            return false;
        }
        if self.pad.is_some() && code == "Escape" {
            self.pad = None;
            self.pad_note = "Cancelled.".into();
            self.escape_at = Some(Instant::now());
            return true;
        }
        let Some(action) = self.listening.take() else { return false };
        if code == "Escape" {
            self.note = "Cancelled.".into();
            self.escape_at = Some(Instant::now());
            return true;
        }
        let mut bindings = merge_bindings(Some(&self.draft.bindings));
        for (&other, keys) in &mut bindings.0 {
            if other != action {
                keys.retain(|c| c != code);
            }
        }
        bindings.0.insert(action, vec![code.to_string()]);
        self.draft.bindings = bindings.0.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        let label = ACTIONS.iter().find(|a| a.id == action).map(|a| a.label).unwrap_or(action);
        self.note = format!("{label}: {}.", code_label(code));
        true
    }

    /// Whether every key should come here (a key is being bound).
    pub fn capturing_keys(&self) -> bool {
        self.open && (self.listening.is_some() || self.pad.is_some())
    }

    /// Whether the gamepad is the panel's (a button is being bound, or was just bound): the menus leave it alone
    /// (`context.padCapture`).
    pub fn pad_captured(&self) -> bool {
        self.pad.is_some() || self.pad_until.is_some_and(|t| Instant::now() < t)
    }

    fn close(&mut self) {
        self.open = false;
        self.listening = None;
        self.pad = None;
        self.out.push(PanelAction::Closed);
    }

    /// Close, asking first when there are changes (`close`).
    fn request_close(&mut self, then: Option<PanelAction>) {
        if self.unsaved() {
            self.confirm = Some(Confirm::Close(then));
        } else {
            self.close();
            if let Some(a) = then {
                self.out.push(a);
            }
        }
    }

    fn store(&mut self) {
        self.stored = self.draft.clone();
        self.out.push(PanelAction::Use(Box::new(self.draft.clone())));
    }

    /// Draw the panel; what the app is to do comes back.
    pub fn show(&mut self, ctx: &Context, strings: &Strings, host: &mut dyn PanelHost) -> Vec<PanelAction> {
        if !self.open {
            return std::mem::take(&mut self.out);
        }
        let t = Tr(strings);
        self.poll_pad(host);
        let recently_cancelled = self.escape_at.is_some_and(|at| at.elapsed() < Duration::from_millis(200));
        let modal_up = self.confirm.is_some() || self.alert.is_some() || self.names.is_some() || self.views.is_some();
        if !modal_up && !self.capturing_keys() && !recently_cancelled && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.request_close(None);
        }
        // Every Options page shares the larger Keys dialog geometry. The active tab and sub-tab
        // never affect the window size or position. Scroll remains available on small windows or
        // with larger UI fonts.
        let screen = ctx.content_rect();
        let (max_width, max_height, edge) = (1320.0, 1200.0, 24.0);
        // egui 0.37 fixed_size is the outer size, including frame and title bar.
        let size = egui::vec2(
            (screen.width() - edge).clamp(1.0, max_width),
            (screen.height() - edge).clamp(1.0, max_height),
        );
        egui::Window::new(t.s("Options"))
            .id(Id::unique("omc-options"))
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in TABS.iter().enumerate() {
                        if ui.selectable_label(self.tab == i, t.s(name)).clicked() {
                            self.tab = i;
                        }
                    }
                });
                ui.separator();
                let footer_h = 34.0;
                let body_h = (ui.available_height() - footer_h).max(80.0);
                ui.allocate_ui(egui::vec2(ui.available_width(), body_h), |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("omc-options-page", self.tab)).show(ui, |ui| {
                        // Two columns of rows where the page is wide enough (`.opt-page`).
                        option_columns(ui, self.tab == 3, |ui| match self.tab {
                            0 => self.game(ui, &t, host),
                            1 => self.display(ui, &t),
                            2 => self.sound(ui, &t),
                            3 => self.keys(ui, &t, host),
                            4 => self.multiplayer(ui, &t),
                            5 => self.extensions(ui, &t),
                            6 => self.advanced(ui, &t),
                            _ => self.data(ui, &t, host),
                        });
                    });
                });
                ui.separator();
                self.footer(ui, &t, host);
            });
        self.dialogs(ctx, &t);
        std::mem::take(&mut self.out)
    }

    /// A page's sub-tabs (`subTabbed`): the buttons, and which one is shown.
    fn subtabs(&mut self, ui: &mut Ui, t: &Tr, page: &'static str, names: &[&str]) -> usize {
        let at = self.sub.entry(page).or_insert(0);
        *at = (*at).min(names.len().saturating_sub(1));
        if names.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for (i, n) in names.iter().enumerate() {
                    if ui.selectable_label(*at == i, t.s(n)).clicked() {
                        *at = i;
                    }
                }
            });
            ui.add_space(4.0);
        }
        *at
    }

    fn game(&mut self, ui: &mut Ui, t: &Tr, host: &mut dyn PanelHost) {
        let ir = self.in_race;
        let s = &mut self.draft;
        let physics: Vec<(Physics, String)> = PHYSICS_MODELS.iter().map(|m| (m.id, t.s(m.label))).collect();
        row(ui, &next_race(t, "Physics", ir), Some(&t.s("The rules the trucks are driven by, from the next race on. Monster Truck Madness is the 1996 game: tires that touch throw trucks twice as hard, water stops a truck, weather does not change the grip, no crash damage, and its drag rules")), |ui| {
            // Each model's note is its <option>'s `title` (options-panel.js): shown on hovering it in the list, and on
            // hovering the list for the one chosen.
            let shown = physics.iter().find(|(v, _)| *v == s.physics).map(|(_, n)| n.clone()).unwrap_or_default();
            let width = ui.available_width().clamp(96.0, 220.0);
            egui::ComboBox::from_id_salt("opt-physics")
                .selected_text(shown)
                .width(width)
                .show_ui(ui, |ui| {
                    for (m, (id, name)) in PHYSICS_MODELS.iter().zip(&physics) {
                        if ui.selectable_label(*id == s.physics, name.as_str()).on_hover_text(t.s(m.note)).clicked() {
                            s.physics = *id;
                        }
                    }
                })
                .response
                .on_hover_text(t.s(physics_model(s.physics.as_str()).note));
        });
        toggle(ui, &t.s("Automatic gears"), &mut s.auto_shift, None);
        if toggle(ui, &t.s("Crash damage"), &mut s.crash_damage, Some(&t.s("Trucks dent where they are hit"))) && !s.crash_damage {
            // Wheels damage goes with it.
            s.loose_wheels = false;
        }
        let crash = s.crash_damage;
        toggle_enabled(ui, &t.s("Wheels damage"), &mut s.loose_wheels, crash, Some(&t.s(WHEELS_DAMAGE_HINT)));
        let repairs: Vec<(u32, String)> = REPAIR_CHOICES
            .iter()
            .map(|&n| (n, if n == 0 { t.s("Never (X only)") } else { t.a("<<1>> seconds", &[&n.to_string()]) }))
            .collect();
        choose(ui, "opt-repair", &t.s("Wheels back on after"), &mut s.loose_wheels_repair_s, &repairs, None);
        toggle(ui, &t.s("Drag auto stage"), &mut s.auto_stage, Some(&t.s("Drag races: the truck drives itself to the staging beams. Off, you stage it yourself; the Auto Stage key (T) then does it for one pass")));
        choose(ui, "opt-units", &t.s("Speed"), &mut s.units, &[(Units::Mph, "MPH".into()), (Units::Kph, "KPH".into())], None);
        // The game's videos (game/videos.js): off and greyed while the install has none.
        let videos = self.has_videos;
        toggle_enabled(ui, &t.s("Play intro videos"), &mut s.intro_videos, videos, Some(&t.s("The game's start videos at launch, read from the install's VIDEOS folder")));
        toggle_enabled(ui, &t.s("Play win / lose videos"), &mut s.result_videos, videos, Some(&t.s("A video after each race for your place: first, last or between")));
        let exe = self.exe_version.clone();
        let auto = if resolve_skin("auto", exe.as_deref()) == "classic" { t.s("Automatic (classic)") } else { t.s("Automatic (modern)") };
        let kind = match build_kind(exe.as_deref()) {
            "retail" => "retail",
            "beta" => "beta",
            "patch" => "community patch",
            _ => "build not read",
        };
        let build = format!("MONSTER.EXE {}, {}.", exe.as_deref().map(String::from).unwrap_or_else(|| t.s("(not found)")), t.s(kind));
        choose(ui, "opt-skin", &t.s("UI"), &mut s.skin, &[(Skin::Auto, auto), (Skin::Classic, t.s("Classic (game art)")), (Skin::Modern, t.s("Modern"))], Some(&build));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if race_button(ui, t, "Load race...", Some("Start a race saved with Save race in the pause menu, or by Monster Truck Madness 2, where it was left"), ir) {
                if let Some(path) = host.pick_open(&t.s("Load race..."), &[("Saved race", &["mtm", "MTM"])], false).into_iter().next() {
                    self.request_close(Some(PanelAction::LoadRace(path)));
                }
            }
            let full = if host.is_fullscreen() { t.s("Exit fullscreen") } else { t.s("Fullscreen") };
            if ui.button(full).clicked() {
                self.out.push(PanelAction::ToggleFullscreen);
            }
        });
    }

    fn display(&mut self, ui: &mut Ui, t: &Tr) {
        // First on Display, where players look for it (a Windows player's report, 2026-12-01); it was under Advanced.
        if cfg!(windows) && choose(ui, "opt-graphics-api", &t.s("Graphics API"), &mut self.draft.graphics_api, &[(GraphicsApi::Auto, t.s("Auto")), (GraphicsApi::Dx12, t.s("Direct3D 12")), (GraphicsApi::Vulkan, t.s("Vulkan"))], Some(&t.s("Which graphics API draws the game. Auto is Vulkan. Direct3D 12 ray traces only with Microsoft's dxcompiler.dll beside openmetalcrush.exe, and does not run under Wine or Proton. If the one picked cannot open, the other is used. Not in OpenMTM2. From the next start"))) {
            // OMC's own (user 2026-12-03): the renderer is chosen as the game starts, so a change says a restart is
            // needed.
            self.alert = Some(t.s("Restart the game to use the new graphics API"));
        }
        let ir = self.in_race;
        let s = &mut self.draft;
        let mut smooth = s.look == Look::Enhanced;
        if toggle(ui, &t.s("Smooth textures"), &mut smooth, Some(&t.s("Textures filtered smooth and the world lit by the sun (the enhanced look). Off: the game's own sharp texels and baked light"))) {
            s.look = if smooth { Look::Enhanced } else { Look::Classic };
        }
        choose(ui, "opt-detail", &next_race(t, "Detail", ir), &mut s.detail_level, &[(0, t.s("Low")), (1, t.s("Medium")), (2, t.s("High"))], None);
        let aa: Vec<(AaChoice, String)> = AaChoice::ALL.iter().map(|c| (*c, t.s(c.label()))).collect();
        choose(ui, "opt-aa", &t.s("Anti-aliasing"), &mut s.aa, &aa, Some(&t.s(AA_HINT)));
        s.draw_cells = s.draw_cells.min(256);
        slider_u32(ui, &t.s("Draw distance"), &mut s.draw_cells, 16, 256, 16, &|v| t.a("<<1>> cells", &[&v.to_string()]), None);
        let fov_hint = t.s("How wide the external cameras see, in degrees across a 4:3 screen; 90 is Monster Truck Madness 2's lens. The cockpit keeps the game's");
        slider(ui, &t.s("Field of view"), &mut s.chase_fov, FOV_ACROSS_MIN, FOV_ACROSS_MAX, 5.0, &|v| t.a("<<1>> degrees", &[&v.round().to_string()]), Some(&fov_hint));
        toggle(ui, &t.s("V-sync"), &mut s.vsync, Some(&t.s("Draw with the display's refresh. Off draws as fast as the machine allows")));
        // One list: picking a rate switches the limit on.
        let mut limit = if s.fps_limit { s.fps_limit_value } else { 0 };
        let mut rates: Vec<(u32, String)> = vec![(0, t.s("Off"))];
        rates.extend(FPS_LIMITS.iter().map(|&n| (n, format!("{n} FPS"))));
        if !rates.iter().any(|(v, _)| *v == limit) {
            limit = 0;
        }
        if choose(ui, "opt-fps-limit", &t.s("Frame rate limit"), &mut limit, &rates, Some(&t.s("Hold the race to this many frames a second"))) {
            s.fps_limit = limit > 0;
            if limit > 0 {
                s.fps_limit_value = limit;
            }
        }
        toggle(ui, &t.s("FPS counter"), &mut s.fps_counter, Some(&t.s("Show the frames per second in the corner of a race or replay (the FPS counter key switches it)")));
        toggle(ui, &t.s("Backdrops"), &mut s.backdrops, None);
        heading(ui, &t.s("Effects"));
        toggle(ui, &t.s("Lens flare"), &mut s.sun_flare, Some(&t.s("With Smooth textures: the sun's flare across the screen. Off keeps the sun and moon")));
        toggle(ui, &t.s("Tire tracks"), &mut s.tire_tracks, None);
        toggle(ui, &t.s("Water splashes"), &mut s.water_splash, None);
        // OMC's own (user 2026-12-08): the trucks take the ground's muck and the weather's water (omc-rules truck_grime).
        toggle(ui, &t.s("Wet and dirty trucks"), &mut s.truck_grime, Some(&t.s("The wheels and the body pick up mud, dust and snow off the ground they run on, and get wet in the rain and in water; rain slowly rinses them, deep water washes them and they dry out of the rain. Not in OpenMTM2. From the next race")));
        let mut dust = dust_level(s);
        if slider_u32(ui, &t.s("Dust"), &mut dust, 0, 3, 1, &|v| t.s(DUST_LEVEL_NAMES[v as usize]), None) {
            s.dust_amount = dust;
            s.dust_effects = dust > 0;
        }
        let mut sparks = spark_level(s);
        if slider_u32(ui, &t.s("Sparks"), &mut sparks, 0, 3, 1, &|v| t.s(SPARK_LEVEL_NAMES[v as usize]), None) {
            s.spark_amount = sparks;
            s.sparks = sparks > 0;
        }
        heading(ui, &t.s("Enhanced graphics"));
        let presets: Vec<(GraphicsChoice, String)> = GRAPHICS_PRESETS.iter().map(|p| (*p, t.s(p.label()))).collect();
        if choose(ui, "opt-graphics", &t.s("Preset"), &mut s.graphics, &presets, Some(&t.s(GRAPHICS_HINT))) {
            apply_graphics(s, &self.hardware);
        }
        if s.graphics == GraphicsChoice::Custom {
            for option in VISUAL_OPTIONS {
                match &option.amount {
                    Some(amount) => {
                        let mut level = (amount.level)(s);
                        let top = amount.levels.len() as u32 - 1;
                        if slider_u32(ui, &t.s(option.label), &mut level, 0, top, 1, &|v| t.s(amount.levels[v as usize]), Some(&t.s(option.hint))) {
                            (amount.set_level)(s, level);
                            (option.set)(s, level > 0);
                        }
                    }
                    None => {
                        let mut on = (option.get)(s);
                        if toggle(ui, &t.s(option.label), &mut on, Some(&t.s(option.hint))) {
                            (option.set)(s, on);
                        }
                    }
                }
            }
        } else if !s.graphics.note().is_empty() {
            muted(ui, &t.s(s.graphics.note()));
        }
        let machine = if s.graphics == GraphicsChoice::Auto { format!("{} ", t.a("This machine: <<1>>.", &[&t.s(self.detected.label())])) } else { String::new() };
        muted(ui, &format!("{machine}{}", t.s("Changes take effect next race.")));
        heading(ui, &t.s("Advanced"));
        let sizes: Vec<(u32, String)> = vec![(2048, t.s("Full")), (1024, "1024".into()), (512, "512".into()), (256, "256".into())];
        choose(
            ui,
            "opt-texture",
            &next_race(t, "Texture size", ir),
            &mut s.texture_size,
            &sizes,
            Some(&t.s("Largest size kept for HD textures and ground tiles. Half or Quarter uses less video memory. From the next race")),
        );
        let mut scale_i = RENDER_SCALES.iter().position(|v| *v == s.render_scale).unwrap_or(0);
        let scales: Vec<(usize, String)> = RENDER_SCALES.iter().enumerate().map(|(i, v)| (i, format!("{}%", (v * 100.0).round()))).collect();
        if choose(ui, "opt-scale", &t.s("Picture size"), &mut scale_i, &scales, Some(&t.s("How many of the screen's points a race is drawn at, stretched to fill it. Smaller is faster where the graphics chip is what holds the frame rate down; the HUD and the menus stay sharp. From the next race"))) {
            s.render_scale = RENDER_SCALES[scale_i];
        }
        // At the bottom of the tab (user 2026-12-07), under their own heading.
        heading(ui, &t.s("Ray tracing"));
        // OMC's own (user 2026-12-07): the sun's shadows of solid things by ray queries, where the graphics card has them.
        // The renderer asks the device for them as the game starts, so switching them on in a run without them says a
        // restart is needed.
        let (rt_card, rt_now) = self.rt;
        let rt_hint = if rt_card {
            t.s("Sharp sun shadows of the trucks, the models and the ground, ray traced on the graphics card; trees, fences and other cut-outs keep the shadow maps. Needs Smooth textures. Not in OpenMTM2. From the next start")
        } else if self.rt_needs_dxc {
            t.s("Direct3D 12 ray traces only with Microsoft's dxcompiler.dll (DirectX Shader Compiler 1.8.2502 or later, from its GitHub releases, bin\\x64) beside openmetalcrush.exe. Or pick Vulkan in Graphics API")
        } else {
            t.s("This graphics card or its driver cannot ray trace for the game")
        };
        if toggle_enabled(ui, &t.s("Ray-traced shadows"), &mut self.draft.rt_shadows, rt_card, Some(&rt_hint)) && self.draft.rt_shadows && !rt_now {
            self.alert = Some(t.s("Restart the game to use ray-traced shadows"));
        }
        // Ambient occlusion rides on the ray-traced shadows' structures: offered only with them.
        let ao_hint = t.s("With Ray-traced shadows: the light from the sky darkened where things stand close, under and between the trucks, in their wheel wells and where walls meet the ground. Costs more rays. Not in OpenMTM2. From the next race");
        toggle_enabled(ui, &t.s("Ray-traced ambient occlusion"), &mut self.draft.rt_ao, rt_card && self.draft.rt_shadows, Some(&ao_hint));
        // One bounce of light and traced reflections read the surfaces the rays hit, from the same structures.
        let gi_hint = t.s("With Ray-traced shadows: sunlight bounced once off what is near, so a lit wall or the ground tints what faces it and a shaded side is not left flat. Costs many more rays. Not in OpenMTM2. From the next race");
        toggle_enabled(ui, &t.s("Ray-traced global illumination"), &mut self.draft.rt_gi, rt_card && self.draft.rt_shadows, Some(&gi_hint));
        let reflect_hint = t.s("With Ray-traced shadows: glossy paint, shiny Community Patch 3 materials and rain puddles mirror the trucks and the world around them, not only the sky. Not in OpenMTM2. From the next race");
        toggle_enabled(ui, &t.s("Ray-traced reflections"), &mut self.draft.rt_reflections, rt_card && self.draft.rt_shadows, Some(&reflect_hint));
        let vehicle_hint = t.s("Hard ray-traced shadows from vehicle headlights, rear lights and reverse lights. Independent of sun shadows; needs Smooth textures and active vehicle lights. From the next race (restart if ray tracing was not enabled at startup)");
        if toggle_enabled(ui, &t.s("Ray-traced vehicle lights"), &mut self.draft.rt_vehicle_lights, rt_card, Some(&vehicle_hint)) && self.draft.rt_vehicle_lights && !rt_now {
            self.alert = Some(t.s("Restart the game to use ray-traced vehicle lights"));
        }
    }

    fn sound(&mut self, ui: &mut Ui, t: &Tr) {
        let s = &mut self.draft;
        slider(ui, &t.s("Master"), &mut s.sound.master, 0.0, 1.0, 0.05, &percent, None);
        slider(ui, &t.s("Effects"), &mut s.sound.effects, 0.0, 1.0, 0.05, &percent, None);
        slider(ui, &t.s("Music"), &mut s.sound.music, 0.0, 1.0, 0.05, &percent, None);
        toggle(ui, &t.s("Mute"), &mut s.sound.muted, None);
        toggle(ui, &t.s("Menu music"), &mut s.menu_music, None);
        toggle(ui, &t.s("Voice commentary"), &mut s.commentary, Some(&t.s("The announcer talks about your truck and the one the camera follows. From the next race")));
        toggle(ui, &t.s("Text commentary"), &mut s.text_commentary, Some(&t.s("The announcer's lines are shown on screen. From the next race")));
        toggle(ui, &t.s("Commentary from Center"), &mut s.sound.centre_commentary, Some(&t.s("With a 5.1 or 7.1 output, the announcer comes from the centre speaker, as Community Patch 3 has it. A stereo output hears it in the middle either way")));
        toggle(ui, &t.s("Opponents Horn"), &mut s.ai_horn, Some(&t.s("Computer trucks high in the air may honk")));
        toggle(ui, &t.s("Opponents Yee-Haw"), &mut s.ai_yee_haw, Some(&t.s("Computer trucks high in the air may whoop")));
        toggle(ui, &t.s("Reduce Yee-Haw/Horn Freq."), &mut s.ai_sfx_reduce, Some(&t.s("Computer trucks honk and whoop in the air 6 to 10 times less often, each at its own rate")));
        ui.add_space(6.0);
        if button(ui, &t.s("Jukebox"), Some(&t.s("The music of the mounted tracks and menus as one playlist, in your own order, played in the menus and in races"))).clicked() {
            self.out.push(PanelAction::Jukebox);
        }
    }

    fn keys(&mut self, ui: &mut Ui, t: &Tr, host: &mut dyn PanelHost) {
        let page = self.subtabs(ui, t, "Keys", &KEY_TABS);
        // A hidden binding prompt must not capture input on a different tab.
        if page != 0 {
            self.listening = None;
            self.note = KEYS_NOTE.into();
        }
        if page != 1 {
            self.pad = None;
            self.pad_note = PAD_NOTE.into();
        }
        if page >= 3 {
            self.shortcut_reference(ui, t, page);
            return;
        }
        if page == 2 {
            control_heading(ui, &t.s("Camera Controls"));
            ui.checkbox(&mut self.draft.free_look, t.s("Enable Mouse Camera Control"))
                .on_hover_text(t.s("Mouse movement rotates the race camera; does not affect menu navigation or wheel zoom."));
            ui.checkbox(&mut self.draft.mouse_wheel_zoom, t.s("Enable Mouse Wheel Zoom"))
                .on_hover_text(t.s("Use the mouse wheel for Camera Zoom In and Camera Zoom Out."));
            let wheel = self.draft.mouse_wheel_zoom;
            ui.add_enabled(wheel, egui::Checkbox::new(&mut self.draft.mouse_wheel_zoom_reverse, t.s("Reverse Mouse Wheel Zoom")));
            let reverse = self.draft.mouse_wheel_zoom_reverse;
            row(ui, &t.s("Camera Zoom In"), None, |ui| {
                ui.label(t.s(if !wheel { "Disabled" } else if reverse { "Wheel down" } else { "Wheel up" }));
            });
            row(ui, &t.s("Camera Zoom Out"), None, |ui| {
                ui.label(t.s(if !wheel { "Disabled" } else if reverse { "Wheel up" } else { "Wheel down" }));
            });
            return;
        }
        if page == 0 {
            muted(ui, &t.s(&self.note));
            let bindings = merge_bindings(Some(&self.draft.bindings));
            let mut group = None;
            for action in ACTIONS {
                if group != Some(action.group) {
                    // Fixed number-key shortcuts are listed with the camera bindings, but are not rebindable.
                    if group == Some(ActionGroup::Camera) {
                        let hint = t.s("Fixed camera shortcuts: 1-0 or Numpad 1-0. See Keys > System > Direct Camera Selection for the active Short Camera Cycle or Camera System slots.");
                        row(ui, &t.s("Direct Camera Selection"), Some(&hint), |ui| {
                            ui.add(egui::Label::new("1-0 / Numpad 1-0").truncate()).on_hover_text(hint.as_str());
                        });
                        look_back_options(ui, t, &mut self.draft);
                    }
                    control_heading(ui, &t.s(action.group.label()));
                    group = Some(action.group);
                }
                let text = if self.listening == Some(action.id) { "...".to_string() } else if bindings.keys(action.id).is_empty() { t.s("Unassigned") } else { bindings.keys(action.id).iter().map(|c| code_label(c)).collect::<Vec<_>>().join(" / ") };
                let hint = (action.id == "recenter").then(|| t.s("Reserved for future VR support; currently has no effect."));
                let picked = row(ui, &t.s(action.label), hint.as_deref(), |ui| ui.selectable_label(self.listening == Some(action.id), text).clicked());
                if picked {
                    self.listening = Some(action.id);
                    self.note = t.a("Press a key for \"<<1>>\"...", &[&t.s(action.label)]);
                }
            }
            ui.add_space(4.0);
            if ui.button(t.s("Reset keys")).clicked() {
                self.draft.bindings.clear();
                self.listening = None;
                self.note = t.s("Keys reset.");
            }
            return;
        }
        let s = &mut self.draft;
        let pedals = [(PadPedalsSetting::Triggers, t.s("Triggers")), (PadPedalsSetting::Stick, t.s("Left stick")), (PadPedalsSetting::Both, t.s("Triggers and left stick"))];
        control_heading(ui, &t.s(ActionGroup::Driving.label()));
        choose(ui, "opt-pedals", &t.s("Gamepad pedals"), &mut s.pad_pedals, &pedals, None);
        row(ui, &t.s("Steering"), None, |ui| { ui.label(t.s("Left stick")); });
        muted(ui, &t.s(&self.pad_note));
        let pad = merge_pad_bindings(Some(&s.pad_bindings));
        let listening = self.pad.as_ref().map(|p| p.action);
        let mut picked = None;
        let mut group = Some(ActionGroup::Driving);
        for id in pad_actions() {
            let action = ACTIONS.iter().find(|a| a.id == id).expect("pad action has a shared label");
            if group != Some(action.group) {
                if group == Some(ActionGroup::Camera) {
                    look_back_options(ui, t, s);
                    ui.checkbox(&mut s.pad_camera_rotation, t.s("Enable Right Stick Camera Control"))
                        .on_hover_text(t.s("Disables both axes of the right stick for camera rotation only. Camera buttons, zoom and quick chat still work."));
                }
                control_heading(ui, &t.s(action.group.label()));
                group = Some(action.group);
            }
            let label = action.label;
            let text = if listening == Some(id) {
                "...".to_string()
            } else if pad.buttons(id).is_empty() {
                t.s("None")
            } else {
                pad.buttons(id).iter().map(|b| t.s(&pad_button_label(*b))).collect::<Vec<_>>().join(" / ")
            };
            let hint = (id == "recenter").then(|| t.s("Reserved for future VR support; currently has no effect."));
            if row(ui, &t.s(label), hint.as_deref(), |ui| ui.selectable_label(listening == Some(id), text).clicked()) {
                picked = Some(id);
            }
        }
        if let Some(id) = picked {
            // A button held when the wait starts (A, pressing this very button) must be let go first.
            self.pad = Some(PadListen { action: id, until: Instant::now() + PAD_WAIT, before: host.pad_buttons() });
            self.pad_note = t.a("Press a gamepad button for \"<<1>>\"...", &[&t.s(pad_action_label(id))]);
        }
        ui.add_space(4.0);
        if ui.button(t.s("Reset gamepad")).clicked() {
            self.pad = None;
            self.draft.pad_bindings.clear();
            self.pad_note = t.s("Gamepad buttons reset.");
        }
        control_heading(ui, &t.s("Gamepad Tuning"));
        let s = &mut self.draft;
        choose(ui, "opt-pad-steer", &t.s("Gamepad steering"), &mut s.pad_steering, &[(PadSteeringSetting::Analog, t.s("Analog")), (PadSteeringSetting::Digital, t.s("Digital (1998 gamepad)"))], None);
        choose(ui, "opt-steer-model", &t.s("Steering model"), &mut s.steer_model, &[(SteerModel::Original, t.s("Original (1998)")), (SteerModel::Expo, t.s("Expo"))], None);
        let whole = |v: u32| v.to_string();
        let pc = |v: u32| format!("{v}%");
        slider_u32(ui, &t.s("Steering response"), &mut s.steering_response, 0, 20, 1, &whole, Some(&t.s("Original (1998) model: how gently a stick steers near the centre. 10 is the game's own; higher is softer near the centre (up to 20, as Community Patch 3 allows), lower turns more evenly and feels twitchier; 0 is straight. From the next race")));
        slider_u32(ui, &t.s("Steering range"), &mut s.steer_range, 50, 100, 5, &pc, Some(&t.s("How far the stick goes to reach full lock: 90% is the game's. More spreads the steering over more of the stick. From the next race")));
        slider_u32(ui, &t.s("Steering expo"), &mut s.steer_expo, 0, 100, 5, &pc, Some(&t.s("Expo model: 100% is a cubic curve (Community Patch 3's for a gamepad), soft near the centre; 0% is straight. From the next race")));
        slider_u32(ui, &t.s("Steering speed ease-off"), &mut s.steer_speed_sens, 0, 100, 5, &pc, Some(&t.s("Expo model: how much the steering eases off as you gain speed. 0% is full lock at any speed; Community Patch 3's is 35%. From the next race")));
        slider_u32(ui, &t.s("Gamepad dead zone"), &mut s.pad_dead_zone, 0, 25, 1, &pc, Some(&t.s("How far the stick moves before it steers or works the pedals: 12% is the port's. More stops a worn stick drifting")));
        toggle(ui, &t.s("Gamepad rumble"), &mut s.pad_rumble, Some(&t.s("The gamepad shakes with crashes, hard landings and rough ground, as the game's force feedback pushed a joystick. Needs a pad with rumble (an Xbox or PlayStation pad)")));
        slider_u32(ui, &t.s("Rumble strength"), &mut s.pad_rumble_strength, 0, 100, 10, &pc, Some(&t.s("The game's force feedback strength: 70% is its default")));
        let mut level = s.pad_rumble_level.clamp(1, 3) as u32;
        if slider_u32(ui, &t.s("Rumble effects"), &mut level, 1, 3, 1, &|v| t.s(RUMBLE_LEVEL_NAMES[(v.clamp(1, 3) - 1) as usize]), Some(&t.s("What makes the gamepad rumble. Hits: crashes, landings and wheels hitting things. Hits + ground: also the surface under the wheels. All: also a soft, steady rumble from the engine. Fewer effects make a wireless pad's battery last longer"))) {
            s.pad_rumble_level = level as u8;
        }
        ui.add_space(4.0);
        let label = self.rumble_said.clone().unwrap_or_else(|| t.s("Test rumble"));
        if ui.button(label).clicked() {
            self.rumble_said = Some(match host.test_rumble() {
                "ok" => t.s("Rumble: strong motor, then weak motor"),
                "no gamepad" => t.s("No gamepad connected"),
                _ => t.s("This pad has no rumble"),
            });
        }
        control_heading(ui, &t.s(ActionGroup::Multiplayer.label()));
        muted(ui, &t.s("Quick chat: hold Back (View) and point the right stick."));
    }

    /// Read-only contextual shortcuts alongside the ordinary keyboard and gamepad editors.
    /// Reuses current bindings and the fly-by scheme rather than displaying obsolete defaults.
    fn shortcut_reference(&mut self, ui: &mut Ui, t: &Tr, page: usize) {
        let b = merge_bindings(Some(&self.draft.bindings));
        let key = |id: &str| current_shortcut(&b, id, "", t);
        let shifted = |id: &str| current_shortcut(&b, id, "Shift + ", t);
        // Keep the purpose and activation instructions near the top of the page.
        if let Some(description) = shortcut_description(page) {
            ui.add(egui::Label::new(t.s(description)).wrap());
            ui.add_space(4.0);
        }
        muted(ui, &t.s("Fixed shortcuts are shown for reference. Commands using your assigned keys follow the Keyboard or Gamepad bindings."));
        match page {
            3 => {
                control_heading(ui, &t.s("System Controls"));
                shortcut_rows(ui, t, &[
                    ("Toggle fullscreen", "F11 / Alt + Enter"),
                    ("Quit game", "Alt + F4 / Cmd + Q (Mac)"),
                    ("Toggle console", "Backquote / ISO backslash"),
                    ("Close console", "Esc"),
                    ("Run console command", "Enter"),
                    ("Console command history", "Up / Down"),
                    ("Console autocomplete", "Tab"),
                ]);
                control_heading(ui, &t.s("Camera Shortcuts"));
                shortcut_row(ui, t, "Camera Next", &key("camera"));
                shortcut_row(ui, t, "Camera Previous", &shifted("camera"));
                shortcut_row(ui, t, "Previous truck", &key("nextTruck"));
                shortcut_row(ui, t, "Next truck", &shifted("nextTruck"));
                muted(ui, &t.s("Truck switching requires an external view."));
                control_heading(ui, &t.s("Direct Camera Selection"));
                let short = self.draft.short_view_cycle.then_some(self.draft.short_views.as_slice());
                let slots = shortcut_views(self.draft.camera_system_id(), short);
                for (slot, id) in slots.iter().enumerate() {
                    if let Some(mode) = omc_rules::cameras::camera_mode(*id) {
                        let digit = (slot + 1) % 10;
                        shortcut_label_row(ui, &camera_choice_label(mode, t), &format!("{digit} / Numpad {digit}"));
                    }
                }
                muted(ui, &t.s(if self.draft.short_view_cycle {
                    "Number keys select the first ten checked views in Short Camera Cycle order. V cycles through all selected views; unused slots do nothing."
                } else {
                    "Number keys select views from your Camera System. Enable Short Camera Cycle to choose your own slots. Unused slots do nothing."
                }));
                control_heading(ui, &t.s("Pause Menu"));
                shortcut_row(ui, t, "Pause / Resume", &key("pause"));
                shortcut_rows(ui, t, &[
                    ("Move selection", "Up / Down / Tab"),
                    ("Confirm selection", "Enter / Space / Num Enter"),
                    ("Gamepad navigation", "Stick / D-pad, A"),
                    ("Gamepad resume", "B / Start"),
                ]);
                control_heading(ui, &t.s("Chat Controls"));
                shortcut_row(ui, t, "Open chat", &key("chat"));
                shortcut_rows(ui, t, &[
                    ("Send message", "Enter"),
                    ("Close chat", "Esc"),
                    ("Change chat channel", "Tab"),
                    ("Scroll chat history", "Page Up / Page Down"),
                    ("Quick chat (gamepad)", "Hold Back / View"),
                    ("Choose quick message", "Right stick"),
                ]);
                muted(ui, &t.s("Release Back / View to send the selected quick message when chat is available."));
            }
            4 => {
                control_heading(ui, &t.s("Playback Controls"));
                shortcut_rows(ui, t, &[
                    ("Play / Pause", "Space"),
                    ("Previous frame", ", (Comma)"),
                    ("Next frame", ". (Period)"),
                    ("Slower playback", "["),
                    ("Faster playback", "]"),
                    ("Play backward", "R"),
                    ("Play forward", "F"),
                    ("Go to beginning", "Home"),
                    ("Go to end", "End"),
                    ("Close replay", "Esc / Gamepad B"),
                ]);
                control_heading(ui, &t.s("Replay Camera Controls"));
                shortcut_rows(ui, t, &[
                    ("Camera Left", "Left Arrow"),
                    ("Camera Right", "Right Arrow"),
                    ("Camera Zoom In", "Up Arrow"),
                    ("Camera Zoom Out", "Down Arrow"),
                    ("Look Back (hold)", "Backspace"),
                    ("Toggle free camera", "B"),
                    ("Next truck", "Tab"),
                    ("Previous truck", "Shift + Tab"),
                    ("Select MTM2 camera", "1-0 / Numpad 1-0"),
                ]);
                shortcut_row(ui, t, "Camera Next", &key("camera"));
                shortcut_row(ui, t, "Camera Previous", &shifted("camera"));
                shortcut_row(ui, t, "Names", &key("names"));
                shortcut_row(ui, t, "FPS counter", &key("fps"));
                muted(ui, &t.s("Replay uses the ten MTM2 camera slots and its own arrow and playback shortcuts. When flying, the selected Free Camera control scheme takes priority."));
            }
            5 => {
                control_heading(ui, &t.s("Spectator / Free Camera"));
                shortcut_rows(ui, t, &[
                    ("Toggle free camera", "B"),
                    ("Previous watched truck", "Left Arrow"),
                    ("Next watched truck", "Right Arrow"),
                ]);
                muted(ui, &t.s("In watched races, the arrows switch trucks while the free camera is off."));
                control_heading(ui, &t.s("Flight Controls"));
                let schemes: Vec<(FlyControls, String)> = FlyControls::ALL.iter().map(|f| (*f, t.s(f.label()))).collect();
                choose(ui, "opt-fly", &t.s("Fly-by controls"), &mut self.draft.fly_controls, &schemes, None);
                // Use the same live scheme's key list as the on-screen fly-by help (O).
                let mut lines = omc_rules::input::fly_controls::fly_key_lines(self.draft.fly_controls, false, true, t.0);
                // Replace the fly-by help's fixed Escape note with the actual context-specific commands.
                lines.pop(); // The last help line is "Esc: pause".
                for line in lines {
                    if let Some((code, action)) = line.split_once(": ") {
                        row(ui, action, Some(&line), |ui| { ui.label(code); });
                    } else {
                        ui.label(line);
                    }
                }
                shortcut_row(ui, t, "Course follow speed", "Up / Down");
                shortcut_row(ui, t, "Pause watched race", &key("pause"));
                shortcut_row(ui, t, "Close replay", "Esc");
                muted(ui, &t.s("Course following needs a track with a course."));
            }
            6 => {
                control_heading(ui, &t.s("GOLD Controls"));
                shortcut_rows(ui, t, &[
                    ("Toggle GOLD mode", "Type GOLD"),
                    ("Toggle FRAME overlay", "Type FRAME"),
                    ("Reverse course", "R"),
                    ("Cycle autopilot", "Ctrl / Alt + T"),
                    ("Toggle collision boxes", "Ctrl / Alt + B"),
                    ("Cycle weather", "Ctrl / Alt + W"),
                    ("Toggle slew mode", "Ctrl / Alt + Y"),
                    ("Save screenshot", "0 (4 in slew too)"),
                    ("Toggle Z-mode", "Z"),
                ]);
                control_heading(ui, &t.s("Legacy Z-mode Controls"));
                muted(ui, &t.s("While GOLD is active, press Z for legacy zoom and scene statistics, including polygon and model counts."));
                shortcut_row(ui, t, "Legacy zoom (increase)", &key("cameraUp"));
                shortcut_row(ui, t, "Legacy zoom (decrease)", &key("cameraDown"));
                shortcut_row(ui, t, "Increase zoom (Shift)", &shifted("cameraUp"));
                shortcut_row(ui, t, "Decrease zoom (Shift)", &shifted("cameraDown"));
                shortcut_rows(ui, t, &[
                    ("Load situation", "Ctrl / Alt + L"),
                    ("Stop / start CPU trucks", "X"),
                ]);
                muted(ui, &t.s("Legacy zoom uses the Camera Up / Down bindings. Hold Shift when only the Z-mode cameras option is enabled; no Shift is needed in active Z-mode. X requires active Z-mode. This is separate from the normal Camera Zoom controls."));
                control_heading(ui, &t.s("Slew Controls"));
                muted(ui, &t.s("Slew mode lets you reposition and rotate the truck without normal driving physics."));
                shortcut_rows(ui, t, &[
                    ("Move forward / back", "Up / Down"),
                    ("Move left / right", "Left / Right"),
                    ("Move up / down", "Q / A"),
                    ("Yaw right / left", "Page Down / End"),
                    ("Roll right / left", "Page Up / Home"),
                    ("Pitch up / down", "F8 / F5"),
                    ("Move faster (hold)", "Shift"),
                ]);
            }
            _ => {}
        }
    }

    /// The pad being bound: the first button newly pressed, or the wait running out (`listenPad`).
    fn poll_pad(&mut self, host: &mut dyn PanelHost) {
        let Some(listen) = self.pad.as_mut() else { return };
        let now = host.pad_buttons();
        let pressed = new_press(&listen.before, &now);
        listen.before = now;
        if let Some(button) = pressed {
            let action = listen.action;
            self.draft.pad_bindings = bind_pad_button(Some(&self.draft.pad_bindings), action, button);
            self.pad_note = format!("{}: {}.", pad_action_label(action), pad_button_label(button));
            self.pad = None;
            self.pad_until = Some(Instant::now() + PAD_RELEASE);
        } else if Instant::now() > listen.until {
            self.pad = None;
            self.pad_note = "Cancelled.".into();
        }
    }

    fn multiplayer(&mut self, ui: &mut Ui, t: &Tr) {
        let net = &mut self.draft.net;
        let chat = chat_settings(net);
        let mut mode = chat.mode;
        if choose(ui, "opt-chat", &t.s("Chat in races"), &mut mode, &[("all", t.s("Everyone")), ("team", t.s("Team and private only")), ("off", t.s("Off"))], Some(&t.s("Which lines show over a network race. The lobby always shows every line"))) {
            net.chat = mode.into();
        }
        let mut lines = chat.lines;
        if slider_u32(ui, &t.s("Chat lines"), &mut lines, 3, 10, 1, &|v| v.to_string(), Some(&t.s("How many lines the chat shows over the race at once"))) {
            net.chat_lines = lines;
        }
        let mut fade = chat.fade_s;
        if slider_u32(ui, &t.s("Chat fade"), &mut fade, 4, 30, 1, &|v| format!("{v} s"), Some(&t.s("How long a line stays over the race"))) {
            net.chat_fade_s = fade;
        }
        toggle(ui, &t.s("Allow missing trucks"), &mut net.allow_missing_trucks, Some(&t.s("When you host: start the race even if a player chose a truck you do not have installed; it is drawn as another truck. Off, every player must choose a truck you have")));
        toggle(ui, &t.s("Latency display"), &mut net.latency_display, Some(&t.s("The lobby's Latency column, with the round trip in milliseconds, and each player's latency in the corner of a network race")));
        toggle(ui, &t.s("CP4 cross-play"), &mut net.cp4_cross_play, Some(&t.s("Experimental: join and make Community Patch 4 rooms on an online server. In those rooms OpenMTM2 speaks CP4's own race packets; the race is not yet driven by CP4's netcode")));
        heading(ui, &t.s("Muted players"));
        if chat.muted.is_empty() {
            muted(ui, &t.s("No one is muted. Mute a player from the lobby's player list, or type /mute and their name in a race."));
        }
        let mut unmute = None;
        for name in &chat.muted {
            ui.horizontal(|ui| {
                ui.label(name);
                if ui.button(t.s("Unmute")).clicked() {
                    unmute = Some(name.clone());
                }
            });
        }
        if let Some(name) = unmute {
            net.muted = set_muted(&chat_settings(net).muted, &name, false);
        }
        muted(ui, &t.s("In a race: Enter (Chat) types a line, and Tab in the box changes who it goes to: everyone, your team, or a reply. Page Up and Page Down scroll back, /help lists the commands. With a gamepad, hold View and point the right stick for a quick message."));
    }

    fn extensions(&mut self, ui: &mut Ui, t: &Tr) {
        let shown: Vec<&'static omc_rules::extension_settings::Extension> = match &self.only_extension {
            Some(id) => extension_by_id(id).into_iter().collect(),
            None => EXTENSIONS.iter().collect(),
        };
        let names: Vec<&str> = shown.iter().map(|e| e.name).collect();
        let at = self.subtabs(ui, t, "Extensions", &names);
        let Some(ext) = shown.get(at) else { return };
        ui.strong(t.s(ext.name));
        if self.in_race {
            muted(ui, &t.s("Changes here apply from the next race."));
        }
        muted(ui, &t.s(ext.description));
        let now = settings_for_extension(&self.draft.extensions, ext.id);
        for spec in ext.settings {
            let current = now.get(spec.key).cloned().unwrap_or_else(|| spec.default_value());
            let label = t.s(spec.label);
            match spec.kind {
                ExtKind::Number { min, max, step, .. } => {
                    let mut v = current.as_f64().unwrap_or(min);
                    // A row's control is laid right to left: the suffix first, so it reads after the figure.
                    let changed = row(ui, &label, None, |ui| {
                        if let Some(suffix) = spec.suffix {
                            ui.label(t.s(suffix));
                        }
                        ui.add(egui::DragValue::new(&mut v).range(min..=max).speed(step.unwrap_or(1.0)).fixed_decimals(if step.is_some_and(|s| s.fract() != 0.0) { 2 } else { 0 })).changed()
                    });
                    if changed {
                        let value = clamp_number(spec, Some(v));
                        set_extension_setting(&mut self.draft.extensions, ext.id, spec.key, json_number(value));
                    }
                }
                ExtKind::Boolean { enabled_by, .. } => {
                    let on = enabled_by.is_none_or(|k| now.get(k).and_then(Value::as_bool).unwrap_or(false));
                    let mut v = current.as_bool().unwrap_or(false);
                    if toggle_enabled(ui, &label, &mut v, on, None) {
                        set_extension_setting(&mut self.draft.extensions, ext.id, spec.key, Value::Bool(v));
                    }
                }
                ExtKind::Select { options, .. } => {
                    let mut v = options.iter().position(|(o, _)| Some(*o) == current.as_str()).unwrap_or(0);
                    let list: Vec<(usize, String)> = options.iter().enumerate().map(|(i, (_, l))| (i, t.s(l))).collect();
                    if choose(ui, &format!("opt-ext-{}-{}", ext.id, spec.key), &label, &mut v, &list, None) {
                        set_extension_setting(&mut self.draft.extensions, ext.id, spec.key, Value::String(options[v].0.into()));
                    }
                }
            }
        }
    }

    fn advanced(&mut self, ui: &mut Ui, t: &Tr) {
        let page = self.subtabs(ui, t, "Advanced", &["MTM1", "MTM2", "CP3", "CP4", "OMTM2", "Computer trucks", "CPR", "EVO", "Cameras", "Localization"]);
        let ir = self.in_race;
        let s = &mut self.draft;
        let h = |text: &str| Some(t.s(text));
        match page {
            0 => {
                toggle(ui, &t.s("No overlap on MTM1 tracks"), &mut s.mtm1_no_overlap, h("With Terrain overlap on: the ground tiles of a Monster Truck Madness 1 track still meet edge to edge, as MTM1 draws them; the other tracks keep the two-pixel overlap. From the next race").as_deref());
                toggle(ui, &t.s("MTM1 particles"), &mut s.mtm1_particles, h("Monster Truck Madness 1's own particles and tracks: single points of the ground's colour thrown by the tires, which mark the ground where they land, and tracks darkened into the ground, in place of the dust, the spray and the tire tracks. From the next race").as_deref());
                toggle(ui, &t.s("MTM1 sounds"), &mut s.mtm1_sounds, h("Monster Truck Madness 1's skids from MTM2's SOUND.POD: its corner, wheelspin and brake skids. MTM1's engine is not in MTM2's archives; the engine stays MTM2's").as_deref());
                toggle(ui, &t.s("MTM1 sky"), &mut s.mtm1_earth_sky, h("Monster Truck Madness 1's flat sky on every track: an MTM1 track's own, and EARTHSKY on the others, in the weathers without a sky of their own. Needs MTM1's sky files mounted (EARTHSKY.ACT and ALIENSKY.RAW, in MTM1's GAME.POD). From the next race").as_deref());
                toggle(ui, &t.s("Keep MTM1 trucks apart"), &mut s.mtm1_trucks_apart, h("Monster Truck Madness 1 trucks named like MTM2's (BIGFOOT.TRK and the rest) are listed too, as \"Bigfoot (MTM1)\", and drawn from MTM1's own files. Off, a name goes to the archive mounted first, MTM2's, as in the game").as_deref());
                toggle(ui, &t.s("Drag beam lines"), &mut s.drag_beams, h("The drag strip's lines as Monster Truck Madness 1 draws them: the prestage, stage, start and finish beams across the strip and the lane lines down it, so you can see where to stage. The Drag beam lines key (I) shows and hides them in a race").as_deref());
                toggle(ui, &t.s("Race rule walls"), &mut s.cpx_walls, h("The walls of a track's race rules (a Community Patch 4 .CPX: a drag's lanes, a Parallel race's dividers) drawn see-through in red. The trucks meet them whether they are drawn or not. From the next race").as_deref());
            }
            1 => {
                toggle(ui, &t.s("Original backdrops"), &mut s.original_backdrops, h("The game's own backdrops in place of HD ones (Community Patch 3's backdropsHD.pod), wherever an archive still has the original. From the next race").as_deref());
                toggle(ui, &t.s("MTM2 Water reflections"), &mut s.water_reflections, h("MTM2's: the world mirrored in the game's water (\"Reflective water\" has its own). From the next race").as_deref());
                toggle(ui, &t.s("MTM2 Truck reflections"), &mut s.truck_reflections, h("MTM2's: the clouds mirrored on the trucks' bodies, or the sky in Rain, Dusk and Night; none in fog or Pitch Black. From the next race").as_deref());
                toggle(ui, &t.s("MTM2 classic dust"), &mut s.grey_dust, h("Wheels' dust and collisions' smoke in the game's own grey puff colour, as MTM2 draws them, in place of the port's earth-coloured dust and dark smoke. From the next race").as_deref());
                toggle(ui, &t.s("MTM2 Blimp"), &mut s.mtm2_blimp, h("MTM2's blimp flying the course on Circuit and Rally tracks at High detail, with its engine's hum. Off, it is not there. From the next race").as_deref());
                toggle(ui, &t.s("Commentary truck names"), &mut s.commentary_truck_names, h("The text commentary names the trucks, as the game's does, in place of their drivers. From the next race").as_deref());
                toggle(ui, &t.s("MTM2 Caption bar"), &mut s.caption_bar, h("The race's messages and the text commentary in the game's caption bar at the bottom of the screen, as MTM2 shows them. Turns off the chat box in single-player races. From the next race").as_deref());
                choose(ui, "opt-heli-response", &next_race(t, "Helicopter response", ir), &mut s.heli_response,
                    &[(HeliResponse::Fast, t.s("Fast (7 s)")), (HeliResponse::Classic, t.s("Classic (15 s)"))],
                    h("Fast takes 1.5 seconds to arrive and 5.5 seconds to carry the truck. Classic takes 5 seconds to arrive and 10 seconds to carry it. Both follow the same route.").as_deref());
                toggle(ui, &t.s("Full Autopilot"), &mut s.full_autopilot, h("The truck drives itself").as_deref());
                toggle(ui, &t.s("Show hidden tracks"), &mut s.show_hidden_tracks, None);
                toggle(ui, &t.s("Kooky horn"), &mut s.kooky_horn, h("Three horns instead of one").as_deref());
                toggle_number(ui, &t.s("Circuit laps"), &mut s.default_circuit_laps_on, &mut s.default_circuit_laps, 1, 99, h("On: every Circuit starts with this many laps on the Races screen, in place of the track's own count. Off: the track's own").as_deref());
                toggle_number(ui, &t.s("Rally laps"), &mut s.default_rally_laps_on, &mut s.default_rally_laps, 1, 99, h("On: every Rally starts with this many laps on the Races screen, in place of one. Off: one lap, as the game has it").as_deref());
                toggle_number(ui, &t.s("Summit Rumble minutes"), &mut s.default_summit_minutes_on, &mut s.default_summit_minutes, 1, 99, h("On: every Summit Rumble starts with this many minutes on the Races screen, in place of five. Off: five minutes, as the game has it").as_deref());
            }
            2 => {
                toggle(ui, &t.s("CP3 voice commentary"), &mut s.cp3_commentary, h("Community Patch 3's announcer: many more lines, calls for the final lap, the weather, road signs, trains, the Summit Rumble and drag passes, and shorter pauses between lines. The drag calls need Community Patch 3's Sound.POD. From the next race").as_deref());
                toggle(ui, &t.s("CP3 Terrain detail"), &mut s.terrain_detail, h("Community Patch 3 tracks: detail normals where the track paints a mask, and HD ground normal maps (Enhanced look)").as_deref());
                toggle(ui, &t.s("CP3 HD weather"), &mut s.hd_weather, h("Community Patch 3's HD skies for Rain, Dusk and Night and the older levels' clouds: the pictures in the game folder's WeatherArt folder, or the port's own copy of the community's set. Off: the game's own sky art").as_deref());
                toggle(ui, &t.s("CP3 Reflections"), &mut s.reflections, h("Community Patch 3 materials: the sky reflected in glass and paint (Enhanced look)").as_deref());
                toggle(ui, &t.s("Chase mirror"), &mut s.chase_mirror, h("Community Patch 3's rear-view mirror over the top of the external views: a look back from the cab").as_deref());
                choose(ui, "opt-mirror-size", &t.s("Chase mirror size"), &mut s.chase_mirror_size, &[(ChaseMirrorSize::Original, t.s("Original")), (ChaseMirrorSize::Small, t.s("Smaller"))], None);
                toggle(ui, &t.s("Racing line"), &mut s.race_line, h("Community Patch 3's racing line: the course the computer trucks follow, drawn on the ground ahead in a race").as_deref());
                toggle(ui, &t.s("Drag split screen"), &mut s.drag_split_screen, h("Community Patch 3's drag split screen: in a drag race against a truck, both lanes at once, side by side, in the same chase view").as_deref());
            }
            3 => {
                toggle(ui, &t.s("3D cockpit"), &mut s.cockpit3d, h("Community Patch 4's 3D cockpit in the cockpit view, where the install has its cockpit.pod: a modelled cab with moving needles, wheel and shifter, gear lamps and a rear-view mirror. A truck gets it if its TRK names a cockpit or its instrument cluster is powerbig or richford; the others keep the 2D cockpit. From the next race").as_deref());
                choose(ui, "opt-cp4-coll", &t.s("CP4 collisions"), &mut s.cp4_collision, &[(Cp4Collision::Triangles, t.s("Triangles")), (Cp4Collision::Classic, t.s("Classic boxes"))], h("Under the CommPatch4 physics: props meet the trucks by their own shapes, as Community Patch 4 does, or by the boxes round them, as Monster Truck Madness 2 does. From the next race").as_deref());
                toggle(
                    ui,
                    &t.s("CP4 substeps offline"),
                    &mut s.cp4_substeps_offline,
                    h("Under the CommPatch4 physics: each 40 ms tick runs as four 10 ms steps offline too, as Community Patch 4 always does online. From the next race").as_deref(),
                );
                toggle(ui, &next_race(t, "Roofed arenas lit as outdoors", ir), &mut s.cp4_shadow_shells, h("Community Patch 4 beta 0.53's outside light: with Smooth textures, while the camera is inside a big roofed building (500 ft or more across, its roof covering 70% of it), the building casts no sun shadow, so the trucks and the floor under it are lit as in the open. The building is still drawn. From the next race").as_deref());
                toggle(
                    ui,
                    &next_race(t, "Waterfalls", ir),
                    &mut s.cp4_waterfalls,
                    h("Community Patch 4 beta 0.53's waterfalls: the falls a track's .WFL places are drawn, with their mist and their sound. Off, the file is not read. From the next race").as_deref(),
                );
                toggle(ui, &t.s("Waterfall droplets"), &mut s.cp4_waterfall_droplets, h("Community Patch 4 beta 0.53 hotfix 3's waterfall droplets: spray thrown up where a fall with SPLASH lands, in water or on dry ground, near the player. Needs Waterfalls. From the next race").as_deref());
                let strength_hint = t.s("Default mask only - a track's own mask is unchanged. From the next race");
                let pc = |v: f64| format!("{}%", v.round());
                toggle(ui, &t.s("Always On Normal-Terrain"), &mut s.cp4_terrain_normal_always, h("Community Patch 4's terrain detail on every track: a track without a painted mask gets one from its ground textures, dark ground twice as detailed as bright. A track's own mask always wins. Needs CP3 Terrain detail (Enhanced look). From the next race").as_deref());
                slider(ui, &t.s("Normal-Terrain Strength"), &mut s.cp4_terrain_normal_strength, CP4_NORMAL_STRENGTH_MIN, CP4_NORMAL_STRENGTH_MAX, CP4_NORMAL_STRENGTH_STEP, &pc, Some(&strength_hint));
                toggle(ui, &t.s("Always On Normal-Water"), &mut s.cp4_water_normal_always, h("Community Patch 4's water detail on every track: small drifting ripples on the Reflective water of a track without its own water mask. A track's own mask always wins. From the next race").as_deref());
                slider(ui, &t.s("Normal-Water Strength"), &mut s.cp4_water_normal_strength, CP4_NORMAL_STRENGTH_MIN, CP4_NORMAL_STRENGTH_MAX, CP4_NORMAL_STRENGTH_STEP, &pc, Some(&strength_hint));
                toggle(ui, &t.s("Detail on ground boxes"), &mut s.cp4_ground_box_detail, h("Community Patch 4 draws the terrain detail (Normal-Terrain) on the ground boxes too, laid across them from above, so walls and buildings built of boxes take the ground's pattern. Needs CP3 Terrain detail and a detail mask. From the next race").as_deref());
                slider(ui, &t.s("Normal map strength"), &mut s.cp4_normal_map_strength, CP4_NORMAL_STRENGTH_MIN, CP4_NORMAL_STRENGTH_MAX, CP4_NORMAL_STRENGTH_STEP, &pc, h("Community Patch 4's normalStrength: how strongly Community Patch 3 normal maps bump models and trucks. CP4 uses 220% (120% before beta 0.53 hotfix 4); OpenMTM2 keeps 100%. From the next race").as_deref());
                // Community Patch 4 beta 0.55's race rules (OpenMTM2 CP4_EXE_ANALYSIS.md 24): each its own switch, off by default.
                toggle(ui, &next_race(t, "No helicopter in drags", ir), &mut s.cp4_drag_no_heli, h("Community Patch 4 beta 0.55: no helicopter in a drag race, for you or the computer trucks. From the next race").as_deref());
                toggle(ui, &next_race(t, "Crashed drag trucks stay crashed", ir), &mut s.cp4_drag_stay_crashed, h("Community Patch 4 beta 0.55: a truck that crashes in a drag race is not flipped back onto its wheels; its pass is over. From the next race").as_deref());
                toggle(ui, &next_race(t, "Sideways drag landing disqualifies", ir), &mut s.cp4_drag_sideways_dq, h("Community Patch 4 beta 0.55: a truck that lands sideways in a drag race is disqualified. From the next race").as_deref());
                toggle(ui, &next_race(t, "Helicopter to the segment start", ir), &mut s.cp4_heli_segment_start, h("Community Patch 4 beta 0.55: the Helicopter key sets your truck down near the start of the stretch of course it is on, as in the original game's computer trucks, not at the nearest point of the course. Helicopter to the last checkpoint (EVO) wins when both are on. From the next race").as_deref());
                toggle(ui, &next_race(t, "Computer trucks right themselves", ir), &mut s.cp4_cpu_self_right, h("Community Patch 4 beta 0.55: a computer truck lying over flips back onto its wheels and drives on; it calls the helicopter only when that does not free it. From the next race").as_deref());
                toggle(ui, &next_race(t, "Neutral from 1st only when slow", ir), &mut s.cp4_low_speed_neutral, h("Community Patch 4 beta 0.55's shifting: in 1st gear and rolling forward, Neutral and Reverse can be picked only at 30 mph or slower. From the next race").as_deref());
            }
            4 => {
                toggle(ui, &t.s("Terrain overlap"), &mut s.terrain_overlap, h("The ground tiles overlap by two pixels, as Monster Truck Madness 2 draws them. Off, they meet edge to edge, as MTM1 draws them. Some HD texture packs need it on. From the next race").as_deref());
                toggle(ui, &t.s("Shift gears in automatic"), &mut s.shift_in_auto, h("With Automatic gears: the shift keys and a gamepad's LB and RB still change gear, to shift down before a corner. The chosen gear holds until the engine reaches its redline or drops too low, then the automatic box takes over again. Not in the games").as_deref());
                toggle(ui, &t.s("OpenMTM2 font in-game"), &mut s.system_font, h("Every text in the race, the replays and the fly-bys (the timing board, the messages, the names, the map, the gauges and the loading screen) in OpenMTM2's own font instead of the game's bitmap fonts. Not in the games").as_deref());
                s.hud_text_size = s.hud_text_size.clamp(HUD_TEXT_SIZE_MIN, HUD_TEXT_SIZE_MAX);
                slider_u32(ui, &t.s("HUD text size"), &mut s.hud_text_size, HUD_TEXT_SIZE_MIN, HUD_TEXT_SIZE_MAX, HUD_TEXT_SIZE_STEP, &|v| format!("{v}%"), h("How big the race's text is: the timing board (lap, best, clock, back, place), the gauges' figures, the drive mode and the loading board. 100% is the game's. The version mark keeps its size. Not in OpenMTM2").as_deref());
                let mut solo = solo_chat_on(s);
                let caption = s.caption_bar;
                if toggle_enabled(ui, &t.s("Chat box in single player"), &mut solo, !caption, h("A chat box in single-player races: the announcer's text commentary and the race's messages go to it as a log, in place of the caption bar, and the Chat key types lines only you see. Off while MTM2 caption bar (MTM2) is on. Not in the games. From the next race").as_deref()) {
                    s.solo_chat = solo;
                }
                choose(ui, "opt-map-style", &t.s("Course map"), &mut s.map_style, &[(MapStyle::Openmtm2, t.s("OpenMTM2 map")), (MapStyle::Classic, t.s("MTM2 classic map"))], None);
                muted(ui, &t.s("OpenMTM2 map: a strip on the right of the screen that turns smoothly with the truck, the other trucks as white dots and yours as a yellow chevron. The Map key (Tab) cycles no names, driver names and truck names, each with its place, then turns it off; ] and [ zoom it. MTM2 classic map: the game's own map over the whole screen, which the Map key turns off, or shows with places, truck names or driver names. From the next race"));
                toggle(ui, &t.s("Checkpoints on the map"), &mut s.map_checkpoint, h("The course map marks every checkpoint with a bar across the road, the next one in yellow and kept at the map's edge when it is farther away. Not in the games").as_deref());
                let mut line = map_line_scale(s.map_line_width);
                if slider(ui, &t.s("Map line thickness"), &mut line, MAP_LINE_MIN, MAP_LINE_MAX, 0.25, &|v| format!("{v}x"), h("How thick the course map's lines are: 1x is the game's").as_deref()) {
                    s.map_line_width = line;
                }
                let mut see = map_transparency(s.map_transparency);
                if slider(ui, &t.s("Map transparency"), &mut see, 0.0, MAP_TRANSPARENCY_MAX, 0.1, &percent, h("How see-through the course map is over the race: 0% is the game's").as_deref()) {
                    s.map_transparency = (see * 10.0).round() / 10.0;
                }
                let mut names = name_transparency(s.name_transparency);
                if slider(ui, &t.s("Name transparency"), &mut names, 0.0, NAME_TRANSPARENCY_MAX, 0.1, &percent, h("How see-through the names over the trucks (the Names key) and on the course map are: 0% is the game's").as_deref()) {
                    s.name_transparency = (names * 10.0).round() / 10.0;
                }
                toggle(ui, &t.s("Skip hidden scenery"), &mut s.occlusion_culling, h("Do not draw buildings, objects and ground that are wholly behind something else. Faster on city tracks; turn it off if scenery appears late as you come round a corner. From the next race").as_deref());
                toggle(ui, &t.s("Saved shader cache"), &mut s.pipeline_cache, h("Vulkan only: the graphics driver's compiled shaders are kept in a file in the settings folder, so the next start builds them faster. Direct3D 12 and Metal drivers keep their own, and the file is not made there. Not in OpenMTM2. From the next start").as_deref());
                toggle(ui, &t.s("Ground box grain"), &mut s.ground_box_grain, h("With Ground detail on: its grain on the ground boxes too, the walls, buildings and signs built of them. Off, they keep their textures plain. From the next race").as_deref());
            }
            5 => self.computer_trucks(ui, t),
            6 => {
                choose(ui, "opt-cpr", &t.s("CPR skill level"), &mut s.cpr_skill, &[(CprSkill::Rookie, t.s("Rookie")), (CprSkill::Intermediate, t.s("Intermediate")), (CprSkill::Professional, t.s("Professional"))], h("Under the CART Precision Racing physics, how much the game helps the player's car, as its Driving Aids. Rookie: full grip, Auto-Brake, Stay on track, anti-lock brakes, traction control and Spin Correction. Intermediate: four fifths of the grip, with Stay on track, anti-lock brakes, traction control and Spin Correction. Professional: four fifths of the grip, less still on grass, dirt and rocks, and no aids").as_deref());
            }
            7 => {
                let mut grass = grass_level(s);
                if slider_u32(ui, &next_race(t, "Evo grass", ir), &mut grass, 0, GRASS_LEVEL_NAMES.len() as u32 - 1, 1, &|v| t.s(GRASS_LEVEL_NAMES[v as usize]), h("4x4 Evolution tracks: how far around the camera the grass is drawn, on every tile its .TEX marks for vegetation, pressed down under the trucks. Near is about the game's own. From the next race").as_deref()) {
                    s.evo_grass_range = grass;
                    s.evo_grass = grass > 0;
                }
                toggle(ui, &t.s("Evo particles"), &mut s.evo_particles, h("4x4 Evolution tracks: the game's tire debris, in the ground's colour, by surface (gravel, grass, sand, mud, snow) from spinning and sliding tires, and the leaves on Autumn. From the next race").as_deref());
                toggle(ui, &t.s("Evo AI life"), &mut s.evo_life, h("4x4 Evolution tracks: the game's AI life, four flocks of birds that follow the computer drivers' line, circle, land and take off when a truck comes near, as the game's ailife setting. From the next race").as_deref());
                toggle(ui, &t.s("Evo forest"), &mut s.evo_forest, h("4x4 Evolution tracks without a vegetation file (the first game's): a forest generated over every tile its .TEX marks for trees, as 4x4 Evolution 2 does, from the track's own tree models. From the next race").as_deref());
                slider_u32(ui, &t.s("Evo forest model distance"), &mut s.evo_forest_model_ft, EVO_FOREST_MODEL_FT_MIN, EVO_FOREST_MODEL_FT_MAX, EVO_FOREST_MODEL_FT_STEP, &|v| t.a("<<1>> ft", &[&v.to_string()]), h("4x4 Evolution tracks: how near the trees of a forest chunk are drawn as 3D models; farther ones are flat pictures. Farther looks better and costs frames. 512 ft is the default").as_deref());
                toggle(ui, &t.s("Helicopter to the last checkpoint"), &mut s.checkpoint_heli, h("The Helicopter key (H) sets the truck down 32 feet behind the last checkpoint it passed, facing on, as 4x4 Evolution 2's H key does, instead of at the nearest point of the course. Checkpoints sit at the corners, so it is the start of the stretch you are on. Useful on bridges. From the next race").as_deref());
            }
            8 => self.cameras(ui, t),
            _ => {
                let langs: Vec<(usize, String)> = LANGUAGES.iter().enumerate().map(|(i, (_, l))| (i, l.to_string())).collect();
                let system: Vec<String> = Vec::new();
                let now = language_of(s, &system);
                let mut i = LANGUAGES.iter().position(|(id, _)| *id == now).unwrap_or(0);
                if choose(ui, "opt-lang", &t.s("Language"), &mut i, &langs, None) {
                    s.language = Some(LANGUAGES[i].0.into());
                }
                let mut list: Vec<(usize, String)> = vec![(0, t.s("Standard"))];
                list.extend(self.loc_files.iter().enumerate().map(|(i, p)| (i + 1, loc_name(p))));
                let mut at = self.loc_files.iter().position(|p| *p == s.wording).map(|i| i + 1).unwrap_or(0);
                if choose(ui, "opt-loc", &t.s("LOC file"), &mut at, &list, None) {
                    s.wording = if at == 0 { String::new() } else { self.loc_files[at - 1].clone() };
                }
            }
        }
        // The presets sit under every sub-tab; each sets the draft, Save keeps it.
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let presets: [Preset; 3] = [
                ("MTM1 Classic preset", apply_mtm1_classic, "Monster Truck Madness 1 as it was: MTM1 sky, trucks apart, original backdrops shown, MTM1 particles and sounds with no dust or sparks, the 1996 physics, no terrain overlap, smooth textures, the MTM2 classic map with solid names, and the enhanced graphics off. Save to keep it."),
                ("MTM2 Classic preset", apply_mtm2_classic, "Monster Truck Madness 2 as it was: no MTM1 option, original backdrops, MTM2 classic dust (the game's few puffs), no sparks or water splashes, no CP3 HD weather or reflections, MTM2's water and truck reflections, backdrops, the MTM2 classic map with solid names, and the enhanced graphics off. Save to keep it."),
                ("OpenMTM2 preset", apply_open_mtm2, "The port's own picture: no MTM1 or MTM2 option, the track backdrops, tire tracks, water splashes, normal dust puffs and sparks, every enhanced part including the glossy paint, CP3 terrain detail, HD weather and reflections, and the OpenMTM2 map with names at 50% transparency. Save to keep it."),
            ];
            for (label, apply, hint) in presets {
                if button(ui, &next_race(t, label, ir), Some(&t.s(hint))).clicked() {
                    apply(&mut self.draft);
                    apply_graphics(&mut self.draft, &self.hardware);
                }
            }
        });
    }

    fn computer_trucks(&mut self, ui: &mut Ui, t: &Tr) {
        let ir = self.in_race;
        let s = &mut self.draft;
        let behaviours: Vec<(AiBehaviour, String)> = AiBehaviour::ALL.iter().map(|b| (*b, t.s(b.label()))).collect();
        choose(ui, "opt-ai", &next_race(t, "Computer trucks drive as", ir), &mut s.ai_behaviour, &behaviours, None);
        muted(ui, &t.s("OMTM2: the port's computer drivers, which weave less, catch slides, steer round objects, back out when stuck and take another course when cut off. Same as physics: the drivers of the race's physics model, MTM2's under CART Precision Racing. MTM2 and MTM1: each game's own autopilot alone, as they drove in 1998 and 1996. EVO: 4x4 Evolution's drivers on their race lines. From the next race"));
        let counts: Vec<(u32, String)> = (0..=7).map(|n| (n, n.to_string())).collect();
        if choose(ui, "opt-opponents", &next_race(t, "Computer opponents", ir), &mut s.default_opponents, &counts, Some(&t.s("How many computer trucks race by default; the Races screen picks which")))
        {
            // A new default replaces the list picked on the Races screen.
            s.opponent_trucks.clear();
        }
        let places: Vec<(u32, String)> = START_PLACES.iter().map(|&n| (n, if n == 0 { t.s("Random") } else { t.s(&ordinal(n)) })).collect();
        choose(
            ui,
            "opt-start",
            &next_race(t, "Start position", ir),
            &mut s.start_place,
            &places,
            Some(&t.s("Your place on the starting grid in a single-player race and tournament; Random leaves it to chance, as the game does. Past the last truck's place, the last")),
        );
        let rates: Vec<(u32, String)> = OPPONENT_FPS.iter().map(|&n| (n, format!("{n} FPS"))).collect();
        choose(
            ui,
            "opt-opp-fps",
            &next_race(t, "Opponent frame rate", ir),
            &mut s.opponent_fps,
            &rates,
            Some(&t.s("The frame rate the computer trucks drive as if the game ran at: they steer by the frame, so it changes how they handle. 30 is the standard")),
        );
        toggle(ui, &next_race(t, "Sonic trucks", ir), &mut s.sonic_trucks, Some(&t.s("Professional only: the computer trucks drive as on a Sonic track, on every track")));
        let ai_hint = t.s("Community Patch 3's AI Speed: how fast the computer trucks drive, from 70 to 130 percent; 100 is the standard. A tournament keeps the value it started with");
        let (percent_now, locked) = effective_ai_speed(s.ai_speed as f64, self.tournament_ai_speed, None);
        if locked {
            row(ui, &t.s("AI Speed"), Some(&ai_hint), |ui| ui.label(t.a("<<1>>% (locked)", &[&percent_now.to_string()])));
        } else {
            let mut v = percent_now;
            if slider_u32(ui, &next_race(t, "AI Speed", ir), &mut v, AI_SPEED_MIN, AI_SPEED_MAX, AI_SPEED_STEP, &|v| format!("{v}%"), Some(&ai_hint)) {
                s.ai_speed = v;
            }
        }
        let open = row(ui, &next_race(t, "Computer drivers", ir), Some(&t.s("The names of the computer drivers")), |ui| ui.button(t.s("Names...")).clicked());
        if open {
            let custom: Vec<Option<String>> = s.ai_names.iter().map(|n| Some(n.clone())).collect();
            let names = cpu_names(&custom);
            self.names = Some(names.iter().zip(CPU_NAMES).map(|(n, game)| if n == game { String::new() } else { n.clone() }).collect());
        }
    }

    fn cameras(&mut self, ui: &mut Ui, t: &Tr) {
        let s = &mut self.draft;
        let systems: Vec<(usize, String)> = CAMERA_SYSTEMS.iter().enumerate().map(|(i, c)| (i, t.s(c.name))).collect();
        let mut i = CAMERA_SYSTEMS.iter().position(|c| c.id == s.camera_system).unwrap_or(0);
        if choose(ui, "opt-cam-sys", &t.s("Camera system"), &mut i, &systems, None) {
            s.camera_system = CAMERA_SYSTEMS[i].id.into();
        }
        muted(ui, &t.s("The default views for the Camera key (V) and number keys when Short Camera Cycle is off, whatever the physics. OMTM2: the cockpit, Chase Near and Chase Far, with the standard lens. MTM2: the game's ten. MTM1: its five, with the Goodyear Blimp. EVO: 4x4 Evolution 2's cockpit, Inertia (farther back the faster you go), Sky Cam, Chase Near and Chase Far"));
        toggle(ui, &t.s("Inertia widens the lens"), &mut s.inertia_lens, Some(&t.s("With Z-mode cameras: the Inertia view stays at Chase Near's distance and widens its lens as the truck speeds up, to a quarter of Chase Near's zoom, so the ground seems to rush at the screen. Off, it pulls back instead, keeping the game's lens")));
        let open = row(ui, &t.s("Short camera cycle"), Some(&t.s("The Camera key (V) cycles through all selected views. Number keys 1-0 select the first ten checked views in the same order.")), |ui| {
            // Right to left: the button, then the switch before it.
            let views = ui.button(t.s("Views...")).clicked();
            ui.checkbox(&mut s.short_view_cycle, "");
            views
        });
        if open {
            let chosen = short_views(Some(&s.short_views));
            self.views = Some(short_view_choices().into_iter().map(|v| (v.id, camera_choice_label(v, t), chosen.contains(&v.id))).collect());
        }
        let s = &mut self.draft;
        toggle(ui, &t.s("Camera clearance"), &mut s.camera_clearance, Some(&t.s("The chase camera keeps a few feet over the ground, easing back down after a crest. Off, it may touch the ground, as in the game")));
        toggle(ui, &t.s("Follow the slope"), &mut s.camera_follow_slope, Some(&t.s("The chase camera keeps its angle to the truck up and down hills, so you see the back of the truck, not its roof or its bumper. Off, it stays level with the horizon, as in the game. Not in OpenMTM2")));
        toggle(ui, &t.s("Z-mode cameras"), &mut s.z_mode_cameras, Some(&t.s("Zoom with Shift and - or + (hold them to zoom on smoothly; a gamepad's D-pad left and right), orbit with Insert and Delete, and the Inertia view, in any race without GOLD mode. The zoom is kept for the next races")));
        toggle(ui, &t.s("Reverse camera tilt"), &mut s.camera_tilt_swap, Some(&t.s("Keypad plus raises the chase camera and keypad minus lowers it; the game's keys do the opposite. A gamepad's right stick tilts it either way")));
        // The main mouse look switch now lives in Keys > Mouse (same saved freeLook setting).
        toggle(ui, &t.s("Click to look"), &mut s.free_look_drag, Some(&t.s("With Free look: the mouse looks round only while a button is held on the picture, so moving it off the screen does not turn the camera")));
        toggle(ui, &t.s("Reverse free look"), &mut s.free_look_invert, Some(&t.s("The mouse's look turns the other way, up and down and left and right")));
        toggle(ui, &t.s("Hold free look"), &mut s.free_look_hold, Some(&t.s("A look stays where the mouse leaves it, without easing back")));
    }

    fn data(&mut self, ui: &mut Ui, t: &Tr, host: &mut dyn PanelHost) {
        let ir = self.in_race;
        let page = self.subtabs(ui, t, "Data", &["POD mounting", "POD.INI", "Settings", "MTM2 HOF"]);
        match page {
            0 => {
                muted(ui, &t.s("OpenMetalCrush reads the tracks and vehicles of Monster Truck Madness 1 and 2, CART Precision Racing and 4x4 Evolution 1 and 2. Add POD.INI reads another game folder's POD.INI and mounts every archive it lists. Reload POD.INI reads every archive the game folder's POD.INI lists afresh, in its order. The POD manager shows what is mounted, and adds single POD files from any game without the game being installed."));
                if race_button(ui, t, "POD manager", None, ir) {
                    self.out.push(PanelAction::PodManager);
                }
            }
            1 => {
                ui.horizontal_wrapped(|ui| {
                    if race_button(ui, t, "Add POD.INI", Some("Pick another game's folder: its POD.INI is read and every archive it lists is added beside the base install"), ir) {
                        self.add_pod_ini(t, host);
                    }
                    if race_button(
                        ui,
                        t,
                        "Reload POD.INI",
                        Some("Pick the Monster Truck Madness 2 folder again, or another one: its POD.INI is read and every archive it lists is mounted in the file's order"),
                        ir,
                    ) {
                        self.reload_pod_ini(t, host);
                    }
                });
            }
            2 => {
                ui.horizontal(|ui| {
                    if ui.button(t.s("Export settings")).clicked() {
                        if let Some(path) = host.pick_save(&t.s("Export settings"), "openmtm2-settings.json", JSON) {
                            if let Err(e) = host.export_settings(&self.stored, &path) {
                                self.alert = Some(e);
                            }
                        }
                    }
                    if race_button(ui, t, "Import settings", None, ir) {
                        if let Some(path) = host.pick_open(&t.s("Import settings"), JSON, false).into_iter().next() {
                            match host.import_settings(&path, &self.stored) {
                                Ok(s) => {
                                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                    self.confirm = Some(Confirm::Import(Box::new(s), name));
                                }
                                Err(e) => self.alert = Some(t.s(&e)),
                            }
                        }
                    }
                });
            }
            _ => {
                ui.horizontal_wrapped(|ui| {
                    if race_button(
                        ui,
                        t,
                        "Import drivers and Hall of Fame",
                        Some("Pick player.pro, MTM2 High Scores or both from the game's folder: their drivers and results are added to OpenMTM2's"),
                        ir,
                    ) {
                        let files = host.pick_open(&t.s("Import drivers and Hall of Fame"), &[], true);
                        if !files.is_empty() {
                            self.out.push(PanelAction::ImportGameSaves(files));
                        }
                    }
                    if button(ui, &t.s("Export drivers and Hall of Fame"), Some(&t.s("Save OpenMTM2's drivers and Hall of Fame as player.pro and MTM2 High Scores, for the game's folder"))).clicked() {
                        if let Some(dir) = host.pick_folder(&t.s("Export drivers and Hall of Fame")) {
                            self.out.push(PanelAction::ExportGameSaves(dir));
                        }
                    }
                });
            }
        }
    }

    /// Add POD.INI: another game's folder, every archive its POD.INI lists added beside the install, in place.
    fn add_pod_ini(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let Some(folder) = host.pick_folder(&t.s("Add POD.INI")) else { return };
        match host.inspect_game_folder(&folder) {
            Err(e) => self.alert = Some(t.s(&e)),
            Ok(found) => {
                let mut mounts = self.stored.mounts.clone();
                let (added, game) = mounts.add_game_folder(&found.label, &found.files);
                let count = added.len().to_string();
                let mut lines = vec![match &game {
                    Some(g) => t.a("<<1>> archives added from <<2>> (<<3>>).", &[&count, &found.label, g]),
                    None => t.a("<<1>> archives added from <<2>>.", &[&count, &found.label]),
                }];
                if !found.missing.is_empty() {
                    lines.push(t.a("Listed but not in the folder: <<1>>.", &[&found.missing.join(", ")]));
                }
                self.set_mounts(mounts);
                self.out.push(PanelAction::Remount);
                self.alert = Some(lines.join("\n"));
            }
        }
    }

    /// Reload POD.INI: the MTM2 folder picked again (the same or another), its archives mounted afresh in its order.
    fn reload_pod_ini(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let Some(folder) = host.pick_folder(&t.s("Reload POD.INI")) else { return };
        let found = host.inspect_install(&folder);
        if !found.ok && found.keys.is_empty() {
            self.alert = Some(t.s(&found.message));
            return;
        }
        let mut mounts = self.stored.mounts.clone();
        mounts.set_folder(Some(folder.to_string_lossy().into_owned()));
        let restored = mounts.reload_pod_ini(&found.keys);
        let mut lines = vec![t.a("<<1>> archives mounted, in POD.INI order.", &[&found.keys.len().to_string()])];
        if !restored.is_empty() {
            lines.push(t.a("Read again: <<1>>.", &[&restored.join(", ")]));
        }
        if !found.missing.is_empty() {
            lines.push(t.a("Listed but not in the folder: <<1>>.", &[&found.missing.join(", ")]));
        }
        self.set_mounts(mounts);
        self.out.push(PanelAction::Remount);
        self.alert = Some(lines.join("\n"));
    }

    /// A mount change acts at once, apart from the draft.
    fn set_mounts(&mut self, mounts: omc_rules::mounts::Mounts) {
        self.stored.mounts = mounts.clone();
        self.draft.mounts = mounts.clone();
        self.out.push(PanelAction::SetMounts(mounts));
    }

    /// The mount list changed elsewhere (the POD manager opened from here): the draft follows.
    pub fn mounts_changed(&mut self, mounts: &omc_rules::mounts::Mounts) {
        self.stored.mounts = mounts.clone();
        self.draft.mounts = mounts.clone();
    }

    fn footer(&mut self, ui: &mut Ui, t: &Tr, host: &mut dyn PanelHost) {
        let ir = self.in_race;
        ui.horizontal(|ui| {
            for (label, screen) in [("Hall of Fame", Some(Screen::HallOfFame)), ("Instant Replay", None), ("Start screen", Some(Screen::Start)), ("About", Some(Screen::About))] {
                if race_button(ui, t, label, None, ir) {
                    match screen {
                        Some(s) => self.request_close(Some(PanelAction::Go(s))),
                        None => {
                            if let Some(path) = host.pick_open(&t.s("Instant Replay"), &[("Replay", &["rpl", "RPL"])], false).into_iter().next() {
                                self.request_close(Some(PanelAction::Replay(path)));
                            }
                        }
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t.s("Close")).clicked() {
                    self.request_close(None);
                }
                let save = if self.unsaved() { egui::RichText::new(t.s("Save")).strong() } else { egui::RichText::new(t.s("Save")) };
                if ui.button(save).on_hover_text(t.s("Use the changes and store them")).clicked() {
                    self.store();
                }
            });
        });
    }

    fn dialogs(&mut self, ctx: &Context, t: &Tr) {
        if let Some(text) = self.alert.clone() {
            let r = egui::Modal::new(Id::unique("omc-options-alert")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(text);
                ui.add_space(8.0);
                ui.button(t.s("OK")).clicked()
            });
            if r.inner || r.should_close() {
                self.alert = None;
            }
            return;
        }
        if let Some(confirm) = self.confirm.take() {
            let text = match &confirm {
                Confirm::Close(_) => t.s("The changes to the options are not saved.\n\nOK closes without them. Cancel goes back to save them."),
                Confirm::Import(_, name) => {
                    let mut s = t.a("Replace the settings with those in <<1>>?", &[name]);
                    if self.unsaved() {
                        s.push_str("\n\n");
                        s.push_str(&t.s("The changes not saved here are lost."));
                    }
                    s
                }
            };
            let r = egui::Modal::new(Id::unique("omc-options-confirm")).show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(text);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(t.s("Cancel")).clicked() {
                        return Some(false);
                    }
                    if ui.button(t.s("OK")).clicked() {
                        return Some(true);
                    }
                    None
                })
                .inner
            });
            let answer = if r.should_close() { Some(false) } else { r.inner };
            match (answer, confirm) {
                (None, c) => self.confirm = Some(c),
                (Some(false), _) => {}
                (Some(true), Confirm::Close(then)) => {
                    self.close();
                    if let Some(a) = then {
                        self.out.push(a);
                    }
                }
                (Some(true), Confirm::Import(s, _)) => {
                    // They replace the stored settings at once, and the dialog closes (its controls showed the old ones).
                    self.draft = *s;
                    self.store();
                    self.close();
                }
            }
            return;
        }
        if let Some(mut names) = self.names.take() {
            let r = egui::Modal::new(Id::unique("omc-options-names")).show(ctx, |ui| {
                ui.heading(t.s("Computer drivers"));
                muted(ui, &t.s("The computer drivers by the order they are given out. A blank name is the game's own."));
                for (i, name) in names.iter_mut().enumerate() {
                    row(ui, &t.a("Driver <<1>>", &[&(i + 1).to_string()]), None, |ui| {
                        ui.add(egui::TextEdit::singleline(name).char_limit(CPU_NAME_MAX).hint_text(CPU_NAMES[i]).desired_width(160.0));
                    });
                }
                if ui.button(t.s("Game's names")).clicked() {
                    names.iter_mut().for_each(String::clear);
                }
                ui.add_space(6.0);
                ok_cancel(ui, t)
            });
            match if r.should_close() { Some(false) } else { r.inner } {
                None => self.names = Some(names),
                Some(false) => {}
                Some(true) => {
                    let own: Vec<String> = names.iter().map(|n| n.trim().to_string()).collect();
                    self.draft.ai_names = if own.iter().any(|n| !n.is_empty()) { own } else { Vec::new() };
                }
            }
            return;
        }
        if let Some(mut views) = self.views.take() {
            let r = egui::Modal::new(Id::unique("omc-options-views")).show(ctx, |ui| {
                ui.heading(t.s("Short camera cycle"));
                muted(ui, &t.s("V cycles through all checked views. Number keys 1-0 select the first ten checked views in this order."));
                let list_height = (ctx.content_rect().height() - 180.0).clamp(80.0, 540.0);
                egui::ScrollArea::vertical().id_salt("short-camera-views").max_height(list_height).show(ui, |ui| {
                    for (_, name, on) in views.iter_mut() {
                        ui.checkbox(on, name.as_str());
                    }
                });
                ui.add_space(6.0);
                ok_cancel(ui, t)
            });
            match if r.should_close() { Some(false) } else { r.inner } {
                None => self.views = Some(views),
                Some(false) => {}
                Some(true) => {
                    let ids: Vec<u32> = views.iter().filter(|v| v.2).map(|v| v.0).collect();
                    // None ticked keeps the list as it was.
                    if !ids.is_empty() {
                        self.draft.short_views = ids;
                    }
                }
            }
        }
    }

    /// The draft, for a test or a caller that shows a figure from it.
    pub fn draft(&self) -> &Settings {
        &self.draft
    }
}

/// A preset button: its name, what it writes, its hint.
type Preset = (&'static str, fn(&mut Settings), &'static str);

const JSON: &[FileFilter<'static>] = &[("Settings", &["json"])];

const WHEELS_DAMAGE_HINT: &str = "Hard hits, bad landings and rolls wear the wheels and dent the body; a worn wheel or a violent crash knocks one off, a huge one a whole axle. The truck limps on until they come back on, or press X for the pit crew (two seconds standing still; it fixes the body too). The timing board's Wheels line shows what is left before a wheel comes off, and N shows every truck's. Needs Crash damage. Not in Combat (it has its own), a classic network game or under MTM1 physics. Online rooms race by the owner's setting. From the next race";

/// Both device pages edit these same two camera behavior settings.
fn look_back_options(ui: &mut Ui, t: &Tr, s: &mut Settings) {
    control_heading(ui, &t.s("Camera Behavior"));
    ui.checkbox(&mut s.momentary_cockpit_look_back, t.s("Momentary Look Back (Cockpit)"));
    ui.add(egui::Label::new(t.s("Checked: Hold Look Back to look behind you from the cockpit; release to look forward. Unchecked: The rear view stays active until you press Look Forward.")).wrap());
    ui.add_space(5.0);
    ui.checkbox(&mut s.momentary_external_look_back, t.s("Momentary Look Back (External Views)"));
    ui.add(egui::Label::new(t.s("Checked: Hold Look Back to look behind the truck in external views; release to look forward. Unchecked: The rear view stays active until you press Look Forward.")).wrap());
    ui.add_space(5.0);
}

/// The section headings use a separate real bold face, keeping the ordinary rows compact.
fn control_heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    let size = egui::TextStyle::Body.resolve(ui.style()).size + 2.0;
    let font = egui::FontId::new(size, egui::FontFamily::Name(CONTROL_BOLD_FONT.into()));
    ui.add(egui::Label::new(egui::RichText::new(text).font(font).strong()).wrap());
}

/// A brief explanation for each contextual controls page; also documents how to enter that mode.
fn shortcut_description(page: usize) -> Option<&'static str> {
    match page {
        4 => Some("Replay: review recorded race action. Pause, rewind, step through frames, change playback speed and switch views or trucks. To open it, select Instant replay in the race pause menu."),
        5 => Some("Free Camera: fly around the track independently of any truck to explore the scenery, watch the action or take screenshots. Press B in a watched race or replay to toggle it. Choose a flight control scheme below."),
        6 => Some("GOLD mode: offline cheat and debug tools for testing the game. Type GOLD during a race to switch the mode on or off. Change the weather, inspect collision boxes, use autopilot or access Z-mode and slew controls."),
        _ => None,
    }
}

/// Distinguish identical view names belonging to different camera systems. Shared views keep one ID.
fn camera_choice_label(mode: &CameraMode, t: &Tr) -> String {
    camera_display_name(mode, t.0)
}

/// A shortcut based on an editable race binding, including the modifier on every alternative.
fn current_shortcut(bindings: &Bindings, action: &str, modifier: &str, t: &Tr) -> String {
    let keys = bindings.keys(action);
    if keys.is_empty() {
        t.s("Unassigned")
    } else {
        keys.iter().map(|code| format!("{modifier}{}", code_label(code))).collect::<Vec<_>>().join(" / ")
    }
}

/// A non-editable row, with the full label and keys available on hover at narrow resolutions.
fn shortcut_row(ui: &mut Ui, t: &Tr, action: &str, keys: &str) {
    shortcut_label_row(ui, &t.s(action), keys);
}

// Already translated and qualified camera labels must not go through the LOC lookup a second time.
fn shortcut_label_row(ui: &mut Ui, label: &str, keys: &str) {
    let hint = format!("{label}: {keys}");
    row(ui, label, Some(&hint), |ui| {
        ui.add(egui::Label::new(keys).truncate()).on_hover_text(hint.as_str());
    });
}

fn shortcut_rows(ui: &mut Ui, t: &Tr, shortcuts: &[(&str, &str)]) {
    for &(action, keys) in shortcuts {
        shortcut_row(ui, t, action, keys);
    }
}

/// A pad action's shared keyboard/gamepad label.
fn pad_action_label(id: &str) -> &'static str {
    ACTIONS.iter().find(|a| a.id == id).map(|a| a.label).unwrap_or("?")
}

/// Cancel and OK; `Some(true)` for OK.
fn ok_cancel(ui: &mut Ui, t: &Tr) -> Option<bool> {
    ui.horizontal(|ui| {
        if ui.button(t.s("Cancel")).clicked() {
            return Some(false);
        }
        if ui.button(t.s("OK")).clicked() {
            return Some(true);
        }
        None
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{GameFolder, InstallCheck, PodRow};
    use std::path::{Path, PathBuf};

    #[derive(Default)]
    struct Host {
        buttons: Vec<bool>,
    }

    impl PanelHost for Host {
        fn exe_version(&self) -> Option<String> {
            Some("2.00.42".into())
        }
        fn loc_files(&self) -> Vec<String> {
            vec!["MTM2-FUN.LOC".into()]
        }
        fn has_videos(&self) -> bool {
            false
        }
        fn hardware(&self) -> Hardware {
            Hardware { renderer: "Apple M3".into(), ..Default::default() }
        }
        fn pad_buttons(&mut self) -> Vec<bool> {
            self.buttons.clone()
        }
        fn test_rumble(&mut self) -> &'static str {
            "no gamepad"
        }
        fn is_fullscreen(&self) -> bool {
            false
        }
        fn pick_open(&mut self, _: &str, _: &[FileFilter<'_>], _: bool) -> Vec<PathBuf> {
            Vec::new()
        }
        fn pick_save(&mut self, _: &str, _: &str, _: &[FileFilter<'_>]) -> Option<PathBuf> {
            None
        }
        fn pick_folder(&mut self, _: &str) -> Option<PathBuf> {
            None
        }
        fn export_settings(&mut self, _: &Settings, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn import_settings(&mut self, _: &Path, c: &Settings) -> Result<Settings, String> {
            Ok(c.clone())
        }
        fn inspect_install(&mut self, _: &Path) -> InstallCheck {
            InstallCheck::default()
        }
        fn inspect_game_folder(&mut self, _: &Path) -> Result<GameFolder, String> {
            Err("no".into())
        }
        fn file_game(&mut self, _: &Path) -> Option<String> {
            None
        }
        fn pod_rows(&mut self, _: &omc_rules::mounts::Mounts) -> Vec<PodRow> {
            Vec::new()
        }
    }

    /// Cycle through every Options page and sub-page without changing the outer dialog.
    /// The large shared rectangle stays centred and fits small screens, too.
    #[test]
    fn the_dialog_fits_the_window_on_every_page() {
        let mut host = Host::default();
        let strings = Strings::default();
        let subs = [("Keys", KEY_TABS.len()), ("Extensions", EXTENSIONS.len()), ("Advanced", 10), ("Data", 4)];
        for (w, h) in [(1920.0, 1080.0), (1280.0, 720.0), (900.0, 600.0), (640.0, 480.0)] {
            let ctx = Context::default();
            OptionsPanel::install_fonts(&ctx);
            let mut panel = OptionsPanel::new();
            panel.open(&Settings::default(), &mut host, None, None);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            let mut reference: Option<egui::Rect> = None;
            // Include a second visit to Game after cycling all pages.
            for tab in (0..TABS.len()).chain(std::iter::once(0)) {
                let name = TABS[tab];
                let count = subs.iter().find(|(page, _)| *page == name).map(|(_, n)| *n).unwrap_or(1);
                panel.tab = tab;
                for sub in 0..count {
                    panel.sub.insert(name, sub);
                    for _ in 0..3 {
                        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                        let mut out = ctx.run_pass(input, |ctx| {
                            panel.show(ctx, &strings, &mut host);
                        });
                        out.textures_delta.clear();
                    }
                    let rect = ctx.memory(|m| m.area_rect(Id::unique("omc-options"))).expect("the dialog");
                    assert!(screen.contains_rect(rect), "{name}/{sub} at {w}x{h}: {rect:?}");
                    assert!(rect.width() <= 1321.0, "{name}/{sub}: {rect:?}");
                    if w >= 1280.0 && h >= 720.0 {
                        assert!(rect.width() > 1000.0, "{name}/{sub} should use the wider dialog: {rect:?}");
                        assert!(rect.height() >= (h - 56.0).min(1200.0), "{name}/{sub} should use nearly all available height: {rect:?}");
                    }
                    assert!((rect.center().x - w / 2.0).abs() < 1.0, "{name}/{sub} not centred: {rect:?}");
                    if let Some(first) = reference {
                        assert!((rect.min - first.min).length() <= 1.0 && (rect.max - first.max).length() <= 1.0,
                            "{name}/{sub} at {w}x{h} moved or resized the dialog: first={first:?}, current={rect:?}");
                    } else {
                        reference = Some(rect);
                    }
                }
            }
        }
    }

    /// Two rows in a row on a wide page, one under the other on a narrow one; a heading between them breaks the line.
    #[test]
    fn rows_go_two_to_a_line_where_the_page_is_wide() {
        for (width, beside, compact) in [(800.0, true, false), (800.0, true, true), (500.0, false, false), (500.0, false, true)] {
            let ctx = Context::default();
            let mut rects = Vec::new();
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0))), ..Default::default() };
            let mut out = ctx.run_pass(input, |ctx| {
                egui::Area::new(Id::unique("omc-rows-test")).show(ctx, |ui| {
                    ui.set_min_width(width - 20.0);
                    ui.set_max_width(width - 20.0);
                    option_columns(ui, compact, |ui| {
                        rects.push(row(ui, "One", None, |ui| ui.label("1").rect));
                        rects.push(row(ui, "Two", None, |ui| ui.label("2").rect));
                        super::super::widgets::heading(ui, "Heading");
                        rects.push(row(ui, "Three", None, |ui| ui.label("3").rect));
                    });
                });
            });
            out.textures_delta.clear();
            let same_line = (rects[0].center().y - rects[1].center().y).abs() < 1.0;
            assert_eq!(same_line, beside, "{width}: {rects:?}");
            assert!(rects[2].top() > rects[1].bottom(), "{width}: {rects:?}");
        }
    }

    #[test]
    fn short_cycle_labels_are_unique_and_show_camera_systems() {
        let strings = Strings::default();
        let t = Tr(&strings);
        let labels: Vec<_> = short_view_choices().into_iter().map(|v| camera_choice_label(v, &t)).collect();
        assert_eq!(labels.len(), 20);
        assert_eq!(labels.iter().collect::<std::collections::HashSet<_>>().len(), 20);
        for name in ["Cockpit (OMTM2 / MTM2 / MTM1 / EVO)", "RaceCam (MTM2 / MTM1)",
            "Chase Near (EVO)", "Chase Near (OMTM2)", "Chase Near (MTM1)", "Chase Near (MTM2)",
            "Inertia (OMC / Z-mode)", "Inertia (EVO)"] {
            assert!(labels.iter().any(|label| label == name), "{name}: {labels:?}");
        }
    }

    #[test]
    fn shortcut_reference_follows_current_bindings() {
        let strings = Strings::default();
        let t = Tr(&strings);
        let mut b = merge_bindings(None);
        assert_eq!(current_shortcut(&b, "camera", "Shift + ", &t), "Shift + V");
        b.0.insert("camera", vec!["KeyJ".into(), "KeyP".into()]);
        assert_eq!(current_shortcut(&b, "camera", "Shift + ", &t), "Shift + J / Shift + P");
        b.0.insert("camera", Vec::new());
        assert_eq!(current_shortcut(&b, "camera", "Shift + ", &t), "Unassigned");
    }

    #[test]
    fn contextual_control_pages_explain_how_to_enter_the_mode() {
        assert!(shortcut_description(4).unwrap().contains("Instant replay"));
        assert!(shortcut_description(5).unwrap().contains("Press B"));
        assert!(shortcut_description(6).unwrap().contains("Type GOLD"));
        assert!(shortcut_description(0).is_none());
    }

    #[test]
    fn every_page_draws() {
        let ctx = Context::default();
        OptionsPanel::install_fonts(&ctx);
        let mut host = Host::default();
        let mut panel = OptionsPanel::new();
        panel.open(&Settings::default(), &mut host, Some("Display"), None);
        let strings = Strings::default();
        let subs = [("Keys", KEY_TABS.len()), ("Extensions", EXTENSIONS.len()), ("Advanced", 10), ("Data", 4)];
        for (tab, name) in TABS.iter().enumerate() {
            let n = subs.iter().find(|(page, _)| page == name).map(|(_, n)| *n).unwrap_or(1);
            for sub in 0..n {
                panel.tab = tab;
                panel.sub.insert(*name, sub);
                crate::panels::test_pass(&ctx, |ctx| {
                    let out = panel.show(ctx, &strings, &mut host);
                    assert!(out.is_empty(), "{:?}", out);
                });
            }
        }
        panel.draft.graphics = GraphicsChoice::Custom;
        panel.tab = 1;
        crate::panels::test_pass(&ctx, |ctx| {
            panel.show(ctx, &strings, &mut host);
        });
    }

    #[test]
    fn a_key_bound_leaves_the_action_that_had_it_and_escape_cancels() {
        let mut host = Host::default();
        let mut panel = OptionsPanel::new();
        panel.open(&Settings::default(), &mut host, None, None);
        assert!(!panel.capture_key("KeyQ"), "nothing is being bound");
        let accelerate = merge_bindings(None).keys("accelerate").to_vec();
        panel.listening = Some("brake");
        assert!(panel.capturing_keys());
        assert!(panel.capture_key(&accelerate[0]));
        let now = merge_bindings(Some(&panel.draft.bindings));
        assert_eq!(now.keys("brake"), [accelerate[0].clone()]);
        assert!(!now.keys("accelerate").contains(&accelerate[0]));
        assert!(!now.keys("accelerate").is_empty());
        panel.listening = Some("brake");
        assert!(panel.capture_key("KeyB"));
        let now = merge_bindings(Some(&panel.draft.bindings));
        assert!(now.keys("handbrake").is_empty());
        assert_eq!(now.keys("brake"), ["KeyB"]);
        assert!(panel.unsaved());
        panel.listening = Some("left");
        assert!(panel.capture_key("Escape"));
        assert_eq!(panel.note, "Cancelled.");
    }

    #[test]
    fn a_pad_button_is_bound_once_let_go_and_pressed() {
        let mut host = Host { buttons: vec![true, false, false] };
        let mut panel = OptionsPanel::new();
        panel.open(&Settings::default(), &mut host, None, None);
        panel.pad = Some(PadListen { action: "camera", until: Instant::now() + PAD_WAIT, before: host.pad_buttons() });
        panel.poll_pad(&mut host);
        assert!(panel.pad.is_some(), "A was already held");
        host.buttons = vec![true, false, true];
        panel.poll_pad(&mut host);
        assert!(panel.pad.is_none());
        assert!(panel.pad_captured());
        assert_eq!(merge_pad_bindings(Some(&panel.draft.pad_bindings)).buttons("camera"), [2]);
    }

    #[test]
    fn save_puts_the_draft_to_use_and_close_asks_first() {
        let mut host = Host::default();
        let mut panel = OptionsPanel::new();
        panel.open(&Settings::default(), &mut host, None, None);
        panel.draft.laps = 9;
        panel.request_close(None);
        assert!(panel.is_open() && panel.confirm.is_some(), "unsaved: it asks");
        panel.confirm = None;
        panel.store();
        assert!(!panel.unsaved());
        assert!(matches!(panel.out.last(), Some(PanelAction::Use(s)) if s.laps == 9));
        panel.request_close(Some(PanelAction::Go(Screen::About)));
        assert!(!panel.is_open());
        assert_eq!(panel.out[panel.out.len() - 2..], [PanelAction::Closed, PanelAction::Go(Screen::About)]);
    }
}
