//! Ports `src/mtm/ghost.ts`: a Community Patch 4 Time Attack ghost (`Ghosts\*.gst`), text reader and writer.
//!
//! One best lap as text (Community Patch 4 2.0.52.4, OpenMTM2 docs/CP4_ENGINE_UPDATES.md 9.5), "\n" line ends (a
//! "\r" before one is tolerated), lines of at most 1,024 characters:
//!
//! ```text
//! MTM2GHOST 1
//! track <file>                 at most 63 characters
//! trackname <display name>     at most 95
//! truck <file>                 at most 63
//! truckname <display name>     at most 95
//! driver <name>                at most 63
//! laptime <seconds>            above 0, at most 1e6
//! splits <n> <n times>         n 0..100, cumulative checkpoint times of the lap
//! samples <n>                  n 2..200,000, then n lines of 29 numbers (9 significant digits, single spaces):
//!
//!   1 time into the lap (never decreasing)   2-4 position   5-7 orientation (three angles)
//!   8-10 front axle position (body frame)    11-13 rear axle position   14-15 front, rear articulation
//!   16-17 front, rear steering   18-21 the FR, FL, RR, RL tyres' vertical offsets
//!   22-25 their rotation angles   26-29 their spin rates
//! ```
//!
//! Recorded at 25 Hz from the player's own simulation, played back as recorded. Every value finite, |v| at most
//! 1e7, |position| at most 1e6; a short or unterminated last line is an error. The game's axis and angle
//! conventions were not published: this module reads and writes the numbers only. Names inside are data, never a
//! path.
//!
//! This file also holds the JavaScript number and string helpers the `saves` ports share (`Number()`,
//! `parseInt`, `String(n)`, `toFixed`, `toPrecision`, line splitting); see [`js`].

use serde::{Deserialize, Serialize};

pub const GHOST_MAGIC: &str = "MTM2GHOST 1";
pub const GHOST_COLUMNS: usize = 29;
pub const GHOST_RATE_HZ: u32 = 25;
pub const GHOST_MAX_SAMPLES: usize = 200000;
pub const GHOST_MAX_SPLITS: usize = 100;
pub const GHOST_MAX_LINE: usize = 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ghost {
    pub track: String,
    pub track_name: String,
    pub truck: String,
    pub truck_name: String,
    pub driver: String,
    pub lap_time: f64,
    /// Cumulative checkpoint times of the lap, seconds.
    pub splits: Vec<f64>,
    /// n x 29 numbers, row after row (a `Float64Array`).
    pub samples: Vec<f64>,
}

fn limit(key: &str) -> Option<usize> {
    match key {
        "track" | "truck" | "driver" => Some(63),
        "trackname" | "truckname" => Some(95),
        _ => None,
    }
}

/// Read a ghost; `Err` with the TS `RangeError` message naming what is wrong. `parseGhost` on bytes.
pub fn parse_ghost(input: &[u8]) -> Result<Ghost, String> {
    parse_ghost_text(&crate::text::decode_latin1(input))
}

