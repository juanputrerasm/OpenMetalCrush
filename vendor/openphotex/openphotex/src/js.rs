//! JavaScript number semantics, for ports that must give the TypeScript library's results bit for bit.

/// `Math.round`: halves go toward +infinity (`Math.round(-2.5)` is -2), unlike `f64::round`.
pub fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

/// ECMAScript ToInt32: what `x | 0`, `x >> n` and Int32Array stores do to a number.
pub fn to_int32(x: f64) -> i32 {
    to_uint32(x) as i32
}

/// ECMAScript ToUint32: what `x >>> 0` and Uint32Array stores do.
pub fn to_uint32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    let t = x.trunc();
    t.rem_euclid(4294967296.0) as u32
}

/// What a Uint8Array store does: ToUint8, modulo 256 (not clamped).
pub fn to_uint8(x: f64) -> u8 {
    to_uint32(x) as u8
}

/// What a Uint8ClampedArray store does: clamp to 0..=255, round half to even.
pub fn to_uint8_clamp(x: f64) -> u8 {
    if x.is_nan() || x <= 0.0 {
        return 0;
    }
    if x >= 255.0 {
        return 255;
    }
    let f = x.floor();
    let d = x - f;
    let r = if d > 0.5 || (d == 0.5 && f % 2.0 != 0.0) { f + 1.0 } else { f };
    r as u8
}

/// `Math.fround`.
pub fn fround(x: f64) -> f64 {
    x as f32 as f64
}

// Text-number rules: how JavaScript reads numbers out of text and writes them back. Formats that are text (track
// scripts, TRK, KLP, ghosts...) need them to read the same values and write the same text as the game tools.

use crate::text::{is_js_whitespace, js_trim};

/// `x || 0` for a number: NaN and -0 become 0.
pub fn or_zero(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 { 0.0 } else { x }
}


/// `Math.min(a, b)` for two numbers (NaN wins).
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b || (a == b && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

/// `Math.max(a, b)` for two numbers (NaN wins).
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b || (a == b && b.is_sign_negative()) {
        a
    } else {
        b
    }
}

fn trim_start_js(s: &str) -> &str {
    s.trim_start_matches(is_js_whitespace)
}

/// Length of the leading ASCII digits of `b` from `i`.
fn digits_from(b: &[u8], i: usize) -> usize {
    b[i..].iter().take_while(|c| c.is_ascii_digit()).count()
}

/// The longest prefix of `s` that is a StrUnsignedDecimalLiteral without `Infinity`: digits, `.`, digits, exponent.
/// Returns its byte length (0 when none).
fn decimal_prefix(s: &str) -> usize {
    let b = s.as_bytes();
    let int = digits_from(b, 0);
    let mut i = int;
    let mut frac = 0;
    if b.get(i) == Some(&b'.') {
        frac = digits_from(b, i + 1);
        if int == 0 && frac == 0 {
            return 0;
        }
        i += 1 + frac;
    }
    if int == 0 && frac == 0 {
        return 0;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp = digits_from(b, j);
        if exp > 0 {
            i = j + exp;
        }
    }
    i
}

/// `parseFloat(s)`: leading JS whitespace skipped, the longest decimal prefix read (or `Infinity`), else NaN.
pub fn parse_float(s: &str) -> f64 {
    let s = trim_start_js(s);
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let v = if rest.starts_with("Infinity") {
        f64::INFINITY
    } else {
        let n = decimal_prefix(rest);
        if n == 0 {
            return f64::NAN;
        }
        rest[..n].parse::<f64>().unwrap_or(f64::NAN)
    };
    if neg { -v } else { v }
}

/// `parseInt(s, 10)`: leading JS whitespace skipped, a sign, the longest run of decimal digits, else NaN.
pub fn parse_int(s: &str) -> f64 {
    let s = trim_start_js(s);
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let n = digits_from(rest.as_bytes(), 0);
    if n == 0 {
        return f64::NAN;
    }
    let v = rest[..n].parse::<f64>().unwrap_or(f64::NAN);
    if neg { -v } else { v }
}

