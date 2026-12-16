//! Native OpenXR + Vulkan (`XR_KHR_vulkan_enable2`) backend for `omc-render`.
//!
//! Primary target: PCVR on Windows and Linux (SteamVR, Meta Quest Link/AirLink, Virtual Desktop /
//! VDXR, Monado, WiVRn, WMR). Structured with a thin Android loader hook so a future standalone
//! Meta Quest 3 build (`target_os = "android"`) reuses the exact same Vulkan swapchain and action
//! pipeline.

use crate::xr::{XrAvailability, XrEyePose, XrFov, XrFrameState, XrHaptic};
use ash::vk::{self, Handle};
use omc_rules::vr::controls::{XrHand, XrHands};
use omc_rules::vr::pose::{tracking_dir_to_seat, tracking_to_seat_metres, Calibration};
use openxr as xr;
use std::ffi::CString;
use std::path::Path;
use std::time::Instant;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const VIEW_TYPE: xr::ViewConfigurationType = xr::ViewConfigurationType::PRIMARY_STEREO;

/// Dynamically loads the OpenXR loader shared library without requiring it at link time.
fn load_entry() -> Result<xr::Entry, String> {
    // SAFETY: Standard Khronos OpenXR loader dynamic lookup.
    let entry = unsafe {
        match xr::Entry::load() {
            Ok(e) => Ok(e),
            Err(first) => {
                #[cfg(target_os = "linux")]
                {
                    xr::Entry::load_from(Path::new("libopenxr_loader.so.1")).map_err(|_| first.to_string())
                }
                #[cfg(not(target_os = "linux"))]
                {
                    Err(first.to_string())
                }
            }
        }
    }?;
    // Standalone Quest 3 / Android hook: Meta's OpenXR Mobile loader requires initialize_android_loader
    // before xrCreateInstance.
    #[cfg(target_os = "android")]
    {
        entry.initialize_android_loader().map_err(|e| format!("android openxr loader: {e}"))?;
    }
    Ok(entry)
}

/// Creates an OpenXR instance with `XR_KHR_vulkan_enable2`.
fn create_xr_instance(entry: &xr::Entry, app_name: &str) -> Result<xr::Instance, String> {
    let available = entry.enumerate_extensions().map_err(|e| format!("openxr extensions: {e}"))?;
    if !available.khr_vulkan_enable2 {
        return Err("OpenXR runtime lacks XR_KHR_vulkan_enable2".into());
    }
    let mut enabled = xr::ExtensionSet::default();
    enabled.khr_vulkan_enable2 = true;
    // Request Meta Quest / FB foveation extensions when available (no-op on PCVR runtimes without them).
    if available.fb_foveation && available.fb_foveation_configuration && available.fb_swapchain_update_state {
        enabled.fb_foveation = true;
        enabled.fb_foveation_configuration = true;
        enabled.fb_swapchain_update_state = true;
    }
    let info = xr::ApplicationInfo {
        application_name: app_name,
        application_version: 1,
        engine_name: "OpenMetalCrush",
        engine_version: 1,
        api_version: xr::Version::new(1, 0, 0),
    };
    entry.create_instance(&info, &enabled, &[]).map_err(|e| format!("openxr create_instance: {e}"))
}

/// Probes whether an OpenXR runtime and HMD system are available on this machine.
pub fn probe() -> XrAvailability {
    let entry = match load_entry() {
        Ok(e) => e,
        Err(e) => return XrAvailability::Unavailable(format!("OpenXR loader not found: {e}")),
    };
    let instance = match create_xr_instance(&entry, "OpenMetalCrush") {
        Ok(i) => i,
        Err(e) => return XrAvailability::Unavailable(e),
    };
    let system = match instance.system(xr::FormFactor::HEAD_MOUNTED_DISPLAY) {
        Ok(s) => s,
        Err(e) => return XrAvailability::Unavailable(format!("no headset found: {e}")),
    };
    let runtime = instance
        .properties()
        .map(|p| format!("{} {}", p.runtime_name, p.runtime_version))
        .unwrap_or_else(|_| "OpenXR".into());
    let sys_name = instance
        .system_properties(system)
        .map(|p| p.system_name)
        .unwrap_or_else(|_| "Headset".into());
    XrAvailability::Available { runtime, system: sys_name }
}

/// Raw Vulkan handles kept alive alongside the OpenXR instance so we can create the XR session
/// once `wgpu::Device` is ready.
pub struct OpenXrVulkanBridge {
    pub xr_instance: xr::Instance,
    pub system: xr::SystemId,
    pub vk_instance: vk::Instance,
    pub vk_physical_device: vk::PhysicalDevice,
    pub vk_device: vk::Device,
    pub queue_family_index: u32,
    pub queue_index: u32,
}