/// `parseGhost` on a string.
pub fn parse_ghost_text(text: &str) -> Result<Ghost, String> {
    let Some(body) = text.strip_suffix('\n') else { return Err("ghost: the last line is not terminated".into()) };
    let lines: Vec<&str> = body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    if lines.iter().any(|l| js::len16(l) > GHOST_MAX_LINE) {
        return Err(format!("ghost: a line is over {GHOST_MAX_LINE} characters"));
    }
    if lines[0] != GHOST_MAGIC {
        return Err("ghost: not an MTM2GHOST 1 file".into());
    }
    let mut at = 1;
    let mut keyed = |key: &str| -> Result<String, String> {
        let line = lines.get(at).copied().unwrap_or("");
        at += 1;
        if !line.starts_with(&format!("{key} ")) && line != key {
            return Err(format!("ghost: expected \"{key}\""));
        }
        let value = line.get(key.len() + 1..).unwrap_or("");
        if let Some(max) = limit(key) {
            if js::len16(value) > max {
                return Err(format!("ghost: {key} is over {max} characters"));
            }
        }
        Ok(value.to_string())
    };
    let track = keyed("track")?;
    let track_name = keyed("trackname")?;
    let truck = keyed("truck")?;
    let truck_name = keyed("truckname")?;
    let driver = keyed("driver")?;
    let lap_time = finite(&keyed("laptime")?, "laptime", 1e6)?;
    if lap_time.is_nan() || lap_time <= 0.0 {
        return Err("ghost: laptime must be above 0".into());
    }
    let split_line = keyed("splits")?;
    let split_parts: Vec<&str> = split_line.split(' ').filter(|s| !s.is_empty()).collect();
    let n_splits = split_parts.first().map_or(f64::NAN, |s| js::to_number(s));
    if !js::is_integer(n_splits)
        || n_splits < 0.0
        || n_splits > GHOST_MAX_SPLITS as f64
        || split_parts.len() as f64 != n_splits + 1.0
    {
        return Err("ghost: bad splits line".into());
    }
    let splits = split_parts[1..].iter().map(|v| finite(v, "split", 1e7)).collect::<Result<Vec<_>, _>>()?;
    let n = js::to_number(&keyed("samples")?);
    if !js::is_integer(n) || n < 2.0 || n > GHOST_MAX_SAMPLES as f64 {
        return Err("ghost: samples must be 2..200000".into());
    }
    let follow = lines.len() as f64 - at as f64;
    if follow != n {
        return Err(format!("ghost: {} samples announced, {} lines follow", js::num(n), js::num(follow)));
    }
    let n = n as usize;
    let mut samples = vec![0.0; n * GHOST_COLUMNS];
    for i in 0..n {
        let parts: Vec<&str> = lines[at + i].split(' ').collect();
        if parts.len() != GHOST_COLUMNS {
            return Err(format!("ghost: sample {} has {} values, not {GHOST_COLUMNS}", i + 1, parts.len()));
        }
        for (c, part) in parts.iter().enumerate() {
            let max = if (1..=3).contains(&c) { 1e6 } else { 1e7 };
            samples[i * GHOST_COLUMNS + c] = finite(part, &format!("sample {} value {}", i + 1, c + 1), max)?;
        }
        if i > 0 && samples[i * GHOST_COLUMNS] < samples[(i - 1) * GHOST_COLUMNS] {
            return Err(format!("ghost: sample {}'s time goes back", i + 1));
        }
    }
    Ok(Ghost { track, track_name, truck, truck_name, driver, lap_time, splits, samples })
}

fn finite(v: &str, what: &str, max: f64) -> Result<f64, String> {
    let n = js::to_number(v);
    if crate::text::js_trim(v).is_empty() || !n.is_finite() || n.abs() > max {
        return Err(format!("ghost: {what} {v} is out of range"));
    }
    Ok(n)
}

/// `Number(v.toPrecision(9))` as text, -0 as "0".
fn sig(v: f64) -> String {
    let s = js::to_precision_number(v, 9);
    if s == 0.0 && s.is_sign_negative() { "0".into() } else { js::num(s) }
}

/// A ghost's text ("\n" lines). `Err` with the TS `RangeError` message for values the reader would refuse.
/// `writeGhost`.
pub fn write_ghost(g: &Ghost) -> Result<String, String> {
    let n = g.samples.len() as f64 / GHOST_COLUMNS as f64;
    if !js::is_integer(n) || n < 2.0 || n > GHOST_MAX_SAMPLES as f64 {
        return Err("ghost: samples must be 2..200000 rows of 29".into());
    }
    if g.splits.len() > GHOST_MAX_SPLITS {
        return Err("ghost: at most 100 splits".into());
    }
    for (key, value) in [
        ("track", &g.track),
        ("trackname", &g.track_name),
        ("truck", &g.truck),
        ("truckname", &g.truck_name),
        ("driver", &g.driver),
    ] {
        if js::len16(value) > limit(key).unwrap() || value.contains(['\r', '\n']) {
            return Err(format!("ghost: {key} does not fit"));
        }
    }
    let n = n as usize;
    let mut splits = vec![g.splits.len().to_string()];
    splits.extend(g.splits.iter().map(|&v| sig(v)));
    let mut out = vec![
        GHOST_MAGIC.to_string(),
        format!("track {}", g.track),
        format!("trackname {}", g.track_name),
        format!("truck {}", g.truck),
        format!("truckname {}", g.truck_name),
        format!("driver {}", g.driver),
        format!("laptime {}", sig(g.lap_time)),
        format!("splits {}", splits.join(" ")),
        format!("samples {n}"),
    ];
    for row in g.samples.chunks(GHOST_COLUMNS) {
        out.push(row.iter().map(|&v| sig(v)).collect::<Vec<_>>().join(" "));
    }
    let text = format!("{}\n", out.join("\n"));
    parse_ghost_text(&text)?;
    Ok(text)
}

