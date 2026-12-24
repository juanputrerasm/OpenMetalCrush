//! Combat's and Deathmatch's entries of the race adapter, ported from OpenMTM2 `src/game/extensions/race-loader.js`
//! (`COMBAT`, `DEATHMATCH`, `damageColour`): the race data (Deathmatch's spawn spots and each truck's start), the names
//! over the trucks with their hit points in colour, who is out, the finder, the Crash Damage key's action, the HUD's
//! board, messages and sounds, the Winner's Circle's lines, and the state over the network. Kept apart from
//! `race_loader` as `party_race` is; `race_loader` calls these.
//!
//! The board's values and the names' hit points are coloured pieces (`[{ text, color }]`, render/bitmap-text.js):
//! `Piece` here, given beside the plain rows (`CombatHud`).

use super::combat::{combat_from_wire, combat_own_from_wire, combat_own_to_wire, combat_to_wire, OUT_LABEL, WHEEL_NAMES, WRECKED_LABEL};
use super::deathmatch::{
    deathmatch_from_wire, deathmatch_own_from_wire, deathmatch_own_to_wire, deathmatch_to_wire, spawn_spots, start_spots, LevelObject, SpawnKind, SpawnTrack,
    Spot, RESPAWN_PROTECT_S,
};
use super::race_loader::{ExtensionRace, ExtensionResult, Finder, HudMemory, HudRace, HudSound, HudView, PrepareCtx, Tr};
use super::Manifest;
use crate::race_setup::format_race_time;
use serde_json::{json, Value};

/// The modes with an entry here.
pub const MODES: [&str; 2] = ["combat", "deathmatch"];

/// A piece of a coloured value: its text and its colour (`#rrggbb`), none for the panel's own.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub text: String,
    pub color: Option<&'static str>,
}

impl Piece {
    fn plain(text: impl Into<String>) -> Piece {
        Piece { text: text.into(), color: None }
    }
}

/// A share (0 to 1) as a percentage; a lost wheel (-1) as dashes (`percent`).
pub fn percent(share: f64) -> String {
    if share < 0.0 {
        "--".into()
    } else {
        // `Math.round`: half up.
        format!("{}%", (share * 100.0 + 0.5).floor().max(0.0) as i64)
    }
}

/// A share's colour on the board (`damageColour`): green, yellow, orange, red; a lost wheel dark red.
pub fn damage_colour(share: f64) -> &'static str {
    if share < 0.0 {
        "#b0202a"
    } else if share >= 0.6 {
        "#4fe05a"
    } else if share >= 0.35 {
        "#f2d22e"
    } else if share >= 0.15 {
        "#ff8a1e"
    } else {
        "#ff3b30"
    }
}

fn shown(share: f64) -> Vec<Piece> {
    vec![Piece { text: percent(share), color: Some(damage_colour(share)) }]
}

/// A number as JavaScript's `String(n)` writes it.
fn js(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn mode_of(state: &Value) -> &str {
    state.get("mode").and_then(Value::as_str).unwrap_or("")
}

fn truck(state: &Value, i: usize) -> Option<&Value> {
    state.get("trucks").and_then(|t| t.get(i)).filter(|t| t.is_object())
}

fn f(v: Option<&Value>, k: &str) -> f64 {
    v.and_then(|v| v.get(k)).and_then(Value::as_f64).unwrap_or(0.0)
}

fn b(v: Option<&Value>, k: &str) -> bool {
    v.and_then(|v| v.get(k)).and_then(Value::as_bool).unwrap_or(false)
}

fn out_of(state: &Value, i: usize) -> bool {
    state.get("out").and_then(|o| o.get(i)).and_then(Value::as_bool).unwrap_or(false)
}

/// Combat's race data (`COMBAT.prepare`): the track's race, the trucks on the grid.
pub fn prepare_combat(e: &Manifest, ctx: &PrepareCtx<'_>) -> ExtensionRace {
    let s = ctx.settings;
    let text = |k: &str, d: &str| s.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    let simulation = json!({
        "mode": e.id, "laps": ctx.length, "toughness": text("toughness", "normal"), "credits": s.get("credits") != Some(&Value::Bool(false)),
        "startCredits": s.get("startCredits").cloned().unwrap_or(json!(500)), "aggression": text("aggression", "normal"),
    });
    ExtensionRace { id: e.id, dress: json!({ "mode": e.id }), simulation }
}

/// How a track's spawn spots are spread (`spawnKind`): along its course, on its start slots, or at random.
pub fn spawn_kind(race_type: &str) -> SpawnKind {
    match race_type {
        "summit" => SpawnKind::Slots,
        "circuit" | "rally" | "drag" => SpawnKind::Course,
        _ => SpawnKind::Random,
    }
}

/// What Deathmatch reads of the track as it prepares (`ctx.build`, `spawnHeightAt`, `raceType`, `grid`): the course
/// (and a drag strip's other lane), the SIT's grid and the filled one, the level's objects, the drivable ground, the
/// water and the world's side, and each entrant's grid slot.
pub struct DeathmatchTrack<'a> {
    pub race_type: &'a str,
    pub course: &'a [([f64; 3], [f64; 3])],
    pub pro_course: &'a [([f64; 3], [f64; 3])],
    pub sim_grid: &'a [Spot],
    pub grid: &'a [Spot],
    pub boxes: &'a [LevelObject],
    pub height_at: &'a dyn Fn(f64, f64, Option<f64>) -> f64,
    pub water_ft: Option<f64>,
    pub world_ft: f64,
    pub slots: &'a [usize],
}

