//! The cockpit view's rules, ported from OpenMTM2 `src/render/cockpit.js`: the panel the head faces, the steering
//! wheel frame, the finder's angle and colour, and the finder ring's look from its art; and the rear-view mirror's
//! second view as `src/ui/screens/race.js` draws it (`mirrorShown`, View Forward's switch, `renderMirror`).

/// The panel for a head turn (16-bit angle: 0 ahead, 0x4000 right, 0x8000 back, 0xc000 left).
pub fn panel_for_look(turn: u32) -> &'static str {
    match turn & 0xffff {
        0x4000 => "right",
        0x8000 => "back",
        0xc000 => "left",
        _ => "front",
    }
}

/// The steering lock (radians) at which the wheel frames reach 35 degrees.
const STEER_LOCK: f64 = 0.45;

/// `wheelFrame`: `C00`, or `L`/`R` and the angle in 5 degree steps (left is negative).
pub fn wheel_frame(steer: f64) -> String {
    let degrees = (steer / STEER_LOCK * 35.0).clamp(-35.0, 35.0);
    let step = ((degrees.abs() / 5.0).round() * 5.0) as u32;
    if step == 0 {
        "C00".into()
    } else {
        format!("{}{:02}", if degrees < 0.0 { "L" } else { "R" }, step)
    }
}

/// The 15 wheel frames' names (worker/cockpit-art.js `WHEEL_KEYS`).
pub fn wheel_keys() -> Vec<String> {
    std::iter::once("C00".to_string()).chain((1..=7).flat_map(|k| [format!("L{:02}", k * 5), format!("R{:02}", k * 5)])).collect()
}

/// `finderAngle`: degrees anticlockwise from the right with 90 straight ahead. The target is read at the world
/// copy nearest the truck (OpenMTM2 `finderAngle`), so a checkpoint across the world seam is the short way round.
pub fn finder_angle(from: [f64; 3], yaw: f64, to: [f64; 3], world_ft: f64) -> f64 {
    let dx = crate::hud::course_map::map_wrap(to[0] - from[0], world_ft);
    let dz = crate::hud::course_map::map_wrap(to[2] - from[2], world_ft);
    let world = dz.atan2(dx).to_degrees();
    ((world + yaw.to_degrees()) % 360.0 + 360.0) % 360.0
}

/// Green while the target is within 22.5 degrees of straight ahead.
pub fn finder_lined_up(angle: f64) -> bool {
    (67.5..=112.5).contains(&angle)
}

/// `ringShape`: the ring's colour and inner and outer radii from its 60 x 60 art (alpha 0 is cut out).
pub fn ring_shape(rgba: Option<(&[u8], usize, usize)>) -> ([u8; 3], f64, f64) {
    let fallback = ([0, 0, 0x80], 22.0, 30.0);
    let Some((px, w, h)) = rgba else { return fallback };
    let (mut n, mut r, mut g, mut b) = (0u64, 0u64, 0u64, 0u64);
    let (mut inner, mut outer) = (f64::INFINITY, 0.0f64);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            if px.get(i + 3).copied().unwrap_or(0) == 0 {
                continue;
            }
            n += 1;
            r += px[i] as u64;
            g += px[i + 1] as u64;
            b += px[i + 2] as u64;
            let d = (x as f64 + 0.5 - w as f64 / 2.0).hypot(y as f64 + 0.5 - h as f64 / 2.0);
            inner = inner.min(d);
            outer = outer.max(d);
        }
    }
    if n == 0 {
        return fallback;
    }
    let avg = |v: u64| (v as f64 / n as f64).round() as u8;
    ([avg(r), avg(g), avg(b)], inner.floor(), outer.ceil())
}

/// The shade level the game gives the cockpit art in each weather, 1 Cloudy to 8 Pitch Black (`0x4ec530`); Clear
/// has none (worker/cockpit-art.js `COCKPIT_SHADE`).
pub const COCKPIT_SHADE: [Option<usize>; 9] = [None, Some(13), Some(14), Some(12), Some(13), Some(14), Some(11), Some(8), Some(5)];
/// `FOG\VGA.LTE`: 32 rows of 256 colour indices.
pub const SHADE_ROWS: usize = 32;

/// The shade level for a weather (none for Clear or a weather past Pitch Black).
pub fn cockpit_shade_level(weather: i32) -> Option<usize> {
    // At a time of day of its own the darker of the two rows, the lower.
    [crate::weather::plain_weather(weather), crate::weather::dark_of(weather)].into_iter().filter_map(|w| COCKPIT_SHADE[w as usize]).min()
}

