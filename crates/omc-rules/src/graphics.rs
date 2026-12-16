//! Presets for the port's own scenery (docs/VISUALS.md, "The switches" and "Cost"). Ports OpenMTM2
//! `src/game/graphics.js`.
//!
//! Auto, Off, Low, High, Max and Custom. Off is the default and the game's own picture. Auto picks Low, High or Max for
//! this machine; Low drops the passes that cost most and the smoothed ground, High only the lens, Max is every part,
//! Custom leaves each switch as the player set it. A preset writes the switches `visuals::visual_settings` reads.

use crate::settings::Settings;
use crate::visuals::VISUAL_OPTIONS;

crate::choice_enum! {
    /// The Enhanced graphics preset (`GRAPHICS_PRESETS`), in Options' order.
    pub enum GraphicsChoice { Off = "off", Auto = "auto", Low = "low", High = "high", Max = "max", Custom = "custom" }
}

/// The presets as Options lists them: Auto first (`GRAPHICS_PRESETS`).
pub const GRAPHICS_PRESETS: [GraphicsChoice; 6] =
    [GraphicsChoice::Auto, GraphicsChoice::Off, GraphicsChoice::Low, GraphicsChoice::High, GraphicsChoice::Max, GraphicsChoice::Custom];

impl GraphicsChoice {
    /// The name Options shows (`graphicsLabel`).
    pub fn label(self) -> &'static str {
        match self {
            GraphicsChoice::Auto => "Auto",
            GraphicsChoice::Off => "Off",
            GraphicsChoice::Low => "Low",
            GraphicsChoice::High => "High",
            GraphicsChoice::Max => "Max",
            GraphicsChoice::Custom => "Custom",
        }
    }

    /// The line under the preset (`GRAPHICS_NOTES`).
    pub fn note(self) -> &'static str {
        match self {
            GraphicsChoice::Auto => "Picks Low, High or Max for this machine.",
            GraphicsChoice::Off => "The game's own picture, the default. None of the port's scenery.",
            GraphicsChoice::Low => "Puddles, snow, paint, lamps and rich dust. No smoothed ground, reflective water, volumetric weather, ground detail, natural light or lens.",
            GraphicsChoice::High => "Every part but the lens, the pass the picture can spare first.",
            GraphicsChoice::Max => "Every part, including the lens.",
            GraphicsChoice::Custom => "",
        }
    }
}

/// Shown on the Display page's Enhanced graphics row (`GRAPHICS_HINT`).
pub const GRAPHICS_HINT: &str = "Off, the default, is the game's own picture. Auto picks Low, High or Max for this machine. Low keeps the puddles, snow, paint, lamps and rich dust, and drops the smoothed ground, reflective water, volumetric weather, ground detail, natural light and the lens. High drops only the lens. Max is every part. Custom sets each part on its own. Takes effect from the next race.";

/// Past this many points a strong chip steps from Max to High, an integrated one from High to Low.
pub const GRAPHICS_MANY_POINTS: f64 = 5e6;

/// The switches each named tier drops (`DROP`).
fn dropped(tier: GraphicsChoice) -> &'static [&'static str] {
    match tier {
        GraphicsChoice::Low => &["terrainSmoothing", "enhancedWater", "volumetricWeather", "groundDetail", "naturalLight", "lensEffects"],
        GraphicsChoice::High => &["lensEffects"],
        GraphicsChoice::Max => &[],
        _ => &[
            "terrainSmoothing", "enhancedWater", "volumetricWeather", "rainPuddles", "snowCover", "groundDetail", "naturalLight", "glossyPaint",
            "lensEffects", "truckLamps", "richParticles", "replayEffects",
        ],
    }
}

