//! Tournaments, ported from OpenMTM2 `src/ui/screens/tournament.js` and the host's `beginTournament`, `runEvent`,
//! `abandonTournament` and `enterHall` (`src/app/tournament.js`), as Monster Truck Madness 1 has them: pick one, see
//! its events, race them in order, and the points add up; also the editor for the player's own. Drawn on the plain
//! stage in both skins, as OpenMTM2 draws it.
//!
//! A drag strip's event runs as a drag weekend of the same drivers (`drag_event`), whose points come back when it is
//! over.
//!
//! A `.TRN`, or a Community Patch 4 series file, is opened and saved through the desktop's file dialogs (the page's
//! file picker and download).

use super::Screen;
use crate::bitmap::context::{MenuAction, MenuContext, RaceRequest, TournamentRun};
use crate::bitmap::menus::{modal_box, Nav, Route};
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui};
use omc_rules::catalog::CatalogTrack;
use omc_rules::hall_of_fame::{add_entry, tournament_key, HallEntry, TOURNAMENT_MODE};
use omc_rules::menu_data::race_type_name;
use omc_rules::race_setup::{cpu_names, ordinal};
use omc_rules::tournament::{tournament_file_name, tournament_from_text, tournament_text, start_problem, start_tournament, FieldDriver, Tournament, TournamentEvent, DRAG_FIELDS, MAX_EVENTS, MAX_LAPS, MAX_TOURNAMENTS};

fn eligible(t: &CatalogTrack) -> bool {
    !t.free_roam_only && !t.no_tournament && ["circuit", "rally", "drag"].contains(&t.race_type.as_str())
}

fn event_line(e: &TournamentEvent) -> String {
    let kind = race_type_name(e.race_type.as_deref().unwrap_or("unsupported"));
    let laps = if e.race_type.as_deref() == Some("circuit") { format!(", {} lap{}", e.laps, if e.laps == 1 { "" } else { "s" }) } else { String::new() };
    let problem = e.problem.as_ref().map(|p| format!(" ({p})")).unwrap_or_default();
    format!("{}: {kind}{laps}{problem}", e.name)
}

struct Editor {
    original: Option<usize>,
    name: String,
    description: String,
    events: Vec<TournamentEvent>,
    laps: String,
    available_at: Option<usize>,
    event_at: Option<usize>,
}

pub struct TournamentScreen {
    picked: usize,
    size: usize,
    ai_speed: f64,
    note: String,
    editor: Option<Editor>,
    confirm: Option<&'static str>,
    /// The current event is a drag strip's: its weekend is up.
    go_drag: bool,
}

impl TournamentScreen {
    pub fn new(ctx: &mut MenuContext) -> TournamentScreen {
        let ai = ctx.data.settings.ai_speed as f64;
        TournamentScreen { picked: 0, size: 0, ai_speed: ai.clamp(70.0, 130.0), note: String::new(), editor: None, confirm: None, go_drag: false }
    }

    fn all(ctx: &MenuContext) -> Vec<Tournament> {
        ctx.data.stock_tournaments.iter().chain(&ctx.data.own_tournaments).cloned().collect()
    }

    fn sizes(t: Option<&Tournament>) -> Vec<usize> {
        if t.is_some_and(|t| t.has_drag) {
            DRAG_FIELDS.to_vec()
        } else {
            (1..=8).collect()
        }
    }

