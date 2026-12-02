//! Ports part of `src/mtm/write.ts`: the SIT truck record writer (`sitTruckLines` and the private `truck` it uses)
//! and `replaceSitVehicles`, which puts live trucks and the race clock into an existing SIT, as MONSTER.EXE's
//! "Save situation" writer (0x553230) and its truck record writer (0x4c0360) do.
//!
//! The rest of write.ts (`writeMtm2Sit`, the LVL, TEX, LTE, box grid and truck manifest writers) is not ported yet.
//! The input types carry only the fields these functions read. Every number is written as the TypeScript writes
//! it (`String(Number(v))`, `toFixed`), so the text is the same byte for byte; the SIT parser (`parse_mtm_sit`)
//! reads it back.

use super::ghost::js;
use crate::text::{is_js_whitespace, js_trim};
use serde::{Deserialize, Serialize};

const CRLF: &str = "\r\n";

const RECORD_DELIMITER: &str = "*********************************************";

/// A SIT value (`SitValue`): a number is written with two decimals, as stock SITs write positions and angles; a
/// string is written as given, for a caller that has already formatted it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SitValue {
    Num(f64),
    Text(String),
}

impl From<f64> for SitValue {
    fn from(v: f64) -> Self {
        SitValue::Num(v)
    }
}

impl From<&str> for SitValue {
    fn from(v: &str) -> Self {
        SitValue::Text(v.to_string())
    }
}

impl From<String> for SitValue {
    fn from(v: String) -> Self {
        SitValue::Text(v)
    }
}

impl SitValue {
    /// `Number(value)`.
    fn number(&self) -> f64 {
        match self {
            SitValue::Num(v) => *v,
            SitValue::Text(s) => js::to_number(s),
        }
    }
}

/// `SitTriple`.
pub type SitTriple = [SitValue; 3];

/// Three numbers as a `SitTriple`.
pub fn sit_triple(v: [f64; 3]) -> SitTriple {
    [SitValue::Num(v[0]), SitValue::Num(v[1]), SitValue::Num(v[2])]
}

/// A truck record (`Mtm2SitTruck`): the "Your Truck" slot or a grid vehicle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2SitTruck {
    /// Default "POWERBIG.TRK", the stock grid's placeholder; the player's pick replaces it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truck_file: Option<String>,
    /// ipos: x, altitude, z in the SIT's own units.
    pub position: SitTriple,
    /// theta, phi, psi.
    pub orient: SitTriple,
    /// "!ap.courseToFollow"; default 2, the extended course every racer follows in the stock levels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_to_follow: Option<f64>,
    /// A truck in the middle of a race, as 0x4c0360 prints it for "Save situation" and a saved game. Without it the
    /// record is a stock grid slot, at rest with a zeroed race state and no `@damageCode` line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Mtm2SitTruckState>,
}

/// A truck's live state in a SIT record (`Mtm2SitTruckState`, 0x4c0360). Times are seconds; positions and speeds
/// feet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2SitTruckState {
    /// bvel: body-axis velocity, ft/s.
    pub bvel: [f64; 3],
    /// p, q, r: body rates, rad/s.
    pub rates: [f64; 3],
    /// faxle.angle, faxle.steering_angle and the rear axle's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_axle: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rear_axle: Option<[f64; 2]>,
    /// The tires' on-ground flags, right then left (-1 and 1 at rest).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_on_ground: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rear_on_ground: Option<[f64; 2]>,
    /// xm.gear (`+0x58c`): 0 reverse ... 4 first; the game's numbering.
    pub gear: f64,
    /// ap.autopilot (1 on) and ap.cnumber, the course segment it follows.
    pub autopilot: f64,
    pub cnumber: f64,
    /// ap.speed_control, ap.course_control, ap.lasterror.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ap_control: Option<[f64; 3]>,
    /// `@damageCode` (`+0x1764`), the 32-bit crash damage code. `None` for a level's own grid slot, which has no
    /// such line: the record is then written in the stock grid layout, with these values in it.
    pub damage_code: Option<f64>,
    /// heliTimer, heliTheta, heliPhi, heliPsi, and heliPos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heli: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heli_pos: Option<[f64; 3]>,
    /// segments (`+0x8f0`), laps (`+0x8f4`), staged (`+0x8fc`), bonusLaps (`+0x900`), finishedRace (`+0x904`),
    /// nextcheckpoint (`+0xfa8`).
    pub segments: f64,
    pub laps: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonus_laps: Option<f64>,
    pub finished: f64,
    pub next_checkpoint: f64,
    /// totalracetime (`+0xfa4`), fastestLap (`+0xfa0`), dragTimer (`+0x90c`).
    pub total_race_time: f64,
    pub fastest_lap: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag_timer: Option<f64>,
    /// Up to 20 laps' times (`+0xf50`), and each lap's up to 20 checkpoint times (`+0x910`); missing ones are 0.
    pub lap_times: Vec<f64>,
    pub checkpoint_times: Vec<Vec<f64>>,
}

