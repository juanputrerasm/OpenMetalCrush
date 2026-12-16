//! The player's VR preferences (OpenMTM2 `src/game/vr/settings.js`), kept under `vr` in `Settings`.
//! Pure.

use crate::vr::seat::clean_seat_offset;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The views the camera key cycles through in a headset (`VR_VIEWS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VrView {
    #[default]
    Cab,
    ChaseNear,
    ChaseFar,
}

/// Static description of a VR view, with the chase seat's offset in feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrViewSpec {
    pub id: VrView,
    pub key: &'static str,
    pub name: &'static str,
    pub back: f64,
    pub up: f64,
}

pub const VR_VIEWS: [VrViewSpec; 3] = [
    VrViewSpec { id: VrView::Cab, key: "cab", name: "Cab", back: 0.0, up: 0.0 },
    VrViewSpec { id: VrView::ChaseNear, key: "chaseNear", name: "Chase Near", back: 28.0, up: 8.0 },
    VrViewSpec { id: VrView::ChaseFar, key: "chaseFar", name: "Chase Far", back: 50.0, up: 14.0 },
];

impl VrView {
    pub fn as_str(self) -> &'static str {
        self.spec().key
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    pub fn spec(self) -> &'static VrViewSpec {
        VR_VIEWS.iter().find(|v| v.id == self).unwrap_or(&VR_VIEWS[0])
    }

    pub fn parse(s: &str) -> Option<VrView> {
        match s {
            "cab" => Some(VrView::Cab),
            "chaseNear" | "chase-near" => Some(VrView::ChaseNear),
            "chaseFar" | "chase-far" => Some(VrView::ChaseFar),
            _ => None,
        }
    }

    /// The view after `self` in the cycle (`nextVrView`).
    pub fn next(self) -> VrView {
        let i = VR_VIEWS.iter().position(|v| v.id == self).unwrap_or(0);
        VR_VIEWS[(i + 1) % VR_VIEWS.len()].id
    }

    /// The view before `self` in the cycle.
    pub fn prev(self) -> VrView {
        let i = VR_VIEWS.iter().position(|v| v.id == self).unwrap_or(0);
        VR_VIEWS[(i + VR_VIEWS.len() - 1) % VR_VIEWS.len()].id
    }
}

impl Serialize for VrView {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for VrView {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Option::<String>::deserialize(d).ok().flatten().and_then(|s| VrView::parse(&s)).unwrap_or_default())
    }
}

/// How far a headset draws (`VIEW_DISTANCES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewDistance {
    #[default]
    Full,
    Medium,
    Short,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewDistanceSpec {
    pub id: ViewDistance,
    pub key: &'static str,
    pub name: &'static str,
    pub feet: f64,
}

pub const VIEW_DISTANCES: [ViewDistanceSpec; 3] = [
    ViewDistanceSpec { id: ViewDistance::Full, key: "full", name: "Full", feet: f64::INFINITY },
    ViewDistanceSpec { id: ViewDistance::Medium, key: "medium", name: "Medium", feet: 4000.0 },
    ViewDistanceSpec { id: ViewDistance::Short, key: "short", name: "Short", feet: 2500.0 },
];

impl ViewDistance {
    pub fn as_str(self) -> &'static str {
        self.spec().key
    }

    pub fn name(self) -> &'static str {
        self.spec().name
    }

    pub fn spec(self) -> &'static ViewDistanceSpec {
        VIEW_DISTANCES.iter().find(|v| v.id == self).unwrap_or(&VIEW_DISTANCES[0])
    }

    pub fn parse(s: &str) -> Option<ViewDistance> {
        match s {
            "full" => Some(ViewDistance::Full),
            "medium" => Some(ViewDistance::Medium),
            "short" => Some(ViewDistance::Short),
            _ => None,
        }
    }

    pub fn step(self, dir: i32) -> ViewDistance {
        let i = VIEW_DISTANCES.iter().position(|v| v.id == self).unwrap_or(0) as i32;
        let n = VIEW_DISTANCES.len() as i32;
        VIEW_DISTANCES[((i + dir).rem_euclid(n)) as usize].id
    }
}

impl Serialize for ViewDistance {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ViewDistance {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Option::<String>::deserialize(d).ok().flatten().and_then(|s| ViewDistance::parse(&s)).unwrap_or_default())
    }
}

/// What the cab view shows around the driver (`CAB_STYLES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CabStyle {
    #[default]
    Model,
    Panels,
}

pub const CAB_STYLES: [(CabStyle, &str, &str); 2] = [
    (CabStyle::Model, "model", "Modelled"),
    (CabStyle::Panels, "panels", "Stock panels"),
];