    /// `beginTournament`: the player in their truck, computer drivers in trucks drawn from the rest.
    fn begin(&mut self, ctx: &mut MenuContext, t: &Tournament, size: usize) -> Result<(), String> {
        let trucks: Vec<String> = ctx.trucks_shown().iter().map(|t| t.file.clone()).collect();
        let mine = ctx.player_truck().ok_or("No truck is installed.")?;
        let mut others: Vec<String> = trucks.iter().filter(|f| **f != mine).cloned().collect();
        for i in (1..others.len()).rev() {
            let j = (((ctx.random)() * (i + 1) as f64).floor() as usize).min(i);
            others.swap(i, j);
        }
        let driver = ctx.data.profiles.current_driver().name.clone();
        let names = cpu_names(&ctx.data.settings.ai_names.iter().map(|n| Some(n.clone())).collect::<Vec<_>>());
        let mut field = vec![FieldDriver { name: driver, truck: mine.clone(), player: true }];
        for i in 0..size.saturating_sub(1) {
            let truck = if others.is_empty() { mine.clone() } else { others[i % others.len()].clone() };
            field.push(FieldDriver { name: names[i % names.len()].clone(), truck, player: false });
        }
        let run = start_tournament(t, field)?;
        let ai = t.series.as_ref().and_then(|s| s.ai_speed).unwrap_or(self.ai_speed);
        ctx.data.tournament = Some(TournamentRun { run, difficulty: ctx.data.settings.difficulty, weather: 0.into(), ai_speed: Some(ai), description: t.description.clone() });
        ctx.data.dirty.run = true;
        Ok(())
    }

    /// `runEvent`: the current event on the race screen with the field's trucks; true for a drag strip's, run as a
    /// drag weekend of the same drivers (`drag_event`).
    fn run_event(ctx: &mut MenuContext) -> Result<bool, String> {
        let Some(t) = ctx.data.tournament.clone() else { return Ok(false) };
        let Some(event) = t.run.current_event().cloned() else { return Ok(false) };
        let stem = |f: &str| f.to_uppercase().trim_end_matches(".SIT").trim_end_matches(".SI2").trim_end_matches(".SI3").to_string();
        let track = ctx.catalog.tracks.iter().find(|x| x.file.eq_ignore_ascii_case(&event.file)).or_else(|| ctx.catalog.tracks.iter().find(|x| stem(&x.file) == stem(&event.file)));
        let Some(track) = track.cloned() else { return Err(format!("{} is not installed.", event.file)) };
        let me = &t.run.drivers[0];
        // A series round's own weather (0 random: the tournament's); its laps for a drag round's bracket passes.
        let weather = event.weather.filter(|&w| w > 0.0).map(|w| w as u32).or_else(|| t.weather.as_u64().map(|w| w as u32));
        if event.race_type.as_deref() == Some("drag") {
            let strip = omc_rules::drag_event::Strip { file: track.file.clone(), name: track.name.clone() };
            super::drag_event::begin_for_tournament(ctx, strip, weather, event.laps.max(1))?;
            return Ok(true);
        }
        ctx.actions.push(MenuAction::StartRace(RaceRequest {
            track: track.file.clone(),
            mode: track.race_type.clone(),
            laps: if event.race_type.as_deref() == Some("circuit") { event.laps } else { 1 },
            difficulty: t.difficulty,
            opponents: t.run.drivers[1..].iter().map(|d| d.truck.clone()).collect(),
            weather,
            free_roam: false,
            truck: me.truck.clone(),
            setup: Some(ctx.data.profiles.current_driver().garage.clone()),
            demo: false,
            spectator: false,
            tournament: true,
            ai_speed: t.ai_speed,
            drag: None,
            net: None,
            game_mode: String::new(),
        }));
        Ok(false)
    }

    /// `enterHall`: a finished tournament's total for the player, once; the rank it took.
    fn enter_hall(ctx: &mut MenuContext) -> Option<usize> {
        let t = ctx.data.tournament.as_mut()?;
        if !t.run.done {
            return None;
        }
        if let Some(h) = t.run.hall {
            return Some(h);
        }
        let me = t.run.drivers.iter().position(|d| d.player)?;
        let total = t.run.standings().into_iter().find(|(d, _)| *d == me)?.1;
        let entry = HallEntry {
            name: t.run.drivers[me].name.clone(),
            truck: t.run.drivers[me].truck.clone(),
            track: tournament_key(&t.run.name),
            track_name: t.run.name.clone(),
            mode: TOURNAMENT_MODE.into(),
            difficulty: t.difficulty as i32,
            laps: t.run.events.len() as i32,
            points: total as f64,
            time: 0.0,
            fastest_lap: 0.0,
            date: ctx.today.clone(),
        };
        let rank = add_entry(&mut ctx.data.hall, entry).unwrap_or(0);
        t.run.hall = Some(rank);
        ctx.data.dirty.hall |= rank > 0;
        ctx.data.dirty.run = true;
        Some(rank)
    }

