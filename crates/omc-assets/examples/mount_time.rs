//! Time to mount archives and read every payload: `cargo run --release -p omc-assets --example mount_time -- <file.pod>...`
use std::time::Instant;

fn main() {
    for arg in std::env::args().skip(1) {
        let path = std::path::Path::new(&arg);
        let t = Instant::now();
        let mount = omc_assets::install::mount_file(path, &arg).expect("mount");
        let mounted = t.elapsed();
        let mut bytes = 0usize;
        for e in &mount.archive.entries {
            bytes += mount.source.read(e).expect("read").len();
        }
        println!(
            "{arg}: {} entries, directory {:.2} ms, all payloads ({:.1} MB) {:.1} ms",
            mount.archive.entries.len(),
            mounted.as_secs_f64() * 1e3,
            bytes as f64 / 1e6,
            t.elapsed().as_secs_f64() * 1e3
        );
    }
}