/// Deathmatch's race data (`DEATHMATCH.prepare`): the spawn spots (the same on every machine for the track), and each
/// entrant's start on one of them, as far apart as they go, by its grid slot (none: the grid's).
pub fn prepare_deathmatch(e: &Manifest, ctx: &PrepareCtx<'_>, t: &DeathmatchTrack<'_>) -> (ExtensionRace, Vec<Option<Spot>>) {
    let slots = if t.grid.is_empty() { t.sim_grid } else { t.grid };
    let first = slots.first().map(|s| s.pos);
    let kind = spawn_kind(t.race_type);
    let mut course: Vec<([f64; 3], [f64; 3])> = Vec::new();
    if kind == SpawnKind::Course {
        course.extend_from_slice(t.course);
        if t.race_type == "drag" {
            course.extend_from_slice(t.pro_course);
        }
    }
    // `(Math.round(x) * 73856093) ^ (Math.round(z) * 19349663)`, in 32-bit integers.
    let seed = first.map_or(1, |p| {
        let r = |v: f64, k: i64| (((v + 0.5).floor() as i64).wrapping_mul(k)) as i32;
        (r(p[0], 73_856_093) ^ r(p[2], 19_349_663)) as u32
    });
    let spots = spawn_spots(&SpawnTrack {
        kind,
        course: &course,
        slots: if kind == SpawnKind::Slots { t.sim_grid } else { slots },
        boxes: t.boxes,
        height_at: t.height_at,
        water_ft: t.water_ft,
        seed,
        world_ft: t.world_ft,
    });
    let count = slots.len().max(t.slots.iter().map(|s| s + 1).max().unwrap_or(0)).max(t.slots.len());
    let starts = start_spots(&spots, count, first);
    let s = ctx.settings;
    let text = |k: &str, d: &str| s.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    let truthy = |k: &str| super::combat::truthy(s.get(k));
    let repairs = truthy("repairs");
    let simulation = json!({
        "mode": e.id, "minutes": ctx.length, "toughness": text("toughness", "normal"), "respawn": s.get("respawn") != Some(&Value::Bool(false)),
        // The computer trucks repair only when repairs are on at all.
        "repairs": repairs, "cpuRepairs": repairs && s.get("cpuRepairs") != Some(&Value::Bool(false)), "aggression": text("aggression", "normal"),
        "helicopter": truthy("helicopter"), "spots": spots.iter().map(Spot::to_value).collect::<Vec<_>>(),
    });
    let per_entrant = (0..ctx.entrants).map(|i| starts.get(t.slots.get(i).copied().unwrap_or(i)).copied()).collect();
    (ExtensionRace { id: e.id, dress: json!({ "mode": e.id }), simulation }, per_entrant)
}

/// The names over the trucks, coloured (`COMBAT.labels`): each name with the truck's hit points; a wrecked truck's name
/// says so on a line under it. `base(i)` the race's own label's lines (none with the names off: no tag).
pub fn label_pieces(state: &Value, count: usize, base: &dyn Fn(usize) -> Option<Vec<String>>) -> Vec<Option<Vec<Vec<Piece>>>> {
    (0..count)
        .map(|i| {
            let label = base(i)?;
            let me = truck(state, i);
            let mut lines: Vec<Vec<Piece>> = label.iter().map(|l| vec![Piece::plain(l.clone())]).collect();
            if out_of(state, i) {
                lines.push(vec![Piece::plain(if b(me, "quit") { OUT_LABEL } else { WRECKED_LABEL })]);
                return Some(lines);
            }
            let Some(me) = me else { return Some(lines) };
            let hp = f(Some(me), "hp");
            if let Some(first) = label.first() {
                lines[0] = vec![Piece::plain(format!("{first} ")), Piece { text: percent(hp), color: Some(damage_colour(hp)) }];
            }
            Some(lines)
        })
        .collect()
}

/// The names over the trucks as plain lines (`labels` without the colours).
pub fn labels(state: &Value, count: usize, base: &dyn Fn(usize) -> Option<Vec<String>>) -> Vec<Option<Vec<String>>> {
    label_pieces(state, count, base).into_iter().map(|l| l.map(|lines| lines.iter().map(|line| line.iter().map(|p| p.text.as_str()).collect()).collect())).collect()
}

