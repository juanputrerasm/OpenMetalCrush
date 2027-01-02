//! Vehicles of the other Terminal Reality games in the shape a truck is drawn in: CART Precision Racing's cars
//! (`VEHICLE\<name>.CAR`) and 4x4 Evolution 1 and 2's trucks (`TRUCK\<name>.TRK`). Ports OpenMTM2
//! `src/worker/foreign-truck-build.js` (`parseForeignTruckId`, `foreignTruckId`, `decodeCmdModel`, `tireSize`,
//! `takeAxle`, `evoTruckMaterials`, `withHelmet`, `cprWheelPlaces`, `buildForeignTruckRender`) and `cprAnchorsForSag`
//! of `src/shared/cpr-anchors.js` (its per-axle form).
//!
//! A vehicle of another game is named `<GAME>:<file>`; its files are looked up as its own game sees them
//! (`PodSet::scoped`). A CPR car is its `.CMD` body (the road-course wing package) with the driver's helmet and four
//! wheels; an Evolution truck its `.SMF` body and tires, its axle groups taken out and scaled to their track, its
//! stock parts fitted to its figures.
//!
//! An Evolution truck's lamps are the TRK's, drawn through MTM2's lamps (`evoLights`), with its lens groups' glow.
//! Its suspension is the one 4x42.exe makes from its TRK (`evoSuspension`, omc-rules `evo_suspension`).
//! PHASE 5: an Evolution truck's bump maps as normal maps; a CPR car has no lamps.

use crate::art::{load_art_texture, ArtOptions};
use crate::evo_models::{decode_smf_model_kept, load_evo_model_textures, load_evo_texture, stem_upper, SmfMeshInfo};
use crate::model::decode_model;
use crate::palette::PaletteResolver;
use crate::pod_set::PodSet;
use crate::render_data::{lamp_texture_key, Bounds, Model, ModelMesh, Texture, TruckLight, TruckPart, TruckRender, TruckSuspension};
use crate::truck::{BuiltTruck, TireSize, TruckSim};
use omc_rules::evo_suspension::{own_suspension, EvoSuspension, SuspensionTypes, AMT_SUSPENSION, EVO_BAR_AXLE_SPAN};
use openphotex::cpr::cmd::{cmd_face_triangles, cmd_wing_packages, parse_cpr_cmd, CMD_NORMAL_SCALE, CMD_POSITION_SCALE, CMD_UV_SCALE};
use openphotex::cpr::garage::cpr_default_setup;
use openphotex::evo::parts::{evo_fitted_groups, evo_group_drawn, parse_evo_parts};
use openphotex::evo::trk::EVO_WHEEL_KEYS;
use openphotex::pod::pod_path_title;
use openphotex::truck::common::Vec3;
use openphotex::truck::manifest::{parse_truck_manifest, TruckManifest};
use openphotex::truck::mtm_trk::MTM_WHEEL_KEYS;
use openphotex_sim::cpr::rules::CPR_CAR;
use openphotex_sim::evo::spec::{apply_evo_parts, evo_spec_from_trk};
use std::collections::{HashMap, HashSet};

/// How a lamp group is moved off the body (`EVO_LAMP_NUDGE`, game frame).
const EVO_LAMP_NUDGE: [(&str, [f64; 3]); 9] = [
    ("BC", [0.0, 0.0, -0.04]),
    ("BL", [-0.02, 0.0, -0.04]),
    ("BR", [0.02, 0.0, -0.04]),
    ("FL", [0.0, 0.0, 0.02]),
    ("FR", [0.0, 0.0, 0.02]),
    ("HL", [-0.02, 0.0, 0.04]),
    ("HR", [0.02, 0.0, 0.04]),
    ("RL", [-0.02, 0.0, -0.04]),
    ("RR", [0.02, 0.0, -0.04]),
];
const CPR_SUSPENSION_GROUPS: [&str; 4] = ["RFSUSP", "LFSUSP", "RRSUSP", "LRSUSP"];

/// `<GAME>:<file>` for a vehicle of another game (`foreignTruckId`).
pub fn foreign_truck_id(game: &str, file: &str) -> String {
    format!("{game}:{}", pod_path_title(file))
}

