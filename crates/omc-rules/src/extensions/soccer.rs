//! Soccer, ported from OpenMTM2 `src/game/extensions/soccer.js` (docs/EXTENSIONS.md): two teams of trucks and the
//! ball on the pitch of Highlands Rally (Monster Truck Madness's CASTLE.SIT), first to a number of goals. An addition;
//! the level has the ball (SOCCER.BIN) and four goal posts (GOALTEST.BIN) but no game on them.
//!
//! The pitch is read from the level (`soccer_pitch`) in the shape Hockey's rink has (`super::hockey`), so Hockey's
//! rules play it. What differs: the trucks may leave the pitch, the ball may not (walls only the ball meets, with a net
//! behind each goal), the ground keeps its own grip, and a ball over the goal line outside a goal is out at once.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::hockey::{to_world, Board, Driving, Extent, Frame, Goal, Puck, Rink, RinkBox, Tune};

pub const SOCCER_TRACK: &str = super::SOCCER_TRACK;
pub const DEFAULT_SOCCER_GOALS: u32 = 3;
pub const BALL_MODEL: &str = "SOCCER.BIN";
pub const POST_MODEL: &str = "GOALTEST.BIN";
/// Half the pitch's width, feet: the level marks no touchlines.
pub const PITCH_HALF_WIDTH_FT: f64 = 80.0;
/// The walls that keep the ball on the pitch: their height and thickness, and the net's depth behind a goal, feet.
pub const BALL_WALL_HEIGHT_FT: f64 = 60.0;
pub const BALL_WALL_THICK_FT: f64 = 2.0;
pub const NET_DEPTH_FT: f64 = 14.0;
const POST_HALF_FT: f64 = 2.0;
/// Seconds the ball may hang still off the ground before it is called out.
pub const SOCCER_STUCK_S: f64 = 2.0;
const BALL_LIFT_FT: f64 = 0.3;

/// How the computer trucks play on the pitch (`SOCCER_TUNE`): on grass a truck turns and stops where it is steered.
pub const SOCCER_TUNE: Tune = Tune { stand_ft: 10.0, back_per_miss_ft: 25.0, defend_ft: 45.0, wing_back_ft: 45.0, wing_wide_ft: 35.0, carry_speed: 45.0, direct_ft: 35.0, chase_ft: 45.0 };
/// How they drive on the pitch (`SOCCER_DRIVE`): the grass's turn floor, backing up, and breaking out of circling.
pub const SOCCER_DRIVE: Driving = Driving { back: true, turn_floor: 0.35, orbit_break: true };

fn hyp(x: f64, z: f64) -> f64 {
    x.hypot(z)
}