/// `Number(s)` for a string: JS whitespace trimmed, empty is 0, `0x`/`0o`/`0b` integers, a whole decimal literal
/// (or `Infinity`) with an optional sign, anything else NaN.
pub fn number(s: &str) -> f64 {
    let s = js_trim(s);
    if s.is_empty() {
        return 0.0;
    }
    let b = s.as_bytes();
    if b.len() > 2 && b[0] == b'0' {
        let radix = match b[1] {
            b'x' | b'X' => 16,
            b'o' | b'O' => 8,
            b'b' | b'B' => 2,
            _ => 0,
        };
        if radix != 0 {
            let digits = &s[2..];
            if !digits.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return radix_value(digits, radix);
        }
    }
    let (neg, rest) = match b[0] {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let v = if rest == "Infinity" {
        f64::INFINITY
    } else {
        let n = decimal_prefix(rest);
        if n == 0 || n != rest.len() {
            return f64::NAN;
        }
        rest.parse::<f64>().unwrap_or(f64::NAN)
    };
    if neg { -v } else { v }
}

/// The value of radix digits, correctly rounded (exact below 2^128, accumulated in doubles past it).
fn radix_value(digits: &str, radix: u32) -> f64 {
    let mut exact: u128 = 0;
    for (i, c) in digits.chars().enumerate() {
        let d = c.to_digit(radix).unwrap() as u128;
        match exact.checked_mul(radix as u128).and_then(|v| v.checked_add(d)) {
            Some(v) => exact = v,
            None => {
                let mut f = exact as f64;
                for c in digits.chars().skip(i) {
                    f = f * radix as f64 + c.to_digit(radix).unwrap() as f64;
                }
                return f;
            }
        }
    }
    exact as f64
}

/// `String(x)` for a number: the shortest round-trip digits in JavaScript's layout (`1e+21`, `1e-7`, `0.000001`).
pub fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if x < 0.0 {
        return format!("-{}", number_to_string(-x));
    }
    let e = format!("{x:e}");
    let (mantissa, exp) = e.split_once('e').unwrap();
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp.parse::<i32>().unwrap() + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let sign = if n - 1 < 0 { '-' } else { '+' };
        let rest = if k > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        format!("{}{rest}e{sign}{}", &digits[..1], (n - 1).abs())
    }
}

/// `x.toFixed(digits)`: the exact value rounded half up (away from zero on the magnitude) at `digits` places;
/// `String(x)` from 1e21 up.
pub fn to_fixed(x: f64, digits: usize) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.abs() >= 1e21 {
        return number_to_string(x);
    }
    let (sign, x) = if x < 0.0 { ("-", -x) } else { ("", x.abs()) };
    // The exact decimal expansion (a double has at most 1074 fraction digits), then rounded by hand.
    let exact = format!("{x:.1100}");
    let (int, frac) = exact.split_once('.').unwrap();
    let mut kept: Vec<u8> = int.bytes().chain(frac.bytes().take(digits)).collect();
    if frac.as_bytes()[digits] >= b'5' {
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, b'1');
                break;
            }
            i -= 1;
            if kept[i] == b'9' {
                kept[i] = b'0';
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let split = kept.len() - digits;
    let int = std::str::from_utf8(&kept[..split]).unwrap();
    let int = if int.is_empty() { "0" } else { int };
    if digits == 0 {
        format!("{sign}{int}")
    } else {
        format!("{sign}{int}.{}", std::str::from_utf8(&kept[split..]).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_number_conversions() {
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(0.49999999999999994), 0.0);
        assert_eq!(to_int32(4294967295.0), -1);
        assert_eq!(to_int32(-1.5), -1);
        assert_eq!(to_uint32(-1.0), 4294967295);
        assert_eq!(to_uint8(256.0 + 7.9), 7);
        assert_eq!(to_uint8_clamp(2.5), 2);
        assert_eq!(to_uint8_clamp(3.5), 4);
    }
}
