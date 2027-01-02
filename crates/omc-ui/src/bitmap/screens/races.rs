//! The Races screen, ported from OpenMTM2 `src/ui/screens/race-select.js`: the tracks in a list with its filter, a tab
//! per game (one list for all in the classic menus), the track's picture with its type, POD and place, which opens
//! everything known of the track (`details_dialog`, OpenMTM2 `src/ui/track-details.js`), the laps or minutes, the Mode list (the track's own
//! race, Free Roam, Fly-by), the weather the track allows, and the Computer Opponents dialog. Every change is kept as
//! the race to start (`setRaceConfig`), so the bar's GO runs it from any screen.
//!
//! On a drag strip the weekend button opens the Drag weekend dialog (`drag_field`), or resumes the weekend under way.
//!
//! An MTM1 track whose SIT names a map has Zoom: the map with its description over it.
//!
//! The Mode list carries every extension mode ported (`omc_rules::extensions`) that an installed track takes, as
//! race-select.js offers them: the mode filters the list, owns the track when it locks it, gives the length box its
//! label and setting, locks the weather it plays in, refuses GO short of its trucks, and has its Settings beside it.
//! Not yet: the Computer Opponents dialog's team and role picks (`chooseOpponents`' `team`); a team mode's trucks are
//! filled in by the mode.

use super::drag_field::{self, DragField, FieldClosed};
use super::opponents::{Closed, Opponents};
use super::Screen;
use crate::bitmap::context::{MenuContext, RaceConfig};
use crate::bitmap::menus::{Nav, Route};
use crate::bitmap::stage::{frame, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui, INFO_SHADOW, SOFT_SHADOW};
use super::drivers::short_pod_path;
use omc_rules::catalog::CatalogTrack;
use omc_rules::extensions::{self as ext, Manifest};
use omc_rules::menu_data::{race_type_name, track_group, track_groups, track_info_rows, track_preview_bmp, track_type_line, track_type_text, txv_rows, GAME_MODES};
use omc_rules::extensions::mutators::field_for;
use omc_rules::settings::{Physics, WeatherChoice};
use omc_rules::weather::{allowed_pairs, allowed_weathers, plain_weather, resolve_weather, time_of, weather_code, weather_name_in, FIRST_PAIR, TIME_NAMES, WEATHER_NAMES};
use serde_json::Value;

const SUPPORTED: [&str; 5] = ["circuit", "rally", "summit", "drag", "freeroam"];

pub struct Races {
    track: String,
    game_mode: String,
    laps: String,
    filter: String,
    last_selection: Option<(String, usize, usize)>,
    spectator: bool,
    selected_opponents: Vec<String>,
    /// The extensions off and the physics the list was last fitted to (`trim_field`).
    fitted_to: (Vec<String>, Physics),
    /// A drag strip's one computer truck, kept apart from the list for the other tracks.
    drag_opponents: Option<Vec<String>>,
    dialog: Option<Opponents>,
    /// The Time & Weather dialog's weather and time of day, while it is open.
    custom: Option<(i32, i32)>,
    /// The Drag weekend dialog (`chooseField`).
    field: Option<DragField>,
    /// An MTM1 track's zoom map up (`openZoomMap`): its `UI\*.BMP` and its description.
    zoom: Option<(String, Option<String>)>,
    /// The track's details are up (`openTrackDetails`).
    details: bool,
    /// The game's tab the list shows (`track_group`), the chosen track's own to begin with; the modern stage only.
    tab: &'static str,
    /// The track chosen before a track-locking extension took its own (`trackBeforeExtension`).
    track_before_extension: Option<String>,
}

/// The Mode list (`modes`): the core modes, then every extension available for the installed tracks; none in a CP4
/// room, whose protocol has no mode to send (CP4_INTEROP_QUESTIONS.md 1).
fn modes(ctx: &MenuContext) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = GAME_MODES.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect();
    if !ctx.net.game.as_ref().is_some_and(|g| g.cp4) {
        let tracks: Vec<CatalogTrack> = ctx.tracks_shown().into_iter().cloned().collect();
        out.extend(ext::available_extensions(&tracks, &ctx.data.settings).into_iter().map(|e| (e.id.to_string(), e.name.to_string())));
    }
    out
}

/// How far in the Type box its caption is written, and under it the list's types (`Ui::select_in`).
pub const TYPE_INSET: f32 = 6.0;

/// `typeLabel`: the type as the list shows it. Under a game's tab, the type in a word; in the classic menus' one list,
/// the SIT's own label with its game, or the race type's name in the table in force.
fn type_label(ctx: &MenuContext, t: &CatalogTrack, art: bool) -> String {
    if !art {
        return track_type_text(t, &|s| ctx.tr(s));
    }
    t.type_label.clone().unwrap_or_else(|| format!("{}{}", ctx.tr(race_type_name(&t.race_type)), if t.game == "MTM1" { " (MTM1)" } else { "" }))
}

impl Races {
    pub fn new(ctx: &mut MenuContext) -> Races {
        let tracks = ctx.tracks_shown();
        let last = ctx.data.extra_str("lastTrack");
        let track = tracks.iter().find(|t| Some(t.key()) == last.as_deref()).or(tracks.first()).map(|t| (*t).clone());
        let s = &ctx.data.settings;
        let mut game_mode = if modes(ctx).iter().any(|m| m.0 == s.game_mode) { s.game_mode.clone() } else { "default".into() };
        // Free Roam used to be its own box: a save with it ticked opens in the Free Roam mode now.
        if game_mode == "default" && ctx.data.extra_bool("freeRoam") {
            game_mode = "freeroam".into();
        }
        let spectator = ctx.data.extra_bool("spectator");
        let player = ctx.player_truck();
        let shown = ctx.trucks_shown();
        let valid = |f: &String| shown.iter().any(|t| &t.file == f && (spectator || Some(&t.file) != player.as_ref()));
        // An extension may make room for more than eight, and a truck more than once.
        let most = if ctx.net.game.is_none() { (ctx.field_size)(s, player.as_deref(), None) } else { 8 };
        let mut selected: Vec<String> = Vec::new();
        for f in &s.opponent_trucks {
            if valid(f) && (most > 8 || !selected.contains(f)) {
                selected.push(f.clone());
            }
        }
        selected.truncate(if spectator { most } else { most - 1 });
        let mut r = Races {
            track: String::new(),
            game_mode,
            laps: String::new(),
            filter: ctx.data.settings.track_filter.clone(),
            last_selection: None,
            spectator,
            selected_opponents: selected,
            fitted_to: (s.disabled_extensions.clone(), s.physics),
            drag_opponents: None,
            dialog: None,
            custom: None,
            field: None,
            zoom: None,
            details: false,
            tab: "",
            track_before_extension: None,
        };
        // A track-locking extension takes its own track; the one chosen before comes back with another mode.
        let track = match (track, ext::extension_by_id(&r.game_mode).filter(|e| e.track_locked)) {
            (Some(t), Some(e)) => {
                r.track_before_extension = Some(t.key().to_string());
                let shown: Vec<CatalogTrack> = tracks.iter().map(|t| (*t).clone()).collect();
                ext::track_for_extension(Some(e), &shown, &t).cloned()
            }
            (t, _) => t,
        };
        if let Some(t) = track {
            if t.free_roam_only && r.game_mode == "default" {
                r.game_mode = "freeroam".into();
            }
            r.track = t.key().to_string();
            r.tab = track_group(&t);
            r.laps = r.length_for(ctx, &t).to_string();
            r.remember(ctx);
        }
        r
    }

