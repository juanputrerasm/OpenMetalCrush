//! The race screen's part of Hockey's, Soccer's, Tag's and Cops & Robbers' race data, ported from OpenMTM2
//! `src/ui/screens/race.js` (its `prepareExtensionRace` call and the init it fills) and
//! `src/game/extensions/hockey.js` `rinkBoxes` / soccer.js `pitchBoxes`: the boxes the rink or pitch is read from, the
//! terrain's height and the water level given to the mode, then what the mode changes of the race (no course and no
//! route courses for the ball games, Hockey's boards as walls, each truck's face-off spot as its start).
//!
//! The chase modes' runtimes draw from their own generator (`omc-sim` `party_common::PartyRandom`), which the JS takes
//! from `Math.random`: the race screen's draw seeds it (the payload's `seed`).

use omc_assets::track::TrackBuild;
use omc_rules::extensions::hockey::{Bounds, RinkBox, GOAL_MODEL};
use omc_rules::extensions::party_race::{RaceLayout, TrackCtx};
use omc_rules::extensions::race_loader::{prepare_extension_race_on, ExtensionRace, PrepareCtx};
use omc_rules::extensions::Manifest;
use omc_sim::init::{StartInit, WallInit};
use omc_sim::SessionInit;

/// The boxes the rink is read from (`rinkBoxes(build)`): the collision boxes (the puck, the posts) and, for Hockey,
/// the goal frames, which never collide and so are only among the drawn objects, where the game's box table starts
/// them (`originals`); Soccer's (`pitchBoxes`) are the collision boxes alone.
pub fn rink_boxes(build: &TrackBuild, frames: bool) -> Vec<RinkBox> {
    let bounds = |b: Option<&omc_assets::render_data::Bounds>| b.map(|b| Bounds { min: b.min, max: b.max });
    let mut out: Vec<RinkBox> = build
        .sim
        .boxes
        .iter()
        .map(|b| RinkBox {
            model_name: b.model_name.clone(),
            box_type: b.box_type as i32,
            sit_index: Some(b.sit_index as i64),
            position_ft: Some(b.position_ft),
            psi: Some(b.psi),
            bounds: bounds(b.bounds.as_ref()),
        })
        .collect();
    if frames {
        for o in &build.render.objects {
            let Some(model) = build.render.models.get(o.model) else { continue };
            if !model.name.eq_ignore_ascii_case(GOAL_MODEL) {
                continue;
            }
            let (Some(sit), omc_assets::render_data::ObjectKind::Box(kind)) = (o.sit_index, o.kind) else { continue };
            // `originals` follows the game's box table (`replayBoxes`), which may leave SIT boxes out.
            let Some(start) = build.replay.boxes.iter().position(|&b| b == sit).and_then(|k| build.replay.originals.get(k)) else { continue };
            out.push(RinkBox {
                model_name: GOAL_MODEL.into(),
                box_type: kind,
                sit_index: Some(sit as i64),
                position_ft: Some([start[0], start[1], start[2]]),
                psi: Some(start[5]),
                bounds: bounds(model.bounds.as_ref()),
            });
        }
    }
    out
}

/// The mode's race data (`prepareExtensionRace` with the build, `groundHeightAt` the terrain's height), and what it
/// changes of the init: no course, its walls, its starts. A track without the rink or pitch its mode needs is refused
/// with the JS's message.
pub fn prepare(e: &'static Manifest, ctx: &PrepareCtx<'_>, build: &TrackBuild, init: &mut SessionInit, random: &mut dyn FnMut() -> f64) -> Result<Option<ExtensionRace>, String> {
    let terrain = crate::debug_scene::terrain_of(init);
    let ground_at = |x: f64, z: f64| terrain.as_ref().map_or(0.0, |t| openphotex_sim::mtm2::terrain_height_at(t, x, z));
    let boxes = match e.id {
        "hockey" => rink_boxes(build, true),
        "soccer" => rink_boxes(build, false),
        _ => Vec::new(),
    };
    let track = TrackCtx { boxes: &boxes, ground_at: &ground_at, water_level_ft: build.sim.water_level_ft };
    let Some((mut race, layout)) = prepare_extension_race_on(Some(e), ctx, Some(&track), random)? else { return Ok(None) };
    apply(&layout, init);
    if omc_rules::extensions::party_race::MODES.contains(&e.id) {
        race.simulation["seed"] = serde_json::Value::from((random() * 4_294_967_296.0).floor());
    }
    Ok(Some(race))
}