/// `shadeRow`: the 256 indices a shade level maps a colour to, from the table's bytes; `None` for a table shorter
/// than its 32 rows. Level n is row n - 1, held to the table.
pub fn shade_row(lte: &[u8], level: usize) -> Option<&[u8]> {
    if lte.len() < SHADE_ROWS * 256 {
        return None;
    }
    let row = level.saturating_sub(1).min(SHADE_ROWS - 1);
    Some(&lte[row * 256..row * 256 + 256])
}

/// `shadeIndices`: indexed pixels moved through a shade row (index 0, the cutout, stays).
pub fn shade_indices(raw: &[u8], row: Option<&[u8]>) -> Vec<u8> {
    match row {
        None => raw.to_vec(),
        Some(row) => raw.iter().map(|&p| if p == 0 { 0 } else { row[p as usize] }).collect(),
    }
}

/// The game's own nearest-colour weights (`0x55d230`): red, green, blue, and the brightness term.
const NEAREST_WEIGHTS: [f64; 4] = [0.3, 0.59, 0.11, 0.15];
const INV_SQRT3: f64 = 0.57735027;
/// An LVL's line 1 on an old-MTM level, which takes `ART\OLDMTM.ACT` and `FOG\OLDMTM.MAP` (cockpit-art.js).
pub const OLD_MTM_LEVEL: f64 = 4.0;

/// `nearestEntry`: the palette entry from `lo` to `hi` nearest the colour (r, g, b), the first of equals, as
/// `0x55d230` weighs it. `bright` holds each entry's `|rgb| / sqrt(3)` (`0xaed3c8`), or is None when the game's table
/// is still zero. `palette` is an .ACT's bytes as the game reads them.
pub fn nearest_entry(palette: &[u8], r: f64, g: f64, b: f64, lo: usize, hi: usize, bright: Option<&[f32]>) -> u8 {
    let light = ((r * r + g * g + b * b).sqrt() * INV_SQRT3) as f32 as f64;
    let mut best = lo;
    let mut best_distance = 1e30f32 as f64;
    for i in lo..=hi {
        let dr = r - palette[i * 3] as f64;
        let dg = g - palette[i * 3 + 1] as f64;
        let db = b - palette[i * 3 + 2] as f64;
        let dl = (light - bright.map_or(0.0, |t| t[i] as f64)).abs();
        let distance = db * db * NEAREST_WEIGHTS[2] + dg * dg * NEAREST_WEIGHTS[1] + dl * dl * NEAREST_WEIGHTS[3] + dr * dr * NEAREST_WEIGHTS[0];
        if distance < best_distance {
            best_distance = distance as f32 as f64;
            best = i;
        }
    }
    best as u8
}

/// `buildPaletteLookup`: the RGB555 lookup the game builds when a level has no `FOG\<palette>.MAP` (`0x55f310`):
/// each cell's colour (r5 * 8, g5 * 8, b5 * 8) matched to entries 10 to 229, entry 0 kept 0; with the entries'
/// brightness table it fills on the way.
pub fn build_palette_lookup(palette: &[u8]) -> (Vec<u8>, Vec<f32>) {
    let bright: Vec<f32> = (0..256)
        .map(|i| {
            let (r, g, b) = (palette[i * 3] as f64, palette[i * 3 + 1] as f64, palette[i * 3 + 2] as f64);
            ((r * r + g * g + b * b).sqrt() * INV_SQRT3) as f32
        })
        .collect();
    let mut lookup = Vec::with_capacity(32768);
    for r5 in 0..32 {
        for g5 in 0..32 {
            for b5 in 0..32 {
                lookup.push(nearest_entry(palette, (r5 * 8) as f64, (g5 * 8) as f64, (b5 * 8) as f64, 10, 229, Some(&bright)));
            }
        }
    }
    lookup[0] = 0;
    (lookup, bright)
}

/// `raceShadeRow`: the race's light table row for a level from 1 to 16 (`0x55ec60`, built from the level's palette as
/// a race loads): entries 10 to 245 go to the entry from 10 to 245 nearest their colour at level / 16 of the way from
/// entry 0's (black in every stock palette), entries 0 to 9 and 246 to 255 stay.
pub fn race_shade_row(palette: &[u8], level: usize, bright: Option<&[f32]>) -> Vec<u8> {
    let mut row = vec![0u8; 256];
    for (i, out) in row.iter_mut().enumerate() {
        if !(10..=245).contains(&i) {
            *out = i as u8;
            continue;
        }
        // The game adds a sixteenth of the way once per row, in single precision, and truncates.
        let at = [0, 1, 2].map(|c| {
            let step = (palette[i * 3 + c] as f32 - palette[c] as f32) * 0.0625;
            let mut sum = 0f32;
            for _ in 0..level {
                sum += step;
            }
            sum.trunc() as f64
        });
        *out = nearest_entry(palette, at[0], at[1], at[2], 10, 245, bright);
    }
    row
}

