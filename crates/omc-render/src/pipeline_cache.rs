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
    /// The driver's handle of `device` (`raw_device`).
    raw: Option<u64>,
    cache: wgpu::PipelineCache,
    key: String,
}

/// The driver's handle of `device` where a cache can be opened (Vulkan), to tell devices apart: wgpu compares devices
/// by an id each `wgpu::Instance` counts from the same start, so the headset's device (made on an instance of its own,
/// xr/openxr_backend.rs, as Enter VR opens it in place of the desktop's) is equal to the desktop's, and was handed the
/// desktop's cache (wgpu-core: "Cannot get non-existent resource PipelineCacheId").
fn raw_device(device: &wgpu::Device) -> Option<u64> {
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
    {
        use ash::vk::Handle;
        // SAFETY: only reads the device's handle; nothing is made, changed or destroyed through it.
        unsafe { device.as_hal::<wgpu_hal::api::Vulkan>() }.map(|d| d.raw_device().handle().as_raw())
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android")))]
    {
        let _ = device;
        None
    }
}

static CACHE: OnceLock<Installed> = OnceLock::new();

/// Reads a saved cache by its name (`wgpu::util::pipeline_cache_key`): the file's bytes as `wrap` wrote them.
pub type CacheLoad = fn(&str) -> Option<Vec<u8>>;

/// The cache for a pipeline built on `device`, when one was opened for it.
pub fn get(device: &wgpu::Device) -> Option<&'static wgpu::PipelineCache> {
    CACHE.get().filter(|c| &c.device == device && c.raw == raw_device(device)).map(|c| &c.cache)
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
    let _ = CACHE.set(Installed { device: device.clone(), raw: raw_device(device), cache, key });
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

    /// A Vulkan device with the pipeline cache, on a `wgpu::Instance` of its own (as Enter VR opens the headset's).
    fn vulkan_device() -> Option<(wgpu::Device, wgpu::AdapterInfo)> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        if !supported(&adapter) {
            return None;
        }
        let (device, _) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_features: wgpu::Features::PIPELINE_CACHE, ..Default::default() })).ok()?;
        Some((device, adapter.get_info()))
    }

    /// The headset's device, opened after the desktop's on another instance, has the desktop's id in wgpu: it must not
    /// be handed the desktop's cache. Skipped without a Vulkan device that keeps one.
    #[test]
    fn another_instances_device_gets_no_cache() {
        let Some((first, info)) = vulkan_device() else { return };
        open(&first, &info, |_| None);
        let Some((second, _)) = vulkan_device() else { return };
        assert!(get(&first).is_some(), "the device that opened the cache uses it");
        assert!(get(&second).is_none(), "another device gets none");
    }
}
