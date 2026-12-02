//! Text as the TypeScript library decodes and trims it.

/// WHATWG "latin1", which is really windows-1252: the bytes 0x80..=0x9F as their cp1252 characters, the five
/// unassigned ones as the C1 controls, everything else as the Latin-1 code point. Ports `new TextDecoder("latin1")`.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x008D,
    0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
    0x0153, 0x009D, 0x017E, 0x0178,
];

/// Decode 8-bit text as `new TextDecoder("latin1").decode(bytes)` does.
pub fn decode_latin1(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => char::from_u32(CP1252_HIGH[(b - 0x80) as usize] as u32).unwrap(),
            _ => b as char,
        })
        .collect()
}

/// Encode `text` as windows-1252, the exact inverse of `decode_latin1`; `Err(char index)` for the first
/// character it cannot store. Ports `encodeWindows1252` (`src/text.ts`).
pub fn encode_windows1252(text: &str) -> Result<Vec<u8>, usize> {
    text.chars()
        .enumerate()
        .map(|(i, c)| {
            let code = c as u32;
            if let Some(at) = CP1252_HIGH.iter().position(|&h| h as u32 == code) {
                Ok(0x80 + at as u8)
            } else if code <= 0xFF && !(0x80..=0x9F).contains(&code) {
                Ok(code as u8)
            } else {
                Err(i)
            }
        })
        .collect()
}

/// The characters JavaScript's `String.prototype.trim` removes (WhiteSpace and LineTerminator). Not
/// `char::is_whitespace`, which also takes U+0085.
pub fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
            | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// `value.trim()`.
pub fn js_trim(value: &str) -> &str {
    value.trim_matches(is_js_whitespace)
}

/// The trim every POD string gets: code points 0x00..=0x20 at either end (`/^[\x00-\x20]+|[\x00-\x20]+$/g`).
pub fn trim_pod_string(value: &str) -> &str {
    value.trim_matches(|c: char| (c as u32) <= 0x20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin1_is_windows_1252() {
        assert_eq!(decode_latin1(&[0x80, 0x81, 0x9F, 0xA0, 0xFF, b'A']), "\u{20AC}\u{81}\u{178}\u{A0}\u{FF}A");
    }

    #[test]
    fn encode_is_the_inverse_of_decode() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(encode_windows1252(&decode_latin1(&all)).unwrap(), all);
        assert_eq!(encode_windows1252("a\u{2603}"), Err(1));
    }

    #[test]
    fn js_trim_keeps_nel_and_drops_nbsp() {
        assert_eq!(js_trim("\u{A0} a \u{85}"), "a \u{85}");
        assert_eq!(trim_pod_string("\0 a\u{A0}\x1f"), "a\u{A0}");
    }
}
