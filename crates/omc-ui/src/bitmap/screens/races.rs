//! The Races screen, ported from OpenMTM2 `src/ui/screens/race-select.js`: one all-types track list with its filter,
//! the track's picture (or, without one, what its SIT says of it), the laps or minutes, the Mode list (the track's own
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
use omc_rules::catalog::CatalogTrack;
use omc_rules::extensions::{self as ext, Manifest};
use omc_rules::menu_data::{race_type_name, track_info_rows, track_preview_bmp, GAME_MODES};
use omc_rules::settings::WeatherChoice;
use omc_rules::weather::{allowed_weathers, resolve_weather, WEATHER_NAMES};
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
    /// A drag strip's one computer truck, kept apart from the list for the other tracks.
    drag_opponents: Option<Vec<String>>,
    dialog: Option<Opponents>,
    /// The Drag weekend dialog (`chooseField`).
    field: Option<DragField>,
    /// An MTM1 track's zoom map up (`openZoomMap`): its `UI\*.BMP` and its description.
    zoom: Option<(String, Option<String>)>,
    /// The track chosen before a track-locking extension took its own (`trackBeforeExtension`).
    track_before_extension: Option<String>,
}

/// The Mode list (`modes`): the core modes, then every extension available for the installed tracks; none in a CP4
/// room, whose protocol has no mode to send (CP4_INTEROP_QUESTIONS.md 1).
fn modes(ctx: &MenuContext) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = GAME_MODES.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect();
    if !ctx.net.game.as_ref().is_some_and(|g| g.cp4) {
        let tracks: Vec<CatalogTrack> = ctx.tracks_shown().into_iter().cloned().collect();
        out.extend(ext::available_extensions(&tracks).into_iter().map(|e| (e.id.to_string(), e.name.to_string())));
    }
    out
}

/// `typeLabel`: the SIT's own label, or the race type's name in the table in force.
fn type_label(ctx: &MenuContext, t: &CatalogTrack) -> String {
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
        let mut selected: Vec<String> = Vec::new();
        for f in &s.opponent_trucks {
            if valid(f) && !selected.contains(f) {
                selected.push(f.clone());
            }
        }
        selected.truncate(if spectator { 8 } else { 7 });
        let mut r = Races {
            track: String::new(),
            game_mode,
            laps: String::new(),
            filter: ctx.data.settings.track_filter.clone(),
            last_selection: None,
            spectator,
            selected_opponents: selected,
            drag_opponents: None,
            dialog: None,
            field: None,
            zoom: None,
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
        self.laps = self.length_for(ctx, &track).to_string();
        self.remember(ctx);
    }
}

