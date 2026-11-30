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
    pub layout: MtmCockpitLayout,
    /// front, left, right, back.
    pub panels: HashMap<&'static str, SpriteImage>,
    pub wheel: HashMap<String, SpriteImage>,
    pub shifter: HashMap<&'static str, SpriteImage>,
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
    pub fn load(vfs: &PodSet, weather: i32, race_type: &str) -> HudArt {
        let font = |stem: &str, id: u64| {
            omc_assets::ui_art::bitmap_font(vfs, stem)
                .map(|f| Arc::new(Font::new(id, f.width, f.height, f.line_height, f.glyphs.iter().map(|(c, g)| (*c, Glyph { x: g.x, y: g.y, w: g.w, h: g.h })), &f.mask)))
        };
        HudArt {
            hud: font("FNT1_480", FONT_IDS[0]),
            message: font("FNT2_480", FONT_IDS[1]),
            lcd: font("FNTO_480", FONT_IDS[2]),
            needle: needle(vfs),
            cockpit: cockpit(vfs, weather).map(Arc::new),
            loading: omc_assets::ui_art::loading_screen(vfs, race_type)
                .map(|i| SpriteImage { id: next_id(), width: i.width as u32, height: i.height as u32, rgba: Arc::new(i.rgba) }),
        }
    }
}

impl HudArt {
    /// Options' "OpenMTM2 font in-game" (race.js `useSystemFont(settings.systemFont)` before the race's fonts load,
    /// bitmap-text.js `loadFont`): each bitmap font becomes OpenMTM2's own as tall as its line (14 without the sheet).
    pub fn with_system_font(mut self, on: bool) -> HudArt {
        if on {
            let swap = |f: &Option<Arc<Font>>| Some(Arc::new(Font::system(f.as_ref().map_or(14, |f| f.line_height))));
            self.hud = swap(&self.hud);
            self.message = swap(&self.message);
            self.lcd = swap(&self.lcd);
        }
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

/// `loadCockpit`.
fn cockpit(vfs: &PodSet, weather: i32) -> Option<CockpitArt> {
    let layout = parse_cockpit_layout(&read(vfs, "DATA\\POWERBIG.480")?)?;
    let fallback = read(vfs, "ART\\METALCR2.ACT").and_then(|b| decode_act_palette(&b));
    // Darkened as the game darkens it in the weather (worker/cockpit-art.js `shadeRow`, `shadeIndices`).
    let lte = omc_rules::hud::cockpit::cockpit_shade_level(weather).and_then(|_| read(vfs, "FOG\\VGA.LTE"));
    let shade: Option<Vec<u8>> = omc_rules::hud::cockpit::cockpit_shade_level(weather).and_then(|l| omc_rules::hud::cockpit::shade_row(lte.as_deref()?, l).map(|r| r.to_vec()));
    let sprite = |stem: &str, w: f64, h: f64, shaded: bool| -> Option<SpriteImage> {
        let (w, h) = (w as usize, h as usize);
        if w == 0 || h == 0 {
            return None;
        }
        let raw = read(vfs, &format!("ART\\{stem}.RAW"))?;
        let palette = read(vfs, &format!("ART\\{stem}.ACT")).and_then(|b| decode_act_palette(&b)).or_else(|| fallback.clone())?;
        if raw.len() < w * h {
            return None;
        }
        let px = omc_rules::hud::cockpit::shade_indices(&raw[..w * h], shade.as_deref().filter(|_| shaded));
        let img = decode_indexed_image(&px, &palette, w, h, true).ok()?;
        Some(SpriteImage { id: next_id(), width: w as u32, height: h as u32, rgba: Arc::new(img.rgba) })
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
    let shifter = ["P", "R", "N", "1", "2", "3"].into_iter().filter_map(|k| sprite(&format!("{shifter_base}{k}"), sw, sh, true).map(|i| (k, i))).collect();
    let [_, _, lw, lh] = layout.shift_light_rect;
    let shift_light = sprite(&stem_of(&layout.shift_light), lw, lh, false);
    let mirror = layout.mirrors.first().and_then(|m| sprite(&stem_of(&m.bitmap), m.bitmap_rect[2], m.bitmap_rect[3], false));
    let finder = [("ring", "FI480", 60.0, 60.0), ("arrowGreen", "FI480GA", 12.0, 6.0), ("arrowRed", "FI480RA", 12.0, 6.0), ("dotGreen", "FI480GD", 6.0, 6.0), ("dotRed", "FI480RD", 6.0, 6.0)]
        .into_iter()
        .filter_map(|(k, stem, w, h)| sprite(stem, w, h, true).map(|i| (k, i)))
        .collect();
    Some(CockpitArt { layout, panels, wheel, shifter, shift_light, mirror, finder })
}