/// JavaScript number and string semantics the `saves` ports need, so their text matches the TypeScript library's
/// exactly: `Number(string)`, `parseInt(string, 10)`, `String(number)`, `toFixed`, `toPrecision`, `Math.max` and
/// `Math.min`, string lengths in UTF-16 units, and `split(/\r?\n|\r/)`.
pub(crate) mod js {

    /// `string.length`: UTF-16 code units.
    pub fn len16(s: &str) -> usize {
        s.encode_utf16().count()
    }

    /// `Number.isInteger`.
    pub fn is_integer(x: f64) -> bool {
        x.is_finite() && x.trunc() == x
    }

    /// `Math.max(a, b)`: NaN wins, +0 above -0.
    pub fn max(a: f64, b: f64) -> f64 {
        crate::js::max(a, b)
    }

    /// `Math.min(a, b)`: NaN wins, -0 below +0.
    pub fn min(a: f64, b: f64) -> f64 {
        crate::js::min(a, b)
    }

    /// `text.split(/\r?\n|\r/)` (also `/\r\n|\r|\n/`, the same split).
    pub fn split_lines(text: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let bytes = text.as_bytes();
        let (mut start, mut i) = (0, 0);
        while i < bytes.len() {
            match bytes[i] {
                b'\r' => {
                    out.push(&text[start..i]);
                    i += if bytes.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                    start = i;
                }
                b'\n' => {
                    out.push(&text[start..i]);
                    i += 1;
                    start = i;
                }
                _ => i += 1,
            }
        }
        out.push(&text[start..]);
        out
    }

    /// `parseInt(s, 10)`: leading whitespace, a sign, the longest run of decimal digits; NaN for none.
    pub fn parse_int(s: &str) -> f64 {
        crate::js::parse_int(s)
    }

    /// `Number(s)` for a string (StringToNumber): trimmed; "" is 0; `Infinity` with a sign; 0x, 0o, 0b
    /// literals; a decimal literal; NaN otherwise.
    pub fn to_number(s: &str) -> f64 {
        crate::js::number(s)
    }

    /// `String(x)` (Number::toString): the shortest digits that round-trip, laid out as ECMAScript does.
    pub fn num(x: f64) -> String {
        crate::js::number_to_string(x)
    }

    /// The exact decimal expansion of a finite, non-negative `a`: its integer digits and its fraction digits.
    fn exact_decimal(a: f64) -> (String, String) {
        let mut t = a;
        let mut m = 0;
        while t.fract() != 0.0 {
            t *= 2.0;
            m += 1;
        }
        // With m fraction digits the expansion is exact, so the formatter does no rounding.
        let s = format!("{a:.m$}");
        match s.split_once('.') {
            Some((i, f)) => (i.to_string(), f.to_string()),
            None => (s, String::new()),
        }
    }

    /// Add one to a string of decimal digits (carry included, so it may grow by a digit).
    fn increment(digits: &str) -> String {
        let mut d: Vec<u8> = digits.bytes().collect();
        let mut i = d.len();
        loop {
            if i == 0 {
                d.insert(0, b'1');
                break;
            }
            i -= 1;
            if d[i] == b'9' {
                d[i] = b'0';
            } else {
                d[i] += 1;
                break;
            }
        }
        String::from_utf8(d).unwrap()
    }