/// `num`: a number with two decimals, a string as given.
fn num(value: &SitValue) -> String {
    match value {
        SitValue::Num(v) => js::to_fixed(crate::js::or_zero(*v), 2),
        SitValue::Text(s) => s.clone(),
    }
}

/// `triple`.
fn triple(values: &SitTriple) -> String {
    values.iter().map(num).collect::<Vec<_>>().join(",")
}

/// `String(Number(v || 0))`.
fn plain(v: f64) -> String {
    js::num(crate::js::or_zero(v))
}

/// `Number(v || 0).toFixed(6)`, `%f` as 0x4c0360 prints a float.
fn f6(v: f64) -> String {
    js::to_fixed(crate::js::or_zero(v), 6)
}

/// `String(Math.trunc(Number(v || 0)))`.
fn int(v: f64) -> String {
    js::num(crate::js::or_zero(v).trunc())
}

fn joined(vs: &[f64], f: fn(f64) -> String) -> String {
    vs.iter().map(|&v| f(v)).collect::<Vec<_>>().join(",")
}

/// `truck(out, vehicle)`.
fn truck(out: &mut Vec<String>, vehicle: &Mtm2SitTruck) {
    let truck_file = vehicle.truck_file.clone().unwrap_or_else(|| "POWERBIG.TRK".into());
    let course = plain_course(vehicle.course_to_follow);
    let s = vehicle.state.as_ref();
    let Some(live) = s.filter(|s| s.damage_code.is_some()) else {
        // The stock grid slot: at rest unless a parsed slot (state with no damage code) says otherwise.
        let g = |vs: Option<&[f64]>, fallback: &str| vs.map_or_else(|| fallback.to_string(), |vs| joined(vs, plain));
        let opt = |v: Option<f64>| v.unwrap_or(0.0);
        let lines = [
            "truckFile".to_string(),
            truck_file,
            "ipos".into(),
            triple(&vehicle.position),
            "bvel".into(),
            g(s.map(|s| &s.bvel[..]), "0,0,0"),
            "theta,phi,psi".into(),
            triple(&vehicle.orient),
            "p,q,r".into(),
            g(s.map(|s| &s.rates[..]), "0,0,0"),
            "faxle.angle,faxle.steering_angle".into(),
            g(s.and_then(|s| s.front_axle.as_ref()).map(|v| &v[..]), "0,0"),
            "faxle.rtire.on_gnd,faxle.ltire.on_gnd".into(),
            g(s.and_then(|s| s.front_on_ground.as_ref()).map(|v| &v[..]), "-1,1"),
            "raxle.angle,raxle.steering_angle".into(),
            g(s.and_then(|s| s.rear_axle.as_ref()).map(|v| &v[..]), "0,0"),
            "raxle.rtire.on_gnd,raxle.ltire.on_gnd".into(),
            g(s.and_then(|s| s.rear_on_ground.as_ref()).map(|v| &v[..]), "-1,1"),
            "xm.gear".into(),
            g(s.map(|s| [s.gear]).as_ref().map(|v| &v[..]), "4"),
            "ap.autopilot,ap.cnumber".into(),
            g(s.map(|s| [s.autopilot, s.cnumber]).as_ref().map(|v| &v[..]), "0,1"),
            "ap.speed_control,ap.course_control,ap.lasterror".into(),
            g(s.and_then(|s| s.ap_control.as_ref()).map(|v| &v[..]), "0,0,0"),
            "!ap.courseToFollow".into(),
            course,
            "$heliTimer,heliTheta,heliPhi,heliPsi".into(),
            g(s.and_then(|s| s.heli.as_ref()).map(|v| &v[..]), "0,0,0,0"),
            "heliPos".into(),
            g(s.and_then(|s| s.heli_pos.as_ref()).map(|v| &v[..]), "0,0,0"),
            "^segments,laps,staged,bonusLaps,finishedRace,nextcheckpoint".into(),
            g(
                s.map(|s| [s.segments, s.laps, opt(s.staged), opt(s.bonus_laps), s.finished, s.next_checkpoint])
                    .as_ref()
                    .map(|v| &v[..]),
                "0,0,0,0,0,0",
            ),
            "totalracetime,fastestLap,dragTimer".into(),
            g(s.map(|s| [s.total_race_time, s.fastest_lap, opt(s.drag_timer)]).as_ref().map(|v| &v[..]), "0,0,0"),
        ];
        out.extend(lines);
        for lap in 0..20 {
            out.push("***Lap time***".into());
            out.push(plain(s.and_then(|s| s.lap_times.get(lap).copied()).unwrap_or(0.0)));
            out.push("*****Checkpoint times*****".into());
            for k in 0..20 {
                out.push(plain(s.and_then(|s| s.checkpoint_times.get(lap)?.get(k).copied()).unwrap_or(0.0)));
            }
        }
        return;
    };
    // As 0x4c0360 prints a live truck: floats with six decimals (`%f`), the damage code unsigned (`%u`).
    let s = live;
    let pos = vehicle.position.iter().map(SitValue::number).collect::<Vec<_>>();
    let orient = vehicle.orient.iter().map(SitValue::number).collect::<Vec<_>>();
    let damage = crate::js::to_uint32(s.damage_code.unwrap_or(0.0));
    let lines = [
        "truckFile".to_string(),
        truck_file,
        "ipos".into(),
        joined(&pos, f6),
        "bvel".into(),
        joined(&s.bvel, f6),
        "theta,phi,psi".into(),
        joined(&orient, f6),
        "p,q,r".into(),
        joined(&s.rates, f6),
        "faxle.angle,faxle.steering_angle".into(),
        joined(&s.front_axle.unwrap_or([0.0, 0.0]), f6),
        "faxle.rtire.on_gnd,faxle.ltire.on_gnd".into(),
        joined(&s.front_on_ground.unwrap_or([-1.0, 1.0]), int),
        "raxle.angle,raxle.steering_angle".into(),
        joined(&s.rear_axle.unwrap_or([0.0, 0.0]), f6),
        "raxle.rtire.on_gnd,raxle.ltire.on_gnd".into(),
        joined(&s.rear_on_ground.unwrap_or([-1.0, 1.0]), int),
        "xm.gear".into(),
        int(s.gear),
        "ap.autopilot,ap.cnumber".into(),
        format!("{},{}", int(s.autopilot), int(s.cnumber)),
        "ap.speed_control,ap.course_control,ap.lasterror".into(),
        joined(&s.ap_control.unwrap_or([0.0; 3]), f6),
        "!ap.courseToFollow".into(),
        course,
        "@damageCode".into(),
        damage.to_string(),
        "$heliTimer,heliTheta,heliPhi,heliPsi".into(),
        joined(&s.heli.unwrap_or([0.0; 4]), f6),
        "heliPos".into(),
        joined(&s.heli_pos.unwrap_or([0.0; 3]), f6),
        "^segments,laps,staged,bonusLaps,finishedRace,nextcheckpoint".into(),
        joined(
            &[s.segments, s.laps, s.staged.unwrap_or(0.0), s.bonus_laps.unwrap_or(0.0), s.finished, s.next_checkpoint],
            int,
        ),
        "totalracetime,fastestLap,dragTimer".into(),
        joined(&[s.total_race_time, s.fastest_lap, s.drag_timer.unwrap_or(0.0)], f6),
    ];
    out.extend(lines);
    for lap in 0..20 {
        out.push("***Lap time***".into());
        out.push(f6(s.lap_times.get(lap).copied().unwrap_or(0.0)));
        out.push("*****Checkpoint times*****".into());
        for k in 0..20 {
            out.push(f6(s.checkpoint_times.get(lap).and_then(|t| t.get(k)).copied().unwrap_or(0.0)));
        }
    }
}

