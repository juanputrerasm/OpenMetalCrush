//! Anti-aliasing choices (docs/VISUALS.md, "Anti-aliasing"). Ports OpenMTM2 `src/game/aa.js`.
//!
//! MSAA is the picture the port first drew: several samples a point, in hardware. The others are passes over the
//! picture, used only when the player picks them. Off draws one sample a point.

use crate::settings::Settings;

crate::choice_enum! {
    /// The Anti-aliasing setting (`AA_CHOICES`): Auto, then each way.
    pub enum AaChoice { Auto = "auto", Off = "off", Msaa = "msaa", Fxaa = "fxaa", Smaa = "smaa", Taa = "taa" }
}

impl AaChoice {
    /// The name Options shows.
    pub fn label(self) -> &'static str {
        match self {
            AaChoice::Auto => "Auto",
            AaChoice::Off => "Off",
            AaChoice::Msaa => "MSAA",
            AaChoice::Fxaa => "FXAA",
            AaChoice::Smaa => "SMAA",
            AaChoice::Taa => "TAA",
        }
    }

    /// The pass over the picture the way asks for (`post`), or `None` when the picture is only sampled as drawn.
    pub fn post(self) -> Option<&'static str> {
        match self {
            AaChoice::Fxaa => Some("fxaa"),
            AaChoice::Smaa => Some("smaa"),
            AaChoice::Taa => Some("taa"),
            _ => None,
        }
    }
}

/// What an unknown way is taken as (`DEFAULT_AA`): the hardware samples.
pub const DEFAULT_AA: AaChoice = AaChoice::Msaa;

/// Shown on the Options screen's Display page.
pub const AA_HINT: &str = "Auto uses MSAA, and FXAA where Lens effects is on, which is where MSAA costs most. Off draws each point once and is the fastest. MSAA is the hardware way: four samples a point, two when the picture is very large. FXAA, SMAA and TAA are passes over the picture. FXAA is the cheapest, SMAA keeps edges sharper, and TAA also steadies shimmer. On a Mac, SMAA takes MSAA's place while ray tracing is on. A headset keeps its own sampling. Takes effect from the next race.";

/// Above this many points MSAA takes two samples a point instead of four.
pub const MSAA_MANY_POINTS: f64 = 5e6;
/// How much of the frame before TAA keeps.
pub const TAA_HISTORY: f64 = 0.9;
/// A camera that jumps further than this, feet, or turns further than this, radians, drops the frame TAA kept.
pub const TAA_RESET_FT: f64 = 40.0;
pub const TAA_RESET_TURN: f64 = 0.2;
/// A point whose distance disagrees with the frame before by more than this many feet or this share is redrawn.
pub const TAA_DEPTH_FT: f64 = 0.5;
pub const TAA_DEPTH_SHARE: f64 = 0.02;

/// The way a race with `settings` is anti-aliased (`aaFor`): the choice, or what Auto picks (FXAA with the lens, else
/// MSAA). Never `Auto`.
pub fn aa_for(settings: &Settings) -> AaChoice {
    match settings.aa {
        AaChoice::Auto if settings.lens_effects => AaChoice::Fxaa,
        AaChoice::Auto => AaChoice::Msaa,
        other => other,
    }
}

/// Samples a point for the scene picture (`aaSamples`): four for MSAA, two above `MSAA_MANY_POINTS`, none otherwise.
pub fn aa_samples(way: AaChoice, width: u32, height: u32) -> u32 {
    let way = if way == AaChoice::Auto { DEFAULT_AA } else { way };
    if way != AaChoice::Msaa {
        return 0;
    }
    if width as f64 * height as f64 > MSAA_MANY_POINTS {
        2
    } else {
        4
    }
}

/// Whether the screen's own picture is made with samples (`screenSampled`): only MSAA without the lens.
pub fn screen_sampled(settings: &Settings) -> bool {
    aa_for(settings) == AaChoice::Msaa && !settings.lens_effects
}

/// The van der Corput radical inverse (`halton`).
pub fn halton(index: u32, base: u32) -> f64 {
    let (mut f, mut r, mut i) = (1.0, 0.0, index);
    while i > 0 {
        f /= base as f64;
        r += f * (i % base) as f64;
        i /= base;
    }
    r
}

/// Where TAA puts the sample for `frame` (1, 2, ...), pixels within half a pixel of the centre (`taaJitter`).
pub fn taa_jitter(frame: u32) -> [f64; 2] {
    let n = frame.max(1);
    [halton(n, 2) - 0.5, halton(n, 3) - 0.5]
}

/// Number of Halton jitter phases for TAAU at `scale` (scaled by 1 / scale^2, clamped to 8..=32).
pub fn taau_jitter_phases(scale: f64) -> u32 {
    let s = if scale.is_finite() && scale > 0.0 { scale.clamp(0.25, 1.0) } else { 1.0 };
    ((8.0 / (s * s)).ceil() as u32).clamp(8, 32)
}