/// Whether truck `index` is out (`out`): Combat's wrecks and quits; with Deathmatch's respawns only a truck that left.
pub fn out(state: &Value, index: usize) -> bool {
    if mode_of(state) == "deathmatch" && b(Some(state), "respawn") {
        return b(truck(state, index), "quit");
    }
    out_of(state, index)
}

/// Where truck `index`'s finder points (`finderTarget`): Deathmatch's at the nearest truck still in the fight;
/// Combat's at the checkpoints.
pub fn finder(state: &Value, index: usize, positions: &[Option<[f64; 3]>]) -> Finder {
    if mode_of(state) != "deathmatch" {
        return Finder::Checkpoints;
    }
    let from = positions.get(index).copied().flatten().unwrap_or([0.0; 3]);
    let (mut best, mut best_d) = (None, f64::INFINITY);
    for (i, p) in positions.iter().enumerate() {
        let Some(p) = p.filter(|_| i != index && !out_of(state, i)) else { continue };
        let d = (p[0] - from[0]).hypot(p[2] - from[2]);
        if d < best_d {
            best_d = d;
            best = Some(p);
        }
    }
    best.map_or(Finder::Hidden, Finder::At)
}

/// What the Crash Damage key does (`keyAction`): `(action, message)`.
pub fn key_action(state: Option<&Value>, index: usize) -> (Option<&'static str>, Option<&'static str>) {
    let Some(state) = state else { return (None, None) };
    let me = truck(state, index);
    if me.is_none() || b(me, "wrecked") || b(me, "quit") {
        return (None, None);
    }
    if mode_of(state) == "deathmatch" && !b(Some(state), "repairs") {
        return (None, Some("No repairs: they are off in Options"));
    }
    if !b(Some(state), "credits") {
        return (None, Some("No repairs: credits are off in Options"));
    }
    if f(me, "cost") <= 0.0 {
        if b(me, "partsOff") {
            return (Some("repair"), None);
        }
        return (None, Some("Your truck needs no repair"));
    }
    if f(me, "credits") <= 0.0 {
        return (None, Some("Not enough credits to repair"));
    }
    (Some("repair"), None)
}

/// The board with its coloured values, the messages and sounds, the trucks whose dents come out (a repair, a truck
/// back whole), and whether the watched truck crawls (the memory `crawl`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CombatHud {
    pub view: HudView,
    pub pieces: Option<Vec<Vec<Vec<Piece>>>>,
    pub repaired: Vec<usize>,
    pub crawl: bool,
}

fn name_of(t: Tr<'_>, names: &[String], watched: usize, index: usize) -> String {
    if index == watched {
        t("You", &[])
    } else {
        names.get(index).cloned().unwrap_or_default()
    }
}

fn wheels_cell(me: &Value) -> Vec<Piece> {
    let mut out = Vec::new();
    for w in 0..4 {
        let share = me.get("wheels").and_then(|a| a.get(w)).and_then(Value::as_f64).unwrap_or(0.0);
        if w > 0 {
            out.push(Piece::plain(" "));
        }
        out.push(Piece { text: percent(share), color: Some(damage_colour(share)) });
    }
    out
}

fn cell(text: impl Into<String>) -> Vec<Piece> {
    vec![Piece::plain(text)]
}

