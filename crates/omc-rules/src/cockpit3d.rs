//! Community Patch 4's 3D cockpit (CP4_EXE_ANALYSIS.md 6), ported from OpenMTM2 `src/game/cockpit3d.js`: which cockpit a
//! truck gets, the layout's range checks, the instruments' angles, the mirror's test and the smooth cockpit look.
//! `omc_assets::cockpit3d` reads the files and the renderer draws the result. Pure.
//!
//! A layout is the parsed `.CPT` (OpenPhotex `parse_cpt`) after the engine's checks, every key `None` where the file has
//! no valid line for it. Units are the game's: feet, degrees in the file, body axes x right, y up, z forward.

use openphotex::mtm::cpt::{Cpt, CptPart};

/// The default layout's file (cockpit.pod).
pub const DEFAULT_CPT: &str = "_DEFAULT_CP.CPT";
/// The eye with no EYE line, feet in the body frame (the retail cockpit's, 0x553cf0).
pub const DEFAULT_EYE: [f64; 3] = [0.0, 4.0, 1.0];
/// The field of view with no FOV line, degrees: the projection value 65536, retail's lens.
pub const DEFAULT_FOV: f64 = 106.26;
/// The shift light's threshold with no rpm.
pub const DEFAULT_SHIFT_RPM: f64 = 6500.0;
/// The instrument clusters that get the default cockpit unasked.
pub const CLUSTERS_3D: [&str; 2] = ["powerbig", "richford"];
/// The gear lamps' keys, by gear index (gear 1 Park to 6 third, less one).
pub const GEAR_KEYS: [&str; 6] = ["P", "R", "N", "1", "2", "3"];
/// Only the last bytes of a .TRK are scanned for its COCKPIT lines (`FUN_1401fc220`).
pub const TRK_COCKPIT_SCAN_BYTES: usize = 256;

fn within(v: f64, limit: f64) -> bool {
    v.is_finite() && v.abs() <= limit
}

/// JavaScript's `Number()` of a trimmed value.
fn number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).map(|v| v as f64).unwrap_or(f64::NAN);
    }
    match t {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ if t.chars().any(|c| c.is_ascii_alphabetic() && c != 'e' && c != 'E') => f64::NAN,
        _ => t.parse().unwrap_or(f64::NAN),
    }
}

/// A model name the engine takes: 1..31 characters, ends in .BIN, no path.
pub fn model_name(name: &str) -> bool {
    let n = name.chars().count();
    (1..=31).contains(&n) && name.to_uppercase().ends_with(".BIN") && !name.contains(['\\', '/'])
}

/// The custom cockpit a .TRK names (`COCKPIT` then `<name>.CPT` as its last two non-blank lines, in its last 256
/// bytes), or `None` (`trkCockpitName`).
pub fn trk_cockpit_name(bytes: Option<&[u8]>) -> Option<String> {
    let bytes = bytes?;
    let tail = &bytes[bytes.len().saturating_sub(TRK_COCKPIT_SCAN_BYTES)..];
    let text: String = tail.iter().map(|&b| b as char).collect();
    let text = match text.find('\x1a') {
        Some(i) => &text[..i],
        None => &text[..],
    };
    let lines: Vec<&str> = text.split("\r\n").flat_map(|l| l.split(['\r', '\n'])).collect();
    let name = openphotex::truck::mtm_trk::mtm_trk_cockpit(&lines)?;
    (name.to_uppercase().ends_with(".CPT") && name.chars().all(|c| (' '..='~').contains(&c))).then_some(name)
}

/// A moving part after its checks: its model (upper case), pivot, axis and its first `count` values.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub model: String,
    pub pivot: [f64; 3],
    pub axis: [f64; 3],
    pub values: Vec<f64>,
}

/// A lamp drawn as a quad: its centre and size, feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub center: [f64; 3],
    pub w: f64,
    pub h: f64,
}

/// A gear lamp: a model, or a quad.
#[derive(Debug, Clone, PartialEq)]
pub struct Lamp {
    pub model: Option<String>,
    pub quad: Option<Quad>,
}

/// The shift light: a lamp and its rpm.
#[derive(Debug, Clone, PartialEq)]
pub struct ShiftLight {
    pub model: Option<String>,
    pub quad: Option<Quad>,
    pub rpm: f64,
}

/// The rear-view mirror: its centre and normal (body frame), its size, feet, and its zoom (65536 for 0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mirror {
    pub center: [f64; 3],
    pub normal: [f64; 3],
    pub w: f64,
    pub h: f64,
    pub zoom: f64,
}

/// A checked layout (`checkLayout`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub cab: Option<String>,
    pub eye: Option<[f64; 3]>,
    pub fov: Option<f64>,
    pub speedo: Option<Part>,
    pub tach: Option<Part>,
    pub wheel: Option<Part>,
    pub shifter: Option<Part>,
    pub gear_lamps: [Option<Lamp>; 6],
    pub shift_light: Option<ShiftLight>,
    /// The textures its BACKLIT line has shine with the headlights; empty where nothing does, `None` with no such line.
    pub backlit: Option<Vec<String>>,
    pub mirror: Option<Mirror>,
}

fn check_part(part: Option<&CptPart>, count: usize) -> Option<Part> {
    let part = part?;
    if !model_name(&part.model) || part.values.len() < count {
        return None;
    }
    if !part.pivot.iter().all(|v| within(*v, 64.0)) || !part.axis.iter().all(|v| within(*v, 1e6)) {
        return None;
    }
    if part.axis.iter().map(|v| v * v).sum::<f64>() == 0.0 {
        return None;
    }
    let values = part.values[..count].to_vec();
    if !values.iter().all(|v| within(*v, 1e6)) {
        return None;
    }
    Some(Part { model: part.model.to_uppercase(), pivot: part.pivot, axis: part.axis, values })
}