/// `(game, file)` of a `<GAME>:<file>` name (`parseForeignTruckId`).
pub fn parse_foreign_truck_id(id: &str) -> Option<(String, String)> {
    let (game, file) = id.split_once(':')?;
    let game = game.to_uppercase();
    (matches!(game.as_str(), "CPR" | "EVO1" | "EVO2") && !file.is_empty()).then(|| (game, pod_path_title(file)))
}

fn xyz(v: &Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

/// A CPR `.CMD` body as a model (`decodeCmdModel`): fixed point, x lateral, y up, z forward, z mirrored for the
/// scene; the speedway wing package left out.
pub fn decode_cmd_model(bytes: &[u8], name: &str) -> Option<Model> {
    let cmd = parse_cpr_cmd(bytes, name).ok()?;
    let texture_name = cmd.texture_name.to_uppercase();
    let speedway: HashSet<String> =
        cmd_wing_packages(cmd.parts.iter().map(|p| p.name.as_str())).map(|w| w.speedway.into_iter().collect()).unwrap_or_default();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut meshes = Vec::new();
    for part in &cmd.parts {
        if speedway.contains(&part.name) {
            continue;
        }
        let at = |i: usize| -> Vec3 {
            let g = |k: usize| part.vertices.get(i * 3 + k).copied().unwrap_or(f64::NAN);
            Vec3 {
                x: (g(0) + part.center.x) * CMD_POSITION_SCALE,
                y: (g(1) + part.center.y) * CMD_POSITION_SCALE,
                z: (g(2) + part.center.z + cmd.low_detail_center_z) * CMD_POSITION_SCALE,
            }
        };
        let mut mesh = ModelMesh {
            group_name: part.name.clone(),
            texture_name: texture_name.clone(),
            color: if texture_name.is_empty() { Some(0x9b9b9b) } else { None },
            double_sided: true,
            ..Default::default()
        };
        for face in &part.faces {
            let points: Vec<Vec3> = face.corners.iter().map(|c| at(c.vertex_index)).collect();
            for tri in cmd_face_triangles(&points) {
                for k in tri {
                    let (corner, p) = (&face.corners[k], points[k]);
                    let n = corner.vertex_index * 3;
                    let g = |k: usize| part.normals.get(n + k).copied().unwrap_or(f64::NAN) * CMD_NORMAL_SCALE;
                    let (nx, ny, nz) = (g(0), g(1), g(2));
                    let l = (nx * nx + ny * ny + nz * nz).sqrt();
                    let l = if l == 0.0 || l.is_nan() { 1.0 } else { l };
                    mesh.positions.extend([p.x as f32, p.y as f32, -p.z as f32]);
                    mesh.normals.extend([(nx / l) as f32, (ny / l) as f32, (-nz / l) as f32]);
                    mesh.uvs.extend([(corner.u / CMD_UV_SCALE) as f32, (corner.v / CMD_UV_SCALE) as f32]);
                    for (a, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                        if v < lo[a] {
                            lo[a] = v;
                        }
                        if v > hi[a] {
                            hi[a] = v;
                        }
                    }
                }
            }
        }
        if !mesh.positions.is_empty() {
            meshes.push(mesh);
        }
    }
    let bounds = (!meshes.is_empty()).then_some(Bounds { min: lo, max: hi });
    Some(Model {
        name: name.into(),
        meshes,
        texture_names: if texture_name.is_empty() { Vec::new() } else { vec![texture_name] },
        bounds,
        ..Default::default()
    })
}

/// A tire model's size in feet: half its height, its width across (`tireSize`).
pub fn tire_size(model: Option<&Model>) -> Option<TireSize> {
    let b = model?.bounds?;
    let radius_ft = (b.max[1] - b.min[1]).max(b.max[2] - b.min[2]) / 2.0;
    let width_ft = b.max[0] - b.min[0];
    (radius_ft > 0.0 && width_ft > 0.0).then_some(TireSize { radius_ft, width_ft })
}

/// The body's group matching `pattern` (AXLEF, AXLER) taken out as a model of its own, recentred and scaled to
/// `span` feet across (`takeAxle`).
fn take_axle(body: &mut Model, info: &mut Vec<SmfMeshInfo>, is_axle: impl Fn(&str) -> bool, span: f64, name: &str) -> Option<Model> {
    if !body.meshes.iter().any(|m| is_axle(&m.group_name)) || !(span > 0.0) {
        return None;
    }
    let mut taken = Vec::new();
    let (mut keep, mut keep_info) = (Vec::new(), Vec::new());
    for (m, i) in std::mem::take(&mut body.meshes).into_iter().zip(std::mem::take(info)) {
        if is_axle(&m.group_name) {
            taken.push(m);
        } else {
            keep.push(m);
            keep_info.push(i);
        }
    }
    body.meshes = keep;
    *info = keep_info;
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for m in &taken {
        for (i, &v) in m.positions.iter().enumerate() {
            let (a, v) = (i % 3, v as f64);
            lo[a] = lo[a].min(v);
            hi[a] = hi[a].max(v);
        }
    }
    let centre: [f64; 3] = std::array::from_fn(|a| (lo[a] + hi[a]) / 2.0);
    let w = hi[0] - lo[0];
    let scale = span / if w == 0.0 { 1.0 } else { w };
    for m in &mut taken {
        for (i, v) in m.positions.iter_mut().enumerate() {
            *v = ((*v as f64 - centre[i % 3]) * scale) as f32;
        }
    }
    let half: [f64; 3] = std::array::from_fn(|a| (hi[a] - lo[a]) / 2.0 * scale);
    let mut texture_names: Vec<String> = Vec::new();
    for m in &taken {
        if !m.texture_name.is_empty() && !texture_names.contains(&m.texture_name) {
            texture_names.push(m.texture_name.clone());
        }
    }
    Some(Model { name: name.into(), meshes: taken, texture_names, bounds: Some(Bounds { min: half.map(|v| -v), max: half }), ..Default::default() })
}

fn evo_truck(view: &PodSet, file: &str, game: &str) -> Option<BuiltTruck> {
    let bytes = view.read(&format!("TRUCK\\{file}")).ok().flatten()?;
    let Ok(TruckManifest::Evo(manifest)) = parse_truck_manifest(&bytes, Some(file)) else { return None };
    let smf_kept = |stem: &str, keep: &dyn Fn(&str) -> bool| -> Option<(Model, Vec<SmfMeshInfo>)> {
        if stem.is_empty() {
            return None;
        }
        let data = view.read(&format!("MODELS\\{stem}.SMF")).ok().flatten()?;
        decode_smf_model_kept(&data, &format!("{stem}.SMF"), keep)
    };
    let smf = |stem: &str| smf_kept(stem, &|_| true);
    let base_spec = evo_spec_from_trk(&manifest);
    // The body holds every part it could be sold with, a group each: only the game's own groups are drawn and those of
    // the parts its TRK fits, which 4x4 Evolution 2's PARTS.POD names (foreign-truck-build.js; `0x5d43f0`, `0x5ea8e0`).
    let mut part_groups = Vec::new();
    let (spec, lift_ft, tire_model_base) = if manifest.stock_parts.is_empty() {
        (base_spec, 0.0, None)
    } else {
        let parts = view.read("PARTS\\PARTS.TXT").ok().flatten().map(|b| parse_evo_parts(&b)).unwrap_or_default();
        part_groups = evo_fitted_groups(&manifest.stock_parts, &parts);
        let r = apply_evo_parts(&base_spec, &manifest.stock_parts, &parts);
        (r.spec, r.lift_ft, r.tire_model_base)
    };
    let tire_base = tire_model_base.unwrap_or_else(|| stem_upper(manifest.tire_model_base_name.as_deref().unwrap_or("")));
    // 4x42.exe's tire names (`0x5ef9ac`, docs/OPENMTM2_BUGS.md): `<base>16l.smf` and its 12 and 08 levels; without
    // it, one model per side for every level, `<base>l.smf` (an add-on's own tire: fordWRC.pod's XLS12L.SMF), and
    // without that `<base>l.bin`.
    let tire = |side: &str| -> Option<Model> {
        if tire_base.is_empty() {
            return None;
        }
        let some = |m: Model| (!m.meshes.is_empty()).then_some(m);
        ["16", "12", "08"]
            .iter()
            .find_map(|d| smf(&format!("{tire_base}{d}{side}")).and_then(|(m, _)| some(m)))
            .or_else(|| smf(&format!("{tire_base}{side}")).and_then(|(m, _)| some(m)))
            .or_else(|| {
                let title = format!("{tire_base}{side}.BIN");
                let data = view.read(&format!("MODELS\\{title}")).ok().flatten()?;
                decode_model(&data, &title, 1.0).and_then(some)
            })
    };
    let (mut body, mut body_info) = smf_kept(&stem_upper(manifest.truck_model_base_name.as_deref().unwrap_or("")), &|g| evo_group_drawn(g, &part_groups))?;
    if body.meshes.is_empty() {
        return None;
    }
    let (mut tire_left, mut tire_right) = (tire("L"), tire("R"));
    let anchors: Vec<Option<[f64; 3]>> = EVO_WHEEL_KEYS
        .iter()
        .map(|k| manifest.wheel_anchors.get(k).map(xyz))
        .map(|a| a.map(|a| if lift_ft != 0.0 && !lift_ft.is_nan() { [a[0], a[1] - lift_ft, a[2]] } else { a }))
        .collect();
    let tire_ft = tire_size(tire_left.as_ref().or(tire_right.as_ref()));
    let bar = stem_upper(manifest.bar_texture_name.as_deref().unwrap_or(""));
    let bars = file == "AMT.TRK" || (!bar.is_empty() && bar != "NULL");
    let (mut axle_front, mut axle_rear) = (None, None);
    if anchors.iter().all(Option::is_some) {
        let a: Vec<[f64; 3]> = anchors.iter().flatten().copied().collect();
        let span = |r: [f64; 3], l: [f64; 3]| (r[0] - l[0]) * if bars { EVO_BAR_AXLE_SPAN } else { 1.0 };
        let is = |g: &str, x: &str| {
            let g = g.to_uppercase();
            g == x || g == format!("{x}L")
        };
        let body_name = body.name.clone();
        axle_front = take_axle(&mut body, &mut body_info, |g| is(g, "AXLEF"), span(a[0], a[1]), &format!("{body_name}#AXLEF"));
        axle_rear = take_axle(&mut body, &mut body_info, |g| is(g, "AXLER"), span(a[2], a[3]), &format!("{body_name}#AXLER"));
    }
    let mut missing = HashSet::new();
    let mut textures = {
        let models = [Some(&mut body), tire_left.as_mut(), tire_right.as_mut(), axle_front.as_mut(), axle_rear.as_mut()];
        load_evo_model_textures(view, models.into_iter().flatten(), &mut missing)
    };
    // 4x42.exe's materials (`evoTruckMaterials`): drawn from the front only, a transparent group blended by its art's
    // alpha, a lamp group moved off the body.
    for m in [Some(&mut body), tire_left.as_mut(), tire_right.as_mut(), axle_front.as_mut(), axle_rear.as_mut()].into_iter().flatten() {
        for mesh in &mut m.meshes {
            mesh.double_sided = false;
        }
    }
    for (mesh, info) in body.meshes.iter_mut().zip(&body_info) {
        if info.transparent && textures.get(&mesh.texture_name).is_some_and(|t| t.has_alpha) {
            mesh.blended = true;
            mesh.cutout = false;
        }
        let g = mesh.group_name.to_uppercase();
        if let Some((_, [dx, dy, dz])) = g.strip_prefix("LIGHT").and_then(|l| EVO_LAMP_NUDGE.iter().find(|(k, _)| *k == l)) {
            for p in mesh.positions.as_chunks_mut::<3>().0 {
                p[0] = (p[0] as f64 + dx) as f32;
                p[1] = (p[1] as f64 + dy) as f32;
                p[2] = (p[2] as f64 - dz) as f32;
            }
        }
    }
    let (lights, light_textures) = evo_lights(view, &manifest);
    let suspension = evo_suspension(view, &manifest, file, &body, &anchors, tire_ft, &mut textures);
    let mut parts = vec![TruckPart { role: "body".into(), model: body }];
    for (role, m) in [("tireLeft", tire_left), ("tireRight", tire_right), ("axleFront", axle_front), ("axleRear", axle_rear)] {
        if let Some(model) = m {
            parts.push(TruckPart { role: role.into(), model });
        }
    }
    let textures: Vec<Texture> = textures.into_iter().map(|(k, mut t)| {
        t.name = k;
        t
    }).chain(light_textures).collect();
    // What it names and no archive has (`TruckRender::missing`): an add-on that uses the stock tires of a game whose
    // archives are not mounted has none, and rolls on MTM2's tires (sim-worker.js `S.TRUCK.tireRadiusFt`).
    let mut missing: Vec<String> = missing.into_iter().collect();
    if !tire_base.is_empty() && !parts.iter().any(|p| p.role.starts_with("tire")) {
        missing.push(format!("MODELS\\{tire_base}16L.SMF"));
    }
    missing.sort();
    let aspiration = match manifest.specs.get("eng.aspiration") {
        Some(openphotex::evo::trk::EvoTrkSpec::Number(n)) => *n,
        _ => 0.0,
    };
    let evo_engine = omc_rules::evo_engine::Engine {
        redline: spec.redline,
        torque_table: spec.torque_table.clone(),
        induction: omc_rules::evo_engine::induction_of(aspiration, &manifest.stock_parts),
    };
    Some(BuiltTruck {
        sim: TruckSim { anchors: anchors.clone(), scrape_points: manifest.scrape_points.iter().map(xyz).collect(), tire: tire_ft, evo_spec: Some(spec), rest_hubs: None, game: Some(game.into()), parts: Vec::new() },
        render: TruckRender {
            file: String::new(),
            name: manifest.truck_name.clone(),
            game: Some(game.into()),
            parts,
            anchors,
            tire_lift: None,
            missing,
            suspension,
            lights,
            driver_head: Some(evo_driver_head(&manifest)),
            engine_sounds: crate::sounds::evo2_engine_sounds(view, match manifest.specs.get("eng.type") {
                Some(openphotex::evo::trk::EvoTrkSpec::Number(n)) => *n as i32,
                _ => 0,
            }),
            evo_engine: Some(evo_engine),
            ..Default::default()
        },
        textures,
    })
}

/// An Evolution truck's visible suspension (`evoSuspension`), its art added to `textures`: the bars and shocks of one with
/// an axle-bar texture (AMT.TRK's are the game's own, whatever its manifest says: 0x5ed4b0), else the suspension the game
/// makes from its types, which needs the shock texture.
fn evo_suspension(view: &PodSet, manifest: &openphotex::evo::trk::EvoTrk, file: &str, body: &Model, anchors: &[Option<[f64; 3]>], tire: Option<TireSize>, textures: &mut HashMap<String, Texture>) -> Option<TruckSuspension> {
    use openphotex::evo::trk::EvoTrkSpec;
    let anchors: [[f64; 3]; 4] = anchors.iter().copied().collect::<Option<Vec<_>>>()?.try_into().ok()?;
    let width = tire?.width_ft;
    let named = |name: &Option<String>| name.as_deref().filter(|n| !matches!(stem_upper(n).as_str(), "" | "NULL")).map(|n| pod_path_title(n).to_uppercase());
    let mut load = |title: &str| {
        if !textures.contains_key(title) {
            if let Some(t) = load_evo_texture(view, title) {
                textures.insert(title.into(), t);
            }
        }
        textures.contains_key(title)
    };
    let bars = if file == "AMT.TRK" {
        Some((Some(AMT_SUSPENSION.0.to_string()), AMT_SUSPENSION.1.to_string(), AMT_SUSPENSION.2))
    } else {
        named(&manifest.bar_texture_name).map(|bar| (named(&manifest.shock_texture_name), bar, manifest.axlebar_offset.as_ref().map(xyz).unwrap_or_default()))
    };
    if let Some((shock, bar, axlebar)) = bars {
        let shock = shock.unwrap_or_default();
        load(&bar);
        load(&shock);
        // The low-detail body's height (0x5ff4d0); the body as drawn, without its axles, stands in for it.
        let ys = || body.meshes.iter().flat_map(|m| m.positions.iter().skip(1).step_by(3).map(|&y| y as f64));
        let tall = ys().fold(f64::NEG_INFINITY, f64::max) - ys().fold(f64::INFINITY, f64::min) > 7.5;
        let evo = EvoSuspension::Bars { inner: anchors[0][0] - width / 2.0 - 0.5, axlebar, tall };
        return Some(TruckSuspension { shock_texture_name: shock, bar_texture_name: bar, evo: Some(evo), ..Default::default() });
    }
    let shock = named(&manifest.shock_texture_name).filter(|t| load(t))?;
    let number = |key: &str| match manifest.specs.get(key) {
        Some(EvoTrkSpec::Number(n)) if n.is_finite() => Some(*n),
        _ => None,
    };
    let d = SuspensionTypes::default();
    let types = SuspensionTypes {
        axle: [number("frontSuspType").unwrap_or(d.axle[0]), number("rearSuspType").unwrap_or(d.axle[1])],
        spring: [number("frontSuspSpringType").unwrap_or(d.spring[0]), number("rearSuspSpringType").unwrap_or(d.spring[1])],
    };
    // A "Race" class truck has a floor under its body too (0x601220), from its width and length (its body's without them).
    let race = matches!(manifest.specs.get("truckClass"), Some(EvoTrkSpec::Text(t)) if t.to_uppercase().contains("RACE")).then(|| {
        let own = |a: usize| body.bounds.as_ref().map_or(0.0, |b| b.max[a] - b.min[a]);
        [("truckWidth", 0), ("truckLength", 2)].map(|(key, a)| number(key).filter(|&n| n != 0.0).unwrap_or_else(|| own(a)))
    });
    Some(TruckSuspension { shock_texture_name: shock, evo: Some(own_suspension(types, &anchors, width, race)), ..Default::default() })
}

/// An Evolution vehicle's driver's head: its TRK's `driverHead.initBPos` (TRK version 4 and later, the Blazer's
/// (-1.25, 3.3, -0.05)), the same body frame as its wheel anchors; else 3 ft over the origin
/// (`omc_rules::cameras::EVO_DEFAULT_HEAD`).
fn evo_driver_head(manifest: &openphotex::evo::trk::EvoTrk) -> [f64; 3] {
    use openphotex::evo::trk::EvoTrkSpec;
    match manifest.specs.get("driverHead.initBPos") {
        Some(EvoTrkSpec::Numbers(n)) if n.len() == 3 && n.iter().all(|v| v.is_finite()) => [n[0], n[1], n[2]],
        _ => omc_rules::cameras::EVO_DEFAULT_HEAD,
    }
}

/// The body with the driver's helmet in it at `at` (`withHelmet`).
pub fn with_helmet(body: Model, helmet: Option<Model>, at: Option<[f64; 3]>) -> Model {
    let (Some(helmet), Some(at)) = (helmet, at) else { return body };
    if helmet.meshes.is_empty() {
        return body;
    }
    let offset = [at[0], at[1], -at[2]];
    let mut out = body;
    let bounds = match (out.bounds, helmet.bounds) {
        (Some(b), Some(h)) => Some(Bounds {
            min: std::array::from_fn(|a| b.min[a].min(h.min[a] + at[a])),
            max: std::array::from_fn(|a| b.max[a].max(h.max[a] + at[a])),
        }),
        (b, _) => b,
    };
    for n in &helmet.texture_names {
        if !out.texture_names.contains(n) {
            out.texture_names.push(n.clone());
        }
    }
    for mut mesh in helmet.meshes {
        mesh.group_name = "HELMET".into();
        for (i, v) in mesh.positions.iter_mut().enumerate() {
            *v = (*v as f64 + offset[i % 3]) as f32;
        }
        out.meshes.push(mesh);
    }
    out.bounds = bounds;
    out
}

/// The TRK's lights in the shape MTM2's lamps take (foreign-truck-build.js `evoLights`), with their lens bitmaps' and
/// cones' textures under their lamp keys (`lamp_texture_key`). A name of `NULL` is none.
fn evo_lights(view: &PodSet, manifest: &openphotex::evo::trk::EvoTrk) -> (Vec<TruckLight>, Vec<Texture>) {
    let named = |name: Option<&String>| {
        let title = name.map(|n| pod_path_title(n).to_uppercase()).unwrap_or_default();
        if title == "NULL" || title.starts_with("NULL.") { String::new() } else { title }
    };
    let lights: Vec<TruckLight> = manifest
        .lights
        .iter()
        .map(|l| TruckLight {
            kind: l.light_type.unwrap_or(0.0) as i32,
            pos: l.pos.as_ref().map(|p| [p.x, p.y, p.z]).unwrap_or([0.0; 3]),
            radius: l.bitmap_radius.unwrap_or(0.0),
            heading: l.heading.unwrap_or(0.0),
            pitch: l.pitch.unwrap_or(0.0),
            spin: l.spin_speed.unwrap_or(0.0),
            cone_length: l.cone_length.unwrap_or(0.0),
            cone_base: l.cone_base_radius.unwrap_or(0.0),
            cone_rim: l.cone_rim_radius.unwrap_or(0.0),
            ms_on: l.ms_on.unwrap_or(0.0),
            ms_off: l.ms_off.unwrap_or(0.0),
            source: named(l.source_bitmap.as_ref()),
            cone_texture: named(l.cone_texture.as_ref()),
            ..Default::default()
        })
        .collect();
    let mut names: Vec<String> = Vec::new();
    for l in &lights {
        for n in [l.source.clone(), if l.cone_length > 0.0 { l.cone_texture.clone() } else { String::new() }] {
            if !n.is_empty() && !names.contains(&n) {
                names.push(n);
            }
        }
    }
    let textures = names
        .iter()
        .filter_map(|n| {
            crate::evo_models::load_evo_texture(view, n).map(|mut t| {
                t.name = lamp_texture_key(n);
                t
            })
        })
        .collect();
    (lights, textures)
}


/// Where a CPR car's wheels go and the one tire the simulation rolls on (`cprWheelPlaces`): `(anchors, rest_hubs,
/// tire, tire_lift)`. `parts` are tireFR, tireFL, tireRR, tireRL, then the fallback left and right.
fn cpr_wheel_places(
    body: &Model,
    corners: [Option<&Model>; 4],
    fallback: Option<&Model>,
    manifest_anchors: Vec<Option<[f64; 3]>>,
) -> (Vec<Option<[f64; 3]>>, Option<Vec<[f64; 3]>>, Option<TireSize>, Option<Vec<f64>>) {
    let sizes: Vec<Option<TireSize>> = corners.iter().map(|m| tire_size(*m)).collect();
    let tire = sizes[2].or(sizes[3]).or(sizes[0]).or(sizes[1]).or_else(|| tire_size(fallback));
    let arms: Vec<Option<([f64; 3], [f64; 3])>> = CPR_SUSPENSION_GROUPS
        .iter()
        .map(|name| {
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for mesh in body.meshes.iter().filter(|m| m.group_name == *name) {
                for (i, &v) in mesh.positions.iter().enumerate() {
                    lo[i % 3] = lo[i % 3].min(v as f64);
                    hi[i % 3] = hi[i % 3].max(v as f64);
                }
            }
            (lo[0] <= hi[0]).then_some((lo, hi))
        })
        .collect();
    let Some(tire) = tire.filter(|_| arms.iter().all(Option::is_some)) else { return (manifest_anchors, None, tire, None) };
    let setup = cpr_default_setup();
    let weight = CPR_CAR.dry_weight_lb + setup.fuel_amount * CPR_CAR.fuel_lb_per_gallon;
    let sag = |axle: usize| {
        let k = if axle == 0 { 0 } else { 2 };
        (weight * if axle == 0 { 0.45 } else { 0.55 } / 2.0) / (setup.spring_rate[k] * setup.installation_ratio[k])
    };
    let rest_hubs: Vec<[f64; 3]> = arms
        .iter()
        .enumerate()
        .map(|(i, arm)| {
            let (lo, hi) = arm.unwrap();
            let (axle, right) = (if i < 2 { 0 } else { 1 }, i % 2 == 0);
            let half = sizes[i].unwrap_or(tire).width_ft / 2.0;
            let x = if right { hi[0] + half } else { lo[0] - half };
            let z = -(lo[2] + hi[2]) / 2.0;
            [x, tire.radius_ft - setup.static_ride_height[axle], z]
        })
        .collect();
    // `cprAnchorsForSag` with one sag an axle.
    let anchors = rest_hubs.iter().enumerate().map(|(i, h)| Some([h[0], h[1] - sag(if i < 2 { 0 } else { 1 }), h[2]])).collect();
    let tire_lift = sizes.iter().map(|own| own.map_or(0.0, |o| o.radius_ft - tire.radius_ft)).collect();
    (anchors, Some(rest_hubs), Some(tire), Some(tire_lift))
}

fn cpr_car(view: &PodSet, file: &str) -> Option<BuiltTruck> {
    let bytes = view.read(&format!("VEHICLE\\{file}")).ok().flatten()?;
    let Ok(TruckManifest::CprCar(manifest)) = parse_truck_manifest(&bytes, Some(file)) else { return None };
    let palettes = PaletteResolver::new(view, "CPR", None);
    let model = |name: Option<&str>| -> Option<Model> {
        let title = pod_path_title(name.unwrap_or(""));
        if title.is_empty() {
            return None;
        }
        let data = view.read(&format!("MODELS\\{title}")).ok().flatten()?;
        if title.ends_with(".CMD") { decode_cmd_model(&data, &title) } else { decode_model(&data, &title, 1.0) }
    };
    let wheel = |key: &str| model(manifest.wheel_model_names.get(key).map(String::as_str));
    // What it names and no archive has (`TruckRender::missing`).
    let mut missing: Vec<String> = MTM_WHEEL_KEYS
        .iter()
        .filter_map(|k| manifest.wheel_model_names.get(k).map(|n| pod_path_title(n)))
        .filter(|t| !t.is_empty() && view.find(&format!("MODELS\\{t}")).is_none())
        .map(|t| format!("MODELS\\{t}"))
        .collect();
    let body = model(manifest.truck_model_name.as_deref()).filter(|b| !b.meshes.is_empty())?;
    let (fr, fl, rr, rl) = (
        wheel("faxle.rtire.static_bpos"),
        wheel("faxle.ltire.static_bpos"),
        wheel("raxle.rtire.static_bpos"),
        wheel("raxle.ltire.static_bpos"),
    );
    let helmet = manifest.helmet_position.and_then(|_| model(manifest.helmet_model_name.as_deref()));
    let body = with_helmet(body, helmet, manifest.helmet_position.as_ref().map(xyz));
    let tire_left = fl.clone().or_else(|| rl.clone());
    let tire_right = fr.clone().or_else(|| rr.clone());
    let manifest_anchors = MTM_WHEEL_KEYS.iter().map(|k| manifest.wheel_anchors.get(k).map(xyz)).collect();
    let (anchors, rest_hubs, tire, tire_lift) =
        cpr_wheel_places(&body, [fr.as_ref(), fl.as_ref(), rr.as_ref(), rl.as_ref()], tire_left.as_ref().or(tire_right.as_ref()), manifest_anchors);
    let parts: Vec<TruckPart> = [("body", Some(body)), ("tireFR", fr), ("tireFL", fl), ("tireRR", rr), ("tireRL", rl), ("tireLeft", tire_left), ("tireRight", tire_right)]
        .into_iter()
        .filter_map(|(role, m)| m.map(|model| TruckPart { role: role.into(), model }))
        .collect();
    let mut textures: HashMap<String, Option<Texture>> = HashMap::new();
    let mut order = Vec::new();
    for part in &parts {
        for mesh in &part.model.meshes {
            if !mesh.texture_name.is_empty() && !textures.contains_key(&mesh.texture_name) {
                let t = load_art_texture(view, &mesh.texture_name, Some(&palettes), ArtOptions { cutout: mesh.cutout, ..Default::default() });
                textures.insert(mesh.texture_name.clone(), t);
                order.push(mesh.texture_name.clone());
            }
        }
    }
    missing.extend(order.iter().filter(|n| textures.get(*n).is_some_and(Option::is_none)).map(|n| format!("ART\\{n}")));
    missing.sort();
    missing.dedup();
    let textures = order
        .into_iter()
        .filter_map(|n| {
            textures.remove(&n).flatten().map(|mut t| {
                t.name = n;
                t
            })
        })
        .collect();
    Some(BuiltTruck {
        sim: TruckSim {
            anchors: anchors.clone(),
            scrape_points: manifest.scrape_points.iter().map(xyz).collect(),
            tire,
            evo_spec: None,
            rest_hubs,
            game: Some("CPR".into()),
            parts: Vec::new(),
        },
        render: TruckRender { file: String::new(), name: manifest.truck_name.clone(), game: Some("CPR".into()), parts, anchors, tire_lift, missing, ..Default::default() },
        textures,
    })
}

/// A vehicle of another game, or `None` when its files are not mounted or a wheel has no anchor
/// (`buildForeignTruckRender`).
pub fn build_foreign_truck_render(vfs: &PodSet, id: &str) -> Option<BuiltTruck> {
    let (game, file) = parse_foreign_truck_id(id)?;
    let view = vfs.scoped(&game);
    let mut built = if game == "CPR" { cpr_car(&view, &file)? } else { evo_truck(&view, &file, &game)? };
    if built.sim.anchors.iter().any(Option::is_none) {
        return None;
    }
    built.render.file = foreign_truck_id(&game, &file);
    Some(built)
}
