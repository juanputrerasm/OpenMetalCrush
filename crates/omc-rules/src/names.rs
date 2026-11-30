//! The Names key (N), ported from OpenMTM2 `src/game/names.js`: what is written above each truck in the world, cycled
//! through nothing, the trucks' names, the drivers' names, then both.

pub const NAMES_OFF: u8 = 0;
pub const NAMES_TRUCKS: u8 = 1;
pub const NAMES_DRIVERS: u8 = 2;
pub const NAMES_BOTH: u8 = 3;

pub fn next_names_mode(mode: u8) -> u8 {
    (mode + 1) % 4
}

/// A label: one line, or the driver over the truck.
#[derive(Debug, Clone, PartialEq)]
pub enum NameLabel {
    One(String),
    Two(String, String),
}

/// `nameLabel`: `truck_name(file)` is the catalogue's name.
pub fn name_label(mode: u8, entrant: Option<(&str, &str)>, truck_name: &dyn Fn(&str) -> String) -> Option<NameLabel> {
    let (file, name) = entrant?;
    match mode {
        NAMES_TRUCKS => Some(NameLabel::One(truck_name(file))),
        NAMES_DRIVERS => (!name.is_empty()).then(|| NameLabel::One(name.to_string())),
        NAMES_BOTH => Some(if name.is_empty() { NameLabel::One(truck_name(file)) } else { NameLabel::Two(name.to_string(), truck_name(file)) }),
        _ => None,
    }
}

/// A label as one line (the course map): the first of two.
pub fn name_line(label: Option<&NameLabel>) -> Option<&str> {
    match label? {
        NameLabel::One(s) | NameLabel::Two(s, _) => Some(s),
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/names.test.mjs.
    use super::*;

    fn truck_name(f: &str) -> String {
        if f == "BIGFOOT.TRK" { "Bigfoot".into() } else { f.into() }
    }

    #[test]
    fn n_goes_round_four_states() {
        let mut seen = vec![NAMES_OFF];
        for _ in 0..4 {
            seen.push(next_names_mode(*seen.last().unwrap()));
        }
        assert_eq!(seen, [NAMES_OFF, NAMES_TRUCKS, NAMES_DRIVERS, NAMES_BOTH, NAMES_OFF]);
    }

    #[test]
    fn labels_by_state() {
        let e = Some(("BIGFOOT.TRK", "Sam"));
        assert_eq!(name_label(NAMES_OFF, e, &truck_name), None);
        assert_eq!(name_label(NAMES_TRUCKS, e, &truck_name), Some(NameLabel::One("Bigfoot".into())));
        assert_eq!(name_label(NAMES_DRIVERS, e, &truck_name), Some(NameLabel::One("Sam".into())));
        assert_eq!(name_label(NAMES_BOTH, e, &truck_name), Some(NameLabel::Two("Sam".into(), "Bigfoot".into())));
        assert_eq!(name_label(NAMES_BOTH, Some(("BIGFOOT.TRK", "")), &truck_name), Some(NameLabel::One("Bigfoot".into())));
        assert_eq!(name_label(NAMES_BOTH, None, &truck_name), None);
        assert_eq!(name_line(Some(&NameLabel::Two("Sam".into(), "Bigfoot".into()))), Some("Sam"));
        assert_eq!(name_line(None), None);
    }
}