/// `toRacePalette`: a bitmap's indices moved into the race's palette (`0x4e4250`): each colour of its own palette
/// (raw .ACT bytes) through the RGB555 lookup; index 0, the cutout, stays 0.
pub fn to_race_palette(raw: &[u8], own: &[u8], lookup: &[u8]) -> Vec<u8> {
    let mut map = [0u8; 256];
    for (i, m) in map.iter_mut().enumerate().skip(1) {
        let (r, g, b) = (own[i * 3] as usize >> 3, own[i * 3 + 1] as usize >> 3, own[i * 3 + 2] as usize >> 3);
        *m = lookup[(r << 10) | (g << 5) | b];
    }
    raw.iter().map(|&p| map[p as usize]).collect()
}

/// The rear-view mirror's camera (race.js `mirrorCamera`): 40 degrees top to bottom, its window's shape, the
/// cockpit's near plane and the race's draw distance.
pub const MIRROR_FOV_DEG: f64 = 40.0;
/// The mirror's picture is this many times its window's 640 x 480 pixels each way (`mirrorTarget`).
pub const MIRROR_TARGET_SCALE: u32 = 2;
/// The mirror's picture is drawn again every this many frames (race.js: `mirrorTick++ % 2`).
pub const MIRROR_EVERY_FRAMES: u32 = 2;

/// What decides whether the cockpit's mirror shows (race.js `mirrorShown`, `cockpit2dShown`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MirrorCase {
    /// The view (0 the cockpit).
    pub view: u32,
    /// The Dashboard key's state in the cockpit (0 the full cockpit).
    pub dash_mode: u32,
    /// The switch View Forward flips (`settings.mirrorOn`).
    pub mirror_on: bool,
    /// The head's turn (`cockpitTurn`, 0 facing forward).
    pub turn: u32,
    /// The free camera is flying.
    pub flying: bool,
    /// The truck the cockpit sits in has a 3D cockpit, or it is still being read (the 2D one is then not shown).
    pub cockpit3d: bool,
}

/// The 2D cockpit is shown (`cockpit2dShown`).
pub fn cockpit2d_shown(c: &MirrorCase) -> bool {
    c.view == 0 && c.dash_mode == 0 && !c.flying && !c.cockpit3d
}

/// The 2D cockpit's live mirror is drawn (`mirrorShown`): the full 2D cockpit facing forward, switched on.
pub fn mirror_shown(c: &MirrorCase) -> bool {
    c.view == 0 && c.dash_mode == 0 && c.mirror_on && c.turn == 0 && cockpit2d_shown(c)
}

/// View Forward switches the mirror (0x4ed1c0): in the full cockpit, facing forward, not while GOLD's Z mode zooms.
pub fn view_forward_switches_mirror(view: u32, dash_mode: u32, turn: u32, zooming: bool) -> bool {
    view == 0 && dash_mode == 0 && turn == 0 && !zooming
}

/// The mirror's picture in pixels, for its window `[x, y, w, h]` of the 640 x 480 layout (`mirrorTarget`).
pub fn mirror_target_size(window: [f64; 4]) -> [u32; 2] {
    [(window[2].max(1.0) as u32) * MIRROR_TARGET_SCALE, (window[3].max(1.0) as u32) * MIRROR_TARGET_SCALE]
}

#[cfg(test)]
mod tests {
    /// A darker row maps each colour to a darker entry of the same palette; the cutout and the reserved ends stay.
    #[test]
    fn the_race_light_table_darkens_into_the_palette() {
        let pal: Vec<u8> = (0..256).flat_map(|i| [i as u8, i as u8, i as u8]).collect();
        let row = race_shade_row(&pal, 8, None);
        assert_eq!(row[5], 5);
        assert_eq!(row[250], 250);
        assert_eq!(row[200], 100);
        let (lookup, _) = build_palette_lookup(&pal);
        assert_eq!(lookup[0], 0);
        let own: Vec<u8> = (0..256).flat_map(|i| [i as u8, i as u8, i as u8]).collect();
        assert_eq!(to_race_palette(&[0, 200], &own, &lookup), vec![0, 200]);
    }

    use super::*;

    #[test]
    fn wheel_frames() {
        assert_eq!(wheel_frame(0.0), "C00");
        assert_eq!(wheel_frame(0.01), "C00");
        assert_eq!(wheel_frame(-0.45), "L35");
        assert_eq!(wheel_frame(0.45), "R35");
        assert_eq!(wheel_frame(0.9), "R35");
        assert_eq!(wheel_frame(0.45 / 7.0), "R05");
        assert_eq!(wheel_keys().len(), 15);
    }

