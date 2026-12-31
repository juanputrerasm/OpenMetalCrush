//! The race HUD's art from the install, read once a race: the game's bitmap fonts (`ART\FNT1_480`, `FNT2_480`,
//! `FNTO_480`, as race.js loads them), the dashboard needle (OpenMTM2 `src/worker/asset-worker.js` `needle`:
//! `MODELS\NEEDLE.BIN` as flat shapes) and the cockpit art of `COCKPIT.POD` (`src/worker/cockpit-art.js`
//! `loadCockpit`: the `DATA\POWERBIG.480` layout, the four panels, the wheel and shifter frames, the shift light, the
//! mirror frame and the finder's pieces, darkened in the weather as the game darkens them).

use omc_assets::pod_set::PodSet;
use omc_render::SpriteImage;
use omc_ui::bitmap::font::{Font, Glyph};
use openphotex::mtm::cockpit::{parse_cockpit_layout, MtmCockpitLayout};
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::raw::decode_indexed_image;
use std::collections::HashMap;
use std::sync::Arc;

/// The HUD's image ids: apart from each other, in the HUD's own texture set.
const FONT_IDS: [u64; 3] = [0x4855_4400, 0x4855_4401, 0x4855_4402];
static NEXT_ART: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x4855_5000);

fn next_id() -> u64 {
    NEXT_ART.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A needle facet group: its colour (0xRRGGBB) and its triangles' corners `[x, y]`, y up, the tip along +y.
#[derive(Debug, Clone, PartialEq)]
pub struct NeedleShape {
    pub color: u32,
    pub points: Vec<[f32; 2]>,
}

/// The cockpit set (`loadCockpit`): every image with pure black cut out.
#[derive(Clone)]
pub struct CockpitArt {
    /// The 2D cockpit's layout; None with the finder's art alone (no `DATA\POWERBIG.480`: the free pack ships only Fila's
    /// 3D cockpit, user 2026-12-15), when only the finder is drawn.
    pub layout: Option<MtmCockpitLayout>,
    /// front, left, right, back.
    pub panels: HashMap<&'static str, SpriteImage>,
    pub wheel: HashMap<String, SpriteImage>,
    pub shifter: HashMap<&'static str, SpriteImage>,
    pub shifter_backlit: HashMap<&'static str, SpriteImage>,
    pub shift_light: Option<SpriteImage>,
    pub mirror: Option<SpriteImage>,
    /// ring, arrowGreen, arrowRed, dotGreen, dotRed.
    pub finder: HashMap<&'static str, SpriteImage>,
}

#[derive(Clone, Default)]
pub struct HudArt {
    /// FNT1_480: the HUD's rows, the gauges' numbers, the name tags.
    pub hud: Option<Arc<Font>>,
    /// FNT2_480: the caption bar's messages.
    pub message: Option<Arc<Font>>,
    /// FNTO_480: the timing board's Small LCD font.
    pub lcd: Option<Arc<Font>>,
    pub needle: Option<Vec<NeedleShape>>,
    pub cockpit: Option<Arc<CockpitArt>>,
    /// The loading screen (`ART\DATA480.RAW`, KOTH for a Summit Rumble), for the board of the race's end.
    pub loading: Option<SpriteImage>,
}

pub fn image_of(font: &Font) -> SpriteImage {
    SpriteImage { id: font.sheet.id, width: font.sheet.width, height: font.sheet.height, rgba: font.sheet.rgba.clone() }
}

impl HudArt {
    /// `race_type`: "summit" takes the Summit Rumble's loading screen.
    /// `sit` is the track's .SIT path, in the view its game has, whose level palette the cockpit art is darkened in (`race_colours`).
    pub fn load(vfs: &PodSet, weather: i32, race_type: &str, sit: Option<(&PodSet, &str)>) -> HudArt {
        let font = |stem: &str, id: u64| {
            omc_assets::ui_art::bitmap_font(vfs, stem)
                .map(|f| Arc::new(Font::new(id, f.width, f.height, f.line_height, f.glyphs.iter().map(|(c, g)| (*c, Glyph { x: g.x, y: g.y, w: g.w, h: g.h })), &f.mask)))
        };
        HudArt {
            hud: font("FNT1_480", FONT_IDS[0]),
            message: font("FNT2_480", FONT_IDS[1]),
            lcd: font("FNTO_480", FONT_IDS[2]),
            needle: needle(vfs),
            cockpit: cockpit(vfs, weather, sit).map(Arc::new),
            loading: omc_assets::ui_art::loading_screen(vfs, race_type)
                .map(|i| SpriteImage { id: next_id(), width: i.width as u32, height: i.height as u32, rgba: Arc::new(i.rgba) }),
        }
    }
}

impl HudArt {
    /// Options' "OpenMTM2 font in-game" (race.js `useSystemFont(settings.systemFont)` before the race's fonts load,
    /// bitmap-text.js `loadFont`): each bitmap font becomes OpenMTM2's own (Russo One) as tall as its line. From
    /// v0.8.0 a font the archives lack becomes it too, chosen or not, as tall as the retail sheet's line
    /// (`STOCK_LINE_HEIGHT`): the free pack ships no bitmap font.
    pub fn with_system_font(mut self, on: bool) -> HudArt {
        use omc_ui::bitmap::font::stock_line_height;
        let swap = |f: &mut Option<Arc<Font>>, stem: &str| {
            if on || f.is_none() {
                *f = Some(Arc::new(Font::system(f.as_ref().map_or_else(|| stock_line_height(stem), |f| f.line_height))));
            }
        };
        swap(&mut self.hud, "FNT1_480");
        swap(&mut self.message, "FNT2_480");
        swap(&mut self.lcd, "FNTO_480");
        self
    }
}

fn read(vfs: &PodSet, path: &str) -> Option<Vec<u8>> {
    vfs.read(path).ok().flatten()
}

/// `needle`: the model's meshes as flat shapes.
fn needle(vfs: &PodSet) -> Option<Vec<NeedleShape>> {
    let model = omc_assets::model::decode_model(&read(vfs, "MODELS\\NEEDLE.BIN")?, "NEEDLE.BIN", 1.0)?;
    let shapes: Vec<NeedleShape> =
        model.meshes.iter().map(|m| NeedleShape { color: m.color.unwrap_or(0xffffff) & 0xffffff, points: m.positions.as_chunks::<3>().0.iter().map(|p| [p[0], p[1]]).collect() }).collect();
    (!shapes.is_empty()).then_some(shapes)
}

/// `stemOf`: a name without its folder and `.RAW`, upper case.
fn stem_of(name: &str) -> String {
    let title = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let upper = title.to_uppercase();
    upper.strip_suffix(".RAW").unwrap_or(&upper).to_string()
}

/// The 2D shifter's old red highlight, separated from static red artwork by comparing all six frames.
fn red_signal(px: &[u8]) -> u8 {
    if px[3] < 128 || px[0] < 65 { return 0; }
    px[0].saturating_sub(px[1].max(px[2]))
}

fn recolor_shifter(
    shaded: &HashMap<&'static str, SpriteImage>,
    source: &HashMap<&'static str, SpriteImage>,
) -> (HashMap<&'static str, SpriteImage>, HashMap<&'static str, SpriteImage>) {
    use omc_rules::cockpit3d::GEAR_KEYS;
    use omc_rules::hud::gauges::gear_color;
    let Some(first) = source.get("P") else { return (shaded.clone(), shaded.clone()); };
    let n = first.rgba.len();
    // Do not guess at the highlight's location if a custom cockpit lacks any of its frames.
    if GEAR_KEYS.iter().any(|k| source.get(*k).is_none_or(|img| img.rgba.len() != n || img.width != first.width || img.height != first.height)
        || shaded.get(*k).is_none_or(|img| img.rgba.len() != n || img.width != first.width || img.height != first.height)) {
        return (shaded.clone(), shaded.clone());
    }
    let mut masks = vec![None; n / 4];
    let mut peaks = [0u8; 6];
    for (i, mask) in masks.iter_mut().enumerate() {
        let mut signals = [0u8; 6];
        for (g, key) in GEAR_KEYS.iter().enumerate() {
            signals[g] = red_signal(&source[*key].rgba[4 * i..4 * i + 4]);
        }
        if let Some((g, &best)) = signals.iter().enumerate().max_by_key(|(_, v)| *v) {
            let other = signals.iter().enumerate().filter(|(j, _)| *j != g).map(|(_, &v)| v).max().unwrap_or(0);
            let strength = best.saturating_sub(other);
            if best >= 45 && strength >= 32 {
                *mask = Some((g, strength));
                peaks[g] = peaks[g].max(strength);
            }
        }
    }
    let mut day = HashMap::new();
    let mut night = HashMap::new();
    for (g, key) in GEAR_KEYS.into_iter().enumerate() {
        let img = &shaded[key];
        let mut active = img.rgba.as_ref().clone();
        for (i, &mask) in masks.iter().enumerate() {
            let Some((legend, strength)) = mask else { continue; };
            if legend != g { continue; }
            let start = i * 4;
            if u16::from(strength) * 100 >= u16::from(peaks[g]) * 60 {
                active[start..start + 3].copy_from_slice(&gear_color(g as i32 + 1));
            } else {
                // Remove the weak fringe only where the other frames agree on the
                // original background. Leave ambiguous moving lever pixels alone.
                let other: Vec<&[u8]> = GEAR_KEYS.iter().enumerate().filter(|(j, _)| *j != g)
                    .map(|(_, k)| &shaded[*k].rgba[start..start + 4]).collect();
                if let Some(&base) = other.iter().find(|&&px| other.iter().filter(|&&p| p == px).count() >= 3) {
                    active[start..start + 4].copy_from_slice(base);
                } else {
                    let col = gear_color(g as i32 + 1).map(|v| ((u16::from(v) * u16::from(source[key].rgba[start]) + 127) / 255) as u8);
                    active[start..start + 3].copy_from_slice(&col);
                }
            }
        }
        let image = SpriteImage { id: next_id(), width: img.width, height: img.height, rgba: Arc::new(active) };
        // No inactive backlighting; both headlight states share the same image.
        day.insert(key, image.clone());
        night.insert(key, image);
    }
    (day, night)
}

/// A race's colours for the cockpit art (cockpit-art.js `raceColours`, `paletteSet`): a palette's .ACT bytes as the
/// game reads them, as drawn, and its RGB555 lookup (`FOG\\<stem>.MAP`, or built as the game builds it, with the
/// brightness table it fills).
struct RaceColours {
    act: Vec<u8>,
    palette: Vec<u8>,
    lookup: Vec<u8>,
    bright: Option<Vec<f32>>,
}

/// `paletteSet`: `ART\\<stem>.ACT` with its lookup `FOG\\<stem>.MAP`.
fn palette_set(vfs: &PodSet, stem: &str) -> Option<RaceColours> {
    let bytes = read(vfs, &format!("ART\\{stem}.ACT"))?;
    let palette = decode_act_palette(&bytes)?;
    let act = bytes.get(..768)?.to_vec();
    if let Some(map) = read(vfs, &format!("FOG\\{stem}.MAP")).filter(|m| m.len() >= 32768) {
        return Some(RaceColours { act, palette, lookup: map[..32768].to_vec(), bright: None });
    }
    let (lookup, bright) = omc_rules::hud::cockpit::build_palette_lookup(&act);
    Some(RaceColours { act, palette, lookup, bright: Some(bright) })
}

/// The last part of a POD path.
fn title_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// `raceColours`: the track's level palette (its .SIT's .LVL's .ACT; `ART\\OLDMTM.ACT` on an old-MTM level), or None
/// for a track without an MTM2 level palette.
fn race_colours(vfs: &PodSet, sit_path: &str) -> Option<RaceColours> {
    let sit_bytes = read(vfs, sit_path)?;
    let title = title_of(sit_path);
    let stem = title.split('.').next().unwrap_or(title).to_uppercase();
    let sit = openphotex::mtm::sit::parse_mtm_sit(&sit_bytes, title, 0.0);
    let lvl_title = if sit.lvl_name.is_empty() { format!("{stem}.LVL") } else { title_of(&sit.lvl_name).to_string() };
    let lvl_bytes = read(vfs, &format!("LEVELS\\{lvl_title}")).or_else(|| read(vfs, &format!("LEVELS\\{stem}.LVL")))?;
    let lvl = openphotex::mtm::sit::parse_mtm_lvl(&lvl_bytes)?;
    let act_stem = if lvl.level_type == omc_rules::hud::cockpit::OLD_MTM_LEVEL {
        "OLDMTM".to_string()
    } else if !lvl.act_name.is_empty() {
        let t = title_of(&lvl.act_name);
        t.split('.').next().unwrap_or(t).to_uppercase()
    } else {
        return None;
    };
    palette_set(vfs, &act_stem)
}

/// The finder's part `key` for an install without its art (`ART\\FI480*`, in the game's own COCKPIT.POD alone; Community
/// Patch 4 beta 0.56's cockpit.pod, put in its place, has none): the ring, an arrow up or a dot, plain shapes of the
/// same size, as dark as the weather's shade `level` makes the art (cockpit-art.js `finderStandIn`).
fn finder_stand_in(key: &str, level: Option<i32>) -> SpriteImage {
    let (ring, arrow) = (key == "ring", key.starts_with("arrow"));
    let (w, h) = if ring { (60, 60) } else if arrow { (12, 6) } else { (6, 6) };
    let color = if ring { [0, 0, 128] } else if key.ends_with("Green") { [0, 128, 0] } else { [255, 0, 0] };
    let [r, g, b] = color.map(|v: i32| (v * level.unwrap_or(16) / 16) as u8);
    let mut rgba = vec![0u8; w * h * 4];
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % w, i / w);
        let dx = (x as f64 + 0.5 - w as f64 / 2.0).abs();
        let d = dx.hypot(y as f64 + 0.5 - h as f64 / 2.0);
        if if ring { (22.0..=30.0).contains(&d) } else if arrow { dx < y as f64 + 1.0 } else { d < 3.0 } {
            px.copy_from_slice(&[r, g, b, 255]);
        }
    }
    SpriteImage { id: next_id(), width: w as u32, height: h as u32, rgba: Arc::new(rgba) }
}