/// Initializes OpenXR + Vulkan and wraps them into a standard wgpu `(Instance, Adapter, Device, Queue)`
/// that can drive both a desktop `winit` window surface AND the OpenXR headset swapchains with zero copy.
pub fn create_wgpu_with_openxr(
    app_name: &str,
    pipeline_cache_requested: bool,
) -> Result<(wgpu::Instance, wgpu::Adapter, wgpu::Device, wgpu::Queue, OpenXrVulkanBridge), String> {
    let entry = load_entry()?;
    let xr_instance = create_xr_instance(&entry, app_name)?;
    let system = xr_instance
        .system(xr::FormFactor::HEAD_MOUNTED_DISPLAY)
        .map_err(|e| format!("no headset connected: {e}"))?;
    let reqs = xr_instance
        .graphics_requirements::<xr::Vulkan>(system)
        .map_err(|e| format!("openxr vulkan requirements: {e}"))?;

    // SAFETY: Loading the system Vulkan library via ash.
    let vk_entry = unsafe { ash::Entry::load() }.map_err(|e| format!("load Vulkan: {e}"))?;
    let vk_version = unsafe { vk_entry.try_enumerate_instance_version() }
        .ok()
        .flatten()
        .unwrap_or(vk::API_VERSION_1_1);
    let min_vk = vk::make_api_version(
        0,
        reqs.min_api_version_supported.major() as u32,
        reqs.min_api_version_supported.minor() as u32,
        0,
    );
    let target_vk = vk_version.max(min_vk).min(vk::API_VERSION_1_3);

    let flags = wgpu::InstanceFlags::default();
    let desired_inst_exts = wgpu_hal::vulkan::Instance::desired_extensions(&vk_entry, target_vk, flags)
        .map_err(|e| format!("vulkan instance extensions: {e}"))?;
    let inst_ext_ptrs: Vec<*const std::ffi::c_char> = desired_inst_exts.iter().map(|c| c.as_ptr()).collect();

    let app_c = CString::new(app_name).unwrap_or_else(|_| CString::new("OpenMetalCrush").unwrap());
    let app_info = vk::ApplicationInfo::default()
        .application_name(&app_c)
        .application_version(1)
        .engine_name(c"wgpu-hal")
        .engine_version(2)
        .api_version(target_vk);
    let inst_create = vk::InstanceCreateInfo::default()
        .application_info(&app_info)
        .enabled_extension_names(&inst_ext_ptrs);

    let raw_vk_instance = unsafe {
        let get_proc: openxr::sys::platform::VkGetInstanceProcAddr =
            std::mem::transmute(vk_entry.static_fn().get_instance_proc_addr);
        xr_instance
            .create_vulkan_instance(system, get_proc, &inst_create as *const _ as *const _)
            .map_err(|e| format!("xrCreateVulkanInstanceKHR: {e}"))?
            .map_err(|r| format!("vkCreateInstance via OpenXR failed: {r}"))?
    };
    let vk_instance_handle = vk::Instance::from_raw(raw_vk_instance as u64);
    let ash_instance = unsafe { ash::Instance::load(vk_entry.static_fn(), vk_instance_handle) };

    let raw_phd = unsafe {
        xr_instance
            .vulkan_graphics_device(system, raw_vk_instance)
            .map_err(|e| format!("xrGetVulkanGraphicsDevice2KHR: {e}"))?
    };
    let vk_phd = vk::PhysicalDevice::from_raw(raw_phd as u64);

    // Pick a graphics-capable queue family (wgpu-hal expects a single graphics queue).
    let queue_family_index = unsafe { ash_instance.get_physical_device_queue_family_properties(vk_phd) }
        .iter()
        .enumerate()
        .find(|(_, props)| props.queue_flags.contains(vk::QueueFlags::GRAPHICS) && props.queue_count > 0)
        .map(|(i, _)| i as u32)
        .ok_or_else(|| "OpenXR Vulkan physical device has no graphics queue family".to_string())?;

    let hal_instance = unsafe {
        wgpu_hal::vulkan::Instance::from_raw(
            vk_entry.clone(),
            ash_instance.clone(),
            target_vk,
            0,
            None,
            desired_inst_exts,
            flags,
            wgpu::MemoryBudgetThresholds::default(),
            false,
            None,
        )
        .map_err(|e| format!("wgpu_hal vulkan instance: {e}"))?
    };

    let exposed = hal_instance
        .expose_adapter(vk_phd)
        .ok_or_else(|| "wgpu_hal rejected OpenXR Vulkan physical device".to_string())?;

    let mut features = exposed.features & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::INDIRECT_FIRST_INSTANCE);
    if pipeline_cache_requested && exposed.features.contains(wgpu::Features::PIPELINE_CACHE) {
        features |= wgpu::Features::PIPELINE_CACHE;
    }
    let limits = exposed.capabilities.limits.clone();

    let enabled_dev_exts = exposed.adapter.required_device_extensions(features);
    let mut enabled_features = exposed.adapter.physical_device_features(&enabled_dev_exts, features);
    let dev_ext_ptrs: Vec<*const std::ffi::c_char> = enabled_dev_exts.iter().map(|c| c.as_ptr()).collect();
    let priorities = [1.0f32];
    let queue_infos = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(queue_family_index)
        .queue_priorities(&priorities)];
    let pre_dev_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_infos)
        .enabled_extension_names(&dev_ext_ptrs);
    let dev_create = enabled_features.add_to_device_create(pre_dev_info);

    let raw_vk_device = unsafe {
        let get_proc: openxr::sys::platform::VkGetInstanceProcAddr =
            std::mem::transmute(vk_entry.static_fn().get_instance_proc_addr);
        xr_instance
            .create_vulkan_device(system, get_proc, raw_phd, &dev_create as *const _ as *const _)
            .map_err(|e| format!("xrCreateVulkanDeviceKHR: {e}"))?
            .map_err(|r| format!("vkCreateDevice via OpenXR failed: {r}"))?
    };
    let vk_device_handle = vk::Device::from_raw(raw_vk_device as u64);
    let ash_device = unsafe { ash::Device::load(ash_instance.fp_v1_0(), vk_device_handle) };

    let open_device = unsafe {
        exposed
            .adapter
            .device_from_raw(
                ash_device,
                None,
                &enabled_dev_exts,
                features,
                &limits,
                &wgpu::MemoryHints::Performance,
                queue_family_index,
                0,
            )
            .map_err(|e| format!("wgpu_hal device_from_raw: {e}"))?
    };

    let wgpu_instance = unsafe { wgpu::Instance::from_hal::<wgpu_hal::api::Vulkan>(hal_instance) };
    let wgpu_adapter = unsafe { wgpu_instance.create_adapter_from_hal::<wgpu_hal::api::Vulkan>(exposed) };
    let dev_desc = wgpu::DeviceDescriptor {
        label: Some("omc-xr"),
        required_features: features,
        required_limits: limits,
        memory_hints: wgpu::MemoryHints::Performance,
        ..Default::default()
    };
    let (device, queue) = unsafe {
        wgpu_adapter
            .create_device_from_hal::<wgpu_hal::api::Vulkan>(open_device, &dev_desc)
            .map_err(|e| format!("wgpu create_device_from_hal: {e}"))?
    };

    let bridge = OpenXrVulkanBridge {
        xr_instance,
        system,
        vk_instance: vk_instance_handle,
        vk_physical_device: vk_phd,
        vk_device: vk_device_handle,
        queue_family_index,
        queue_index: 0,
    };
    Ok((wgpu_instance, wgpu_adapter, device, queue, bridge))
}