/// What a mode changes of the race besides its payload (race.js `course`, `routeCourses`, `walls`, `start`).
pub fn apply(layout: &RaceLayout, init: &mut SessionInit) {
    if layout.no_course {
        init.course = Some(Vec::new());
        init.route_courses.clear();
    }
    if !layout.walls.is_empty() {
        let walls = init.walls.get_or_insert_with(Vec::new);
        walls.extend(layout.walls.iter().map(|b| WallInit { pos: b.pos, size: b.size, psi: b.psi, matrix: None, tree: None, foot: None, cp4_tree: false }));
    }
    if let Some(starts) = &layout.starts {
        for (t, s) in init.trucks.iter_mut().zip(starts) {
            t.start = StartInit { pos: s.pos, heading: Some(s.heading), trail: None };
        }
    }
}

#[cfg(test)]
mod tests {
    use omc_rules::extensions::hockey::{hockey_spot, to_world, Rink};
    use omc_rules::extensions::race_loader::PrepareCtx;
    use omc_sim::session::{Session, StepInput};
    use serde_json::{json, Value};

    /// Breakneck Ridge in Snow on the stock install, as the race screen builds Hockey for `n` trucks, every one but the
    /// player's driven by the mode; none without the install.
    fn hockey_session(n: usize, autopilot: bool) -> Option<(Session, Rink)> {
        let root = std::env::var_os("OPENMTM2_GAMES").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let Ok(install) = omc_assets::install::mount_install(&root.join("mtm2")) else {
            eprintln!("no MTM2 install: skipped");
            return None;
        };
        let opts = omc_assets::track::BuildOptions { weather: 5, ..Default::default() };
        let build = match omc_assets::track::build_track(&install.pods, "WORLD\\ROCKQRY.SIT", &opts) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("ROCKQRY.SIT: {e}: skipped");
                return None;
            }
        };
        let o = omc_assets::session::InitOptions { weather: 5, mode: "circuit".into(), laps: 1.0, fallback_truck: "BIGFOOT.TRK".into(), ..Default::default() };
        let mut init = omc_assets::session::session_init(&build, "omtm2", 1, &o).expect("the session's init");
        init.trucks.truncate(n);
        for (i, t) in init.trucks.iter_mut().enumerate() {
            t.autopilot = autopilot && i > 0;
        }
        let settings = serde_json::Map::new();
        let ctx = PrepareCtx { entrants: n, length: 3, settings: &settings, picks: None };
        let e = omc_rules::extensions::extension_by_id("hockey").unwrap();
        let race = super::prepare(e, &ctx, &build, &mut init, &mut || 0.2).expect("Breakneck Ridge has the rink").unwrap();
        init.extension = Some(race.simulation.clone());
        crate::race_mode::own_race(&mut init);
        let rink = Rink::from_value(&race.simulation["rink"]).unwrap();
        Some((Session::new(init).unwrap(), rink))
    }

    fn run(s: &mut Session, seconds: f64) {
        let mut input = StepInput::default();
        for _ in 0..(seconds / s.world.step).round() as usize {
            s.step(&mut input);
        }
    }

    fn puck(s: &Session, rink: &Rink) -> usize {
        s.level_boxes.iter().position(|b| (b.pos[0] - rink.puck.start[0]).hypot(b.pos[2] - rink.puck.start[2]) < 1.0 && (b.pos[1] - rink.puck.start[1]).abs() < 1.0).expect("the puck at the centre")
    }

    // tests/extensions.test.mjs "Breakneck Ridge's rink: its two goals, the puck brought up onto the ice, and its pose
    // sent at once"
    #[test]
    fn breakneck_ridge_s_rink() {
        let Some((mut s, rink)) = hockey_session(2, true) else { return };
        assert_eq!(rink.goals.len(), 2);
        assert!((rink.goals[1].along - rink.goals[0].along - 319.0).abs() < 2.0, "the goals 319 ft apart");
        for g in &rink.goals {
            assert!(g.mouth[1] - g.mouth[0] > 50.0 && g.mouth[1] - g.mouth[0] < 58.0);
        }
        assert_eq!(rink.boards.len(), 8);
        // HPUCK.BIN lies at 22 ft in the level, under the 28.5 ft ice.
        assert!((rink.puck.start[1] - (28.5 + 4.3)).abs() < 1e-6);
        let k = puck(&s, &rink);
        run(&mut s, 0.25);
        assert!(s.level_boxes[k].pos[1] > 28.5, "on the ice");
        assert_eq!(s.race_view().unwrap().extension.unwrap()["mode"], json!("hockey"));
    }

    // tests/extensions.test.mjs "a puck sent over a goal line scores, and the face-off brings the puck and the trucks
    // back"
    #[test]
    fn a_puck_over_a_goal_line_scores_and_the_face_off_brings_everything_back() {
        let Some((mut s, rink)) = hockey_session(2, false) else { return };
        let k = puck(&s, &rink);
        run(&mut s, 4.0);
        let blue = &rink.goals[1];
        let [x, z] = to_world(&rink.frame, blue.along - 20.0, (blue.mouth[0] + blue.mouth[1]) / 2.0);
        let dir = rink.frame.u;
        let b = &mut s.level_boxes[k];
        b.pos[0] = x;
        b.pos[2] = z;
        b.vel = [dir[0] * 40.0, 0.0, dir[1] * 40.0];
        let m = b.matrix;
        b.bvel = [m[0] * dir[0] * 40.0 + m[6] * dir[1] * 40.0, 0.0, m[2] * dir[0] * 40.0 + m[8] * dir[1] * 40.0];
        b.dynamic = true;
        run(&mut s, 2.0);
        let e: Value = s.race_view().unwrap().extension.unwrap();
        assert_eq!(e["score"], json!([1, 0]));
        assert_eq!(e["event"]["kind"], json!("goal"));
        run(&mut s, 3.0);
        assert_eq!(s.race_view().unwrap().extension.unwrap()["phase"], json!("faceoff"));
        let p = s.level_boxes[k].pos;
        assert!((p[0] - rink.puck.start[0]).hypot(p[2] - rink.puck.start[2]) < 1.0, "the puck back at the centre");
        let teams: Vec<u32> = serde_json::from_value(s.race_view().unwrap().extension.unwrap()["teams"].clone()).unwrap();
        let spot = hockey_spot(&rink, &teams, 1);
        let t = s.trucks[1].state.pos;
        assert!((t[0] - spot.pos[0]).hypot(t[2] - spot.pos[2]) < 2.0, "the truck back at its spot");
        assert_eq!(s.trucks[1].state.controls.gear, openphotex_sim::mtm2::gear::PARK, "held in Park");
    }

    // tests/extensions.test.mjs "computer trucks go for the puck"
    #[test]
    fn computer_trucks_go_for_the_puck() {
        let Some((mut s, rink)) = hockey_session(4, true) else { return };
        let k = puck(&s, &rink);
        run(&mut s, 25.0);
        let p = s.level_boxes[k].pos;
        let moved = (p[0] - rink.puck.start[0]).hypot(p[2] - rink.puck.start[2]);
        assert!(moved > 20.0, "the puck moved {moved} ft");
    }
}