/// `String(vehicle.courseToFollow ?? 2)`.
fn plain_course(course: Option<f64>) -> String {
    js::num(course.unwrap_or(2.0))
}

/// The lines of one SIT truck record (after its delimiter), as `writeMtm2Sit` writes it: for a caller that rewrites
/// the vehicles of an existing SIT (`replace_sit_vehicles`). `sitTruckLines`.
pub fn sit_truck_lines(vehicle: &Mtm2SitTruck) -> Vec<String> {
    let mut out = Vec::new();
    truck(&mut out, vehicle);
    out
}

/// `/^\*\*\* \S/` on a trimmed line: a section header.
fn is_section_header(line: &str) -> bool {
    line.strip_prefix("*** ").and_then(|r| r.chars().next()).is_some_and(|c| !is_js_whitespace(c))
}

/// An existing SIT's text with its `*** Vehicles ***` section put in place of `vehicles`, and, when given, its
/// `$racetime, raceStartTime, dragDebugTimer` value line replaced by `race_times`: what MONSTER.EXE's "Save
/// situation" writer (0x553230) changes in a level's SIT, the live trucks and the race clock. The rest is kept line
/// for line. Lines end CRLF. `Err` with the TS message when the SIT has no vehicles section.
/// `replaceSitVehicles(sitText, vehicles, { raceTimes })`.
pub fn replace_sit_vehicles(sit_text: &str, vehicles: &[Mtm2SitTruck], race_times: Option<&[f64]>) -> Result<String, String> {
    let text = sit_text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    let Some(start) = lines.iter().position(|l| js_trim(l) == "*** Vehicles ***") else {
        return Err("The SIT has no *** Vehicles *** section".into());
    };
    let mut end = start + 1;
    while end < lines.len() && !is_section_header(js_trim(&lines[end])) {
        end += 1;
    }
    let mut section = vec!["*** Vehicles ***".to_string(), vehicles.len().to_string()];
    for vehicle in vehicles {
        section.push(RECORD_DELIMITER.into());
        section.extend(sit_truck_lines(vehicle));
    }
    lines.splice(start..end, section);
    if let Some(times) = race_times {
        let label = lines.iter().position(|l| js_trim(l).starts_with("$racetime"));
        if let Some(label) = label.filter(|&l| l + 1 < lines.len()) {
            lines[label + 1] = joined(times, f6);
        }
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    Ok(lines.join(CRLF) + CRLF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mtm::sit::parse_mtm_sit_text;

    fn level_sit() -> String {
        let mut lines: Vec<String> = [
            "TPARK.LVL",
            "$racetime, raceStartTime, dragDebugTimer",
            "0.000000,0.000000,0.000000",
            "*** Your Truck (Not used anymore) ***",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        lines.push(RECORD_DELIMITER.into());
        lines.extend(sit_truck_lines(&Mtm2SitTruck {
            truck_file: None,
            position: sit_triple([0.0; 3]),
            orient: sit_triple([0.0; 3]),
            course_to_follow: None,
            state: None,
        }));
        lines.extend(["*** Vehicles ***".to_string(), "2".into()]);
        for i in 0..2 {
            lines.push(RECORD_DELIMITER.into());
            lines.extend(sit_truck_lines(&Mtm2SitTruck {
                truck_file: None,
                position: sit_triple([100.0 + i as f64, 0.0, 100.0]),
                orient: sit_triple([0.0; 3]),
                course_to_follow: Some(3.0),
                state: None,
            }));
        }
        lines.extend(["*** Boxes ***".to_string(), "0".into(), String::new()]);
        lines.join("\n")
    }

    fn live(i: f64) -> Mtm2SitTruck {
        Mtm2SitTruck {
            truck_file: Some("BIGFOOT.TRK".into()),
            position: sit_triple([500.0 + i, 20.0, 600.0]),
            orient: [SitValue::Num(0.0), SitValue::Text("-0.5".into()), SitValue::Num(1.0 + i)],
            course_to_follow: Some(2.0),
            state: Some(Mtm2SitTruckState {
                bvel: [0.0, -0.0, 40.0 + i],
                rates: [0.0, 0.1, 0.0],
                gear: 5.0,
                autopilot: 1.0,
                cnumber: 4.0,
                damage_code: Some(-1.0),
                segments: 12.0,
                laps: 1.0,
                staged: Some(7.0),
                finished: 0.0,
                next_checkpoint: 2.0,
                total_race_time: 40.0,
                fastest_lap: 40.0,
                lap_times: vec![40.0],
                checkpoint_times: vec![vec![], vec![10.0, 11.0]],
                ..Default::default()
            }),
        }
    }

    #[test]
    fn stock_slot_lines() {
        let lines = sit_truck_lines(&Mtm2SitTruck {
            truck_file: None,
            position: [SitValue::Num(1.0), SitValue::Num(-0.005), SitValue::Text("3.1".into())],
            orient: sit_triple([0.0; 3]),
            course_to_follow: None,
            state: None,
        });
        assert_eq!(&lines[..4], ["truckFile", "POWERBIG.TRK", "ipos", "1.00,-0.01,3.1"]);
        assert_eq!(lines[19], "4");
        assert_eq!(lines[21], "0,1");
        assert_eq!(lines[25], "2");
        assert_eq!(lines.len(), 34 + 20 * 23);
        assert!(!lines.iter().any(|l| l == "@damageCode"));
    }

    #[test]
    fn replaces_the_vehicles_and_the_clock() {
        let text = replace_sit_vehicles(&level_sit(), &[live(0.0), live(1.0), live(2.0)], Some(&[47.25, 3.0, 0.0])).unwrap();
        assert!(text.ends_with("*** Boxes ***\r\n0\r\n"));
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert_eq!(lines[2], "47.250000,3.000000,0.000000");
        let v = lines.iter().position(|l| *l == "*** Vehicles ***").unwrap();
        assert_eq!(lines[v + 1], "3");
        assert_eq!(lines[v + 2], RECORD_DELIMITER);
        let rec = &lines[v + 3..];
        assert_eq!(&rec[..10], [
            "truckFile",
            "BIGFOOT.TRK",
            "ipos",
            "500.000000,20.000000,600.000000",
            "bvel",
            "0.000000,0.000000,40.000000",
            "theta,phi,psi",
            "0.000000,-0.500000,1.000000",
            "p,q,r",
            "0.000000,0.100000,0.000000",
        ]);
        let at = |label: &str| rec[rec.iter().position(|l| *l == label).unwrap() + 1];
        assert_eq!(at("faxle.rtire.on_gnd,faxle.ltire.on_gnd"), "-1,1");
        assert_eq!(at("xm.gear"), "5");
        assert_eq!(at("ap.autopilot,ap.cnumber"), "1,4");
        assert_eq!(at("@damageCode"), "4294967295");
        assert_eq!(at("^segments,laps,staged,bonusLaps,finishedRace,nextcheckpoint"), "12,1,7,0,0,2");
        assert_eq!(at("totalracetime,fastestLap,dragTimer"), "40.000000,40.000000,0.000000");
        assert_eq!(at("***Lap time***"), "40.000000");

        // The parser reads back what was written.
        let sit = parse_mtm_sit_text(&text, "TPARK.SIT", 8192.0);
        assert_eq!(sit.race_times, Some([47.25, 3.0, 0.0]));
        let grid: Vec<_> = sit.trucks.iter().filter(|t| t.player_slot != Some(true)).collect();
        assert_eq!(grid.len(), 3);
        let t = grid[2];
        assert_eq!(t.name, "BIGFOOT.TRK");
        assert_eq!(t.position_ft, Some([502.0, 20.0, 600.0]));
        assert_eq!((t.theta, t.phi, t.psi), (0.0, -0.5, 3.0));
        assert_eq!(t.course_to_follow, Some(2.0));
        let s = t.state.as_ref().unwrap();
        assert_eq!(s.bvel, [0.0, 0.0, 42.0]);
        assert_eq!(s.rates, [0.0, 0.1, 0.0]);
        assert_eq!((s.gear, s.autopilot, s.cnumber), (5.0, 1.0, 4.0));
        assert_eq!(s.damage_code, Some(4294967295.0));
        assert_eq!((s.segments, s.laps, s.staged, s.finished, s.next_checkpoint), (12.0, 1.0, 7.0, 0.0, 2.0));
        assert_eq!((s.total_race_time, s.fastest_lap), (40.0, 40.0));
        assert_eq!(s.lap_times.len(), 20);
        assert_eq!(s.lap_times[0], 40.0);
        assert_eq!(&s.checkpoint_times[1][..3], [10.0, 11.0, 0.0]);
    }

    #[test]
    fn a_parsed_grid_slot_keeps_the_stock_layout() {
        let sit = parse_mtm_sit_text(&level_sit(), "TPARK.SIT", 8192.0);
        let t = &sit.trucks[1];
        let s = t.state.as_ref().unwrap();
        assert_eq!(s.damage_code, None);
        let lines = sit_truck_lines(&Mtm2SitTruck {
            truck_file: Some(t.name.clone()),
            position: sit_triple(t.position_ft.unwrap()),
            orient: sit_triple([t.theta, t.phi, t.psi]),
            course_to_follow: t.course_to_follow,
            state: Some(Mtm2SitTruckState { gear: s.gear, autopilot: s.autopilot, cnumber: s.cnumber, ..Default::default() }),
        });
        assert_eq!(lines[3], "100.00,0.00,100.00");
        assert_eq!(lines[19], "4");
        assert_eq!(lines[21], "0,1");
        assert_eq!(lines[25], "3");
        assert!(!lines.iter().any(|l| l == "@damageCode"));
    }

    #[test]
    fn a_sit_with_no_vehicles_section_is_refused() {
        let err = replace_sit_vehicles("TPARK.LVL\n*** Boxes ***\n0\n", &[], None).unwrap_err();
        assert!(err.contains("The SIT has no *** Vehicles *** section"));
    }
}