struct EyeSwapchain {
    handle: xr::Swapchain<xr::Vulkan>,
    size: [u32; 2],
    /// Wrapped OpenXR swapchain images (External memory: OpenXR owns them).
    textures: Vec<wgpu::Texture>,
    /// Internal resolved eye color texture (with `gamma_format` view for lamps/particles and `TEXTURE_BINDING` for desktop mirror).
    color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    color_gamma: wgpu::TextureView,
    /// Optional MSAA color target and its gamma view.
    msaa_view: Option<(wgpu::TextureView, wgpu::TextureView)>,
    depth_view: wgpu::TextureView,
    acquired: Option<u32>,
}

struct XrActions {
    set: xr::ActionSet,
    left_path: xr::Path,
    right_path: xr::Path,
    stick: xr::Action<xr::Vector2f>,
    trigger: xr::Action<f32>,
    squeeze: xr::Action<f32>,
    stick_click: xr::Action<bool>,
    face_low: xr::Action<bool>,
    face_high: xr::Action<bool>,
    _grip_pose: xr::Action<xr::Posef>,
    _aim_pose: xr::Action<xr::Posef>,
    haptic: xr::Action<xr::Haptic>,
    left_grip: xr::Space,
    right_grip: xr::Space,
    left_aim: xr::Space,
    right_aim: xr::Space,
}

/// Active OpenXR session, swapchains, reference spaces, and controller actions.
pub struct OpenXrHost {
    xr_instance: xr::Instance,
    session: xr::Session<xr::Vulkan>,
    frame_waiter: xr::FrameWaiter,
    frame_stream: xr::FrameStream<xr::Vulkan>,
    stage: xr::Space,
    head_space: xr::Space,
    actions: Option<XrActions>,
    swapchains: [EyeSwapchain; 2],
    format: wgpu::TextureFormat,
    samples: u32,
    state: xr::SessionState,
    session_running: bool,
    session_exited: bool,
    event_buf: xr::EventDataBuffer,
    last_frame_state: Option<xr::FrameState>,
    last_views: Vec<xr::View>,
    started: Instant,
}

fn pick_swapchain_format(formats: &[vk::Format]) -> (vk::Format, wgpu::TextureFormat) {
    let candidates = [
        (vk::Format::R8G8B8A8_SRGB, wgpu::TextureFormat::Rgba8UnormSrgb),
        (vk::Format::B8G8R8A8_SRGB, wgpu::TextureFormat::Bgra8UnormSrgb),
        (vk::Format::R8G8B8A8_UNORM, wgpu::TextureFormat::Rgba8Unorm),
        (vk::Format::B8G8R8A8_UNORM, wgpu::TextureFormat::Bgra8Unorm),
    ];
    for &(vk_f, wg_f) in &candidates {
        if formats.contains(&vk_f) {
            return (vk_f, wg_f);
        }
    }
    (vk::Format::R8G8B8A8_SRGB, wgpu::TextureFormat::Rgba8UnormSrgb)
}

