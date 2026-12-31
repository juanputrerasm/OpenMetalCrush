//! The Computer Opponents dialog, ported from `chooseOpponents` of OpenMTM2 `src/ui/screens/race-select.js`. `full` is
//! the grid (eight; a drag strip's two lanes): the player drives against up to `full - 1` trucks, or with Spectator
//! mode ticked watches up to `full`. Filling the grid ticks Spectator mode by itself, and taking a truck off a full
//! grid of watched trucks unticks it (unless the player's own truck is still among them). The default number of
//! opponents and the start position (Options, Game) are set here too; Fill tops the list up at random.
//!
//! In a team mode (`team`: omc-rules `extensions::team_picker_for`) the player and each picked truck are listed with a
//! team colour and a role to choose, each "Auto" to leave it to the mode; the picks are kept in `settings.teamPicks`
//! when the dialog closes, not when it is cancelled (`.opponent-teams`, `.opponent-team-swatch` in styles/screens.css).

use crate::bitmap::context::MenuContext;
use crate::bitmap::screens::drivers::truck_kind;
use crate::bitmap::ui::{colors, ButtonStyle, FontKind, Ui};
use omc_rules::extensions::{TeamPicker, PLAYER_PICK};
use omc_rules::options_lists::{AI_SPEED_MAX, AI_SPEED_MIN, AI_SPEED_STEP};
use omc_rules::race_setup::{ordinal, start_places};
use omc_rules::strings::Strings;
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};

pub struct Opponents {
    pub selected: Vec<String>,
    pub spectator: bool,
    before: (Vec<String>, bool),
    full: usize,
    player: String,
    filter: String,
    /// The kind of vehicle listed (`truck_kind`); none lists all.
    truck_type: Option<String>,
    avail_at: Option<usize>,
    sel_at: Option<usize>,
    /// A team mode's id, its picker and the picks being made (by `PLAYER_PICK` or a truck's file).
    team: Option<(String, TeamPicker, Map<String, Value>)>,
    /// The first row of the teams' panel shown (`.opponent-teams-scroll`: it scrolls past what fits).
    teams_top: usize,
    /// The track's key and race type, whose AI Speed is set here.
    track: Option<(String, String)>,
}

/// The dialog's answer.
pub enum Closed {
    Done(Vec<String>, bool),
    Cancelled,
}

impl Opponents {
    pub fn new(initial: Vec<String>, spectator: bool, full: usize, player: String) -> Opponents {
        Opponents { before: (initial.clone(), spectator), selected: initial, spectator, full, player, filter: String::new(), truck_type: None, avail_at: None, sel_at: None, team: None, teams_top: 0, track: None }
    }

    /// The team mode's picks (`team`: `{ id, picker }` and the stored picks).
    pub fn with_team(mut self, team: Option<(String, TeamPicker, Map<String, Value>)>) -> Opponents {
        self.team = team;
        self
    }

    /// The track the race is on, for its AI Speed.
    pub fn on_track(mut self, key: &str, race_type: &str) -> Opponents {
        self.track = Some((key.into(), race_type.into()));
        self
    }

    /// One truck's pick (`setPick`): a field set or cleared; an empty pick is dropped.
    fn set_pick(picks: &mut Map<String, Value>, key: &str, field: &str, value: Option<usize>) {
        let mut next = picks.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
        match value {
            Some(v) => {
                next.insert(field.into(), Value::from(v as u64));
            }
            None => {
                next.remove(field);
            }
        }
        if next.is_empty() {
            picks.remove(key);
        } else {
            picks.insert(key.into(), Value::Object(next));
        }
    }

