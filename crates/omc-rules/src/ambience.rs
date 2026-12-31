//! A track's own ambience (track format version 6, section "Ambience"; openmtm2.github.io
//! proposals/track-format-v6.md), ported from OpenMTM2 `src/game/ambience.js`: optional .TXV keys for its sky, haze and
//! light, in Clear weather. OpenPhotex reads the keys (`read_txv_ambience`); this builds the sky texture and scales the
//! haze to the view.
//!
//! ```text
//! skyTopColor=r,g,b        the sky straight up (0..255)
//! skyBottomColor=r,g,b     the sky at the horizon
//! skyHorizon=0..1          where between the horizon (0) and the zenith (1) the top colour is reached
//! skyImage=ART\X.PNG       a full-colour picture round the horizon, over the gradient (its alpha shows the gradient);
//!                          any size: a quarter turn, or the full turn when at least 6 times as wide as high
//! fogColor=r,g,b           the haze's colour
//! fogStartFt, fogEndFt     where the haze starts and where it is complete
//! lightTint=r,g,b          the light's hue as multipliers (scaled to a mean of 1: the scene's level is kept)
//! ```
//!
//! The haze's distances are scaled to the view: what the track asks between start and end is laid over the port's own
//! clear-day range, so a game made with a short view (Motorhead's 180 m) keeps its colour and its proportions without a
//! wall of fog at the bumper.

use openphotex::js::round;
pub use openphotex::mtm::txv::TxvAmbience as Ambience;
use openphotex::mtm::txv::{read_txv_ambience, TxvLine};

/// The ambience keys of a .TXV (OpenPhotex `read_txv_ambience`: colours 0..255, the tint scaled to a mean of 1), or
/// `None` (`readAmbience`).
pub fn read_ambience(txv: Option<&[TxvLine]>) -> Option<Ambience> {
    read_txv_ambience(txv)
}

/// Which parts of a track's own ambience are used (Options, Advanced, OMTM2, "TXV6 Sky and fog settings"): its sky
/// colours, its sky picture and its haze. The light tint has no switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmbienceParts {
    pub sky: bool,
    pub image: bool,
    pub fog: bool,
}

impl Default for AmbienceParts {
    fn default() -> Self {
        Self { sky: true, image: true, fog: true }
    }
}

/// The ambience with only the parts chosen (`chosenAmbience`), or `None` when nothing is left.
pub fn chosen_ambience(ambience: Option<Ambience>, parts: AmbienceParts) -> Option<Ambience> {
    let mut a = ambience?;
    if !parts.sky {
        (a.sky_top, a.sky_bottom) = (None, None);
    }
    if !parts.image {
        a.sky_image = None;
    }
    if !parts.fog {
        (a.fog_color, a.fog_start_ft, a.fog_end_ft) = (None, None, None);
    }
    a.sky = a.sky_top.is_some() || a.sky_bottom.is_some() || a.sky_image.is_some();
    (a.sky || a.fog_color.is_some() || a.light_tint.is_some()).then_some(a)
}

/// The sky texture's side without a picture, as the level's skies are (256: the dome repeats it four times round, rows
/// from the horizon up to 67.5 degrees) (`SIDE`).
pub const SKY_SIDE: usize = 256;
/// The share of the texture's height the picture takes, from the horizon up, and how much of its top fades into the
/// gradient (`IMAGE_SHARE`, `IMAGE_FADE`).
const IMAGE_SHARE: f64 = 160.0 / 256.0;
const IMAGE_FADE: f64 = 0.25;
/// A picture at least this many times as wide as high goes once round the horizon; any other covers a quarter turn, four
/// times round (`FULL_TURN_RATIO`).
const FULL_TURN_RATIO: usize = 6;
/// The texture of a picture that goes once round: wider than high, which is how everything that draws the sky knows it
/// (`FULL_TURN`, `sky_turns`; the shaders' `sky_turns`).
const FULL_TURN: (usize, usize) = (2048, 512);