    fn track<'c>(&self, ctx: &'c MenuContext) -> Option<&'c CatalogTrack> {
        ctx.catalog.track(&self.track)
    }

    fn on_drag_strip(t: &CatalogTrack) -> bool {
        t.race_type == "drag" || t.race_rules.as_deref() == Some("parallel")
    }

    fn is_free_roam(&self, t: &CatalogTrack) -> bool {
        self.game_mode == "freeroam" || (self.game_mode == "default" && t.free_roam_only)
    }

    /// The extension chosen in the Mode list, or none for a core mode.
    fn extension(&self) -> Option<&'static Manifest> {
        ext::extension_by_id(&self.game_mode)
    }

    /// Whether the chosen track can be played in the chosen mode (`playable`).
    fn playable(&self, t: &CatalogTrack) -> bool {
        match self.extension() {
            Some(e) => (e.accepts_track)(t),
            None => self.game_mode != "default" || SUPPORTED.contains(&t.race_type.as_str()),
        }
    }

    /// The length box's value in the mode: an extension's declared setting, else the track's laps (`lengthFor`).
    fn length_for(&self, ctx: &MenuContext, t: &CatalogTrack) -> u32 {
        ext::extension_length(&ctx.data.settings.extensions, self.extension()).unwrap_or_else(|| ctx.data.settings.track_length(&t.file, &t.race_type, t.default_laps))
    }

    fn opponents_now(&mut self, ctx: &mut MenuContext, t: &CatalogTrack) -> Vec<String> {
        // A mode driven alone takes none of them; the list is kept for the other modes.
        if ext::solo_extension(self.extension()) {
            return ext::opponents_for(self.extension(), &self.selected_opponents);
        }
        if !Self::on_drag_strip(t) {
            return self.selected_opponents.clone();
        }
        if self.drag_opponents.is_none() {
            let player = ctx.player_truck();
            let files: Vec<String> = ctx.trucks_shown().iter().filter(|x| Some(&x.file) != player.as_ref()).map(|x| x.file.clone()).collect();
            let pick = if files.is_empty() { vec![] } else { vec![files[(((ctx.random)() * files.len() as f64).floor() as usize).min(files.len() - 1)].clone()] };
            self.drag_opponents = Some(pick);
        }
        self.drag_opponents.clone().unwrap_or_default()
    }

    // Only an edit should override the defaults. Browsing tracks also calls remember().
    fn edit_length(&mut self, ctx: &mut MenuContext) {
        if self.game_mode == "default" {
            if let Ok(length @ 1..=99) = self.laps.parse::<u32>() {
                ctx.data.settings.track_lengths.insert(self.track.clone(), length);
                ctx.data.dirty.settings = true;
            }
        }
        self.remember(ctx);
    }

    /// `remember`: the choices into the settings and the race to start.
    /// Options changed the extensions or the physics: one that made room for more trucks may be off since they were picked.
    fn trim_field(&mut self, ctx: &mut MenuContext) {
        let s = &ctx.data.settings;
        if self.fitted_to.0 == s.disabled_extensions && self.fitted_to.1 == s.physics {
            return;
        }
        self.fitted_to = (s.disabled_extensions.clone(), s.physics);
        let most = if ctx.net.game.is_none() { (ctx.field_size)(s, ctx.player_truck().as_deref(), None) } else { 8 };
        let fits = field_for(&self.selected_opponents, most, self.spectator);
        if fits != self.selected_opponents {
            self.selected_opponents = fits;
            self.remember(ctx);
        }
    }

    fn remember(&mut self, ctx: &mut MenuContext) {
        let Some(t) = self.track(ctx).cloned() else { return };
        let laps = self.laps.trim().parse::<u32>().ok().filter(|&v| v >= 1).unwrap_or_else(|| self.length_for(ctx, &t)).clamp(1, 99);
        self.laps = laps.to_string();
        let opponents = self.opponents_now(ctx, &t);
        let free_roam = self.is_free_roam(&t);
        let weather = match ctx.data.settings.weather {
            WeatherChoice::Random => None,
            WeatherChoice::Fixed(w) => Some(w),
        };
        *ctx.race_config = Some(RaceConfig {
            mode: t.race_type.clone(),
            track: t.key().to_string(),
            laps,
            difficulty: ctx.data.settings.difficulty,
            game_mode: self.game_mode.clone(),
            opponents,
            weather,
            free_roam,
            spectator: self.spectator && !free_roam && self.game_mode != "flyby" && !ext::solo_extension(self.extension()),
            playable: self.playable(&t),
        });
        // An extension's length is its own setting.
        if let Some(e) = self.extension() {
            if let Some(l) = e.length {
                let now = omc_rules::extension_settings::settings_for_extension(&ctx.data.settings.extensions, e.id).get(l.key).and_then(Value::as_f64);
                if now != Some(laps as f64) {
                    omc_rules::extension_settings::set_extension_setting(&mut ctx.data.settings.extensions, e.id, l.key, Value::from(laps));
                    ctx.data.dirty.settings = true;
                }
            }
        }
        let s = &mut ctx.data.settings;
        if s.game_mode != self.game_mode || s.opponent_trucks != self.selected_opponents || s.opponents != self.selected_opponents.len() as u32 {
            s.game_mode = self.game_mode.clone();
            s.opponent_trucks = self.selected_opponents.clone();
            s.opponents = self.selected_opponents.len() as u32;
            ctx.data.dirty.settings = true;
        }
        // A locked track is not the player's choice: the previous choice stays remembered.
        if !self.extension().is_some_and(|e| e.track_locked) {
            ctx.data.set_extra("lastTrack", Value::String(t.key().to_string()));
        }
        ctx.data.set_extra("spectator", Value::Bool(self.spectator));
        if ctx.data.settings.extra.remove("freeRoam").is_some() {
            ctx.data.dirty.settings = true;
        }
    }

    fn choose_track(&mut self, ctx: &mut MenuContext, key: &str) {
        // A track-locking extension ignores track choices while it is active.
        if self.extension().is_some_and(|e| e.track_locked) && key != self.track {
            return;
        }
        if key != self.track {
            ctx.sounds.push(("TRACK", 0.7));
        }
        self.track = key.to_string();
        if let Some(t) = self.track(ctx).cloned() {
            if t.free_roam_only && self.game_mode == "default" {
                self.game_mode = "freeroam".into();
            }
            self.tab = track_group(&t);
            self.laps = self.length_for(ctx, &t).to_string();
        }
        self.remember(ctx);
    }

    /// The Mode list's change (`modeSelect` `change`): a track-locking extension owns the track while selected, then
    /// gives the player's choice back; any other mode keeps the track when it can be played there, else takes the
    /// first one it lists.
    fn choose_mode(&mut self, ctx: &mut MenuContext, mut next: String) {
        if next == self.game_mode {
            return;
        }
        let shown: Vec<CatalogTrack> = ctx.tracks_shown().into_iter().cloned().collect();
        let Some(mut track) = self.track(ctx).cloned() else { return };
        let previous = self.extension();
        let coming = ext::extension_by_id(&next);
        if let Some(e) = coming.filter(|e| e.track_locked) {
            if !previous.is_some_and(|p| p.track_locked) {
                self.track_before_extension = Some(track.key().to_string());
            }
            let Some(t) = ext::track_for_extension(Some(e), &shown, &track).cloned() else { return };
            track = t;
        } else if previous.is_some_and(|p| p.track_locked) {
            if let Some(t) = self.track_before_extension.take().and_then(|f| ctx.catalog.track(&f).cloned()) {
                track = t;
            }
        }
        if let Some(e) = coming.filter(|e| !(e.accepts_track)(&track)) {
            let Some(t) = ext::track_for_extension(Some(e), &shown, &track).cloned() else { return };
            track = t;
        }
        // A track with no race on it has no Race mode: the list falls back to Free Roam.
        if track.free_roam_only && next == "default" {
            next = "freeroam".into();
        }
        self.game_mode = next;
        self.track = track.key().to_string();
        self.tab = track_group(&track);
        self.laps = self.length_for(ctx, &track).to_string();
        self.remember(ctx);
    }
}

