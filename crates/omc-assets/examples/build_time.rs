//! How long a track takes to build, stage by stage:
//! `cargo run -p omc-assets --release --example build_time -- <pod-or-install> [<sit>] [<rules>]`
//!
//! `<pod-or-install>` is an install folder (mounted through its `POD.INI`) or an add-on `.POD`, mounted before the MTM2
//! install at `$OPENMTM2_GAMES/mtm2` (default ~/games/mtm2) as OpenMTM2's POD manager adds one. `<sit>` defaults to
//! the add-on's one level (`WORLD\<name>.SIT`, `.SI2` or `.SI3`). The session's init is made too, under `<rules>`
//! (default "omtm2"). Nothing is cached between runs: each run reads the archives afresh.

use omc_assets::install::{mount_file, mount_install};
use omc_assets::pod_set::PodSet;
use omc_assets::session::{session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(target) = args.first() else {
        eprintln!("usage: build_time <pod-or-install> [<sit>] [<rules>]");
        std::process::exit(2);
    };
    let t0 = Instant::now();
    let target = Path::new(target);
    let (vfs, pod_sit) = if target.is_dir() {
        (mount_install(target).expect("install").pods, None)
    } else {
        let games = std::env::var_os("OPENMTM2_GAMES")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let install = mount_install(&games.join("mtm2")).expect("the MTM2 install");
        let name = target.file_name().unwrap().to_string_lossy().into_owned();
        let addon = mount_file(target, &name).expect("the add-on POD");
        let sit = addon.archive.entries.iter().map(|e| e.name.clone()).find(|n| {
            let u = n.to_uppercase();
            u.starts_with("WORLD\\") && !u[6..].contains('\\') && [".SIT", ".SI2", ".SI3"].iter().any(|x| u.ends_with(x))
        });
        // The add-on first, then the install's archives in POD.INI order.
        let mut mounts = vec![addon];
        let folder = install.folder.clone();
        for key in &install.ini.keys {
            if let Some(path) = omc_assets::install::find_case_insensitive(&folder, key) {
                if let Ok(m) = mount_file(&path, key) {
                    mounts.push(m);
                }
            }
        }
        (PodSet::new(mounts), sit)
    };
    let mounted = t0.elapsed().as_secs_f64() * 1000.0;
    let sit = args.get(1).cloned().or(pod_sit).expect("name the SIT");
    let rules = args.get(2).cloned().unwrap_or_else(|| "omtm2".into());
    let t1 = Instant::now();
    let build = build_track(&vfs, &sit, &BuildOptions { truck_files: vec!["BIGFOOT.TRK".into()], ..Default::default() }).unwrap_or_else(|e| {
        eprintln!("{sit}: {e}");
        std::process::exit(1);
    });
    let built = t1.elapsed().as_secs_f64() * 1000.0;
    let t2 = Instant::now();
    let init = session_init(&build, &rules, 2, &InitOptions::default()).expect("session init");
    let initialised = t2.elapsed().as_secs_f64() * 1000.0;
    println!("{sit}: {} threads", rayon::current_num_threads());
    // The ground's tiles at their own size (worker/terrain-mesh.js `buildTileStacks`), where the track has HD art.
    if let Some(t) = &build.render.terrain.atlas.stacks {
        let stacks: Vec<String> = t.stacks.iter().map(|s| format!("{} x {}", s.slots, s.side)).collect();
        let bytes: usize = t.stacks.iter().map(|s| s.data.len()).sum();
        println!("  tile stacks: {} ({:.1} MB)", stacks.join(", "), bytes as f64 / 1048576.0);
    }
    println!("  {:<16} {:>8.1} ms", "mount", mounted);
    for (stage, ms) in &build.timings {
        println!("  {stage:<16} {ms:>8.1} ms");
    }
    println!("  {:<16} {:>8.1} ms", "build total", built);
    println!("  {:<16} {:>8.1} ms ({} trucks)", "session init", initialised, init.trucks.len());
    let r = &build.render;
    let tris: usize = r.models.iter().flat_map(|m| &m.meshes).map(|m| m.positions.len() / 9).sum();
    println!(
        "  {} objects, {} models ({} triangles), {} textures ({:.1} MB), terrain {} vertices; {} problems",
        r.objects.len(),
        r.models.len(),
        tris,
        r.textures.len(),
        r.textures.iter().map(|t| t.rgba.len()).sum::<usize>() as f64 / 1e6,
        r.terrain.mesh.positions.len() / 3,
        build.problems.len()
    );
}
