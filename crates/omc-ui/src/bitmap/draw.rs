//! What the bitmap menus draw, as plain data: images and tinted quads in window pixels. The app hands it to the
//! renderer's 2D layer (`omc_render::sprites`); this crate never touches the GPU.

use std::sync::Arc;

/// An image the menus draw: RGBA8 sRGB, rows top first. `id` stays the same for the same picture.
#[derive(Clone, Debug)]
pub struct Image {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl Image {
    pub fn new(id: u64, width: u32, height: u32, rgba: Vec<u8>) -> Image {
        Image { id, width, height, rgba: Arc::new(rgba) }
    }
}

/// The flat colour: no image.
pub const SOLID: u64 = 0;

/// One quad: `src` in the image's pixels `[x, y, w, h]`, `dst` in window pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub image: u64,
    pub src: [f32; 4],
    pub dst: [f32; 4],
    pub color: [u8; 4],
    pub smooth: bool,
    /// Turn the sampled image a quarter turn counterclockwise inside dst.
    pub rotate_ccw: bool,
    pub clip: Option<[f32; 4]>,
}

/// A frame of the menus.
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    pub images: Vec<Image>,
    /// Under the world (a backdrop behind a truck preview).
    pub under: Vec<Quad>,
    /// Over everything.
    pub over: Vec<Quad>,
    /// Where the world (a truck preview) shows, window pixels.
    pub world_viewport: Option<[f32; 4]>,
    pub clear: [u8; 3],
    /// Every text written this frame, for the tests to read.
    #[cfg(test)]
    pub texts: Vec<String>,
}

impl DrawList {
    /// The image is drawn this frame: kept on the GPU.
    pub fn use_image(&mut self, image: &Image) {
        if !self.images.iter().any(|i| i.id == image.id) {
            self.images.push(image.clone());
        }
    }
}