/// The HUD (`COMBAT.hud`, `DEATHMATCH.hud`): `previous` the memory of the last frame, `crawl` its crawl.
pub fn hud(state: &Value, race: &HudRace, names: &[String], t: Tr<'_>, watched: usize, previous: &HudMemory, crawl_before: bool) -> CombatHud {
    let dm = mode_of(state) == "deathmatch";
    let (mut flashes, mut sounds, mut repaired) = (Vec::new(), Vec::new(), Vec::new());
    let mut phase = previous.phase;
    let name = |i: usize| name_of(t, names, watched, i);
    let wheel = |w: usize| t(WHEEL_NAMES.get(w).copied().unwrap_or(""), &[]);
    let credits_on = b(Some(state), "credits");
    let repairs_on = b(Some(state), "repairs");
    let respawn_on = b(Some(state), "respawn");
    let over = b(Some(state), "over");
    let left = state.get("left").and_then(Value::as_f64).unwrap_or(0.0);
    if phase.is_none() {
        flashes.push(if dm {
            if repairs_on {
                t("Deathmatch! Wreck as many trucks as you can. X repairs, with the credits you earn by attacking.", &[])
            } else {
                t("Deathmatch! Wreck as many trucks as you can. Wrecking yourself costs a wreck.", &[])
            }
        } else if credits_on {
            let credits = js(f(truck(state, watched), "credits"));
            t("Combat! Wreck the others and win the race. X repairs, with the credits you earn (<<1>>).", &[&credits])
        } else {
            t("Combat! Wreck the others and win the race.", &[])
        });
        phase = Some("started");
    }
    if dm && phase == Some("started") && left <= 60.0 && left > 0.0 && !over {
        flashes.push(t("One minute left!", &[]));
        phase = Some("minute");
    }
    let seen = previous.events;
    for e in state.get("log").and_then(Value::as_array).map_or(&[][..], |a| a.as_slice()) {
        let id = e.get("id").and_then(Value::as_f64).unwrap_or(0.0) as i64;
        if id <= seen {
            continue;
        }
        let who = e.get("truck").and_then(Value::as_f64).unwrap_or(-1.0);
        let by = e.get("by").and_then(Value::as_f64).unwrap_or(-1.0);
        let (truck_i, by_i) = (who.max(0.0) as usize, by.max(0.0) as usize);
        let mine = who >= 0.0 && truck_i == watched;
        match e.get("kind").and_then(Value::as_str).unwrap_or("") {
            "repair" => {
                repaired.push(truck_i);
                let spent = f(Some(e), "spent");
                if mine && spent > 0.0 {
                    flashes.push(t("Repaired for <<1>> credits", &[&js(spent)]));
                }
            }
            // Back whole: its dents come out too.
            "revive" if dm => {
                repaired.push(truck_i);
                if mine {
                    flashes.push(t("You're back! Protected for <<1>> seconds.", &[&js(RESPAWN_PROTECT_S)]));
                }
            }
            "wheel" => {
                let w = e.get("wheel").and_then(Value::as_f64).unwrap_or(0.0) as usize;
                flashes.push(if mine { t("You lost your <<1>> wheel!", &[&wheel(w)]) } else { t("<<1>> lost its <<2>> wheel!", &[&name(truck_i), &wheel(w)]) });
                let me = truck(state, truck_i);
                let bare = me.and_then(|m| m.get("wheels")).and_then(Value::as_array).is_some_and(|w| w.iter().all(|x| x.as_f64().unwrap_or(0.0) < 0.0));
                if (!dm || repairs_on) && mine && me.is_some() && !b(me, "wrecked") && bare {
                    flashes.push(t("No wheels left: X puts one back on", &[]));
                }
            }
            "wreck" if dm => {
                if by >= 0.0 {
                    sounds.push(HudSound { kind: "yeehaw", truck: by_i });
                    flashes.push(if mine {
                        t("<<1>> wrecked you!", &[&name(by_i)])
                    } else if by_i == watched {
                        t("You wrecked <<1>>! +1", &[&name(truck_i)])
                    } else {
                        t("<<1>> wrecked <<2>>!", &[&name(by_i), &name(truck_i)])
                    });
                } else {
                    flashes.push(if mine { t("You wrecked yourself! -1", &[]) } else { t("<<1>> wrecked itself! -1", &[&name(truck_i)]) });
                }
                if mine && !respawn_on {
                    flashes.push(t("You're out. Left and Right: watch another truck.", &[]));
                }
            }
            "wreck" => {
                if by >= 0.0 {
                    sounds.push(HudSound { kind: "yeehaw", truck: by_i });
                }
                flashes.push(match (mine, by >= 0.0) {
                    (true, true) => t("<<1>> wrecked you! Left and Right: watch another truck.", &[&name(by_i)]),
                    (true, false) => t("You're wrecked! Left and Right: watch another truck.", &[]),
                    (false, true) => t("<<1>> wrecked <<2>>!", &[&name(by_i), &name(truck_i)]),
                    (false, false) => t("<<1>> is wrecked!", &[&name(truck_i)]),
                });
            }
            "quit" if mine => flashes.push(t("You left the fight. Left and Right: watch another truck.", &[])),
            _ => {}
        }
    }
    let winner = state.get("winner").and_then(Value::as_f64).unwrap_or(-1.0);
    if over && phase != Some("over") {
        if winner >= 0.0 {
            let w = winner as usize;
            if dm {
                let score = js(state.get("scores").and_then(|s| s.get(w)).and_then(Value::as_f64).unwrap_or(0.0));
                flashes.push(if w == watched { t("You win with a score of <<1>>!", &[&score]) } else { t("<<1>> wins with a score of <<2>>!", &[&name(w), &score]) });
            } else {
                flashes.push(if w == watched { t("Last truck standing: you win!", &[]) } else { t("<<1>> is the last truck standing!", &[&name(w)]) });
            }
        }
        phase = Some("over");
    }
    // A dead engine or gearbox is told once: the truck crawls on.
    let watched_truck = truck(state, watched);
    let crawl = watched_truck.is_some_and(|w| !b(Some(w), "wrecked") && (f(Some(w), "engine") <= 0.0 || f(Some(w), "gearbox") <= 0.0));
    if crawl && !crawl_before {
        flashes.push(if !dm {
            t("Your truck is crawling: reach the checkpoints for credits and repair it", &[])
        } else if repairs_on {
            t("Your truck is crawling: repair it with X", &[])
        } else {
            t("Your truck is crawling", &[])
        });
    }
    let events = state.get("events").and_then(Value::as_f64).map_or(seen, |e| e as i64);
    let mut memory = previous.clone();
    memory.events = events;
    memory.phase = phase;
    let done = |rows: Option<Vec<Vec<Vec<Piece>>>>, flashes, sounds, repaired| CombatHud {
        view: HudView {
            rows: rows.as_ref().map(|r| r.iter().map(|row| row.iter().map(|c| c.iter().map(|p| p.text.as_str()).collect()).collect()).collect()),
            flashes,
            sounds,
            memory: memory.clone(),
        },
        pieces: rows,
        repaired,
        crawl,
    };
    let Some(mine) = watched_truck else { return done(None, flashes, sounds, repaired) };
    if race.trucks.is_empty() {
        return done(None, flashes, sounds, repaired);
    }
    let me = race.trucks.get(watched).copied().unwrap_or_default();
    let n = race.trucks.len();
    let blank = || vec![cell(""), cell("")];
    let mut rows: Vec<Vec<Vec<Piece>>> = Vec::new();
    if dm {
        let score = state.get("scores").and_then(|s| s.get(watched)).and_then(Value::as_f64).unwrap_or(0.0);
        let selfw = state.get("selfWrecks").and_then(|s| s.get(watched)).and_then(Value::as_f64).unwrap_or(0.0);
        let back = state.get("respawnIn").and_then(|s| s.get(watched)).and_then(Value::as_f64);
        let safe = state.get("protected").and_then(|s| s.get(watched)).and_then(Value::as_f64).unwrap_or(0.0);
        rows.push(vec![cell(t("Time Remaining:", &[])), cell(format_race_time(left))]);
        rows.push(vec![cell(t("Score:", &[])), cell(js(score))]);
        rows.push(vec![cell(t("Wrecks:", &[])), cell(format!("{} (-{})", js(f(Some(mine), "wrecks")), js(selfw)))]);
        rows.push(vec![cell(t("Place:", &[])), cell(format!("{}/{n}", me.place))]);
        rows.push(blank());
        let truck_cell = if b(Some(mine), "wrecked") {
            let text = match back {
                Some(s) => t("Back in <<1>>", &[&js(s.ceil())]),
                None => t("Wrecked", &[]),
            };
            vec![Piece { text, color: Some(damage_colour(-1.0)) }]
        } else if safe > 0.0 {
            vec![Piece { text: t("Protected", &[]), color: Some("#7fd0ff") }]
        } else {
            shown(f(Some(mine), "hp"))
        };
        rows.push(vec![cell(t("Truck:", &[])), truck_cell]);
        rows.push(vec![cell(t("Engine:", &[])), shown(f(Some(mine), "engine"))]);
        rows.push(vec![cell(t("Gearbox:", &[])), shown(f(Some(mine), "gearbox"))]);
        rows.push(vec![cell(t("Wheels:", &[])), wheels_cell(mine)]);
        rows.push(blank());
        rows.push(vec![cell(t("Credits:", &[])), cell(js(f(Some(mine), "credits")))]);
        if repairs_on {
            let cost = f(Some(mine), "cost");
            rows.push(vec![cell(t("Repair (X):", &[])), cell(if cost > 0.0 { js(cost) } else { "-".into() })]);
        }
        // The Helicopter key: off, or when it may be called (stuck, no one attacking).
        if b(Some(state), "helicopter") && !b(Some(mine), "wrecked") {
            let heli = state.get("heli").and_then(|h| h.get(watched));
            let value = match heli.and_then(Value::as_str) {
                None if heli.is_some_and(Value::is_null) => vec![Piece { text: t("Ready", &[]), color: Some(damage_colour(1.0)) }],
                Some("attacked") => vec![Piece { text: t("Under attack", &[]), color: Some(damage_colour(0.1)) }],
                _ => cell(t("When stuck", &[])),
            };
            rows.push(vec![cell(t("Helicopter (H):", &[])), value]);
        }
    } else {
        rows.push(vec![cell(t("Lap:", &[])), cell(format_race_time(me.lap_time))]);
        rows.push(vec![cell(t("Best:", &[])), cell(format_race_time(me.best))]);
        rows.push(vec![cell(t("Place:", &[])), cell(format!("{} {}/{}", t("[lap count]Lap:", &[]), me.lap.min(race.laps), race.laps)), cell(format!("{}/{n}", me.place))]);
        rows.push(blank());
        let truck_cell = if b(Some(mine), "wrecked") { vec![Piece { text: t("Wrecked", &[]), color: Some(damage_colour(-1.0)) }] } else { shown(f(Some(mine), "hp")) };
        rows.push(vec![cell(t("Truck:", &[])), truck_cell]);
        rows.push(vec![cell(t("Engine:", &[])), shown(f(Some(mine), "engine"))]);
        rows.push(vec![cell(t("Gearbox:", &[])), shown(f(Some(mine), "gearbox"))]);
        // The four wheels, front right to rear left, each in its own colour.
        rows.push(vec![cell(t("Wheels:", &[])), wheels_cell(mine)]);
        if credits_on {
            let cost = f(Some(mine), "cost");
            rows.push(blank());
            rows.push(vec![cell(t("Credits:", &[])), cell(js(f(Some(mine), "credits")))]);
            rows.push(vec![cell(t("Repair (X):", &[])), cell(if cost > 0.0 { js(cost) } else { "-".into() })]);
        }
    }
    done(Some(rows), flashes, sounds, repaired)
}