/// A lamp line's values: a model, or a quad x, y, z, w, h (0 < w, h <= 64); then the numbers after it.
fn check_lamp(values: Option<&[String]>) -> Option<(Lamp, Vec<f64>)> {
    let values = values.filter(|v| !v.is_empty())?;
    if model_name(&values[0]) {
        return Some((Lamp { model: Some(values[0].to_uppercase()), quad: None }, values[1..].iter().map(|v| number(v)).collect()));
    }
    let n: Vec<f64> = values.iter().map(|v| number(v)).collect();
    if n.len() < 5 || !n[..3].iter().all(|v| within(*v, 64.0)) {
        return None;
    }
    if !(n[3] > 0.0 && n[3] <= 64.0 && n[4] > 0.0 && n[4] <= 64.0) {
        return None;
    }
    Some((Lamp { model: None, quad: Some(Quad { center: [n[0], n[1], n[2]], w: n[3], h: n[4] }) }, n[5..].to_vec()))
}

/// The textures a BACKLIT line has shine with the headlights (Community Patch 4 beta 0.55 hotfix 3, CP4_EXE_ANALYSIS.md 6
/// in OpenMTM2), upper case: up to 8 good names; an empty line is an empty list, and `None` is a file without a line that
/// counts. The last good line does.
fn check_backlit(cpt: &Cpt) -> Option<Vec<String>> {
    for e in cpt.entries.iter().rev().filter(|e| e.key == "BACKLIT") {
        let values: Vec<&str> = e.values.iter().map(|v| v.trim()).filter(|v| !v.is_empty()).collect();
        if values.is_empty() {
            return Some(Vec::new());
        }
        if values.len() > 16 {
            continue;
        }
        let good = |v: &&&str| (5..=31).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'/' | b':')) && v.to_ascii_uppercase().ends_with(".RAW");
        let names: Vec<String> = values.iter().filter(good).take(8).map(|v| v.to_ascii_uppercase()).collect();
        if !names.is_empty() {
            return Some(names);
        }
    }
    None
}

/// The speedometer's and tachometer's faces: lit with the headlights where no layout says which are.
const LIT_GAUGE_TEXTURES: [&str; 2] = ["CPD_SPEEDO", "CPD_TACH"];

/// Whether the texture `name` (a path or a file name, any case) shines with the headlights: one of `backlit` (a
/// layout's), matched up to the first dot, or a gauge's face without a list.
pub fn lit_gauge_texture(name: &str, backlit: Option<&[String]>) -> bool {
    let stem = |s: &str| s.rsplit(['\\', '/']).next().unwrap_or("").split('.').next().unwrap_or("").to_ascii_uppercase();
    let name = stem(name);
    !name.is_empty() && backlit.map_or_else(|| LIT_GAUGE_TEXTURES.contains(&name.as_str()), |list| list.iter().any(|l| stem(l) == name))
}

/// `checkLayout`: the engine's view of a parsed .CPT (`FUN_1401fada0`, range checks `FUN_140200570`/`FUN_140200630`),
/// each key kept only when its line passes. `None` for a file the engine refuses (no VERSION, or not 1).
pub fn check_layout(cpt: &Cpt) -> Option<Layout> {
    if cpt.version != Some(1.0) {
        return None;
    }
    let last = |key: &str| cpt.entries.iter().rev().find(|e| e.key == key).map(|e| e.values.as_slice());
    let mut out = Layout::default();
    if let Some(cab) = cpt.cab.as_deref().filter(|c| model_name(c)) {
        out.cab = Some(cab.to_uppercase());
    }
    if let Some(eye) = cpt.eye.filter(|e| e.iter().all(|v| within(*v, 32.0))) {
        out.eye = Some(eye);
    }
    let fov = last("FOV").and_then(|v| v.first()).map(|v| number(v)).unwrap_or(f64::NAN);
    if fov.is_finite() && (30.0..=150.0).contains(&fov.trunc()) {
        out.fov = Some(fov.trunc());
    }
    out.speedo = check_part(cpt.speedo.as_ref(), 2);
    out.tach = check_part(cpt.tach.as_ref(), 2);
    out.wheel = check_part(cpt.wheel.as_ref(), 1);
    out.shifter = check_part(cpt.shifter.as_ref(), 6);
    for (i, key) in GEAR_KEYS.iter().enumerate() {
        out.gear_lamps[i] = check_lamp(last(&format!("GEARLAMP_{key}"))).map(|(l, _)| l);
    }
    if let Some((light, rest)) = check_lamp(last("SHIFTLIGHT")) {
        let rpm = rest.first().copied().filter(|r| within(*r, 1e6)).unwrap_or(DEFAULT_SHIFT_RPM);
        out.shift_light = Some(ShiftLight { model: light.model, quad: light.quad, rpm });
    }
    out.backlit = check_backlit(cpt);
    if let Some(m) = cpt.mirror.as_ref().filter(|m| m.len() >= 8) {
        let ok = m[..3].iter().all(|v| within(*v, 64.0))
            && m[3..6].iter().all(|v| within(*v, 1e6))
            && m[3] * m[3] + m[4] * m[4] + m[5] * m[5] > 1e-12
            && m[6] > 0.0
            && m[6] <= 64.0
            && m[7] > 0.0
            && m[7] <= 64.0;
        let zoom = if m.len() > 8 && m[8].is_finite() { m[8].trunc() } else { 0.0 };
        if ok && (0.0..=262144.0).contains(&zoom) {
            out.mirror = Some(Mirror { center: [m[0], m[1], m[2]], normal: [m[3], m[4], m[5]], w: m[6], h: m[7], zoom: if zoom == 0.0 { 65536.0 } else { zoom } });
        }
    }
    Some(out)
}

