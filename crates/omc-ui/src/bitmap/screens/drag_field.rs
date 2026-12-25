//! The Drag weekend dialog, ported from `chooseField` of OpenMTM2 `src/ui/screens/race-select.js`, and the weekend
//! button's start of a weekend (`startDragWeekend` of `src/app/drag-weekend.js`): how many drivers, 2 to 16, and who
//! they are. Each computer driver's place has a name (blank: the Computer drivers' name for it, Options, Game) and a
//! truck (Random: one nobody picked). The field is kept in `settings.dragRoster` and `dragRosterSize`.
//!
//! The browser gives each place a drop-down of trucks; here a place is picked in the table and its truck from the
//! list beside it, as the Computer Opponents dialog picks from its list.

use crate::bitmap::context::MenuContext;
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui};
use omc_rules::catalog::CatalogTrack;
use omc_rules::drag_event::{Strip, MAX_FIELD, MIN_FIELD};
use omc_rules::drag_weekend::{roster_slot, start_drag_weekend, StartWeekend};
use omc_rules::race_setup::{cpu_names, CPU_NAME_MAX};
use omc_rules::settings::DragEntry;

pub struct DragField {
    size: usize,
    roster: Vec<DragEntry>,
    /// The place whose truck the list picks.
    at: usize,
    defaults: Vec<String>,
    player_name: String,
    player_truck: String,
    /// The catalogue's trucks shown, by name: `(file, name)`.
    trucks: Vec<(String, String)>,
}

/// The dialog's answer: the field's size and its roster, tidied.
pub enum FieldClosed {
    Start(usize, Vec<DragEntry>),
    Cancelled,
}

impl DragField {
    pub fn new(ctx: &MenuContext) -> DragField {
        let s = &ctx.data.settings;
        let mut trucks: Vec<(String, String)> = ctx.trucks_shown().iter().map(|t| (t.file.clone(), t.name.clone())).collect();
        trucks.sort_by_key(|t| t.1.to_lowercase());
        let known: Vec<String> = trucks.iter().map(|t| t.0.clone()).collect();
        let roster = (0..MAX_FIELD - 1).map(|i| roster_slot(s.drag_roster.get(i), Some(&known))).collect();
        let size = if s.drag_roster_size == 0 { 8 } else { (s.drag_roster_size as usize).clamp(MIN_FIELD, MAX_FIELD) };
        DragField {
            size,
            roster,
            at: 0,
            defaults: cpu_names(&s.ai_names.iter().map(|n| Some(n.clone())).collect::<Vec<_>>()),
            player_name: ctx.data.profiles.current_driver().name.clone(),
            player_truck: ctx.player_truck().unwrap_or_default(),
            trucks,
        }
    }

    fn default_name(&self, i: usize) -> String {
        format!("{}{}", self.defaults[i % self.defaults.len()], if i >= self.defaults.len() { " II" } else { "" })
    }

    fn truck_name(&self, file: &str) -> String {
        self.trucks.iter().find(|t| t.0 == file).map(|t| t.1.clone()).unwrap_or_else(|| file.to_string())
    }