/// The Winner's Circle's lines (`DEATHMATCH.result`): the score as the Points column shows it, and for the player its
/// parts and the damage dealt.
pub fn result(state: &Value, index: usize, t: Tr<'_>) -> Option<ExtensionResult> {
    if mode_of(state) != "deathmatch" {
        return None;
    }
    let at = |k: &str| state.get(k).and_then(|a| a.get(index)).and_then(Value::as_f64).unwrap_or(0.0);
    let me = truck(state, index);
    let detail = if index != 0 {
        Vec::new()
    } else {
        vec![
            format!("{} {}", t("Wrecks:", &[]), js(f(me, "wrecks"))),
            format!("{} {}", t("Wrecked yourself:", &[]), js(at("selfWrecks"))),
            format!("{} {}", t("Times wrecked:", &[]), js(at("deaths"))),
            format!("{} {}", t("Damage dealt:", &[]), js((f(me, "dealt") + 0.5).floor())),
        ]
    };
    Some(ExtensionResult { score_text: Some(js(at("scores"))), detail })
}

/// The Winner's Circle time (`resultTime`): Deathmatch's round; Combat's each truck's own.
pub fn result_time(id: &str, length: u32) -> Option<f64> {
    (id == "deathmatch").then_some(f64::from(length) * 60.0)
}

