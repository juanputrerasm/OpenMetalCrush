//! The extension modes in the renderer (OpenMTM2 `src/render/extensions/loader.js`, race.js's `ghostTruck`): the
//! extension scene's pipelines built as the race loads, only those its mode draws, and each frame's meshes, sprites and
//! arrow sent to the GPU. The draws are in `Renderer::render`: the solid meshes after the tire debris, then Time
//! Attack's ghost, the glass and the smoke, and the arrow last, over everything; the trucks' looks and the loose tires
//! with the trucks (`RaceDraw::truck_looks`, `loose_tires`).

use super::Renderer;
use crate::extensions::gpu::{ExtensionFrame, ExtensionGpu, Needs};

impl Renderer {
    /// Makes the extension scene's pipelines for the loaded track (`createExtensionScene`), only what `needs` asks; a race
    /// without a mode that draws builds none. Called as the race loads, after `load_track`.
    pub fn load_extension_scene(&mut self, needs: Needs) {
        self.extension = None;
        if !needs.any() || self.track.is_none() {
            return;
        }
        let key = &self.pipelines.set.key;
        let defines = self.visuals.defines();
        match ExtensionGpu::new(&self.device, &mut self.shaders, &self.pipelines.view_layout, &self.pipelines.world_layout, &defines, &key.defines, key.format, key.samples, needs) {
            Ok(mut g) => {
                g.write_meshes(&self.queue);
                self.extension = Some(g);
            }
            Err(e) => eprintln!("extension scene: {e}"),
        }
    }

    /// The frame of what the mode draws (`f`), for the next `render`.
    pub fn upload_extension_scene(&mut self, f: &ExtensionFrame) {
        if let Some(g) = self.extension.as_mut() {
            g.upload(&self.queue, f);
        }
    }

    /// Whether the race has an extension scene.
    pub fn has_extension_scene(&self) -> bool {
        self.extension.is_some()
    }
}