    fn show_run(&mut self, ui: &mut Ui, ctx: &mut MenuContext, p: [f32; 4]) {
        let rank = Self::enter_hall(ctx);
        let Some(t) = ctx.data.tournament.clone() else { return };
        let run = &t.run;
        let head = match (run.done, run.current_event()) {
            (true, _) => match rank.filter(|&r| r > 0) {
                Some(r) => format!("{}: points totals. Hall of Fame: {}.", run.name, ordinal(r as u32)),
                None => format!("{}: points totals", run.name),
            },
            (false, Some(e)) => format!("{}: event {} of {}, {}", run.name, run.current + 1, run.events.len(), e.name),
            _ => run.name.clone(),
        };
        ui.text(FontKind::PxBold(15), p[0] + 10.0, p[1] + 8.0, &head, colors::GOLD);
        // The standings by event.
        let mut x = p[0] + 10.0;
        let y0 = p[1] + 30.0;
        let cols = [50.0, 190.0];
        for (h, w) in ["Place", "Truck (Driver)"].iter().zip(cols) {
            ui.text(FontKind::Small, x, y0, h, colors::GOLD);
            x += w;
        }
        for i in 0..run.events.len() {
            let c = if i == run.current && !run.done { colors::WHITE } else { colors::GOLD };
            ui.text(FontKind::Small, x + i as f32 * 20.0, y0, &(i + 1).to_string(), c);
        }
        ui.text(FontKind::Small, x + run.events.len() as f32 * 20.0 + 8.0, y0, "Points", colors::GOLD);
        let lh = ui.line_height(FontKind::Body) + 3.0;
        for (place, (driver, points)) in run.standings().iter().enumerate() {
            let d = &run.drivers[*driver];
            let y = y0 + 14.0 + place as f32 * lh;
            let color = if d.player { colors::GOLD } else { colors::WHITE };
            ui.text(FontKind::Body, p[0] + 10.0, y, &ordinal(place as u32 + 1), color);
            ui.text_in(FontKind::Body, [p[0] + 60.0, y, 186.0, lh], &format!("{} ({})", ctx.catalog.truck_name(&d.truck), d.name), color, Align::Left);
            for (i, e) in run.events.iter().enumerate() {
                let cell = match (&e.points, e.skipped) {
                    (Some(pts), _) => pts[*driver].to_string(),
                    (None, true) => "-".into(),
                    _ => String::new(),
                };
                ui.text(FontKind::Small, x + i as f32 * 20.0, y + 2.0, &cell, color);
            }
            ui.text(FontKind::Body, x + run.events.len() as f32 * 20.0 + 8.0, y, &points.to_string(), color);
        }
        let mut y = y0 + 20.0 + run.drivers.len() as f32 * lh;
        for (i, e) in run.events.iter().enumerate() {
            let ev = TournamentEvent { file: e.file.clone(), laps: e.laps, name: e.name.clone(), race_type: e.race_type.clone(), problem: None };
            let tail = if e.points.is_some() { " (run)" } else if e.skipped { " (passed over)" } else { "" };
            let c = if i == run.current && !run.done { colors::WHITE } else { colors::TEXT };
            ui.text(FontKind::Small, p[0] + 14.0, y, &format!("{}. {}{tail}", i + 1, event_line(&ev)), c);
            y += ui.line_height(FontKind::Small) + 2.0;
        }
        let by = p[1] + p[3] - 32.0;
        let abandon = if run.done { "Close" } else { "Abandon" };
        if ui.button_sound("tourney.abandon", [p[0] + 10.0, by, 100.0, 24.0], abandon, ButtonStyle::Normal, true, "STARTOFF") {
            if run.done {
                ctx.data.tournament = None;
                ctx.data.dirty.run = true;
            } else {
                self.confirm = Some("Abandon the tournament?");
            }
        }
        if let (false, Some(next)) = (run.done, run.current_event()) {
            let label = if ctx.data.drag_weekend.as_ref().is_some_and(|w| w.tournament) { "Resume the drag event".to_string() } else { format!("Race: {}", next.name) };
            if ui.button_sound("tourney.race", [p[0] + p[2] - 230.0, by, 220.0, 24.0], &label, ButtonStyle::Primary, true, "STARTOFF") {
                match Self::run_event(ctx) {
                    Ok(drag) => self.go_drag = drag,
                    Err(e) => ctx.actions.push(MenuAction::Alert(e)),
                }
            }
        }
        if !self.note.is_empty() {
            ui.text(FontKind::Small, p[0] + 10.0, by - 16.0, &self.note.clone(), colors::ERROR);
        }
    }