impl Screen for Races {
    fn back(&mut self, _ctx: &mut MenuContext) -> bool {
        self.zoom.take().is_some() || self.dialog.take().is_some() || self.field.take().is_some()
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let Some(track) = self.track(ctx).cloned() else {
            let out = frame(ui, ctx, &FrameSpec { title: "Races", backdrop: Some("RACES"), current: Some(BarAction::Races), ..Default::default() });
            if let Some(a) = out.action {
                return Nav::Bar(a);
            }
            ui.panel([120.0, 180.0, 400.0, 60.0]);
            ui.text_in(FontKind::Body, [120.0, 180.0, 400.0, 60.0], &ctx.tr("The install has no tracks."), colors::ERROR, Align::Centre);
            return Nav::Stay;
        };
        let modal = self.dialog.is_some() || self.field.is_some() || self.zoom.is_some();
        ui.blocked = modal;
        let playable = self.playable(&track);
        // A mode that needs more trucks (two at least) waits for the opponents (`updateGoButton`).
        let picked = self.opponents_now(ctx, &track).len();
        let short = ext::entrants_shortfall(self.extension(), picked, self.spectator);
        // "SELECT TRACK" over the line with the track picked, as Driver Check-in's "SELECT TRUCK" (modern stage; OMC, user
        // 2026-12-14).
        let labels = [("Select Track", [42.0, 66.0, 274.0, 18.0])];
        let out =
            frame(ui, ctx, &FrameSpec { title: "Races", backdrop: Some("RACES"), current: Some(BarAction::Races), go_enabled: playable && short.is_none(), labels: &labels, ..Default::default() });
        let art = out.art;
        let mut nav = out.action.map(Nav::Bar).unwrap_or(Nav::Stay);
        let r = |classic: [f32; 4], modern: [f32; 4]| if art { classic } else { modern };
        let list_r = r([42.0, 141.0, 274.0, 189.0], [42.0, 122.0, 274.0, 208.0]);
        let mode_label = r([237.0, 349.0, 58.0, 24.0], [150.0, 350.0, 70.0, 24.0]);
        let mode_r = r([300.0, 350.0, 109.0, 26.0], [222.0, 350.0, 94.0, 24.0]);
        let preview_r = r([343.0, 123.0, 255.0, 208.0], [342.0, 124.0, 258.0, 210.0]);
        // The modern stage centres Computer Opponents over the picture (OMC, user 2026-12-14).
        let opp_r = r([343.0, 83.0, 129.0, 32.0], [preview_r[0] + (preview_r[2] - 200.0) / 2.0, 84.0, 200.0, 32.0]);
        let length_label = [48.0, 350.0, 58.0, 24.0];
        let length_r = r([107.0, 350.0, 35.0, 20.0], [106.0, 350.0, 38.0, 24.0]);
        let weather_label = [427.0, 349.0, 58.0, 24.0];
        let weather_r = r([487.0, 350.0, 110.0, 26.0], [489.0, 349.0, 109.0, 24.0]);
        if !art {
            let selected_text = format!("{}: {} - {}", ctx.tr("Selected"), track.name, type_label(ctx, &track));
            ui.text_in_shadowed(FontKind::Bold, [42.0, 88.0, 296.0, 24.0], &selected_text, colors::WHITE, Align::Left, SOFT_SHADOW);
        }
        let type_caption = ctx.tr("Type");
        let type_w = (ui.text_width(FontKind::Body, &type_caption) + 26.0).max(52.0);
        let filter_r = if art { [42.0, 98.0, 152.0, 22.0] } else { [list_r[0], list_r[1], list_r[2] - type_w, 22.0] };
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
        // A party mode is a filter too: only the tracks it can be played on are listed; a locked one alone.
        let extension = self.extension();
        let locked = extension.is_some_and(|e| e.track_locked);
        let playable_here: Vec<CatalogTrack> = ctx.tracks_shown().into_iter().filter(|t| if locked { t.key() == track.key() } else { extension.is_none_or(|e| (e.accepts_track)(t)) }).cloned().collect();
        let mut types: Vec<String> = Vec::new();
        for t in &playable_here {
            let l = type_label(ctx, t);
            if !types.contains(&l) {
                types.push(l);
            }
        }
        let type_visible = !art || ctx.data.settings.track_type_open;
        let mut ti = 0;
        if type_visible {
            let mut options = vec![ctx.tr("All")];
            options.extend(types.iter().cloned());
            ti = ctx.data.settings.track_type.as_ref().and_then(|f| types.iter().position(|t| t == f)).map_or(0, |i| i + 1);
            let type_r = if art { [194.0, 98.0, 122.0, 22.0] } else { [list_r[0] + list_r[2] - type_w, list_r[1], type_w, 22.0] };
            let caption = (!art).then_some((type_caption.as_str(), ti != 0));
            if ui.select_captioned("races.type", type_r, &options, &mut ti, true, caption) {
                ctx.data.settings.track_type = (ti > 0).then(|| types[ti - 1].clone());
                ctx.data.dirty.settings = true;
            }
        }
        let tracks: Vec<CatalogTrack> = playable_here
            .into_iter()
            .filter(|t| ti == 0 || type_label(ctx, t) == types[ti - 1])
            .filter(|t| {
                let text = format!("{} {} {}", t.name, type_label(ctx, t), t.file).to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect();
        let mut rows_r = list_r;
        if !art {
            rows_r[1] += 36.0;
            rows_r[3] -= 36.0;
            ui.panel([list_r[0], list_r[1] + 22.0, list_r[2], list_r[3] - 22.0]);
            // The `<thead>` the modern stage adds: `.race-track-table th`, centred over the 56% and 44% columns.
            let name_w = (list_r[2] * 0.56).round();
            ui.text_in(FontKind::TableHead, [list_r[0], list_r[1] + 22.0, name_w, 14.0], &ctx.tr("Track Name").to_uppercase(), colors::GOLD, Align::Centre);
            ui.text_in(FontKind::TableHead, [list_r[0] + name_w, list_r[1] + 22.0, list_r[2] - name_w, 14.0], &ctx.tr("Track Type").to_uppercase(), colors::GOLD, Align::Centre);
        }
        let rows: Vec<Vec<String>> = tracks.iter().map(|t| vec![t.name.clone(), type_label(ctx, t)]).collect();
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
            ui.list_rows(FontKind::Px(12), "races.tracks", rows_r, &rows, &[114.0], at, true, reveal, Some(&mut icon))
        } else {
            ui.list_rows(FontKind::Px(10), "races.tracks", rows_r, &rows, &[(list_r[2] * 0.56).round() - 3.0], at, true, reveal, None)
        };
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
                    } else {
                        nav = Nav::Go(Route::Garage);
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
            ui.text_in_shadowed(if art { FontKind::Button } else { FontKind::Bold }, rect, text,
                if muted && !art { colors::MUTED } else { colors::WHITE }, Align::Right, SOFT_SHADOW);
        };
        label(ui, length_label, &ctx.tr(ext::length_label(&track.race_type, &self.game_mode)), off);
        if off && art {
            ui.fill(length_r, [0, 0, 0, 255]);
            ui.field_border(length_r, colors::WHITE);
            ui.text_in(FontKind::Body, length_r, &self.laps, colors::WHITE, Align::Centre);
        } else if off {
            ui.fill(length_r, [0x0d, 0x10, 0x13, 160]);
            ui.text_in(FontKind::Body, length_r, &self.laps, colors::MUTED, Align::Centre);
        } else {
            // The box and, at its right, the up and down arrows (user 2026-12-06).
            let box_r = [length_r[0], length_r[1], length_r[2] - 13.0, length_r[3]];
            let spin_r = [length_r[0] + length_r[2] - 13.0, length_r[1], 13.0, length_r[3]];
            if ui.text_field("races.laps", box_r, &mut self.laps, 2) {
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
        if ui.select("races.mode", mode_r, &names, &mut mi, true) {
            let next = list[mi].0.clone();
            self.choose_mode(ctx, next);
        }
        // Beside Mode while an extension with settings is chosen: its settings (Options, Extensions, that one alone).
        // `.race-mode-options`: 22 px high, 3 px right of the list, centred on it.
        if let Some(e) = self.extension().filter(|e| !e.settings().settings.is_empty()) {
            let label = ctx.tr("Settings");
            let w = ui.text_width(FontKind::Body, &label) + 16.0;
            let br = [mode_r[0] + mode_r[2] + 3.0, mode_r[1] + (mode_r[3] - 22.0) / 2.0, w, 22.0];
            if ui.button("races.modeOptions", br, &label, ButtonStyle::Normal, true) {
                ctx.actions.push(crate::bitmap::context::MenuAction::OpenExtensionOptions(e.id.to_string()));
            }
        }
        // RACES.BMP paints "Weather" beside its box (the retail art's own label): only the modern stage writes it.
        if !art {
            ui.text_in_shadowed(FontKind::Bold, weather_label, &ctx.tr("Weather"), colors::WHITE, Align::Right, SOFT_SHADOW);
        }
        let mask = track.weather_mask;
        // An extension that plays in one weather locks the box on it (Hockey's Snow).
        let fixed = self.extension().and_then(|e| e.weather);
        let allowed = fixed.map_or_else(|| allowed_weathers(mask), |w| vec![w as _]);
        let mut labels: Vec<String> = allowed.iter().map(|&w| ctx.tr(WEATHER_NAMES[w as usize])).collect();
        let offset = usize::from(allowed.len() > 1);
        if offset != 0 {
            labels.insert(0, format!("<{}>", ctx.tr("Random")));
        }
        let mut wi = match ctx.data.settings.weather {
            WeatherChoice::Random => 0,
            WeatherChoice::Fixed(w) => {
                let chosen = resolve_weather(w as i32, mask);
                offset + allowed.iter().position(|&a| a == chosen).unwrap_or(0)
            }
        };
        if let Some(w) = fixed {
            wi = allowed.iter().position(|&a| a as u32 == w).unwrap_or(0);
        }
        if ui.select("races.weather", weather_r, &labels, &mut wi, fixed.is_none()) {
            ctx.data.settings.weather = if wi < offset { WeatherChoice::Random } else { WeatherChoice::Fixed(allowed[wi - offset] as u32) };
            ctx.data.dirty.settings = true;
            self.remember(ctx);
        }
        // The picture the SIT names, or its facts.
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
        // `.race-preview-foot`: 4 px in from the picture's bottom right, Zoom last, 6 px between. `.race-zoom`: bold,
        // padding 1 px 8 px, a white edge at 0.6, black at 0.7, 3 px corners. `.race-locale`: bold, padding 1 px 6 px,
        // black at 0.55, 3 px corners, the soft shadow.
        let lh = ui.line_height(FontKind::Bold);
        let foot_bottom = preview_r[1] + preview_r[3] - 4.0;
        let zoom_label = ctx.tr("Zoom");
        let zoom_r = zoom_map.as_ref().map(|_| {
            let w = ui.text_width(FontKind::Bold, &zoom_label) + 16.0 + 2.0;
            [preview_r[0] + preview_r[2] - 4.0 - w, foot_bottom - (lh + 4.0), w, lh + 4.0]
        });
        match &picture {
            Some(img) => {
                ui.picture(img, preview_r);
                let locale = track.locale.trim();
                if art && !locale.is_empty() {
                    let side = [607.0, preview_r[1], 21.0, preview_r[3]];
                    ui.round_box(side, 3.0, 0.0, [0, 0, 0, 191], [0, 0, 0, 191], [0; 4], None);
                    ui.vertical_label(FontKind::PxBold(13), [side[0], side[1] + 4.0, side[2], side[3] - 8.0], locale, colors::WHITE);
                } else if !locale.is_empty() {
                    let right = zoom_r.map(|z| z[0] - 6.0).unwrap_or(preview_r[0] + preview_r[2] - 4.0);
                    let w = (ui.text_width(FontKind::Bold, locale) + 12.0).min(right - preview_r[0] - 4.0);
                    let h = lh + 2.0;
                    let mid = zoom_r.map(|z| z[1] + z[3] / 2.0).unwrap_or(foot_bottom - h / 2.0);
                    let lr = [right - w, (mid - h / 2.0).round(), w, h];
                    ui.round_box(lr, 3.0, 0.0, [0, 0, 0, 140], [0, 0, 0, 140], [0; 4], None);
                    ui.text_in_shadowed(FontKind::Bold, [lr[0] + 4.0, lr[1], lr[2] - 8.0, lr[3]], locale, colors::WHITE, Align::Centre, SOFT_SHADOW);
                }
            }
            None => {
                // `.track-info`: #10183a to #050812, padding 6 px 8 px, 11 px on 1.25 lines with the info shadow; the name
                // 14 px bold #ffd84a with 5 px under it; the facts as a grid, the labels #9fb2ff in a column as wide as
                // the widest, 8 px before the values.
                ui.round_box(preview_r, 0.0, 0.0, [0x10, 0x18, 0x3a, 255], [0x05, 0x08, 0x12, 255], [0; 4], None);
                let name_h = ui.line_height(FontKind::PxBold(14));
                ui.text_in_shadowed(FontKind::PxBold(14), [preview_r[0] + 6.0, preview_r[1] + 6.0, preview_r[2] - 12.0, name_h], &track.name, [0xff, 0xd8, 0x4a, 255], Align::Left, INFO_SHADOW);
                let units = serde_json::to_value(ctx.data.settings.units).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "mph".into());
                let rows: Vec<(String, String)> = track_info_rows(&track, &type_label(ctx, &track), &units, &|s| ctx.tr(s)).into_iter().map(|(l, v)| (ctx.tr(l), v)).collect();
                let row_h = 11.0 * 1.25 + 1.0;
                let label_w = rows.iter().map(|(l, _)| ui.text_width(FontKind::Small, l)).fold(0.0f32, f32::max);
                let small_h = ui.line_height(FontKind::Small);
                for (i, (label, value)) in rows.iter().enumerate() {
                    let y = preview_r[1] + 6.0 + name_h + 5.0 + i as f32 * row_h;
                    if y + row_h > preview_r[1] + preview_r[3] - 22.0 {
                        break;
                    }
                    let ty = (y + (row_h - 1.0 - small_h) / 2.0).round();
                    let x = preview_r[0] + 8.0;
                    ui.text_shadowed(FontKind::Small, x, ty, label, [0x9f, 0xb2, 0xff, 255], INFO_SHADOW);
                    let room = preview_r[0] + preview_r[2] - 8.0 - (x + label_w + 8.0);
                    let value = ui.ellipsize(FontKind::Small, value, room);
                    ui.text_shadowed(FontKind::Small, x + label_w + 8.0, ty, &value, colors::WHITE, INFO_SHADOW);
                }
            }
        }
        if let (Some(map), Some(zr)) = (&zoom_map, zoom_r) {
            if ui.button("races.zoom", zr, "", ButtonStyle::Hotspot, true) {
                let text = track.description_txt.as_ref().and_then(|n| ctx.art.text_file(&format!("WORLD\\{}", n.to_uppercase()))).map(|t| zoom_text(&t));
                self.zoom = Some((map.clone(), text));
            }
            ui.round_box(zr, 3.0, 1.0, [0, 0, 0, 179], [0, 0, 0, 179], [255, 255, 255, 153], None);
            ui.text_in_shadowed(FontKind::Bold, zr, &zoom_label, colors::WHITE, Align::Centre, SOFT_SHADOW);
        }
        // Computer Opponents: on the art its own painted button.
        let solo = self.is_free_roam(&track) || self.game_mode == "flyby" || ext::solo_extension(self.extension());
        let style = if art { ButtonStyle::Hotspot } else { ButtonStyle::Opponents };
        let opponents_label = if art { String::new() } else { ctx.tr("Computer Opponents") };
        let sheet = if art { ctx.art.ui_image("OPPBTN") } else { None };
        if ui.button_art("races.opponents", opp_r, &opponents_label, style, !solo, crate::bitmap::ui::PRESS_SOUND, sheet.as_ref()) {
            let full = if Self::on_drag_strip(&track) { 2 } else { 8 };
            let initial = self.opponents_now(ctx, &track);
            // A team mode (Hockey, Soccer, Race & Rumble) also picks each truck's team, and its role where the mode has
            // roles; not on a drag strip.
            let picker = if Self::on_drag_strip(&track) { None } else { ext::team_picker_for(&ctx.data.settings.extensions, &self.game_mode) };
            let team = picker.map(|p| (self.game_mode.clone(), p, ext::stored_team_picks(&ctx.data.settings.team_picks, &self.game_mode)));
            self.dialog = Some(Opponents::new(initial, self.spectator, full, ctx.player_truck().unwrap_or_default()).with_team(team));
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
    use super::super::net_kit::test_support::Harness;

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
}