    /// `x.toFixed(digits)`: rounded on the exact value, a half going up (away from zero).
    pub fn to_fixed(x: f64, digits: usize) -> String {
        if x.is_nan() {
            return "NaN".into();
        }
        if x.abs() >= 1e21 {
            return num(x);
        }
        let neg = x < 0.0;
        let (int, frac) = exact_decimal(x.abs());
        let all = format!("{int}{}", if frac.len() >= digits { &frac[..digits] } else { &frac });
        let mut all = format!("{all}{}", "0".repeat(digits.saturating_sub(frac.len())));
        if frac.as_bytes().get(digits).is_some_and(|&d| d >= b'5') {
            all = increment(&all);
        }
        let split = all.len() - digits;
        let body = if digits == 0 { all } else { format!("{}.{}", &all[..split], &all[split..]) };
        if neg { format!("-{body}") } else { body }
    }

    /// `Number(x.toPrecision(p))` for `p` of 1..=100: `x` rounded to `p` significant digits on its exact value, a
    /// half going up, then read back as the nearest number.
    pub fn to_precision_number(x: f64, p: usize) -> f64 {
        if !x.is_finite() || x == 0.0 {
            return x;
        }
        let (int, frac) = exact_decimal(x.abs());
        let all = format!("{int}{frac}");
        let lead = all.bytes().position(|b| b != b'0').unwrap();
        // The value is 0.<all> x 10^(int.len()), so the first significant digit's power is int.len() - lead - 1.
        let mut exp = int.len() as i64 - lead as i64 - 1;
        let sig = &all[lead..];
        let mut kept = if sig.len() >= p { sig[..p].to_string() } else { format!("{sig}{}", "0".repeat(p - sig.len())) };
        if sig.as_bytes().get(p).is_some_and(|&d| d >= b'5') {
            kept = increment(&kept);
            if kept.len() > p {
                kept.truncate(p);
                exp += 1;
            }
        }
        let v: f64 = format!("{}.{}e{exp}", &kept[..1], &kept[1..]).parse().unwrap();
        if x < 0.0 { -v } else { v }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn number_text_as_javascript() {
            assert_eq!(num(1e21), "1e+21");
            assert_eq!(num(123456789012345680000.0), "123456789012345680000");
            assert_eq!(num(1e-7), "1e-7");
            assert_eq!(num(0.000001), "0.000001");
            assert_eq!(num(-1.5), "-1.5");
            assert_eq!(num(0.1 + 0.2), "0.30000000000000004");
            assert_eq!(to_fixed(0.0078125, 6), "0.007813");
            assert_eq!(to_fixed(-0.0078125, 6), "-0.007813");
            assert_eq!(to_fixed(2.5, 0), "3");
            assert_eq!(to_fixed(-0.0, 2), "0.00");
            assert_eq!(to_fixed(-1e-9, 2), "-0.00");
            assert_eq!(to_fixed(1.005, 2), "1.00");
            assert_eq!(to_fixed(99.999, 2), "100.00");
            assert_eq!(to_precision_number(1048576.125, 9), 1048576.13);
            assert_eq!(to_precision_number(999999999.5, 9), 1e9);
            assert_eq!(to_precision_number(1.0 / 3.0, 9), 0.333333333);
            assert!(to_number("0x1F") == 31.0 && to_number(" -1.e2 ") == -100.0 && to_number("") == 0.0);
            assert!(to_number("inf").is_nan() && to_number("-0x5").is_nan() && to_number(".").is_nan());
            assert!(parse_int("  -12abc") == -12.0 && parse_int("x").is_nan() && parse_int("+7") == 7.0);
            assert_eq!(split_lines("a\r\nb\rc\nd"), ["a", "b", "c", "d"]);
            assert_eq!(max(0.0, -0.0).to_bits(), 0.0f64.to_bits());
        }
    }
}