/// How many times a sky texture is repeated round the horizon (`skyTurns`): once for one wider than high, else four times.
pub fn sky_turns(width: usize, height: usize) -> usize {
    if width > height { 1 } else { 4 }
}

/// The size of the sky texture for a picture: fine enough for it, a power of two (`skySize`).
fn sky_size(image: Option<&SkyImage>) -> (usize, usize) {
    let Some(i) = image else { return (SKY_SIDE, SKY_SIDE) };
    if i.width >= i.height * FULL_TURN_RATIO {
        return FULL_TURN;
    }
    let need = (i.width as f64).max(i.height as f64 / IMAGE_SHARE);
    let mut side = SKY_SIDE;
    while (side as f64) < need && side < 1024 {
        side *= 2;
    }
    (side, side)
}

/// The name of a sky texture `ambient_sky` made.
pub const SKY_NAME: &str = "AMBIENCE";

/// A picture for `ambient_sky`: RGBA8, `width` x `height`.
#[derive(Debug, Clone, Copy)]
pub struct SkyImage<'a> {
    pub width: usize,
    pub height: usize,
    pub rgba: &'a [u8],
}

/// A sky texture `ambient_sky` made: RGBA8, rows top first.
#[derive(Debug, Clone, PartialEq)]
pub struct AmbientSky {
    pub width: usize,
    pub height: usize,
    /// OMC: the alpha is how much of the texel is the picture's, for the realistic sky, whose clouds pass behind the
    /// picture; the painted sky draws the colour alone.
    pub rgba: Vec<u8>,
}

/// The sky texture for an ambience (`ambientSky`): the gradient from the bottom colour at the horizon to the top colour
/// at `skyHorizon` of the way up, and the picture (scaled to the texture's width, its bottom row on the horizon) over
/// it. Without sky colours the picture lies over `base`, the level's own sky.
pub fn ambient_sky(ambience: &Ambience, image: Option<SkyImage>, base: Option<SkyImage>) -> AmbientSky {
    let usable = |i: &SkyImage| i.width > 0 && i.height > 0 && i.rgba.len() >= i.width * i.height * 4;
    let picture = image.filter(usable);
    let (width, height) = sky_size(picture.as_ref());
    let colours = ambience.sky_top.is_some() || ambience.sky_bottom.is_some();
    let own = base.filter(usable).filter(|_| !colours);
    let top = ambience.sky_top.or(ambience.sky_bottom).unwrap_or([140.0, 180.0, 220.0]);
    let bottom = ambience.sky_bottom.unwrap_or(top);
    let mut rgba = vec![0u8; width * height * 4];
    // The level's sky is a quarter turn: a picture that goes once round has it four times.
    let across = 4 / sky_turns(width, height);
    for row in 0..height {
        // The last row is the horizon, row 0 is 67.5 degrees up (0.75 of the way to the zenith).
        let up = ((height - 1 - row) as f64 / (height - 1) as f64) * 0.75;
        let t = (up / ambience.sky_horizon).min(1.0);
        let c = [0, 1, 2].map(|k| round(bottom[k] + (top[k] - bottom[k]) * t) as u8);
        for x in 0..width {
            let c = match &own {
                Some(o) => {
                    let s = (row * o.height / height * o.width + x * across * o.width / width % o.width) * 4;
                    [o.rgba[s], o.rgba[s + 1], o.rgba[s + 2]]
                }
                None => c,
            };
            rgba[(row * width + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 0]);
        }
    }
    if let Some(p) = picture {
        let rows = round(height as f64 * IMAGE_SHARE) as usize;
        for r in 0..rows {
            let row = height - 1 - r; // from the horizon up
            // Blended between the picture's texels, round its sides too: they meet each other on the horizon.
            let y = (((rows - r) as f64 - 0.5) / rows as f64 * p.height as f64 - 0.5).clamp(0.0, (p.height - 1) as f64);
            let (y0, fy) = (y.floor() as usize, y.fract());
            let y1 = (y0 + 1).min(p.height - 1);
            let fade = if r as f64 > rows as f64 * (1.0 - IMAGE_FADE) { (rows - r) as f64 / (rows as f64 * IMAGE_FADE) } else { 1.0 };
            for x in 0..width {
                let at = (x as f64 + 0.5) / width as f64 * p.width as f64 - 0.5;
                let fx = at - at.floor();
                let x0 = (at.floor() + p.width as f64) as usize % p.width;
                let x1 = (x0 + 1) % p.width;
                // Each texel's colour by its own alpha, so what is clear does not tint the edge beside it.
                let (mut a, mut sum) = (0.0, [0.0; 3]);
                for (s, w) in [(y0 * p.width + x0, (1.0 - fx) * (1.0 - fy)), (y0 * p.width + x1, fx * (1.0 - fy)), (y1 * p.width + x0, (1.0 - fx) * fy), (y1 * p.width + x1, fx * fy)] {
                    let wa = w * p.rgba[s * 4 + 3] as f64 / 255.0;
                    a += wa;
                    for (k, v) in sum.iter_mut().enumerate() {
                        *v += p.rgba[s * 4 + k] as f64 * wa;
                    }
                }
                let d = (row * width + x) * 4;
                let keep = 1.0 - a * fade;
                for k in 0..3 {
                    rgba[d + k] = round(rgba[d + k] as f64 * keep + sum[k] * fade) as u8;
                }
                rgba[d + 3] = round(a * fade * 255.0) as u8;
            }
        }
    }
    AmbientSky { width, height, rgba }
}