    #[test]
    fn finder() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} vs {b}");
        near(finder_angle([0.0; 3], 0.0, [0.0, 0.0, 100.0], 8192.0), 90.0);
        near(finder_angle([0.0; 3], 0.0, [100.0, 0.0, 0.0], 8192.0), 0.0);
        near(finder_angle([0.0; 3], std::f64::consts::FRAC_PI_2, [100.0, 0.0, 0.0], 8192.0), 90.0);
        near(finder_angle([0.0; 3], 0.0, [-100.0, 0.0, 0.0], 8192.0), 180.0);
        // Across the seam the target is the short way round, not across the whole world.
        near(finder_angle([50.0, 0.0, 100.0], 0.0, [8150.0, 0.0, 100.0], 8192.0), 180.0);
        near(finder_angle([100.0, 0.0, 50.0], 0.0, [100.0, 0.0, 8170.0], 8192.0), 270.0);
        near(finder_angle([100.0, 0.0, 100.0], 0.0, [100.0, 0.0, 1100.0], 1024.0), 270.0);
        assert!(finder_lined_up(90.0) && finder_lined_up(70.0) && !finder_lined_up(60.0) && !finder_lined_up(120.0));
        assert_eq!(panel_for_look(0x8000), "back");
        assert_eq!(panel_for_look(0x12000), "front");
    }

    #[test]
    fn ring_from_art() {
        let (w, h) = (60usize, 60usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let d = (x as f64 + 0.5 - 30.0).hypot(y as f64 + 0.5 - 30.0);
                if (22.1..=29.9).contains(&d) {
                    rgba[(y * w + x) * 4..][..4].copy_from_slice(&[0, 0, 128, 255]);
                }
            }
        }
        assert_eq!(ring_shape(Some((&rgba, w, h))), ([0, 0, 128], 22.0, 30.0));
        assert_eq!(ring_shape(None), ([0, 0, 128], 22.0, 30.0));
    }

    // tests/mirror.test.mjs and race.js's `mirrorShown`.
    #[test]
    fn the_mirror() {
        let on = MirrorCase { mirror_on: true, ..Default::default() };
        assert!(mirror_shown(&on));
        assert!(!mirror_shown(&MirrorCase { mirror_on: false, ..on }), "off until View Forward switches it on");
        assert!(!mirror_shown(&MirrorCase { turn: 0x8000, ..on }), "not with the head turned");
        assert!(!mirror_shown(&MirrorCase { dash_mode: 1, ..on }));
        assert!(!mirror_shown(&MirrorCase { view: 2, ..on }));
        assert!(!mirror_shown(&MirrorCase { cockpit3d: true, ..on }), "the 3D cockpit draws its own");
        assert!(!mirror_shown(&MirrorCase { flying: true, ..on }));
        assert!(view_forward_switches_mirror(0, 0, 0, false));
        assert!(!view_forward_switches_mirror(0, 0, 0x4000, false));
        assert!(!view_forward_switches_mirror(0, 0, 0, true));
        assert_eq!(mirror_target_size([248.0, 8.0, 144.0, 40.0]), [288, 80]);
        assert_eq!(MIRROR_EVERY_FRAMES, 2);
    }

    // worker/cockpit-art.js `COCKPIT_SHADE`, `shadeRow`, `shadeIndices`, every weather.
    #[test]
    fn the_cockpit_art_in_the_weather() {
        // A table whose row r maps index i to (i + r) % 256, so the row a level reads is plain to see.
        let lte: Vec<u8> = (0..SHADE_ROWS * 256).map(|k| ((k % 256 + k / 256) % 256) as u8).collect();
        let raw = [0u8, 1, 100, 255];
        let want: [(i32, Option<[u8; 4]>); 11] = [
            (0, None),
            (1, Some([0, 13, 112, 11])),
            (2, Some([0, 14, 113, 12])),
            (3, Some([0, 12, 111, 10])),
            (4, Some([0, 13, 112, 11])),
            (5, Some([0, 14, 113, 12])),
            (6, Some([0, 11, 110, 9])),
            (7, Some([0, 8, 107, 6])),
            (8, Some([0, 5, 104, 3])),
            (9, Some([0, 11, 110, 9])),
            (24, None),
        ];
        for (weather, px) in want {
            let row = cockpit_shade_level(weather).and_then(|l| shade_row(&lte, l));
            let out = shade_indices(&raw, row);
            assert_eq!(out, px.map(|p| p.to_vec()).unwrap_or(raw.to_vec()), "weather {weather}");
        }
        assert_eq!(shade_row(&lte[..8191], 8), None, "a short table shades nothing");
        assert_eq!(shade_row(&lte, 99).map(|r| r[0]), Some(31), "held to the last row");
    }
}
