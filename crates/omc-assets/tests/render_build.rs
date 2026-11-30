//! The Rust track build's render part against OpenMTM2's (tools/render-build.mjs): the same summary (counts of
//! objects, models, vertices, indices and textures, their sizes, bounds, and sampled vertices and texels) computed
//! from the Rust `RenderData` and compared with fixtures/render/<track>.json within the tolerances of
//! tests/track_build.rs. Skips when the fixtures or the games are absent. `OMC_RENDER_ONLY=TPARK,...` limits it.

mod common;

use omc_assets::render_data::{Mesh, RenderData, Texture};
use omc_assets::track::{build_track, BuildOptions};
use serde_json::{json, Value};
use std::collections::HashMap;

fn spread(n: usize) -> Vec<usize> {
    let mut out: Vec<usize> = (0..16).map(|k| k * n / 16).collect();
    out.dedup();
    if n == 0 { Vec::new() } else { out }
}

fn bounds(p: &[f32]) -> Value {
    if p.is_empty() {
        return Value::Null;
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for (i, &v) in p.iter().enumerate() {
        lo[i % 3] = lo[i % 3].min(v as f64);
        hi[i % 3] = hi[i % 3].max(v as f64);
    }
    json!({ "min": lo, "max": hi })
}

fn slice(a: &[f32], i: usize, k: usize) -> Vec<f64> {
    a[i * k..i * k + k].iter().map(|&v| v as f64).collect()
}

fn mesh(m: Option<&Mesh>) -> Value {
    let Some(m) = m else { return Value::Null };
    let n = m.positions.len() / 3;
    json!({
        "vertices": n, "indices": m.indices.len(), "bounds": bounds(&m.positions),
        "samples": spread(n).iter().map(|&i| json!({
            "i": i, "p": slice(&m.positions, i, 3), "n": slice(&m.normals, i, 3), "uv": slice(&m.uvs, i, 2),
            "shade": m.shade.get(i).map(|&s| s as f64),
        })).collect::<Vec<_>>(),
        "indexSamples": spread(m.indices.len()).iter().map(|&i| m.indices[i]).collect::<Vec<_>>(),
    })
}

fn texels(width: u32, height: u32, rgba: &[u8]) -> Value {
    json!(spread((width * height) as usize).iter().map(|&i| rgba[i * 4..i * 4 + 4].to_vec()).collect::<Vec<_>>())
}

fn summary(r: &RenderData) -> Value {
    let name_of: HashMap<usize, &String> = r.model_index.iter().map(|(k, &v)| (v, k)).collect();
    let mut models: Vec<(&String, usize)> = r.model_index.iter().map(|(k, &v)| (k, v)).collect();
    models.sort();
    let mut textures: Vec<(&String, &Texture)> = r.texture_index.iter().map(|(k, &v)| (k, &r.textures[v])).collect();
    textures.sort_by(|a, b| a.0.cmp(b.0));
    let mut trucks: Vec<_> = r.trucks.iter().collect();
    trucks.sort_by(|a, b| a.file.cmp(&b.file));
    let verts = |m: &omc_assets::render_data::Model| m.meshes.iter().map(|x| x.positions.len() / 3).sum::<usize>();
    let mut terrain = mesh(Some(&r.terrain.mesh));
    let a = &r.terrain.atlas;
    terrain["hasLte"] = r.terrain.has_lte.into();
    terrain["atlas"] = json!({ "width": a.width, "height": a.height, "tileSide": a.tile_side, "slots": a.slots, "texels": texels(a.width, a.height, &a.rgba) });
    json!({
        "terrain": terrain,
        "groundBoxes": mesh(r.ground_boxes.as_ref()),
        "road": r.road.as_ref().map(|road| json!({
            "meshes": road.meshes.len(),
            "vertices": road.meshes.iter().map(|m| m.mesh.positions.len() / 3).sum::<usize>(),
            "indices": road.meshes.iter().map(|m| m.mesh.indices.len()).sum::<usize>(),
            "textures": road.textures.iter().flatten().count(), "fence": road.fence.is_some(),
        })),
        "objects": {
            "count": r.objects.len(),
            "samples": spread(r.objects.len()).iter().map(|&i| {
                let o = &r.objects[i];
                json!({ "i": i, "model": name_of.get(&o.model), "sitIndex": o.sit_index, "billboard": o.billboard, "forest": o.forest,
                    "matrix": o.matrix.iter().map(|&v| v as f64).collect::<Vec<_>>() })
            }).collect::<Vec<_>>(),
        },
        "models": {
            "count": models.len(), "names": models.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            "vertices": models.iter().map(|&(_, id)| verts(&r.models[id])).sum::<usize>(),
            "samples": spread(models.len()).iter().map(|&i| {
                let (name, id) = models[i];
                let m = &r.models[id];
                json!({
                    "name": name, "meshes": m.meshes.len(), "vertices": verts(m),
                    "bounds": m.bounds.map(|b| json!({ "min": b.min, "max": b.max })),
                    "first": m.meshes.first().map(|f| json!({ "texture": f.texture_name, "p": slice(&f.positions, 0, 3), "n": slice(&f.normals, 0, 3), "uv": slice(&f.uvs, 0, 2), "cutout": f.cutout })),
                })
            }).collect::<Vec<_>>(),
        },
        "textures": {
            "count": textures.len(), "names": textures.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            "samples": spread(textures.len()).iter().map(|&i| {
                let (name, t) = textures[i];
                json!({ "name": name, "width": t.width, "height": t.height, "texels": texels(t.width, t.height, &t.rgba) })
            }).collect::<Vec<_>>(),
        },
        "trucks": {
            "count": trucks.len(), "files": trucks.iter().map(|t| &t.file).collect::<Vec<_>>(),
            "samples": trucks.iter().map(|t| {
                let mut parts: Vec<&String> = t.parts.iter().map(|p| &p.role).collect();
                parts.sort();
                json!({ "file": t.file, "parts": parts, "vertices": t.parts.iter().map(|p| verts(&p.model)).sum::<usize>() })
            }).collect::<Vec<_>>(),
        },
        "sky": r.sky.as_ref().map(|s| { let t = &r.textures[s.texture]; json!({ "name": s.name, "width": t.width, "height": t.height, "texels": texels(t.width, t.height, &t.rgba) }) }),
        "backdrops": r.backdrops.iter().map(|id| name_of.get(id)).collect::<Vec<_>>(),
        "startLightColours": r.start_light_colours,
    })
}

#[test]
fn render_builds_match_openmtm2() {
    let dir = common::fixtures().join("render");
    let Ok(list) = std::fs::read_dir(&dir) else {
        eprintln!("no fixtures under {}: run `node tools/render-build.mjs`", dir.display());
        return;
    };
    if common::retail().is_none() {
        return;
    }
    let only: Option<Vec<String>> = std::env::var("OMC_RENDER_ONLY").ok().map(|s| s.split(',').map(|x| x.trim().to_uppercase()).collect());
    let mut names: Vec<String> = list.flatten().filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(String::from)).collect();
    names.sort();
    let mut failures = Vec::new();
    for name in names {
        if only.as_ref().is_some_and(|o| !o.contains(&name)) {
            continue;
        }
        let Some(t) = common::ref_track(&name) else { continue };
        let Some((vfs, sit)) = common::mount_track(&t) else { continue };
        let fixture: Value = serde_json::from_slice(&std::fs::read(dir.join(format!("{name}.json"))).unwrap()).unwrap();
        let t0 = std::time::Instant::now();
        let build = build_track(&vfs, &sit, &BuildOptions { truck_files: common::truck_files(&t), ..Default::default() }).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let mut rust = summary(&build.render);
        for k in ["track", "sit", "buildMs"] {
            rust[k] = fixture[k].clone();
        }
        match common::compare(&rust, &fixture, "$", "", &[]) {
            Ok(()) => eprintln!("{name:<10} render matches (rust {ms:.0} ms, node {} ms)", fixture["buildMs"]),
            Err(e) => {
                eprintln!("{name:<10} DIFFERS at {e}");
                failures.push(format!("{name}: {e}"));
            }
        }
    }
    assert!(failures.is_empty(), "render summaries differ:\n{}", failures.join("\n"));
}