impl Screen for Races {
    fn back(&mut self, _ctx: &mut MenuContext) -> bool {
        std::mem::take(&mut self.details) || self.zoom.take().is_some() || self.dialog.take().is_some() || self.custom.take().is_some() || self.field.take().is_some()
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        self.trim_field(ctx);
        // Its extension was switched off in Options meanwhile.
        if self.extension().is_some_and(|e| !ext::mutators::extension_enabled(&ctx.data.settings, e.id)) {
            self.choose_mode(ctx, "default".into());
        }
        let Some(track) = self.track(ctx).cloned() else {
            let out = frame(ui, ctx, &FrameSpec { title: "Races", backdrop: Some("RACES"), current: Some(BarAction::Races), ..Default::default() });
            if let Some(a) = out.action {
                return Nav::Bar(a);
            }
            ui.panel([120.0, 180.0, 400.0, 60.0]);
            ui.text_in(FontKind::Body, [120.0, 180.0, 400.0, 60.0], &ctx.tr("The install has no tracks."), colors::ERROR, Align::Centre);
            return Nav::Stay;
        };
        let modal = self.dialog.is_some() || self.custom.is_some() || self.field.is_some() || self.zoom.is_some() || self.details;
        ui.blocked = modal;
        let playable = self.playable(&track);
        // A mode that needs more trucks (two at least) waits for the opponents (`updateGoButton`).
        let picked = self.opponents_now(ctx, &track).len();
        let short = ext::entrants_shortfall(self.extension(), picked, self.spectator);
        let out =
            frame(ui, ctx, &FrameSpec { title: "Races", backdrop: Some("RACES"), current: Some(BarAction::Races), go_enabled: playable && short.is_none(), ..Default::default() });
        let art = out.art;
        let mut nav = out.action.map(Nav::Bar).unwrap_or(Nav::Stay);
        let r = |classic: [f32; 4], modern: [f32; 4]| if art { classic } else { modern };
        // Without the art (user 2026-12-25): a tab per game and the list down the left, the track's picture as high as
        // Driver Check-in's garage, and the race's own controls in one row under both, each under its name.
        let list_r = r([42.0, 141.0, 274.0, 189.0], [29.0, 119.0, 266.0, 192.0]);
        // The box round the filter and the list, which the tabs stand on.
        let page_r = [24.0, 87.0, 276.0, 229.0];
        let mode_label = r([237.0, 349.0, 58.0, 24.0], [24.0, 323.0, 208.0, 17.0]);
        let mut mode_r = r([300.0, 350.0, 109.0, 26.0], [24.0, 342.0, 208.0, 32.0]);
        let preview_r = r([343.0, 123.0, 255.0, 208.0], [308.0, 64.0, 308.0, 252.0]);
        let opp_r = r([343.0, 83.0, 129.0, 32.0], [464.0, 342.0, 152.0, 32.0]);
        let length_label = r([48.0, 350.0, 58.0, 24.0], [240.0, 323.0, 64.0, 17.0]);
        let length_r = r([107.0, 350.0, 35.0, 20.0], [240.0, 342.0, 60.0, 32.0]);
        let weather_label = [308.0, 323.0, 148.0, 17.0];
        let weather_r = r([487.0, 350.0, 110.0, 26.0], [308.0, 342.0, 148.0, 32.0]);
        // A party mode is a filter too: only the tracks it can be played on are listed; a locked one alone.
        let extension = self.extension();
        let locked = extension.is_some_and(|e| e.track_locked);
        let playable_here: Vec<CatalogTrack> = ctx.tracks_shown().into_iter().filter(|t| if locked { t.key() == track.key() } else { extension.is_none_or(|e| (e.accepts_track)(t)) }).cloned().collect();
        // The tabs: the games with a track to list. A tab picked leaves the chosen track as it is.
        let playable_here: Vec<CatalogTrack> = if art {
            playable_here
        } else {
            let groups = track_groups(&playable_here);
            if !groups.iter().any(|g| g.0 == self.tab) {
                self.tab = groups.first().map_or("", |g| g.0);
            }
            let w = (page_r[2] - 2.0 * (groups.len().max(1) - 1) as f32) / groups.len().max(1) as f32;
            let mut open = None;
            for (i, (id, label)) in groups.iter().enumerate() {
                let tab_r = [page_r[0] + i as f32 * (w + 2.0), 62.0, w, 26.0];
                if ui.button(&format!("races.tab.{id}"), tab_r, label, ButtonStyle::Tab { selected: self.tab == *id }, true) {
                    self.tab = id;
                }
                if self.tab == *id {
                    open = Some(tab_r);
                }
            }
            ui.tab_page(page_r, open);
            playable_here.into_iter().filter(|t| track_group(t) == self.tab).collect()
        };
        // The modern stage's controls are larger, and so is what they say.
        let control_font = if art { FontKind::Body } else { FontKind::Px(14) };
        let type_caption = ctx.tr("Type");
        let mut types: Vec<String> = Vec::new();
        for t in &playable_here {
            let l = type_label(ctx, t, art);
            if !types.contains(&l) {
                types.push(l);
            }
        }
        // As wide as the types under it, which start where its caption does, and the list's scroll bar.
        let type_w = types.iter().map(|l| ui.text_width(FontKind::Px(12), l) + TYPE_INSET + 14.0).fold(ui.text_width(FontKind::Body, &type_caption) + 26.0, f32::max).clamp(72.0, 120.0).ceil();
        let filter_r = if art { [42.0, 98.0, 152.0, 22.0] } else { [list_r[0], 93.0, list_r[2] - type_w, 24.0] };
        if !art || ctx.data.settings.track_filter_open {
            ui.text_field_styled("races.filter", filter_r, &mut self.filter, 40, FontKind::Filter, [0x10, 0x14, 0x1f, 255], [0x6c, 0x7f, 0xb3, 255], 7.0);
        }
        let typed = ui.editing_text("races.filter").map(String::from).unwrap_or_else(|| self.filter.clone());
        if ctx.data.settings.track_filter != typed {
            ctx.data.settings.track_filter.clone_from(&typed);
            ctx.data.dirty.settings = true;
        }
        if typed.is_empty() && (!art || ctx.data.settings.track_filter_open) {
            let lh = ui.line_height(FontKind::Filter);
            ui.text(FontKind::Filter, filter_r[0] + 7.0, (filter_r[1] + (filter_r[3] - lh) / 2.0).round(), &ctx.tr("Filter tracks"), if art { [187, 187, 187, 255] } else { [0xb8, 0xc0, 0xd8, 255] });
        }
        if art {
            let search = [171.0, 124.0, 22.0, 17.0];
            if ui.button("races.search", search, &ctx.tr("Filter tracks"), ButtonStyle::Hotspot, true) {
                ctx.data.settings.track_filter_open = !ctx.data.settings.track_filter_open;
                ctx.data.dirty.settings = true;
                if ctx.data.settings.track_filter_open { ui.begin_text("races.filter", filter_r, &self.filter); }
            }
            ui.funnel(search, ctx.data.settings.track_filter_open);
            let types = [294.0, 124.0, 22.0, 17.0];
            if ui.button("races.types", types, &ctx.tr("Track Type"), ButtonStyle::Hotspot, true) {
                ctx.data.settings.track_type_open = !ctx.data.settings.track_type_open;
                ctx.data.dirty.settings = true;
            }
            ui.funnel(types, ctx.data.settings.track_type_open);
        }
        let query = if !art || ctx.data.settings.track_filter_open { typed.as_str() } else { "" };
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        let type_visible = !art || ctx.data.settings.track_type_open;
        let mut ti = 0;
        if type_visible {
            let mut options = vec![ctx.tr("All")];
            options.extend(types.iter().cloned());
            ti = ctx.data.settings.track_type.as_ref().and_then(|f| types.iter().position(|t| t == f)).map_or(0, |i| i + 1);
            let type_r = if art { [194.0, 98.0, 122.0, 22.0] } else { [list_r[0] + list_r[2] - type_w, 93.0, type_w, 24.0] };
            let caption = (!art).then_some((type_caption.as_str(), ti != 0));
            if ui.select_captioned("races.type", type_r, &options, &mut ti, true, caption) {
                ctx.data.settings.track_type = (ti > 0).then(|| types[ti - 1].clone());
                ctx.data.dirty.settings = true;
            }
        }
        let tracks: Vec<CatalogTrack> = playable_here
            .into_iter()
            .filter(|t| ti == 0 || type_label(ctx, t, art) == types[ti - 1])
            .filter(|t| {
                let text = format!("{} {} {}", t.name, type_label(ctx, t, art), t.file).to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect();
        if !art {
            ui.fill(list_r, [0x0d, 0x12, 0x20, 255]);
            if tracks.is_empty() {
                ui.text_in(FontKind::Px(12), [list_r[0] + 4.0, list_r[1] + 2.0, list_r[2] - 8.0, 18.0], &ctx.tr("No track matches."), colors::MUTED, Align::Left);
            }
        }
        let rows: Vec<Vec<String>> = tracks.iter().map(|t| vec![t.name.clone(), type_label(ctx, t, art)]).collect();
        // Tracks with a saved Hall of Fame recording that can be raced against as a ghost get a small icon; clicking
        // it opens the Hall of Fame on that track.
        let replay_marks: Vec<bool> = tracks.iter().map(|t| ctx.data.track_has_hall_replay(&t.file)).collect();
        let at = tracks.iter().position(|t| t.key() == self.track);
        // Reveal on entry, selection and filtering, leaving the wheel free between changes.
        let selection = at.map(|k| (self.track.clone(), k, tracks.len()));
        let reveal = self.last_selection != selection;
        if reveal && at.is_none() { ui.scroll_list_to("races.tracks", 0); }
        self.last_selection = selection;
        let mut icon = |k: usize| {
            let t = &tracks[k];
            let map = t.map_bmp.as_ref().filter(|_| t.game == "MTM2");
            t.ui_small.as_ref().or(map).or(t.logo_bmp.as_ref())
                .and_then(|name| ctx.art.ui_image(name))
                .or_else(|| ctx.art.ui_image("TN-NEW"))
        };
        let ev = if art {
            ui.list_rows(FontKind::Px(12), "races.tracks", list_r, &rows, &[114.0], at, true, reveal, Some(&mut icon), &replay_marks)
        } else {
            ui.list_rows(FontKind::Px(12), "races.tracks", list_r, &rows, &[list_r[2] - type_w + TYPE_INSET - 3.0], at, true, reveal, None, &replay_marks)
        };
        if let Some(k) = ev.icon_clicked {
            nav = Nav::Go(Route::Hall { track: Some(tracks[k].file.clone()), selected: None });
        }
        if let Some(k) = ev.clicked {
            let f = tracks[k].key().to_string();
            self.choose_track(ctx, &f);
        }
        if let Some(k) = ev.activated {
            let f = tracks[k].key().to_string();
            self.choose_track(ctx, &f);
            if let Some(t) = self.track(ctx).cloned() {
                if self.playable(&t) {
                    if self.game_mode == "flyby" {
                        nav = Nav::Race;
                    } else if ev.clicked.is_some() {
                        // Preserve the mouse double-click shortcut.
                        nav = Nav::Go(Route::Garage);
                    } else if short.is_none() {
                        ui.request_focus("bar.go");
                    }
                }
            }
        }
        let track = self.track(ctx).cloned().unwrap_or(track);
        // An extension's length is its setting, which Options may have changed meanwhile.
        if let (Some(l), false) = (ext::extension_length(&ctx.data.settings.extensions, self.extension()), ui.editing_text("races.laps").is_some()) {
            self.laps = l.to_string();
        }
        // The length, the mode and the weather on one row. A mode without a length to choose (Time Attack runs its
        // laps until End Race) greys the box too.
        let no_length = self.extension().is_some_and(|e| e.length.is_none());
        let off = self.is_free_roam(&track) || self.game_mode == "flyby" || no_length || (self.game_mode == "default" && Self::on_drag_strip(&track));
        let label = |ui: &mut Ui, rect: [f32; 4], text: &str, muted: bool| {
            if art {
                let [x, y, w, h] = rect;
                for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    ui.text_in(FontKind::Button, [x + dx, y + dy, w, h], text, [0, 0, 0, 255], Align::Right);
                }
            }
            if art {
                ui.text_in_shadowed(FontKind::Button, rect, text, colors::WHITE, Align::Right, SOFT_SHADOW);
            } else {
                // As Driver Check-in's labels (`stage_label`).
                ui.text_in(FontKind::Label, rect, &text.to_uppercase(), if muted { colors::MUTED } else { colors::GOLD }, Align::Left);
            }
        };
        label(ui, length_label, &ctx.tr(ext::length_label(&track.race_type, &self.game_mode)), off);
        if off && art {
            ui.fill(length_r, [0, 0, 0, 255]);
            ui.field_border(length_r, colors::WHITE);
            ui.text_in(FontKind::Body, length_r, &self.laps, colors::WHITE, Align::Centre);
        } else if off {
            ui.fill(length_r, [0x0d, 0x10, 0x13, 160]);
            ui.text_in(control_font, length_r, &self.laps, colors::MUTED, Align::Centre);
        } else {
            // The box and, at its right, the up and down arrows (user 2026-12-06).
            let box_r = [length_r[0], length_r[1], length_r[2] - 13.0, length_r[3]];
            let spin_r = [length_r[0] + length_r[2] - 13.0, length_r[1], 13.0, length_r[3]];
            let typed = if art {
                ui.text_field("races.laps", box_r, &mut self.laps, 2)
            } else {
                ui.text_field_styled("races.laps", box_r, &mut self.laps, 2, control_font, [0x0d, 0x10, 0x13, 230], [0x2a, 0x32, 0x3a, 255], 12.0)
            };
            if typed {
                self.laps.retain(|c| c.is_ascii_digit());
                self.edit_length(ctx);
            }
            let step = ui.spin_buttons(spin_r);
            if art {
                // Share one inset border across the number and both arrows.
                ui.fill([spin_r[0] - 2.0, spin_r[1], 2.0, spin_r[3]], [0, 0, 0, 255]);
                ui.field_border(length_r, colors::WHITE);
            }
            if step != 0 && ui.editing_text("races.laps").is_none() {
                let now = self.laps.trim().parse::<i32>().ok().filter(|&v| v >= 1).unwrap_or_else(|| self.length_for(ctx, &track) as i32);
                self.laps = (now + step).clamp(1, 99).to_string();
                self.edit_length(ctx);
            }
        }
        label(ui, mode_label, &ctx.tr("Mode"), false);
        let list = modes(ctx);
        let names: Vec<String> = list.iter().map(|m| ctx.tr(&m.1)).collect();
        let mut mi = list.iter().position(|m| m.0 == self.game_mode).unwrap_or(0);
        // Beside Mode while an extension with settings of its own is chosen: its page of Options, Extensions.
        // `.race-mode-options`: 22 px high, 3 px right of the list, centred on it; on the modern stage as tall as the
        // list, which makes room for it.
        if let Some(e) = self.extension().filter(|e| ext::options_of(e).next().is_some()) {
            let label = ctx.tr("Settings");
            let w = ui.text_width(FontKind::Body, &label) + 16.0;
            let br = if art {
                [mode_r[0] + mode_r[2] + 3.0, mode_r[1] + (mode_r[3] - 22.0) / 2.0, w, 22.0]
            } else {
                mode_r[2] -= w + 4.0;
                [mode_r[0] + mode_r[2] + 4.0, mode_r[1], w, mode_r[3]]
            };
            if ui.button("races.modeOptions", br, &label, ButtonStyle::Normal, true) {
                ctx.actions.push(crate::bitmap::context::MenuAction::OpenExtensionOptions(e.id.to_string()));
            }
        }
        if ui.select_in("races.mode", mode_r, &names, &mut mi, true, None, control_font) {
            let next = list[mi].0.clone();
            self.choose_mode(ctx, next);
        }
        // RACES.BMP paints "Weather" beside its box (the retail art's own label): only the modern stage writes it.
        if !art {
            label(ui, weather_label, &ctx.tr("Time & Weather"), false);
        }
        let mask = track.weather_mask;
        // An extension that plays in one weather locks the box on it (Hockey's Snow).
        let fixed = self.extension().and_then(|e| e.weather);
        let allowed = fixed.map_or_else(|| allowed_weathers(mask), |w| vec![w as _]);
        let chosen = match ctx.data.settings.weather {
            WeatherChoice::Random => 0,
            WeatherChoice::Fixed(w) => resolve_weather(w as i32, mask),
        };
        let mut allowed = allowed;
        let random = allowed.len() > 1;
        // A weather at a time of day of its own, once chosen, and "Custom...", the dialog that chooses one.
        if fixed.is_none() && chosen >= FIRST_PAIR {
            allowed.push(chosen);
        }
        let mut labels: Vec<String> = allowed.iter().map(|&w| weather_name_in(w, &|s| ctx.tr(s))).collect();
        if fixed.is_none() {
            labels.push(ctx.tr("Custom..."));
        }
        let offset = usize::from(random);
        if offset != 0 {
            labels.insert(0, format!("<{}>", ctx.tr("Random")));
        }
        let mut wi = match ctx.data.settings.weather {
            WeatherChoice::Random => 0,
            WeatherChoice::Fixed(_) => offset + allowed.iter().position(|&a| a == chosen).unwrap_or(0),
        };
        if let Some(w) = fixed {
            wi = allowed.iter().position(|&a| a as u32 == w).unwrap_or(0);
        }
        let sunrise = fixed.is_none() && chosen < 6 && matches!(ctx.data.settings.weather, WeatherChoice::Fixed(_))
            && ctx.data.settings.time_of_day.for_track(mask) == omc_rules::weather::TimeOfDay::Sunrise;
        if sunrise {
            // Keep the ordinary daytime entry selectable alongside the custom one.
            let label = format!("{}, {}", labels[wi], ctx.tr("Sunrise"));
            wi = offset + allowed.len();
            labels.insert(wi, label);
            allowed.push(chosen);
        }
        if ui.select_in("races.weather", weather_r, &labels, &mut wi, fixed.is_none(), None, control_font) {
            if wi >= offset + allowed.len() {
                self.custom = Some((plain_weather(chosen), if sunrise { 4 } else { time_of(chosen) }));
            } else {
                if !sunrise || wi + 1 != offset + allowed.len() {
                    ctx.data.settings.time_of_day = Default::default();
                }
                ctx.data.settings.weather = if wi < offset { WeatherChoice::Random } else { WeatherChoice::Fixed(allowed[wi - offset] as u32) };
                ctx.data.dirty.settings = true;
                self.remember(ctx);
            }
        }
        // The picture the SIT names, or the track's name in its place.
        // A 4x4 Evolution track's is `ART\<its SIT>.TIF` in its game's archives (OMC only, user 2026-12-14).
        let picture = track_preview_bmp(Some(&track)).and_then(|s| ctx.art.track_picture(s)).or_else(|| {
            let game = track.game.as_str();
            if !matches!(game, "EVO1" | "EVO2") {
                return None;
            }
            let stem = track.path.rsplit(['\\', '/']).next()?.split('.').next()?.to_string();
            ctx.art.evo_track_picture(game, &stem)
        });
        // An MTM1 track's zoom map (MTM1_MONSTER_EXE_ANALYSIS.md 2.10): Zoom is there when the map the SIT names is.
        let zoom_map = track.map_bmp.clone().filter(|m| track.game == "MTM1" && ctx.art.ui_image(m).is_some());
        // `.race-preview-foot`: 4 px in from the picture's bottom right, Zoom. `.race-zoom`: bold, padding
        // 1 px 8 px, a white edge at 0.6, black at 0.7, 3 px corners.
        let lh = ui.line_height(FontKind::Bold);
        let foot_bottom = preview_r[1] + preview_r[3] - 4.0;
        let zoom_label = ctx.tr("Zoom");
        let zoom_r = zoom_map.as_ref().map(|_| {
            let w = ui.text_width(FontKind::Bold, &zoom_label) + 16.0 + 2.0;
            [preview_r[0] + preview_r[2] - 4.0 - w, foot_bottom - (lh + 4.0), w, lh + 4.0]
        });
        // Zoom takes its clicks before the picture round it, whose own open the track's details.
        if let (Some(map), Some(zr)) = (&zoom_map, zoom_r) {
            if ui.button("races.zoom", zr, "", ButtonStyle::Hotspot, true) {
                let text = track.description_txt.as_ref().and_then(|n| ctx.art.text_file(&format!("WORLD\\{}", n.to_uppercase()))).map(|t| zoom_text(&t));
                self.zoom = Some((map.clone(), text));
            }
        }
        // A little larger than the picture, which is drawn over it, so the focus shows round it.
        if ui.button("races.details", [preview_r[0] - 1.0, preview_r[1] - 1.0, preview_r[2] + 2.0, preview_r[3] + 2.0], "", ButtonStyle::Hotspot, true) {
            self.details = true;
        }
        match &picture {
            // It fills the opening, as in the game: the modern one has the games' own shape, 257 by 210.
            Some(img) => ui.picture(img, preview_r),
            None => {
                // `.track-info`: #10183a to #050812, the name in the middle, 22 px bold #ffd84a with the info shadow.
                ui.round_box(preview_r, 0.0, 0.0, [0x10, 0x18, 0x3a, 255], [0x05, 0x08, 0x12, 255], [0; 4], None);
                let font = FontKind::PxBold(22);
                let lines = ui.wrap(font, &track.name, preview_r[2] - 28.0);
                let lh = ui.line_height(font);
                let top = preview_r[1] + (preview_r[3] - lh * lines.len() as f32) / 2.0;
                for (i, line) in lines.iter().enumerate() {
                    ui.text_in_shadowed(font, [preview_r[0] + 12.0, top + i as f32 * lh, preview_r[2] - 24.0, lh], line, [0xff, 0xd8, 0x4a, 255], Align::Centre, INFO_SHADOW);
                }
            }
        }
        let locale = track.locale.trim();
        if art {
            if !locale.is_empty() {
                let side = [607.0, preview_r[1], 21.0, preview_r[3]];
                ui.round_box(side, 3.0, 0.0, [0, 0, 0, 191], [0, 0, 0, 191], [0; 4], None);
                ui.vertical_label(FontKind::PxBold(13), [side[0], side[1] + 4.0, side[2], side[3] - 8.0], locale, colors::WHITE);
            }
        } else {
            // The track's essentials in the picture's bottom left corner, as the garage's plate has the truck's.
            let facts = [("Type", track_type_line(&track, &|s| ctx.tr(s))), ("Pod", short_pod_path(&track.pod)), ("Location", locale.to_string())];
            let lines: Vec<String> = facts.iter().filter(|(_, v)| !v.is_empty()).map(|(l, v)| format!("{}: {v}", ctx.tr(l))).collect();
            let font = FontKind::Px(12);
            let room = preview_r[2] - 8.0 - zoom_r.map_or(0.0, |z| z[2] + 6.0);
            let w = (lines.iter().map(|t| ui.text_width(font, t)).fold(0.0f32, f32::max) + 20.0).min(room);
            let h = 16.0 * lines.len() as f32;
            let plate = [preview_r[0] + 4.0, preview_r[1] + preview_r[3] - 4.0 - h, w, h];
            ui.round_box(plate, 3.0, 0.0, [0, 0, 0, 150], [0, 0, 0, 150], [0; 4], None);
            for (i, line) in lines.iter().enumerate() {
                ui.text_in_shadowed(font, [plate[0] + 6.0, plate[1] + i as f32 * 16.0, plate[2] - 10.0, 16.0], line, colors::WHITE, Align::Left, SOFT_SHADOW);
            }
        }
        // `.track-details-mark`: an "i" in a ring, gold while the pointer is over the picture.
        let mark = [preview_r[0] + preview_r[2] - 24.0, preview_r[1] + 6.0, 18.0, 18.0];
        let ink = if ui.hovered(preview_r) { colors::GOLD } else { colors::WHITE };
        ui.round_box(mark, 9.0, 1.0, [0, 0, 0, 150], [0, 0, 0, 150], ink, None);
        ui.text_in(FontKind::PxBold(12), mark, "i", ink, Align::Centre);
        if let Some(zr) = zoom_r {
            ui.round_box(zr, 3.0, 1.0, [0, 0, 0, 179], [0, 0, 0, 179], [255, 255, 255, 153], None);
            ui.text_in_shadowed(FontKind::Bold, zr, &zoom_label, colors::WHITE, Align::Centre, SOFT_SHADOW);
        }
        // Computer Opponents: on the art its own painted button.
        let solo = self.is_free_roam(&track) || self.game_mode == "flyby" || ext::solo_extension(self.extension());
        let style = if art { ButtonStyle::Hotspot } else { ButtonStyle::Opponents };
        let opponents_label = if art { String::new() } else { ctx.tr("Computer Opponents") };
        let sheet = if art { ctx.art.ui_image("OPPBTN") } else { None };
        if ui.button_art("races.opponents", opp_r, &opponents_label, style, !solo, crate::bitmap::ui::PRESS_SOUND, sheet.as_ref()) {
            let full = if Self::on_drag_strip(&track) { 2 } else { (ctx.field_size)(&ctx.data.settings, ctx.player_truck().as_deref(), Some(&track)) };
            let initial = self.opponents_now(ctx, &track);
            // A team mode (Hockey, Soccer, Race & Rumble) also picks each truck's team, and its role where the mode has
            // roles; not on a drag strip.
            let picker = if Self::on_drag_strip(&track) { None } else { ext::team_picker_for(&ctx.data.settings.extensions, &self.game_mode) };
            let team = picker.map(|p| (self.game_mode.clone(), p, ext::stored_team_picks(&ctx.data.settings.team_picks, &self.game_mode)));
            self.dialog = Some(Opponents::new(initial, self.spectator, full, ctx.player_truck().unwrap_or_default()).with_team(team).on_track(track.key(), &track.race_type));
        }
        // The drag weekend on a drag strip (a new one or the one in progress, `showWeekend`), and the tournaments, in
        // the top corner.
        let weekend = ctx.tr(if ctx.data.drag_weekend.is_some() { "Resume drag weekend" } else { "Drag weekend" });
        let tourney = ctx.tr(if ctx.data.tournament.is_some() { "Resume tournament" } else { "Tournament" });
        // Left of Tournament, however long a language words both.
        let tourney_right = crate::bitmap::stage::corner_right(ui, ctx);
        let weekend_right = 236f32.max(tourney_right + ui.utility_rect(tourney_right, &tourney)[2] + 8.0);
        if (Self::on_drag_strip(&track) || ctx.data.drag_weekend.is_some())
            && ui.button_sound("races.weekend", ui.utility_rect(weekend_right, &weekend), &weekend, ButtonStyle::Utility, true, "STARTOFF")
        {
            if ctx.data.drag_weekend.is_some() {
                nav = Nav::Go(Route::DragEvent);
            } else {
                self.field = Some(DragField::new(ctx));
            }
        }
        if ui.button_sound("races.tourney", ui.utility_rect(tourney_right, &tourney), &tourney, ButtonStyle::Utility, true, "STARTOFF") {
            self.remember(ctx);
            nav = Nav::Go(Route::Tournament);
        }
        // race-select.js's own Race (or Fly-by) button goes only into the page layout `frame` never asks for (its `ui.classic`
        // is always true): on both stages the bar's GO is the way on.
        ui.blocked = false;
        if let Some(f) = self.field.as_mut() {
            match f.ui(ui, ctx) {
                Some(FieldClosed::Start(size, roster)) => {
                    self.field = None;
                    self.remember(ctx);
                    match drag_field::begin(ctx, &track, size, roster) {
                        Ok(()) => return Nav::Go(Route::DragEvent),
                        Err(e) => ctx.actions.push(crate::bitmap::context::MenuAction::Alert(e)),
                    }
                }
                Some(FieldClosed::Cancelled) => self.field = None,
                None => {}
            }
            return Nav::Stay;
        }
        if let Some(mut pair) = self.custom {
            match weather_dialog(ui, ctx, mask, &mut pair) {
                Some(true) => {
                    self.custom = None;
                    ctx.data.settings.time_of_day = if pair.1 == 4 { omc_rules::weather::TimeOfDay::Sunrise } else { Default::default() };
                    ctx.data.settings.weather = WeatherChoice::Fixed(if pair.1 == 4 { pair.0 } else { weather_code(pair.0, pair.1) } as u32);
                    ctx.data.dirty.settings = true;
                    self.remember(ctx);
                }
                Some(false) => self.custom = None,
                None => self.custom = Some(pair),
            }
            return Nav::Stay;
        }
        if self.details {
            self.details = !details_dialog(ui, ctx, &track);
            return Nav::Stay;
        }
        if let Some((map, text)) = self.zoom.clone() {
            if zoom_dialog(ui, ctx, &map, text.as_deref()) {
                self.zoom = None;
            }
            return Nav::Stay;
        }
        if let Some(d) = self.dialog.as_mut() {
            match d.ui(ui, ctx) {
                Some(Closed::Done(files, spectator)) => {
                    if Self::on_drag_strip(&track) {
                        self.drag_opponents = Some(files);
                    } else {
                        self.selected_opponents = files;
                    }
                    self.spectator = spectator;
                    self.dialog = None;
                    self.remember(ctx);
                }
                Some(Closed::Cancelled) => self.dialog = None,
                None => {}
            }
            return Nav::Stay;
        }
        nav
    }
}

/// A track's description as `trackText` reads it: a DOS text, ended by a Ctrl+Z, its line ends made one.
fn zoom_text(t: &str) -> String {
    let t = t.split('\u{1a}').next().unwrap_or("");
    t.replace("\r\n", "\n").replace('\r', "\n").trim().to_string()
}

/// "Custom..." of the weather list (ui/weather-dialog.js): the weather and the time of day chosen apart, as Community
/// Patch 4 beta 0.56 has them, of those the track allows. True for OK, false for Cancel.
fn weather_dialog(ui: &mut Ui, ctx: &mut MenuContext, mask: Option<u32>, pair: &mut (i32, i32)) -> Option<bool> {
    ui.fill([0.0, 0.0, 640.0, 480.0], [0, 0, 0, 150]);
    let r = [170.0, 160.0, 300.0, 150.0];
    ui.fill(r, [0x17, 0x1c, 0x21, 250]);
    ui.frame_rect(r, [0x2a, 0x32, 0x3a, 255]);
    ui.text(FontKind::DialogTitle, r[0] + 14.0, r[1] + 8.0, &ctx.tr("Time & Weather"), colors::WHITE);
    let (skies, mut times) = allowed_pairs(mask);
    if times.contains(&0) && times.contains(&1) { times.insert(1, 4); }
    let mut time_names = TIME_NAMES.to_vec();
    time_names.push("Sunrise");
    let row = |ui: &mut Ui, y: f32, key: &str, name: &str, values: &[i32], names: &[&str], value: &mut i32| {
        ui.text(FontKind::Body, r[0] + 14.0, y + 4.0, &ctx.tr(name), colors::TEXT);
        let labels: Vec<String> = values.iter().map(|&v| ctx.tr(names[v as usize])).collect();
        let mut i = values.iter().position(|v| v == value).unwrap_or(0);
        *value = values[i];
        if ui.select(key, [r[0] + 126.0, y, 160.0, 22.0], &labels, &mut i, true) {
            *value = values[i];
        }
    };
    row(ui, r[1] + 44.0, "races.customTime", "Time of day", &times, &time_names, &mut pair.1);
    row(ui, r[1] + 74.0, "races.customWeather", "Weather", &skies, &WEATHER_NAMES, &mut pair.0);
    let by = r[1] + r[3] - 34.0;
    if ui.button("races.customCancel", [r[0] + r[2] - 214.0, by, 96.0, 24.0], &ctx.tr("Cancel"), ButtonStyle::Normal, true) || ui.back {
        ui.back = false;
        return Some(false);
    }
    ui.button("races.customOk", [r[0] + r[2] - 110.0, by, 96.0, 24.0], &ctx.tr("OK"), ButtonStyle::Primary, true).then_some(true)
}

/// `openTrackDetails`: what the track's SIT (or level) says of it, then what its `.TXV` declares, in a list that scrolls.
/// True when it closes (Close; Escape is the screen's `back`).
fn details_dialog(ui: &mut Ui, ctx: &mut MenuContext, track: &CatalogTrack) -> bool {
    ui.fill([0.0, 0.0, 640.0, 480.0], [0, 0, 0, 150]);
    let r = [90.0, 24.0, 460.0, 432.0];
    ui.fill(r, [0x17, 0x1c, 0x21, 250]);
    ui.frame_rect(r, [0x2a, 0x32, 0x3a, 255]);
    let title = ui.ellipsize(FontKind::PxBold(20), &track.name, r[2] - 32.0);
    ui.text(FontKind::PxBold(20), r[0] + 16.0, r[1] + 10.0, &title, colors::GOLD);
    let units = serde_json::to_value(ctx.data.settings.units).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "mph".into());
    let t = |s: &str| ctx.tr(s);
    let mut facts: Vec<(String, String)> = track_info_rows(track, &track_type_text(track, &t), &units, &t).into_iter().map(|(l, v)| (t(l), v)).collect();
    let declared = txv_rows(track, &t);
    if !declared.is_empty() {
        facts.push(Default::default());
        facts.push((t("Track version file (.TXV)"), String::new()));
        facts.extend(declared);
    }
    // A value longer than its column goes on under itself.
    let (font, label_w) = (FontKind::Px(12), 160.0);
    let list_r = [r[0] + 12.0, r[1] + 42.0, r[2] - 24.0, r[3] - 84.0];
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (label, value) in facts {
        if value.is_empty() {
            rows.push(vec![label]);
            continue;
        }
        for (i, line) in ui.wrap(font, &value, list_r[2] - label_w - 20.0).into_iter().enumerate() {
            rows.push(vec![if i == 0 { label.clone() } else { String::new() }, line]);
        }
    }
    ui.list_in(font, "races.details.list", list_r, &rows, &[label_w], None, true);
    let close = ui.button("races.details.close", [r[0] + r[2] - 92.0, r[1] + r[3] - 34.0, 80.0, 24.0], &ctx.tr("Close"), ButtonStyle::Primary, true);
    if !ui.has_focus() {
        ui.request_focus("races.details.close");
    }
    close
}