/// `mergeLayout`: a custom layout over the default (`FUN_1401fb9b0`), each key the custom file has overriding. A custom
/// instrument or lamp whose model `has_model` does not find takes the default's whole one; a missing custom CAB the
/// default cab.
pub fn merge_layout(base: &Layout, custom: &Layout, has_model: &dyn Fn(&str) -> bool) -> Layout {
    let mut out = base.clone();
    let found = |model: Option<&str>| model.is_none_or(has_model);
    if let Some(cab) = custom.cab.as_deref().filter(|c| has_model(c)) {
        out.cab = Some(cab.to_string());
    }
    if custom.eye.is_some() {
        out.eye = custom.eye;
    }
    if custom.fov.is_some() {
        out.fov = custom.fov;
    }
    for (to, from) in [(&mut out.speedo, &custom.speedo), (&mut out.tach, &custom.tach), (&mut out.wheel, &custom.wheel), (&mut out.shifter, &custom.shifter)] {
        if let Some(p) = from.as_ref().filter(|p| found(Some(&p.model))) {
            *to = Some(p.clone());
        }
    }
    if let Some(l) = custom.shift_light.as_ref().filter(|l| found(l.model.as_deref())) {
        out.shift_light = Some(l.clone());
    }
    if custom.backlit.is_some() {
        out.backlit = custom.backlit.clone();
    }
    if custom.mirror.is_some() {
        out.mirror = custom.mirror;
    }
    for (i, lamp) in custom.gear_lamps.iter().enumerate() {
        if let Some(l) = lamp.as_ref().filter(|l| found(l.model.as_deref())) {
            out.gear_lamps[i] = Some(l.clone());
        }
    }
    out
}

/// Which cockpit a truck gets: the 3D one's layout, or `None` for the 2D one; and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub layout: Option<Layout>,
    pub reason: String,
}

/// `resolveCockpit` (CP4_EXE_ANALYSIS.md 6, "Which cockpit a truck gets"). `base` the checked default layout (`None`
/// when `_DEFAULT_CP.CPT` is missing or refused); `named` the .CPT the .TRK names and `custom` that file checked;
/// `cluster` the .TRK's Instrument Cluster; `has_model(name)` whether MODELS\<name> is there.
pub fn resolve_cockpit(base: Option<&Layout>, named: Option<&str>, custom: Option<&Layout>, cluster: Option<&str>, has_model: &dyn Fn(&str) -> bool) -> Resolved {
    let two_d = |reason: String| Resolved { layout: None, reason };
    let Some(base) = base.filter(|b| b.cab.as_deref().is_some_and(has_model)) else { return two_d("no default cockpit".into()) };
    if let Some(named) = named {
        return match custom {
            None => Resolved { layout: Some(base.clone()), reason: format!("{named} not found - default cockpit") },
            Some(c) => Resolved { layout: Some(merge_layout(base, c, has_model)), reason: named.to_string() },
        };
    }
    let c = cluster.unwrap_or("").trim().to_lowercase();
    if CLUSTERS_3D.contains(&c.as_str()) {
        return Resolved { layout: Some(base.clone()), reason: "default cockpit".into() };
    }
    two_d(format!("Instrument Cluster '{}' - 2D cockpit", cluster.unwrap_or("")))
}