    fn show_list(&mut self, ui: &mut Ui, ctx: &mut MenuContext, p: [f32; 4]) {
        // A `.TRN` (or a series) the player opened: one of their own, picked.
        if let Some(f) = ctx.take_file("tournament") {
            let tracks: Vec<CatalogTrack> = ctx.catalog.tracks.clone();
            match tournament_from_text(&f.bytes, &tracks) {
                None => ctx.actions.push(MenuAction::Alert(format!("{} is not a tournament file.", f.name))),
                Some(_) if Self::all(ctx).len() >= MAX_TOURNAMENTS => ctx.actions.push(MenuAction::Alert("Unable to create a new tournament because too many tournaments exist.".into())),
                Some(t) => {
                    ctx.data.own_tournaments.push(t);
                    ctx.data.dirty.tournaments = true;
                    self.picked = Self::all(ctx).len() - 1;
                }
            }
        }
        ui.text(FontKind::PxBold(15), p[0] + 10.0, p[1] + 8.0, "Tournaments", colors::GOLD);
        let all = Self::all(ctx);
        self.picked = self.picked.min(all.len().saturating_sub(1));
        let rows: Vec<Vec<String>> = all.iter().map(|t| vec![format!("{}{}", t.name, if t.stock { "" } else { " (yours)" })]).collect();
        let lr = [p[0] + 10.0, p[1] + 28.0, 220.0, 120.0];
        ui.panel(lr);
        if let Some(k) = ui.list("tourney.list", lr, &rows, &[], (!all.is_empty()).then_some(self.picked), true).clicked {
            self.picked = k;
            self.size = 0;
        }
        let picked = all.get(self.picked).cloned();
        let dx = p[0] + 244.0;
        let mut y = p[1] + 28.0;
        match &picked {
            Some(t) => {
                let desc = if t.description.trim().is_empty() { "The events, listed in race order:".to_string() } else { t.description.clone() };
                y += ui.paragraph(FontKind::Small, [dx, y, p[0] + p[2] - dx - 10.0, 60.0], &desc, colors::TEXT) + 4.0;
                for (i, e) in t.events.iter().enumerate() {
                    if y > p[1] + 200.0 {
                        break;
                    }
                    let c = if e.problem.is_some() { colors::ERROR } else { colors::WHITE };
                    ui.text_in(FontKind::Small, [dx, y, p[0] + p[2] - dx - 10.0, 14.0], &format!("{}. {}", i + 1, event_line(e)), c, Align::Left);
                    y += 14.0;
                }
            }
            None => {
                ui.paragraph(FontKind::Body, [dx, y, p[0] + p[2] - dx - 10.0, 60.0], "No tournament is installed. Make one with New.", colors::TEXT);
            }
        }
        let sizes = Self::sizes(picked.as_ref());
        if self.size == 0 || !sizes.contains(&self.size) {
            let wanted = (ctx.data.settings.default_opponents as usize + 1).min(8);
            self.size = if sizes.contains(&wanted) { wanted } else { *sizes.iter().min_by_key(|&&n| (n as i64 - wanted as i64).abs()).unwrap_or(&1) };
        }
        let fy = p[1] + 220.0;
        ui.text(FontKind::Body, p[0] + 10.0, fy + 4.0, "Field", colors::WHITE);
        let labels: Vec<String> = sizes.iter().map(|&n| if n == 1 { "1 truck".into() } else { format!("{n} trucks") }).collect();
        let mut si = sizes.iter().position(|&n| n == self.size).unwrap_or(0);
        if ui.select("tourney.size", [p[0] + 80.0, fy, 120.0, 22.0], &labels, &mut si, true) {
            self.size = sizes[si];
        }
        ui.text(FontKind::Body, p[0] + 10.0, fy + 32.0, "AI Speed", colors::WHITE);
        ui.slider("tourney.ai", [p[0] + 80.0, fy + 28.0, 200.0, 22.0], 70.0, 130.0, 5.0, &mut self.ai_speed, true);
        ui.text(FontKind::Body, p[0] + 290.0, fy + 32.0, &format!("{}%", self.ai_speed as i64), colors::GOLD);
        let problem = match &picked {
            Some(t) => start_problem(t, self.size),
            None => Some("Pick a tournament.".into()),
        };
        let note = problem.clone().unwrap_or_else(|| if picked.as_ref().is_some_and(|t| t.has_drag) { "A tournament with a drag race takes 2, 4 or 8 trucks.".into() } else { String::new() });
        ui.paragraph(FontKind::Small, [p[0] + 10.0, fy + 60.0, p[2] - 20.0, 30.0], &note, if problem.is_some() { colors::ERROR } else { colors::MUTED });
        let by = p[1] + p[3] - 32.0;
        let mut bx = p[0] + 10.0;
        let mut button = |ui: &mut Ui, key: &str, label: &str, enabled: bool| {
            let w = ui.text_width(FontKind::Body, label) + 24.0;
            let hit = ui.button_sound(key, [bx, by, w, 24.0], label, ButtonStyle::Normal, enabled, "STARTOFF");
            bx += w + 6.0;
            hit
        };
        if button(ui, "tourney.edit", "Edit", picked.is_some()) {
            if let Some(t) = &picked {
                let own = (!t.stock).then(|| self.picked - ctx.data.stock_tournaments.len());
                let name = if t.stock { format!("{} 2", t.name) } else { t.name.clone() };
                self.editor = Some(Editor { original: own, name, description: t.description.clone(), events: t.events.clone(), laps: "3".into(), available_at: None, event_at: None });
            }
        }
        if button(ui, "tourney.new", "New", true) {
            self.editor = Some(Editor { original: None, name: "Untitled Tournament".into(), description: String::new(), events: Vec::new(), laps: "3".into(), available_at: None, event_at: None });
        }
        if button(ui, "tourney.delete", "Delete", picked.as_ref().is_some_and(|t| !t.stock)) {
            self.confirm = Some("Are you sure you wish to delete the currently selected tournament? This operation cannot be undone.");
        }
        if button(ui, "tourney.open", "Open .TRN", true) {
            ctx.actions.push(MenuAction::OpenFile { purpose: "tournament", title: "Open .TRN", extensions: &["trn", "TRN", "txt"] });
        }
        if button(ui, "tourney.saveas", "Save as .TRN", picked.is_some()) {
            if let Some(t) = &picked {
                ctx.actions.push(MenuAction::SaveFile { title: "Save as .TRN", name: tournament_file_name(t), bytes: tournament_text(t).into_bytes(), extensions: &["trn"] });
            }
        }
        if ui.button_sound("tourney.start", [p[0] + p[2] - 110.0, by, 100.0, 24.0], "Race!", ButtonStyle::Primary, problem.is_none(), "STARTOFF") {
            if let Some(t) = picked {
                if let Err(e) = self.begin(ctx, &t, self.size) {
                    self.note = e;
                }
            }
        }
    }