/// Write a named tier's switches (`GRAPHICS_FLAGS[tier]`): Off, Low, High or Max. A part with a slider takes its
/// default level where the tier has it on, None where not.
pub fn write_flags(settings: &mut Settings, tier: GraphicsChoice) {
    let drop = dropped(tier);
    for option in VISUAL_OPTIONS {
        let on = !drop.contains(&option.key);
        (option.set)(settings, on);
        if let Some(amount) = &option.amount {
            (amount.set_level)(settings, if on { amount.default_level } else { 0 });
        }
    }
}

/// Picture size (Options, Display): the share of the screen's points a race is drawn at, each way (`RENDER_SCALES`).
pub const RENDER_SCALES: [f64; 5] = [1.0, 0.85, 0.75, 0.66, 0.5];

/// A known picture size, or the whole of it (`renderScale`).
pub fn render_scale(value: f64) -> f64 {
    if RENDER_SCALES.contains(&value) {
        value
    } else {
        1.0
    }
}

/// The renderer's pixel ratio: the display's, at most 2, times the picture size (`drawnPixelRatio`).
pub fn drawn_pixel_ratio(device_pixel_ratio: f64, scale: f64) -> f64 {
    let ratio = if device_pixel_ratio.is_finite() && device_pixel_ratio > 0.0 { device_pixel_ratio } else { 1.0 };
    ratio.min(2.0) * render_scale(scale)
}

/// What `detect_graphics` reads of the machine: the graphics driver's name, memory in GB, the screen's points.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hardware {
    pub renderer: String,
    pub device_memory: Option<f64>,
    pub pixels: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GpuKind {
    Unknown,
    Software,
    Mobile,
    Weak,
    Integrated,
    IntegratedStrong,
    Discrete,
    Strong,
}

/// Low, High or Max for a machine, never Off (`detectGraphics`).
pub fn detect_graphics(hardware: &Hardware) -> GraphicsChoice {
    let renderer = hardware.renderer.to_lowercase();
    let pixels = hardware.pixels.filter(|p| p.is_finite());
    let memory = hardware.device_memory.filter(|m| m.is_finite());
    let kind = gpu_kind(&renderer);
    let huge = pixels.is_some_and(|p| p > GRAPHICS_MANY_POINTS);
    let tight = memory.is_some_and(|m| m < 4.0);
    use GpuKind::*;
    if matches!(kind, Software | Weak | Integrated | Mobile) {
        return GraphicsChoice::Low;
    }
    if tight && kind != Strong && kind != Discrete {
        return GraphicsChoice::Low;
    }
    match kind {
        IntegratedStrong => {
            if huge {
                GraphicsChoice::Low
            } else {
                GraphicsChoice::High
            }
        }
        Strong => {
            if huge {
                GraphicsChoice::High
            } else {
                GraphicsChoice::Max
            }
        }
        Discrete => GraphicsChoice::High,
        _ => {
            if huge {
                GraphicsChoice::Low
            } else {
                GraphicsChoice::High
            }
        }
    }
}

/// Write the preset's switches onto `settings` (`applyGraphics`). Custom is left alone; Auto writes the tier
/// `detect_graphics` picks and stays Auto, so the next launch picks again.
pub fn apply_graphics(settings: &mut Settings, hardware: &Hardware) {
    let tier = match settings.graphics {
        GraphicsChoice::Custom => return,
        GraphicsChoice::Auto => detect_graphics(hardware),
        other => other,
    };
    write_flags(settings, tier);
}

/// The words after `prefix` in `s` as a number, as the JS's `\bprefix\s*(\d+)` reads it.
fn number_after(s: &str, prefix: &str, digits: std::ops::RangeInclusive<usize>) -> Option<u32> {
    let mut from = 0;
    while let Some(at) = s[from..].find(prefix) {
        let start = from + at;
        from = start + prefix.len();
        if start > 0 && s.as_bytes()[start - 1].is_ascii_alphanumeric() {
            continue;
        }
        let rest = s[from..].trim_start();
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let after = rest[n.len()..].chars().next();
        if digits.contains(&n.len()) && !after.is_some_and(|c| c.is_ascii_alphanumeric()) {
            return n.parse().ok();
        }
    }
    None
}