/// The haze for Clear weather (`ambientFog`): the track's colour (0..255), its start and end in feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmbientFog {
    pub color: [f64; 3],
    pub start_ft: f64,
    pub end_ft: f64,
}

/// The haze for Clear weather (`ambientFog`): the track's colour, its start and end scaled so its end is the port's
/// clear-day range `range_ft`. `None` when the track gives no haze.
pub fn ambient_fog(ambience: Option<&Ambience>, range_ft: f64) -> Option<AmbientFog> {
    let ambience = ambience?;
    let color = ambience.fog_color?;
    let end = ambience.fog_end_ft.unwrap_or(range_ft);
    let start = end.min(ambience.fog_start_ft.unwrap_or(0.0));
    Some(AmbientFog { color, start_ft: (start / end) * range_ft, end_ft: range_ft })
}

/// OpenMTM2's tests/ambience.test.mjs.
#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::mtm::txv::parse_txv_as_engine;

    const TXV: &str = "formatVersion=2\r\nskyTopColor=71,13,14\r\nskyBottomColor=129,38,15\r\nskyHorizon=0.24\r\nfogColor=130,39,16\r\nfogStartFt=157\r\nfogEndFt=785\r\nlightTint=0.89,1.19,1.34\r\n";

    fn read(txv: &str) -> Option<Ambience> {
        read_ambience(Some(&parse_txv_as_engine(txv.as_bytes())))
    }

    fn px(sky: &AmbientSky, x: usize, row: usize) -> [u8; 3] {
        let i = (row * sky.width + x) * 4;
        [sky.rgba[i], sky.rgba[i + 1], sky.rgba[i + 2]]
    }

    #[test]
    fn the_keys_are_read_a_txv_without_them_has_no_ambience() {
        let a = read(TXV).unwrap();
        assert_eq!(a.sky_top, Some([71.0, 13.0, 14.0]));
        assert!(a.sky);
        assert_eq!(read("formatVersion=1\r\n"), None);
        assert_eq!(read_ambience(None), None);
    }

    #[test]
    fn the_sky_texture_bottom_colour_on_the_horizon_top_colour_from_sky_horizon_up() {
        let sky = ambient_sky(&read(TXV).unwrap(), None, None);
        assert_eq!((sky.width, sky.height, sky.rgba.len()), (256, 256, 256 * 256 * 4));
        assert_eq!(px(&sky, 0, 255), [129, 38, 15]); // the horizon (the texture's bottom row)
        assert_eq!(px(&sky, 0, 0), [71, 13, 14]); // 67.5 degrees up, past skyHorizon
    }

    #[test]
    fn the_picture_sits_on_the_horizon_its_top_fading_into_the_gradient() {
        let white = [255u8; 16];
        let sky = ambient_sky(&read(TXV).unwrap(), Some(SkyImage { width: 2, height: 2, rgba: &white }), None);
        assert_eq!(px(&sky, 10, 255), [255, 255, 255]);
        assert_eq!(px(&sky, 10, 0), [71, 13, 14]); // above the picture
    }

    #[test]
    fn a_wide_picture_goes_once_round_any_other_four_times() {
        let a = read(TXV).unwrap();
        let white = vec![255u8; 640 * 196 * 4];
        let sky = |width, height| ambient_sky(&a, Some(SkyImage { width, height, rgba: &white[..width * height * 4] }), None);
        let quarter = sky(640, 196); // Motorhead's
        assert_eq!((quarter.width, quarter.height, sky_turns(quarter.width, quarter.height)), (1024, 1024, 4));
        let full = sky(512, 64);
        assert_eq!((full.width, full.height, sky_turns(full.width, full.height)), (2048, 512, 1));
        assert_eq!(px(&full, 2047, 511), [255, 255, 255]);
        assert_eq!(px(&full, 0, 0), [71, 13, 14]);
    }

    #[test]
    fn a_picture_without_sky_colours_lies_over_the_levels_own_sky() {
        let a = chosen_ambience(read(TXV.replace("fogColor", "skyImage=ART\\X.PNG\r\nfogColor").as_str()), AmbienceParts { sky: false, ..Default::default() }).unwrap();
        // The picture's left half is clear.
        let picture = [[9, 9, 9, 0], [255, 255, 255, 255]].concat();
        let level = [10u8, 20, 30, 255];
        let sky = ambient_sky(&a, Some(SkyImage { width: 2, height: 1, rgba: &picture }), Some(SkyImage { width: 1, height: 1, rgba: &level }));
        assert_eq!((px(&sky, 64, 255), px(&sky, 191, 255), px(&sky, 191, 0)), ([11, 21, 31], [254, 254, 254], [10, 20, 30]));
        // Its alpha tells the realistic sky where the picture is.
        let alpha = |x: usize, row: usize| sky.rgba[(row * 256 + x) * 4 + 3];
        assert_eq!((alpha(64, 255) < 3, alpha(191, 255) > 252, alpha(191, 0)), (true, true, 0));
    }

    #[test]
    fn the_switches_leave_out_a_tracks_sky_colours_picture_and_haze() {
        let a = read(TXV);
        assert_eq!(chosen_ambience(a.clone(), AmbienceParts::default()), a);
        let none = chosen_ambience(a.clone(), AmbienceParts { sky: false, image: false, fog: false }).unwrap();
        assert!(!none.sky && none.fog_color.is_none() && none.light_tint == a.as_ref().unwrap().light_tint);
        assert_eq!(ambient_fog(Some(&none), 7000.0), None);
        assert_eq!(chosen_ambience(read("fogColor=1,2,3\r\n"), AmbienceParts { fog: false, ..Default::default() }), None);
        assert_eq!(chosen_ambience(None, AmbienceParts::default()), None);
    }

    #[test]
    fn the_haze_keeps_its_colour_and_proportions_over_the_views_range() {
        let a = read(TXV).unwrap();
        let haze = ambient_fog(Some(&a), 7000.0).unwrap();
        assert_eq!(haze.color, [130.0, 39.0, 16.0]);
        assert_eq!(haze.end_ft, 7000.0);
        assert!((haze.start_ft - (157.0 / 785.0) * 7000.0).abs() < 1e-9);
        assert_eq!(ambient_fog(None, 7000.0), None);
    }
}
