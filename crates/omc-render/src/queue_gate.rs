//! The GPU queue shared with a headset's runtime (OMC only: OpenMTM2's WebXR shares no queue with the browser's
//! runtime). XR_KHR_vulkan_enable lets the runtime use the queue its session was made with inside `xrBeginFrame`,
//! `xrEndFrame`, `xrAcquireSwapchainImage` and `xrReleaseSwapchainImage`, and asks the app to keep every other use of
//! that queue out of those calls. A race loads on a thread of its own while the headset's frames go on
//! (`Renderer::begin_race_load`), so every submission (`submit`) and those four calls (`hold`) take turns here.
//!
//! wgpu 30 reaches the queue by itself only to present the window (the main thread's, as the runtime's calls are), to
//! map a buffer with writes pending, for `on_submitted_work_done`, and as the queue's last handle drops: a race's load
//! does none of these, and its writes wait in wgpu until a submission takes them.

use std::sync::{Mutex, MutexGuard};

static QUEUE: Mutex<()> = Mutex::new(());

/// The queue to this thread alone until the guard is dropped: around a headset runtime's calls that may use it.
pub(crate) fn hold() -> MutexGuard<'static, ()> {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `cmds` submitted to `q`, never while a headset's runtime may be using the queue (`hold`).
pub(crate) fn submit<I: IntoIterator<Item = wgpu::CommandBuffer>>(q: &wgpu::Queue, cmds: I) -> wgpu::SubmissionIndex {
    let cmds: Vec<wgpu::CommandBuffer> = cmds.into_iter().collect();
    let _held = hold();
    q.submit(cmds)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A submission waits while the queue is held, and goes once it is let go.
    #[test]
    fn a_held_queue_keeps_other_threads_out() {
        let held = hold();
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let _g = hold();
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(50)).is_err());
        drop(held);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok());
        t.join().unwrap();
    }
}