impl CabStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            CabStyle::Model => "model",
            CabStyle::Panels => "panels",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CabStyle::Model => "Modelled",
            CabStyle::Panels => "Stock panels",
        }
    }

    pub fn parse(s: &str) -> Option<CabStyle> {
        match s {
            "model" => Some(CabStyle::Model),
            "panels" => Some(CabStyle::Panels),
            _ => None,
        }
    }

    pub fn toggle(self) -> CabStyle {
        match self {
            CabStyle::Model => CabStyle::Panels,
            CabStyle::Panels => CabStyle::Model,
        }
    }
}

impl Serialize for CabStyle {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for CabStyle {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Option::<String>::deserialize(d).ok().flatten().and_then(|s| CabStyle::parse(&s)).unwrap_or_default())
    }
}

/// How VR controllers steer (`steering`: `"stick"` or `"wheel"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VrSteering {
    #[default]
    Stick,
    Wheel,
}

impl VrSteering {
    pub fn as_str(self) -> &'static str {
        match self {
            VrSteering::Stick => "stick",
            VrSteering::Wheel => "wheel",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            VrSteering::Stick => "Thumbstick",
            VrSteering::Wheel => "Hands as a wheel",
        }
    }

    pub fn parse(s: &str) -> Option<VrSteering> {
        match s {
            "stick" => Some(VrSteering::Stick),
            "wheel" => Some(VrSteering::Wheel),
            _ => None,
        }
    }

    pub fn toggle(self) -> VrSteering {
        match self {
            VrSteering::Stick => VrSteering::Wheel,
            VrSteering::Wheel => VrSteering::Stick,
        }
    }
}

impl Serialize for VrSteering {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for VrSteering {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Option::<String>::deserialize(d).ok().flatten().and_then(|s| VrSteering::parse(&s)).unwrap_or_default())
    }
}

/// Sharpness choices offered in Options (Headset).
pub const RENDER_SCALE_CHOICES: [(&str, f64); 5] = [
    ("70%", 0.7),
    ("85%", 0.85),
    ("100%", 1.0),
    ("120%", 1.2),
    ("140%", 1.4),
];

/// Edge detail (foveation) choices offered in Options (Headset).
pub const FOVEATION_CHOICES: [(&str, f64); 4] = [
    ("Full", 0.0),
    ("High", 0.34),
    ("Medium", 0.67),
    ("Low", 1.0),
];

/// The player's headset preferences (`DEFAULT_VR`, `vrSettings`), serialised under `"vr"` in `Settings`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VrSettings {
    pub view: VrView,
    pub horizon_lock: bool,
    pub hud: bool,
    pub cab: bool,
    pub cab_style: CabStyle,
    pub steering: VrSteering,
    pub render_scale: f64,
    pub foveation: f64,
    pub view_distance: ViewDistance,
    pub seats: BTreeMap<String, [f64; 3]>,
}

impl Default for VrSettings {
    fn default() -> Self {
        VrSettings {
            view: VrView::Cab,
            horizon_lock: true,
            hud: true,
            cab: true,
            cab_style: CabStyle::Model,
            steering: VrSteering::Stick,
            render_scale: 1.0,
            foveation: 1.0,
            view_distance: ViewDistance::Full,
            seats: BTreeMap::new(),
        }
    }
}

fn clamp_num(v: Option<&Value>, lo: f64, hi: f64, fallback: f64) -> f64 {
    let n = match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    match n {
        Some(x) if x.is_finite() => x.clamp(lo, hi),
        _ => fallback,
    }
}

impl VrSettings {
    /// Stored preferences brought into shape (`vrSettings`); anything unusable takes the default.
    pub fn from_value(v: &Value) -> VrSettings {
        let mut out = VrSettings::default();
        let Some(obj) = v.as_object() else { return out };
        if let Some(s) = obj.get("view").and_then(Value::as_str).and_then(VrView::parse) {
            out.view = s;
        }
        if let Some(b) = obj.get("horizonLock").and_then(Value::as_bool) {
            out.horizon_lock = b;
        }
        if let Some(b) = obj.get("hud").and_then(Value::as_bool) {
            out.hud = b;
        }
        if let Some(b) = obj.get("cab").and_then(Value::as_bool) {
            out.cab = b;
        }
        if let Some(s) = obj.get("cabStyle").and_then(Value::as_str).and_then(CabStyle::parse) {
            out.cab_style = s;
        }
        if let Some(s) = obj.get("steering").and_then(Value::as_str).and_then(VrSteering::parse) {
            out.steering = s;
        }
        out.render_scale = clamp_num(obj.get("renderScale"), 0.5, 1.5, out.render_scale);
        out.foveation = clamp_num(obj.get("foveation"), 0.0, 1.0, out.foveation);
        if let Some(s) = obj.get("viewDistance").and_then(Value::as_str).and_then(ViewDistance::parse) {
            out.view_distance = s;
        }
        if let Some(seats) = obj.get("seats").and_then(Value::as_object) {
            for (file, raw) in seats {
                let offset = raw.as_array().map(|arr| {
                    let at = |i: usize| arr.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                    clean_seat_offset([at(0), at(1), at(2)])
                });
                if let Some(clean) = offset {
                    if clean.iter().any(|&v| v != 0.0) {
                        out.seats.insert(file.to_uppercase(), clean);
                    }
                }
            }
        }
        out
    }