/// `loadCockpit`: the 2D cockpit and the finder, or the finder alone without a 2D cockpit. The finder is always there, in
/// plain shapes where its art is missing (`finder_stand_in`).
/// In a weather other than Clear the panels, wheel, shifter and finder are darkened as the game darkens them
/// (MONSTER_EXE_ANALYSIS.md 11, "Which palette the cockpit art is in"): each bitmap moved into the race's palette (its
/// own .ACT's colours through the level's RGB555 lookup), then each index through the light table the race builds from
/// the level's palette at the weather's level, and shown in the level's palette; a track with no MTM2 level palette
/// takes `ART\\VGA.ACT`, `FOG\\VGA.MAP` and `FOG\\VGA.LTE`. OMC had kept only the last: each bitmap's own indices
/// through `VGA.LTE`, which garbled every bitmap with its own palette in every weather but Clear (user, 2026-12-18).
fn cockpit(vfs: &PodSet, weather: i32, sit: Option<(&PodSet, &str)>) -> Option<CockpitArt> {
    let layout = read(vfs, "DATA\\POWERBIG.480").and_then(|b| parse_cockpit_layout(&b));
    // The shifter and mirror frame have no .ACT of their own; they are drawn in the game's METALCR2 palette.
    let metal = read(vfs, "ART\\METALCR2.ACT");
    let fallback = metal.as_deref().and_then(decode_act_palette);
    let level = omc_rules::hud::cockpit::cockpit_shade_level(weather);
    let shaded_set: Option<(RaceColours, Vec<u8>)> = level.and_then(|l| {
        let race = sit.and_then(|(home, p)| race_colours(home, p));
        let shade = match &race {
            Some(r) => Some(omc_rules::hud::cockpit::race_shade_row(&r.act, l, r.bright.as_deref())),
            None => read(vfs, "FOG\\VGA.LTE").and_then(|lte| omc_rules::hud::cockpit::shade_row(&lte, l).map(|r| r.to_vec())),
        }?;
        Some((race.or_else(|| palette_set(vfs, "VGA"))?, shade))
    });
    let sprite = |stem: &str, w: f64, h: f64, shaded: bool| -> Option<SpriteImage> {
        let (w, h) = (w as usize, h as usize);
        if w == 0 || h == 0 {
            return None;
        }
        let raw = read(vfs, &format!("ART\\{stem}.RAW"))?;
        let own = read(vfs, &format!("ART\\{stem}.ACT"));
        let palette = own.as_deref().and_then(decode_act_palette).or_else(|| fallback.clone())?;
        if raw.len() < w * h {
            return None;
        }
        let img = match shaded_set.as_ref().filter(|_| shaded) {
            Some((colours, shade)) => {
                // The game's loader reads the .ACT's bytes as they are; with none, the fallback stands in.
                let own_bytes = own.as_deref().and_then(|b| b.get(..768)).unwrap_or(&palette);
                let px = omc_rules::hud::cockpit::shade_indices(&omc_rules::hud::cockpit::to_race_palette(&raw[..w * h], own_bytes, &colours.lookup), Some(shade));
                // The cutout is index 0 (an own colour that is black, kept 0 through the lookup and the light table),
                // not whatever the light table darkens to black: cutting by colour here made the art's dark parts see-through
                // in every weather but Clear (user, 2026-12-20).
                let mut img = decode_indexed_image(&px, &colours.palette, w, h, false).ok()?;
                for (i, &p) in px.iter().enumerate() {
                    let o = i * 4;
                    if p == 0 {
                        img.rgba[o..o + 4].fill(0);
                    } else {
                        img.rgba[o + 3] = 255;
                    }
                }
                img
            }
            None => decode_indexed_image(&raw[..w * h], &palette, w, h, true).ok()?,
        };
        Some(SpriteImage { id: next_id(), width: w as u32, height: h as u32, rgba: Arc::new(img.rgba) })
    };
    let finder: HashMap<&'static str, SpriteImage> =
        [("ring", "FI480", 60.0, 60.0), ("arrowGreen", "FI480GA", 12.0, 6.0), ("arrowRed", "FI480RA", 12.0, 6.0), ("dotGreen", "FI480GD", 6.0, 6.0), ("dotRed", "FI480RD", 6.0, 6.0)]
            .into_iter()
            .map(|(k, stem, w, h)| (k, sprite(stem, w, h, true).unwrap_or_else(|| finder_stand_in(k, level.map(|l| l as i32)))))
            .collect();
    let Some(layout) = layout else {
        return Some(CockpitArt {
            layout: None,
            panels: HashMap::new(),
            wheel: HashMap::new(),
            shifter: HashMap::new(),
            shifter_backlit: HashMap::new(),
            shift_light: None,
            mirror: None,
            finder,
        });
    };
    let mut panels = HashMap::new();
    for (n, name) in ["front", "left", "right", "back"].into_iter().enumerate() {
        if let Some(img) = layout.backgrounds.get(n).filter(|b| !b.is_empty()).and_then(|b| sprite(&stem_of(b), 640.0, 480.0, true)) {
            panels.insert(name, img);
        }
    }
    let [_, _, ww, wh] = layout.steering_wheel;
    let base = layout.steering_wheel_base.to_uppercase();
    let wheel = omc_rules::hud::cockpit::wheel_keys().into_iter().filter_map(|k| sprite(&format!("{base}{k}"), ww, wh, true).map(|i| (k, i))).collect();
    let [_, _, sw, sh] = layout.shifter_rect;
    let shifter_base = layout.shifter.to_uppercase();
    let keys = omc_rules::cockpit3d::GEAR_KEYS;
    let original = keys.into_iter().filter_map(|k| sprite(&format!("{shifter_base}{k}"), sw, sh, true).map(|i| (k, i))).collect();
    let source = keys.into_iter().filter_map(|k| sprite(&format!("{shifter_base}{k}"), sw, sh, false).map(|i| (k, i))).collect();
    let (shifter, shifter_backlit) = recolor_shifter(&original, &source);
    let [_, _, lw, lh] = layout.shift_light_rect;
    let shift_light = sprite(&stem_of(&layout.shift_light), lw, lh, false);
    let mirror = layout.mirrors.first().and_then(|m| sprite(&stem_of(&m.bitmap), m.bitmap_rect[2], m.bitmap_rect[3], false));
    Some(CockpitArt { layout: Some(layout), panels, wheel, shifter, shifter_backlit, shift_light, mirror, finder })
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::cockpit3d::GEAR_KEYS;
    use omc_rules::hud::gauges::gear_color;

    /// The free pack ships no 2D cockpit (no DATA\POWERBIG.480), only the finder: the finder still loads, alone.
    #[test]
    fn the_finder_loads_without_a_2d_cockpit() {
        let Some(dir) = std::env::var_os("OMC_FREEPACK").map(std::path::PathBuf::from) else { return };
        let vfs = omc_assets::install::mount_install(&dir).unwrap().pods;
        let art = cockpit(&vfs, 0, None).expect("the finder");
        assert!(art.layout.is_none());
    }

    /// Community Patch 4 beta 0.56's cockpit.pod in the place of the game's own has no finder art: plain shapes, darker
    /// in the weather (tests/cockpit-art.test.mjs "the finder without its art").
    #[test]
    fn the_finder_is_drawn_without_its_art() {
        let vfs = PodSet::new(Vec::new());
        let day = cockpit(&vfs, 0, None).expect("the finder");
        let night = cockpit(&vfs, 7, None).expect("the finder");
        assert!(day.layout.is_none());
        let at = |art: &CockpitArt, key: &str, x: usize, y: usize| {
            let img = &art.finder[key];
            let o = (y * img.width as usize + x) * 4;
            img.rgba[o..o + 4].to_vec()
        };
        assert_eq!((at(&day, "ring", 30, 4), at(&day, "ring", 30, 30)), (vec![0, 0, 128, 255], vec![0; 4]));
        assert_eq!((at(&day, "arrowGreen", 5, 0), at(&day, "arrowGreen", 0, 0)), (vec![0, 128, 0, 255], vec![0; 4]));
        assert_eq!((at(&day, "dotRed", 3, 3), at(&day, "dotRed", 0, 0)), (vec![255, 0, 0, 255], vec![0; 4]));
        assert_eq!(at(&night, "ring", 30, 4), vec![0, 0, 64, 255]);
    }

    #[test]
    fn shifter_frames_recolour_only_the_moving_legend() {
        let frames: HashMap<_, _> = GEAR_KEYS.into_iter().enumerate().map(|(g, key)| {
            let mut rgba = [10, 10, 10, 255].repeat(13);
            rgba[4 * g..4 * g + 4].copy_from_slice(&[255, 0, 0, 255]);
            // A constant red detail is not a selected gear.
            rgba[24..28].copy_from_slice(&[255, 0, 0, 255]);
            // A faint fringe at a separate pixel for each gear.
            rgba[28 + 4*g..32 + 4*g].copy_from_slice(&[95, 0, 0, 255]);
            (key, SpriteImage { id: next_id(), width: 13, height: 1, rgba: Arc::new(rgba) })
        }).collect();
        let (day, night) = recolor_shifter(&frames, &frames);
        for (g, key) in GEAR_KEYS.into_iter().enumerate() {
            assert_eq!(&day[key].rgba[4*g..4*g+3], &gear_color(g as i32 + 1));
            assert_eq!(&night[key].rgba[4*g..4*g+3], &gear_color(g as i32 + 1));
            assert_eq!(&day[key].rgba[24..28], &[255, 0, 0, 255]);
            assert_eq!(&night[key].rgba[24..28], &[255, 0, 0, 255]);
            let other = (g + 1) % 6;
            assert_eq!(&day[key].rgba[4*other..4*other+3], &[10, 10, 10]);
            assert_eq!(&night[key].rgba[4*other..4*other+3], &[10, 10, 10]);
            assert_eq!(&day[key].rgba[28+4*g..32+4*g], &[10, 10, 10, 255]);
            assert_eq!(day[key].rgba.as_ref(), night[key].rgba.as_ref());
        }
    }
}