/// The pitch from the level's boxes and the ground's height, in Hockey's rink shape plus the walls only the ball
/// meets, how far past the lines the ball is out and how long it may hang still (`soccerPitch`). None without the ball
/// and two pairs of posts.
pub fn soccer_pitch(boxes: &[RinkBox], ground_at: &dyn Fn(f64, f64) -> f64) -> Option<Rink> {
    let ball = boxes.iter().find(|b| b.model_name == BALL_MODEL && b.position_ft.is_some())?;
    let posts: Vec<&RinkBox> = boxes.iter().filter(|b| b.model_name == POST_MODEL && b.position_ft.is_some()).collect();
    if posts.len() != 4 {
        return None;
    }
    let p = |b: &RinkBox| b.position_ft.unwrap();
    // The goals: each post with the post nearest it.
    let p0 = posts[0];
    let mut rest: Vec<&RinkBox> = posts[1..].to_vec();
    let d0 = |q: &RinkBox| hyp(p(q)[0] - p(p0)[0], p(q)[2] - p(p0)[2]);
    rest.sort_by(|a, b| d0(a).total_cmp(&d0(b)));
    let mut pairs = [[p0, rest[0]], [rest[1], rest[2]]];
    let mid = |pair: &[&RinkBox; 2]| [(p(pair[0])[0] + p(pair[1])[0]) / 2.0, (p(pair[0])[2] + p(pair[1])[2]) / 2.0];
    // Goal 0 (team 0's, the red one) is the one at the lower z.
    pairs.sort_by(|a, b| mid(a)[1].total_cmp(&mid(b)[1]));
    let (g0, g1) = (mid(&pairs[0]), mid(&pairs[1]));
    let length = hyp(g1[0] - g0[0], g1[1] - g0[1]);
    if !(length > 0.0) {
        return None;
    }
    let centre = [(g0[0] + g1[0]) / 2.0, (g0[1] + g1[1]) / 2.0];
    let u = [(g1[0] - g0[0]) / length, (g1[1] - g0[1]) / length];
    let v = [-u[1], u[0]];
    let frame = Frame { centre, u, v };
    let local = |x: f64, z: f64| {
        let (dx, dz) = (x - centre[0], z - centre[1]);
        (dx * u[0] + dz * u[1], dx * v[0] + dz * v[1])
    };
    let ground_ft = ground_at(centre[0], centre[1]);
    let goals: Vec<Goal> = pairs
        .iter()
        .enumerate()
        .map(|(team, pair)| {
            let half = |b: &RinkBox| b.bounds.map_or(POST_HALF_FT, |b| (b.max[0] - b.min[0]).min(b.max[2] - b.min[2]) / 2.0);
            let at: Vec<(f64, f64)> = pair.iter().map(|b| local(p(b)[0], p(b)[2])).collect();
            let (lo, hi) = if at[0].1 < at[1].1 { (0, 1) } else { (1, 0) };
            let top = pair.iter().map(|b| p(b)[1] + b.bounds.map_or(20.0, |x| x.max[1])).fold(f64::NEG_INFINITY, f64::max);
            Goal {
                team: team as u32,
                along: (at[0].0 + at[1].0) / 2.0,
                out: if team == 0 { -1.0 } else { 1.0 },
                mouth: [at[lo].1 + half(pair[lo]), at[hi].1 - half(pair[hi])],
                top,
                pos: mid(pair),
                sit_index: pair[0].sit_index,
                tint: Some(pair.iter().map(|b| b.sit_index).collect()),
            }
        })
        .collect();
    let extent = Extent { min_a: goals[0].along, max_a: goals[1].along, min_b: -PITCH_HALF_WIDTH_FT, max_b: PITCH_HALF_WIDTH_FT };
    let bounds = ball.bounds.unwrap_or(super::hockey::Bounds { min: [-4.0; 3], max: [4.0; 3] });
    let half = [(bounds.max[0] - bounds.min[0]) / 2.0, (bounds.max[1] - bounds.min[1]) / 2.0, (bounds.max[2] - bounds.min[2]) / 2.0];
    let radius = half[0].max(half[2]);
    let ball_walls = ball_walls(&frame, &extent, &goals, ground_ft);
    Some(Rink {
        frame,
        centre,
        ice_ft: ground_ft,
        goals,
        extent,
        boards: Vec::new(),
        ball_walls: Some(ball_walls),
        // Out just over a goal line outside the goal or over a touchline (the walls stand there), or hanging still in
        // the air for SOCCER_STUCK_S (caught on a wall): a face-off at the centre either way.
        out_past: Some(radius + 4.0),
        side_out_past: Some(radius + 4.0),
        stuck_s: Some(SOCCER_STUCK_S),
        puck: Puck { sit_index: ball.sit_index, radius, psi: ball.psi.unwrap_or(0.0), start: [centre[0], ground_ft + half[1] + BALL_LIFT_FT, centre[1]] },
    })
}

/// The walls that keep the ball on the pitch: the touchlines, the goal lines either side of each goal, and a net
/// behind each goal (its back and its two sides), each with its inner face on the line (`ballWalls`).
pub fn ball_walls(frame: &Frame, extent: &Extent, goals: &[Goal], ground_ft: f64) -> Vec<Board> {
    let Extent { min_a, max_a, min_b, max_b } = *extent;
    let mut segments: Vec<([f64; 2], [f64; 2])> = vec![([min_a, min_b], [max_a, min_b]), ([max_a, max_b], [min_a, max_b])];
    for g in goals {
        let (line, back) = (g.along, g.along + g.out * NET_DEPTH_FT);
        segments.push(([line, min_b], [line, g.mouth[0]]));
        segments.push(([line, g.mouth[1]], [line, max_b]));
        segments.push(([line, g.mouth[0]], [back, g.mouth[0]]));
        segments.push(([back, g.mouth[0]], [back, g.mouth[1]]));
        segments.push(([back, g.mouth[1]], [line, g.mouth[1]]));
    }
    segments.into_iter().filter(|(p, q)| hyp(q[0] - p[0], q[1] - p[1]) > 0.5).map(|(p, q)| wall(frame, p, q, ground_ft)).collect()
}