/// `openZoomMap`: the track's map bitmap filling the stage with its description over it, in the rectangle the game
/// draws it in (344, 26 to 624, 440), and OK. True when it closes (OK; Escape is the screen's `back`).
fn zoom_dialog(ui: &mut Ui, ctx: &mut MenuContext, map: &str, text: Option<&str>) -> bool {
    ui.fill([0.0, 0.0, 640.0, 480.0], [0, 0, 0, 255]);
    if let Some(img) = ctx.art.ui_image(map) {
        ui.picture(&img, [0.0, 0.0, 640.0, 480.0]);
    }
    ui.frame_rect([0.0, 0.0, 640.0, 480.0], [0x6c, 0x7f, 0xb3, 255]);
    if let Some(t) = text {
        let r = [344.0, 26.0, 280.0, 414.0];
        let mut y = r[1];
        for line in t.split('\n') {
            if y >= r[1] + r[3] {
                break;
            }
            let h = if line.trim().is_empty() { ui.line_height(FontKind::Body) * 0.6 } else { ui.paragraph(FontKind::Body, [r[0], y, r[2], r[1] + r[3] - y], line, colors::WHITE) };
            y += h + ui.line_height(FontKind::Body) * 0.3;
        }
    }
    let ok = ui.button("races.zoom.ok", [640.0 * 0.98 - 77.0, 480.0 * 0.975 - 24.0, 77.0, 24.0], &ctx.tr("OK"), ButtonStyle::Primary, true);
    if !ui.has_focus() {
        ui.request_focus("races.zoom.ok");
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::net::NetView;
    use crate::bitmap::screens::make;
    use crate::bitmap::screens::net_kit::test_support::Harness;
    use omc_rules::hall_of_fame::HallEntry;

    #[test]
    fn accepting_a_track_focuses_go_until_the_next_press() {
        use crate::bitmap::{nav::NavPress, ui::Key};
        let mut h = Harness::new();
        h.catalog.tracks.push(CatalogTrack {
            file: "a.sit".into(), name: "Track A".into(), race_type: "circuit".into(), default_laps: 3, ..Default::default()
        });
        let net = Default::default();
        let (mut menu, _) = h.with(&net, |ctx| Races::new(ctx));
        h.frame(&mut menu, &net, None, "", vec![]);
        h.state.focus = Some(crate::bitmap::ui::Id::of("races.tracks"));
        let accept = || vec![Key::Nav(NavPress::Accept)];
        assert!(matches!(h.frame(&mut menu, &net, None, "", accept()).0, Nav::Stay));
        assert!(matches!(h.frame(&mut menu, &net, None, "", vec![]).0, Nav::Stay));
        assert_eq!(h.state.focus, Some(crate::bitmap::ui::Id::of("bar.go")));
        assert!(matches!(h.frame(&mut menu, &net, None, "", accept()).0, Nav::Bar(BarAction::Go)));
    }

    #[test]
    fn switching_tracks_restores_the_edited_length_in_the_box_and_race() {
        let mut h = Harness::new();
        for file in ["a.sit", "b.sit"] {
            h.catalog.tracks.push(CatalogTrack { file: file.into(), race_type: "circuit".into(), default_laps: 3, ..Default::default() });
        }
        h.with(&Default::default(), |ctx| {
            let mut menu = Races::new(ctx);
            menu.choose_track(ctx, "a.sit");
            ctx.data.dirty.settings = false;
            menu.laps = "7".into();
            menu.edit_length(ctx);
            assert!(ctx.data.dirty.settings);
            menu.choose_track(ctx, "b.sit");
            assert_eq!(menu.laps, "3");
            assert!(!ctx.data.settings.track_lengths.contains_key("b.sit"));
            menu.choose_track(ctx, "a.sit");
            assert_eq!(menu.laps, "7");
            assert_eq!(ctx.race_config.as_ref().unwrap().laps, 7);
        });
    }

    #[test]
    fn a_tab_lists_its_game_alone_and_the_picture_opens_the_tracks_details() {
        let mut h = Harness::new();
        for (file, name, game) in [("a.sit", "Farm Road", "MTM2"), ("b.sit", "Castle Rock", "EVO2"), ("c.sit", "Winding Way", "MTM1")] {
            h.catalog.tracks.push(CatalogTrack { file: file.into(), name: name.into(), game: game.into(), race_type: "circuit".into(), default_laps: 3, ..Default::default() });
        }
        h.catalog.tracks[0].txv = vec![("formatVersion".into(), "6".into())];
        let net = crate::bitmap::net::NetView::default();
        let (mut menu, _) = h.with(&net, Races::new);
        let shown = |h: &Harness, text: &str| h.texts.iter().any(|t| t == text);
        h.frame(&mut menu, &net, None, "", Vec::new());
        assert_eq!(menu.tab, "MTM2");
        assert!(shown(&h, "EVO") && !shown(&h, "CPR"), "a tab for each game with a track");
        assert!(shown(&h, "Farm Road") && shown(&h, "Winding Way") && !shown(&h, "Castle Rock"), "{:?}", h.texts);
        menu.tab = "EVO";
        h.frame(&mut menu, &net, None, "", Vec::new());
        assert!(shown(&h, "Castle Rock") && !shown(&h, "Winding Way"));
        assert_eq!(menu.track, "a.sit", "the chosen track stays");
        menu.details = true;
        h.frame(&mut menu, &net, None, "", Vec::new());
        assert!(shown(&h, "Format version") && shown(&h, "Monster Truck Madness 2"), "{:?}", h.texts);
        h.with(&net, |ctx| assert!(menu.back(ctx) && !menu.details));
    }

    fn entry(track: &str, replay: Option<&str>) -> HallEntry {
        HallEntry {
            name: "Ann".into(),
            truck: "BIGFOOT.TRK".into(),
            track: track.into(),
            track_name: track.into(),
            mode: "circuit".into(),
            difficulty: 1,
            laps: 1,
            points: 0.0,
            time: 60.0,
            fastest_lap: 20.0,
            date: "2026-12-18".into(),
            replay: replay.map(String::from),
        }
    }

    fn tracks() -> Vec<CatalogTrack> {
        vec![
            CatalogTrack { file: "TPARK.SIT".into(), name: "Farm Road 29".into(), race_type: "circuit".into(), ..Default::default() },
            CatalogTrack { file: "OTHER.SIT".into(), name: "Other Track".into(), race_type: "circuit".into(), ..Default::default() },
        ]
    }

    // Modern stage geometry for the track list's first two rows: a marked row's trophy sits before its name, at
    // x 32..51, the first row at y 119..134.
    const ICON_ROW_0: [f32; 2] = [41.0, 126.0];
    const ICON_ROW_1: [f32; 2] = [41.0, 141.0];

    #[test]
    fn a_saved_hof_recording_shows_an_icon_that_opens_its_track_s_hall_board() {
        let mut h = Harness::new();
        h.catalog.tracks = tracks();
        h.data.set_extra("lastTrack", serde_json::Value::String("OTHER.SIT".into()));
        h.data.hall.entries.push(entry("TPARK.SIT", Some("abc-1")));
        h.data.hall_replays.insert("abc-1".into(), crate::bitmap::context::HallReplayInfo { weather: 0, physics: None, difficulty: None });
        let net = NetView::default();
        let (mut screen, _) = h.with(&net, |ctx| make(&Route::Races, ctx));
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        assert_eq!(h.race_config.as_ref().map(|c| c.track.as_str()), Some("OTHER.SIT"));
        // Clicking TPARK's icon opens the Hall of Fame on TPARK, without picking the row.
        let (nav, actions) = h.frame(screen.as_mut(), &net, Some(ICON_ROW_0), "", vec![]);
        assert!(actions.is_empty());
        assert_eq!(nav, Nav::Go(Route::Hall { track: Some("TPARK.SIT".into()), selected: None }));
        assert_eq!(h.race_config.as_ref().map(|c| c.track.as_str()), Some("OTHER.SIT"), "icon click does not select the row");
        // Clicking the row's text still picks the track as before.
        let (nav, _) = h.frame(screen.as_mut(), &net, Some([100.0, 165.0]), "", vec![]);
        assert_eq!(nav, Nav::Stay);
        // The other track has no recording: its icon area is an ordinary row click.
        let (nav, _) = h.frame(screen.as_mut(), &net, Some(ICON_ROW_1), "", vec![]);
        assert_eq!(nav, Nav::Stay);
    }

    #[test]
    fn a_hof_entry_whose_replay_file_is_missing_shows_no_icon() {
        let mut h = Harness::new();
        h.catalog.tracks = tracks();
        h.data.hall.entries.push(entry("TPARK.SIT", Some("abc-1")));
        let net = NetView::default();
        let (mut screen, _) = h.with(&net, |ctx| make(&Route::Races, ctx));
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        let (nav, _) = h.frame(screen.as_mut(), &net, Some(ICON_ROW_0), "", vec![]);
        assert_eq!(nav, Nav::Stay, "no replay file: the icon click is just picking the track");
        // Once the file is there, the same icon opens the Hall of Fame on the track.
        h.data.hall_replays.insert("abc-1".into(), crate::bitmap::context::HallReplayInfo { weather: 0, physics: None, difficulty: None });
        let (nav, _) = h.frame(screen.as_mut(), &net, Some(ICON_ROW_0), "", vec![]);
        assert_eq!(nav, Nav::Go(Route::Hall { track: Some("TPARK.SIT".into()), selected: None }));
    }
}