    fn show_editor(&mut self, ui: &mut Ui, ctx: &mut MenuContext, p: [f32; 4]) {
        let Some(ed) = self.editor.as_mut() else { return };
        let head = match ed.original {
            Some(_) => format!("Editing {}", ed.name),
            None => "A new tournament".to_string(),
        };
        ui.text(FontKind::PxBold(15), p[0] + 10.0, p[1] + 8.0, &head, colors::GOLD);
        ui.text(FontKind::Body, p[0] + 10.0, p[1] + 34.0, "Name", colors::WHITE);
        ui.text_field("tourney.ed.name", [p[0] + 100.0, p[1] + 30.0, 300.0, 22.0], &mut ed.name, 60);
        ui.text(FontKind::Body, p[0] + 10.0, p[1] + 62.0, "Description", colors::WHITE);
        ui.text_field("tourney.ed.desc", [p[0] + 100.0, p[1] + 58.0, p[2] - 110.0, 22.0], &mut ed.description, 200);
        let tracks: Vec<CatalogTrack> = ctx.tracks_shown().into_iter().filter(|t| eligible(t)).cloned().collect();
        let ar = [p[0] + 10.0, p[1] + 104.0, 240.0, 200.0];
        ui.text(FontKind::Small, ar[0], ar[1] - 14.0, "Available tracks", colors::GOLD);
        ui.panel(ar);
        let rows: Vec<Vec<String>> = tracks.iter().map(|t| vec![format!("{} ({})", t.name, race_type_name(&t.race_type))]).collect();
        let ev = ui.list("tourney.ed.available", ar, &rows, &[], ed.available_at, true);
        if let Some(k) = ev.clicked {
            ed.available_at = Some(k);
        }
        let er = [p[0] + p[2] - 250.0, ar[1], 240.0, 200.0];
        ui.text(FontKind::Small, er[0], er[1] - 14.0, "Events", colors::GOLD);
        ui.panel(er);
        let erows: Vec<Vec<String>> = ed.events.iter().enumerate().map(|(i, e)| vec![format!("{}. {}", i + 1, event_line(e))]).collect();
        if let Some(k) = ui.list("tourney.ed.events", er, &erows, &[], ed.event_at, true).clicked {
            ed.event_at = Some(k);
        }
        let mx = ar[0] + ar[2] + 10.0;
        let bw = er[0] - mx - 10.0;
        ui.text(FontKind::Body, mx, ar[1] + 4.0, "Laps", colors::WHITE);
        ui.text_field("tourney.ed.laps", [mx + 40.0, ar[1], bw - 40.0, 22.0], &mut ed.laps, 2);
        let add = ui.button_sound("tourney.ed.add", [mx, ar[1] + 30.0, bw, 22.0], "Add >", ButtonStyle::Normal, true, "STARTOFF") || ev.activated.is_some();
        if add {
            if let Some(t) = ed.available_at.and_then(|k| tracks.get(k)) {
                if ed.events.len() >= MAX_EVENTS {
                    ctx.actions.push(MenuAction::Alert("The maximum number of events has already been added to this tournament.".into()));
                } else {
                    let laps = if t.race_type == "circuit" { ed.laps.trim().parse::<u32>().ok().filter(|&l| l > 0).unwrap_or(t.default_laps).clamp(1, MAX_LAPS) } else { 0 };
                    ed.events.push(TournamentEvent { file: t.file.clone(), laps, name: t.name.clone(), race_type: Some(t.race_type.clone()), problem: None });
                }
            }
        }
        if ui.button_sound("tourney.ed.remove", [mx, ar[1] + 58.0, bw, 22.0], "< Remove", ButtonStyle::Normal, true, "STARTOFF") {
            if let Some(i) = ed.event_at.filter(|&i| i < ed.events.len()) {
                ed.events.remove(i);
                ed.event_at = None;
            }
        }
        for (k, (label, by)) in [("Up", -1i64), ("Down", 1)].iter().enumerate() {
            if ui.button_sound(&format!("tourney.ed.move{k}"), [mx, ar[1] + 86.0 + k as f32 * 28.0, bw, 22.0], label, ButtonStyle::Normal, true, "STARTOFF") {
                if let Some(i) = ed.event_at {
                    let j = i as i64 + by;
                    if j >= 0 && (j as usize) < ed.events.len() {
                        ed.events.swap(i, j as usize);
                        ed.event_at = Some(j as usize);
                    }
                }
            }
        }
        let by = p[1] + p[3] - 32.0;
        if ui.button_sound("tourney.ed.cancel", [p[0] + p[2] - 220.0, by, 100.0, 24.0], "Cancel", ButtonStyle::Normal, true, "STARTOFF") {
            self.editor = None;
            return;
        }
        if ui.button_sound("tourney.ed.save", [p[0] + p[2] - 110.0, by, 100.0, 24.0], "Save", ButtonStyle::Primary, true, "STARTOFF") {
            let name = if ed.name.trim().is_empty() { "Untitled Tournament".to_string() } else { ed.name.trim().to_string() };
            let has_drag = ed.events.iter().any(|e| e.race_type.as_deref() == Some("drag"));
            let t = Tournament { name, description_file: String::new(), description: ed.description.clone(), source: None, stock: false, has_drag, events: ed.events.clone(), series: None };
            let others = ctx.data.stock_tournaments.len() + ctx.data.own_tournaments.len() - ed.original.is_some() as usize;
            if others >= MAX_TOURNAMENTS {
                ctx.actions.push(MenuAction::Alert("Unable to create a new tournament because too many tournaments exist. Please delete an existing tournament before adding a new tournament.".into()));
                return;
            }
            match ed.original {
                Some(i) if i < ctx.data.own_tournaments.len() => ctx.data.own_tournaments[i] = t,
                _ => ctx.data.own_tournaments.push(t),
            }
            ctx.data.dirty.tournaments = true;
            self.picked = ctx.data.stock_tournaments.len() + ed.original.unwrap_or(ctx.data.own_tournaments.len() - 1);
            self.editor = None;
        }
    }
}

