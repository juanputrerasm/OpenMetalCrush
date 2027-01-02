//! A truck's file: `TRUCK\<name>.TRK`, or `TRUCK\<name>.TR2` in the earlier form of MTM2.2 (openphotex `truck/tr2.rs`).
//! Ports OpenMTM2 `src/shared/truck-files.js`.
//!
//! A truck is known by its file with the extension, and of a pair with one name only one is listed: the `.TRK` if it has
//! parts itself, otherwise the `.TR2`, whose `.TRK` is then its twin for older games. So a name from elsewhere (a driver's last truck, another player's, a replay's) can be the
//! other one's of a pair.

use crate::catalog::CatalogTruck;

/// The name without the extension, when it is a truck's.
fn split(file: &str) -> Option<&str> {
    let at = file.len().checked_sub(4)?;
    let ext = file.get(at..)?;
    (ext.eq_ignore_ascii_case(".TRK") || ext.eq_ignore_ascii_case(".TR2")).then(|| &file[..at])
}

/// Whether a name is a `.TR2`'s (`isTr2File`).
pub fn is_tr2_file(file: &str) -> bool {
    split(file).is_some() && file.ends_with('2')
}

/// A truck's file without its extension (`truckStem`).
pub fn truck_stem(file: &str) -> &str {
    split(file).unwrap_or(file)
}

/// The file under `TRUCK\` a name means: with its own extension, `.TRK` when it has none (`truckFileName`).
pub fn truck_file_name(file: &str) -> String {
    if split(file).is_some() { file.to_string() } else { format!("{file}.TRK") }
}

/// The `.TRK` beside a `.TR2` (the same truck, for a game that reads no `.TR2`); any other file as it is (`trkTwin`).
pub fn trk_twin(file: &str) -> String {
    if is_tr2_file(file) { format!("{}.TRK", truck_stem(file)) } else { file.to_string() }
}

/// The listed truck a file means: that very file, else the other one of its pair (`listedTruck`).
pub fn listed_truck<'a, I>(trucks: I, file: &str) -> Option<&'a CatalogTruck>
where
    I: IntoIterator<Item = &'a CatalogTruck>,
    I::IntoIter: Clone,
{
    let trucks = trucks.into_iter();
    let key = file.trim();
    if key.is_empty() {
        return None;
    }
    let exact = trucks.clone().find(|t| t.file.eq_ignore_ascii_case(key));
    if exact.is_some() {
        return exact;
    }
    let stem = split(key)?;
    let mut trucks = trucks;
    trucks.find(|t| split(&t.file).is_some_and(|s| s.eq_ignore_ascii_case(stem)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_is_one_truck() {
        assert!(is_tr2_file("big.tr2") && !is_tr2_file("BIG.TRK") && !is_tr2_file("TR2") && !is_tr2_file(""));
        assert_eq!((truck_stem("A.TR2"), truck_stem("a.trk"), truck_stem("EVO2:X"), truck_stem("D.CAR")), ("A", "a", "EVO2:X", "D.CAR"));
        assert_eq!((truck_file_name("A"), truck_file_name("A.TR2")), ("A.TRK".into(), "A.TR2".into()));
        assert_eq!((trk_twin("A.TR2"), trk_twin("A.TRK"), trk_twin("CPR:D.CAR")), ("A.TRK".into(), "A.TRK".into(), "CPR:D.CAR".into()));
        let list: Vec<CatalogTruck> = ["A.TR2", "B.TRK", "EVO2:A.TRK"].iter().map(|f| CatalogTruck { file: f.to_string(), ..Default::default() }).collect();
        let of = |f: &str| listed_truck(&list, f).map(|t| t.file.as_str());
        assert_eq!((of("a.trk"), of("B.TR2"), of("b.trk"), of("C.TRK"), of(""), of("evo2:a.trk")), (Some("A.TR2"), Some("B.TRK"), Some("B.TRK"), None, None, Some("EVO2:A.TRK")));
    }
}