    /// The player's seat offset for a truck, feet `[right, up, forward]` (`seatOffsetFor`).
    pub fn seat_offset_for(&self, truck_file: &str) -> [f64; 3] {
        self.seats.get(&truck_file.to_uppercase()).copied().map(clean_seat_offset).unwrap_or([0.0; 3])
    }

    /// Replaces a truck's seat offset (drops it when zero; `withSeatOffset`).
    pub fn set_seat_offset(&mut self, truck_file: &str, offset: [f64; 3]) {
        let clean = clean_seat_offset(offset);
        let key = truck_file.to_uppercase();
        if clean.iter().any(|&v| v != 0.0) {
            self.seats.insert(key, clean);
        } else {
            self.seats.remove(&key);
        }
    }

    /// Exports to JSON object matching OpenMTM2's shape.
    pub fn to_map(&self) -> Map<String, Value> {
        serde_json::to_value(self).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default()
    }
}

impl<'de> Deserialize<'de> for VrSettings {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d).unwrap_or(Value::Null);
        Ok(VrSettings::from_value(&v))
    }
}

/// How far the eye sees, feet, for a weather whose fog starts at `near` and ends at `far`, with
/// the headset's view distance `id` (`viewRange`).
pub fn view_range(id: ViewDistance, near: f64, far: f64) -> (f64, f64) {
    let limit = id.spec().feet;
    if !(far > 0.0) || limit >= far {
        return (near, far);
    }
    (near * limit / far, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_cleaning() {
        let d = VrSettings::default();
        assert_eq!(d.view, VrView::Cab);
        assert!(d.horizon_lock && d.hud && d.cab);
        assert_eq!(d.cab_style, CabStyle::Model);
        assert_eq!(d.steering, VrSteering::Stick);
        assert_eq!(d.render_scale, 1.0);
        assert_eq!(d.foveation, 1.0);
        assert_eq!(d.view_distance, ViewDistance::Full);

        let cleaned = VrSettings::from_value(&json!({
            "view": "chaseFar",
            "horizonLock": false,
            "hud": false,
            "cab": false,
            "cabStyle": "panels",
            "steering": "wheel",
            "renderScale": 99.0,
            "foveation": -2.0,
            "viewDistance": "short",
            "seats": { "bigfoot.trk": [10.0, -0.5, 1.0], "zero.trk": [0, 0, 0] }
        }));
        assert_eq!(cleaned.view, VrView::ChaseFar);
        assert!(!cleaned.horizon_lock && !cleaned.hud && !cleaned.cab);
        assert_eq!(cleaned.cab_style, CabStyle::Panels);
        assert_eq!(cleaned.steering, VrSteering::Wheel);
        assert_eq!(cleaned.render_scale, 1.5);
        assert_eq!(cleaned.foveation, 0.0);
        assert_eq!(cleaned.view_distance, ViewDistance::Short);
        assert_eq!(cleaned.seat_offset_for("BIGFOOT.TRK"), [3.0, -0.5, 1.0]);
        assert!(!cleaned.seats.contains_key("ZERO.TRK"));
    }

    #[test]
    fn view_cycle_and_range() {
        assert_eq!(VrView::Cab.next(), VrView::ChaseNear);
        assert_eq!(VrView::ChaseNear.next(), VrView::ChaseFar);
        assert_eq!(VrView::ChaseFar.next(), VrView::Cab);
        assert_eq!(view_range(ViewDistance::Full, 1000.0, 8000.0), (1000.0, 8000.0));
        assert_eq!(view_range(ViewDistance::Medium, 1000.0, 8000.0), (500.0, 4000.0));
        assert_eq!(view_range(ViewDistance::Short, 500.0, 1500.0), (500.0, 1500.0));
    }
}