/// Every model a layout names, once each, upper case (`layoutModels`).
pub fn layout_models(layout: Option<&Layout>) -> Vec<String> {
    let Some(l) = layout else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    let names = [l.cab.as_deref(), l.speedo.as_ref().map(|p| p.model.as_str()), l.tach.as_ref().map(|p| p.model.as_str()), l.wheel.as_ref().map(|p| p.model.as_str()), l.shifter.as_ref().map(|p| p.model.as_str()), l.shift_light.as_ref().and_then(|s| s.model.as_deref())]
        .into_iter()
        .chain(l.gear_lamps.iter().map(|g| g.as_ref().and_then(|g| g.model.as_deref())));
    for n in names.flatten() {
        let n = n.to_uppercase();
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

// The instruments (FUN_1401fd050, FUN_1401ff090, FUN_1401fca10).

/// The speedometer needle, degrees: a0 + k * |speed| in mph (speed in ft/s), fmod 360.
pub fn speedo_degrees(part: &Part, speed_ftps: f64) -> f64 {
    (part.values[0] + part.values[1] * (speed_ftps.abs() * 3600.0 / 5280.0)) % 360.0
}
/// The tachometer needle, degrees: a0 + k * rpm.
pub fn tach_degrees(part: &Part, rpm: f64) -> f64 {
    (part.values[0] + part.values[1] * rpm) % 360.0
}
/// The steering wheel, degrees: the steering angle (radians, right positive) in degrees times the ratio.
pub fn wheel_degrees(part: &Part, steer_rad: f64) -> f64 {
    (steer_rad * 57.2958 * part.values[0]) % 360.0
}
/// The gear index 0..5 (P, R, N, 1, 2, 3) for the simulation's gear (1 Park to 6 third, higher held at third).
pub fn gear_index(gear: i64) -> usize {
    (gear - 1).clamp(0, 5) as usize
}
/// The shifter lever, degrees: the layout's angle for the gear.
pub fn shifter_degrees(part: &Part, gear: i64) -> f64 {
    part.values[gear_index(gear)] % 360.0
}
/// Whether a gear lamp (index 0..5) is drawn: only the current gear's.
pub fn gear_lamp_lit(index: usize, gear: i64) -> bool {
    index == gear_index(gear)
}
/// Whether the shift light is lit: rpm above its threshold.
pub fn shift_light_lit(light: Option<&ShiftLight>, rpm: f64) -> bool {
    light.is_some_and(|l| rpm > l.rpm)
}

/// A part's turn in the scene (the scene mirrors z): the axis `(ax, ay, -az)`, normalised, and the angle in radians,
/// right-handed. A positive angle about +z (forward) is then clockwise as the driver sees it, as the shipped dials read
/// (CP4_EXE_ANALYSIS.md 6), and a positive one about +x moves a lever's top back toward the driver.
pub fn scene_turn(axis: [f64; 3], degrees: f64) -> ([f64; 3], f64) {
    let l = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if l == 0.0 {
        return ([0.0, 1.0, 0.0], 0.0);
    }
    ([axis[0] / l, axis[1] / l, -axis[2] / l], degrees.to_radians())
}

/// The camera projection value for a FOV in degrees (camera +0xb8): 106.26 gives 65536.
pub fn projection_value(fov_degrees: f64) -> f64 {
    ((fov_degrees / 2.0).to_radians().tan() * 49152.0 + 0.5).trunc()
}

/// Where the 3D cockpit's view centre sits, as a share of the screen's height from the top: CP4 moves the projection's
/// centre row to height * 208 / 480 while the cockpit pass is on (FUN_1401fd850), the lens's scale unchanged, so the
/// horizon is raised by 1/15 of the screen (CP4_EXE_ANALYSIS.md 6).
pub const COCKPIT_CENTRE_ROW: f64 = 208.0 / 480.0;

/// The projection's vertical shift for the centre row (three.js `projectionMatrix.elements[9]`): the clip-space y the
/// view's axis lands on, times -1.
pub fn centre_row_shift() -> f64 {
    -(1.0 - 2.0 * COCKPIT_CENTRE_ROW)
}

/// The 3D cockpit's vertical field of view (degrees) for a projection value: the FOV key is degrees across a 4:3
/// frame, so 65536 (the default 106.26) is 90 degrees top to bottom, kept on any screen shape.
pub fn vertical_fov_for(value: f64) -> f64 {
    2.0 * (value / 65536.0).atan().to_degrees()
}
/// The layout's vertical field of view, degrees.
pub fn layout_vertical_fov(layout: &Layout) -> f64 {
    vertical_fov_for(layout.fov.map(projection_value).unwrap_or(65536.0))
}
/// The mirror pass's vertical field of view for its zoom and viewport aspect (zoom / 65536 = tan of half the angle
/// across: INFERRED in OpenMTM2's notes).
pub fn mirror_vertical_fov(zoom: f64, aspect: f64) -> f64 {
    let z = if zoom == 0.0 { 65536.0 } else { zoom };
    2.0 * (z / 65536.0 / aspect.max(1e-6)).atan().to_degrees()
}

// The mirror (FUN_1401fe360).

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt();
    let l = if l == 0.0 { 1.0 } else { l };
    a.map(|v| v / l)
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The mirror's four corners, body frame feet: C +- w/2 u +- h/2 v.
pub fn mirror_corners(m: &Mirror) -> [[f64; 3]; 4] {
    let n = unit(m.normal);
    let across = n[0].hypot(n[2]);
    let u = if across > 1e-9 { [n[2] / across, 0.0, -n[0] / across] } else { [1.0, 0.0, 0.0] };
    let v = cross(n, u);
    let (hw, hh) = (m.w / 2.0, m.h / 2.0);
    [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]].map(|[a, b]| std::array::from_fn(|k| m.center[k] + a * hw * u[k] + b * hh * v[k]))
}

/// A view direction in the body frame for a yaw (right positive) and pitch (up positive), radians.
pub fn view_direction(yaw: f64, pitch: f64) -> [f64; 3] {
    [yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()]
}

/// How far from the view the mirror is still drawn, radians: 60 degrees as the engine writes it.
#[allow(clippy::approx_constant)]
const MIRROR_VIEW_RAD: f64 = 1.0472;

/// Whether the mirror is drawn from `eye` looking along `view` (body frame): the eye before it, and within 60 degrees
/// of it.
pub fn mirror_faces(m: Option<&Mirror>, eye: [f64; 3], view: [f64; 3]) -> bool {
    let Some(m) = m else { return false };
    if dot(sub(eye, m.center), unit(m.normal)) <= 0.0 {
        return false;
    }
    let toward = sub(m.center, eye);
    if dot(toward, toward).sqrt() < 1e-9 {
        return false;
    }
    dot(unit(view), unit(toward)) >= MIRROR_VIEW_RAD.cos()
}

// Where the cockpit's cameras stand (render/cockpit3d.js `placeCamera`, `drawMirror`), the game's frame.

fn mat_vec(m: &[f64; 9], v: [f64; 3]) -> [f64; 3] {
    [m[0] * v[0] + m[1] * v[1] + m[2] * v[2], m[3] * v[0] + m[4] * v[1] + m[5] * v[2], m[6] * v[0] + m[7] * v[1] + m[8] * v[2]]
}

/// A camera: where it is, the way it looks and its up, world feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pub position: [f64; 3],
    pub forward: [f64; 3],
    pub up: [f64; 3],
}

/// `placeCamera`: at the layout's eye on the body (`matrix` row-major body to world, at `pos`), turned with the body,
/// then the head's turn (`turn`, radians right, the View keys) and the smooth look's `yaw` (right) and `pitch` (up).
pub fn cockpit_camera(matrix: &[f64; 9], pos: [f64; 3], eye: [f64; 3], turn: f64, yaw: f64, pitch: f64) -> Eye {
    let e = mat_vec(matrix, eye);
    let y = turn + yaw;
    Eye {
        position: [pos[0] + e[0], pos[1] + e[1], pos[2] + e[2]],
        forward: mat_vec(matrix, view_direction(y, pitch)),
        up: mat_vec(matrix, [-y.sin() * pitch.sin(), pitch.cos(), -y.cos() * pitch.sin()]),
    }
}

/// A rear-view mirror's camera (`drawMirror`, and race.js's mirror of the 2D cockpit): at `position`, looking back
/// along the body (the body's turn and half a circle about its up).
pub fn mirror_camera(matrix: &[f64; 9], position: [f64; 3]) -> Eye {
    Eye { position, forward: mat_vec(matrix, [0.0, 0.0, -1.0]), up: mat_vec(matrix, [0.0, 1.0, 0.0]) }
}

