//! Dust, tire tracks and sparks: the game's rules and the port's (MONSTER_EXE_ANALYSIS.md 14). Ports OpenMTM2
//! `src/game/tire-effects.js`. The dust follows the game's own rules (0x4de010 spawns a puff, 0x4deab0 decides per
//! tire); the tire tracks and the sparks are the port's additions (the game reads `tireTrackFlag` and never uses it).

/// Miles an hour in a foot a second.
pub const MPH_PER_FTS: f64 = 0.681818;
/// One puff a tire above this speed, a second at its pair with even odds above the faster one, mph.
pub const DUST_SLOW_MPH: f64 = 10.0;
pub const DUST_FAST_MPH: f64 = 20.0;
/// How often a tire's dust is decided, seconds.
pub const DUST_TICK_S: f64 = 1.0 / 15.0;
/// A hull contact makes smoke only once it has lasted this long, seconds, and then a puff this often.
pub const SMOKE_AFTER_S: f64 = 0.25;
pub const SMOKE_EVERY_S: f64 = 0.15;
/// Contact is over when no report has come for this long.
pub const CONTACT_GAP_S: f64 = 0.6;

/// The ground types whose surface flag 8 puffs dust (Cement, Dirt, Sand) and whose flag 4 keeps a tread (Dirt, Mud,
/// Grass, Gravel, Snow) (`0x4de180`).
pub const DUST_TYPES: [i32; 3] = [1, 2, 5];
pub const TRACK_TYPES: [i32; 5] = [2, 4, 6, 7, 9];
/// Whether ground of `.TTY` type `kind` raises dust (`raisesDust`).
pub fn raises_dust(kind: i32) -> bool {
    DUST_TYPES.contains(&kind)
}
/// Whether ground of `.TTY` type `kind` keeps a tread (`keepsTread`).
pub fn keeps_tread(kind: i32) -> bool {
    TRACK_TYPES.contains(&kind)
}
/// Whether the dust off ground of type `kind` is grey: Cement's (`greyDustOn`).
pub fn grey_dust_on(kind: i32) -> bool {
    kind == 1
}
/// How many of the game's puffs a tire raises off Cement (`CEMENT_DUST_SHARE`, `dustShare`).
pub const CEMENT_DUST_SHARE: f64 = 0.07125;
pub fn dust_share(kind: i32) -> f64 {
    if grey_dust_on(kind) {
        CEMENT_DUST_SHARE
    } else {
        1.0
    }
}
/// How much of that dust a tire sliding `sliding` hard raises off ground of type `kind` (`slidingDust`): off Cement as
/// much as it slides, elsewhere all.
pub fn sliding_dust(kind: i32, sliding: f64) -> f64 {
    if grey_dust_on(kind) {
        sliding.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// MTM2's stock tire, the measure of every other (`STOCK_TIRE`): 3 ft radius, 4 ft wide.
pub const STOCK_TIRE_RADIUS_FT: f64 = 3.0;
pub const STOCK_TIRE_WIDTH_FT: f64 = 4.0;

/// How much dust and how many sparks a vehicle's tires throw against a stock truck's (`wheelShare`): their volume over
/// the stock tire's, 0.02 to 2; 1 without a tire size.
pub fn wheel_share(tire: Option<(f64, f64)>) -> f64 {
    match tire {
        Some((r, w)) if r > 0.0 && w > 0.0 => ((r * r * w) / (STOCK_TIRE_RADIUS_FT.powi(2) * STOCK_TIRE_WIDTH_FT)).clamp(0.02, 2.0),
        _ => 1.0,
    }
}

/// How wide a vehicle's tracks are against a stock truck's (`treadShare`): its tire's width over 4 ft, 0.1 to 2.
pub fn tread_share(width_ft: Option<f64>) -> f64 {
    match width_ft {
        Some(w) if w > 0.0 => (w / STOCK_TIRE_WIDTH_FT).clamp(0.1, 2.0),
        _ => 1.0,
    }
}

/// Which tires puff this tick (`dustPuffs`): each on the ground above 10 mph, plus a second with even odds above 20; a
/// repeated index is the second puff. `share` is the chance each is kept.
pub fn dust_puffs(speed_ft_s: f64, on_ground: &[bool; 4], dusty: bool, share: f64, random: &mut dyn FnMut() -> f64) -> Vec<usize> {
    if !dusty {
        return Vec::new();
    }
    let mph = speed_ft_s.abs() * MPH_PER_FTS;
    if mph.is_nan() || mph <= DUST_SLOW_MPH {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, on) in on_ground.iter().enumerate() {
        if !on {
            continue;
        }
        if share >= 1.0 || random() < share {
            out.push(i);
        }
        if mph > DUST_FAST_MPH && random() < 0.5 && (share >= 1.0 || random() < share) {
            out.push(i);
        }
    }
    out
}

/// Tire tracks: a mark every `TRACK_STEP_FT` of travel, held in a ring of `TRACK_POOL` pieces, fading over the oldest
/// `TRACK_FADE_SHARE` of the ring.
pub const TRACK_STEP_FT: f64 = 3.0;
pub const TRACK_POOL: usize = 65536;
pub const TRACK_FADE_SHARE: f64 = 0.125;
pub const TRACK_FADE_PIECES: usize = 8192;
/// A jump longer than this between marks starts a new strip.
pub const TRACK_BREAK_FT: f64 = 10.0;
/// A piece is laid only where every point of it lies within this of the ground under the tire (`TRACK_LEDGE_FT`).
pub const TRACK_LEDGE_FT: f64 = 2.0;

/// Whether the points of a piece's edge (`[x, height, z]`) all lie within `TRACK_LEDGE_FT` of `floor_ft`
/// (`trackLevel`).
pub fn track_level(edge: &[[f64; 4]], floor_ft: f64) -> bool {
    edge.iter().all(|p| (p[1] - floor_ft).abs() <= TRACK_LEDGE_FT)
}

/// Whether a tire touches the floor found under its hub (`trackContact`): its tread, `radius_ft` under the hub, lies
/// within its radius of `floor_ft`. A track is a ribbon laid on the floor under the tire, so it is laid only then; a
/// tire on a steep face, a wall or the roof of a loop (a surface model, CP4_EXE_ANALYSIS.md 21.2) touches no floor under
/// its hub, and laid there the ribbon hung from the face down to the deck or the ground under it.
pub fn track_contact(hub_y: f64, radius_ft: f64, floor_ft: f64) -> bool {
    (hub_y - radius_ft - floor_ft).abs() <= radius_ft
}

/// How much of a piece of track is shown when `behind` pieces have been laid since it (`trackShown`).
pub fn track_shown(behind: usize, pool: usize, fade: usize) -> f64 {
    ((pool as f64 - 1.0 - behind as f64) / fade as f64).clamp(0.0, 1.0)
}

/// A piece is drawn on up to this long while it presses within `TRACK_PRESS_SAME` and every place passed lies within
/// `TRACK_TRUE_FT` of the longer piece (`TRACK_LONGEST_FT`).
pub const TRACK_LONGEST_FT: f64 = 15.0;
pub const TRACK_TRUE_FT: f64 = 0.03;
pub const TRACK_PRESS_SAME: f64 = 0.05;

/// Whether a piece drawn straight from edge `from` to edge `to` still passes through edge `passed` (`edgeHolds`): each
/// edge the same points across, `[x, height, z, snow]`.
pub fn edge_holds(from: &[[f64; 4]], to: &[[f64; 4]], passed: &[[f64; 4]], true_ft: f64) -> bool {
    for k in 0..passed.len() {
        let (a, b, p) = (from[k], to[k], passed[k]);
        let (abx, abz) = (b[0] - a[0], b[2] - a[2]);
        let long2 = abx * abx + abz * abz;
        if long2.is_nan() || long2 <= 1e-9 {
            return false;
        }
        let t = (((p[0] - a[0]) * abx + (p[2] - a[2]) * abz) / long2).clamp(0.0, 1.0);
        if (p[0] - a[0] - abx * t).hypot(p[2] - a[2] - abz * t) > true_ft {
            return false;
        }
        if (p[1] - (a[1] + (b[1] - a[1]) * t)).abs() > true_ft {
            return false;
        }
        if (p[3] - (a[3] + (b[3] - a[3]) * t)).abs() > true_ft {
            return false;
        }
    }
    true
}

/// Sparks (`SPARK_*`): while a hull contact scrapes faster than `SPARK_MIN_SPEED`, each `SPARK_INTERVAL_S` of contact
/// has `SPARK_CHANCE` of one; a hit harder than `SPARK_HIT_FORCE` (and `SPARK_HIT_SPEED`) a burst; tires against tires
/// `TIRE_SPARK_SHARE` of the chances.
pub const SPARK_INTERVAL_S: f64 = 0.125;
pub const SPARK_CHANCE: f64 = 0.5;
pub const SPARK_MIN_SPEED: f64 = 12.0;
pub const SPARK_HIT_SPEED: f64 = 9.0;
pub const SPARK_HIT_FORCE: f64 = 800.0;
pub const SPARK_HIT_CHANCE: f64 = 0.7;
pub const TIRE_SPARK_SHARE: f64 = 0.2;
/// A truck's hits throw a burst no more often than this, seconds.
pub const SPARK_BURST_GAP_S: f64 = 0.35;

/// How many sparks a hit of `force` throws unevenly (`sparksForHit` with a random): up to ten, each with
/// `SPARK_HIT_CHANCE * share`.
pub fn sparks_for_hit_random(force: f64, share: f64, random: &mut dyn FnMut() -> f64) -> u32 {
    if force.is_nan() || force < SPARK_HIT_FORCE {
        return 0;
    }
    let n = (2.0 + (force / 1500.0).floor()).min(10.0) as u32;
    (0..n).filter(|_| random() < SPARK_HIT_CHANCE * share).count() as u32
}

/// How many sparks a hit of `force` at `speed_ft_s` throws, counted (`sparksForHit` with a speed).
pub fn sparks_for_hit(force: f64, speed_ft_s: f64) -> u32 {
    if force.is_nan() || force < SPARK_HIT_FORCE || speed_ft_s < SPARK_HIT_SPEED {
        return 0;
    }
    ((6.0 + force / 250.0).min(28.0) * (0.35 + speed_ft_s / 45.0).min(1.0)).round() as u32
}

/// A hit's smoke (`puffsForHit`).
pub fn puffs_for_hit(force: f64) -> u32 {
    if force < 600.0 {
        0
    } else {
        (1.0 + (force / 1500.0).floor()).min(5.0) as u32
    }
}

/// Advance a contact's scrape timer by `seconds` of contact (`scrapeSparks`): `(timer, sparks)` to throw now. Below
/// `min_speed` the timer starts over; `many` the rate before 0.5.0, two sparks every interval.
pub fn scrape_sparks(timer: f64, seconds: f64, speed_ft_s: f64, share: f64, min_speed: f64, many: bool, random: &mut dyn FnMut() -> f64) -> (f64, u32) {
    if speed_ft_s.is_nan() || speed_ft_s < min_speed {
        return (0.0, 0);
    }
    let mut t = timer + seconds;
    let mut sparks = 0;
    while t >= SPARK_INTERVAL_S {
        t -= SPARK_INTERVAL_S;
        if many {
            if share >= 1.0 || random() < share {
                sparks += 2;
            }
        } else if random() < SPARK_CHANCE * share {
            sparks += 1;
        }
    }
    (t, sparks)
}

/// A hit's burst before 0.5.0 (the Sparks slider's Many) (`manySparksForHit`).
pub fn many_sparks_for_hit(force: f64) -> u32 {
    if force < 600.0 {
        0
    } else {
        (6.0 + force / 250.0).round().min(28.0) as u32
    }
}

/// The Sparks slider's level (`sparkLevel`): `sparkAmount` 0..3, 0 when the older Sparks switch is off; Normal by default.
pub fn spark_level(sparks: bool, amount: Option<u32>) -> u32 {
    if !sparks {
        return 0;
    }
    amount.filter(|l| *l <= 3).unwrap_or(2)
}

/// How a Sparks level throws (`sparkRules`): `share` scales every chance, `many` the rates before 0.5.0 and the showers.
pub fn spark_rules(level: u32) -> (f64, bool) {
    (
        match level {
            0 => 0.0,
            1 => 0.5,
            _ => 1.0,
        },
        level >= 3,
    )
}

/// The Dust slider's level (`dustLevel`).
pub fn dust_level(dust: bool, amount: Option<u32>) -> u32 {
    if !dust {
        return 0;
    }
    amount.filter(|l| *l <= 3).unwrap_or(2)
}

/// How many of a wheel's puffs every dust level keeps (`DUST_COUNT`).
pub const DUST_COUNT: f64 = 0.38556;
/// Trucks within this of one another, feet, raise their dust as a pack (`PACK_FT`).
pub const PACK_FT: f64 = 120.0;
/// How much of its dust a truck raises with `near` trucks within `PACK_FT`, itself among them (`packDust`).
pub fn pack_dust(near: usize) -> f64 {
    1.0 / (near.max(1) as f64).sqrt()
}

/// "Rich particles" dust at a level (`RICH_DUST`): its size, its life and how many puffs a wheel lays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RichDust {
    pub scale: f64,
    pub life: f64,
    pub count: f64,
}
pub fn rich_dust(level: u32) -> RichDust {
    match level {
        1 => RichDust { scale: 0.6, life: 0.6, count: 0.5 * DUST_COUNT },
        3 => RichDust { scale: 1.4, life: 1.8, count: 1.5 * DUST_COUNT },
        _ => RichDust { scale: 1.0, life: 1.0, count: DUST_COUNT },
    }
}

/// MTM2's own dust colour, "MTM2 classic dust" (`GREY_DUST_TONE`), linear.
pub const GREY_DUST_TONE: [f64; 3] = [0.36, 0.36, 0.37];

#[cfg(test)]
mod tests {
    use super::*;

    fn mph(v: f64) -> f64 {
        v / MPH_PER_FTS
    }

    #[test]
    fn dust_only_dusty_ground_above_10_mph_and_a_second_above_20_with_even_odds() {
        let all = [true; 4];
        assert!(dust_puffs(mph(30.0), &all, false, 1.0, &mut || 0.0).is_empty());
        assert!(dust_puffs(mph(9.0), &all, true, 1.0, &mut || 0.0).is_empty());
        assert_eq!(dust_puffs(mph(15.0), &all, true, 1.0, &mut || 0.0), [0, 1, 2, 3]);
        assert_eq!(dust_puffs(mph(25.0), &[true, false, false, false], true, 1.0, &mut || 0.0), [0, 0]);
        assert_eq!(dust_puffs(mph(25.0), &[true, false, false, false], true, 1.0, &mut || 0.9), [0]);
    }

    #[test]
    fn which_surfaces_raise_dust_and_keep_a_tread() {
        assert_eq!((1..=14).filter(|t| raises_dust(*t)).collect::<Vec<_>>(), [1, 2, 5]);
        assert_eq!((1..=14).filter(|t| keeps_tread(*t)).collect::<Vec<_>>(), [2, 4, 6, 7, 9]);
        assert!(grey_dust_on(1) && !grey_dust_on(2));
        assert_eq!(dust_share(1), CEMENT_DUST_SHARE);
        assert_eq!(dust_share(2), 1.0);
        assert_eq!(sliding_dust(1, 0.4), 0.4);
        assert_eq!(sliding_dust(2, 0.0), 1.0);
    }

    #[test]
    fn a_track_lasts_until_the_ring_comes_round_to_it() {
        assert_eq!(TRACK_FADE_PIECES, (TRACK_POOL as f64 * TRACK_FADE_SHARE).round() as usize);
        assert_eq!(track_shown(0, TRACK_POOL, TRACK_FADE_PIECES), 1.0);
        assert_eq!(track_shown(TRACK_POOL - TRACK_FADE_PIECES - 1, TRACK_POOL, TRACK_FADE_PIECES), 1.0);
        assert!((track_shown(TRACK_POOL - 1 - TRACK_FADE_PIECES / 2, TRACK_POOL, TRACK_FADE_PIECES) - 0.5).abs() < 1e-9);
        assert_eq!(track_shown(TRACK_POOL - 1, TRACK_POOL, TRACK_FADE_PIECES), 0.0);
    }

    #[test]
    fn a_straight_piece_is_drawn_on_and_a_track_never_hangs_off_a_ledge() {
        let edge = |x: f64, z: f64, h: f64| vec![[x - 1.0, h, z, 0.0], [x + 1.0, h, z, 0.0]];
        assert!(edge_holds(&edge(0.0, 0.0, 0.0), &edge(0.0, 12.0, 0.0), &edge(0.0, 6.0, 0.0), TRACK_TRUE_FT));
        assert!(!edge_holds(&edge(0.0, 0.0, 0.0), &edge(0.0, 12.0, 0.0), &edge(0.1, 6.0, 0.0), TRACK_TRUE_FT));
        assert!(!edge_holds(&edge(0.0, 0.0, 0.0), &edge(0.0, 12.0, 0.0), &edge(0.0, 6.0, 0.1), TRACK_TRUE_FT));
        assert!(!edge_holds(&edge(0.0, 0.0, 0.0), &edge(0.0, 0.0, 0.0), &edge(0.0, 0.0, 0.0), TRACK_TRUE_FT));
        assert!(track_level(&edge(0.0, 0.0, 11.5), 10.0));
        assert!(!track_level(&edge(0.0, 0.0, 12.5), 10.0));
    }

    #[test]
    fn sparks_uneven_while_scraping_none_when_slow_a_burst_for_a_hard_hit() {
        assert_eq!(scrape_sparks(0.1, 0.2, 5.0, 1.0, SPARK_MIN_SPEED, false, &mut || 0.0), (0.0, 0));
        let (t, n) = scrape_sparks(0.0, 0.5, 30.0, 1.0, SPARK_MIN_SPEED, false, &mut || 0.0);
        assert_eq!(n, 4);
        assert!(t.abs() < 1e-9);
        assert_eq!(scrape_sparks(0.0, 0.5, 30.0, 1.0, SPARK_MIN_SPEED, false, &mut || 0.9).1, 0);
        assert_eq!(scrape_sparks(0.0, 0.5, 30.0, 1.0, SPARK_MIN_SPEED, true, &mut || 0.9).1, 8);
        assert_eq!(sparks_for_hit_random(700.0, 1.0, &mut || 0.0), 0);
        assert_eq!(sparks_for_hit_random(30000.0, 1.0, &mut || 0.0), 10);
        assert_eq!(sparks_for_hit(5000.0, 5.0), 0);
        assert_eq!(sparks_for_hit(5000.0, 30.0), 26);
        assert_eq!(many_sparks_for_hit(500.0), 0);
        assert_eq!(many_sparks_for_hit(100000.0), 28);
        assert_eq!(sparks_for_hit_random(1e30, 1.0, &mut || 0.0), 10);
        assert_eq!(sparks_for_hit_random(f64::INFINITY, 1.0, &mut || 0.0), 10);
        assert_eq!(puffs_for_hit(500.0), 0);
        assert_eq!(puffs_for_hit(100000.0), 5);
        assert_eq!(puffs_for_hit(1e30), 5);
        assert_eq!(puffs_for_hit(f64::INFINITY), 5);
    }

    #[test]
    fn the_sliders() {
        assert_eq!(spark_level(false, Some(3)), 0);
        assert_eq!(spark_level(true, None), 2);
        assert_eq!(spark_level(true, Some(7)), 2);
        assert_eq!(spark_rules(0), (0.0, false));
        assert_eq!(spark_rules(1), (0.5, false));
        assert_eq!(spark_rules(3), (1.0, true));
        assert_eq!(dust_level(true, Some(1)), 1);
        assert!(rich_dust(1).scale < rich_dust(2).scale && rich_dust(3).life > rich_dust(2).life);
    }

    #[test]
    fn a_pack_raises_less_dust_and_small_wheels_throw_less() {
        assert_eq!(pack_dust(1), 1.0);
        assert_eq!(pack_dust(4), 0.5);
        assert_eq!(pack_dust(0), 1.0);
        assert_eq!(wheel_share(None), 1.0);
        assert!((wheel_share(Some((3.0, 4.0))) - 1.0).abs() < 1e-12);
        assert!((wheel_share(Some((1.27, 0.8))) - 0.0358).abs() < 0.001);
        assert_eq!(tread_share(Some(0.8)), 0.2);
        assert_eq!(tread_share(Some(0.1)), 0.1);
    }

    // tests/tire-effects.test.mjs: "a tire lays a track only on the floor under its hub: not on a loop's wall or roof".
    #[test]
    fn a_tire_lays_a_track_only_on_the_floor_under_its_hub() {
        // On level ground the tread is a radius under the hub, the tire a little squashed or not.
        assert!(track_contact(12.75, 2.75, 10.0));
        assert!(track_contact(12.2, 2.75, 10.0));
        // Upside down on a loop's roof at 220 ft: the floor under the hub is the deck at 10 ft.
        assert!(!track_contact(217.0, 2.75, 10.0));
        // On a wall: the floor under the hub is the loop's lower curve, well under the tread.
        assert!(!track_contact(60.0, 2.75, 52.0));
    }
}
