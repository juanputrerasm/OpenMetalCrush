//! The drag weekend in progress, ported from OpenMTM2 `src/app/drag-weekend.js` (its cases from
//! `tests/drag-weekend.test.mjs`): the event (`drag_event`) with what its passes are run with, the strip, the
//! difficulty and the weather. It hosts the event: it picks the field, says who takes the strip for each pass and
//! hands the pass's results back to the event. It lives for the session only (OpenMTM2's `context.dragWeekend`).
//!
//! Pure: the menus turn a pass into a race request and the app hands the race's rows back.

use crate::drag_event::{close_qualifying, create_drag_event, current_pairing, record_pass, stage_depth, DragEvent, FieldEntry, How, Outcome, PassTime, Personality, Phase, QualifyPass, Strip};
use crate::race_setup::{cpu_names, CPU_NAME_MAX};
use crate::settings::DragEntry;

/// The lanes.
pub const LEFT: usize = 0;
pub const RIGHT: usize = 1;

/// The weekend under way.
#[derive(Debug, Clone, PartialEq)]
pub struct DragWeekend {
    pub event: DragEvent,
    pub difficulty: u32,
    /// `None`: Random.
    pub weather: Option<u32>,
    pub ai_speed: Option<f64>,
    /// The bracket passes' laps (a looped drag or a Parallel race); qualifying is one lap.
    pub laps: u32,
    /// A tournament's drag event (`app/tournament.js`): its points go to the tournament.
    pub tournament: bool,
    /// The passes run so far; a pass's results are taken once, for the pass asked for last (`seen`).
    pub passes: u32,
    seen: Option<u32>,
}

/// What a weekend is started with. `trucks` are the catalogue's files, not hidden.
pub struct StartWeekend<'a> {
    pub strip: Strip,
    pub trucks: &'a [String],
    pub player_truck: &'a str,
    pub player_name: &'a str,
    pub size: usize,
    pub difficulty: u32,
    pub weather: Option<u32>,
    pub ai_speed: Option<f64>,
    pub laps: u32,
    /// The Computer drivers' names (Options, Game; `settings.aiNames`).
    pub ai_names: &'a [String],
    /// A tournament's own drivers: they keep their trucks and are given a personality each.
    pub field: Option<Vec<FieldEntry>>,
    /// The Drag weekend dialog's roster (`settings.dragRoster`).
    pub roster: Option<&'a [DragEntry]>,
}

/// One roster place, tidied: a name of up to `CPU_NAME_MAX` characters and a truck in the catalogue, either "" for the
/// default.
pub fn roster_slot(entry: Option<&DragEntry>, known: Option<&[String]>) -> DragEntry {
    let name: String = entry.map(|e| e.name.trim().chars().take(CPU_NAME_MAX).collect()).unwrap_or_default();
    let truck = entry.map(|e| e.truck.clone()).filter(|t| known.is_none_or(|k| k.contains(t))).unwrap_or_default();
    DragEntry { name, truck }
}

fn draw(n: usize, random: &mut dyn FnMut() -> f64) -> usize {
    ((random() * n as f64).floor() as usize).min(n.saturating_sub(1))
}

