//! The driver's compiled shaders kept between runs (Options, Advanced, OMTM2, "Saved shader cache"; user,
//! 2026-11-28; not in OpenMTM2, which the browser compiles for). Only where wgpu has a pipeline cache, Vulkan:
//! Direct3D 12 and Metal drivers keep their own.
//!
//! One cache for the run's device, handed to every pipeline built (`get`). The app reads and writes the file; this
//! module only wraps the driver's bytes so a broken file is caught before the driver sees it (`wrap`, `unwrap`).
//! wgpu itself drops data from another adapter, driver or wgpu version (`fallback`), so a stale file costs nothing.

use std::sync::OnceLock;

/// The run's cache, and the device it was made on: a pipeline of another device gets none.
struct Installed {
    device: wgpu::Device,
    cache: wgpu::PipelineCache,
    key: String,
}

static CACHE: OnceLock<Installed> = OnceLock::new();

/// Reads a saved cache by its name (`wgpu::util::pipeline_cache_key`): the file's bytes as `wrap` wrote them.
pub type CacheLoad = fn(&str) -> Option<Vec<u8>>;

/// The cache for a pipeline built on `device`, when one was opened for it.
pub fn get(device: &wgpu::Device) -> Option<&'static wgpu::PipelineCache> {
    CACHE.get().filter(|c| &c.device == device).map(|c| &c.cache)
}

/// Whether `adapter` can have one: its backend has a cache key (Vulkan) and the feature.
pub fn supported(adapter: &wgpu::Adapter) -> bool {
    adapter.features().contains(wgpu::Features::PIPELINE_CACHE) && wgpu::util::pipeline_cache_key(&adapter.get_info()).is_some()
}

/// Opens the run's cache on `device` (made with `Features::PIPELINE_CACHE`), seeded from the saved file when it reads
/// back whole. The first device of the run only.
pub fn open(device: &wgpu::Device, info: &wgpu::AdapterInfo, load: CacheLoad) {
    let Some(key) = wgpu::util::pipeline_cache_key(info) else { return };
    let saved = load(&key);
    let data = saved.as_deref().and_then(unwrap);
    // SAFETY: `data` is only ever bytes `PipelineCache::get_data` returned (written by `wrap`, checked by `unwrap`);
    // wgpu checks its own header against this adapter and falls back to an empty cache when they do not match.
    let cache = unsafe { device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor { label: Some("omc pipeline cache"), data, fallback: true }) };
    let _ = CACHE.set(Installed { device: device.clone(), cache, key });
}

/// The cache's name and its bytes to save, wrapped (`wrap`), when one is open.
pub fn data() -> Option<(String, Vec<u8>)> {
    let c = CACHE.get()?;
    let bytes = c.cache.get_data()?;
    Some((c.key.clone(), wrap(&bytes)))
}

const MAGIC: &[u8; 8] = b"OMCPIPE1";
const HEAD: usize = 8 + 8 + 8;

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// The driver's bytes with a header: a magic word, their length and their checksum.
pub fn wrap(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD + data.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    out.extend_from_slice(&fnv1a(data).to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// The driver's bytes back from a saved file, or None when it is not one `wrap` wrote, cut short or damaged.
pub fn unwrap(file: &[u8]) -> Option<&[u8]> {
    if file.len() < HEAD || &file[..8] != MAGIC {
        return None;
    }
    let len = u64::from_le_bytes(file[8..16].try_into().ok()?);
    let sum = u64::from_le_bytes(file[16..24].try_into().ok()?);
    let data = &file[HEAD..];
    (data.len() as u64 == len && fnv1a(data) == sum && !data.is_empty()).then_some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_cache_reads_back_only_when_whole() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7) as u8).collect();
        let file = wrap(&data);
        assert_eq!(unwrap(&file), Some(&data[..]));
        assert_eq!(unwrap(&file[..file.len() - 1]), None, "cut short");
        let mut bad = file.clone();
        bad[HEAD + 10] ^= 1;
        assert_eq!(unwrap(&bad), None, "damaged");
        let mut other = file.clone();
        other[0] = b'X';
        assert_eq!(unwrap(&other), None, "not ours");
        assert_eq!(unwrap(&[]), None);
        assert_eq!(unwrap(&wrap(&[])), None, "empty");
    }
}