/// `\bword\b`.
fn has_word(s: &str, word: &str) -> bool {
    s.match_indices(word).any(|(i, _)| {
        let before = s[..i].chars().next_back();
        let after = s[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

fn gpu_kind(r: &str) -> GpuKind {
    use GpuKind::*;
    if r.is_empty() {
        return Unknown;
    }
    if ["swiftshader", "llvmpipe", "softpipe", "lavapipe", "microsoft basic"].iter().any(|w| r.contains(w)) {
        return Software;
    }
    if ["adreno", "mali-", "powervr", "videocore", "immortalis"].iter().any(|w| r.contains(w)) || r.contains("apple gpu") {
        return Mobile;
    }
    if let Some(generation) = apple_m(r) {
        return if has_word(r, "pro") || has_word(r, "max") || has_word(r, "ultra") || generation >= 3 { Strong } else { Discrete };
    }
    if has_word(r, "intel") {
        if has_word(r, "iris") {
            return IntegratedStrong;
        }
        if has_word(r, "uhd") || r.contains("hd graphics") {
            return Integrated;
        }
        if has_word(r, "arc") {
            // Discrete Arc cards: Alchemist (`a3xx`/`a5xx`/`a7xx`) and Battlemage (`b5xx`+).
            // Integrated Intel Core Ultra ("Intel(R) Arc(TM) Graphics" or "Arc 140V") has no A/B model prefix.
            if let Some(n) = number_after(r, "b", 3..=3) {
                return if n >= 500 { Strong } else { Discrete };
            }
            if let Some(n) = number_after(r, "a", 3..=3) {
                return if n >= 500 { Strong } else { Discrete };
            }
            let first = r.match_indices('a').find_map(|(i, _)| {
                let before = r[..i].chars().next_back();
                let next = r[i + 1..].chars().next();
                (!before.is_some_and(|c| c.is_ascii_alphanumeric()) && next.is_some_and(|c| c.is_ascii_digit())).then(|| next.unwrap())
            });
            if let Some(d) = first {
                return if matches!(d, '5' | '7') { Strong } else { Discrete };
            }
            return IntegratedStrong;
        }
        return Integrated;
    }
    if r.contains("nvidia") || r.contains("geforce") || r.contains("quadro") {
        if let Some(n) = number_after(r, "rtx", 3..=4) {
            let rest = n % 100;
            let generation = n - rest;
            if generation >= 3000 && rest < 60 {
                return Discrete;
            }
            return if rest >= 60 { Strong } else { Discrete };
        }
        if let Some(n) = number_after(r, "gtx", 3..=4) {
            if (1070..1650).contains(&n) {
                return Strong;
            }
            return if n >= 960 { Discrete } else { Weak };
        }
        if r.match_indices("gt").any(|(i, _)| {
            let before = r[..i].chars().next_back();
            !before.is_some_and(|c| c.is_ascii_alphanumeric()) && r[i + 2..].trim_start().starts_with(|c: char| c.is_ascii_digit())
        }) {
            return Weak;
        }
        return Discrete;
    }
    if r.contains("radeon") || has_word(r, "amd") {
        if let Some(n) = number_after(r, "rx", 3..=4) {
            return if n >= 6700 {
                Strong
            } else if n >= 470 {
                Discrete
            } else {
                Weak
            };
        }
        if radeon_graphics(r) || radeon_mobile_apu(r) {
            return IntegratedStrong;
        }
        if r.contains("vega") {
            return Discrete;
        }
        if r.contains("radeon hd") || has_word(r, "r5") || has_word(r, "r7") {
            return Weak;
        }
        if r.contains("radeon") {
            return Discrete;
        }
        return Unknown;
    }
    Unknown
}

/// `\bapple\s+m(\d+)\b`: the M generation.
fn apple_m(r: &str) -> Option<u32> {
    let at = r.find("apple")?;
    let rest = r[at + 5..].trim_start();
    let rest = rest.strip_prefix('m')?;
    let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if n.is_empty() || rest[n.len()..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    n.parse().ok()
}

/// `radeon(?:\s*\(tm\))?\s+graphics\b`: a Ryzen's own graphics.
fn radeon_graphics(r: &str) -> bool {
    r.match_indices("radeon").any(|(i, _)| {
        let mut rest = &r[i + 6..];
        if let Some(after) = rest.trim_start().strip_prefix("(tm)") {
            rest = after;
        }
        let trimmed = rest.trim_start();
        trimmed.len() < rest.len()
            && trimmed.starts_with("graphics")
            && !trimmed[8..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

/// Modern Ryzen integrated GPUs such as "AMD Radeon(TM) 780M Graphics" or "AMD Radeon 890M":
/// `radeon(?:\s*\(tm\))?\s+(\d{3})m\b`.
fn radeon_mobile_apu(r: &str) -> bool {
    r.match_indices("radeon").any(|(i, _)| {
        let mut rest = &r[i + 6..];
        if let Some(after) = rest.trim_start().strip_prefix("(tm)") {
            rest = after;
        }
        let trimmed = rest.trim_start();
        if trimmed.len() == rest.len() {
            return false;
        }
        let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() != 3 {
            return false;
        }
        let after_digits = &trimmed[digits.len()..];
        after_digits.starts_with('m') && !after_digits[1..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hw(r: &str) -> Hardware {
        Hardware { renderer: r.into(), ..Default::default() }
    }

    #[test]
    fn the_tiers_write_their_switches_and_the_slider() {
        let mut s = Settings::default();
        write_flags(&mut s, GraphicsChoice::High);
        assert!(s.terrain_smoothing && s.volumetric_weather && !s.lens_effects);
        assert_eq!(s.weather_amount, 2);
        write_flags(&mut s, GraphicsChoice::Low);
        assert!(s.rain_puddles && s.glossy_paint && !s.terrain_smoothing && !s.volumetric_weather);
        assert_eq!(s.weather_amount, 0);
        write_flags(&mut s, GraphicsChoice::Max);
        assert!(VISUAL_OPTIONS.iter().all(|o| (o.get)(&s)));
        write_flags(&mut s, GraphicsChoice::Off);
        assert!(VISUAL_OPTIONS.iter().all(|o| !(o.get)(&s)));
    }

    #[test]
    fn custom_is_left_alone_and_auto_picks_for_the_machine() {
        let mut s = Settings { graphics: GraphicsChoice::Custom, natural_light: true, ..Default::default() };
        apply_graphics(&mut s, &hw(""));
        assert!(s.natural_light);
        s.graphics = GraphicsChoice::Auto;
        apply_graphics(&mut s, &hw("Apple M3 Pro"));
        assert!(s.lens_effects);
        assert_eq!(s.graphics, GraphicsChoice::Auto);
    }

    #[test]
    fn chips_by_their_names() {
        assert_eq!(detect_graphics(&hw("ANGLE (Intel, Intel(R) UHD Graphics 630, D3D11)")), GraphicsChoice::Low);
        assert_eq!(detect_graphics(&hw("Intel(R) Iris(R) Xe Graphics")), GraphicsChoice::High);
        assert_eq!(detect_graphics(&hw("NVIDIA GeForce RTX 3060")), GraphicsChoice::Max);
        assert_eq!(detect_graphics(&hw("NVIDIA GeForce RTX 3050")), GraphicsChoice::High);
        assert_eq!(detect_graphics(&hw("NVIDIA GeForce GTX 1080")), GraphicsChoice::Max);
        assert_eq!(detect_graphics(&hw("NVIDIA GeForce GTX 750")), GraphicsChoice::Low);
        assert_eq!(detect_graphics(&hw("AMD Radeon RX 6800")), GraphicsChoice::Max);
        assert_eq!(detect_graphics(&hw("AMD Radeon(TM) Graphics")), GraphicsChoice::High);
        assert_eq!(detect_graphics(&hw("Apple M1")), GraphicsChoice::High);
        assert_eq!(detect_graphics(&hw("Apple M1 Max")), GraphicsChoice::Max);
        assert_eq!(detect_graphics(&hw("llvmpipe (LLVM 15)")), GraphicsChoice::Low);
        assert_eq!(detect_graphics(&hw("")), GraphicsChoice::High);
        let big = Hardware { renderer: "Apple M4 Max".into(), pixels: Some(3840.0 * 2160.0), ..Default::default() };
        assert_eq!(detect_graphics(&big), GraphicsChoice::High);
        let tight = Hardware { renderer: "".into(), device_memory: Some(2.0), ..Default::default() };
        assert_eq!(detect_graphics(&tight), GraphicsChoice::Low);
    }

    #[test]
    fn picture_sizes() {
        assert_eq!(render_scale(0.75), 0.75);
        assert_eq!(render_scale(0.8), 1.0);
        assert_eq!(drawn_pixel_ratio(3.0, 0.5), 1.0);
        assert_eq!(drawn_pixel_ratio(f64::NAN, 1.0), 1.0);
    }

    /// tests/graphics.test.mjs "Auto picks Low, High or Max from the chip and the picture, and never Off".
    #[test]
    fn auto_picks_from_the_chip_and_the_picture() {
        use GraphicsChoice::{High, Low, Max};
        let h = |r: &str, pixels: Option<f64>, memory: Option<f64>| Hardware { renderer: r.into(), device_memory: memory, pixels };
        let cases: &[(Hardware, GraphicsChoice)] = &[
            (Hardware::default(), High),
            (h("", Some(8e6), None), Low),
            (h("", Some(3.6e6), None), High),
            (h("Google SwiftShader", None, None), Low),
            (h("llvmpipe", None, None), Low),
            (h("Microsoft Basic Render Driver", None, None), Low),
            (h("Intel(R) UHD Graphics 620", None, None), Low),
            (h("Intel(R) HD Graphics 4000", None, None), Low),
            (h("Intel(R) Iris(R) Xe Graphics", Some(2e6), None), High),
            (h("Intel(R) Iris(R) Xe Graphics", Some(8e6), None), Low),
            (h("Intel(R) Iris(R) Xe Graphics", Some(2e6), Some(2.0)), Low),
            (h("ANGLE (NVIDIA, NVIDIA GeForce RTX 4070 Direct3D11 vs_5_0 ps_5_0)", Some(1920.0 * 1080.0), None), Max),
            (h("NVIDIA GeForce RTX 4070", Some(2560.0 * 1440.0), None), Max),
            (h("NVIDIA GeForce RTX 4070 Laptop GPU", Some(2560.0 * 1440.0), None), Max),
            (h("NVIDIA GeForce RTX 4070", Some(3840.0 * 2160.0), None), High),
            (h("NVIDIA GeForce RTX 3050", Some(1920.0 * 1080.0), None), High),
            (h("NVIDIA GeForce GTX 1080", Some(2560.0 * 1440.0), None), Max),
            (h("NVIDIA GeForce GTX 1060", Some(1920.0 * 1080.0), None), High),
            (h("NVIDIA GeForce GTX 1660", Some(1920.0 * 1080.0), None), High),
            (h("NVIDIA GeForce GTX 750", Some(1920.0 * 1080.0), None), Low),
            (h("NVIDIA GeForce GT 1030", Some(1920.0 * 1080.0), None), Low),
            (h("AMD Radeon RX 9070 XT (radeonsi, navi48, LLVM 19.1.0, DRM 3.57)", Some(2560.0 * 1440.0), None), Max),
            (h("AMD Radeon RX 6700 XT", Some(2560.0 * 1440.0), None), Max),
            (h("AMD Radeon RX 580", Some(1920.0 * 1080.0), None), High),
            (h("AMD Radeon RX 6600", Some(1920.0 * 1080.0), None), High),
            (h("AMD Radeon Graphics", Some(2e6), None), High),
            (h("AMD Radeon(TM) Graphics", Some(2e6), None), High),
            (h("AMD Radeon Graphics", Some(8e6), None), Low),
            (h("Mali-G78", None, None), Low),
            (h("Adreno (TM) 740", None, None), Low),
            (h("Apple M1 Pro", Some(2e6), None), Max),
            (h("Apple M1 Pro", Some(8e6), None), High),
            (h("Apple M1", Some(2e6), None), High),
            (h("Apple M3", Some(2e6), None), Max),
            (h("Apple GPU", None, None), Low),
            (h("Intel Arc A770", Some(2e6), None), Max),
            (h("Intel Arc A380", Some(2e6), None), High),
            (h("Intel(R) Arc(TM) B580 Graphics", Some(2560.0 * 1440.0), None), Max),
            (h("Intel(R) Arc(TM) B570 Graphics", Some(1920.0 * 1080.0), None), Max),
            (h("Intel(R) Arc(TM) Graphics", Some(1920.0 * 1080.0), None), High),
            (h("Intel(R) Arc(TM) Graphics", Some(3840.0 * 2160.0), None), Low),
            (h("AMD Radeon(TM) 780M Graphics", Some(1920.0 * 1080.0), None), High),
            (h("AMD Radeon(TM) 780M Graphics", Some(3840.0 * 2160.0), None), Low),
            (h("AMD Radeon 890M", Some(1920.0 * 1080.0), None), High),
            (h("AMD Radeon 890M", Some(3840.0 * 2160.0), None), Low),
            (h("NVIDIA GeForce RTX 4070", Some(2e6), Some(2.0)), Max),
            (h("", None, Some(2.0)), Low),
            (h("Intel(R) UHD Graphics", None, Some(8.0)), Low),
            (h("ANGLE", None, None), High),
        ];
        for (hardware, tier) in cases {
            assert_eq!(detect_graphics(hardware), *tier, "{hardware:?}");
        }
    }

    /// tests/graphics.test.mjs: the presets' order, the default and the tiers' switches.
    #[test]
    fn the_presets_and_their_switches() {
        assert_eq!(GRAPHICS_PRESETS.map(|p| p.as_str()), ["auto", "off", "low", "high", "max", "custom"]);
        assert_eq!(Settings::default().graphics, GraphicsChoice::Off);
        assert_eq!(GraphicsChoice::parse("nope"), None);
        const { assert!(2560.0 * 1440.0 < GRAPHICS_MANY_POINTS && 3840.0 * 2160.0 > GRAPHICS_MANY_POINTS) };
        let mut low = Settings::default();
        write_flags(&mut low, GraphicsChoice::Low);
        for k in ["terrainSmoothing", "enhancedWater", "volumetricWeather", "groundDetail", "naturalLight", "lensEffects"] {
            assert!(!VISUAL_OPTIONS.iter().find(|o| o.key == k).map(|o| (o.get)(&low)).unwrap(), "{k}");
        }
        for k in ["rainPuddles", "snowCover", "glossyPaint", "truckLamps", "richParticles", "replayEffects"] {
            assert!(VISUAL_OPTIONS.iter().find(|o| o.key == k).map(|o| (o.get)(&low)).unwrap(), "{k}");
        }
        let mut integrated = Settings { graphics: GraphicsChoice::Auto, ..Default::default() };
        apply_graphics(&mut integrated, &hw("Intel(R) UHD Graphics 630"));
        assert_eq!(integrated.graphics, GraphicsChoice::Auto);
        assert!(!integrated.lens_effects && !integrated.natural_light && integrated.rich_particles);
    }
}