/// Start a weekend with `size` drivers (2 to 16): the player in their truck, and computer drivers in trucks drawn
/// from `trucks`, each with a personality drawn for the weekend. The roster names the computer drivers in order: a
/// blank name is the Computer drivers' name for that place, a blank or unknown truck one drawn at random from those
/// nobody picked.
pub fn start_drag_weekend(o: StartWeekend, random: &mut dyn FnMut() -> f64) -> Result<DragWeekend, String> {
    let slots: Vec<DragEntry> = (0..o.size.saturating_sub(1)).map(|i| roster_slot(o.roster.and_then(|r| r.get(i)), Some(o.trucks))).collect();
    let picked: Vec<&String> = slots.iter().map(|s| &s.truck).filter(|t| !t.is_empty()).collect();
    let mut others: Vec<String> = o.trucks.iter().filter(|t| t.as_str() != o.player_truck && !picked.contains(t)).cloned().collect();
    for i in (1..others.len()).rev() {
        let j = draw(i + 1, random);
        others.swap(i, j);
    }
    let kinds = Personality::ALL;
    let field: Vec<FieldEntry> = match o.field {
        Some(given) => given.into_iter().map(|d| if d.player { d } else { FieldEntry { personality: Some(kinds[draw(kinds.len(), random)]), ..d } }).collect(),
        None => {
            let names = cpu_names(&o.ai_names.iter().map(|n| Some(n.clone())).collect::<Vec<_>>());
            let mut field = vec![FieldEntry { name: o.player_name.to_string(), truck: o.player_truck.to_string(), player: true, personality: None }];
            let mut drawn = 0;
            for (i, slot) in slots.iter().enumerate() {
                // Past the game's eight names a second round of them is numbered.
                let name = if slot.name.is_empty() { format!("{}{}", names[i % names.len()], if i >= names.len() { " II" } else { "" }) } else { slot.name.clone() };
                let truck = if slot.truck.is_empty() {
                    let t = others.get(drawn % others.len().max(1)).or(o.trucks.first()).cloned().unwrap_or_default();
                    drawn += 1;
                    t
                } else {
                    slot.truck.clone()
                };
                field.push(FieldEntry { name, truck, player: false, personality: Some(kinds[draw(kinds.len(), random)]) });
            }
            field
        }
    };
    Ok(DragWeekend {
        event: create_drag_event(o.strip, &field)?,
        difficulty: o.difficulty,
        weather: o.weather,
        ai_speed: o.ai_speed,
        laps: o.laps.max(1),
        tournament: false,
        passes: 0,
        seen: None,
    })
}

/// Who takes the strip for a pass: `slot` the lane, `driver` the event's driver (`None` for the measurement truck),
/// a computer driver's launch and how deep it stages.
#[derive(Debug, Clone, PartialEq)]
pub struct PassEntrant {
    pub name: String,
    pub file: String,
    pub player: bool,
    pub slot: usize,
    pub driver: Option<usize>,
    pub launch: Option<f64>,
    pub stage_depth: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassKind {
    Qualify,
    Pairing,
}

/// A pass as the race runs it: which one, and who is in which lane, the truck the camera rides first.
#[derive(Debug, Clone, PartialEq)]
pub struct DragPass {
    pub kind: PassKind,
    /// The weekend's pass number, so its results are taken once.
    pub number: u32,
    pub entrants: Vec<PassEntrant>,
}

/// Who takes the strip for the weekend's next pass, the truck the camera rides first. Qualifying is the player alone
/// in `lane`, with the measurement truck beside them: a plain computer truck that leaves on the green, whose time is
/// the weekend's baseline. A pairing runs in the lanes the event holds, its computer drivers with the launches it
/// rolled.
pub fn pass_entrants(weekend: &DragWeekend, lane: usize) -> Vec<PassEntrant> {
    let event = &weekend.event;
    let entrant = |driver: usize, slot: usize, launch: Option<f64>| {
        let d = &event.drivers[driver];
        PassEntrant { name: d.name.clone(), file: d.truck.clone(), player: d.player, slot, driver: Some(driver), launch: if d.player { None } else { launch }, stage_depth: stage_depth(d.personality) }
    };
    if event.phase == Phase::Qualifying {
        let lane = lane.min(1);
        return vec![
            entrant(0, lane, None),
            PassEntrant { name: "Pace".into(), file: event.drivers[1].truck.clone(), player: false, slot: 1 - lane, driver: None, launch: Some(0.0), stage_depth: None },
        ];
    }
    let Some(p) = current_pairing(event) else { return Vec::new() };
    let lanes = p.lanes.unwrap_or([LEFT, RIGHT]);
    let mut entrants: Vec<PassEntrant> = (0..2).map(|slot| entrant(p.drivers[slot], lanes[slot], p.launch[slot])).collect();
    entrants.sort_by_key(|e| !e.player);
    entrants
}

/// The weekend's next pass, numbered. `lane` is the player's in qualifying.
pub fn next_pass(weekend: &mut DragWeekend, lane: usize) -> DragPass {
    weekend.passes += 1;
    let kind = if weekend.event.phase == Phase::Qualifying { PassKind::Qualify } else { PassKind::Pairing };
    DragPass { kind, number: weekend.passes, entrants: pass_entrants(weekend, lane) }
}

/// What one truck made of a pass: its driver in the event (`None` the measurement truck), its lane, its elapsed time
/// and its code (the drag race's `OUT`: 95 a re-run, 96 and up out; `None` a clean run).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PassResult {
    pub driver: Option<usize>,
    pub lane: usize,
    pub et: Option<f64>,
    pub code: Option<u32>,
}