/// The body-frame points `corners` on a world body (`matrix`, `pos`).
pub fn on_body(matrix: &[f64; 9], pos: [f64; 3], corners: &[[f64; 3]; 4]) -> [[f64; 3]; 4] {
    corners.map(|c| {
        let w = mat_vec(matrix, c);
        [pos[0] + w[0], pos[1] + w[1], pos[2] + w[2]]
    })
}

/// Where the mirror's corners fall on a `size` pixel screen seen by `eye` (vertical lens `fov_deg`, the projection's
/// centre moved by `shift`, three.js `projectionMatrix.elements[9]`): their bounding box `[x, y, w, h]`, clipped to the
/// screen; `None` when a corner is behind the eye or nothing is left (`drawMirror`).
pub fn mirror_screen_rect(corners: &[[f64; 3]; 4], eye: &Eye, fov_deg: f64, shift: f64, size: [f64; 2]) -> Option<[u32; 4]> {
    let f = unit(eye.forward);
    let r = unit(cross(eye.up, f));
    let u = cross(f, r);
    let t = (fov_deg.to_radians() / 2.0).tan();
    let aspect = size[0] / size[1].max(1.0);
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for c in corners {
        let d = sub(*c, eye.position);
        let z = dot(d, f);
        if z <= 0.0 {
            return None;
        }
        let nx = dot(d, r) / (z * t * aspect);
        let ny = dot(d, u) / (z * t) - shift;
        let (px, py) = ((nx + 1.0) / 2.0 * size[0], (1.0 - ny) / 2.0 * size[1]);
        (x0, x1, y0, y1) = (x0.min(px), x1.max(px), y0.min(py), y1.max(py));
    }
    let (x0, y0) = (x0.floor().max(0.0), y0.floor().max(0.0));
    let (x1, y1) = (x1.ceil().min(size[0]), y1.ceil().min(size[1]));
    let (w, h) = (x1 - x0, y1 - y0);
    (w >= 1.0 && h >= 1.0).then_some([x0 as u32, y0 as u32, w as u32, h as u32])
}

// Smooth cockpit look (FUN_1403e04c0).

/// Where the head looks for a stick (or the keys, at full) of `(x, y)`, each -1 to 1: yaw and pitch, radians.
pub fn cockpit_look_target((x, y): (f64, f64)) -> (f64, f64) {
    let axis = |v: f64| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
    (axis(x) * LOOK_YAW_MAX, axis(y) * LOOK_PITCH_MAX)
}