/// Halton subpixel jitter cycled over `taau_jitter_phases(scale)` frames for uniform temporal upscaling coverage.
pub fn taau_jitter(frame: u32, scale: f64) -> [f64; 2] {
    let phases = taau_jitter_phases(scale);
    let idx = (frame.saturating_sub(1) % phases) + 1;
    [halton(idx, 2) - 0.5, halton(idx, 3) - 0.5]
}

/// Negative texture LOD bias for temporal upscaling at `scale` (`log2(scale)`, 0 at native resolution).
pub fn taau_mip_bias(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 && scale < 1.0 {
        scale.clamp(0.25, 1.0).log2()
    } else {
        0.0
    }
}

/// Whether this frame's camera move is far enough that the kept frame is no use (`aaResets`).
pub fn aa_resets(moved_ft: f64, turned_rad: f64) -> bool {
    moved_ft > TAA_RESET_FT || turned_rad > TAA_RESET_TURN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_is_msaa_or_fxaa_with_the_lens() {
        let mut s = Settings::default();
        assert_eq!(s.aa, AaChoice::Auto);
        assert_eq!(aa_for(&s), AaChoice::Msaa);
        assert!(screen_sampled(&s));
        s.lens_effects = true;
        assert_eq!(aa_for(&s), AaChoice::Fxaa);
        assert!(!screen_sampled(&s));
        assert_eq!(aa_samples(AaChoice::Msaa, 1920, 1080), 4);
        assert_eq!(aa_samples(AaChoice::Msaa, 3840, 2160), 2);
        assert_eq!(aa_samples(AaChoice::Fxaa, 1920, 1080), 0);
    }

    #[test]
    fn jitter_stays_within_half_a_pixel() {
        assert_eq!(halton(1, 2), 0.5);
        assert!((halton(2, 3) - 2.0 / 3.0).abs() < 1e-12);
        for f in 1..64 {
            let [x, y] = taa_jitter(f);
            assert!(x.abs() <= 0.5 && y.abs() <= 0.5);
        }
    }

    /// tests/aa.test.mjs: the choices, the samples and TAA's limits.
    #[test]
    fn the_choices_samples_and_taa_limits() {
        assert_eq!(DEFAULT_AA, AaChoice::Msaa);
        assert_eq!(AaChoice::ALL.iter().map(|c| c.as_str()).collect::<Vec<_>>(), ["auto", "off", "msaa", "fxaa", "smaa", "taa"]);
        assert_eq!(AaChoice::Msaa.post(), None);
        assert_eq!(AaChoice::Off.post(), None);
        assert_eq!(AaChoice::Taa.post(), Some("taa"));
        assert!(AA_HINT.contains("Auto") && AA_HINT.contains("headset"));
        assert_eq!(aa_samples(AaChoice::Msaa, 2560, 1440), 4);
        assert_eq!(aa_samples(AaChoice::Msaa, 1, MSAA_MANY_POINTS as u32), 4);
        assert_eq!(aa_samples(AaChoice::Msaa, 1, MSAA_MANY_POINTS as u32 + 1), 2);
        for c in [AaChoice::Off, AaChoice::Fxaa, AaChoice::Smaa, AaChoice::Taa] {
            assert_eq!(aa_samples(c, 3840, 2160), 0);
        }
        assert_eq!(aa_samples(AaChoice::Auto, 3840, 2160), 2);
        assert_eq!((TAA_HISTORY, TAA_RESET_FT, TAA_RESET_TURN, TAA_DEPTH_FT, TAA_DEPTH_SHARE), (0.9, 40.0, 0.2, 0.5, 0.02));
        assert_eq!(taa_jitter(1), [0.0, 1.0 / 3.0 - 0.5]);
        assert_eq!(taa_jitter(0), taa_jitter(1));
        assert_eq!(taau_jitter_phases(1.0), 8);
        assert_eq!(taau_jitter_phases(0.5), 32);
        assert_eq!(taau_jitter(1, 1.0), taau_jitter(9, 1.0));
        assert_eq!(taau_mip_bias(1.0), 0.0);
        assert!((taau_mip_bias(0.5) + 1.0).abs() < 1e-12);
        assert!(!aa_resets(0.0, 0.0));
        assert!(!aa_resets(TAA_RESET_FT, 0.0));
        assert!(aa_resets(TAA_RESET_FT + 0.01, 0.0));
        assert!(!aa_resets(0.0, TAA_RESET_TURN));
        assert!(aa_resets(0.0, TAA_RESET_TURN + 0.001));
        let mut s = Settings { aa: AaChoice::Msaa, ..Default::default() };
        assert!(screen_sampled(&s));
        s.lens_effects = true;
        assert!(!screen_sampled(&s));
        for aa in [AaChoice::Off, AaChoice::Fxaa, AaChoice::Smaa, AaChoice::Taa] {
            assert!(!screen_sampled(&Settings { aa, ..Default::default() }));
            assert_eq!(aa_for(&Settings { aa, lens_effects: true, ..Default::default() }), aa);
        }
    }
}
