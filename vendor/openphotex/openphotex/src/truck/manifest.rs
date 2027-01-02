//! Ports `src/truck/manifest.ts`: telling truck and car manifest dialects apart.
//!
//! All of them are label/value text and several open alike, so the order of the checks matters:
//!
//! 1. 4x4 Evolution opens with a "version" / 6|7 pair.
//! 2. A CPR car opens with "truckName" like an MTM1 truck, but carries a helmet or pace-car label no truck has.
//! 3. MTM2 opens with an "MTM2..." header; MTM1 with the bare "truckName" label.
//!
//! A .TR2, the earlier form of an MTM2.2 truck, is only ever that, so its name settles it before any of them.

use super::common::{truck_manifest_lines, truck_manifest_text_lines};
use super::cpr_car::{is_cpr_car_lines, parse_cpr_car_lines, CprCar};
use super::mtm_trk::{parse_mtm_trk_lines, MtmTrk};
use super::tr2::is_tr2_name;
use crate::evo::trk::{is_evo_trk_lines, parse_evo_trk_lines, EvoTrk};

/// `TruckManifestKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum TruckManifestKind {
    #[serde(rename = "evo")]
    Evo,
    #[serde(rename = "cpr-car")]
    CprCar,
    #[serde(rename = "mtm")]
    Mtm,
}

/// `TruckManifest`: `{ kind, manifest }`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(tag = "kind", content = "manifest")]
pub enum TruckManifest {
    #[serde(rename = "mtm")]
    Mtm(MtmTrk),
    #[serde(rename = "cpr-car")]
    CprCar(CprCar),
    #[serde(rename = "evo")]
    Evo(EvoTrk),
}

/// Which dialect these manifest lines are. Anything not Evo or CPR is read as MTM. `detectTruckManifest`.
pub fn detect_truck_manifest<S: AsRef<str>>(lines: &[S]) -> TruckManifestKind {
    if is_evo_trk_lines(lines) {
        TruckManifestKind::Evo
    } else if is_cpr_car_lines(lines) {
        TruckManifestKind::CprCar
    } else {
        TruckManifestKind::Mtm
    }
}

/// Parse any truck or car manifest, whichever dialect it is. `parseTruckManifest` for bytes. A `.TR2` that is not
/// MTM2.2 is an error; nothing else is.
pub fn parse_truck_manifest(bytes: &[u8], source_name: Option<&str>) -> Result<TruckManifest, String> {
    parse_manifest_lines(&truck_manifest_lines(bytes), source_name)
}

/// `parseTruckManifest` for text.
pub fn parse_truck_manifest_text(text: &str, source_name: Option<&str>) -> Result<TruckManifest, String> {
    parse_manifest_lines(&truck_manifest_text_lines(text), source_name)
}

fn parse_manifest_lines(lines: &[String], source_name: Option<&str>) -> Result<TruckManifest, String> {
    let mtm = || parse_mtm_trk_lines(lines, source_name).map(TruckManifest::Mtm);
    if source_name.is_some_and(is_tr2_name) {
        return mtm();
    }
    // Neither parser can fail on the lines its own check accepted.
    match detect_truck_manifest(lines) {
        TruckManifestKind::Evo => match parse_evo_trk_lines(lines, source_name.unwrap_or("manifest")) {
            Ok(trk) => Ok(TruckManifest::Evo(trk)),
            Err(_) => mtm(),
        },
        TruckManifestKind::CprCar => match parse_cpr_car_lines(lines) {
            Ok(car) => Ok(TruckManifest::CprCar(car)),
            Err(_) => mtm(),
        },
        TruckManifestKind::Mtm => mtm(),
    }
}