/// The owner's state over the network and back (`toWire`, `fromWire`).
pub fn to_wire(id: &str, state: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Option<Value> {
    match id {
        "combat" => Some(combat_to_wire(state, vehicle_of)),
        "deathmatch" => Some(deathmatch_to_wire(state, vehicle_of)),
        _ => None,
    }
}
pub fn from_wire(id: &str, data: &Value, local_of: &dyn Fn(u32) -> Option<usize>) -> Option<Value> {
    match id {
        "combat" => Some(combat_from_wire(data, local_of)),
        "deathmatch" => Some(deathmatch_from_wire(data, local_of)),
        _ => None,
    }
}

/// Each machine's own trucks over the network and back (`ownToWire`, `ownFromWire`).
pub fn own_to_wire(id: &str, state: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Option<Value> {
    match id {
        "combat" => Some(combat_own_to_wire(state, vehicle_of)),
        "deathmatch" => Some(deathmatch_own_to_wire(state, vehicle_of)),
        _ => None,
    }
}
pub fn own_from_wire(id: &str, data: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Option<Value> {
    match id {
        "combat" => Some(combat_own_from_wire(data, local_of, count)),
        "deathmatch" => Some(deathmatch_own_from_wire(data, local_of, count)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::combat::{combat_truck_view, create_combat, credit_damage, CombatOptions};
    use crate::extensions::deathmatch::{start_spots, DM_REWARDS, SPAWN_RANDOM_COUNT};
    use crate::extensions::extension_by_id;
    use serde_json::Map;

    fn tr(tag: &str, args: &[&str]) -> String {
        crate::strings::fill(tag, args)
    }
    fn names() -> Vec<String> {
        vec!["Me".into(), "Bob".into()]
    }
    fn race2() -> HudRace {
        use crate::extensions::race_loader::HudRaceTruck;
        HudRace { laps: 3, trucks: vec![HudRaceTruck { place: 1, lap: 1, ..Default::default() }, HudRaceTruck { place: 2, lap: 1, ..Default::default() }], ..Default::default() }
    }
    fn cell_of<'a>(h: &'a CombatHud, label: &str) -> Option<&'a Vec<Piece>> {
        h.pieces.as_ref()?.iter().find(|r| r[0][0].text == label).map(|r| &r[1])
    }
    fn text_of(h: &CombatHud, label: &str) -> Option<String> {
        h.view.rows.as_ref()?.iter().find(|r| r[0] == label).map(|r| r[1].clone())
    }

    // tests/combat.test.mjs "the HUD tells the truck's state, a wheel lost and a wreck; X repairs when it can"
    #[test]
    fn combats_hud_labels_and_key() {
        let mut c = create_combat(2, CombatOptions::default());
        let state = json!({
            "mode": "combat", "credits": true, "trucks": [combat_truck_view(&c, 0), combat_truck_view(&c, 1)],
            "log": [{ "id": 1, "kind": "wheel", "truck": 1, "wheel": 2, "by": 0 }, { "id": 2, "kind": "wreck", "truck": 1, "by": 0 }], "events": 2, "out": [false, true],
        });
        let h = hud(&state, &race2(), &names(), &tr, 0, &HudMemory::default(), false);
        assert!(text_of(&h, "Engine:").is_some());
        assert_eq!(cell_of(&h, "Engine:").unwrap(), &vec![Piece { text: "100%".into(), color: Some("#4fe05a") }]);
        let rows = h.view.rows.as_ref().unwrap();
        let credits = rows.iter().position(|r| r[0] == "Credits:").unwrap();
        assert_eq!(rows[credits - 1], vec![String::new(), String::new()]);
        assert!(h.view.flashes.iter().any(|f| f.contains("lost its rear right wheel")));
        assert!(h.view.flashes.iter().any(|f| f == "You wrecked Bob!"), "{:?}", h.view.flashes);
        assert_eq!(h.view.sounds, vec![HudSound { kind: "yeehaw", truck: 0 }]);
        assert!(out(&state, 1));
        assert!(!out(&state, 0));
        assert_eq!(key_action(Some(&state), 0), (None, Some("Your truck needs no repair")));
        c.trucks[0].global = 500.0;
        let hurt = json!({ "mode": "combat", "credits": true, "trucks": [combat_truck_view(&c, 0)] });
        assert_eq!(key_action(Some(&hurt), 0), (Some("repair"), None));
        let base = |i: usize| Some(vec![names()[i].clone()]);
        let l = label_pieces(&state, 2, &base);
        assert_eq!(l[0], Some(vec![vec![Piece::plain("Me "), Piece { text: "100%".into(), color: Some("#4fe05a") }]]));
        assert_eq!(labels(&state, 2, &base)[1], Some(vec!["Bob".to_string(), "Wrecked".to_string()]));
    }

    fn dm_state(c: &crate::extensions::combat::Combat, extra: Value) -> Value {
        let mut s = json!({
            "mode": "deathmatch", "credits": true, "repairs": false, "respawn": true, "left": 200, "trucks": [combat_truck_view(c, 0), combat_truck_view(c, 1)],
            "scores": [0, 0], "selfWrecks": [0, 0], "deaths": [0, 0], "respawns": [0, 0], "respawnIn": [null, null], "protected": [0, 0],
            "log": [], "events": 0, "out": [false, false], "over": false, "winner": -1,
        });
        for (k, v) in extra.as_object().unwrap() {
            s[k] = v.clone();
        }
        s
    }

    // tests/deathmatch.test.mjs "the HUD: time, score and place, the truck's state, credits; every wreck told, a wreck of
    // its own as -1; repairs off by default"
    #[test]
    fn deathmatchs_hud() {
        let mut c = create_combat(2, CombatOptions { start_credits: 0.0, rewards: DM_REWARDS, ..Default::default() });
        credit_damage(&mut c, 0, 80.0, true);
        let state = dm_state(&c, json!({
            "scores": [1, -1], "selfWrecks": [0, 1], "deaths": [0, 2], "out": [false, true], "respawnIn": [null, 3.2],
            "log": [{ "id": 1, "kind": "wreck", "truck": 1, "by": 0 }, { "id": 2, "kind": "revive", "truck": 1 }, { "id": 3, "kind": "wreck", "truck": 1, "by": -1 }], "events": 3,
        }));
        let fmt = |s: f64| format_race_time(s);
        let h = hud(&state, &race2(), &names(), &tr, 0, &HudMemory::default(), false);
        assert_eq!(text_of(&h, "Time Remaining:"), Some(fmt(200.0)));
        assert_eq!(text_of(&h, "Score:"), Some("1".into()));
        assert_eq!(text_of(&h, "Place:"), Some("1/2".into()));
        assert_eq!(text_of(&h, "Credits:"), Some((80 + 250).to_string()));
        assert_eq!(text_of(&h, "Repair (X):"), None, "no repair cost with repairs off");
        assert!(h.view.flashes.contains(&"You wrecked Bob! +1".to_string()));
        assert!(h.view.flashes.contains(&"Bob wrecked itself! -1".to_string()));
        assert_eq!(h.view.sounds, vec![HudSound { kind: "yeehaw", truck: 0 }]);
        assert_eq!(h.repaired, vec![1], "a truck back whole loses its dents");
        let mut wrecked = state.clone();
        wrecked["trucks"][1]["wrecked"] = json!(true);
        let bob = hud(&wrecked, &race2(), &names(), &tr, 1, &HudMemory { events: 3, phase: Some("started") }, false);
        assert_eq!(cell_of(&bob, "Truck:").unwrap()[0].text, "Back in 4");
        assert!(!out(&state, 1));
        let mut no_respawn = state.clone();
        no_respawn["respawn"] = json!(false);
        assert!(out(&no_respawn, 1), "without respawns a wreck is out");
        c.trucks[0].global = 500.0;
        let hurt = dm_state(&c, json!({}));
        assert_eq!(key_action(Some(&hurt), 0), (None, Some("No repairs: they are off in Options")));
        let mut with = hurt.clone();
        with["repairs"] = json!(true);
        assert_eq!(key_action(Some(&with), 0), (Some("repair"), None));
        let r = hud(&with, &race2(), &names(), &tr, 0, &HudMemory::default(), false);
        assert!(text_of(&r, "Repair (X):").is_some());
        assert!(text_of(&r, "Helicopter (H):").is_none());
        let mut heli = hurt.clone();
        heli["helicopter"] = json!(true);
        heli["heli"] = json!([null, "moving"]);
        assert_eq!(cell_of(&hud(&heli, &race2(), &names(), &tr, 0, &HudMemory::default(), false), "Helicopter (H):").unwrap()[0].text, "Ready");
        heli["heli"] = json!(["attacked", null]);
        assert_eq!(cell_of(&hud(&heli, &race2(), &names(), &tr, 0, &HudMemory::default(), false), "Helicopter (H):").unwrap()[0].text, "Under attack");
        let mut late = hurt.clone();
        late["left"] = json!(50);
        assert!(hud(&late, &race2(), &names(), &tr, 0, &HudMemory { events: 0, phase: Some("started") }, false).view.flashes.contains(&"One minute left!".to_string()));
        let mut over = hurt.clone();
        over["over"] = json!(true);
        over["winner"] = json!(1);
        over["scores"] = json!([0, 4]);
        assert!(hud(&over, &race2(), &names(), &tr, 0, &HudMemory { events: 0, phase: Some("minute") }, false).view.flashes.contains(&"Bob wins with a score of 4!".to_string()));
    }

    // tests/deathmatch.test.mjs "the results: the score in the Points column, its parts and the damage dealt under the
    // table"
    #[test]
    fn deathmatchs_results() {
        let mut c = create_combat(2, CombatOptions { start_credits: 0.0, rewards: DM_REWARDS, ..Default::default() });
        credit_damage(&mut c, 0, 432.4, true);
        credit_damage(&mut c, 0, 0.0, true);
        let state = dm_state(&c, json!({ "scores": [1, 0], "selfWrecks": [1, 0], "deaths": [3, 2] }));
        let mine = result(&state, 0, &tr).unwrap();
        assert_eq!(mine.score_text.as_deref(), Some("1"));
        assert_eq!(mine.detail, vec!["Wrecks: 2", "Wrecked yourself: 1", "Times wrecked: 3", "Damage dealt: 432"]);
        assert!(result(&state, 1, &tr).unwrap().detail.is_empty());
    }

    // tests/deathmatch.test.mjs "the race data: the spawn spots go to the simulation, and each truck starts on its own by
    // its grid slot"
    #[test]
    fn deathmatchs_race_data() {
        let e = extension_by_id("deathmatch").unwrap();
        let course = [([1000.0, 20.0, 1000.0], [1000.0, 20.0, 3000.0])];
        let grid: Vec<Spot> = (0..4).map(|k| Spot { pos: [1000.0 + k as f64 * 10.0, 26.0, 1000.0], heading: 0.0 }).collect();
        let flat = |_: f64, _: f64, _: Option<f64>| 20.0;
        let settings: Map<String, Value> = crate::extension_settings::settings_for_extension(&Map::new(), "deathmatch");
        let dm = |race_type: &str, sim_grid: &[Spot], grid: &[Spot], settings: &Map<String, Value>| {
            let t = DeathmatchTrack { race_type, course: &course, pro_course: &[], sim_grid, grid, boxes: &[], height_at: &flat, water_ft: None, world_ft: 8192.0, slots: &[2, 0] };
            prepare_deathmatch(e, &PrepareCtx { entrants: 2, length: 7, settings, picks: None }, &t)
        };
        let (prepared, starts) = dm("circuit", &grid, &grid, &settings);
        let sim = &prepared.simulation;
        assert_eq!(sim["mode"], json!("deathmatch"));
        assert_eq!(sim["minutes"], json!(7));
        assert_eq!(sim["respawn"], json!(true));
        assert_eq!(sim["repairs"], json!(false));
        assert_eq!(sim["cpuRepairs"], json!(false), "no computer repairs with repairs off");
        assert_eq!(sim["helicopter"], json!(false));
        let mut on = settings.clone();
        on.insert("repairs".into(), json!(true));
        assert_eq!(dm("circuit", &grid, &grid, &on).0.simulation["cpuRepairs"], json!(true));
        let spots: Vec<Spot> = sim["spots"].as_array().unwrap().iter().filter_map(Spot::of_value).collect();
        assert!(spots.len() >= 10 && spots.iter().all(|s| s.pos[0] == 1000.0), "along the course");
        let all = start_spots(&spots, 4, Some(grid[0].pos));
        assert_eq!(starts[0], Some(all[2]));
        assert_eq!(starts[1], Some(all[0]));
        assert!((starts[0].unwrap().pos[2] - starts[1].unwrap().pos[2]).abs() > 500.0, "spread out, not on the grid");
        assert_eq!(dm("summit", &grid, &grid, &settings).0.simulation["spots"].as_array().unwrap().len(), 4);
        assert_eq!(dm("freeroam", &grid[..1], &grid[..1], &settings).0.simulation["spots"].as_array().unwrap().len(), SPAWN_RANDOM_COUNT);
    }
}