    /// The team modes' panel (`drawTeams`): each row the truck's name, its team colour and its role, "Auto" first.
    fn teams(&mut self, ui: &mut Ui, strings: &Strings, r: [f32; 4], name_of: &dyn Fn(&str) -> String) {
        let Some((_, picker, picks)) = self.team.as_mut() else { return };
        let picker = *picker;
        let title = match (picker.roles.is_some(), picker.teams > 0) {
            (true, true) => "Teams and roles",
            (true, false) => "Sides",
            _ => "Teams",
        };
        ui.text(FontKind::Bold, r[0], r[1], &strings.tr(title), colors::WHITE);
        let mut rows: Vec<(String, String)> = Vec::new();
        if !self.spectator {
            rows.push((PLAYER_PICK.to_string(), strings.tr("You")));
        }
        rows.extend(self.selected.iter().map(|f| (f.clone(), name_of(f))));
        let (row_h, top) = (19.0, r[1] + 18.0);
        // The rows that fit above the note; more scroll under the wheel, as `.opponent-teams-scroll` does.
        let shown = (((r[3] - 18.0 - 30.0) / row_h).floor() as usize).max(1);
        let most = rows.len().saturating_sub(shown);
        let wheel = ui.wheel_over([r[0], top, r[2], shown as f32 * row_h]);
        if wheel != 0.0 {
            self.teams_top = if wheel > 0.0 { self.teams_top + 1 } else { self.teams_top.saturating_sub(1) };
        }
        self.teams_top = self.teams_top.min(most);
        let cols = [r[0], r[0] + 104.0, r[0] + 186.0];
        for (k, (key, name)) in rows.iter().skip(self.teams_top).take(shown).enumerate() {
            let y = top + k as f32 * row_h;
            ui.text_clipped(FontKind::Small, cols[0], y + 3.0, name, colors::TEXT, Some([cols[0], y, 100.0, row_h]));
            let mut choose = |ui: &mut Ui, x: f32, field: &str, names: &[&str], colours: Option<&[&str]>| {
                let now = picks.get(key).and_then(|p| p.get(field)).and_then(Value::as_u64).map(|v| v as usize).filter(|&v| v < names.len());
                // The swatch in the chosen colour (`.opponent-team-swatch`).
                if let Some(c) = colours.and_then(|c| now.and_then(|v| c.get(v))).and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok()) {
                    ui.fill([x, y + 5.0, 9.0, 9.0], [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
                }
                ui.frame_rect([x, y + 5.0, 9.0, 9.0], [255, 255, 255, 102]);
                let options: Vec<String> = std::iter::once(strings.tr("Auto")).chain(names.iter().map(|n| strings.tr(n))).collect();
                let mut index = now.map_or(0, |v| v + 1);
                if ui.select(&format!("opp.{field}.{key}"), [x + 14.0, y, 64.0, 18.0], &options, &mut index, true) {
                    Self::set_pick(picks, key, field, index.checked_sub(1));
                }
            };
            if picker.teams > 0 {
                choose(ui, cols[1], "team", &picker.team_names[..(picker.teams as usize).min(picker.team_names.len())], Some(picker.team_colours));
            }
            if let Some(roles) = picker.roles {
                choose(ui, if picker.teams > 0 { cols[2] } else { cols[1] }, "role", roles, picker.role_colours);
            }
        }
        ui.paragraph(FontKind::Small, [r[0], top + shown.min(rows.len()) as f32 * row_h + 2.0, r[2], 28.0], &strings.tr("Auto leaves the choice to the mode, which evens the teams out."), colors::MUTED);
    }

    /// An extension's larger field: Spectator mode is only ever ticked by hand, so the player's truck always counts in it.
    fn large(&self) -> bool {
        self.full > 8
    }

    fn limit(&self) -> usize {
        if self.spectator {
            self.full
        } else {
            self.full - 1
        }
    }

    fn add(&mut self, file: &str) {
        // The truck that fills the grid leaves no place for the player: the race is one to watch.
        if !self.large() && !self.spectator && self.selected.len() == self.full - 1 && !self.selected.iter().any(|f| f == file) {
            self.spectator = true;
        }
        if self.selected.len() < self.limit() && !self.selected.iter().any(|f| f == file) {
            self.selected.push(file.to_string());
        }
    }

    /// A full grid of watched trucks that loses one is a race to drive again, unless the player's own truck is in it.
    fn after_remove(&mut self, was_full: bool) {
        if !self.large() && self.spectator && was_full && self.selected.len() < self.full && !self.selected.contains(&self.player) {
            self.spectator = false;
        }
    }

    /// The dialog, over the screen; `Some` when it closes.
    pub fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Option<Closed> {
        ui.fill([0.0, 0.0, 640.0, 480.0], [0, 0, 0, 150]);
        let r = [30.0, 30.0, 580.0, 420.0];
        ui.fill(r, [0x17, 0x1c, 0x21, 250]);
        ui.frame_rect(r, [0x2a, 0x32, 0x3a, 255]);
        ui.text(FontKind::DialogTitle, r[0] + 14.0, r[1] + 8.0, &ctx.tr("Computer Opponents"), colors::WHITE);
        let trucks = ctx.trucks_shown();
        let shown: Vec<(String, String)> = trucks.iter().map(|t| (t.file.clone(), t.name.clone())).collect();
        let kind_of: HashMap<String, String> = trucks.iter().map(|t| (t.file.clone(), truck_kind(t))).collect();
        let kinds: Vec<String> = kind_of.values().cloned().collect::<BTreeSet<_>>().into_iter().collect();
        let name_of = |f: &str| shown.iter().find(|t| t.0 == f).map(|t| t.1.clone()).unwrap_or_else(|| f.to_string());
        let words = self.filter.trim().to_lowercase();
        let available: Vec<(String, String)> = shown
            .iter()
            .filter(|(f, _)| self.truck_type.as_ref().is_none_or(|k| kind_of.get(f) == Some(k)))
            .filter(|(f, n)| (self.spectator || *f != self.player) && !self.selected.contains(f) && (words.is_empty() || n.to_lowercase().contains(&words) || f.to_lowercase().contains(&words)))
            .cloned()
            .collect();
        let (lx, rx, top, w, h) = (r[0] + 14.0, r[0] + 346.0, r[1] + 52.0, 220.0, 200.0);
        ui.text(FontKind::Body, lx, top - 16.0, &ctx.t("Available trucks: <<1>>", &[&available.len().to_string()]), colors::GOLD);
        ui.text(FontKind::Body, rx, top - 16.0, &ctx.t("Selected opponents: <<1>>/<<2>>", &[&self.selected.len().to_string(), &if self.large() { self.limit() } else { self.full }.to_string()]), colors::GOLD);
        // Type at the filter's end, as in Driver Check-in: one kind of vehicle.
        let caption = ctx.tr("Type");
        let type_w = (ui.text_width(FontKind::Body, &caption) + 26.0).max(52.0);
        let options: Vec<String> = std::iter::once(ctx.tr("All")).chain(kinds.iter().cloned()).collect();
        let mut ti = self.truck_type.as_ref().and_then(|k| kinds.iter().position(|x| x == k)).map_or(0, |i| i + 1);
        if ui.select_captioned("opp.type", [lx + w - type_w, top, type_w, 20.0], &options, &mut ti, !kinds.is_empty(), Some((&caption, self.truck_type.is_some()))) {
            self.truck_type = (ti > 0).then(|| kinds[ti - 1].clone());
            self.avail_at = None;
        }
        ui.text_field("opp.filter", [lx, top, w - type_w, 20.0], &mut self.filter, 40);
        if self.filter.is_empty() && ui.editing_text("opp.filter").is_none_or(str::is_empty) {
            ui.text(FontKind::Small, lx + 5.0, top + 4.0, &ctx.tr("Filter"), colors::MUTED);
        }
        ui.panel([lx, top + 24.0, w, h - 24.0]);
        let rows: Vec<Vec<String>> = available.iter().map(|t| vec![t.1.clone()]).collect();
        self.avail_at = self.avail_at.filter(|&i| i < rows.len());
        let ev = ui.list("opp.available", [lx, top + 24.0, w, h - 24.0], &rows, &[], self.avail_at, true);
        if let Some(i) = ev.clicked {
            self.avail_at = Some(i);
        }
        let mut add = ev.activated.map(|i| available[i].0.clone());
        ui.panel([rx, top, w, h]);
        let srows: Vec<Vec<String>> = self.selected.iter().map(|f| vec![name_of(f)]).collect();
        self.sel_at = self.sel_at.filter(|&i| i < srows.len());
        let sev = ui.list("opp.selected", [rx, top, w, h], &srows, &[], self.sel_at, true);
        if let Some(i) = sev.clicked {
            self.sel_at = Some(i);
        }
        let mut remove = sev.activated;
        let mx = lx + w + 10.0;
        let bw = rx - mx - 10.0;
        if ui.button("opp.add", [mx, top + 20.0, bw, 22.0], &ctx.tr("Add >"), ButtonStyle::Normal, true) {
            add = self.avail_at.and_then(|i| available.get(i)).map(|t| t.0.clone());
        }
        if ui.button("opp.remove", [mx, top + 48.0, bw, 22.0], &ctx.tr("< Remove"), ButtonStyle::Normal, true) {
            remove = self.sel_at;
        }
        if ui.button("opp.clear", [mx, top + 76.0, bw, 22.0], &ctx.tr("Remove all"), ButtonStyle::Normal, true) {
            let was_full = self.selected.len() == self.full;
            self.selected.clear();
            self.after_remove(was_full);
        }
        if let Some(f) = add {
            self.add(&f);
        }
        if let Some(i) = remove.filter(|&i| i < self.selected.len()) {
            let was_full = self.selected.len() == self.full;
            self.selected.remove(i);
            self.after_remove(was_full);
        }
        // Fill: random trucks added until the list holds the default number.
        if ui.button("opp.fill", [mx, top + 120.0, bw, 22.0], &ctx.tr("Fill"), ButtonStyle::Normal, true) {
            let want = self.limit().min(ctx.data.settings.default_opponents as usize);
            let mut pool: Vec<String> = shown.iter().filter(|t| (self.spectator || t.0 != self.player) && !self.selected.contains(&t.0)).map(|t| t.0.clone()).collect();
            while self.selected.len() < want && !pool.is_empty() {
                let k = (((ctx.random)() * pool.len() as f64).floor() as usize).min(pool.len() - 1);
                self.selected.push(pool.remove(k));
                // A field larger than the game's may ask for more trucks than there are: they come round again.
                if pool.is_empty() && self.full > 8 {
                    pool.extend(shown.iter().filter(|t| self.spectator || t.0 != self.player).map(|t| t.0.clone()));
                }
            }
        }
        let mut y = top + h + 12.0;
        ui.text(FontKind::Body, lx, y + 4.0, &ctx.tr("Default computer opponents"), colors::TEXT);
        let field = self.full.max(8);
        let counts: Vec<String> = (0..field).map(|n| n.to_string()).collect();
        let mut c = (ctx.data.settings.default_opponents as usize).min(field - 1);
        if ui.select("opp.default", [lx + 200.0, y, 60.0, 22.0], &counts, &mut c, true) {
            ctx.data.settings.default_opponents = c as u32;
            ctx.data.dirty.settings = true;
        }
        y += 28.0;
        ui.text(FontKind::Body, lx, y + 4.0, &ctx.tr("Start position"), colors::TEXT);
        let places: Vec<String> = start_places(field).into_iter().map(|n| if n == 0 { ctx.tr("Random") } else { ctx.tr(&ordinal(n)) }).collect();
        let mut p = (ctx.data.settings.start_place as usize).min(field);
        if ui.select("opp.start", [lx + 200.0, y, 90.0, 22.0], &places, &mut p, !self.spectator) {
            ctx.data.settings.start_place = p as u32;
            ctx.data.dirty.settings = true;
        }
        y += 28.0;
        // AI Speed on this track (`trackAiSpeed`): Options' until it is moved here, then remembered for the track.
        if let Some((key, race_type)) = &self.track {
            ui.text(FontKind::Body, lx, y + 4.0, &ctx.tr("AI Speed on this track"), colors::TEXT);
            let before = ctx.data.settings.track_ai_speed(race_type, key);
            let mut v = f64::from(before);
            ui.slider("opp.aispeed", [lx + 200.0, y, 60.0, 22.0], f64::from(AI_SPEED_MIN), f64::from(AI_SPEED_MAX), f64::from(AI_SPEED_STEP), &mut v, true);
            ui.text(FontKind::Body, lx + 266.0, y + 4.0, &format!("{}%", v as u32), colors::GOLD);
            if v as u32 != before {
                ctx.data.settings.track_ai_speeds.insert(key.clone(), v as u32);
                ctx.data.dirty.settings = true;
            }
            y += 26.0;
        }
        let mut sp = self.spectator;
        if ui.checkbox("opp.spectator", [lx, y, 200.0, 22.0], &ctx.tr("Spectator mode"), &mut sp, true) {
            self.spectator = sp;
            // Driving again: the player's own truck and the grid's last place are the player's.
            if !sp {
                let player = self.player.clone();
                self.selected.retain(|f| *f != player);
                self.selected.truncate(self.full - 1);
            }
        }
        y += 24.0;
        let note = if self.spectator {
            if self.selected.len() == 1 {
                ctx.t("Spectator mode: this truck races and you watch. Up to <<1>>.", &[&self.full.to_string()])
            } else {
                ctx.t("Spectator mode: these trucks race and you watch. Up to <<1>>.", &[&self.full.to_string()])
            }
        } else if self.large() {
            ctx.t("You race against up to <<1>>: <<2>> trucks with yours. Tick Spectator mode to watch <<2>> race instead.", &[&(self.full - 1).to_string(), &self.full.to_string()])
        } else {
            ctx.t("You race against up to <<1>>. Pick <<2>> to watch them race instead.", &[&(self.full - 1).to_string(), &self.full.to_string()])
        };
        // With a team mode's panel beside them, the notes keep to the left column.
        let left_w = if self.team.is_some() { 290.0 } else { r[2] - 28.0 };
        ui.paragraph(FontKind::Small, [lx, y, left_w, 30.0], &note, colors::MUTED);
        let teams_at = [lx + 300.0, top + h + 12.0, r[0] + r[2] - 14.0 - (lx + 300.0), r[1] + r[3] - 40.0 - (top + h + 12.0)];
        self.teams(ui, ctx.strings, teams_at, &name_of);
        let by = r[1] + r[3] - 34.0;
        if ui.button("opp.cancel", [r[0] + r[2] - 214.0, by, 96.0, 24.0], &ctx.tr("Cancel"), ButtonStyle::Normal, true) || ui.back {
            ui.back = false;
            self.selected = self.before.0.clone();
            self.spectator = self.before.1;
            return Some(Closed::Cancelled);
        }
        if ui.button("opp.done", [r[0] + r[2] - 110.0, by, 96.0, 24.0], &ctx.tr("Done"), ButtonStyle::Primary, true) {
            // The team picks are kept when the dialog closes (`settings.teamPicks`).
            if let Some((id, _, picks)) = self.team.as_ref() {
                ctx.data.settings.team_picks.insert(id.clone(), Value::Object(picks.clone()));
                ctx.data.dirty.settings = true;
            }
            return Some(Closed::Done(self.selected.clone(), self.spectator));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_larger_field_counts_the_players_truck_until_spectator_mode_is_ticked() {
        let picked = |n: usize| (0..n).map(|i| format!("T{i}.TRK")).collect::<Vec<_>>();
        let mut d = Opponents::new(picked(31), false, 32, "MINE.TRK".into());
        d.add("NEW.TRK");
        assert_eq!((d.selected.len(), d.spectator), (31, false));
        d.spectator = true;
        d.add("NEW.TRK");
        assert_eq!((d.selected.len(), d.spectator), (32, true));
        // The game's own grid of eight: the truck that fills it makes the race one to watch.
        let mut d = Opponents::new(picked(7), false, 8, "MINE.TRK".into());
        d.add("NEW.TRK");
        assert_eq!((d.selected.len(), d.spectator), (8, true));
    }

    // race-select.js `setPick`: a field set or cleared, an empty pick dropped.
    #[test]
    fn a_pick_is_kept_by_field_and_dropped_when_empty() {
        let mut picks = Map::new();
        Opponents::set_pick(&mut picks, PLAYER_PICK, "team", Some(1));
        Opponents::set_pick(&mut picks, PLAYER_PICK, "role", Some(0));
        assert_eq!(picks[PLAYER_PICK], json!({ "team": 1, "role": 0 }));
        Opponents::set_pick(&mut picks, PLAYER_PICK, "team", None);
        assert_eq!(picks[PLAYER_PICK], json!({ "role": 0 }));
        Opponents::set_pick(&mut picks, PLAYER_PICK, "role", None);
        assert!(picks.is_empty());
        // What the race reads back (`entrantTeamPicks`).
        let mut s = omc_rules::settings::Settings::default();
        Opponents::set_pick(&mut picks, "GRAVEDIG.TRK", "team", Some(1));
        s.team_picks.insert("hockey".into(), Value::Object(picks));
        let got = omc_rules::extensions::entrant_team_picks(&s, "hockey", &[omc_rules::extensions::PickEntrant { file: "GRAVEDIG.TRK".into(), player: false }]).unwrap();
        assert_eq!(got[0].and_then(|p| p.team), Some(1));
    }
}