/// The look's limits, radians: yaw a quarter turn (16384 of 65536), so View Left and View Right look straight out of
/// the side windows, and pitch 6371 of 65536. Community Patch 4's smooth look turns the head 150 degrees (27306); the
/// port stops at 90, behind being Look Back's (user 2026-12-18; OpenMTM2 cockpit3d.js `LOOK_YAW_MAX`).
pub const LOOK_YAW_MAX: f64 = 16384.0 / 65536.0 * std::f64::consts::TAU;
pub const LOOK_PITCH_MAX: f64 = 6371.0 / 65536.0 * std::f64::consts::TAU;
/// How fast the head moves to the requested angle (540 degrees a second).
pub const LOOK_RECENTER_RATE: f64 = std::f64::consts::PI * 3.0;
/// The stick specifies an absolute head angle, not a rotation speed. Full throw is +-90 degrees yaw and
/// +-35 degrees pitch; releasing either axis brings that axis back to the centre. Use a bounded angular
/// speed to smooth both movement and return, independently of the frame rate.
pub fn step_cockpit_look(look: (f64, f64), stick: Option<(f64, f64)>, dt: f64) -> (f64, f64) {
    let t = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
    let target = cockpit_look_target(stick.unwrap_or((0.0, 0.0)));
    let delta = (target.0 - look.0, target.1 - look.1);
    let remaining = delta.0.abs().max(delta.1.abs());
    let step = LOOK_RECENTER_RATE * t;
    if remaining <= step {
        target
    } else {
        let k = step / remaining;
        (look.0 + delta.0 * k, look.1 + delta.1 * k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::mtm::cpt::parse_cpt_text;

    // tests/cockpit3d.test.mjs: the shipped default layout (cockpit.pod DATA\_DEFAULT_CP.CPT), as numbers only.
    fn default_text() -> String {
        let mut lines = vec![
            "VERSION = 1".to_string(),
            "CAB = _DEFAULT_CP.BIN".into(),
            "EYE = 0, 4, 1".into(),
            "SPEEDO = _DEFAULT_CPN1.BIN, -1.206169, 3.198295, 2.728, 0, 0, 1, 304.5, 2.65".into(),
            "TACH = _DEFAULT_CPN2.BIN, 0.830596, 3.284966, 2.728, 0, 0, 1, 153, 0.0261".into(),
            "WHEEL = _DEFAULT_CPW.BIN, 0, 2.937722, 1.85, 0, 0, 1, 7".into(),
            "SHIFTER = _DEFAULT_CPS.BIN, 1.252, 2.595936, 2.542021, 1, 0, 0, -5.42, 5.38, 17.74, 30.26, 42.62, 53.42".into(),
        ];
        lines.extend(GEAR_KEYS.iter().map(|g| format!("GEARLAMP_{g} = _DEFAULT_CPL{g}.BIN")));
        lines.push("SHIFTLIGHT = _DEFAULT_CPLS.BIN, 6500".into());
        lines.push("MIRROR = 1.023919, 4.46813, 2.75, 0, 0, -1, 1.152038, 0.351097, 65536".into());
        lines.join("\r\n")
    }
    fn base() -> Layout {
        check_layout(&parse_cpt_text(&default_text())).unwrap()
    }
    fn layout(text: &str) -> Option<Layout> {
        check_layout(&parse_cpt_text(text))
    }
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    }

    #[test]
    fn a_trk_names_its_cockpit_with_its_last_two_lines() {
        let n = |s: &str| trk_cockpit_name(Some(s.as_bytes()));
        assert_eq!(n("MTM2\r\nTruck\r\nCOCKPIT\r\nMINE_CP.CPT\r\n\r\n").as_deref(), Some("MINE_CP.CPT"));
        assert_eq!(n("MTM2\r\ncockpit\r\nmine.cpt").as_deref(), Some("mine.cpt"), "COCKPIT in any case");
        assert_eq!(n("MTM2\r\nCOCKPIT\r\nMINE.CPT\r\nWave File\r\nx.wav"), None, "not the last two lines");
        assert_eq!(n("COCKPIT\r\nA\\B.CPT"), None, "no path");
        assert_eq!(n("COCKPIT\r\n.CPT"), None, "5 to 31 characters");
        assert_eq!(n("COCKPIT\r\nMINE.CPT\r\n   \r\n").as_deref(), Some("MINE.CPT"));
        assert_eq!(n(&format!("COCKPIT\r\nMINE.CPT{}", " ".repeat(300))), None, "trailing blanks still fill the 256 bytes");
        assert_eq!(n(&format!("COCKPIT\r\n{}MINE.CPT", "\r\n".repeat(130))), None);
        assert_eq!(trk_cockpit_name(None), None);
    }

    #[test]
    fn the_layout_checks() {
        assert_eq!(layout("CAB = A.BIN"), None, "no VERSION line");
        assert_eq!(layout("VERSION = 2\nCAB = A.BIN"), None, "unsupported VERSION");
        let b = base();
        assert_eq!(b.cab.as_deref(), Some("_DEFAULT_CP.BIN"));
        assert_eq!(b.eye, Some([0.0, 4.0, 1.0]));
        assert_eq!(b.fov, None);
        assert_eq!(b.mirror.unwrap().zoom, 65536.0);
        assert_eq!(b.shift_light.as_ref().unwrap().rpm, 6500.0);
        let odd = layout("VERSION=1\nEYE = 0, 40, 1\nFOV = 90.9\nCAB = NOEXT\nMIRROR = 0,4,2, 0,0,-1, 1, 0.5, 0\nSHIFTLIGHT = A.BIN").unwrap();
        assert_eq!(odd.eye, None, "an EYE past 32 ft is the default's");
        assert_eq!(odd.fov, Some(90.0));
        assert_eq!(odd.cab, None, "a model name ends in .BIN");
        assert_eq!(odd.mirror.unwrap().zoom, 65536.0);
        assert_eq!(odd.shift_light.unwrap().rpm, DEFAULT_SHIFT_RPM);
        assert_eq!(layout("VERSION=1\nFOV = 160").unwrap().fov, None);
        assert_eq!(layout("VERSION=1\nMIRROR = 0,4,2, 0,0,0, 1, 0.5").unwrap().mirror, None, "a mirror needs a normal");
        assert_eq!(layout("VERSION=1\nMIRROR = 0,4,2, 0,0,-1, 1, 0.5, 300000").unwrap().mirror, None, "zoom at most 0x40000");
        let quad = layout("VERSION=1\nGEARLAMP_N = 1, 2.9, 2.4, 0.1, 0.05\nSHIFTLIGHT = 0.5, 3.5, 2.7, 0.1, 0.1, 7000").unwrap();
        assert_eq!(quad.gear_lamps[2], Some(Lamp { model: None, quad: Some(Quad { center: [1.0, 2.9, 2.4], w: 0.1, h: 0.05 }) }));
        assert_eq!(quad.shift_light.unwrap().rpm, 7000.0);
        assert_eq!(layout("VERSION=1\nGEARLAMP_N = 1, 2.9, 2.4, 0, 0.05").unwrap().gear_lamps[2], None, "0 < w");
    }

    // tests/cockpit3d.test.mjs, BACKLIT.
    #[test]
    fn the_textures_lit_with_the_headlights() {
        let lit = |lines: &str| layout(&format!("VERSION = 1\n{lines}")).unwrap().backlit;
        let list = |names: &[&str]| Some(names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        assert_eq!(base().backlit, None);
        assert_eq!(lit("BACKLIT = CPD_SPEEDO.RAW, cpd_tach.raw"), list(&["CPD_SPEEDO.RAW", "CPD_TACH.RAW"]));
        assert_eq!(lit("BACKLIT = A.PNG, OK.RAW, ART\\B.RAW, A B.RAW, .RAW"), list(&["OK.RAW"]));
        assert_eq!(lit("BACKLIT = A.PNG"), None, "no good name: as if it were not there");
        assert_eq!(lit("BACKLIT ="), list(&[]));
        let many = |n: usize| lit(&format!("BACKLIT = {}", (0..n).map(|i| format!("T{i}.RAW")).collect::<Vec<_>>().join(",")));
        assert_eq!(many(10).unwrap().len(), 8);
        assert_eq!(many(17), None);
        assert_eq!(lit("BACKLIT = A.RAW\nBACKLIT = B.RAW"), list(&["B.RAW"]));
        assert_eq!(lit("BACKLIT = A.RAW\nBACKLIT = B.PNG"), list(&["A.RAW"]), "the last good line");
        assert!(lit_gauge_texture("ART\\cpd_speedo.png", None));
        assert!(!lit_gauge_texture("CPD_ATLAS.RAW", None));
        assert!(lit_gauge_texture("CPD_ATLAS.PNG", Some(&["CPD_ATLAS.RAW".into()])), "matched to the first dot");
        assert!(!lit_gauge_texture("CPD_SPEEDO.RAW", Some(&["CPD_ATLAS.RAW".into()])));
        assert!(!lit_gauge_texture("CPD_SPEEDO.RAW", Some(&[])));
        // A custom layout's list replaces the default's; without one the default's stays.
        let b = Layout { backlit: list(&["CPD_TACH.RAW"]), ..base() };
        let over = |line: &str| merge_layout(&b, &layout(&format!("VERSION = 1\n{line}")).unwrap(), &|_| true).backlit;
        assert_eq!(over("BACKLIT = MINE.RAW"), list(&["MINE.RAW"]));
        assert_eq!(over("BACKLIT ="), list(&[]));
        assert_eq!(over("FOV = 90"), list(&["CPD_TACH.RAW"]));
    }

    #[test]
    fn which_cockpit_a_truck_gets() {
        let b = base();
        let all = |_: &str| true;
        assert!(resolve_cockpit(None, None, None, Some("powerbig"), &all).layout.is_none());
        assert!(resolve_cockpit(Some(&b), None, None, Some("powerbig"), &|n| n != "_DEFAULT_CP.BIN").layout.is_none(), "the default's CAB missing");
        let no_cab = Layout { cab: None, ..b.clone() };
        assert!(resolve_cockpit(Some(&no_cab), Some("X.CPT"), Some(&b), None, &all).layout.is_none());
        assert_eq!(resolve_cockpit(Some(&b), None, None, Some("POWERBIG"), &all), Resolved { layout: Some(b.clone()), reason: "default cockpit".into() });
        assert!(resolve_cockpit(Some(&b), None, None, Some("richford"), &all).layout.is_some());
        assert!(resolve_cockpit(Some(&b), None, None, Some("dodgeram"), &all).layout.is_none(), "another cluster keeps the 2D cockpit");
        let missing = resolve_cockpit(Some(&b), Some("MINE.CPT"), None, Some("dodgeram"), &all);
        assert_eq!(missing.layout.as_ref(), Some(&b), "named but missing: the default");
        let custom = layout("VERSION=1\nCAB = MINE.BIN\nEYE = 0, 5, 0.5\nWHEEL = MINE_W.BIN, 0, 3, 2, 0, 0, 1, 5\nTACH = GONE.BIN, 0, 3, 2, 0, 0, 1, 100, 0.03").unwrap();
        let found = resolve_cockpit(Some(&b), Some("MINE.CPT"), Some(&custom), None, &|n| n != "GONE.BIN").layout.unwrap();
        assert_eq!(found.cab.as_deref(), Some("MINE.BIN"));
        assert_eq!(found.eye, Some([0.0, 5.0, 0.5]));
        assert_eq!(found.wheel.as_ref().unwrap().model, "MINE_W.BIN");
        assert_eq!(found.tach, b.tach, "a missing instrument model takes the default's whole instrument");
        assert_eq!(found.speedo, b.speedo, "keys it does not have are the default's");
        assert_eq!(merge_layout(&b, &custom, &|n| n != "MINE.BIN").cab.as_deref(), Some("_DEFAULT_CP.BIN"), "a missing custom CAB is the default cab");
        assert_eq!(layout_models(Some(&b)).len(), 12);
    }

    #[test]
    fn the_instruments() {
        let b = base();
        let (sp, ta, wh, sh) = (b.speedo.as_ref().unwrap(), b.tach.as_ref().unwrap(), b.wheel.as_ref().unwrap(), b.shifter.as_ref().unwrap());
        close(speedo_degrees(sp, 0.0), 304.5);
        close(speedo_degrees(sp, 20.0 * 5280.0 / 3600.0), 357.5);
        close(speedo_degrees(sp, -20.0 * 5280.0 / 3600.0), 357.5);
        close(speedo_degrees(sp, 40.0 * 5280.0 / 3600.0), (304.5 + 106.0) % 360.0);
        close(tach_degrees(ta, 1000.0), 179.1);
        close(wheel_degrees(wh, 0.1), 0.1 * 57.2958 * 7.0);
        close(wheel_degrees(wh, -0.1), -0.1 * 57.2958 * 7.0);
        let angles: Vec<f64> = (1..=6).map(|g| shifter_degrees(sh, g)).collect();
        assert_eq!(angles, vec![-5.42, 5.38, 17.74, 30.26, 42.62, 53.42]);
        assert_eq!(gear_index(0), 0);
        assert_eq!(gear_index(9), 5, "a higher gear holds the third's place");
        assert!(gear_lamp_lit(3, 4));
        assert!(!gear_lamp_lit(2, 4));
        assert!(!shift_light_lit(b.shift_light.as_ref(), 6500.0), "above the rpm, not at it");
        assert!(shift_light_lit(b.shift_light.as_ref(), 6501.0));
    }

    // Rodrigues' rotation, right-handed.
    fn rotate(v: [f64; 3], (k, t): ([f64; 3], f64)) -> [f64; 3] {
        let (c, s, d) = (t.cos(), t.sin(), dot(k, v));
        let x = cross(k, v);
        std::array::from_fn(|i| v[i] * c + x[i] * s + k[i] * d * (1.0 - c))
    }

    #[test]
    fn a_parts_angle_in_the_scene() {
        let tip = rotate([0.0, 1.0, 0.0], scene_turn([0.0, 0.0, 1.0], 90.0));
        close(tip[0], 1.0);
        close(tip[1], 0.0);
        assert!(rotate([0.0, 1.0, 0.0], scene_turn([1.0, 0.0, 0.0], 30.0))[2] > 0.0);
        let wh = base().wheel.unwrap();
        assert!(rotate([0.0, 1.0, 0.0], scene_turn(wh.axis, wheel_degrees(&wh, 0.05)))[0] > 0.0);
    }

    #[test]
    fn the_lens() {
        assert_eq!(projection_value(106.26), 65536.0);
        close(vertical_fov_for(65536.0), 90.0);
        close(layout_vertical_fov(&base()), 90.0);
        close(layout_vertical_fov(&Layout { fov: Some(90.0), ..base() }), 2.0 * 0.75f64.atan().to_degrees());
        close(mirror_vertical_fov(65536.0, 2.0), 2.0 * 0.5f64.atan().to_degrees());
        assert_eq!(COCKPIT_CENTRE_ROW, 208.0 / 480.0);
    }

    #[test]
    fn the_mirror() {
        let m = base().mirror.unwrap();
        let corners = mirror_corners(&m);
        close(corners[0][0], m.center[0] + m.w / 2.0);
        close(corners[0][1], m.center[1] + m.h / 2.0);
        for k in corners {
            close(k[2], m.center[2]);
        }
        assert!(mirror_faces(Some(&m), [0.0, 4.0, 1.0], view_direction(0.0, 0.0)));
        assert!(!mirror_faces(Some(&m), [0.0, 4.0, 1.0], view_direction(std::f64::consts::PI, 0.0)), "looking back");
        assert!(!mirror_faces(Some(&m), [0.0, 4.0, 1.0], view_direction(-std::f64::consts::FRAC_PI_2, 0.0)), "looking left");
        assert!(!mirror_faces(Some(&m), [0.0, 4.0, 3.0], view_direction(0.0, 0.0)), "the eye behind the glass");
    }

    #[test]
    fn smooth_cockpit_look() {
        let l = step_cockpit_look((0.0, 0.0), Some((1.0, 0.0)), 0.1);
        close(l.0, LOOK_RECENTER_RATE * 0.1);
        let target = (LOOK_YAW_MAX * 0.5, LOOK_PITCH_MAX);
        let l = step_cockpit_look((0.0, 0.0), Some((0.5, 1.0)), 0.25);
        assert_eq!(l, target);
        assert_eq!(step_cockpit_look(l, Some((0.5, 1.0)), 0.25), target, "holding the stick does not accumulate rotation");
        let l = step_cockpit_look((2.6, 0.6), Some((1.0, 1.0)), 0.25);
        close(l.0, LOOK_YAW_MAX);
        close(l.1, LOOK_PITCH_MAX);
        assert!((LOOK_YAW_MAX.to_degrees() - 90.0).abs() < 0.01);
        assert!((LOOK_PITCH_MAX.to_degrees() - 35.0).abs() < 0.01);
        assert_eq!(step_cockpit_look((1.0, -0.5), Some((1.0, 1.0)), 0.0), (1.0, -0.5));
        let l = step_cockpit_look(target, Some((0.5, 0.0)), 0.25);
        assert_eq!(l, (target.0, 0.0), "one axis can return while the other is held");
    }

    #[test]
    fn releasing_the_cockpit_stick_recentres_the_view() {
        let original = (1.0, -0.5);
        let partial = step_cockpit_look(original, Some((0.0, 0.0)), 0.045);
        assert!(partial.0 > 0.0 && partial.0 < original.0);
        assert!(partial.1 < 0.0 && partial.1 > original.1);
        close(partial.1, -partial.0 * 0.5);
        assert_eq!(step_cockpit_look(original, None, 0.045), partial);
        assert_eq!(step_cockpit_look(original, Some((0.0, 0.0)), 0.25), (0.0, 0.0));
        assert_eq!(step_cockpit_look(original, None, 0.0), original);
        assert_eq!(step_cockpit_look((0.0, 0.0), None, 0.016), (0.0, 0.0));
        // The same angular return at different frame rates, with no overshoot.
        for hz in [30.0, 60.0, 144.0] {
            let mut look = (-LOOK_YAW_MAX, LOOK_PITCH_MAX);
            for _ in 0..(hz * 0.5) as usize {
                look = step_cockpit_look(look, Some((0.0, 0.0)), 1.0 / hz);
            }
            assert_eq!(look, (0.0, 0.0));
        }
    }

    #[test]
    fn the_cockpit_cameras() {
        const ID: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let e = cockpit_camera(&ID, [10.0, 0.0, 20.0], [0.0, 4.0, 1.0], 0.0, 0.0, 0.0);
        assert_eq!(e.position, [10.0, 4.0, 21.0]);
        assert_eq!(e.forward, [0.0, 0.0, 1.0]);
        let right = cockpit_camera(&ID, [0.0; 3], [0.0; 3], std::f64::consts::FRAC_PI_2, 0.0, 0.0);
        close(right.forward[0], 1.0);
        let up = cockpit_camera(&ID, [0.0; 3], [0.0; 3], 0.0, 0.0, 0.3);
        close(dot(up.forward, up.up), 0.0);
        assert!(up.forward[1] > 0.0 && up.up[2] < 0.0, "the head tipped up");
        let m = mirror_camera(&ID, [1.0, 2.0, 3.0]);
        assert_eq!((m.forward, m.up), ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]));
        // The default mirror ahead of and above the eye: a box in the upper middle of the screen.
        let mirror = base().mirror.unwrap();
        let corners = on_body(&ID, [0.0; 3], &mirror_corners(&mirror));
        let rect = mirror_screen_rect(&corners, &e_at(&ID), 90.0, centre_row_shift(), [1280.0, 720.0]).unwrap();
        assert!(rect[0] > 640 && rect[1] < 360 && rect[2] > 50 && rect[3] > 10, "{rect:?}");
        assert!(mirror_screen_rect(&corners, &Eye { forward: [0.0, 0.0, -1.0], ..e_at(&ID) }, 90.0, 0.0, [1280.0, 720.0]).is_none(), "behind the eye");
    }

    fn e_at(m: &[f64; 9]) -> Eye {
        cockpit_camera(m, [0.0; 3], DEFAULT_EYE, 0.0, 0.0, 0.0)
    }
}