fn wall(frame: &Frame, p: [f64; 2], q: [f64; 2], ground_ft: f64) -> Board {
    let ([x0, z0], [x1, z1]) = (to_world(frame, p[0], p[1]), to_world(frame, q[0], q[1]));
    let length = hyp(x1 - x0, z1 - z0);
    let dir = [(x1 - x0) / length, (z1 - z0) / length];
    Board {
        from: [x0, z0],
        to: [x1, z1],
        pos: [(x0 + x1) / 2.0, ground_ft + BALL_WALL_HEIGHT_FT / 2.0 - 4.0, (z0 + z1) / 2.0],
        size: [BALL_WALL_THICK_FT, BALL_WALL_HEIGHT_FT + 8.0, length + BALL_WALL_THICK_FT],
        psi: dir[0].atan2(dir[1]),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::hockey::{create_hockey, hockey_spot, hockey_step, hockey_time_left, hockey_winner, to_local, Bounds, HockeyAction, HockeyEvent, FACEOFF, OVER};
    use super::*;

    fn post(x: f64, z: f64, sit: i64) -> RinkBox {
        RinkBox { model_name: POST_MODEL.into(), box_type: 0, position_ft: Some([x, 266.0, z]), sit_index: Some(sit), bounds: Some(Bounds { min: [-3.0, -12.0, -3.0], max: [3.0, 12.0, 3.0] }), psi: None }
    }
    /// Highlands Rally's ball and goal posts as CASTLE.SIT places them (MTM1 GAME.POD).
    pub fn castle() -> Vec<RinkBox> {
        vec![
            RinkBox { model_name: BALL_MODEL.into(), box_type: 4, position_ft: Some([4419.6, 263.0, 4991.5]), sit_index: Some(10), bounds: Some(Bounds { min: [-6.0; 3], max: [6.0; 3] }), psi: None },
            post(4437.3, 5114.4, 11),
            post(4397.7, 5114.4, 12),
            post(4398.7, 4868.3, 13),
            post(4438.4, 4868.3, 14),
        ]
    }
    pub fn pitch_ground(_: f64, _: f64) -> f64 {
        262.0
    }

    fn at(pitch: &Rink, a: f64, b: f64, y: f64) -> [f64; 3] {
        let [x, z] = to_world(&pitch.frame, a, b);
        [x, y, z]
    }

    // tests/party-modes.test.mjs "the pitch is read from the ball and the four posts: two goals along z, the ball at the
    // centre"
    #[test]
    fn the_pitch_is_read_from_the_ball_and_the_four_posts() {
        let pitch = soccer_pitch(&castle(), &pitch_ground).unwrap();
        assert!((pitch.centre[0] - 4418.0).abs() < 1.0 && (pitch.centre[1] - 4991.35).abs() < 1.0);
        let (g0, g1) = (&pitch.goals[0], &pitch.goals[1]);
        assert!(g0.pos[1] < g1.pos[1], "goal 0 is the one at the lower z");
        assert!((g1.along - g0.along - 246.1).abs() < 0.5, "the goal lines are 246 ft apart");
        assert!(g0.mouth[1] - g0.mouth[0] > 30.0 && g0.mouth[1] - g0.mouth[0] < 40.0);
        assert_eq!(g0.top, 278.0);
        let mut tint: Vec<i64> = g0.tint.clone().unwrap().into_iter().flatten().collect();
        tint.sort();
        assert_eq!(tint, [13, 14]);
        assert_eq!(pitch.puck.sit_index, Some(10));
        assert_eq!(pitch.ice_ft, 262.0);
        assert_eq!(pitch.extent.max_b, PITCH_HALF_WIDTH_FT);
        assert!(pitch.boards.is_empty(), "the trucks are free to leave the pitch");
        let walls = pitch.ball_walls.clone().unwrap();
        assert_eq!(walls.len(), 2 + 2 * 5);
        assert!(walls.iter().all(|w| w.size[1] >= BALL_WALL_HEIGHT_FT));
        assert!(soccer_pitch(&castle()[..3], &pitch_ground).is_none(), "without its four posts there is no pitch");
    }

    // tests/party-modes.test.mjs "a goal between the posts scores; over the bar it is out at once and the ball comes
    // back"
    #[test]
    fn a_goal_between_the_posts_scores_over_the_bar_is_out() {
        let pitch = soccer_pitch(&castle(), &pitch_ground).unwrap();
        let mut game = create_hockey(&pitch, &[0, 1], 3.0, 0.0, true);
        let g1 = pitch.goals[1].clone();
        let mid = (g1.mouth[0] + g1.mouth[1]) / 2.0;
        game.last_touch = 0;
        hockey_step(&mut game, at(&pitch, g1.along - 20.0, mid, 266.0), 0.02);
        hockey_step(&mut game, at(&pitch, g1.along + 8.0, mid, 266.0), 0.02);
        assert_eq!(game.score, [1, 0], "team 0 scores in goal 1");
        let mut over = create_hockey(&pitch, &[0, 1], 3.0, 0.0, true);
        hockey_step(&mut over, at(&pitch, g1.along - 20.0, mid, 300.0), 0.02);
        assert_eq!(hockey_step(&mut over, at(&pitch, g1.along + 12.0, mid, 300.0), 0.02), Some(HockeyAction::Reset), "over the bar is out of play");
        assert_eq!(over.event, Some(HockeyEvent::Out));
        let spot = hockey_spot(&pitch, &[0, 1], 1);
        assert!(to_local(&pitch.frame, spot.pos[0], spot.pos[2]).a > 0.0, "team 1 kicks off on its own half");
    }

    // tests/party-modes.test.mjs "Hockey and Soccer: when the time runs out the side ahead wins; tied, sudden death, the
    // next goal wins"
    #[test]
    fn time_up_sudden_death_and_the_draw() {
        let pitch = soccer_pitch(&castle(), &pitch_ground).unwrap();
        let centre = at(&pitch, 0.0, 0.0, 266.0);
        let mut ahead = create_hockey(&pitch, &[0, 1], 5.0, 1.0, true);
        assert_eq!(hockey_time_left(&ahead), Some(60.0));
        ahead.score = [1, 0];
        assert_eq!(hockey_step(&mut ahead, centre, 59.0), None);
        assert_eq!(hockey_step(&mut ahead, centre, 1.0), Some(HockeyAction::Over), "time: the side ahead wins");
        assert_eq!(hockey_winner(&ahead), 0);
        let mut tied = create_hockey(&pitch, &[0, 1], 5.0, 1.0, true);
        hockey_step(&mut tied, centre, 60.0);
        assert!(tied.sudden_death && tied.phase != OVER, "time, level: sudden death");
        assert_eq!(tied.event, Some(HockeyEvent::Sudden));
        hockey_step(&mut tied, centre, 30.0);
        assert!(tied.phase != OVER, "sudden death has no clock");
        let g1 = pitch.goals[1].clone();
        let mid = (g1.mouth[0] + g1.mouth[1]) / 2.0;
        tied.last_touch = 0;
        hockey_step(&mut tied, at(&pitch, g1.along - 20.0, mid, 266.0), 0.02);
        hockey_step(&mut tied, at(&pitch, g1.along + 8.0, mid, 266.0), 0.02);
        assert_eq!(tied.score, [1, 0]);
        assert_eq!(hockey_step(&mut tied, centre, 3.0), Some(HockeyAction::Over), "the goal in sudden death ends it after the celebration");
        let mut draw = create_hockey(&pitch, &[0, 1], 5.0, 1.0, false);
        assert_eq!(hockey_step(&mut draw, centre, 60.0), Some(HockeyAction::Over), "sudden death off: a draw");
        assert_eq!(hockey_winner(&draw), -1);
        let mut untimed = create_hockey(&pitch, &[0, 1], 5.0, 0.0, true);
        assert_eq!(hockey_time_left(&untimed), None);
        assert_eq!(hockey_step(&mut untimed, centre, 6000.0), None, "no limit: first to the goals");
    }

    // tests/extensions.test.mjs "Soccer: a ball hanging still in the air (caught on a wall) or over a touchline is out,
    // and play faces off again"
    #[test]
    fn a_ball_hanging_still_or_over_a_touchline_is_out() {
        let rink = Rink {
            frame: Frame { centre: [0.0, 0.0], u: [0.0, 1.0], v: [-1.0, 0.0] },
            ice_ft: 0.0,
            goals: vec![
                Goal { team: 0, along: -120.0, out: -1.0, mouth: [-12.0, 12.0], top: 20.0, ..Default::default() },
                Goal { team: 1, along: 120.0, out: 1.0, mouth: [-12.0, 12.0], top: 20.0, ..Default::default() },
            ],
            extent: Extent { min_a: -120.0, max_a: 120.0, min_b: -80.0, max_b: 80.0 },
            out_past: Some(8.0),
            side_out_past: Some(8.0),
            stuck_s: Some(SOCCER_STUCK_S),
            puck: Puck { radius: 4.0, start: [0.0, 4.0, 0.0], ..Default::default() },
            ..Default::default()
        };
        let mut h = create_hockey(&rink, &[0, 1], 3.0, 0.0, true);
        let dt = 1.0 / 60.0;
        let mut action = None;
        let mut t = 0.0;
        while t < SOCCER_STUCK_S - 0.2 {
            action = hockey_step(&mut h, [79.0, 30.0, 0.0], dt).or(action);
            t += dt;
        }
        assert_eq!(action, None, "not yet");
        let mut t = 0.0;
        while t < 0.4 {
            action = hockey_step(&mut h, [79.0, 30.0, 0.0], dt).or(action);
            t += dt;
        }
        assert_eq!(action, Some(HockeyAction::Reset));
        assert_eq!(h.phase, FACEOFF);
        let mut g = create_hockey(&rink, &[0, 1], 3.0, 0.0, true);
        assert_eq!(hockey_step(&mut g, [0.0, 4.0, 0.0], dt), None);
        assert_eq!(hockey_step(&mut g, [-90.0, 4.0, 0.0], dt), Some(HockeyAction::Reset));
    }
}