fn wrap_vk_image(device: &wgpu::Device, raw_img: openxr::sys::platform::VkImage, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::Texture {
    let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
    let hal_desc = wgpu_hal::TextureDescriptor {
        label: Some("openxr swapchain"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUses::COLOR_TARGET | wgpu::TextureUses::COPY_DST,
        memory_flags: wgpu_hal::MemoryFlags::empty(),
        view_formats: Vec::new(),
    };
    let wgpu_desc = wgpu::TextureDescriptor {
        label: Some("openxr swapchain"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    };
    let vk_img = vk::Image::from_raw(raw_img);
    // SAFETY: OpenXR owns the VkImage and its memory; drop_callback is a no-op so wgpu never destroys it.
    let hal_tex = unsafe {
        device
            .as_hal::<wgpu_hal::api::Vulkan>()
            .expect("OpenXR requires Vulkan wgpu device")
            .texture_from_raw(vk_img, &hal_desc, Some(Box::new(|| {})), wgpu_hal::vulkan::TextureMemory::External)
    };
    // SAFETY: a colour swapchain image is in VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL whenever the application holds it
    // (XR_KHR_vulkan_enable), and `copy_to_swapchains` hands each back in that layout.
    unsafe { device.create_texture_from_hal::<wgpu_hal::api::Vulkan>(hal_tex, &wgpu_desc, wgpu::TextureUses::COLOR_TARGET) }
}

fn make_eye_targets(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureView, Option<(wgpu::TextureView, wgpu::TextureView)>, wgpu::TextureView) {
    let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
    let gamma_f = format.remove_srgb_suffix();
    let extra = [gamma_f];
    let vf: &[wgpu::TextureFormat] = if gamma_f != format { &extra } else { &[] };
    let color_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("xr eye color"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: vf,
    });
    let color_view = color_tex.create_view(&Default::default());
    let color_gamma = color_tex.create_view(&wgpu::TextureViewDescriptor { format: Some(gamma_f), ..Default::default() });
    let msaa = if samples > 1 {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("xr msaa"),
            size: extent,
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: vf,
        });
        Some((tex.create_view(&Default::default()), tex.create_view(&wgpu::TextureViewDescriptor { format: Some(gamma_f), ..Default::default() })))
    } else {
        None
    };
    let depth = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("xr depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default());
    (color_tex, color_view, color_gamma, msaa, depth)
}

fn create_actions(instance: &xr::Instance, session: &xr::Session<xr::Vulkan>) -> Result<XrActions, String> {
    let set = instance.create_action_set("gameplay", "Gameplay", 0).map_err(|e| format!("action set: {e}"))?;
    let left_path = instance.string_to_path("/user/hand/left").map_err(|e| e.to_string())?;
    let right_path = instance.string_to_path("/user/hand/right").map_err(|e| e.to_string())?;
    let both = [left_path, right_path];

    let stick = set.create_action::<xr::Vector2f>("thumbstick", "Thumbstick", &both).map_err(|e| e.to_string())?;
    let trigger = set.create_action::<f32>("trigger", "Trigger", &both).map_err(|e| e.to_string())?;
    let squeeze = set.create_action::<f32>("squeeze", "Squeeze", &both).map_err(|e| e.to_string())?;
    let stick_click = set.create_action::<bool>("stick_click", "Thumbstick Click", &both).map_err(|e| e.to_string())?;
    let face_low = set.create_action::<bool>("face_low", "Lower Face Button", &both).map_err(|e| e.to_string())?;
    let face_high = set.create_action::<bool>("face_high", "Upper Face Button", &both).map_err(|e| e.to_string())?;
    let grip_pose = set.create_action::<xr::Posef>("grip_pose", "Grip Pose", &both).map_err(|e| e.to_string())?;
    let aim_pose = set.create_action::<xr::Posef>("aim_pose", "Aim Pose", &both).map_err(|e| e.to_string())?;
    let haptic = set.create_action::<xr::Haptic>("haptic", "Haptic", &both).map_err(|e| e.to_string())?;

    let p = |s: &str| instance.string_to_path(s).ok();

    // Oculus Touch (Meta Quest 2 / 3 / Pro Link, Air Link, Virtual Desktop, Quest standalone).
    if let Some(profile) = p("/interaction_profiles/oculus/touch_controller") {
        let mut b = Vec::new();
        for (a, s) in [
            (stick.as_raw(), "/user/hand/left/input/thumbstick"),
            (stick.as_raw(), "/user/hand/right/input/thumbstick"),
            (trigger.as_raw(), "/user/hand/left/input/trigger/value"),
            (trigger.as_raw(), "/user/hand/right/input/trigger/value"),
            (squeeze.as_raw(), "/user/hand/left/input/squeeze/value"),
            (squeeze.as_raw(), "/user/hand/right/input/squeeze/value"),
            (stick_click.as_raw(), "/user/hand/left/input/thumbstick/click"),
            (stick_click.as_raw(), "/user/hand/right/input/thumbstick/click"),
            (face_low.as_raw(), "/user/hand/left/input/x/click"),
            (face_high.as_raw(), "/user/hand/left/input/y/click"),
            (face_low.as_raw(), "/user/hand/right/input/a/click"),
            (face_high.as_raw(), "/user/hand/right/input/b/click"),
            (grip_pose.as_raw(), "/user/hand/left/input/grip/pose"),
            (grip_pose.as_raw(), "/user/hand/right/input/grip/pose"),
            (aim_pose.as_raw(), "/user/hand/left/input/aim/pose"),
            (aim_pose.as_raw(), "/user/hand/right/input/aim/pose"),
            (haptic.as_raw(), "/user/hand/left/output/haptic"),
            (haptic.as_raw(), "/user/hand/right/output/haptic"),
        ] {
            if let Some(path) = p(s) {
                b.push(openxr::sys::ActionSuggestedBinding { action: a, binding: path });
            }
        }
        let info = openxr::sys::InteractionProfileSuggestedBinding {
            ty: openxr::sys::InteractionProfileSuggestedBinding::TYPE,
            next: std::ptr::null(),
            interaction_profile: profile,
            count_suggested_bindings: b.len() as u32,
            suggested_bindings: b.as_ptr(),
        };
        let _ = unsafe { (instance.fp().suggest_interaction_profile_bindings)(instance.as_raw(), &info) };
    }

    // Valve Index Controllers.
    if let Some(profile) = p("/interaction_profiles/valve/index_controller") {
        let mut b = Vec::new();
        for (a, s) in [
            (stick.as_raw(), "/user/hand/left/input/thumbstick"),
            (stick.as_raw(), "/user/hand/right/input/thumbstick"),
            (trigger.as_raw(), "/user/hand/left/input/trigger/value"),
            (trigger.as_raw(), "/user/hand/right/input/trigger/value"),
            (squeeze.as_raw(), "/user/hand/left/input/squeeze/value"),
            (squeeze.as_raw(), "/user/hand/right/input/squeeze/value"),
            (stick_click.as_raw(), "/user/hand/left/input/thumbstick/click"),
            (stick_click.as_raw(), "/user/hand/right/input/thumbstick/click"),
            (face_low.as_raw(), "/user/hand/left/input/a/click"),
            (face_high.as_raw(), "/user/hand/left/input/b/click"),
            (face_low.as_raw(), "/user/hand/right/input/a/click"),
            (face_high.as_raw(), "/user/hand/right/input/b/click"),
            (grip_pose.as_raw(), "/user/hand/left/input/grip/pose"),
            (grip_pose.as_raw(), "/user/hand/right/input/grip/pose"),
            (aim_pose.as_raw(), "/user/hand/left/input/aim/pose"),
            (aim_pose.as_raw(), "/user/hand/right/input/aim/pose"),
            (haptic.as_raw(), "/user/hand/left/output/haptic"),
            (haptic.as_raw(), "/user/hand/right/output/haptic"),
        ] {
            if let Some(path) = p(s) {
                b.push(openxr::sys::ActionSuggestedBinding { action: a, binding: path });
            }
        }
        let info = openxr::sys::InteractionProfileSuggestedBinding {
            ty: openxr::sys::InteractionProfileSuggestedBinding::TYPE,
            next: std::ptr::null(),
            interaction_profile: profile,
            count_suggested_bindings: b.len() as u32,
            suggested_bindings: b.as_ptr(),
        };
        let _ = unsafe { (instance.fp().suggest_interaction_profile_bindings)(instance.as_raw(), &info) };
    }

    // Khronos Simple Controller fallback.
    if let Some(profile) = p("/interaction_profiles/khr/simple_controller") {
        let mut b = Vec::new();
        for (a, s) in [
            (face_low.as_raw(), "/user/hand/left/input/select/click"),
            (face_low.as_raw(), "/user/hand/right/input/select/click"),
            (face_high.as_raw(), "/user/hand/left/input/menu/click"),
            (face_high.as_raw(), "/user/hand/right/input/menu/click"),
            (grip_pose.as_raw(), "/user/hand/left/input/grip/pose"),
            (grip_pose.as_raw(), "/user/hand/right/input/grip/pose"),
            (aim_pose.as_raw(), "/user/hand/left/input/aim/pose"),
            (aim_pose.as_raw(), "/user/hand/right/input/aim/pose"),
            (haptic.as_raw(), "/user/hand/left/output/haptic"),
            (haptic.as_raw(), "/user/hand/right/output/haptic"),
        ] {
            if let Some(path) = p(s) {
                b.push(openxr::sys::ActionSuggestedBinding { action: a, binding: path });
            }
        }
        let info = openxr::sys::InteractionProfileSuggestedBinding {
            ty: openxr::sys::InteractionProfileSuggestedBinding::TYPE,
            next: std::ptr::null(),
            interaction_profile: profile,
            count_suggested_bindings: b.len() as u32,
            suggested_bindings: b.as_ptr(),
        };
        let _ = unsafe { (instance.fp().suggest_interaction_profile_bindings)(instance.as_raw(), &info) };
    }

    session.attach_action_sets(&[&set]).map_err(|e| format!("attach action sets: {e}"))?;
    let left_grip = grip_pose.create_space(session.clone(), left_path, xr::Posef::IDENTITY).map_err(|e| e.to_string())?;
    let right_grip = grip_pose.create_space(session.clone(), right_path, xr::Posef::IDENTITY).map_err(|e| e.to_string())?;
    let left_aim = aim_pose.create_space(session.clone(), left_path, xr::Posef::IDENTITY).map_err(|e| e.to_string())?;
    let right_aim = aim_pose.create_space(session.clone(), right_path, xr::Posef::IDENTITY).map_err(|e| e.to_string())?;

    Ok(XrActions {
        set,
        left_path,
        right_path,
        stick,
        trigger,
        squeeze,
        stick_click,
        face_low,
        face_high,
        _grip_pose: grip_pose,
        _aim_pose: aim_pose,
        haptic,
        left_grip,
        right_grip,
        left_aim,
        right_aim,
    })
}

impl OpenXrHost {
    /// Opens an OpenXR session and allocates per-eye swapchains scaled by `render_scale`.
    pub fn new(device: &wgpu::Device, bridge: &OpenXrVulkanBridge, render_scale: f64, samples: u32) -> Result<Self, String> {
        let info = xr::vulkan::SessionCreateInfo {
            instance: bridge.vk_instance.as_raw() as _,
            physical_device: bridge.vk_physical_device.as_raw() as _,
            device: bridge.vk_device.as_raw() as _,
            queue_family_index: bridge.queue_family_index,
            queue_index: bridge.queue_index,
        };
        let (session, frame_waiter, frame_stream) = unsafe {
            bridge
                .xr_instance
                .create_session::<xr::Vulkan>(bridge.system, &info)
                .map_err(|e| format!("openxr create_session: {e}"))?
        };
        let stage = session
            .create_reference_space(xr::ReferenceSpaceType::LOCAL, xr::Posef::IDENTITY)
            .map_err(|e| format!("openxr local space: {e}"))?;
        let head_space = session
            .create_reference_space(xr::ReferenceSpaceType::VIEW, xr::Posef::IDENTITY)
            .map_err(|e| format!("openxr view space: {e}"))?;

        let view_configs = bridge
            .xr_instance
            .enumerate_view_configuration_views(bridge.system, VIEW_TYPE)
            .map_err(|e| format!("openxr views: {e}"))?;
        if view_configs.len() < 2 {
            return Err("OpenXR stereo view configuration has fewer than 2 eyes".into());
        }
        let scale = render_scale.clamp(0.5, 1.5);
        let formats = session.enumerate_swapchain_formats().map_err(|e| format!("swapchain formats: {e}"))?;
        let vk_formats: Vec<vk::Format> = formats.iter().map(|&f| vk::Format::from_raw(f as i32)).collect();
        let (vk_fmt, wgpu_fmt) = pick_swapchain_format(&vk_formats);

        let make_eye = |vc: &xr::ViewConfigurationView| -> Result<EyeSwapchain, String> {
            let w = ((vc.recommended_image_rect_width as f64 * scale).round() as u32)
                .clamp(256, vc.max_image_rect_width.max(256));
            let h = ((vc.recommended_image_rect_height as f64 * scale).round() as u32)
                .clamp(256, vc.max_image_rect_height.max(256));
            let handle = session
                .create_swapchain(&xr::SwapchainCreateInfo {
                    create_flags: xr::SwapchainCreateFlags::EMPTY,
                    usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT | xr::SwapchainUsageFlags::TRANSFER_DST,
                    format: vk_fmt.as_raw() as _,
                    sample_count: 1,
                    width: w,
                    height: h,
                    face_count: 1,
                    array_size: 1,
                    mip_count: 1,
                })
                .map_err(|e| format!("openxr create_swapchain: {e}"))?;
            let raw_images = handle.enumerate_images().map_err(|e| format!("enumerate swapchain images: {e}"))?;
            let textures: Vec<wgpu::Texture> = raw_images.into_iter().map(|img| wrap_vk_image(device, img, [w, h], wgpu_fmt)).collect();
            let (color_tex, color_view, color_gamma, msaa_view, depth_view) = make_eye_targets(device, [w, h], wgpu_fmt, samples);
            Ok(EyeSwapchain { handle, size: [w, h], textures, color_tex, color_view, color_gamma, msaa_view, depth_view, acquired: None })
        };

        let left = make_eye(&view_configs[0])?;
        let right = make_eye(&view_configs[1])?;
        let actions = create_actions(&bridge.xr_instance, &session).ok();

        Ok(OpenXrHost {
            xr_instance: bridge.xr_instance.clone(),
            session,
            frame_waiter,
            frame_stream,
            stage,
            head_space,
            actions,
            swapchains: [left, right],
            format: wgpu_fmt,
            samples,
            state: xr::SessionState::IDLE,
            session_running: false,
            session_exited: false,
            event_buf: xr::EventDataBuffer::new(),
            last_frame_state: None,
            last_views: Vec::new(),
            started: Instant::now(),
        })
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn eye_size(&self) -> [u32; 2] {
        self.swapchains[0].size
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }

    fn poll_events(&mut self) -> bool {
        let mut recentered = false;
        while let Ok(Some(ev)) = self.xr_instance.poll_event(&mut self.event_buf) {
            match ev {
                xr::Event::SessionStateChanged(e) => {
                    self.state = e.state();
                    match self.state {
                        xr::SessionState::READY => {
                            if self.session.begin(VIEW_TYPE).is_ok() {
                                self.session_running = true;
                            }
                        }
                        xr::SessionState::STOPPING => {
                            let _ = self.session.end();
                            self.session_running = false;
                        }
                        xr::SessionState::EXITING | xr::SessionState::LOSS_PENDING => {
                            self.session_running = false;
                            self.session_exited = true;
                        }
                        _ => {}
                    }
                }
                xr::Event::ReferenceSpaceChangePending(_) => {
                    recentered = true;
                }
                xr::Event::InstanceLossPending(_) => {
                    self.session_running = false;
                    self.session_exited = true;
                }
                _ => {}
            }
        }
        recentered
    }

    fn read_hands(&self, time: xr::Time, cal: Calibration) -> XrHands {
        let Some(act) = &self.actions else { return XrHands::default() };
        if self.state != xr::SessionState::FOCUSED {
            return XrHands::default();
        }
        let _ = self.session.sync_actions(&[xr::ActiveActionSet::new(&act.set)]);
        let read_hand = |path: xr::Path, grip: &xr::Space, aim: &xr::Space| -> Option<XrHand> {
            let stick_s = act.stick.state(&self.session, path).ok();
            let trig_s = act.trigger.state(&self.session, path).ok();
            let grip_loc = grip.locate(&self.stage, time).ok();
            let aim_loc = aim.locate(&self.stage, time).ok();
            let active = stick_s.as_ref().is_some_and(|s| s.is_active)
                || trig_s.as_ref().is_some_and(|s| s.is_active)
                || grip_loc.as_ref().is_some_and(|l| l.location_flags.contains(xr::SpaceLocationFlags::POSITION_VALID));
            if !active {
                return None;
            }
            let stick = stick_s.map(|s| [s.current_state.x as f64, -(s.current_state.y as f64)]).unwrap_or([0.0; 2]);
            let trigger = trig_s.map(|s| s.current_state as f64).unwrap_or(0.0);
            let squeeze = act.squeeze.state(&self.session, path).ok().map(|s| s.current_state as f64).unwrap_or(0.0);
            let stick_pressed = act.stick_click.state(&self.session, path).ok().is_some_and(|s| s.current_state);
            let face_low = act.face_low.state(&self.session, path).ok().is_some_and(|s| s.current_state);
            let face_high = act.face_high.state(&self.session, path).ok().is_some_and(|s| s.current_state);
            let position = grip_loc
                .filter(|l| l.location_flags.contains(xr::SpaceLocationFlags::POSITION_VALID))
                .map(|l| tracking_to_seat_metres(cal, [l.pose.position.x as f64, l.pose.position.y as f64, l.pose.position.z as f64]));
            let (aim_origin, aim_dir) = aim_loc
                .filter(|l| l.location_flags.contains(xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID))
                .map(|l| {
                    let o = tracking_to_seat_metres(cal, [l.pose.position.x as f64, l.pose.position.y as f64, l.pose.position.z as f64]);
                    let q = [l.pose.orientation.x as f64, l.pose.orientation.y as f64, l.pose.orientation.z as f64, l.pose.orientation.w as f64];
                    let d = tracking_dir_to_seat(cal, omc_rules::vr::pose::quat_rotate(q, [0.0, 0.0, -1.0]));
                    (Some(o), Some(d))
                })
                .unwrap_or((None, None));
            Some(XrHand {
                trigger,
                trigger_pressed: trigger > 0.75,
                squeeze,
                squeeze_pressed: squeeze > 0.75,
                stick,
                stick_pressed,
                face_low,
                face_high,
                position,
                aim_origin,
                aim_dir,
            })
        };
        XrHands {
            left: read_hand(act.left_path, &act.left_grip, &act.left_aim),
            right: read_hand(act.right_path, &act.right_grip, &act.right_aim),
        }
    }

    pub fn begin_frame(&mut self, cal: Calibration) -> XrFrameState {
        let recentered = self.poll_events();
        if !self.session_running {
            return XrFrameState {
                recentered,
                session_running: false,
                session_exited: self.session_exited,
                display_time_s: self.started.elapsed().as_secs_f64(),
                ..Default::default()
            };
        }
        let fs = match self.frame_waiter.wait() {
            Ok(fs) => fs,
            Err(_) => {
                return XrFrameState {
                    recentered,
                    session_running: self.session_running,
                    session_exited: self.session_exited,
                    display_time_s: self.started.elapsed().as_secs_f64(),
                    ..Default::default()
                };
            }
        };
        // The runtime may use the game's queue here (`queue_gate`).
        let _ = {
            let _queue = crate::queue_gate::hold();
            self.frame_stream.begin()
        };
        self.last_frame_state = Some(fs);

        let mut eyes = [XrEyePose::default(); 2];
        let mut head_pos_m = [0.0f32; 3];
        let mut head_quat = [0.0f32, 0.0, 0.0, 1.0];
        let mut tracked = false;
        if let Ok((flags, views)) = self.session.locate_views(VIEW_TYPE, fs.predicted_display_time, &self.stage) {
            if views.len() >= 2 {
                tracked = flags.contains(xr::ViewStateFlags::ORIENTATION_VALID);
                for i in 0..2 {
                    let v = views[i];
                    eyes[i] = XrEyePose {
                        pos_m: [v.pose.position.x, v.pose.position.y, v.pose.position.z],
                        quat: [v.pose.orientation.x, v.pose.orientation.y, v.pose.orientation.z, v.pose.orientation.w],
                        fov: XrFov {
                            angle_left: v.fov.angle_left,
                            angle_right: v.fov.angle_right,
                            angle_up: v.fov.angle_up,
                            angle_down: v.fov.angle_down,
                        },
                    };
                }
                head_pos_m = [
                    0.5 * (eyes[0].pos_m[0] + eyes[1].pos_m[0]),
                    0.5 * (eyes[0].pos_m[1] + eyes[1].pos_m[1]),
                    0.5 * (eyes[0].pos_m[2] + eyes[1].pos_m[2]),
                ];
                head_quat = eyes[0].quat;
            }
            self.last_views = views;
        }
        if let Ok(loc) = self.head_space.locate(&self.stage, fs.predicted_display_time) {
            if loc.location_flags.contains(xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID) {
                head_pos_m = [loc.pose.position.x, loc.pose.position.y, loc.pose.position.z];
                head_quat = [loc.pose.orientation.x, loc.pose.orientation.y, loc.pose.orientation.z, loc.pose.orientation.w];
                tracked = true;
            }
        }
        let hands = self.read_hands(fs.predicted_display_time, cal);

        XrFrameState {
            head_pos_m,
            head_quat,
            eyes,
            hands,
            should_render: fs.should_render,
            tracked,
            recentered,
            session_running: true,
            session_exited: self.session_exited,
            display_time_s: self.started.elapsed().as_secs_f64(),
        }
    }

    /// Acquires and waits for both eyes' swapchain images, only inside a frame the runtime began and asked to be drawn
    /// (`xrBeginFrame`, `shouldRender`): `end_frame` releases them, and needs that frame. Acquired outside one (before
    /// the session runs, or after `xrWaitFrame` failed) they were never released, and each eye's swapchain went on
    /// handing the compositor images out of step with the ones drawn. False when there is nothing to draw, or an image
    /// could not be had; `end_frame` then releases those acquired.
    pub fn acquire(&mut self) -> bool {
        if !self.last_frame_state.as_ref().is_some_and(|fs| fs.should_render) {
            return false;
        }
        for sc in &mut self.swapchains {
            if sc.acquired.is_some() {
                continue;
            }
            let Ok(idx) = ({
                let _queue = crate::queue_gate::hold();
                sc.handle.acquire_image()
            }) else {
                return false;
            };
            // An image is released only once waited for: one that cannot be is a lost session, which ends the headset.
            if sc.handle.wait_image(xr::Duration::INFINITE).is_err() {
                return false;
            }
            sc.acquired = Some(idx);
        }
        true
    }

    /// The eyes' render targets, drawn and then copied into the images `acquire` acquired.
    pub(crate) fn eye_targets(&self) -> [crate::xr::EyeViews<'_>; 2] {
        let [left, right] = &self.swapchains;
        fn eye_ref(sc: &EyeSwapchain) -> crate::xr::EyeViews<'_> {
            match &sc.msaa_view {
                Some((msaa, msaa_gamma)) => crate::xr::EyeViews {
                    color: msaa,
                    resolve: Some(&sc.color_view),
                    gamma: msaa_gamma,
                    resolve_gamma: Some(&sc.color_gamma),
                    depth: &sc.depth_view,
                    size: sc.size,
                },
                None => crate::xr::EyeViews {
                    color: &sc.color_view,
                    resolve: None,
                    gamma: &sc.color_gamma,
                    resolve_gamma: None,
                    depth: &sc.depth_view,
                    size: sc.size,
                },
            }
        }
        [eye_ref(left), eye_ref(right)]
    }

    /// Copies both resolved eye textures into the acquired OpenXR swapchain images, and leaves those in the layout
    /// OpenXR takes a released image in (colour attachment, XR_KHR_vulkan_enable).
    pub fn copy_to_swapchains(&self, encoder: &mut wgpu::CommandEncoder) {
        for sc in &self.swapchains {
            let Some(idx) = sc.acquired else { continue };
            let Some(dst) = sc.textures.get(idx as usize) else { continue };
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { texture: &sc.color_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyTextureInfo { texture: dst, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: sc.size[0], height: sc.size[1], depth_or_array_layers: 1 },
            );
            encoder.transition_resources(std::iter::empty(), std::iter::once(wgpu::TextureTransition { texture: dst, selector: None, state: wgpu::TextureUses::COLOR_TARGET }));
        }
    }

    /// The resolved eye texture views for the desktop companion mirror pass.
    pub fn resolved_views(&self) -> [&wgpu::TextureView; 2] {
        [&self.swapchains[0].color_view, &self.swapchains[1].color_view]
    }

    /// Releases acquired swapchain images and submits the stereo projection layer to the OpenXR runtime.
    pub fn end_frame(&mut self, submitted_eyes: bool) {
        for sc in &mut self.swapchains {
            if sc.acquired.take().is_some() {
                let _queue = crate::queue_gate::hold();
                let _ = sc.handle.release_image();
            }
        }
        let Some(fs) = self.last_frame_state.take() else { return };
        if submitted_eyes && fs.should_render && self.last_views.len() >= 2 {
            let proj_views: Vec<xr::CompositionLayerProjectionView<xr::Vulkan>> = (0..2)
                .map(|i| {
                    let sc = &self.swapchains[i];
                    xr::CompositionLayerProjectionView::new()
                        .pose(self.last_views[i].pose)
                        .fov(self.last_views[i].fov)
                        .sub_image(
                            xr::SwapchainSubImage::new()
                                .swapchain(&sc.handle)
                                .image_array_index(0)
                                .image_rect(xr::Rect2Di {
                                    offset: xr::Offset2Di { x: 0, y: 0 },
                                    extent: xr::Extent2Di { width: sc.size[0] as i32, height: sc.size[1] as i32 },
                                }),
                        )
                })
                .collect();
            let layer = xr::CompositionLayerProjection::new().space(&self.stage).views(&proj_views);
            let _queue = crate::queue_gate::hold();
            let _ = self.frame_stream.end(fs.predicted_display_time, xr::EnvironmentBlendMode::OPAQUE, &[&layer]);
        } else {
            let _queue = crate::queue_gate::hold();
            let _ = self.frame_stream.end(fs.predicted_display_time, xr::EnvironmentBlendMode::OPAQUE, &[]);
        }
    }

    pub fn apply_haptic(&mut self, h: XrHaptic) {
        let Some(act) = &self.actions else { return };
        if self.state != xr::SessionState::FOCUSED {
            return;
        }
        let path = if h.right { act.right_path } else { act.left_path };
        let ev = xr::HapticVibration::new()
            .amplitude(h.amplitude.clamp(0.0, 1.0))
            .duration(xr::Duration::from_nanos((h.duration_ms.max(1.0) * 1e6) as i64))
            .frequency(if h.frequency_hz > 0.0 { h.frequency_hz } else { xr::FREQUENCY_UNSPECIFIED });
        let _ = act.haptic.apply_feedback(&self.session, path, &ev);
    }
}

impl Drop for OpenXrHost {
    fn drop(&mut self) {
        if self.session_running {
            let _ = self.session.end();
        }
    }
}