impl Screen for TournamentScreen {
    fn back(&mut self, _ctx: &mut MenuContext) -> bool {
        self.confirm.take().is_some() || self.editor.take().is_some()
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let modal = self.confirm.is_some();
        ui.blocked = modal;
        let out = frame(ui, ctx, &FrameSpec { title: "Tournament", bar: Bar::None, ..Default::default() });
        if out.back {
            return Nav::Back;
        }
        let p = [20.0, 62.0, 600.0, 404.0];
        ui.panel(p);
        if ctx.data.tournament.is_some() {
            self.show_run(ui, ctx, p);
        } else if self.editor.is_some() {
            self.show_editor(ui, ctx, p);
        } else {
            self.show_list(ui, ctx, p);
        }
        ui.blocked = false;
        if let Some(q) = self.confirm {
            match modal_box(ui, q, &["Cancel", "OK"]) {
                Some(1) => {
                    self.confirm = None;
                    if ctx.data.tournament.is_some() {
                        ctx.data.tournament = None;
                        ctx.data.dirty.run = true;
                        if ctx.data.drag_weekend.as_ref().is_some_and(|w| w.tournament) {
                            ctx.data.drag_weekend = None;
                        }
                    } else if let Some(i) = self.picked.checked_sub(ctx.data.stock_tournaments.len()) {
                        if i < ctx.data.own_tournaments.len() {
                            ctx.data.own_tournaments.remove(i);
                            ctx.data.dirty.tournaments = true;
                            self.picked = 0;
                        }
                    }
                }
                Some(_) => self.confirm = None,
                None => {}
            }
        }
        if std::mem::take(&mut self.go_drag) {
            return Nav::Replace(Route::DragEvent);
        }
        Nav::Stay
    }
}