    /// The dialog, over the screen; `Some` when it closes.
    pub fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Option<FieldClosed> {
        ui.fill([0.0, 0.0, 640.0, 480.0], [0, 0, 0, 150]);
        let r = [20.0, 14.0, 600.0, 452.0];
        ui.fill(r, [0x17, 0x1c, 0x21, 250]);
        ui.frame_rect(r, [0x2a, 0x32, 0x3a, 255]);
        let x = r[0] + 14.0;
        ui.text(FontKind::DialogTitle, x, r[1] + 6.0, &ctx.tr("Drag weekend"), colors::WHITE);
        let mut y = r[1] + 44.0;
        y += ui.paragraph(FontKind::Small, [x, y, r[2] - 28.0, 30.0], &ctx.tr("Qualifying, then an elimination bracket on this strip. You qualify alone; the order seeds the bracket, and a field short of 2, 4, 8 or 16 gives the best seeds a bye."), colors::TEXT) + 4.0;
        let field = ctx.tr("Field");
        ui.text(FontKind::Body, x, y + 4.0, &field, colors::WHITE);
        let sizes: Vec<String> = (MIN_FIELD..=MAX_FIELD).map(|n| ctx.t("<<1>> drivers", &[&n.to_string()])).collect();
        let mut si = self.size - MIN_FIELD;
        // After the label, however long a language words it.
        let sx = x + 44f32.max(ui.text_width(FontKind::Body, &field) + 8.0);
        if ui.select("dragfield.size", [sx, y, 110.0, 22.0], &sizes, &mut si, true) {
            self.size = si + MIN_FIELD;
        }
        // Fill: a random truck for every place left on Random, none picked twice while the catalogue lasts.
        if ui.button("dragfield.fill", [sx + 120.0, y, 60.0, 22.0], &ctx.tr("Fill"), ButtonStyle::Normal, true) {
            let n = self.size - 1;
            let taken: Vec<String> = self.roster[..n].iter().map(|s| s.truck.clone()).filter(|t| !t.is_empty()).collect();
            let mut pool: Vec<String> = self.trucks.iter().map(|t| t.0.clone()).filter(|f| *f != self.player_truck && !taken.contains(f)).collect();
            for i in (1..pool.len()).rev() {
                let j = (((ctx.random)() * (i + 1) as f64).floor() as usize).min(i);
                pool.swap(i, j);
            }
            for slot in self.roster[..n].iter_mut() {
                if slot.truck.is_empty() && !pool.is_empty() {
                    slot.truck = pool.remove(0);
                }
            }
        }
        if ui.button("dragfield.clear", [sx + 186.0, y, 60.0, 22.0], &ctx.tr("Clear"), ButtonStyle::Normal, true) {
            self.roster.iter_mut().for_each(|s| *s = DragEntry::default());
        }
        y += 26.0;
        ui.paragraph(FontKind::Small, [x, y, r[2] - 28.0, 14.0], &ctx.tr("A blank name is the driver's name from Options, Game, Computer drivers; Random draws a truck nobody picked."), colors::MUTED);
        y += 16.0;
        // The table: the player, then each computer driver's place.
        let row_h = 17.0;
        let (cn, cd, ct) = (x, x + 22.0, x + 166.0);
        let tw = 190.0;
        ui.text(FontKind::Small, cn, y, "#", colors::GOLD);
        ui.text(FontKind::Small, cd, y, &ctx.tr("Driver").to_uppercase(), colors::GOLD);
        ui.text(FontKind::Small, ct, y, &ctx.tr("Truck").to_uppercase(), colors::GOLD);
        y += 13.0;
        ui.text_in(FontKind::Body, [cn, y, 20.0, row_h - 2.0], "1", colors::TEXT, Align::Left);
        ui.text_in(FontKind::Body, [cd, y, 140.0, row_h - 2.0], &self.player_name, colors::TEXT, Align::Left);
        ui.text_in(FontKind::Body, [ct, y, tw, row_h - 2.0], &self.truck_name(&self.player_truck), colors::TEXT, Align::Left);
        y += row_h;
        self.at = self.at.min(self.size - 2);
        for i in 0..self.size - 1 {
            let ry = y + i as f32 * row_h;
            ui.text_in(FontKind::Body, [cn, ry, 20.0, row_h - 2.0], &(i + 2).to_string(), colors::TEXT, Align::Left);
            let field = [cd, ry, 140.0, row_h - 2.0];
            let key = format!("dragfield.name.{i}");
            ui.text_field(&key, field, &mut self.roster[i].name, CPU_NAME_MAX);
            if self.roster[i].name.is_empty() && ui.editing_text(&key).is_none_or(str::is_empty) {
                ui.text(FontKind::Small, field[0] + 5.0, field[1] + 4.0, &self.default_name(i), colors::MUTED);
            }
            let truck = if self.roster[i].truck.is_empty() { ctx.tr("Random") } else { self.truck_name(&self.roster[i].truck) };
            let style = if self.at == i { ButtonStyle::Primary } else { ButtonStyle::Normal };
            if ui.button(&format!("dragfield.truck.{i}"), [ct, ry, tw, row_h - 2.0], &truck, style, true) {
                self.at = i;
            }
        }
        // The trucks for the place picked: Random, then the catalogue by name.
        let lx = ct + tw + 12.0;
        let lr = [lx, r[1] + 140.0, r[0] + r[2] - 14.0 - lx, 260.0];
        ui.text(FontKind::Small, lr[0], lr[1] - 14.0, &ctx.t("Truck for driver <<1>>", &[&(self.at + 2).to_string()]).to_uppercase(), colors::GOLD);
        ui.panel(lr);
        let mut rows: Vec<Vec<String>> = vec![vec![ctx.tr("Random")]];
        rows.extend(self.trucks.iter().map(|t| vec![t.1.clone()]));
        let current = &self.roster[self.at].truck;
        let selected = if current.is_empty() { Some(0) } else { self.trucks.iter().position(|t| t.0 == *current).map(|k| k + 1) };
        let ev = ui.list("dragfield.trucks", lr, &rows, &[], selected, true);
        if let Some(k) = ev.clicked.or(ev.activated) {
            self.roster[self.at].truck = if k == 0 { String::new() } else { self.trucks[k - 1].0.clone() };
        }
        let by = r[1] + r[3] - 32.0;
        if ui.button("dragfield.cancel", [r[0] + r[2] - 214.0, by, 96.0, 24.0], &ctx.tr("Cancel"), ButtonStyle::Normal, true) || ui.back {
            ui.back = false;
            return Some(FieldClosed::Cancelled);
        }
        if ui.button("dragfield.start", [r[0] + r[2] - 110.0, by, 96.0, 24.0], &ctx.tr("Start"), ButtonStyle::Primary, true) {
            let known: Vec<String> = self.trucks.iter().map(|t| t.0.clone()).collect();
            return Some(FieldClosed::Start(self.size, self.roster.iter().map(|s| roster_slot(Some(s), Some(&known))).collect()));
        }
        None
    }
}