/// What taking a pass came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    Qualified,
    Pairing(Outcome),
}

/// Take a pass's results from the race, once. `None` when there was nothing to take.
pub fn take_pass(weekend: &mut DragWeekend, kind: PassKind, number: u32, results: &[PassResult], random: &mut dyn FnMut() -> f64) -> Option<Taken> {
    if weekend.seen == Some(number) {
        return None;
    }
    weekend.seen = Some(number);
    let event = &mut weekend.event;
    let of = |driver: Option<usize>| results.iter().find(|r| r.driver == driver).copied();
    if kind == PassKind::Qualify && event.phase == Phase::Qualifying {
        let mine = of(Some(0));
        let pass = QualifyPass { et: mine.and_then(|m| m.et), out: mine.is_none_or(|m| m.code.is_some()), lane: mine.map(|m| m.lane) };
        close_qualifying(event, &[Some(pass)], of(None).and_then(|m| m.et), random).ok()?;
        return Some(Taken::Qualified);
    }
    if kind != PassKind::Pairing {
        return None;
    }
    let p = current_pairing(event)?;
    let read = p.drivers.map(|d| of(Some(d)).map(|r| PassTime { et: r.et, code: r.code }));
    record_pass(event, read, random, if p.has_player { How::Driven } else { How::Watched }).map(Taken::Pairing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drag_event::choose_lane;

    fn trucks() -> Vec<String> {
        (0..20).map(|i| format!("T{i}.TRK")).collect()
    }

    fn mid() -> impl FnMut() -> f64 {
        || 0.5
    }

    fn rng() -> impl FnMut() -> f64 {
        let mut s = 12345u64;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn start_with(size: usize, trucks: &[String], roster: Option<&[DragEntry]>, ai_names: &[String]) -> DragWeekend {
        start_drag_weekend(
            StartWeekend {
                strip: Strip { file: "DRAG3.SIT".into(), name: "B.C. Place".into() },
                trucks,
                player_truck: "T0.TRK",
                player_name: "You",
                size,
                difficulty: 1,
                weather: Some(0),
                ai_speed: None,
                laps: 1,
                ai_names,
                field: None,
                roster,
            },
            &mut rng(),
        )
        .unwrap()
    }

    fn start(size: usize) -> DragWeekend {
        start_with(size, &trucks(), None, &[])
    }

    fn r(driver: Option<usize>, lane: usize, et: f64) -> PassResult {
        PassResult { driver, lane, et: Some(et), code: None }
    }

    #[test]
    fn the_field_the_player_first_computer_drivers_in_other_trucks() {
        let w = start(16);
        let d = &w.event.drivers;
        assert_eq!(d.len(), 16);
        assert!(d[0].player && d[0].truck == "T0.TRK" && d[0].personality.is_none());
        let mut t: Vec<&String> = d.iter().map(|d| &d.truck).collect();
        t.sort();
        t.dedup();
        assert_eq!(t.len(), 16);
        let mut n: Vec<&String> = d.iter().map(|d| &d.name).collect();
        n.sort();
        n.dedup();
        assert_eq!(n.len(), 16);
        assert!(d[1..].iter().all(|d| d.personality.is_some()));
    }

    #[test]
    fn the_roster_named_places_keep_their_name_and_truck() {
        let e = |name: &str, truck: &str| DragEntry { name: name.into(), truck: truck.into() };
        let roster = [e("  Penda  ", "T5.TRK"), e("", ""), e("Snake Bite", "NOPE.TRK")];
        let all = trucks();
        let w = start_with(4, &all, Some(&roster), &["".into(), "Greg2".into()]);
        let d = &w.event.drivers;
        assert_eq!(d.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["You", "Penda", "Greg2", "Snake Bite"]);
        assert_eq!(d[1].truck, "T5.TRK");
        let drawn = [&d[2].truck, &d[3].truck];
        assert!(drawn.iter().all(|f| *f != "T5.TRK" && *f != "T0.TRK" && all.contains(f)));
        assert_ne!(drawn[0], drawn[1]);
        assert_eq!(roster_slot(Some(&e(&"x".repeat(40), "")), None), e(&"x".repeat(16), ""));
        assert_eq!(roster_slot(None, None), e("", ""));
    }

    #[test]
    fn qualifying_the_player_in_their_lane_the_measurement_truck_beside_them() {
        let mut w = start(4);
        let entrants = pass_entrants(&w, RIGHT);
        assert_eq!(entrants.iter().map(|e| (e.driver, e.slot, e.player, e.launch)).collect::<Vec<_>>(), [(Some(0), RIGHT, true, None), (None, LEFT, false, Some(0.0))]);
        let pass = next_pass(&mut w, RIGHT);
        assert_eq!(pass.kind, PassKind::Qualify);
        let results = [r(Some(0), RIGHT, 5.0), r(None, LEFT, 4.4)];
        assert_eq!(take_pass(&mut w, pass.kind, pass.number, &results, &mut mid()), Some(Taken::Qualified));
        assert_eq!(w.event.baseline, Some(4.4));
        assert_eq!(w.event.drivers[0].lane_pace[RIGHT], Some(5.0));
        assert_eq!(take_pass(&mut w, pass.kind, pass.number, &results, &mut mid()), None, "a pass is taken once");
    }

    #[test]
    fn a_pairing_the_player_first_in_the_events_lanes() {
        let mut w = start(2);
        take_pass(&mut w, PassKind::Qualify, 1, &[r(Some(0), LEFT, 3.5), r(None, RIGHT, 4.0)], &mut mid());
        choose_lane(&mut w.event, RIGHT);
        let entrants = pass_entrants(&w, LEFT);
        assert_eq!(entrants.iter().map(|e| (e.driver, e.slot)).collect::<Vec<_>>(), [(Some(0), RIGHT), (Some(1), LEFT)]);
        assert_eq!(entrants[0].launch, None);
        let p = current_pairing(&w.event).unwrap();
        assert_eq!(entrants[1].launch, p.launch[p.drivers.iter().position(|&d| d == 1).unwrap()]);
        assert!(entrants[1].stage_depth.unwrap() > 0.0);
        let outcome = take_pass(&mut w, PassKind::Pairing, 2, &[r(Some(1), LEFT, 4.2), r(Some(0), RIGHT, 3.6)], &mut mid());
        assert_eq!(outcome, Some(Taken::Pairing(Outcome::Settled)));
        assert_eq!(w.event.winner, Some(0));
    }

    #[test]
    fn a_truck_missing_from_the_results_is_out() {
        let mut w = start(2);
        take_pass(&mut w, PassKind::Qualify, 1, &[r(Some(0), LEFT, 3.5)], &mut mid());
        assert_eq!(w.event.baseline, Some(3.5), "no measurement: the player's time stands in");
        choose_lane(&mut w.event, LEFT);
        assert_eq!(take_pass(&mut w, PassKind::Pairing, 2, &[r(Some(0), LEFT, 3.6)], &mut mid()), Some(Taken::Pairing(Outcome::Settled)));
        assert_eq!(w.event.winner, Some(0));
    }
}
