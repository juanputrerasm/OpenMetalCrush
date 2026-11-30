//! The typed cheat codes, ported from OpenMTM2 `src/game/cheats.js` (MONSTER_EXE_ANALYSIS.md 15): the game keeps the
//! last 8 keys typed and compares them with each code.
//!
//! DANCE and TREX are Monster Truck Madness 1's (MTM1_MONSTER_EXE_ANALYSIS.md 3, 0x42f900): an oscilloscope of the
//! sound mixer's output across the screen, and the player's truck drawn as the dinosaur REX.BIN.

pub const CHEAT_CODES: [&str; 4] = ["GOLD", "FRAME", "DANCE", "TREX"];

/// TREX, as MTM1 sets the truck up for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trex {
    pub model: &'static str,
    /// The tires this far under the truck's origin, ft.
    pub tire_drop_ft: f64,
    /// The tires this far either side, ft.
    pub tire_x_ft: f64,
    pub front_z_ft: f64,
    pub rear_z_ft: f64,
    /// The hull's radius, ft.
    pub radius_ft: f64,
}

/// The tires 24 ft under the truck's origin, at x 4 ft either side and z 5.67 ft ahead and 4 ft behind, and the hull's
/// radius 30 ft. The port draws the dinosaur that high over the wheels' hubs.
pub const TREX: Trex = Trex { model: "REX.BIN", tire_drop_ft: 24.0, tire_x_ft: 4.0, front_z_ft: 5.67, rear_z_ft: -4.0, radius_ft: 30.0 };

pub const MAX_TYPED: usize = 8;

/// The code the typed letters end with, or None.
pub fn cheat_typed(typed: &str) -> Option<&'static str> {
    CHEAT_CODES.iter().copied().find(|code| typed.ends_with(code))
}

/// The typed letters after one more key (`code` is a KeyboardEvent.code), the last 8 kept.
pub fn type_key(typed: &str, code: &str) -> String {
    let letter = code.strip_prefix("Key").filter(|l| l.len() == 1 && l.as_bytes()[0].is_ascii_uppercase());
    match letter {
        Some(l) => {
            let all = format!("{typed}{l}");
            let skip = all.chars().count().saturating_sub(MAX_TYPED);
            all.chars().skip(skip).collect()
        }
        None => typed.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_word(word: &str) -> String {
        word.chars().fold(String::new(), |typed, letter| type_key(&typed, &format!("Key{letter}")))
    }

    #[test]
    fn the_last_8_letters_typed_are_compared_with_each_code() {
        let mut typed = String::new();
        for code in ["KeyX", "KeyG", "KeyO", "KeyL"] {
            typed = type_key(&typed, code);
        }
        assert_eq!(cheat_typed(&typed), None);
        typed = type_key(&typed, "KeyD");
        assert_eq!(cheat_typed(&typed), Some("GOLD"));
        for c in "ABCDEFGHIJ".chars() {
            typed = type_key(&typed, &format!("Key{c}"));
        }
        assert_eq!(typed.len(), 8);
        assert_eq!(type_key("AB", "ArrowUp"), "AB", "non-letters are not typed");
        for code in ["KeyF", "KeyR", "KeyA", "KeyM", "KeyE"] {
            typed = type_key(&typed, code);
        }
        assert_eq!(cheat_typed(&typed), Some("FRAME"));
    }

    #[test]
    fn monster_truck_madness_1s_codes_dance_and_trex() {
        assert_eq!(cheat_typed(&type_word("XXDANCE")), Some("DANCE"));
        assert_eq!(cheat_typed(&type_word("TREX")), Some("TREX"));
        assert_eq!(cheat_typed(&type_word("TRE")), None);
        // The dinosaur stands 24 ft over the tires (0x42f900).
        assert_eq!(TREX.model, "REX.BIN");
        assert_eq!(TREX.tire_drop_ft, 24.0);
    }
}