/// The weekend button's start: the field kept in the settings, and a weekend on `track` with the Races screen's
/// difficulty, weather and laps (bracket passes run the laps: a looped drag or a Parallel race; qualifying is one lap).
pub fn begin(ctx: &mut MenuContext, track: &CatalogTrack, size: usize, roster: Vec<DragEntry>) -> Result<(), String> {
    let s = &mut ctx.data.settings;
    if s.drag_roster_size != size as u32 || s.drag_roster != roster {
        s.drag_roster_size = size as u32;
        s.drag_roster = roster.clone();
        ctx.data.dirty.settings = true;
    }
    let trucks: Vec<String> = ctx.trucks_shown().iter().map(|t| t.file.clone()).collect();
    let player_truck = ctx.player_truck().ok_or_else(|| ctx.tr("No truck is installed."))?;
    let player_name = ctx.data.profiles.current_driver().name.clone();
    let cfg = ctx.race_config.clone();
    let names = ctx.data.settings.ai_names.clone();
    let o = StartWeekend {
        strip: Strip { file: track.key().to_string(), name: track.name.clone() },
        trucks: &trucks,
        player_truck: &player_truck,
        player_name: &player_name,
        size,
        difficulty: cfg.as_ref().map_or(ctx.data.settings.difficulty, |c| c.difficulty),
        weather: cfg.as_ref().and_then(|c| c.weather),
        ai_speed: None,
        laps: cfg.as_ref().map_or(1, |c| c.laps.max(1)),
        ai_names: &names,
        field: None,
        roster: Some(&roster),
    };
    ctx.data.drag_weekend = Some(start_drag_weekend(o, ctx.random)?);
    Ok(())
}
