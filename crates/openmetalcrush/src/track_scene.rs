//! The track build's picture as the renderer's scene, ported from what OpenMTM2's `src/render/track-scene.js`
//! (`createTrackWorld`, `createTerrain`, `createGroundBoxes`, `createRoad`, `createModelLibrary`, `placeObjects`,
//! `createWater`, `createSky`, `createBackdrops`, `setStartLights`) and `src/render/truck-object.js`
//! (`createTruckObject`'s parts) make of the asset worker's build at the "Off" preset.
//!
//! The textures are packed into 2D texture arrays by size (render/part-merge.js's texture stacks); a cycling texture's
//! frames take consecutive layers. Also the base look's truck lamps (truck-object.js `createLamps`), Community Patch 4's
//! 3D cockpits (render/cockpit3d.js `createCockpit3d`), the drag tree's face (render/drag-tree-lamps.js) and the drag
//! strip's lines (render/drag-beams.js). Both looks are here: "classic" (unlit ground darkened by the `.LTE`, faceted models,
//! point sampling) and "enhanced" (the default: lit ground and smooth models, filtered textures).

use openphotex::model::bin::mrglmat;
use omc_assets::materials::{MaterialPackSet, PbrImage, SynthesizedPbrMaps};
use omc_assets::render_data::{Mesh, Model, ModelMesh, RenderData, TextureId, TruckRender};
use omc_render::{Beam, CockpitModel, GroundPbrMaps, GroundSlotMap, GroundSlotPbr, Lighting, Material, MeshPart, PbrMaterial, PlacedModel, Placement, SceneMesh, Sky, StartLamp, TextureArray, TextureRef, TextureSet, TrackScene, TruckLamp, TruckModel, TruckRibbons};
use omc_rules::materials::{asset_stem, MapSpace, MaterialQuery, MaterialScope, ResolvedMaterial};
use std::collections::HashMap;

/// The look (Options, Display: `settings.look`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Classic,
    Enhanced,
}

/// Layers an array holds at most (WebGPU's default `maxTextureArrayLayers`).
const MAX_LAYERS: usize = 256;

/// External PBR material layer context passed into `adapt_with_pbr` (None when PBR material layers are off).
pub struct PbrAdapt<'a> {
    pub packs: &'a MaterialPackSet,
    pub track: Option<&'a str>,
}

/// Semantic context for one mesh being adapted into a PBR material.
#[derive(Clone, Copy, Default)]
struct PbrCtx<'a> {
    scope: MaterialScope,
    truck: Option<&'a str>,
    model: Option<&'a str>,
}

/// Cache key deduplicating resolved PBR materials and synthesized maps per unique surface.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PbrCacheKey {
    scope: MaterialScope,
    truck: String,
    model: String,
    tex_stem: String,
    tex_id: Option<TextureId>,
    cp3_normal: Option<TextureId>,
    cp3_ao: Option<TextureId>,
    flags: u8,
    /// A surface model's .SRF type (`ModelMesh::surface`).
    surface: Option<i32>,
}

/// Packs textures into arrays by size.
#[derive(Default)]
struct Packer<'a> {
    arrays: Vec<TextureArray>,
    single: HashMap<TextureId, TextureRef>,
    /// Dedicated classic beam textures for the 60/40 filtered headlights, never the original lens or beacon art.
    filtered_headlight_fuzz: HashMap<(TextureId, usize), TextureRef>,
    runs: HashMap<Vec<TextureId>, TextureRef>,
    /// The layers a model's picture takes in the enhanced look, which get Community Patch 4's mipmaps
    /// (track-scene.js `modelTexture`: `cp4MipChain`).
    cp4_mips: std::collections::BTreeSet<(u32, u32)>,
    /// Packing a backdrop's pictures (`createBackdrops`): sealed copies, in arrays of their own whose V is clamped.
    backdrop: bool,
    backdrop_arrays: std::collections::BTreeSet<u32>,
    backdrop_single: HashMap<TextureId, TextureRef>,
    backdrop_runs: HashMap<Vec<TextureId>, TextureRef>,
    /// The race's sky is mirrored by the reflective Community Patch 3 materials (track-scene.js `setReflectionSky`:
    /// Reflections on, the enhanced look, not over a stadium).
    reflect_sky: bool,
    /// Community Patch 4's `normalStrength` over 100 (track-scene.js `setNormalMapStrength`, 0 to 3).
    normal_strength: f32,
    /// A normal map's or occlusion's layer in an array (`data_layer`), by its texture and the array.
    data_layers: HashMap<(TextureId, u32), u32>,
    /// Active PBR material layer pack set (None when PBR material layers are off).
    pbr: Option<&'a PbrAdapt<'a>>,
    /// Pre-synthesized PBR maps keyed by unique surface, built in parallel with rayon.
    pbr_cache: HashMap<PbrCacheKey, (ResolvedMaterial, SynthesizedPbrMaps)>,
    /// Uploaded PBR sidecar layers `(normal, orm, emissive, cp3_shine_mask)` per `(key, array)`.
    pbr_uploaded: HashMap<(PbrCacheKey, u32), (Option<u32>, Option<u32>, Option<u32>, bool)>,
}

/// The sRGB byte whose reading through an sRGB array gives back `b` (a normal map or occlusion is data, not colour:
/// three.js reads it as `NoColorSpace`).
fn data_byte(b: u8) -> u8 {
    srgb_byte(b as f64 / 255.0)
}

impl<'a> Packer<'a> {
    /// Uploads a `PbrImage` as a layer in `like.array`, resizing bilinearly if needed.
    /// When `linear_data` is true (normal / ORM maps), RGB bytes are pre-encoded via `data_byte` so the sRGB
    /// texture array returns exact linear values in the shader.
    fn pbr_image_layer(&mut self, img: &PbrImage, like: TextureRef, linear_data: bool) -> Option<u32> {
        if img.width == 0 || img.height == 0 || img.rgba.len() != (img.width * img.height * 4) as usize {
            return None;
        }
        let a = self.arrays.get(like.array as usize)?;
        if a.layers.len() >= MAX_LAYERS {
            return None;
        }
        let (w, h) = (a.width as usize, a.height as usize);
        let (tw, th) = (img.width as usize, img.height as usize);
        let lut: [u8; 256] = std::array::from_fn(|i| data_byte(i as u8));
        let mut out = vec![0u8; w * h * 4];
        if w == tw && h == th {
            if linear_data {
                for (dst, src) in out.chunks_exact_mut(4).zip(img.rgba.chunks_exact(4)) {
                    dst[0] = lut[src[0] as usize];
                    dst[1] = lut[src[1] as usize];
                    dst[2] = lut[src[2] as usize];
                    dst[3] = src[3];
                }
            } else {
                out.copy_from_slice(&img.rgba);
            }
        } else {
            for y in 0..h {
                let fy = ((y as f32 + 0.5) * th as f32 / h as f32 - 0.5).max(0.0);
                let (y0, ty) = ((fy.floor() as usize).min(th - 1), fy.fract());
                let y1 = (y0 + 1).min(th - 1);
                for x in 0..w {
                    let fx = ((x as f32 + 0.5) * tw as f32 / w as f32 - 0.5).max(0.0);
                    let (x0, tx) = ((fx.floor() as usize).min(tw - 1), fx.fract());
                    let x1 = (x0 + 1).min(tw - 1);
                    for c in 0..4 {
                        let at = |xx: usize, yy: usize| img.rgba[(yy * tw + xx) * 4 + c] as f32;
                        let v = (at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx) * (1.0 - ty)
                            + (at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx) * ty;
                        let b = v.round().clamp(0.0, 255.0) as u8;
                        out[(y * w + x) * 4 + c] = if linear_data && c < 3 { lut[b as usize] } else { b };
                    }
                }
            }
        }
        let a = &mut self.arrays[like.array as usize];
        let layer = a.layers.len() as u32;
        a.layers.push(out);
        Some(layer)
    }
    /// Community Patch 3's normal map or occlusion (track-scene.js `normalFor`) as a layer of the array its part's
    /// texture is in, `like`: scaled to that array's size (bilinear), its colour stored so the array's sRGB reading gives
    /// the data back. None where the array is full.
    fn data_layer(&mut self, r: &RenderData, id: TextureId, like: TextureRef) -> Option<u32> {
        if let Some(&l) = self.data_layers.get(&(id, like.array)) {
            return Some(l);
        }
        let t = r.textures.get(id).filter(|t| t.width > 0 && t.height > 0 && t.rgba.len() == (t.width * t.height * 4) as usize)?;
        let a = self.arrays.get(like.array as usize)?;
        if a.layers.len() >= MAX_LAYERS {
            return None;
        }
        let (w, h) = (a.width as usize, a.height as usize);
        let (tw, th) = (t.width as usize, t.height as usize);
        let lut: Vec<u8> = (0..=255u8).map(data_byte).collect();
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            let fy = ((y as f32 + 0.5) * th as f32 / h as f32 - 0.5).max(0.0);
            let (y0, ty) = (fy.floor() as usize, fy.fract());
            let y1 = (y0 + 1).min(th - 1);
            for x in 0..w {
                let fx = ((x as f32 + 0.5) * tw as f32 / w as f32 - 0.5).max(0.0);
                let (x0, tx) = (fx.floor() as usize, fx.fract());
                let x1 = (x0 + 1).min(tw - 1);
                let (x0, y0) = (x0.min(tw - 1), y0.min(th - 1));
                for c in 0..4 {
                    let at = |xx: usize, yy: usize| t.rgba[(yy * tw + xx) * 4 + c] as f32;
                    let v = (at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx) * (1.0 - ty) + (at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx) * ty;
                    let b = v.round().clamp(0.0, 255.0) as u8;
                    out[(y * w + x) * 4 + c] = if c == 3 { b } else { lut[b as usize] };
                }
            }
        }
        let a = &mut self.arrays[like.array as usize];
        let layer = a.layers.len() as u32;
        a.layers.push(out);
        self.data_layers.insert((id, like.array), layer);
        Some(layer)
    }

    /// `layers` in consecutive layers of one array of their size (a backdrop's in a backdrop's array).
    fn add(&mut self, w: u32, h: u32, layers: Vec<Vec<u8>>) -> TextureRef {
        let n = layers.len();
        // When PBR material layers are active, keep 3 slots of headroom so diffuse + normal + ORM + emissive stay in one array.
        let headroom = if self.pbr.is_some() && !self.backdrop { 3 } else { 0 };
        let backdrop = self.backdrop;
        let own = |k: usize, arrays: &std::collections::BTreeSet<u32>| arrays.contains(&(k as u32)) == backdrop;
        let k = match self.arrays.iter().enumerate().position(|(k, a)| own(k, &self.backdrop_arrays) && a.width == w && a.height == h && a.layers.len() + n + headroom <= MAX_LAYERS) {
            Some(k) => k,
            None => {
                self.arrays.push(TextureArray { width: w, height: h, layers: Vec::new() });
                if backdrop {
                    self.backdrop_arrays.insert(self.arrays.len() as u32 - 1);
                }
                self.arrays.len() - 1
            }
        };
        let a = &mut self.arrays[k];
        let layer = a.layers.len() as u32;
        a.layers.extend(layers);
        TextureRef { array: k as u32, layer }
    }

    fn texture(&mut self, r: &RenderData, id: TextureId) -> Option<TextureRef> {
        if let Some(t) = if self.backdrop { &self.backdrop_single } else { &self.single }.get(&id) {
            return Some(*t);
        }
        let t = r.textures.get(id)?;
        if t.width == 0 || t.height == 0 || t.rgba.len() != (t.width * t.height * 4) as usize {
            return None;
        }
        let rgba = self.picture(t);
        let at = self.add(t.width, t.height, vec![rgba]);
        if self.backdrop { &mut self.backdrop_single } else { &mut self.single }.insert(id, at);
        Some(at)
    }

    /// Keep the original intensity pattern of a coloured cone, mixing in 40% white in linear light.
    /// Cache a separate texture variant so a roof lamp, beacon or lens using the same art is unaffected.
    fn filtered_headlight_texture(&mut self, r: &RenderData, id: TextureId, channel: usize) -> Option<TextureRef> {
        if let Some(at) = self.filtered_headlight_fuzz.get(&(id, channel)) {
            return Some(*at);
        }
        let t = r.textures.get(id)?;
        if t.width == 0 || t.height == 0 || t.rgba.len() != (t.width * t.height * 4) as usize {
            return None;
        }
        let rgba = filtered_headlight_pixels(&t.rgba, channel);
        let at = self.add(t.width, t.height, vec![rgba]);
        self.filtered_headlight_fuzz.insert((id, channel), at);
        Some(at)
    }

    /// A texture's pixels as this packing draws them: a backdrop's see-through picture sealed (track-scene.js
    /// `createBackdrops`), the game's keyed RAW art bled (`bleedCutout`), an HD picture's panels sealed (`sealPanels`).
    fn picture(&self, t: &omc_assets::render_data::Texture) -> Vec<u8> {
        let mut rgba = t.rgba.clone();
        if self.backdrop && rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255) {
            if t.source == omc_assets::render_data::ArtSource::Raw {
                bleed_cutout(&mut rgba, t.width as usize, t.height as usize, 3);
            } else {
                seal_panels(&mut rgba, t.width as usize, t.height as usize, 3);
            }
        }
        rgba
    }

    /// A texture cycle's frames, when every frame is loaded and of one size.
    fn cycle(&mut self, r: &RenderData, frames: &[Option<TextureId>]) -> Option<(TextureRef, u8)> {
        let ids: Vec<TextureId> = frames.iter().copied().collect::<Option<Vec<_>>>()?;
        if ids.len() < 2 || ids.len() > 31 {
            return None;
        }
        if let Some(t) = if self.backdrop { &self.backdrop_runs } else { &self.runs }.get(&ids) {
            return Some((*t, ids.len() as u8));
        }
        let first = r.textures.get(ids[0])?;
        let (w, h) = (first.width, first.height);
        let mut layers = Vec::with_capacity(ids.len());
        for &id in &ids {
            let t = r.textures.get(id)?;
            if t.width != w || t.height != h || t.rgba.len() != (w * h * 4) as usize {
                return None;
            }
            layers.push(self.picture(t));
        }
        let at = self.add(w, h, layers);
        if self.backdrop { &mut self.backdrop_runs } else { &mut self.runs }.insert(ids.clone(), at);
        Some((at, ids.len() as u8))
    }
}

/// Give the see-through texels of a cut-out picture the colour of the picture beside them, `passes` texels out; what is
/// see-through stays so, and the picture repeats, so its edges are neighbours (OpenMTM2 `src/game/cutouts.js`
/// `bleedCutout`).
fn bleed_cutout(rgba: &mut [u8], width: usize, height: usize, passes: usize) {
    let mut solid: Vec<bool> = rgba.as_chunks::<4>().0.iter().map(|p| p[3] >= 128).collect();
    for _ in 0..passes {
        let mut next = solid.clone();
        for y in 0..height {
            for x in 0..width {
                let at = y * width + x;
                if solid[at] {
                    continue;
                }
                let (mut sum, mut n) = ([0u32; 3], 0u32);
                for dy in [height - 1, 0, 1] {
                    for dx in [width - 1, 0, 1] {
                        let o = ((y + dy) % height) * width + (x + dx) % width;
                        if solid[o] {
                            (0..3).for_each(|c| sum[c] += rgba[o * 4 + c] as u32);
                            n += 1;
                        }
                    }
                }
                if n > 0 {
                    (0..3).for_each(|c| rgba[at * 4 + c] = ((sum[c] as f64 / n as f64).round()) as u8);
                    next[at] = true;
                }
            }
        }
        solid = next;
    }
}

/// An HD backdrop picture's panels sealed: the see-through texels within `reach` of a solid one take its colour and
/// become solid, so filtering at the edge of a face reads the panel and not the ring round it, and two faces that meet
/// show no line of sky between them (OpenMTM2 `src/render/track-scene.js` `sealPanels`). The picture's edges are not
/// neighbours here.
fn seal_panels(rgba: &mut [u8], width: usize, height: usize, reach: usize) {
    let mut solid: Vec<bool> = rgba.as_chunks::<4>().0.iter().map(|p| p[3] >= 250).collect();
    for _ in 0..reach {
        let mut next = solid.clone();
        for y in 0..height {
            for x in 0..width {
                let at = y * width + x;
                if solid[at] {
                    continue;
                }
                let (mut sum, mut n) = ([0u32; 3], 0u32);
                for oy in y.saturating_sub(1)..(y + 2).min(height) {
                    for ox in x.saturating_sub(1)..(x + 2).min(width) {
                        let o = oy * width + ox;
                        if solid[o] {
                            (0..3).for_each(|c| sum[c] += rgba[o * 4 + c] as u32);
                            n += 1;
                        }
                    }
                }
                if n > 0 {
                    // Uint8Array stores truncate.
                    (0..3).for_each(|c| rgba[at * 4 + c] = (sum[c] / n) as u8);
                    rgba[at * 4 + 3] = 255;
                    next[at] = true;
                }
            }
        }
        solid = next;
    }
}

fn rgb(c: u32) -> [u8; 4] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
}

/// The start lights' lamps by their texture (track-scene.js `LAMPS`).
fn lamp_of(texture: &str) -> Option<StartLamp> {
    let stem = texture.to_uppercase();
    let stem = stem.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = stem.split('.').next().unwrap_or("");
    match stem {
        "STRTRED" => Some(StartLamp::Red),
        "STRTGRN" => Some(StartLamp::Green),
        _ => None,
    }
}

/// A linear 0 to 1 colour channel as an sRGB byte (three.js `new Color(r, g, b)` takes linear values; `Material::color`
/// is sRGB).
fn srgb_byte(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// A model mesh's material (track-scene.js `modelMaterial`). Without a Community Patch 3 record: Lambert, faceted in the
/// classic look; a flat-coloured part in its colour, grey without one; emissive faces unlit. With one (MRGL_MATERIAL),
/// as the record says: LIT off draws unshaded, ALPHATEST (or TEXSOLID) cuts out at half or at ALPHAREF, BLEND blends
/// (not with TEXSOLID, whose glass is a second part: `texsolid_glass`) at the base alpha, TWOSIDED draws both sides,
/// TINT colours the texture, ADDITIVE adds, NOZWRITE leaves depth alone, and EMISSIVE adds its light to a lit face.
/// Not ported: the record's specular power (a shiny facet's highlight), reflectivity and Fresnel term, which OMC's
/// world shader has no light for.
fn pbr_cache_key(ctx: PbrCtx<'_>, m: &ModelMesh) -> PbrCacheKey {
    let flags = (m.cutout as u8)
        | ((m.blended as u8) << 1)
        | ((m.shiny as u8) << 2)
        | (((m.translucency > 0.0) as u8) << 3);
    PbrCacheKey {
        scope: ctx.scope,
        truck: ctx.truck.map(asset_stem).unwrap_or_default(),
        model: ctx.model.map(asset_stem).unwrap_or_default(),
        tex_stem: asset_stem(&m.texture_name),
        tex_id: m.texture,
        cp3_normal: m.normal_texture,
        cp3_ao: m.ao_texture,
        flags,
        surface: m.surface,
    }
}

/// Resolves and packs a `PbrMaterial` for `m` when PBR material layers are active.
fn build_pbr_material(
    p: &mut Packer<'_>,
    r: &RenderData,
    m: &ModelMesh,
    ctx: PbrCtx<'_>,
    texture: Option<TextureRef>,
    rec: Option<&openphotex::model::bin::BinMaterial>,
    blended: bool,
) -> Option<PbrMaterial> {
    let pbr = p.pbr?;
    let key = pbr_cache_key(ctx, m);
    let resolved = if let Some((res, _)) = p.pbr_cache.get(&key) {
        res.clone()
    } else {
        let res = pbr.packs.stack.resolve(&omc_assets::materials::mesh_query(ctx.scope, pbr.track, ctx.truck, ctx.model, m));
        let diff = m.texture.and_then(|id| r.textures.get(id)).map(|t| (t.width, t.height, t.rgba.as_slice()));
        let cp3_n = m.normal_texture.and_then(|id| r.textures.get(id)).map(|t| (t.width, t.height, t.rgba.as_slice()));
        let cp3_ao = m.ao_texture.and_then(|id| r.textures.get(id)).map(|t| (t.width, t.height, t.rgba.as_slice()));
        let maps = pbr.packs.build_pbr_maps(&key.tex_stem, diff, &res, cp3_n, cp3_ao);
        p.pbr_cache.insert(key.clone(), (res.clone(), maps));
        res
    };

    let (normal_layer, orm_layer, emissive_layer, cp3_shine_mask) = if let Some(t) = texture {
        let upload_key = (key.clone(), t.array);
        if let Some(&layers) = p.pbr_uploaded.get(&upload_key) {
            layers
        } else {
            let maps = p.pbr_cache.get(&key).map(|(_, maps)| maps.clone()).unwrap_or_default();
            let nl = maps.normal.as_ref().and_then(|img| p.pbr_image_layer(img, t, true));
            let ol = maps.orm.as_ref().and_then(|img| p.pbr_image_layer(img, t, true));
            let el = maps.emissive.as_ref().and_then(|img| p.pbr_image_layer(img, t, false));
            let res_layers = (nl, ol, el, maps.has_cp3_shine_mask);
            p.pbr_uploaded.insert(upload_key, res_layers);
            res_layers
        }
    } else {
        (None, None, None, false)
    };

    let mut roughness = resolved.roughness;
    let mut normal_scale = resolved.normal_strength * m.normal_strength.unwrap_or(1.0) * p.normal_strength;
    let mut fresnel_alpha = None;
    let mut env_boost = 1.0f32;
    if let Some(rec) = rec {
        if rec.spec_power > 0.5 && orm_layer.is_none() {
            roughness = (2.0 / (rec.spec_power as f32 + 2.0)).sqrt().clamp(0.06, 0.96);
        }
        if rec.reflectivity > 0.05 {
            env_boost = (1.0 + rec.reflectivity.clamp(0.0, 0.8) as f32 * 0.65).min(1.6);
        }
        if blended && rec.fresnel_strength > 0.0 {
            fresnel_alpha = Some((rec.fresnel_bias.clamp(0.0, 1.0) as f32, rec.fresnel_strength as f32));
        }
        if m.normal_strength.is_none() && m.normal_texture.is_some() {
            normal_scale = p.normal_strength;
        }
    }

    Some(PbrMaterial {
        normal_layer,
        orm_layer,
        emissive_layer,
        roughness,
        metallic: resolved.metallic,
        clearcoat: resolved.clearcoat,
        clearcoat_roughness: resolved.clearcoat_roughness,
        normal_scale,
        ao_strength: resolved.ao_strength,
        f0_dielectric: resolved.dielectric_f0(),
        emissive_color: resolved.emissive_color,
        emissive_strength: resolved.emissive_strength,
        emissive_night_only: resolved.emissive_night_only,
        wet_roughness: resolved.wet_roughness,
        wet_darken: resolved.wet_darken,
        cp3_shine_mask,
        fresnel_alpha,
        env_boost,
    })
}

#[cfg(test)]
fn model_material(p: &mut Packer<'_>, r: &RenderData, m: &ModelMesh, look: Look) -> Material {
    model_material_ctx(p, r, m, look, PbrCtx { scope: MaterialScope::TrackModel, ..Default::default() })
}

fn model_material_ctx(p: &mut Packer<'_>, r: &RenderData, m: &ModelMesh, look: Look, ctx: PbrCtx<'_>) -> Material {
    let (texture, frames) = match p.cycle(r, &m.frame_textures) {
        Some((t, n)) => (Some(t), n),
        None => (m.texture.and_then(|id| p.texture(r, id)), 1),
    };
    // In the enhanced look a model's see-through picture takes Community Patch 4's mipmaps (`modelTexture`).
    if let (Some(t), true) = (texture, look != Look::Classic) {
        p.cp4_mips.extend((t.layer..t.layer + frames.max(1) as u32).map(|l| (t.array, l)));
    }
    let lit = if look == Look::Classic { Lighting::Flat } else { Lighting::Smooth };
    // A scenery part whose texture runs through a cycle glows (`fullBright`), as Community Patch 4 draws it: at its own
    // brightness in every weather, pitch black included. The part alone, not its model, and not with a material record.
    let full_bright = frames > 1 && m.material.is_none() && m.opacity.is_none() && ctx.scope == MaterialScope::TrackModel;
    let plain = Material {
        texture,
        color: if texture.is_some() { [255; 4] } else { rgb(m.color.unwrap_or(0x808080)) },
        cutout: m.cutout,
        double_sided: m.double_sided,
        lamp: lamp_of(&m.texture_name),
        blended: m.blended,
        lighting: if m.emissive || full_bright { Lighting::Unlit } else { lit },
        depth_bias: false,
        frames,
        frame_seconds: m.frame_seconds,
        weather_shade: false,
        // Foliage (`foliage`): a leaf or a blade of grass lit from behind, in sixteenths.
        translucency: (m.translucency * 16.0).round().clamp(0.0, 16.0) as u8,
        ..Default::default()
    };
    // A part drawn at an opacity (the helicopter's rotors) blends by it; its keyed texels, at none, are left out by that
    // alone (`modelMaterial` `faint`).
    if let (Some(o), None) = (m.opacity, &m.material) {
        return Material { color: [plain.color[0], plain.color[1], plain.color[2], (o * 255.0).round() as u8], cutout: false, blended: true, ..plain };
    }
    let use_pbr = p.pbr.is_some() && look != Look::Classic && !p.backdrop;
    let Some(rec) = &m.material else {
        if use_pbr && plain.lighting != Lighting::Unlit {
            let pbr = build_pbr_material(p, r, m, ctx, texture, None, m.blended);
            return Material { pbr, ..plain };
        }
        // Community Patch 3's normal map and occlusion, in the part's own array (`normalFor`).
        let normal_layer = m.normal_texture.zip(texture).and_then(|(n, t)| p.data_layer(r, n, t));
        let ao_layer = m.ao_texture.zip(texture).and_then(|(n, t)| p.data_layer(r, n, t));
        // Lambert with the normal map and occlusion; shiny only with Community Patch 3 art (a shiny facet with its normal
        // map) in the enhanced look, at `CP3_SHINE` to the power 32.
        let cp3 = (normal_layer.is_some() || ao_layer.is_some()).then(|| omc_render::Cp3 {
            normal_layer,
            normal_scale: p.normal_strength,
            ao_layer,
            specular: if m.shiny && look != Look::Classic && normal_layer.is_some() { omc_render::Specular::Shine } else { omc_render::Specular::None },
            shininess: 32.0,
            ..Default::default()
        });
        return Material { cp3: cp3.filter(|_| plain.lighting != Lighting::Unlit), ..plain };
    };
    let f = rec.flags;
    let alpha_tested = f & (mrglmat::ALPHATEST | mrglmat::TEXSOLID) != 0;
    // TEXSOLID's glass is a second part (`texsolid_glass`); a plain ALPHATEST with BLEND blends what it keeps.
    let blended = f & mrglmat::BLEND != 0 && f & mrglmat::TEXSOLID == 0;
    let alpha_test = if !alpha_tested {
        0.0
    } else if f & mrglmat::ALPHAREF != 0 {
        (rec.alpha_ref as f64 / 255.0).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let tint = if f & mrglmat::TINT != 0 { rec.tint } else { [1.0; 3] };
    // The tint colours a texture; a flat-coloured face keeps its colour.
    let color = if texture.is_some() { tint.map(srgb_byte) } else { [plain.color[0], plain.color[1], plain.color[2]] };
    let lit_record = f & mrglmat::LIT != 0;
    let (cp3, pbr) = if use_pbr && lit_record {
        (None, build_pbr_material(p, r, m, ctx, texture, Some(rec), blended))
    } else {
        let normal_layer = m.normal_texture.zip(texture).and_then(|(n, t)| p.data_layer(r, n, t));
        let ao_layer = m.ao_texture.zip(texture).and_then(|(n, t)| p.data_layer(r, n, t));
        let cp3 = lit_record.then(|| omc_render::Cp3 {
            normal_layer,
            normal_scale: m.normal_strength.unwrap_or(1.0) * p.normal_strength,
            ao_layer,
            specular: if m.shiny && look != Look::Classic { omc_render::Specular::Shine } else { omc_render::Specular::Black },
            shininess: if rec.spec_power > 0.5 { rec.spec_power as f32 } else { 32.0 },
            reflectivity: if p.reflect_sky && rec.reflectivity.clamp(0.0, 1.0) > 0.01 { rec.reflectivity.clamp(0.0, 0.8) as f32 } else { 0.0 },
            fresnel: (rec.fresnel_strength > 0.0 && look != Look::Classic).then(|| (rec.fresnel_bias.clamp(0.0, 1.0) as f32, rec.fresnel_strength as f32)),
            fresnel_alpha: blended,
        });
        (cp3, None)
    };
    Material {
        color: [color[0], color[1], color[2], if blended { (rec.base_alpha.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 255 }],
        cutout: alpha_test > 0.0,
        // Half is the default (0); another alpha test in sixteenths.
        alpha_ref: if (alpha_test - 0.5).abs() < 1e-9 { 0 } else { (alpha_test * 16.0).round().clamp(1.0, 15.0) as u8 },
        blended,
        additive: f & mrglmat::ADDITIVE != 0,
        depth_write: Some((alpha_tested && !blended) || f & mrglmat::NOZWRITE == 0),
        // LIT off is three.js's MeshBasicMaterial: unshaded.
        lighting: if lit_record { lit } else { Lighting::Unlit },
        // A lit record's EMISSIVE: white at the record's intensity (`emissiveIntensity`), in fifteenths.
        emissive: if lit_record && f & mrglmat::EMISSIVE != 0 { (rec.emissive.clamp(0.0, 1.0) * 15.0).round() as u8 } else { 0 },
        cp3,
        pbr,
        ..plain
    }
}

/// A TEXSOLID ("Mesh") material's glass (track-scene.js `createModelLibrary`): drawn again over the whole face, tinted
/// (the record's TINT, else a pale blue) and see-through (its base alpha within 0.15 to 0.6), lit, without its texture
/// and without writing depth, after the solid texels (`modelMaterial`'s alpha-tested part): Phong at three.js's default
/// specular, and the sky at 0.35 where it is mirrored.
fn texsolid_glass(p: &Packer<'_>, m: &ModelMesh, look: Look) -> Option<Material> {
    let rec = m.material.as_ref().filter(|r| r.flags & mrglmat::TEXSOLID != 0)?;
    let tint = if rec.flags & mrglmat::TINT != 0 { rec.tint } else { [0.85, 0.9, 1.0] };
    let [r, g, b] = tint.map(srgb_byte);
    Some(Material {
        color: [r, g, b, (rec.base_alpha.clamp(0.15, 0.6) * 255.0).round() as u8],
        double_sided: rec.flags & mrglmat::TWOSIDED != 0,
        blended: true,
        depth_write: Some(false),
        lighting: if look == Look::Classic { Lighting::Flat } else { Lighting::Smooth },
        cp3: Some(omc_render::Cp3 {
            specular: omc_render::Specular::Glass,
            shininess: rec.spec_power.max(30.0) as f32,
            reflectivity: if p.reflect_sky { 0.35 } else { 0.0 },
            ..Default::default()
        }),
        ..Default::default()
    })
}

/// A texel at least this opaque is solid in a blended part's solid pass (track-scene.js `SOLID_TEXEL`, 0.98), in the
/// alpha test's sixteenths: 15, a test at 0.9375. Departure: the alpha test has four bits (renderer.rs
/// `material_vertex`), so texels from 240 to 249 of 255 are solid here where OpenMTM2 blends them.
const SOLID_TEXEL_SIXTEENTHS: u8 = 15;

/// The solid pass of a blended part without a Community Patch 3 record, a 4x4 Evolution truck's glass and lenses
/// (track-scene.js `createModelLibrary`, EVO2_EXE_ANALYSIS.md 6.6): its GLASSE may hold the roof and pillars too, in
/// opaque art, so its opaque texels are drawn again as a solid that writes depth, and water and dust stay behind the
/// roof; only the see-through texels, which leave depth alone, let them show. The part as `modelMaterial` makes it
/// unblended and not cut out, then alpha tested at `SOLID_TEXEL` (no alpha to coverage in OpenMTM2, which this
/// pipeline key cannot leave out with Natural light's clean edges on).
#[cfg(test)]
fn blended_solid(p: &mut Packer<'_>, r: &RenderData, m: &ModelMesh, look: Look) -> Option<Material> {
    blended_solid_ctx(p, r, m, look, PbrCtx { scope: MaterialScope::TrackModel, ..Default::default() })
}

fn blended_solid_ctx(p: &mut Packer<'_>, r: &RenderData, m: &ModelMesh, look: Look, ctx: PbrCtx<'_>) -> Option<Material> {
    if !m.blended || m.material.is_some() {
        return None;
    }
    let base = model_material_ctx(p, r, m, look, ctx);
    Some(Material { blended: false, cutout: true, alpha_ref: SOLID_TEXEL_SIXTEENTHS, depth_write: None, ..base })
}

/// A model's meshes as one scene mesh, a part each (unindexed triangles, indexed in order). The parts are ordered by
/// how they are drawn, so the renderer joins neighbours that share a texture array and a pipeline into one draw
/// (render/part-merge.js joins a model's parts by texture stack the same way).
fn model_mesh(p: &mut Packer<'_>, r: &RenderData, model: &Model, look: Look) -> SceneMesh {
    model_mesh_ctx(p, r, model, look, PbrCtx { scope: MaterialScope::TrackModel, model: Some(&model.name), ..Default::default() })
}

fn model_mesh_ctx(p: &mut Packer<'_>, r: &RenderData, model: &Model, look: Look, ctx: PbrCtx<'_>) -> SceneMesh {
    model_mesh_ordered_ctx(p, r, model, look, ctx).0
}

/// `model_mesh`, with the model's meshes in the order the scene's mesh holds their vertices (those with none left out).
#[cfg(test)]
fn model_mesh_ordered(p: &mut Packer<'_>, r: &RenderData, model: &Model, look: Look) -> (SceneMesh, Vec<usize>) {
    model_mesh_ordered_ctx(p, r, model, look, PbrCtx { scope: MaterialScope::TrackModel, model: Some(&model.name), ..Default::default() })
}

fn model_mesh_ordered_ctx(p: &mut Packer<'_>, r: &RenderData, model: &Model, look: Look, ctx: PbrCtx<'_>) -> (SceneMesh, Vec<usize>) {
    let mut out = SceneMesh::default();
    let mut order = Vec::new();
    let ctx = PbrCtx { model: ctx.model.or(Some(&model.name)), ..ctx };
    let mut meshes: Vec<(Material, &ModelMesh, usize)> = model.meshes.iter().enumerate().map(|(i, m)| (model_material_ctx(p, r, m, look, ctx), m, i)).collect();
    // Each TEXSOLID part's glass, a part of its own over the same triangles (`createModelLibrary`).
    meshes.extend(model.meshes.iter().enumerate().filter_map(|(i, m)| texsolid_glass(p, m, look).map(|g| (g, m, i))));
    // Each blended part's solid texels again, a solid part of its own (`createModelLibrary`, `blended_solid`).
    let solids: Vec<(Material, &ModelMesh, usize)> = model.meshes.iter().enumerate().filter_map(|(i, m)| blended_solid_ctx(p, r, m, look, ctx).map(|s| (s, m, i))).collect();
    meshes.extend(solids);
    meshes.sort_by_key(|(mat, _, _)| (mat.blended, mat.double_sided, mat.depth_bias, mat.texture.map(|t| t.array as i64).unwrap_or(-1)));
    for (material, m, i) in meshes {
        let n = m.positions.len() / 3;
        if n == 0 {
            continue;
        }
        order.push(i);
        let base = out.vertex_count() as u32;
        let first = out.indices.len() as u32;
        out.positions.extend_from_slice(&m.positions[..n * 3]);
        if m.normals.len() >= n * 3 {
            out.normals.extend_from_slice(&m.normals[..n * 3]);
        } else {
            out.normals.extend(std::iter::repeat_n([0.0, 1.0, 0.0], n).flatten());
        }
        if m.uvs.len() >= n * 2 {
            out.uvs.extend_from_slice(&m.uvs[..n * 2]);
        } else {
            out.uvs.resize(out.uvs.len() + n * 2, 0.0);
        }
        out.indices.extend(base..base + n as u32);
        out.parts.push(MeshPart { first_index: first, index_count: n as u32, material });
    }
    (out, order)
}

/// Recognise the stock printed selector rather than assuming every custom cockpit uses the same UV layout.
/// The shader recolours just the active dark ink.
fn mark_printed_selector(cab: &mut SceneMesh, order: &[usize], model: &Model, r: &RenderData) -> bool {
    if !model.name.eq_ignore_ascii_case("_DEFAULT_CP.BIN") { return false; }
    let mut found = false;
    for (part, &i) in cab.parts.iter_mut().zip(order) {
        let m = &model.meshes[i];
        if omc_assets::art::art_stem(&m.texture_name) != "CPD_SHIFT" || part.material.texture.is_none() { continue; }
        // The shipped PNG is 512 square. Do not apply its row coordinates to an unrelated replacement texture.
        if !m.texture.and_then(|id| r.textures.get(id)).is_some_and(|t| t.width == 512 && t.height == 512) { continue; }
        part.material.gear_selector = true;
        found = true;
    }
    found
}

/// The default cab's auxiliary instruments share a 4x4 atlas with non-instrument art.
fn default_atlas_triangle(cab: &SceneMesh, tri: &[u32]) -> (bool, bool) {
    let in_box = |min: [f32; 3], max: [f32; 3]| tri.iter().all(|&i| {
        let xyz = &cab.positions[i as usize * 3..i as usize * 3 + 3];
        (0..3).all(|k| (min[k]..=max[k]).contains(&xyz[k]))
    });
    let tile = |u: usize, v: usize| tri.iter().all(|&i| {
        let uv = &cab.uvs[i as usize * 2..i as usize * 2 + 2];
        let inside = |x: f32, n: usize| ((n as f32 / 4.0)..=((n + 1) as f32 / 4.0)).contains(&x);
        inside(uv[0], u) && inside(uv[1], v)
    });
    // Oil, water, volts, fuel, boost, transmission temperature and line pressure. Some of
    // these tiles are reused elsewhere on the model, so require the actual instrument cluster.
    let gauge = in_box([1.25, 2.0, -2.80], [2.25, 3.35, -2.30])
        && (0..7).any(|i| tile(i % 4, i / 4));
    // In the original cab the switch decal and metal are coplanar (raw Z=755).
    // The later export already places the decal at 754, between the metal at 755
    // and its front bracket at 753. Move only the old one; a whole legacy step
    // would put the old decal on the bracket and the new one in front of it.
    let switch = tile(3, 1) && in_box([-2.22, 2.54, -2.951], [-1.77, 2.91, -2.947]);
    (gauge, switch)
}

/// Split the default atlas only at the instrument boundaries and lift its coplanar switch
/// decals half a legacy vertex step (1/256 foot) towards the driver only on the old export.
/// No POD edits, global depth bias or unrelated materials.
/// Returns flags aligned with parts/order for the lamp-on cab variant.
fn default_cab_details(cab: &mut SceneMesh, order: &mut Vec<usize>, model: &Model, r: &RenderData) -> Vec<bool> {
    let is_atlas = |i: usize| {
        let m = &model.meshes[i];
        model.name.eq_ignore_ascii_case("_DEFAULT_CP.BIN")
            && omc_assets::art::art_stem(&m.texture_name) == "CPD_ATLAS"
            && m.texture.and_then(|id| r.textures.get(id)).is_some_and(|t| t.width == 1024 && t.height == 1024)
    };
    if !order.iter().copied().any(is_atlas) {
        return vec![false; cab.parts.len()];
    }
    let indices = std::mem::take(&mut cab.indices);
    let parts = std::mem::take(&mut cab.parts);
    let original_order = std::mem::take(order);
    let mut auxiliary = Vec::new();
    for (part, i) in parts.into_iter().zip(original_order) {
        let original = &indices[part.first_index as usize..(part.first_index + part.index_count) as usize];
        let mut gauges = Vec::new();
        let first = cab.indices.len() as u32;
        if is_atlas(i) && part.material.texture.is_some() {
            for tri in original.chunks_exact(3) {
                let (gauge, switch) = default_atlas_triangle(cab, tri);
                if switch {
                    // The model converter provides separate vertices for each triangle/pass.
                    // Scene Z is mirrored; the driver's eye is behind these switches, at greater Z.
                    for &v in tri {
                        cab.positions[v as usize * 3 + 2] += 1.0 / 256.0;
                    }
                }
                if gauge { gauges.extend_from_slice(tri); } else { cab.indices.extend_from_slice(tri); }
            }
        } else {
            cab.indices.extend_from_slice(original);
        }
        let count = cab.indices.len() as u32 - first;
        if count > 0 {
            cab.parts.push(MeshPart { first_index: first, index_count: count, ..part });
            order.push(i);
            auxiliary.push(false);
        }
        if !gauges.is_empty() {
            cab.parts.push(MeshPart { first_index: cab.indices.len() as u32, index_count: gauges.len() as u32, ..part });
            cab.indices.extend(gauges);
            order.push(i);
            auxiliary.push(true);
        }
    }
    auxiliary
}

// The default cockpit BINs have magnify 65535 and R22 preserves both low vertex bits.
// Convert scene feet back to their original integer coordinates for exact surface identification.
const CAB_VERTEX_STEP: f32 = 65536.0 / (65535.0 * 256.0);
fn cab_raw_vertex(p: &[f32]) -> [i32; 3] {
    [(p[0] / CAB_VERTEX_STEP).round() as i32, (p[1] / CAB_VERTEX_STEP).round() as i32,
        (-p[2] / CAB_VERTEX_STEP).round() as i32]
}

fn cab_raw_bounds(positions: &[f32], vertices: impl Iterator<Item = u32>) -> ([i32; 3], [i32; 3]) {
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    for v in vertices {
        let raw = cab_raw_vertex(&positions[v as usize * 3..][..3]);
        for k in 0..3 { lo[k] = lo[k].min(raw[k]); hi[k] = hi[k].max(raw[k]); }
    }
    (lo, hi)
}

// Recover continuous physical pieces from this unindexed model. Moving an entire wire or
// bezel rather than an individual face keeps its adjoining edges and smooth normals intact.
fn cab_connected_pieces(positions: &[f32], indices: &[u32]) -> Vec<Vec<u32>> {
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i { p[i] = p[p[i]]; i = p[i]; }
        i
    }
    let mut parents: Vec<_> = (0..indices.len() / 3).collect();
    let mut at = std::collections::HashMap::new();
    for (i, tri) in indices.chunks_exact(3).enumerate() {
        for &v in tri {
            let key = cab_raw_vertex(&positions[v as usize * 3..][..3]);
            if let Some(&j) = at.get(&key) {
                let a = root(&mut parents, i);
                let b = root(&mut parents, j);
                parents[a] = b;
            } else { at.insert(key, i); }
        }
    }
    let mut pieces = std::collections::BTreeMap::<usize, Vec<u32>>::new();
    for (i, tri) in indices.chunks_exact(3).enumerate() {
        pieces.entry(root(&mut parents, i)).or_default().extend_from_slice(tri);
    }
    pieces.into_values().collect()
}

/// The later default cab contains genuine coincident surfaces even at full BIN precision.
/// Keep the source POD untouched, separating only recognised overlapping pieces at load time.
/// No global depth bias, camera near-plane change, light or shadow setting changes.
fn separate_default_cab_surfaces(cab: &mut SceneMesh, order: &[usize], auxiliary: &[bool], model: &Model) {
    if !model.name.eq_ignore_ascii_case("_DEFAULT_CP.BIN") { return; }
    let stem = |i: usize| omc_assets::art::art_stem(&model.meshes[i].texture_name);
    let new_mesh = model.meshes.iter().filter(|m| omc_assets::art::art_stem(&m.texture_name) == "CPD_MESH")
        .map(|m| m.positions.len() / 9).sum::<usize>() == 6810;
    // Matching both the new wire count and all seven actual bezel component bounds protects other exports.
    const NEW_GAUGES: [([i32; 3], [i32; 3]); 7] = [
        ([329,725,665], [427,817,760]), ([408,744,631], [505,833,727]),
        ([483,763,601], [576,845,696]), ([357,599,649], [456,696,748]),
        ([432,620,614], [531,715,713]), ([507,649,591], [593,727,683]),
        ([372,503,636], [474,606,738]),
    ];
    let mut edits: Vec<(Vec<u32>, usize, f32)> = Vec::new();
    let mut bezels = Vec::new();
    let mut recognised = [false; 7];
    let mut dial_count = 0;
    // Raw X and Y are the scene axes; raw Z is mirrored.
    let in_bounds = |lo: [i32; 3], hi: [i32; 3], a: [i32; 3], b: [i32; 3]| {
        (0..3).all(|k| lo[k] >= a[k] && hi[k] <= b[k])
    };
    for (k, (part, &i)) in cab.parts.iter().zip(order).enumerate() {
        let indices = &cab.indices[part.first_index as usize..(part.first_index + part.index_count) as usize];
        let name = stem(i);
        if auxiliary.get(k).copied().unwrap_or(false) {
            dial_count += indices.len() / 3;
        }
        if name == "CPD_GREY" || (new_mesh && name == "CPD_PLATE") {
            for tri in indices.chunks_exact(3) {
                let (lo, hi) = cab_raw_bounds(&cab.positions, tri.iter().copied());
                let offset = if name == "CPD_GREY" && in_bounds(lo, hi, [-457,725,753], [-457,744,763]) {
                    // The switch bracket covers the identical side face of the housing in both exports.
                    0.5
                } else if name == "CPD_PLATE" && in_bounds(lo, hi, [-696,769,452], [-696,1224,724]) {
                    // Inner side-window plate and grey frame occupy the exact same plane.
                    0.5
                } else if name == "CPD_PLATE" && in_bounds(lo, hi, [-696,597,883], [-696,632,1024]) {
                    // Its outer plate also overlaps the new roof panel.
                    -0.5
                } else { 0.0 };
                if offset != 0.0 { edits.push((tri.to_vec(), 0, offset)); }
            }
        }
        if new_mesh && (name == "CPD_MESH" || name == "CPD_TUBE") {
            for piece in cab_connected_pieces(&cab.positions, indices) {
                let (lo, hi) = cab_raw_bounds(&cab.positions, piece.iter().copied());
                let span = std::array::from_fn::<_, 3, _>(|k| hi[k] - lo[k]);
                if name == "CPD_TUBE" {
                    if piece.len() == 768 * 3 {
                        if let Some(j) = NEW_GAUGES.iter().position(|&b| b == (lo, hi)) {
                            recognised[j] = true;
                            bezels.push(piece);
                        }
                    }
                } else if span[1] <= 20 && span[0].max(span[2]) > 60 {
                    // The horizontal wires and vertical wires intersect on the same depth plane.
                    // Offset complete horizontal pieces inward, half a raw vertex step.
                    let axis = if span[0] < span[2] { 0 } else { 2 };
                    let dir = -0.5 * ((lo[axis] + hi[axis]) as f32).signum();
                    edits.push((piece, axis, dir));
                } else if piece.len() == 218 * 3 {
                    // The two end pieces join several wires at the corners. Separate just their
                    // horizontal planar faces; leave their vertical portions in place.
                    for tri in piece.chunks_exact(3) {
                        let (l, h) = cab_raw_bounds(&cab.positions, tri.iter().copied());
                        let d = std::array::from_fn::<_, 3, _>(|k| h[k] - l[k]);
                        if d[1] < d[0].max(d[2]) {
                            if let Some(axis) = [0, 2].into_iter().find(|&a| d[a] == 0) {
                                let dir = -0.5 * ((l[axis] + h[axis]) as f32).signum();
                                edits.push((tri.to_vec(), axis, dir));
                            }
                        }
                    }
                }
            }
        }
    }
    // Backing plates penetrate the oil and lower gauge faces by up to 6.3 raw units.
    // Keep dial, needle art and bezel together, and move the whole matched cluster
    // 10.5 units (12.5 mm) toward the driver, enough to clear that intersection.
    if new_mesh && recognised.into_iter().all(|x| x) && dial_count == 182 {
        for piece in bezels { edits.push((piece, 2, -10.5)); }
        for (k, part) in cab.parts.iter().enumerate() {
            if auxiliary.get(k).copied().unwrap_or(false) {
                let ids = &cab.indices[part.first_index as usize..(part.first_index + part.index_count) as usize];
                edits.push((ids.to_vec(), 2, -10.5));
            }
        }
    }
    for (ids, axis, raw_steps) in edits {
        let delta = raw_steps * CAB_VERTEX_STEP * if axis == 2 { -1.0 } else { 1.0 };
        for v in ids { cab.positions[v as usize * 3 + axis] += delta; }
    }
}

/// Recolour just the dedicated gear-lamp models, never the cab, needles or physical lever.
/// One normal-alpha pass per original part avoids an additive wash over the printed legend.
/// `printed`: the lamp has its letter's picture without a colour of its own (`cockpit_atlas`), which it keeps.
fn colored_gear_lamp(mut mesh: SceneMesh, order: &[usize], gear: i32, printed: bool) -> SceneMesh {
    use omc_rules::hud::gauges::gear_color;
    // The general model converter can emit both glass and solid passes of the same face.
    // A lamp needs just one pass. The sorted order puts the textured solid pass first, when present.
    let mut seen = std::collections::HashSet::new();
    let mut i = 0;
    mesh.parts.retain(|_| { let keep = seen.insert(order[i]); i += 1; keep });
    for part in &mut mesh.parts {
        let mat = &mut part.material;
        // Fallback for custom cockpits without the stock printed selector plate.
        if !printed { mat.texture = None; }
        let color = gear_color(gear);
        mat.color = [color[0], color[1], color[2], 255];
        mat.lighting = Lighting::Unlit;
        mat.weather_shade = false;
        mat.emissive = 0;
        mat.cp3 = None;
        mat.pbr = None;
        mat.lamp = None;
        mat.cutout = false;
        mat.alpha_ref = 0;
        // Keep the late overlay-style draw so the cab does not paint over the active indicator,
        // but make it a normal alpha pass with a fully opaque flat colour.
        mat.blended = true;
        mat.additive = false;
        mat.depth_write = Some(false);
    }
    mesh
}

/// A gauge's face with the headlights on: its picture a little under full, out of the scene's light.
fn light_gauge(mat: &mut Material) {
    mat.lighting = Lighting::Unlit;
    mat.color = [190, 190, 190, mat.color[3]];
    mat.cp3 = None;
    mat.pbr = None;
}

/// The headlight-on version of a 3D speedometer or tachometer needle. The needle is a separate model, so it
/// can be self-lit without guessing its colour from a material's tint (textured parts normally have a white tint).
/// Keep the original texture, alpha and geometry; dark hubs stay dark and painted red faces gain a brighter red.
fn lit_cockpit_needle(mesh: &SceneMesh) -> SceneMesh {
    let mut lit = mesh.clone();
    for part in &mut lit.parts {
        let mat = &mut part.material;
        mat.lighting = Lighting::Unlit;
        mat.weather_shade = false;
        mat.emissive = 0;
        mat.cp3 = None;
        mat.pbr = None;
        let [r, g, b, a] = mat.color;
        if mat.texture.is_none() && r >= 24 && r > g.saturating_add(12) && r > b.saturating_add(12) {
            mat.color = [r.max(220), g.min(35), b.min(35), a];
        }
    }
    lit
}

/// An animated model for the morph drawer (omc-render `evo_life`: the AI life's bird, the pterodactyl): its mesh as the
/// look draws a model, and each keyframe's positions and normals in the mesh's vertex order (the mesh's own for a still
/// model), for `count` instances.
fn morph_scene(p: &mut Packer<'_>, r: &RenderData, model: &Model, look: Look, count: usize) -> omc_render::evo_life::EvoLifeScene {
    let (mesh, order) = model_mesh_ordered_ctx(p, r, model, look, PbrCtx { scope: MaterialScope::TrackModel, model: Some(&model.name), ..Default::default() });
    let frames: Vec<(Vec<f32>, Vec<f32>)> = if model.keyframes.is_empty() {
        vec![(mesh.positions.clone(), mesh.normals.clone())]
    } else {
        model
            .keyframes
            .iter()
            .map(|k| {
                let mut f = (Vec::new(), Vec::new());
                for &i in &order {
                    let n = model.meshes[i].positions.len() / 3;
                    let (pos, nor) = k.meshes.get(i).map(|(a, b)| (a.as_slice(), b.as_slice())).unwrap_or((&[], &[]));
                    let own = &model.meshes[i];
                    f.0.extend_from_slice(if pos.len() >= n * 3 { &pos[..n * 3] } else { &own.positions[..n * 3] });
                    f.1.extend((0..n * 3).map(|j| nor.get(j).or(own.normals.get(j)).copied().unwrap_or(if j % 3 == 1 { 1.0 } else { 0.0 })));
                }
                f
            })
            .collect()
    };
    omc_render::evo_life::EvoLifeScene { mesh, frames, birds: count }
}

/// A camera-facing model's tilt as its placements are grouped by (track-scene.js `placeObjects`: each number to 4
/// decimals, joined by commas).
fn tilt_key(tilt: &[f32; 16]) -> String {
    tilt.iter().map(|v| format!("{:.4}", *v as f64 + 0.0)).collect::<Vec<_>>().join(",")
}

/// Positions and normals (x, y, z each) through a tilt (three.js `BufferGeometry.applyMatrix4`: the positions by the
/// matrix, the normals by its normal matrix, normalised). A tilt is a turn without a move, so its normal matrix is its
/// own upper 3x3.
fn tilt_points(positions: &mut [f32], normals: &mut [f32], m: &[f32; 16]) {
    let turn = |v: &[f32]| [m[0] * v[0] + m[4] * v[1] + m[8] * v[2], m[1] * v[0] + m[5] * v[1] + m[9] * v[2], m[2] * v[0] + m[6] * v[1] + m[10] * v[2]];
    for p in positions.as_chunks_mut::<3>().0 {
        let t = turn(p);
        p.copy_from_slice(&[t[0] + m[12], t[1] + m[13], t[2] + m[14]]);
    }
    for n in normals.as_chunks_mut::<3>().0 {
        let t = turn(n);
        let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        n.copy_from_slice(&if l > 0.0 { [t[0] / l, t[1] / l, t[2] / l] } else { t });
    }
}

/// A camera-facing model's mesh with its pitch and roll (`tilt`, a scene-frame matrix without the move) built into it:
/// the turn to the camera is about the upright, and comes after them (track-scene.js `tiltedParts`).
fn tilt_mesh(mesh: &mut SceneMesh, tilt: &[f32; 16]) {
    tilt_points(&mut mesh.positions, &mut mesh.normals, tilt);
}

/// An indexed surface (terrain, ground boxes, road) under one material; its baked shade as grey vertex colours.
fn surface(m: &Mesh, material: Material, shade: bool) -> SceneMesh {
    let colors = if shade && !m.shade.is_empty() {
        m.shade.iter().flat_map(|s| {
            let v = (s.clamp(0.0, 1.0) * 255.0).round() as u8;
            [v, v, v, 255]
        })
        .collect()
    } else {
        Vec::new()
    };
    SceneMesh {
        positions: m.positions.clone(),
        normals: m.normals.clone(),
        uvs: m.uvs.clone(),
        colors,
        indices: m.indices.clone(),
        parts: vec![MeshPart { first_index: 0, index_count: m.indices.len() as u32, material }],
    }
}

/// The HD tiles' stacks (`buildTileStacks`) handed to the scene, moved rather than copied: they can take hundreds of
/// megabytes, held once.
pub fn move_tile_stacks(stacks: &mut Option<omc_assets::render_data::TileStacks>, scene: &mut TrackScene) {
    if let (Some(tiles), Some(s)) = (scene.ground_tiles.as_mut(), stacks.take()) {
        tiles.stacks = Some(omc_render::GroundStacks {
            stacks: s.stacks.into_iter().map(|t| omc_render::GroundStack { side: t.side, slots: t.slots, data: t.data }).collect(),
            place: s.place,
        });
    }
}

/// What the ground in the weather reads (render/scenery.js): the puddle and shelter maps, the settled snow's depth on the
/// ground's mesh (its colours' alpha, over `SNOW_DEPTH_SCALE_FT`, as track-scene.js keeps it in a byte a vertex), each
/// ground box point's share of the open ground's snow (`snowShare`: a box's top along the course is as thin as the
/// road), and the ground's own colour taken broadly (`meanTone`). The race's weather is the caller's to set.
fn ground_weather(r: &RenderData, scene: &mut TrackScene) {
    use omc_rules::snow_cover::SNOW_DEPTH_SCALE_FT;
    let maps = &r.ground_maps;
    let gw = &mut scene.ground_weather;
    gw.puddles = maps.puddles.as_ref().map(|p| (p.side as u32, p.depth.clone()));
    gw.shelter = maps.cover.as_ref().map(|c| (c.side as u32, c.shelter.clone()));
    gw.ground_tone = if r.terrain.atlas.rgba.is_empty() { omc_rules::lighting::DEFAULT_GROUND } else { omc_rules::lighting::mean_tone(Some(&r.terrain.atlas.rgba)) }.map(|v| v as f32);
    let alpha = |mesh: &mut SceneMesh, values: &[f32], scale: f64| {
        let n = mesh.vertex_count();
        if values.len() != n {
            return;
        }
        if mesh.colors.len() != n * 4 {
            mesh.colors = vec![255; n * 4];
        }
        for (i, v) in values.iter().enumerate() {
            mesh.colors[i * 4 + 3] = ((*v as f64 / scale).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    };
    if let (Some(levels), Some(k)) = (scene.ground_levels.as_mut(), scene.ground) {
        if !levels.fine.snow.is_empty() {
            gw.snow_depth = true;
            alpha(&mut levels.fine.mesh, &levels.fine.snow, SNOW_DEPTH_SCALE_FT);
            let coarse = levels.coarse.snow.clone();
            alpha(&mut scene.terrain[k], &coarse, SNOW_DEPTH_SCALE_FT);
        }
    }
    // The boxes' share (scenery.js: `settled.courseShareAt` at each point of the boxes, game z the scene's mirrored).
    if let (Some(snow), Some(&k)) = (maps.snow.as_ref(), scene.casting_terrain.first()) {
        let cover = omc_rules::snow_cover::SnowCover::new(|_, _| 0.0, &snow.calm, None, None);
        let mesh = &scene.terrain[k];
        let share: Vec<f32> = mesh.positions.as_chunks::<3>().0.iter().map(|p| cover.course_share_at(p[0] as f64, -p[2] as f64) as f32).collect();
        alpha(&mut scene.terrain[k], &share, 1.0);
    }
}

/// How much of the snow each placed object holds (scenery.js's `createGroundSurface` options, render/prop-snow.js): by what
/// stands over it and by the course, once every object is in the scene.
pub fn prop_snow(r: &RenderData, scene: &mut TrackScene) {
    let maps = &r.ground_maps;
    let cover = maps.cover.as_ref().map(|c| (c.side, c.top.as_slice()));
    let course = maps.snow.as_ref().map(|s| omc_rules::snow_cover::SnowCover::new(|_, _| 0.0, &s.calm, None, None));
    scene.prop_snow = scene
        .objects
        .iter()
        .map(|o| {
            let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
            for p in o.mesh.positions.as_chunks::<3>().0 {
                for k in 0..3 {
                    (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
                }
            }
            o.placements
                .iter()
                .map(|p| {
                    // The highest corner of its box as it stands, and its place, game z the scene's mirrored.
                    let m = &p.matrix;
                    let top = m[13] + [1, 5, 9].iter().zip(lo.iter().zip(&hi)).map(|(&k, (a, b))| (m[k] * a).max(m[k] * b)).sum::<f32>();
                    let (x, z) = (m[12] as f64, -m[14] as f64);
                    omc_rules::prop_snow::prop_snow_kept(cover, x, z, top as f64, course.as_ref().map_or(1.0, |c| c.course_share_at(x, z))) as f32
                })
                .collect()
        })
        .collect();
}

/// What a sky texture of `name` brings as the track's own (`ambient_sky`'s), or None for a weather's or a level's.
pub fn track_art(name: &str, ambience: Option<&omc_rules::ambience::Ambience>) -> Option<omc_render::scene::TrackArt> {
    let a = ambience.filter(|_| name == omc_rules::ambience::SKY_NAME)?;
    Some(omc_render::scene::TrackArt { colours: a.sky_top.is_some() || a.sky_bottom.is_some() })
}

/// The colour of the sky art's top rows (`skyCapColor`).
pub(crate) fn sky_cap(w: u32, h: u32, rgba: &[u8]) -> [u8; 3] {
    let row = (2.min(h.saturating_sub(1)) * w * 4) as usize;
    let mut s = [0u64; 3];
    for x in 0..w as usize {
        for (k, v) in s.iter_mut().enumerate() {
            *v += rgba.get(row + x * 4 + k).copied().unwrap_or(0) as u64;
        }
    }
    s.map(|v| (v / w.max(1) as u64) as u8)
}

/// What the app draws a track with: the scene, each built truck's model (by `RenderData::trucks`), the sky's average
/// colour for the haze (sRGB 0..1), and the triangles placed.
pub struct Adapted {
    pub scene: TrackScene,
    pub trucks: Vec<TruckModel>,
    pub sky_average: [f32; 3],
    /// The track's own sky, haze and light (omc-rules `ambience`): its haze in Clear weather (`omc_render::fog::track_fog`).
    pub ambience: Option<omc_rules::ambience::Ambience>,
    pub triangles: u64,
    pub looks: RaceLooks,
}

/// What the race's frames need of the build to draw the lamps, the 3D cockpit and the drag tree.
#[derive(Clone, Debug, Default)]
pub struct RaceLooks {
    /// The 3D cockpits' layouts (by `TrackScene::cockpits`), and each built truck's cockpit there.
    pub cockpit_layouts: Vec<omc_rules::cockpit3d::Layout>,
    pub truck_cockpits: Vec<Option<usize>>,
    /// The TRK lamps of each built truck, as the rules read them.
    pub truck_lamps: Vec<Vec<omc_rules::truck_lights::Lamp>>,
    /// Custom Patch: Monster Patrol animated TRK lamps and their original projected colours.
    pub truck_beacons: Vec<Vec<crate::race_looks::BeaconLamp>>,
    /// Each built truck's 4x4 Evolution lens groups' glows (`TruckModel::glows`): the lamp of `truck_lamps` each is
    /// paired with and how many times 4x42.exe draws it (`EVO_LAMP_PASSES`).
    pub truck_glows: Vec<Vec<(usize, f64)>>,
    /// The drag tree's layer and its level palette colours (track-build.js `dragTreeColours`).
    pub drag_tree: Option<TextureRef>,
    pub drag_tree_colours: Vec<(u8, [u8; 3])>,
    /// The race draws the drag strip's lines (a drag race: `TrackScene::drag_beams`).
    pub drag_beams: bool,
}

/// `createTrackWorld` at the Off preset. `sky_shown` is false in a weather that hides the sky (Foggy, Dense Fog,
/// Snow, Pitch Black: `noSky`).
#[allow(dead_code)]
pub fn adapt(r: &RenderData, look: Look, sky_shown: bool) -> Adapted {
    adapt_with(r, look, sky_shown, true, 100.0)
}

/// `adapt` with Options' Reflections (`reflections`: the sky Community Patch 3's reflective materials mirror) and
/// Community Patch 4's normal map strength in percent (`cp4NormalMapStrength`).
#[allow(dead_code)]
pub fn adapt_with(r: &RenderData, look: Look, sky_shown: bool, reflections: bool, normal_strength: f64) -> Adapted {
    adapt_with_pbr(r, look, sky_shown, reflections, normal_strength, None)
}

/// Collects every unique PBR surface across trucks, cockpits, and placed models and synthesizes/loads their PBR
/// maps in parallel with rayon before packing.
fn presynthesize_pbr(r: &RenderData, pbr: &PbrAdapt<'_>) -> HashMap<PbrCacheKey, (ResolvedMaterial, SynthesizedPbrMaps)> {
    let mut keys: Vec<PbrCacheKey> = Vec::new();
    let mut seen: std::collections::HashSet<PbrCacheKey> = std::collections::HashSet::new();
    let mut resolved_list: Vec<ResolvedMaterial> = Vec::new();
    let mut collect = |ctx: PbrCtx<'_>, m: &ModelMesh| {
        if m.emissive {
            return;
        }
        let key = pbr_cache_key(ctx, m);
        if seen.insert(key.clone()) {
            resolved_list.push(pbr.packs.stack.resolve(&omc_assets::materials::mesh_query(ctx.scope, pbr.track, ctx.truck, ctx.model, m)));
            keys.push(key);
        }
    };
    for t in &r.trucks {
        for part in &t.parts {
            let scope = match part.role.as_str() {
                "body" => MaterialScope::TruckBody,
                s if s.starts_with("tire") => MaterialScope::TruckTire,
                s if s.starts_with("axle") => MaterialScope::TruckAxle,
                "driveshaft" => MaterialScope::TruckDriveshaft,
                _ => MaterialScope::TruckBody,
            };
            let ctx = PbrCtx { scope, truck: Some(&t.file), model: Some(&part.model.name) };
            for m in &part.model.meshes {
                collect(ctx, m);
            }
        }
        // A destructible truck's parts, as more of its body.
        for model in t.destructible.iter().filter_map(|d| d.model.as_ref()) {
            for m in &model.meshes {
                collect(PbrCtx { scope: MaterialScope::TruckBody, truck: Some(&t.file), model: Some(&model.name) }, m);
            }
        }
    }
    for o in &r.objects {
        if let Some(model) = r.models.get(o.model) {
            let ctx = PbrCtx { scope: MaterialScope::TrackModel, truck: None, model: Some(&model.name) };
            for m in &model.meshes {
                collect(ctx, m);
            }
        }
    }
    for &id in [r.heli, r.blimp].iter().flatten() {
        if let Some(model) = r.models.get(id) {
            let ctx = PbrCtx { scope: MaterialScope::TrackModel, truck: None, model: Some(&model.name) };
            for m in &model.meshes {
                collect(ctx, m);
            }
        }
    }
    if keys.is_empty() {
        return HashMap::new();
    }
    let jobs: Vec<_> = keys
        .iter()
        .zip(&resolved_list)
        .map(|(k, res)| {
            let diff = k.tex_id.and_then(|id| r.textures.get(id)).map(|t| (t.width, t.height, t.rgba.as_slice()));
            let cp3_n = k.cp3_normal.and_then(|id| r.textures.get(id)).map(|t| (t.width, t.height, t.rgba.as_slice()));
            let cp3_ao = k.cp3_ao.and_then(|id| r.textures.get(id)).map(|t| (t.width, t.height, t.rgba.as_slice()));
            (k.tex_stem.as_str(), diff, res, cp3_n, cp3_ao)
        })
        .collect();
    let maps = pbr.packs.build_pbr_maps_batch(&jobs);
    keys.into_iter().zip(resolved_list).zip(maps).map(|((k, res), m)| (k, (res, m))).collect()
}

/// Each ground slot's PBR values and terrain maps (PBR material layers, an OpenMetalCrush desktop addition with no
/// OpenMTM2 counterpart: docs/PBR_MATERIALS.md "Terrain maps"): the slot resolved by its `.TTY` kind and its texture's
/// stem, and the normal and ORM maps the packs give that texture, each unique pair once, at their own resolution (not the
/// stock tile's). A slot without maps keeps its values alone, as before terrain took maps.
fn ground_slots_pbr(a: &omc_assets::render_data::Atlas, pb: &PbrAdapt<'_>) -> (Vec<GroundSlotPbr>, Option<GroundPbrMaps>) {
    let slots = a.slots as usize;
    let stems: Vec<String> = (0..slots).map(|s| a.slot_names.get(s).map(|n| asset_stem(n)).unwrap_or_default()).collect();
    let resolved: Vec<ResolvedMaterial> = (0..slots)
        .map(|s| {
            let q = MaterialQuery {
                scope: MaterialScope::Terrain,
                track: pb.track,
                texture: Some(stems[s].as_str()).filter(|t| !t.is_empty()),
                tty_value: Some(a.slot_values.get(s).copied().unwrap_or(0)),
                ..Default::default()
            };
            pb.packs.stack.resolve(&q)
        })
        .collect();
    let jobs: Vec<(&str, &ResolvedMaterial)> = stems.iter().map(String::as_str).zip(&resolved).collect();
    let maps = pb.packs.build_terrain_maps(&jobs);
    let pbr_slots = resolved
        .iter()
        .zip(&maps.slots)
        .map(|(res, pair)| GroundSlotPbr {
            roughness: res.roughness,
            metallic: res.metallic,
            clearcoat: res.clearcoat,
            normal_strength: res.normal_strength,
            wet_roughness: res.wet_roughness,
            wet_darken: res.wet_darken,
            ao_strength: res.ao_strength,
            reflectance: res.reflectance,
            rain_sheen: res.preset.rain_sheen(),
            map: pair.map(|i| GroundSlotMap {
                pair: i as u32,
                normal: maps.pairs[i].normal.is_some(),
                orm: maps.pairs[i].orm.is_some(),
                world: res.map_space == MapSpace::World,
                feet: res.map_feet,
            }),
        })
        .collect();
    // Two layers a pair: where a pair has only one of the two, the other is a flat normal or a plain ORM, never read.
    let texels = (maps.side * maps.side) as usize;
    let layers: Vec<Vec<u8>> = maps
        .pairs
        .into_iter()
        .flat_map(|p| [p.normal.unwrap_or_else(|| [128, 128, 255, 255].repeat(texels)), p.orm.unwrap_or_else(|| [255, 255, 0, 0].repeat(texels))])
        .collect();
    (pbr_slots, (!layers.is_empty()).then_some(GroundPbrMaps { side: maps.side, layers }))
}

/// `adapt_with` plus optional physically based material layers (`pbr`, docs/PBR_MATERIALS.md).
pub fn adapt_with_pbr(r: &RenderData, look: Look, sky_shown: bool, reflections: bool, normal_strength: f64, pbr: Option<&PbrAdapt<'_>>) -> Adapted {
    let pbr = pbr.filter(|_| look != Look::Classic);
    let pbr_cache = pbr.map(|x| presynthesize_pbr(r, x)).unwrap_or_default();
    let mut p = Packer {
        reflect_sky: reflections && look != Look::Classic && r.stadium.is_none() && r.sky.is_some(),
        normal_strength: if normal_strength.is_finite() { (normal_strength / 100.0).clamp(0.0, 3.0) as f32 } else { 1.0 },
        pbr,
        pbr_cache,
        ..Default::default()
    };
    // The drag tree's face in an array of its own, which is sampled point by point without mips as
    // render/drag-tree-lamps.js samples its texture (NearestFilter, no mipmaps), so the lit lamps keep their edges.
    if let Some(t) = r.texture_index.get(omc_rules::drag_tree_face::TREE_FACE_TEXTURE).and_then(|&id| r.textures.get(id).map(|t| (id, t))) {
        let (id, t) = t;
        if t.width > 0 && t.height > 0 && t.rgba.len() == (t.width * t.height * 4) as usize {
            p.arrays.push(TextureArray { width: t.width, height: t.height, layers: vec![t.rgba.clone()] });
            p.single.insert(id, TextureRef { array: p.arrays.len() as u32 - 1, layer: 0 });
        }
    }
    let surface_lighting = if look == Look::Classic { Lighting::Unlit } else { Lighting::Smooth };
    // The enhanced look draws the sun's shadows at every graphics preset (race.js: `if (look === "enhanced")
    // enableSunShadows(...)`).
    let mut scene = TrackScene {
        world_ft: r.world_ft as f32,
        single_copy: r.stadium.is_some(),
        indoor: r.stadium.is_some(),
        sun_shadows: look == Look::Enhanced,
        ..Default::default()
    };

    // The ground: the atlas, the `.LTE`'s shade in the classic look (`surfaceMaterial`).
    let atlas = (r.terrain.atlas.width > 0).then(|| p.add(r.terrain.atlas.width, r.terrain.atlas.height, vec![r.terrain.atlas.rgba.clone()]));
    // In the classic look the unlit ground takes the weather's light (weather-scene.js `applyLight`).
    let ground = Material { texture: atlas, lighting: surface_lighting, weather_shade: look == Look::Classic, ..Default::default() };
    let shade = look == Look::Classic && r.terrain.has_lte;
    scene.ground_art = atlas;
    if !r.terrain.mesh.indices.is_empty() {
        // The ground itself (track-scene.js's mesh "terrain"), which casts the sun's shadow with Natural light.
        scene.ground = Some(scene.terrain.len());
        scene.terrain.push(surface(&r.terrain.mesh, ground, shade));
        scene.ground_sub = if r.terrain.indices_per_cell > 6 { (r.terrain.indices_per_cell / 6).isqrt() } else { 0 };
        // The drawn ground (track-scene.js `createTerrain`, `terrain.relief`): its fine level and its coarse one, whose
        // mesh is the ground's own above; the renderer draws the near chunks fine.
        if let Some(relief) = &r.terrain.relief {
            let chunks = |c: &[omc_assets::relief_mesh::ReliefChunk]| -> Vec<omc_render::GroundChunk> {
                c.iter().map(|c| omc_render::GroundChunk { row: c.row, col: c.col, first_index: c.start, index_count: c.count, low: c.low as f32, high: c.high as f32 }).collect()
            };
            scene.ground_levels = Some(omc_render::GroundLevels {
                fine: omc_render::GroundLevel { mesh: surface(&relief.fine.mesh, ground, shade), chunks: chunks(&relief.fine.chunks), snow: relief.fine.snow.clone() },
                // The coarse level's mesh is `terrain[ground]` (not stored twice): its chunks index that mesh.
                coarse: omc_render::GroundLevel { mesh: SceneMesh::default(), chunks: chunks(&relief.coarse_chunks), snow: relief.coarse_snow.clone() },
            });
        }
    }
    // How the ground's tiles lie in the atlas and what ground each is, for its tiles' stack (render/ground-detail.js).
    if r.terrain.atlas.width > 0 && r.terrain.atlas.tile_side > 0 {
        let a = &r.terrain.atlas;
        let (pbr_slots, pbr_maps) = match pbr {
            Some(pb) => ground_slots_pbr(a, pb),
            None => (Vec::new(), None),
        };
        scene.ground_tiles = Some(omc_render::GroundTiles {
            width: a.width,
            height: a.height,
            tile_side: a.tile_side,
            padding: a.padding,
            slots: a.slots,
            slot_values: a.slot_values.iter().map(|&v| v.max(0) as u32).collect(),
            pbr_slots,
            pbr_maps,
            stacks: None,
        });
    }
    if let Some(b) = &r.ground_boxes {
        // The ground boxes cast the sun's shadow; the ground, the water and CPR's road do not (`enableSunShadows`).
        scene.casting_terrain.push(scene.terrain.len());
        scene.terrain.push(surface(b, ground, shade));
    }
    ground_weather(r, &mut scene);
    // CPR's road (`createRoad`): a mesh a texture, walls one-sided, the road two-sided, the fence a cut-out, drawn a
    // little toward the eye.
    if let Some(road) = &r.road {
        for rm in &road.meshes {
            let id = match rm.slot {
                Some(s) => road.textures.get(s).copied().flatten(),
                None => road.fence,
            };
            let fence = rm.slot.is_none();
            let texture = id.and_then(|i| p.texture(r, i));
            let material = Material {
                texture,
                color: if texture.is_some() {
                    [255; 4]
                } else if fence {
                    [0x9a, 0x9a, 0x9a, 77]
                } else {
                    rgb(0x717178)
                },
                cutout: fence && texture.is_some(),
                blended: fence && texture.is_none(),
                double_sided: !rm.wall,
                lighting: surface_lighting,
                depth_bias: true,
                ..Default::default()
            };
            scene.terrain.push(surface(&rm.mesh, material, false));
        }
    }
    // The water and the lakes (omc-render water.rs: render/water-effects.js, render/lakes.js), drawn by passes of their
    // own: the game's frames, its ice in Snow, each lake's sheet and shore.
    if r.water_level_ft.is_some() || !r.lakes.is_empty() || r.falls.is_some() {
        let art = r.water_art.as_ref();
        let frames = art.map(|a| a.frames.iter().map(|f| f.rgba.clone()).collect()).unwrap_or_default();
        let sheet = |id: u8, level_ft: f64, reflective: bool, s: &omc_assets::lake_sheets::Sheet| omc_render::water::LakeSheet {
            id,
            level_ft: level_ft as f32,
            reflective,
            positions: s.positions.clone(),
            indices: s.indices.clone(),
            dry: s.dry.clone(),
        };
        let mut lakes = Vec::new();
        for b in &r.lakes {
            lakes.push(sheet(b.id, b.level_ft, b.reflective, &b.sheet));
            if let Some(shore) = &b.shore {
                lakes.push(sheet(b.id, b.level_ft, b.reflective, shore));
            }
        }
        let (lake_tiles, lake_cells, lake_levels) = r.lake_map.clone().unwrap_or_default();
        scene.water = Some(omc_render::water::WaterScene {
            level_ft: r.water_level_ft.map(|l| l as f32),
            frames,
            frame_side: art.and_then(|a| a.frames.first()).map(|f| f.width as u32).unwrap_or(0),
            ice: art.and_then(|a| a.ice.as_ref()).map(|i| (i.width as u32, i.rgba.clone())),
            blob: art.and_then(|a| a.blob.as_ref()).filter(|i| i.width == 64 && i.height == 64).map(|i| i.rgba.clone()),
            ripple: art.and_then(|a| a.ripple.as_ref()).filter(|i| i.width == 64 && i.height == 64).map(|i| i.rgba.clone()),
            lakes,
            lake_tiles,
            lake_cells,
            lake_levels,
            filtered: look == Look::Enhanced,
            land_tones: None,
            detail: None,
            // Community Patch 4's waterfalls (cp4-falls.js `buildTrackFalls`'s `list`), opacity a share of 100.
            falls: r.falls.as_ref().map(|m| omc_render::water_falls::FallsScene {
                vertices: m.vertices.clone(),
                indices: m.indices.clone(),
                list: m
                    .falls
                    .iter()
                    .map(|f| omc_render::water_falls::FallDraw {
                        first_index: f.first_index as u32,
                        index_count: f.index_count as u32,
                        anchor_ft: f.anchor_ft,
                        bounds: [f.bounds.min, f.bounds.max],
                        opacity: (f.opacity as f32 / 100.0).clamp(0.0, 1.0),
                        crest_speed: f.crest_speed_ft_per_sec as f32,
                        flags: f.flags,
                        world_ft: f.world_ft,
                        texture: None,
                        rough_from: f.rough_from,
                    })
                    .collect(),
                textures: Vec::new(),
                droplets: Vec::new(),
            })
            .map(|mut fs| {
                // The falls' own textures (`fallTextures`), one copy a distinct picture, each with its frames and delay.
                fs.textures = r.fall_textures.iter().map(|t| omc_render::water_falls::FallTex { frames: t.frames.iter().map(|f| (f.width, f.height, f.rgba.clone())).collect(), delay: t.delay }).collect();
                for (d, of) in fs.list.iter_mut().zip(&r.fall_texture_of) {
                    d.texture = *of;
                }
                fs
            }),
            wraps: r.stadium.is_none(),
        });
    }
    // Community Patch 4's fog volumes and the falls' mist (track-scene.js `createFogVolumes`), in both looks.
    // Community Patch 3's track lights (render/track-lights.js), drawn by omc-render track_lights.rs.
    scene.track_lights = r.track_lights.clone();
    if !r.fog_volumes.is_empty() {
        scene.fog_volumes = Some(omc_render::fog_volumes::FogVolumesScene { volumes: r.fog_volumes.clone(), wraps: r.stadium.is_none(), world_ft: r.world_ft });
    }

    // Community Patch 4's trees and grass (render/vegetation.js `createVegetation`): each species' model and its card,
    // which share its instances.
    if !r.vegetation.is_empty() {
        let mut v = omc_render::vegetation::VegetationScene { world_ft: r.world_ft as f32, wraps: r.stadium.is_none(), ..Default::default() };
        let band = |b: [f64; 4]| b.map(|x| x as f32);
        for sp in &r.vegetation {
            let Some(model) = r.model_index.get(&sp.model).and_then(|&m| r.models.get(m)) else { continue };
            let place = v.places.len();
            v.places.push(sp.place.clone());
            v.layers.push(omc_render::vegetation::VegLayer { mesh: model_mesh(&mut p, r, model, look), band: band(sp.model_band), card: false, grass: sp.grass, casts: sp.cast_shadow, place });
            if let (Some(card), Some(cb)) = (sp.card.as_ref().and_then(|c| r.model_index.get(c)).and_then(|&m| r.models.get(m)), sp.card_band) {
                v.layers.push(omc_render::vegetation::VegLayer { mesh: model_mesh(&mut p, r, card, look), band: band(cb), card: true, grass: false, casts: sp.card_shadow, place });
            }
        }
        if !v.layers.is_empty() {
            scene.vegetation = Some(v);
        }
    }

    // The placed objects: a model's placements one instanced draw a part (`placeObjects`), camera-facing cards turned
    // toward the camera.
    // By model, camera-facing, and a camera-facing model's tilt (`model|facing|<tilt>`: placements tilted differently do
    // not share an instanced draw, their tilt being in the geometry).
    let mut placed: HashMap<(usize, bool, String), usize> = HashMap::new();
    let mut triangles = scene.terrain.iter().map(|m| m.triangle_count() as u64).sum::<u64>();
    // 4x4 Evolution's trees (track-scene.js `createForest`): by chunks at the copy nearest the eye, each tree with a card
    // drawn as its model near the eye and as its card far off; not over every copy of the world.
    let mut forest = omc_render::forest::ForestScene::new(r.world_ft as f32, r.stadium.is_none());
    let mut forest_models: HashMap<usize, usize> = HashMap::new();
    let mut forest_model = |p: &mut Packer, forest: &mut omc_render::forest::ForestScene, id: usize, card: bool| -> Option<usize> {
        let model = r.models.get(id)?;
        // An animated model is not drawn in the forest (`frameCount > 1`): it is placed with the rest (below).
        if model.keyframes.len() > 1 {
            return None;
        }
        Some(*forest_models.entry(id).or_insert_with(|| {
            forest.models.push(omc_render::forest::ForestModel { mesh: model_mesh(p, r, model, look), card });
            forest.models.len() - 1
        }))
    };
    for o in r.objects.iter().filter(|o| o.forest) {
        let Some(m) = forest_model(&mut p, &mut forest, o.model, false) else { continue };
        let card = o.far.and_then(|(c, matrix)| forest_model(&mut p, &mut forest, c, true).map(|c| (c, matrix)));
        triangles += forest.models[m].mesh.triangle_count() as u64;
        forest.add(m, o.matrix, card, o.tree);
    }
    if !forest.chunks.is_empty() {
        scene.forest = Some(forest);
    }
    // AI life's bird (render/evo-life.js): its mesh as the look draws a model, and its frames in the mesh's order.
    if let Some(model) = r.evo_life.as_ref().and_then(|l| r.models.get(l.model)) {
        scene.evo_life = Some(morph_scene(&mut p, r, model, look, omc_rules::evo_life::FLOCKS * omc_rules::evo_life::BIRDS));
    }
    // The recovery helicopter and the pterodactyl (render/heli-object.js), one of each a truck.
    let heli = r.heli.and_then(|id| r.models.get(id));
    // MTM2's HELI.BIN turns its own two rotors (a part of it runs through a texture cycle, `hasOwnRotors`).
    let own_rotors = heli.is_some_and(|m| m.meshes.iter().any(|p| p.texture_frames.len() > 1));
    let airframe = heli.map(|m| model_mesh(&mut p, r, m, look));
    let teryl = r.teryl.and_then(|id| r.models.get(id)).map(|m| (morph_scene(&mut p, r, m, look, r.trucks.len().max(1)), m.frame_seconds.unwrap_or(0.0)));
    // MTM2's blimp (race.js `createModelLibrary` of `build.blimp`); the race leaves it out where it has none.
    scene.blimp = r.blimp.and_then(|id| r.models.get(id)).map(|m| model_mesh(&mut p, r, m, look));
    if airframe.is_some() || teryl.is_some() {
        let (teryl, teryl_frame_seconds) = teryl.map_or((None, 0.0), |(t, s)| (Some(t), s));
        scene.heli = Some(omc_render::heli::HeliScene { airframe, own_rotors, teryl, teryl_frame_seconds });
    }
    // An animated model (`frameCount > 1`) is placed whether in the forest or not (`placeAnimatedObjects` walks every
    // object): its placements that share a pose (the same frame time and crush car) share one copy of its vertices,
    // posed each frame (omc-render `keyframed`).
    let animated = |m: &Model| m.keyframes.len() > 1;
    let mut posed: HashMap<(usize, bool, String, u64, Option<usize>), usize> = HashMap::new();
    for o in r.objects.iter().filter(|o| !o.forest || r.models.get(o.model).is_some_and(animated)) {
        let Some(model) = r.models.get(o.model) else {
            continue;
        };
        // A camera-facing model's pitch and roll, built into its geometry (`placeObjects`, `placeAnimatedObjects`:
        // `tiltedParts`).
        let tilt = o.tilt.filter(|_| o.billboard);
        let tilt_key = tilt.as_ref().map(tilt_key).unwrap_or_default();
        let k = if animated(model) {
            let key = (o.model, o.billboard, tilt_key.clone(), o.frame_seconds.map_or(0, f64::to_bits), o.crush.filter(|c| c.cab).map(|c| c.car));
            *posed.entry(key).or_insert_with(|| {
                let mut m = morph_scene(&mut p, r, model, look, 0);
                if let Some(t) = &tilt {
                    tilt_mesh(&mut m.mesh, t);
                    // As three.js's `applyMatrix4` takes the geometry's position and normal, not its morph targets
                    // (docs/OPENMTM2_BUGS.md): frame 0, the mesh's own, tilted; the others as the model has them.
                    if let Some(f) = m.frames.first_mut() {
                        tilt_points(&mut f.0, &mut f.1, t);
                    }
                }
                let keyframes = omc_render::keyframed::Keyframes { frames: m.frames, frame_seconds: o.frame_seconds, crush: o.crush.filter(|c| c.cab).map(|c| omc_render::keyframed::CrushedCab { car: c.car, most: c.most, frame_seconds: model.frame_seconds }), live: None };
                scene.objects.push(PlacedModel { mesh: m.mesh, placements: Vec::new(), facing: o.billboard, keyframes: Some(keyframes) });
                placed.entry((o.model, o.billboard, tilt_key)).or_insert(scene.objects.len() - 1);
                scene.objects.len() - 1
            })
        } else {
            *placed.entry((o.model, o.billboard, tilt_key)).or_insert_with(|| {
                let mut mesh = model_mesh(&mut p, r, model, look);
                if let Some(t) = &tilt {
                    tilt_mesh(&mut mesh, t);
                }
                scene.objects.push(PlacedModel { mesh, placements: Vec::new(), facing: o.billboard, keyframes: None });
                scene.objects.len() - 1
            })
        };
        let obj = &mut scene.objects[k];
        triangles += obj.mesh.triangle_count() as u64;
        obj.placements.push(Placement { matrix: o.matrix, sit_index: o.sit_index.map(|s| s as i64), local_scale: [1.0; 3] });
    }
    // Community Patch 4 beta 0.53's shadow shells (track-scene.js `world.userData.shadowShells`), by their model's draw.
    scene.shadow_shells = r.shadow_shells.iter().filter_map(|s| Some((*placed.get(&(*r.model_index.get(&s.model)?, false, String::new()))?, s.clone()))).collect();
    // The backdrops: drawn unlit, from both sides, behind the world, their see-through pictures sealed in arrays of
    // their own, which are sampled with V clamped (track-scene.js `createBackdrops`).
    p.backdrop = true;
    for &b in &r.backdrops {
        if let Some(model) = r.models.get(b) {
            let mut m = model_mesh(&mut p, r, model, look);
            for part in &mut m.parts {
                part.material.lighting = Lighting::Unlit;
                part.material.double_sided = true;
            }
            scene.backdrops.push(m);
        }
    }
    p.backdrop = false;

    // The sky (`createSky`), not over a stadium (MONSTER.EXE draws the stadium instead), nor in a weather without one.
    let mut sky_average = omc_render::fog::sky_average(&[]);
    if let Some((sky, s)) = r.sky.as_ref().and_then(|sky| r.textures.get(sky.texture).map(|s| (sky, s))) {
        // A flat sky fades into its horizon colour, which is then the clear colour and the fog's (`skyColor`).
        let flat = sky.flat_horizon.map(|horizon| omc_render::scene::FlatSky { horizon, ceiling_ft: sky.flat_ceiling_ft.map(|c| c as f32) });
        sky_average = match flat {
            Some(f) => f.horizon.map(|c| c as f32 / 255.0),
            None => omc_render::fog::sky_average(&s.rgba),
        };
        if r.stadium.is_none() && sky_shown {
            scene.sky = Some(Sky { width: s.width, height: s.height, rgba: s.rgba.clone(), cap_color: sky_cap(s.width, s.height, &s.rgba), flat, track: track_art(&s.name, r.ambience.as_ref()) });
        }
    }
    scene.lamp_colours = r.start_light_colours;
    // The sun (race.js): the light stands at (-v0, -v1, v2) of the level's vector, in the scene.
    let v = r.sun_vector.unwrap_or([46333.0, -46333.0, 0.0]);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
    scene.sun_dir = [(-v[0] / len) as f32, (-v[1] / len) as f32, (v[2] / len) as f32];

    let trucks = r.trucks.iter().map(|t| truck_model(&mut p, r, t, look)).collect();
    // The 3D cockpits (render/cockpit3d.js `createCockpit3d`): the cab and the parts drawn as the look draws a model, the
    // lamps lit by themselves (`selfLit`). A quad lamp's colour is not known (CP4_EXE_ANALYSIS.md 6): not drawn.
    for c in &r.cockpits {
        let l = &c.layout;
        let mesh = |p: &mut Packer<'_>, name: Option<&str>, lit: bool| -> SceneMesh {
            let Some(m) = name.and_then(|n| c.model(n)) else { return SceneMesh::default() };
            let mut out = model_mesh_ctx(p, r, m, look, PbrCtx { scope: MaterialScope::TruckCockpit, model: Some(&m.name), ..Default::default() });
            if lit {
                for part in &mut out.parts {
                    part.material.lighting = Lighting::Unlit;
                    part.material.pbr = None;
                }
            }
            out
        };
        let part = |p: &mut Packer<'_>, part: &Option<omc_rules::cockpit3d::Part>| part.as_ref().map(|x| (mesh(p, Some(&x.model), false), x.pivot));
        let parts = [part(&mut p, &l.speedo), part(&mut p, &l.tach), part(&mut p, &l.wheel), part(&mut p, &l.shifter)];
        let shift_light = mesh(&mut p, l.shift_light.as_ref().and_then(|g| g.model.as_deref()), true);
        // The default selector is a two-triangle plate with the letters and circles printed in CPD_SHIFT.
        // Its separate lamp meshes are low-resolution approximations, not the original glyphs.
        // Mark only the original plate, leaving the rest of the cab under normal lighting.
        let (mut cab, mut order) = l.cab.as_deref().and_then(|n| c.model(n)).map(|m| model_mesh_ordered_ctx(&mut p, r, m, look, PbrCtx { scope: MaterialScope::TruckCockpit, model: Some(&m.name), ..Default::default() })).unwrap_or_default();
        let has_printed_selector = l.cab.as_deref().and_then(|n| c.model(n))
            .is_some_and(|model| mark_printed_selector(&mut cab, &order, model, r));
        let auxiliary = l.cab.as_deref().and_then(|n| c.model(n))
            .map(|model| default_cab_details(&mut cab, &mut order, model, r)).unwrap_or_default();
        if let Some(model) = l.cab.as_deref().and_then(|n| c.model(n)) {
            separate_default_cab_surfaces(&mut cab, &order, &auxiliary, model);
        }
        // No separate lamp geometry on the original plate. Other cockpit layouts retain their previous lamps.
        let gear_lamps = std::array::from_fn(|i| {
            if has_printed_selector { return SceneMesh::default(); }
            let Some(model) = l.gear_lamps[i].as_ref().and_then(|g| g.model.as_deref()).and_then(|n| c.model(n)) else { return SceneMesh::default(); };
            let (lamp, order) = model_mesh_ordered_ctx(&mut p, r, model, look, PbrCtx { scope: MaterialScope::TruckCockpit, model: Some(&model.name), ..Default::default() });
            let printed = model.meshes.iter().any(|m| m.texture_name == omc_assets::cockpit_atlas::LAMP_PICTURE);
            colored_gear_lamp(lamp, &order, i as i32 + 1, printed)
        });
        // Alternate materials only: preserve the original geometry and the unlit-night appearance when lamps are off.
        let mut lit_cab = cab.clone();
        if let Some(model) = l.cab.as_deref().and_then(|n| c.model(n)) {
            for (k, (part, &i)) in lit_cab.parts.iter_mut().zip(&order).enumerate() {
                if model.meshes[i].group_name == omc_assets::cockpit_atlas::AUXILIARY_NEEDLE {
                    light_gauge(&mut part.material);
                    part.material.color = [255; 4];
                } else if omc_rules::cockpit3d::lit_gauge_texture(&model.meshes[i].texture_name, l.backlit.as_deref()) || auxiliary.get(k).copied().unwrap_or(false) {
                    light_gauge(&mut part.material);
                }
            }
        }
        // The two needles shine; the wheel and the shifter only in the textures the layout's BACKLIT line names.
        let mut lit_part = |model: &Option<omc_rules::cockpit3d::Part>| {
            let backlit = l.backlit.as_deref().filter(|b| !b.is_empty())?;
            let m = c.model(&model.as_ref()?.model)?;
            let lit = |i: usize| omc_rules::cockpit3d::lit_gauge_texture(&m.meshes[i].texture_name, Some(backlit));
            if !(0..m.meshes.len()).any(lit) {
                return None;
            }
            let (mut mesh, order) = model_mesh_ordered_ctx(&mut p, r, m, look, PbrCtx { scope: MaterialScope::TruckCockpit, model: Some(&m.name), ..Default::default() });
            for (part, _) in mesh.parts.iter_mut().zip(&order).filter(|(_, &i)| lit(i)) {
                light_gauge(&mut part.material);
            }
            Some(mesh)
        };
        let [speedo, tach] = [&parts[0], &parts[1]].map(|n| n.as_ref().map(|(m, _)| lit_cockpit_needle(m)));
        let lit_parts = [speedo, tach, lit_part(&l.wheel), lit_part(&l.shifter)];
        scene.cockpits.push(CockpitModel { cab, lit_cab, lit_parts, parts, gear_lamps, shift_light });
    }
    // The drag tree's face (render/drag-tree-lamps.js): the layer every material drawn with TRLFACE.RAW samples, which
    // shines by itself; repainted as the tree runs.
    if let Some(&id) = r.texture_index.get(omc_rules::drag_tree_face::TREE_FACE_TEXTURE) {
        scene.drag_tree = p.single.get(&id).copied();
        let layer = scene.drag_tree;
        for o in &mut scene.objects {
            for part in &mut o.mesh.parts {
                if part.material.texture.is_some() && part.material.texture == layer {
                    part.material.lighting = Lighting::Unlit;
                }
            }
        }
    }
    scene.textures = TextureSet { arrays: p.arrays, cp4_mips: p.cp4_mips.into_iter().collect(), clamp_v: p.backdrop_arrays.into_iter().collect() };
    let truck_beacons: Vec<_> = r.trucks.iter().map(|t| beacon_lamps(r, t)).collect();
    let truck_lamps = r.trucks.iter().zip(&truck_beacons).map(|(t, b)| rule_lamps_with_beacons(t, b)).collect();
    let truck_glows = r.trucks.iter().map(|t| evo_glow_groups(t).into_iter().map(|(_, lamp, passes)| (lamp, passes)).collect()).collect();
    let looks = RaceLooks {
        cockpit_layouts: r.cockpits.iter().map(|c| c.layout.clone()).collect(),
        truck_cockpits: r.trucks.iter().map(|t| t.cockpit).collect(),
        truck_lamps,
        truck_beacons,
        truck_glows,
        drag_tree: scene.drag_tree,
        drag_tree_colours: r.drag_tree_colours.clone().unwrap_or_default(),
        drag_beams: false,
    };
    scene.ground_weather.sky_average = sky_average;
    // The track's own light tint (track-scene.js `world.userData.ambience`, for weather-scene.js `applyLight`).
    scene.light_tint = r.ambience.as_ref().and_then(|a| a.light_tint).map(|t| t.map(|v| v as f32));
    Adapted { scene, trucks, sky_average, ambience: r.ambience.clone(), triangles, looks }
}

/// One box's update metadata: its full size in feet and its model's origin in the box's frame (4x4 Evolution).
#[derive(Clone, Copy, Debug)]
struct CollisionEntry {
    size: [f64; 3],
    draw_offset: Option<[f64; 3]>,
}

/// GOLD's collision boxes and ramps, keeping the boxes the simulation moves in step with its poses.
#[derive(Clone, Debug, Default)]
pub struct CollisionBoxes {
    entries: Vec<CollisionEntry>,
    by_sit: HashMap<i64, Vec<usize>>,
    boxes: Vec<omc_render::collision_overlay::OverlayBox>,
}

impl CollisionBoxes {
    /// The current drawable boxes, in the order they were built.
    pub fn boxes(&self) -> &[omc_render::collision_overlay::OverlayBox] {
        &self.boxes
    }

    /// Follow the simulation's moved boxes (model origin and rotation, game feet), at the copy nearest the camera.
    pub fn update(&mut self, moved: &[omc_render::MovedObject], world_ft: f64, camera_ft: [f64; 3]) {
        for m in moved {
            let Some(indices) = self.by_sit.get(&m.sit_index) else { continue };
            for &idx in indices {
                let entry = self.entries[idx];
                let mat = &m.matrix;
                let mut pos = m.pos;
                if let Some(off) = entry.draw_offset {
                    pos = [
                        pos[0] - (mat[0] * off[0] + mat[1] * off[1] + mat[2] * off[2]),
                        pos[1] - (mat[3] * off[0] + mat[4] * off[1] + mat[5] * off[2]),
                        pos[2] - (mat[6] * off[0] + mat[7] * off[1] + mat[8] * off[2]),
                    ];
                }
                let pos = omc_rules::replay::nearest_copy(pos, camera_ft, world_ft);
                let base = omc_assets::render_data::to_scene_matrix(mat, &pos);
                self.boxes[idx].matrix = scaled_overlay_matrix(base, entry.size);
            }
        }
    }
}

/// A scene matrix (column-major) with its x, y and z columns multiplied by `size`.
fn scaled_overlay_matrix(mut base: [f32; 16], size: [f64; 3]) -> [f32; 16] {
    for (k, v) in base.iter_mut().take(12).enumerate() {
        *v *= size[k / 4] as f32;
    }
    base
}

/// A box's full size in feet: its model's bounds, else the SIT's width, height, length.
fn overlay_size(bounds: Option<omc_assets::render_data::Bounds>, size_ft: Option<[f64; 3]>) -> Option<[f64; 3]> {
    let size = bounds
        .map(|b| [b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]])
        .or_else(|| size_ft.map(omc_assets::sim_data::sit_size_xyz))
        .unwrap_or([0.0; 3]);
    (!size.iter().all(|v| *v == 0.0)).then_some(size)
}

/// An animated model's bounds over its meshes and every keyframe, for its overlay box.
fn animated_model_size(model: &Model) -> Option<[f64; 3]> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut add = |positions: &[f32]| {
        for p in positions.chunks_exact(3) {
            for k in 0..3 {
                let v = p[k] as f64;
                if v < lo[k] { lo[k] = v; }
                if v > hi[k] { hi[k] = v; }
            }
        }
    };
    for mesh in &model.meshes {
        add(&mesh.positions);
    }
    for frame in &model.keyframes {
        for (positions, _) in &frame.meshes {
            add(positions);
        }
    }
    (0..3).all(|k| hi[k] >= lo[k]).then(|| [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]])
}

/// GOLD's collision boxes and ramps as drawn (render/collision-overlay.js `place` and `overlayItems`): collision boxes,
/// ramps and animated drive-through or camera-facing objects that have no collision box, each sized by its model's
/// bounds (for an animated object over all its frames) else the SIT, turned by its angles or placement matrix.
fn collision_overlay_model(sim: &omc_assets::sim_data::TrackSim, render: Option<&RenderData>) -> CollisionBoxes {
    fn push(out: &mut CollisionBoxes, matrix: [f32; 16], ramp: bool, size: [f64; 3], draw_offset: Option<[f64; 3]>, key: Option<i64>) {
        let idx = out.boxes.len();
        out.entries.push(CollisionEntry { size, draw_offset });
        out.boxes.push(omc_render::collision_overlay::OverlayBox { matrix: scaled_overlay_matrix(matrix, size), ramp });
        if let Some(sit) = key {
            out.by_sit.entry(sit).or_default().push(idx);
        }
    }
    let mut out = CollisionBoxes::default();
    for b in &sim.boxes {
        let Some(size) = overlay_size(b.bounds, b.size_ft) else { continue };
        let mut m = [0.0; 9];
        openphotex_sim::mtm2::euler_to_matrix(b.theta, b.phi, b.psi, &mut m);
        let base = omc_assets::render_data::to_scene_matrix(&m, &b.position_ft);
        push(&mut out, base, false, size, b.draw_offset, Some(b.sit_index as i64));
    }
    for r in &sim.ramps {
        let Some(size) = overlay_size(r.bounds, r.size_ft) else { continue };
        let mut m = [0.0; 9];
        openphotex_sim::mtm2::euler_to_matrix(r.theta, r.phi, r.psi, &mut m);
        let base = omc_assets::render_data::to_scene_matrix(&m, &r.position_ft);
        push(&mut out, base, true, size, None, None);
    }
    if let Some(render) = render {
        for object in &render.objects {
            if let Some(si) = object.sit_index {
                if out.by_sit.contains_key(&(si as i64)) { continue; }
            }
            let Some(model) = render.models.get(object.model) else { continue };
            let animated = model.keyframes.len() > 1;
            if !animated && !object.moving { continue; }
            let size = if animated {
                animated_model_size(model)
            } else {
                model.bounds.map(|b| [b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]])
            };
            let Some(size) = size else { continue };
            if size.iter().all(|v| *v == 0.0) { continue; }
            push(&mut out, object.matrix, false, size, None, object.sit_index.map(|si| si as i64));
        }
    }
    out
}

/// GOLD's collision boxes and ramps for a full track build, including animated objects that have no collision box.
pub fn collision_overlay_boxes(sim: &omc_assets::sim_data::TrackSim, render: &RenderData) -> CollisionBoxes {
    collision_overlay_model(sim, Some(render))
}

/// GOLD's collision boxes and ramps as drawn (render/collision-overlay.js `place`): each centred on its position, turned
/// by its angles, sized by its model's bounds when it has one, else by the SIT; one with no size or no place is left out.
#[cfg_attr(not(test), allow(dead_code))]
pub fn collision_boxes(sim: &omc_assets::sim_data::TrackSim) -> Vec<omc_render::collision_overlay::OverlayBox> {
    collision_overlay_model(sim, None).boxes
}

/// The race's course as the racing line takes it (race.js `straights = raceCourse`): each entry's ends and type.
pub fn line_straights(course: Option<&[openphotex_sim::mtm2::SitStraightInput]>) -> Vec<omc_rules::race_line::LineStraight> {
    course
        .unwrap_or_default()
        .iter()
        .map(|s| omc_rules::race_line::LineStraight { start_ft: s.start_ft, end_ft: s.end_ft, ctype: Some(s.ctype) })
        .collect()
}

/// The ground boxes and ramps the racing line lies on (race.js `createLineGround`; CP4 beta 0.56), or None without any.
pub fn line_ground(sim: &omc_assets::sim_data::TrackSim) -> Option<omc_rules::line_ground::LineGround> {
    use openphotex_sim::mtm2::{create_ramp, RampSource};
    let boxes = omc_rules::ground_boxes::CoverTest::new(sim.ra0.as_deref(), sim.ra1.as_deref(), sim.ground_box_v6, sim.world_cells.max(1));
    let ramps = sim.ramps.iter().filter_map(|r| {
        let src = RampSource { position_ft: Some(r.position_ft), theta: r.theta, phi: r.phi, psi: r.psi, size_ft: r.size_ft, ..Default::default() };
        create_ramp(&src, r.bounds.as_ref().map(|b| openphotex_sim::mtm2::ModelBounds { min: b.min, max: b.max }).as_ref())
    });
    omc_rules::line_ground::LineGround::new(boxes, ramps.collect())
}

/// Community Patch 3's racing line (render/race-line.js `createRaceLine`, Options' "Racing line") as Community Patch 4
/// beta 0.54 hotfix 4 draws it (CP4_EXE_ANALYSIS.md 21.5 in OpenMTM2): a line through the course's straights' ends,
/// each piece of it at most 24 ft (128 to a line), 0.35 ft over the height found under each piece's ends (the surface
/// models, else the drawn ground: `height(x, z, c)`, omc-rules `surface_models::LineHeights`), yellow (`0xffd400`),
/// drawn with the debug view's lines, in a Circuit or a Rally only. As the port, every line is drawn, the fog and the
/// draw distance taking the far ones.
pub fn race_line(
    on: bool, mode: &str, straights: &[omc_rules::race_line::LineStraight], height: &mut dyn FnMut(f64, f64, f64, f64) -> omc_rules::race_line::LineSample,
) -> Vec<omc_render::SceneLine> {
    if !on || !(mode == "circuit" || mode == "rally") || straights.is_empty() {
        return Vec::new();
    }
    let points = omc_rules::race_line::race_line_points(straights, height);
    points.as_chunks::<2>().0.iter().map(|p| omc_render::SceneLine { points: p.iter().map(|q| [q[0] as f32, q[1] as f32, -q[2] as f32]).collect(), color: [0xff, 0xd4, 0x00, 255], closed: false }).collect()
}

/// The drag strip's lines on the ground (render/drag-beams.js `createDragBeams`): every checkpoint's line
/// (`drag_strip_lines`) as a white band 0.4 ft wide laid 0.3 ft over the ground (`height` at game x, z), in pieces of
/// 2 ft so it follows the ground; drawn from both sides, over what it lies on, not writing depth. `None` with no line.
/// Each terrain cell's colour as the land in "Reflective water" shows it (game/water.js `landTones` over
/// game/lighting.js `tileTones`: the mean of the texture the cell's `.CLR` word names), for omc-render's water.
pub fn land_tones(r: &RenderData, clr: &[u16]) -> Option<Vec<u8>> {
    let a = &r.terrain.atlas;
    if a.rgba.is_empty() || clr.len() != 256 * 256 {
        return None;
    }
    let tones = omc_rules::lighting::tile_tones(&a.rgba, a.width, a.tile_side, a.padding, a.slots as usize);
    let mean = omc_rules::lighting::mean_tone(Some(&a.rgba));
    Some(omc_rules::water::land_tones(Some(clr), Some(&tones), mean, 256))
}

/// Community Patch 4's Normal-Water for the race (track-build.js `loadWaterDetail`): the track's `_WMSK` (its red channel)
/// at full strength, else with Always On Normal-Water a black mask at the slider's strength; the track's `_WDTL` or the
/// generated map. None when neither asks.
pub fn water_detail(r: &RenderData, n: &omc_rules::settings::Cp4Normals) -> Option<omc_render::water::WaterDetail> {
    let (mask, strength) = match &r.water_mask {
        Some(m) => ((m.width as u32, m.height as u32, m.rgba.chunks(4).map(|p| p[0]).collect()), 1.0),
        None if n.water_always => ((4, 4, vec![0; 16]), (n.water_strength / 100.0) as f32),
        None => return None,
    };
    let normal = r.water_detail.as_ref().map(|d| (d.width as u32, d.height as u32, d.rgba.clone()));
    Some(omc_render::water::WaterDetail { mask, normal, strength, world_ft: r.world_ft as f32 })
}

/// CLOUDENV for MTM2's truck reflections in `weather` (worker/env-map.js `truckEnvMap`), for the renderer; it draws them
/// only while Options asks.
pub fn truck_env(vfs: &omc_assets::pod_set::PodSet, weather: i32) -> Option<(u32, Vec<u8>)> {
    omc_assets::effects_art::truck_env_map(vfs, weather).filter(|i| i.width == i.height).map(|i| (i.width as u32, i.rgba))
}

pub fn drag_beams_mesh(checkpoints: &[openphotex_sim::mtm2::world::checkpoints::Mtm2Checkpoint], height: &dyn Fn(f64, f64) -> f64) -> Option<SceneMesh> {
    const WIDTH_FT: f64 = 0.4;
    const LIFT_FT: f64 = 0.3;
    const PIECE_FT: f64 = 2.0;
    let lines = omc_sim::drag_race::drag_strip_lines(checkpoints);
    if lines.is_empty() {
        return None;
    }
    let mut out = SceneMesh::default();
    for line in &lines {
        let (dx, dz) = (line.b[0] - line.a[0], line.b[1] - line.a[1]);
        let pieces = (dx.hypot(dz) / PIECE_FT).ceil().max(1.0) as usize;
        let half = [line.across[0] * WIDTH_FT / 2.0, line.across[1] * WIDTH_FT / 2.0];
        let first = out.vertex_count() as u32;
        for k in 0..=pieces {
            let (x, z) = (line.a[0] + dx * k as f64 / pieces as f64, line.a[1] + dz * k as f64 / pieces as f64);
            for side in [-1.0, 1.0] {
                let (px, pz) = (x + half[0] * side, z + half[1] * side);
                // Game feet to the scene: z is mirrored.
                out.positions.extend([px as f32, (height(px, pz) + LIFT_FT) as f32, -pz as f32]);
                out.normals.extend([0.0, 1.0, 0.0]);
            }
            let v = first + k as u32 * 2;
            if k < pieces {
                out.indices.extend([v, v + 1, v + 2, v + 1, v + 3, v + 2]);
            }
        }
    }
    let material = Material { double_sided: true, blended: true, depth_bias: true, lighting: Lighting::Unlit, ..Default::default() };
    out.parts.push(MeshPart { first_index: 0, index_count: out.indices.len() as u32, material });
    Some(out)
}

/// Custom Patch: sample the bright parts of the original lamp art once, not every frame.
fn beacon_colour(rgba: &[u8]) -> Option<[f64; 3]> {
    let mut rgb = [0.0_f64; 3];
    for px in rgba.chunks_exact(4) {
        let a = f64::from(px[3]) / 255.0;
        let peak = f64::from(*px[..3].iter().max()?) / 255.0;
        if peak < 0.08 || a < 0.05 { continue; }
        let weight = a * peak.powi(3);
        for i in 0..3 { rgb[i] += weight * (f64::from(px[i]) / 255.0).powf(2.2); }
    }
    let peak = rgb.into_iter().fold(0.0_f64, f64::max);
    (peak > 0.0).then(|| rgb.map(|c| c / peak))
}

/// Explicit type-4 beacons and the named retail truck's animated auxiliary lamps emit beacon light. The TRK controls
/// placement, switches, timing and rotation; no fixed red/blue sequence is superimposed.
fn beacon_lamps(r: &RenderData, t: &TruckRender) -> Vec<crate::race_looks::BeaconLamp> {
    let name: String = t.name.chars().filter(|c| c.is_ascii_alphanumeric()).flat_map(char::to_lowercase).collect();
    let patrol = name.contains("monsterpatrol");
    t.lights.iter().enumerate().filter_map(|(i, l)| {
        if (!patrol && l.kind != 4) || matches!(l.kind, 0 | 1 | 3 | 5) || !(l.spin.abs() > 1e-6 || (l.ms_on > 0.0 && l.ms_off > 0.0)) {
            return None;
        }
        let colour_from_name = |name: &str| {
            let name = name.to_ascii_uppercase();
            if name.contains("RED") { Some([1.0, 0.0, 0.0]) }
            else if name.contains("BLUE") { Some([0.0, 0.0, 1.0]) }
            else if name.contains("WHITE") || name == "LITEFUZZ.RAW" { Some([1.0; 3]) }
            else { None }
        };
        let from_texture = |id: Option<TextureId>| id.and_then(|id| r.textures.get(id)).and_then(|tex| beacon_colour(&tex.rgba));
        // The original Monster Patrol uses HEADLITE for both white and blue lenses:
        // its cone's art (BLUEFUZZ, REDFUZZ or LITEFUZZ) defines the actual beam colour.
        let colour = if l.cone_length > 0.0 {
            colour_from_name(&l.cone_texture).or_else(|| from_texture(l.cone_texture_id))
        } else { None }
            .or_else(|| from_texture(l.source_texture))
            .or_else(|| colour_from_name(&l.source))?;
        Some(crate::race_looks::BeaconLamp { lamp: i, colour })
    }).collect()
}

/// Custom Patch: the original coloured cone textures explicitly select a beam colour.
fn coloured_beam_channel(l: &omc_assets::render_data::TruckLight) -> Option<usize> {
    if !matches!(l.kind, 0 | 3) || l.cone_length <= 0.0 { return None; }
    match l.cone_texture.to_ascii_uppercase().as_str() {
        "REDFUZZ.RAW" => Some(0),
        "BLUEFUZZ.RAW" => Some(2),
        _ => None,
    }
}

/// Headlights use 60% coloured light and 40% neutral white, in linear RGB.
const HEADLIGHT_WHITE_SHARE: f64 = 0.4;

fn headlight_beam_tone(l: &omc_assets::render_data::TruckLight) -> Option<[f64; 3]> {
    let channel = coloured_beam_channel(l)?;
    // Only the main headlights get the lighter filter; keep the existing roof light tones.
    let mut tone = [if l.kind == 0 { HEADLIGHT_WHITE_SHARE } else { 0.0 }; 3];
    tone[channel] = 1.0;
    Some(tone)
}

/// Convert the classic (sRGB) cone texture to the same filter used by the rich shaft and surface pools.
/// The strongest channel retains the original pattern and black stays black; alpha is unchanged.
fn filtered_headlight_pixels(pixels: &[u8], channel: usize) -> Vec<u8> {
    let white: [u8; 256] = std::array::from_fn(|i| {
        let s = i as f64 / 255.0;
        let linear = if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) };
        srgb_byte(linear * HEADLIGHT_WHITE_SHARE)
    });
    let mut out = pixels.to_vec();
    for pixel in out.chunks_exact_mut(4) {
        let peak = pixel[0].max(pixel[1]).max(pixel[2]);
        pixel[..3].fill(white[peak as usize]);
        pixel[channel] = peak;
    }
    out
}

fn dedicated_lamp_art(source: &str) -> bool {
    !source.is_empty() && !["HEADLITE.RAW", "BRAKLITE.RAW", "BRLITE.RAW"].iter().any(|name| source.eq_ignore_ascii_case(name))
}

/// A truck's TRK lamps as the rules read them.
fn rule_lamps(t: &TruckRender) -> Vec<omc_rules::truck_lights::Lamp> {
    t.lights
        .iter()
        .map(|l| omc_rules::truck_lights::Lamp { kind: l.kind, pos: l.pos, heading: l.heading, pitch: l.pitch, spin: l.spin, ms_on: l.ms_on, ms_off: l.ms_off, cone_length: l.cone_length, cone_base: l.cone_base, cone_rim: l.cone_rim, radius: l.radius, beam_tone: headlight_beam_tone(l), beacon_tone: None })
        .collect()
}

fn rule_lamps_with_beacons(t: &TruckRender, beacons: &[crate::race_looks::BeaconLamp]) -> Vec<omc_rules::truck_lights::Lamp> {
    let mut lamps = rule_lamps(t);
    for b in beacons {
        if let Some(l) = lamps.get_mut(b.lamp) { l.beacon_tone = Some(b.colour); }
    }
    lamps
}

/// A 4x4 Evolution truck's lens groups that glow (truck-object.js `createEvoLampGlow`, game/truck-lights.js
/// `evoLampGroup`, `evoLampLights`): each body mesh of a lamp group paired with a TRK light, as `(mesh, lamp, passes)`.
/// Empty for a truck with none (every MTM truck).
fn evo_glow_groups(t: &TruckRender) -> Vec<(usize, usize, f64)> {
    use omc_rules::truck_lights as tl;
    let Some(body) = t.parts.iter().find(|x| x.role == "body") else { return Vec::new() };
    if t.game.is_none() || t.lights.is_empty() {
        return Vec::new();
    }
    let lamps = rule_lamps(t);
    let paired = tl::evo_lamp_lights(&lamps);
    body.model
        .meshes
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.positions.is_empty())
        .filter_map(|(k, m)| {
            let group = tl::evo_lamp_group(&m.group_name)?;
            let lamp = paired.iter().find(|(g, _)| *g == group)?.1;
            Some((k, lamp, tl::evo_lamp_passes(group)))
        })
        .collect()
}

/// `more` after what `mesh` has: its vertices' and its indices' places in it. An array one of the two lacks is filled
/// for it (a normal straight up, white, the art's corner), as the renderer reads each by its length.
fn append(mesh: &mut SceneMesh, more: SceneMesh) -> (std::ops::Range<u32>, std::ops::Range<u32>) {
    let (n, m) = (mesh.positions.len() / 3, more.positions.len() / 3);
    let first = mesh.indices.len() as u32;
    fn join<T: Copy>(a: &mut Vec<T>, b: Vec<T>, n: usize, m: usize, fill: &[T]) {
        if a.is_empty() && b.is_empty() {
            return;
        }
        let each = fill.len();
        a.extend(fill.iter().cycle().skip(a.len() % each).take((n * each).saturating_sub(a.len())));
        let short = (m * each).saturating_sub(b.len());
        a.extend(b);
        a.extend(fill.iter().cycle().skip(a.len() % each).take(short));
    }
    join(&mut mesh.uvs, more.uvs, n, m, &[0.0, 0.0]);
    join(&mut mesh.normals, more.normals, n, m, &[0.0, 1.0, 0.0]);
    join(&mut mesh.colors, more.colors, n, m, &[255; 4]);
    mesh.positions.extend(more.positions);
    mesh.indices.extend(more.indices.iter().map(|i| i + n as u32));
    mesh.parts.extend(more.parts.into_iter().map(|p| MeshPart { first_index: p.first_index + first, ..p }));
    (n as u32..(n + m) as u32, first..mesh.indices.len() as u32)
}

/// A truck's parts by role (`createTruckObject`): the body at the origin, each corner's tire (its own, else the left
/// or right one by the side it is on) about its hub, the axles about their middles.
fn truck_model(p: &mut Packer<'_>, r: &RenderData, t: &TruckRender, look: Look) -> TruckModel {
    let part = |role: &str| t.parts.iter().find(|x| x.role == role).map(|x| &x.model);
    let mesh = |p: &mut Packer<'_>, m: Option<&Model>, scope: MaterialScope| {
        m.map(|m| model_mesh_ctx(p, r, m, look, PbrCtx { scope, truck: Some(&t.file), model: Some(&m.name) })).unwrap_or_default()
    };
    let hubs: [[f64; 3]; 4] = std::array::from_fn(|i| t.anchors.get(i).copied().flatten().unwrap_or([0.0; 3]));
    let corners = ["tireFR", "tireFL", "tireRR", "tireRL"];
    let wheels = std::array::from_fn(|i| {
        let side = if hubs[i][0] < 0.0 { part("tireLeft") } else { part("tireRight") };
        mesh(p, part(corners[i]).or(side), MaterialScope::TruckTire)
    });
    let axles = [
        mesh(p, part("axleFront").or(part("axle")), MaterialScope::TruckAxle),
        mesh(p, part("axleRear").or(part("axle")), MaterialScope::TruckAxle),
    ];
    let lift = t.tire_lift.clone().unwrap_or_default();
    // The bars and shocks (truck-object.js `ribbons`): Lambert, or brushed/chrome steel PBR with pack maps when enabled.
    let ribbon = |p: &mut Packer<'_>, id: Option<TextureId>, tex_name: &str| {
        let texture = id.and_then(|id| p.texture(r, id));
        let pbr = (p.pbr.is_some() && look != Look::Classic).then(|| {
            let pb = p.pbr.unwrap();
            let stem = asset_stem(tex_name);
            let q = MaterialQuery {
                scope: MaterialScope::TruckSuspension,
                track: pb.track,
                truck: Some(&t.file),
                texture: (!tex_name.is_empty()).then_some(tex_name),
                ..Default::default()
            };
            let res = pb.packs.stack.resolve(&q);
            let diff = id.and_then(|tid| r.textures.get(tid)).map(|tx| (tx.width, tx.height, tx.rgba.as_slice()));
            let maps = pb.packs.build_pbr_maps(&stem, diff, &res, None, None);
            let (normal_layer, orm_layer, emissive_layer) = if let Some(tref) = texture {
                (
                    maps.normal.as_ref().and_then(|img| p.pbr_image_layer(img, tref, true)),
                    maps.orm.as_ref().and_then(|img| p.pbr_image_layer(img, tref, true)),
                    maps.emissive.as_ref().and_then(|img| p.pbr_image_layer(img, tref, false)),
                )
            } else {
                (None, None, None)
            };
            PbrMaterial {
                normal_layer,
                orm_layer,
                emissive_layer,
                roughness: res.roughness,
                metallic: res.metallic,
                clearcoat: res.clearcoat,
                clearcoat_roughness: res.clearcoat_roughness,
                normal_scale: res.normal_strength,
                ao_strength: res.ao_strength,
                f0_dielectric: res.dielectric_f0(),
                emissive_color: res.emissive_color,
                emissive_strength: res.emissive_strength,
                emissive_night_only: res.emissive_night_only,
                wet_roughness: res.wet_roughness,
                wet_darken: res.wet_darken,
                ..Default::default()
            }
        });
        Material {
            texture,
            color: if texture.is_some() { [255; 4] } else { rgb(0x606060) },
            double_sided: true,
            lighting: if look == Look::Classic { Lighting::Flat } else { Lighting::Smooth },
            pbr,
            ..Default::default()
        }
    };
    let suspension = t.suspension.as_ref().map(|s| TruckRibbons {
        axlebar: s.axlebar,
        driveshaft: s.driveshaft,
        bar: ribbon(p, s.bar_texture, &s.bar_texture_name),
        shock: ribbon(p, s.shock_texture, &s.shock_texture_name),
        evo: s.evo,
    });
    // Stock flare sprites carry no glass outline. Use the optical glow for those, and otherwise
    // keep the original lamp bitmap, including its own falloff.
    let lamps = t
        .lights
        .iter()
        .map(|l| TruckLamp {
            main_headlight: l.kind == 0,
            lens: l.source_texture.filter(|_| dedicated_lamp_art(&l.source)).and_then(|id| p.texture(r, id)),
            radius: l.radius as f32,
            beam: (l.cone_length > 0.0).then(|| Beam { length: l.cone_length as f32, base: l.cone_base as f32, rim: l.cone_rim as f32, fuzz: l.cone_texture_id.and_then(|id| {
                if let Some(channel) = coloured_beam_channel(l).filter(|_| l.kind == 0) {
                    p.filtered_headlight_texture(r, id, channel)
                } else {
                    p.texture(r, id)
                }
            }) }),
        })
        .collect();
    // A 4x4 Evolution truck's lens groups again, as their glow (truck-object.js `createEvoLampGlow`): each in its own
    // art, added to the picture, unlit, not writing depth; its brightness is the race's.
    let glows = evo_glow_groups(t)
        .into_iter()
        .filter_map(|(k, _, _)| {
            let mesh = &part("body")?.meshes[k];
            let texture = mesh.texture.and_then(|id| p.texture(r, id));
            let n = mesh.positions.len() / 3;
            let mut uvs = mesh.uvs.clone();
            uvs.resize(n * 2, 0.0);
            let material = Material { texture, color: [255; 4], double_sided: mesh.double_sided, blended: true, additive: true, lighting: Lighting::Unlit, ..Default::default() };
            Some(SceneMesh { positions: mesh.positions[..n * 3].to_vec(), uvs, indices: (0..n as u32).collect(), parts: vec![MeshPart { first_index: 0, index_count: n as u32, material }], ..Default::default() })
        })
        .collect();
    // A destructible truck's parts after its frame, in the one mesh (`TruckPart`).
    let mut body = mesh(p, part("body"), MaterialScope::TruckBody);
    let destructible = t
        .destructible
        .iter()
        .map(|d| {
            let (vertices, indices) = append(&mut body, mesh(p, d.model.as_ref(), MaterialScope::TruckBody));
            omc_render::TruckPart { vertices, indices, pivot: d.spec.pivot, hinge: d.spec.hinge, lights: d.lights.clone() }
        })
        .collect();
    // Its flags (truck-flags.js): Lambert, two-sided; a PNG's or TGA's see-through texels are holes, a .RAW is whole.
    let flags = t
        .flags
        .iter()
        .filter_map(|f| {
            let art = f.texture.and_then(|id| r.textures.get(id))?;
            let material = Material {
                texture: Some(p.texture(r, f.texture?)?),
                cutout: art.source != omc_assets::render_data::ArtSource::Raw,
                double_sided: true,
                lighting: if look == Look::Classic { Lighting::Flat } else { Lighting::Smooth },
                ..Default::default()
            };
            Some(omc_render::TruckFlag { spec: f.spec, material, inset: [0.5 / art.width as f32, 0.5 / art.height as f32] })
        })
        .collect();
    TruckModel {
        flags,
        glows,
        lamps,
        body,
        destructible,
        wheels,
        axles,
        hubs,
        tire_lift: std::array::from_fn(|i| lift.get(i).copied().unwrap_or(0.0)),
        driveshaft: if suspension.is_some() { mesh(p, part("driveshaft"), MaterialScope::TruckDriveshaft) } else { SceneMesh::default() },
        suspension,
        hull: t.scrape_points.clone(),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::model::bin::BinMaterial;

    #[test]
    fn only_dedicated_lamp_art_supplies_a_bitmap() {
        for name in ["", "HEADLITE.RAW", "braklite.raw", "BrLite.RAW"] {
            assert!(!dedicated_lamp_art(name));
        }
        assert!(dedicated_lamp_art("CUSTOM.RAW"));
    }

    #[test]
    fn animated_beacons_use_the_original_lens_colours() {
        use omc_assets::render_data::{ArtSource, Texture, TruckLight};
        let r = RenderData { textures: vec![Texture { name: "RED.RAW".into(), width: 2, height: 1, rgba: vec![255, 0, 0, 255, 255, 255, 255, 0], source: ArtSource::Generated, has_alpha: true }], ..Default::default() };
        let mut truck = TruckRender {
            name: "Monster Patrol".into(),
            lights: vec![
                TruckLight { kind: -1, spin: 3.0, source_texture: Some(0), ..Default::default() },
                TruckLight { kind: 4, ms_on: 100.0, ms_off: 200.0, source: "BLUE.RAW".into(), ..Default::default() },
                TruckLight { kind: 0, source_texture: Some(0), ..Default::default() },
                TruckLight { kind: 1, spin: 1.0, source_texture: Some(0), ..Default::default() },
            ],
            ..Default::default()
        };
        let b = beacon_lamps(&r, &truck);
        assert_eq!(b.len(), 2);
        assert_eq!((b[0].lamp, b[0].colour), (0, [1.0, 0.0, 0.0]));
        assert_eq!((b[1].lamp, b[1].colour), (1, [0.0, 0.0, 1.0]));
        assert_eq!(beacon_colour(&[255, 255, 255, 255]), Some([1.0; 3]));
        assert!(beacon_colour(&[255, 255, 255, 0]).is_none());
        truck.name = "Another Truck".into();
        let other = beacon_lamps(&r, &truck);
        assert_eq!(other.len(), 1, "explicit type-4 beacon also works on other trucks");
        assert_eq!(other[0].lamp, 1);
        let rules = rule_lamps_with_beacons(&truck, &other);
        assert_eq!(rules[1].beacon_tone, Some([0.0, 0.0, 1.0]));
        assert_eq!(rules[0].beacon_tone, None);
    }

    #[test]
    fn headlight_cone_art_sets_colour_without_recolouring_ordinary_lamps() {
        use omc_assets::render_data::TruckLight;
        use omc_rules::truck_lights as tl;
        let light = |kind, texture: &str| TruckLight {
            kind, cone_length: 75.0, cone_texture: texture.into(), ..Default::default()
        };
        let truck = TruckRender {
            lights: vec![light(0, "redfuzz.raw"), light(0, "BLUEFUZZ.RAW"),
                light(0, "LITEFUZZ.RAW"), light(1, "REDFUZZ.RAW"), light(3, "LITEFUZZ.RAW"), light(3, "REDFUZZ.RAW")],
            ..Default::default()
        };
        let lamps = rule_lamps(&truck);
        assert_eq!(tl::lamp_tone(&lamps[0]), Some([1.0, 0.4, 0.4]));
        assert_eq!(tl::lamp_tone(&lamps[1]), Some([0.4, 0.4, 1.0]));
        assert_eq!(tl::lamp_tone(&lamps[5]), Some([1.0, 0.0, 0.0]), "roof lamps keep their original tone");
        assert_eq!(tl::lamp_tone(&lamps[2]), Some([1.0, 0.92, 0.8]));
        assert_eq!(tl::lamp_tone(&lamps[3]), Some([1.0, 0.045, 0.02]));
        assert_eq!(tl::headlight_pool(&lamps[2..]).unwrap().colour, tl::POOL_COLOUR);
        assert_eq!(tl::headlight_pool(&lamps[..1]).unwrap().colour, [1.0, 0.4, 0.4]);
        assert_eq!(tl::headlight_pool(&lamps[1..2]).unwrap().colour, [0.4, 0.4, 1.0]);
    }

    #[test]
    fn classic_headlight_filter_preserves_black_intensity_pattern_and_original_texture() {
        use omc_assets::render_data::{ArtSource, Texture};
        let raw = vec![255, 0, 0, 255, 0, 0, 0, 123, 128, 0, 0, 255];
        assert_eq!(filtered_headlight_pixels(&raw, 0), vec![255, 170, 170, 255, 0, 0, 0, 123, 128, 83, 83, 255]);
        assert_eq!(&filtered_headlight_pixels(&raw, 2)[..4], &[170, 170, 255, 255]);
        let r = RenderData { textures: vec![Texture { name: "TEST".into(), width: 3, height: 1,
            rgba: raw.clone(), source: ArtSource::Raw, has_alpha: true }], ..Default::default() };
        let mut p = Packer::default();
        let plain = p.texture(&r, 0).unwrap();
        let filtered = p.filtered_headlight_texture(&r, 0, 0).unwrap();
        assert_ne!(plain, filtered);
        assert_eq!(p.filtered_headlight_texture(&r, 0, 0), Some(filtered));
        assert_eq!(p.arrays[plain.array as usize].layers[plain.layer as usize], raw);
    }

    /// Optional retail-data regression for the original coloured headlight definitions.
    #[test]
    fn retail_coloured_headlights_follow_the_trk_cone_art() {
        use omc_assets::install::mount_file_as;
        use omc_assets::palette::PaletteResolver;
        use omc_assets::pod_set::PodSet;
        use omc_assets::truck::build_truck_render;
        use omc_rules::truck_lights as tl;
        let Some(path) = std::env::var_os("OMC_PATROL_POD") else { eprintln!("skipped: set OMC_PATROL_POD to TRUCK2.POD"); return };
        let vfs = PodSet::new(vec![mount_file_as(std::path::Path::new(&path), "TRUCK2.POD", "MTM2").unwrap()]);
        let palettes = PaletteResolver::new(&vfs, "MTM2", None);
        for (name, colour, tone) in [
            ("DIGGER.TRK", [1.0, 0.4, 0.4], [1.0, 0.4, 0.4]),
            ("HITMAN.TRK", [1.0, 0.4, 0.4], [1.0, 0.4, 0.4]),
            ("EQUALIZR.TRK", [0.4, 0.4, 1.0], [0.4, 0.4, 1.0]),
            ("BIGFOOT.TRK", tl::POOL_COLOUR, [1.0, 0.92, 0.8]),
        ] {
            let built = build_truck_render(&vfs, name, &palettes).unwrap();
            let lamps = rule_lamps(&built.render);
            let heads: Vec<_> = lamps.iter().filter(|l| l.kind == 0 && tl::throws_beam(l)).collect();
            assert!(!heads.is_empty(), "{name}");
            assert!(heads.iter().all(|l| tl::lamp_tone(l) == Some(tone)), "{name}");
            assert_eq!(tl::headlight_pool(&lamps).unwrap().colour, colour, "{name}");
        }
    }

    /// Optional retail-data regression; the POD remains external to the source tree.
    #[test]
    fn monster_patrol_retail_beacon_uses_all_three_original_colours() {
        use omc_assets::install::mount_file_as;
        use omc_assets::palette::PaletteResolver;
        use omc_assets::pod_set::PodSet;
        use omc_assets::truck::build_truck_render;
        use omc_assets::render_data::lamp_texture_key;
        use crate::race_looks::beacon_pools;
        use omc_rules::truck_lights::{LampState, POOL_STRENGTH};
        let Some(path) = std::env::var_os("OMC_PATROL_POD") else { eprintln!("skipped: set OMC_PATROL_POD to TRUCK2.POD"); return };
        let vfs = PodSet::new(vec![mount_file_as(std::path::Path::new(&path), "TRUCK2.POD", "MTM2").unwrap()]);
        let palettes = PaletteResolver::new(&vfs, "MTM2", None);
        let built = build_truck_render(&vfs, "MONSTER.TRK", &palettes).expect("Monster Patrol");
        let mut truck = built.render;
        let r = RenderData { textures: built.textures, ..Default::default() };
        for l in &mut truck.lights {
            l.source_texture = r.textures.iter().position(|t| t.name == lamp_texture_key(&l.source));
            l.cone_texture_id = r.textures.iter().position(|t| t.name == lamp_texture_key(&l.cone_texture));
        }
        let b = beacon_lamps(&r, &truck);
        assert_eq!(b.len(), 7);
        for (colour, count) in [([1.0, 0.0, 0.0], 4), ([0.0, 0.0, 1.0], 2), ([1.0; 3], 1)] {
            assert_eq!(b.iter().filter(|l| l.colour == colour).count(), count);
        }
        let lamps = rule_lamps_with_beacons(&truck, &b);
        let pose = omc_render::TruckPose { pos: [0.0; 3], matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], axles: [(0.0, 0.0); 2], steer: 0.0, rear_steer: 0.0, tire_angles: [0.0; 4], scale: 1.0 };
        let lit = LampState { lamps: 2, night: true, ..Default::default() };
        for clock in [0.0, 250.0, 500.0, 750.0] {
            let pools = beacon_pools(&pose, &lamps, &b, &lit, &[], 0.0, clock);
            assert_eq!(pools.len(), 7, "all individual emitters represented at {clock}");
            assert_eq!(pools.iter().filter(|p| p.colour == [1.0, 0.0, 0.0]).count(), 4);
            assert_eq!(pools.iter().filter(|p| p.colour == [0.0, 0.0, 1.0]).count(), 2);
            assert_eq!(pools.iter().filter(|p| p.colour == [1.0; 3]).count(), 1);
            assert!((pools.iter().map(|p| f64::from(p.intensity)).sum::<f64>() - POOL_STRENGTH * 0.5).abs() < 1e-6);
            let red = pools.iter().find(|p| p.colour == [1.0, 0.0, 0.0]).unwrap();
            let blue = pools.iter().find(|p| p.colour == [0.0, 0.0, 1.0]).unwrap();
            let white = pools.iter().find(|p| p.colour == [1.0; 3]).unwrap();
            if clock == 250.0 {
                assert!(red.target[0] < red.position[0] && blue.target[0] > blue.position[0] && white.target[0] > white.position[0]);
            }
        }
        assert!(beacon_pools(&pose, &lamps, &b, &LampState::default(), &[], 0.0, 0.0).is_empty());
    }

    fn record(flags: u32) -> BinMaterial {
        BinMaterial { id: 1, flags, reflectivity: 0.0, fresnel_bias: 0.0, fresnel_strength: 0.0, base_alpha: 0.5, spec_power: 32.0, emissive: 0.6, tint: [1.0, 0.0, 0.0], alpha_ref: 64, translucency: 0 }
    }

    #[test]
    fn a_part_at_an_opacity_blends_by_it() {
        let mesh = ModelMesh { opacity: Some(64.0 / 255.0), cutout: true, double_sided: true, frame_seconds: 1.0 / 64.0, color: Some(0x00ff00), ..Default::default() };
        let m = model_material(&mut Packer::default(), &RenderData::default(), &mesh, Look::Enhanced);
        assert_eq!((m.color[3], m.blended, m.cutout, m.double_sided, m.writes_depth()), (64, true, false, true, false));
        assert_eq!(m.frame_seconds, 1.0 / 64.0);
    }

    /// ZooN MooN's track lights (TRACKL~1.BIN: FULBLACK and FULYELLO in turn): the lamps glow in pitch black, the post
    /// that carries them does not, nor a truck's part, nor one with a material record.
    #[test]
    fn a_scenery_part_with_a_texture_cycle_glows() {
        let texture = |name: &str| omc_assets::render_data::Texture { name: name.into(), width: 2, height: 2, rgba: vec![255; 16], source: omc_assets::render_data::ArtSource::Raw, has_alpha: false };
        let r = RenderData { textures: vec![texture("FULBLACK.RAW"), texture("FULYELLO.RAW")], ..Default::default() };
        let lamp = ModelMesh { texture: Some(0), frame_textures: vec![Some(0), Some(1)], frame_seconds: 0.4959, ..Default::default() };
        let post = ModelMesh { texture: Some(0), ..Default::default() };
        for look in [Look::Classic, Look::Enhanced] {
            let of = |m: &ModelMesh, scope| model_material_ctx(&mut Packer::default(), &r, m, look, PbrCtx { scope, ..Default::default() });
            let m = of(&lamp, MaterialScope::TrackModel);
            assert_eq!((m.lighting, m.frames, m.frame_seconds, m.weather_shade), (Lighting::Unlit, 2, 0.4959, false));
            assert_ne!(of(&post, MaterialScope::TrackModel).lighting, Lighting::Unlit);
            assert_ne!(of(&lamp, MaterialScope::TruckBody).lighting, Lighting::Unlit);
            let recorded = ModelMesh { material: Some(record(mrglmat::LIT)), ..lamp.clone() };
            assert_ne!(of(&recorded, MaterialScope::TrackModel).lighting, Lighting::Unlit);
        }
    }

    fn material_of(flags: u32) -> Material {
        let mesh = ModelMesh { material: Some(record(flags)), color: Some(0x00ff00), ..Default::default() };
        model_material(&mut Packer::default(), &RenderData::default(), &mesh, Look::Enhanced)
    }

    /// A camera-facing card's pitch and roll in its geometry (track-build.js `tilt`, track-scene.js `tiltedParts`): a
    /// quarter roll stands a card drawn on its side up, and tilts apart are drawn apart (`model|facing|<tilt>`).
    #[test]
    fn a_facing_cards_tilt_is_built_into_its_geometry() {
        use omc_assets::render_data::to_scene_matrix;
        use openphotex_sim::mtm2::math::euler_matrix;
        let roll = to_scene_matrix(&euler_matrix(0.0, std::f64::consts::FRAC_PI_2, 0.0), &[0.0; 3]);
        let (mut positions, mut normals) = (vec![0.0, 10.0, 0.0, 3.0, 0.0, 0.0], vec![0.0, 0.0, 1.0, 0.0, 2.0, 0.0]);
        tilt_points(&mut positions, &mut normals, &roll);
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(near(&positions, &[-10.0, 0.0, 0.0, 0.0, 3.0, 0.0]), "{positions:?}");
        assert!(near(&normals, &[0.0, 0.0, 1.0, -1.0, 0.0, 0.0]), "{normals:?}");
        let pitch = to_scene_matrix(&euler_matrix(0.1, 0.0, 0.0), &[0.0; 3]);
        assert_ne!(tilt_key(&roll), tilt_key(&pitch));
        assert_eq!(tilt_key(&roll), tilt_key(&to_scene_matrix(&euler_matrix(0.0, std::f64::consts::FRAC_PI_2, 0.0), &[0.0; 3])));
        // No negative zero in a key: -0 and 0 are one tilt (JavaScript's `toFixed`).
        assert!(!tilt_key(&roll).contains("-0.0000"));
    }

    #[test]
    fn printed_selector_marks_only_original_plate() {
        use omc_assets::render_data::{ArtSource, Texture};
        let r = RenderData { textures: vec![Texture { name: "CPD_SHIFT.RAW".into(), width: 512, height: 512, rgba: vec![], source: ArtSource::Png, has_alpha: false }], ..Default::default() };
        let model = Model { name: "_DEFAULT_CP.BIN".into(), meshes: vec![
            ModelMesh { texture_name: "CPD_SPEEDO.RAW".into(), ..Default::default() },
            ModelMesh { texture_name: "CPD_SHIFT.RAW".into(), texture: Some(0), ..Default::default() },
        ], ..Default::default() };
        let material = Material { texture: Some(TextureRef { array: 0, layer: 0 }), lighting: Lighting::Smooth, ..Default::default() };
        let part = MeshPart { first_index: 0, index_count: 0, material };
        let mut cab = SceneMesh { parts: vec![part, part], ..Default::default() };
        assert!(mark_printed_selector(&mut cab, &[0, 1], &model, &r));
        assert_eq!(cab.parts[0].material, material);
        assert_eq!(cab.parts[1].material, Material { gear_selector: true, ..material });
        assert!(cab.clone().parts[1].material.gear_selector);
        let custom = Model { name: "CUSTOM.BIN".into(), ..model };
        let mut other = SceneMesh { parts: vec![part, part], ..Default::default() };
        assert!(!mark_printed_selector(&mut other, &[0, 1], &custom, &r));
        assert!(other.parts.iter().all(|p| !p.material.gear_selector));
    }

    #[test]
    fn default_atlas_only_lights_instruments_and_offsets_the_switch() {
        use omc_assets::render_data::{ArtSource, Texture};
        let r = RenderData { textures: vec![Texture { name: "CPD_ATLAS.RAW".into(), width: 1024, height: 1024, rgba: vec![], source: ArtSource::Png, has_alpha: false }], ..Default::default() };
        let model = Model { name: "_DEFAULT_CP.BIN".into(), meshes: vec![
            ModelMesh { texture_name: "CPD_ATLAS.RAW".into(), texture: Some(0), ..Default::default() },
            ModelMesh { texture_name: "CPD_PLATE.RAW".into(), ..Default::default() },
        ], ..Default::default() };
        let material = Material { texture: Some(TextureRef { array: 0, layer: 0 }), lighting: Lighting::Smooth, ..Default::default() };
        let mut cab = SceneMesh::default();
        let mut tri = |position: [f32; 3], uv: [f32; 2]| {
            for k in 0..3 {
                cab.positions.extend([position[0] + if k == 1 { 0.02 } else { 0.0 }, position[1] + if k == 2 { 0.02 } else { 0.0 }, position[2]]);
                cab.uvs.extend([uv[0] + if k == 1 { 0.02 } else { 0.0 }, uv[1] + if k == 2 { 0.02 } else { 0.0 }]);
            }
        };
        for i in 0..7 { tri([1.5, 2.5, -2.5], [(i % 4) as f32 * 0.25 + 0.01, (i / 4) as f32 * 0.25 + 0.01]); }
        tri([-1.8, 2.2, 0.1], [0.01, 0.01]); // same atlas tile, elsewhere in the cab
        tri([-2.0, 2.6, -2.949], [0.76, 0.26]); // old coplanar switch decal
        tri([-2.0, 2.6, -2.949], [0.0, 0.0]); // underlying metal
        cab.indices = (0..30).collect();
        cab.parts = vec![
            MeshPart { first_index: 0, index_count: 27, material },
            MeshPart { first_index: 27, index_count: 3, material },
        ];
        let original = cab.clone();
        let mut order = vec![0, 1];
        let flags = default_cab_details(&mut cab, &mut order, &model, &r);
        assert_eq!(flags, vec![false, true, false]);
        assert_eq!(order, vec![0, 0, 1]);
        assert_eq!(cab.parts.iter().map(|p| p.index_count).collect::<Vec<_>>(), vec![6, 21, 3]);
        assert_eq!(cab.triangle_count(), original.triangle_count());
        assert_eq!(cab.uvs, original.uvs);
        for vertex in 0..30 {
            let z = vertex * 3 + 2;
            let delta = if (24..27).contains(&vertex) { 1.0 / 256.0 } else { 0.0 };
            assert_eq!(cab.positions[z], original.positions[z] + delta);
        }
        // The updated cab's decal starts on the middle plane. Do not move it again.
        let mut new_cab = original.clone();
        for vertex in 24..27 { new_cab.positions[vertex * 3 + 2] = -2.945; }
        let original_new = new_cab.positions.clone();
        let mut new_order = vec![0, 1];
        assert_eq!(default_cab_details(&mut new_cab, &mut new_order, &model, &r), vec![false, true, false]);
        assert_eq!(new_cab.positions, original_new);
        let mut custom = original.clone();
        let mut custom_order = vec![0, 1];
        let custom_model = Model { name: "CUSTOM.BIN".into(), ..model };
        assert_eq!(default_cab_details(&mut custom, &mut custom_order, &custom_model, &r), vec![false, false]);
        assert_eq!(custom.positions, original.positions);
        assert_eq!(custom.indices, original.indices);
    }

    #[test]
    fn gear_lamp_material_draws_flat_untextured_symbol() {
        let mut packer = Packer::default();
        let texture = packer.add(3, 1, vec![vec![255, 0, 0, 255, 20, 0, 0, 255, 255, 0, 0, 0]]);
        let material = Material { texture: Some(texture), blended: true, additive: true, color: [255, 0, 0, 128], ..Default::default() };
        let part = MeshPart { first_index: 0, index_count: 0, material };
        let mesh = SceneMesh { parts: vec![part, part], ..Default::default() };
        let lamp = colored_gear_lamp(mesh, &[0, 0], 3, false);
        assert_eq!(lamp.parts.len(), 1);
        let mat = lamp.parts[0].material;
        assert_eq!(mat.color, [55, 255, 95, 255]);
        assert!(mat.blended && !mat.additive && !mat.writes_depth());
        assert!(!mat.cutout && mat.alpha_ref == 0);
        assert!(mat.texture.is_none());
    }

    #[test]
    fn cockpit_needles_self_light_regardless_of_material_colour() {
        let texture = TextureRef { array: 1, layer: 2 };
        let materials = [
            Material { color: [255; 4], texture: Some(texture), cutout: true, ..Default::default() },
            Material { color: [120, 20, 15, 200], ..Default::default() },
            Material { color: [30, 4, 4, 255], ..Default::default() },
            Material { color: [200, 200, 200, 255], ..Default::default() },
            Material { color: [12, 12, 12, 255], ..Default::default() },
            Material { color: [160, 10, 10, 255], texture: Some(texture), ..Default::default() },
        ].map(|m| Material { lighting: Lighting::Smooth, weather_shade: true, emissive: 4, cp3: Some(omc_render::Cp3::default()), ..m });
        let original = SceneMesh {
            positions: vec![0.0; materials.len() * 9],
            uvs: vec![0.0; materials.len() * 6],
            indices: (0..materials.len() as u32 * 3).collect(),
            parts: materials.iter().enumerate().map(|(i, &material)| MeshPart { first_index: i as u32 * 3, index_count: 3, material }).collect(),
            ..Default::default()
        };
        let lit = lit_cockpit_needle(&original);
        assert_eq!(lit.positions, original.positions);
        assert_eq!(lit.uvs, original.uvs);
        assert_eq!(lit.indices, original.indices);
        for (i, part) in lit.parts.iter().enumerate() {
            let expected_color = match i {
                1 => [220, 20, 15, 200],
                2 => [220, 4, 4, 255],
                _ => materials[i].color,
            };
            let expected = Material { color: expected_color, lighting: Lighting::Unlit, weather_shade: false, emissive: 0, cp3: None, ..materials[i] };
            assert_eq!(part.material, expected);
            assert_eq!(original.parts[i].material, materials[i], "headlights off keeps the original material");
            assert_eq!(part.first_index, original.parts[i].first_index);
            assert_eq!(part.index_count, original.parts[i].index_count);
        }
    }

    /// track-scene.js `modelMaterial`'s record mapping.
    #[test]
    fn a_community_patch_3_record_draws_as_it_says() {
        // A solid lit face writes depth; NOZWRITE leaves it alone; a blend writes it unless NOZWRITE says not.
        assert!(material_of(mrglmat::LIT).writes_depth());
        assert!(!material_of(mrglmat::LIT | mrglmat::NOZWRITE).writes_depth());
        let blend = material_of(mrglmat::LIT | mrglmat::BLEND);
        assert!(blend.blended && blend.writes_depth());
        assert_eq!(blend.color[3], 128, "the base alpha");
        assert!(!material_of(mrglmat::BLEND | mrglmat::NOZWRITE).writes_depth());
        // The alpha test: half, or ALPHAREF (64 / 255, a quarter: 4 sixteenths); an alpha-tested face writes depth.
        let cut = material_of(mrglmat::ALPHATEST | mrglmat::NOZWRITE);
        assert!(cut.cutout && cut.alpha_ref == 0 && cut.writes_depth());
        assert_eq!(material_of(mrglmat::ALPHATEST | mrglmat::ALPHAREF).alpha_ref, 4);
        // LIT off is unshaded; EMISSIVE adds its light to a lit face only; ADDITIVE adds.
        assert_eq!(material_of(0).lighting, Lighting::Unlit);
        assert_eq!(material_of(mrglmat::LIT | mrglmat::EMISSIVE).emissive, 9);
        assert_eq!(material_of(mrglmat::EMISSIVE).emissive, 0);
        assert!(material_of(mrglmat::ADDITIVE).additive);
        // TINT colours a texture, not a flat colour.
        assert_eq!(material_of(mrglmat::TINT).color[..3], [0, 255, 0]);
        // TEXSOLID: the solid texels alpha tested, not blended, and a glass part over them.
        let solid = material_of(mrglmat::TEXSOLID | mrglmat::BLEND);
        assert!(solid.cutout && !solid.blended);
        let mesh = ModelMesh { material: Some(record(mrglmat::TEXSOLID)), ..Default::default() };
        let glass = texsolid_glass(&Packer::default(), &mesh, Look::Enhanced).expect("a glass part");
        assert!(glass.blended && !glass.writes_depth() && glass.texture.is_none());
        assert_eq!(glass.color[3], 128);
        assert!(texsolid_glass(&Packer::default(), &ModelMesh::default(), Look::Enhanced).is_none());
        assert_eq!(glass.cp3.map(|c| c.specular), Some(omc_render::Specular::Glass));
        // A lit record is Phong (Community Patch 3's shading); an unlit one and the game's own art are not.
        let lit = material_of(mrglmat::LIT | mrglmat::BLEND).cp3.expect("Phong");
        assert_eq!((lit.specular, lit.shininess, lit.fresnel_alpha), (omc_render::Specular::Black, 32.0, true));
        assert!(material_of(0).cp3.is_none());
        let plain = ModelMesh { color: Some(0x00ff00), ..Default::default() };
        assert!(model_material(&mut Packer::default(), &RenderData::default(), &plain, Look::Enhanced).cp3.is_none());
    }

    /// track-scene.js `createModelLibrary`: a blended part with no record (a 4x4 Evolution truck's GLASSE) is drawn
    /// blended, and its opaque texels again as a solid that writes depth; a record's blend has no such pass.
    #[test]
    fn an_evolution_trucks_glass_has_a_solid_pass() {
        let tri = |x: f32| vec![x, 0.0, 0.0, x, 1.0, 0.0, x, 1.0, 1.0];
        let glass = ModelMesh { group_name: "GLASSE".into(), blended: true, positions: tri(3.0), ..Default::default() };
        let body = ModelMesh { group_name: "BODY".into(), positions: tri(4.0), ..Default::default() };
        let (p, r) = (&mut Packer::default(), &RenderData::default());
        let solid = blended_solid(p, r, &glass, Look::Enhanced).expect("a solid pass");
        assert!(!solid.blended && solid.cutout && solid.writes_depth());
        assert_eq!(solid.alpha_ref, SOLID_TEXEL_SIXTEENTHS);
        assert!(blended_solid(p, r, &body, Look::Enhanced).is_none(), "an opaque part has none");
        let record = ModelMesh { blended: true, material: Some(record(mrglmat::LIT | mrglmat::BLEND)), ..Default::default() };
        assert!(blended_solid(p, r, &record, Look::Enhanced).is_none(), "a Community Patch 3 blend has none");
        // The model's mesh: the body, the glass blended and its solid pass, over the glass's own triangles.
        let model = Model { meshes: vec![body, glass], ..Default::default() };
        let (mesh, order) = model_mesh_ordered(p, r, &model, Look::Enhanced);
        assert_eq!(order.iter().filter(|&&i| i == 1).count(), 2);
        let parts: Vec<(bool, bool)> = mesh.parts.iter().map(|x| (x.material.blended, x.material.writes_depth())).collect();
        assert_eq!(parts.iter().filter(|&&(b, w)| b && !w).count(), 1, "the see-through texels leave depth alone");
        assert_eq!(parts.iter().filter(|&&(b, w)| !b && w).count(), 2, "the body and the glass's solid texels write it");
    }

    #[test]
    fn pbr_adapt_synthesizes_and_packs_truck_and_ground_layers_in_same_array() {
        use omc_assets::render_data::{ArtSource, Texture, TruckPart};
        let mut r = RenderData::default();
        // 16x16 synthetic red truck paint texture and 16x16 dark tire texture.
        let mut paint_rgba = vec![0u8; 16 * 16 * 4];
        let mut tire_rgba = vec![0u8; 16 * 16 * 4];
        for i in 0..(16 * 16) {
            paint_rgba[i * 4..i * 4 + 4].copy_from_slice(&[200, 30, 30, 255]);
            tire_rgba[i * 4..i * 4 + 4].copy_from_slice(&[35, 35, 38, 255]);
        }
        r.textures.push(Texture { name: "BFBODY.RAW".into(), width: 16, height: 16, rgba: paint_rgba, source: ArtSource::Raw, has_alpha: false });
        r.textures.push(Texture { name: "BFTIRE.RAW".into(), width: 16, height: 16, rgba: tire_rgba, source: ArtSource::Raw, has_alpha: false });
        let tri = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let uvs = vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
        let body = Model {
            name: "BIGFOOT.BIN".into(),
            meshes: vec![ModelMesh { texture_name: "BFBODY.RAW".into(), texture: Some(0), positions: tri.clone(), uvs: uvs.clone(), ..Default::default() }],
            ..Default::default()
        };
        let tire = Model {
            name: "BFTIRE16L.BIN".into(),
            meshes: vec![ModelMesh { texture_name: "BFTIRE.RAW".into(), texture: Some(1), positions: tri, uvs, ..Default::default() }],
            ..Default::default()
        };
        r.trucks.push(TruckRender {
            file: "BIGFOOT.TRK".into(),
            name: "Bigfoot".into(),
            parts: vec![
                TruckPart { role: "body".into(), model: body },
                TruckPart { role: "tireLeft".into(), model: tire.clone() },
                TruckPart { role: "tireRight".into(), model: tire },
            ],
            ..Default::default()
        });
        r.terrain.atlas.width = 16;
        r.terrain.atlas.height = 16;
        r.terrain.atlas.tile_side = 16;
        r.terrain.atlas.slots = 2;
        r.terrain.atlas.slot_values = vec![100, 600]; // cement, grass
        r.terrain.atlas.rgba = vec![128; 16 * 16 * 4];

        let packs = MaterialPackSet::default();
        let pbr = PbrAdapt { packs: &packs, track: Some("TPARK") };
        let adapted = adapt_with_pbr(&r, Look::Enhanced, true, true, 100.0, Some(&pbr));

        let body_mat = adapted.trucks[0].body.parts[0].material;
        let body_pbr = body_mat.pbr.expect("truck body gets PBR material");
        assert!(body_pbr.normal_layer.is_some() && body_pbr.orm_layer.is_some());
        assert!(body_pbr.clearcoat > 0.7);
        let tire_pbr = adapted.trucks[0].wheels[0].parts[0].material.pbr.expect("tire gets PBR material");
        assert!(tire_pbr.roughness > 0.8 && tire_pbr.clearcoat == 0.0);
        // Normal and ORM layers live in the same texture array as the diffuse layer.
        let arr = &adapted.scene.textures.arrays[body_mat.texture.unwrap().array as usize];
        assert!(arr.layers.len() > body_pbr.orm_layer.unwrap() as usize);
        // Terrain PBR slots populated for cement and grass.
        let gt = adapted.scene.ground_tiles.expect("ground tiles");
        assert_eq!(gt.pbr_slots.len(), 2);
        assert!(gt.pbr_slots[0].roughness < gt.pbr_slots[1].roughness, "asphalt/cement smoother than grass");
        assert!(gt.pbr_maps.is_none() && gt.pbr_slots.iter().all(|s| s.map.is_none()), "no pack, no terrain maps");
    }

    /// Terrain maps (docs/PBR_MATERIALS.md): a pack's world-space maps on a surface kind and tile-space normal map on one
    /// texture stem reach the slots they name, the same files once, at their own size, and the other slots keep their
    /// values alone.
    #[test]
    fn terrain_rules_give_their_slots_maps_and_leave_the_rest_alone() {
        use omc_assets::materials::LoadedMaterialPack;
        // An uncompressed 32-bit TGA, top-left origin, `side` square of one BGRA texel.
        let tga = |side: u8, bgra: [u8; 4]| [&[0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, side, 0, side, 0, 32, 0x28][..], &bgra.repeat(side as usize * side as usize)].concat();
        let dir = std::env::temp_dir().join(format!("omc-terrain-maps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(
            dir.join("pack.json"),
            r#"{"format":"omc-material-layer","version":1,"name":"terrain-test","rules":[
                {"target":{"scope":"terrain","track":"TESTTRK","surfaceKind":"sand"},
                 "layer":{"normalMap":"maps/ripple_n.tga","ormMap":"maps/ripple_orm.tga","mapSpace":"world","mapFeet":8}},
                {"target":{"scope":"terrain","track":"TESTTRK","texture":"GRAVA"},"layer":{"normalMap":"maps/arrow_n.tga"}}]}"#,
        )
        .unwrap();
        // A tilted normal (x +0.6) and an ORM of AO 1, roughness 0.5: 8 x 8; the arrow's normal 4 x 4.
        std::fs::write(dir.join("maps/ripple_n.tga"), tga(8, [218, 128, 205, 255])).unwrap();
        std::fs::write(dir.join("maps/ripple_orm.tga"), tga(8, [0, 128, 255, 255])).unwrap();
        std::fs::write(dir.join("maps/arrow_n.tga"), tga(4, [255, 128, 128, 255])).unwrap();
        let packs = MaterialPackSet::new(vec![LoadedMaterialPack::load_dir(&dir).unwrap()], true);

        let mut r = RenderData::default();
        let a = &mut r.terrain.atlas;
        (a.width, a.height, a.tile_side, a.slots) = (16, 16, 4, 4);
        a.rgba = vec![128; 16 * 16 * 4];
        a.slot_values = vec![504, 508, 702, 200];
        a.slot_names = ["SANDA.RAW", "SANDB.RAW", "GRAVA.RAW", "DIRTA.RAW"].map(String::from).to_vec();
        let pbr = PbrAdapt { packs: &packs, track: Some("WORLD\\TESTTRK.SIT") };
        let adapted = adapt_with_pbr(&r, Look::Enhanced, true, true, 100.0, Some(&pbr));
        let gt = adapted.scene.ground_tiles.expect("ground tiles");
        let maps = gt.pbr_maps.as_ref().expect("terrain maps");
        // The two sand slots share one pair; the gravel stem has its own; every map is drawn at the widest, 8.
        assert_eq!(maps.side, 8);
        assert_eq!(maps.layers.len(), 4);
        assert!(maps.layers.iter().all(|l| l.len() == 8 * 8 * 4));
        let slot_maps: Vec<Option<GroundSlotMap>> = gt.pbr_slots.iter().map(|s| s.map).collect();
        assert_eq!(slot_maps[0], Some(GroundSlotMap { pair: 0, normal: true, orm: true, world: true, feet: 8.0 }));
        assert_eq!(slot_maps[1], slot_maps[0]);
        assert_eq!(slot_maps[2], Some(GroundSlotMap { pair: 1, normal: true, orm: false, world: false, feet: omc_rules::materials::DEFAULT_MAP_FEET }));
        assert_eq!(slot_maps[3], None, "the dirt slot has no rule with maps");
        // The ORM as the pack gave it (an alpha all 255 leaves the clear coat to the rule: sand has none); the gravel
        // pair's missing ORM a plain one; its 4 x 4 normal drawn at 8 and flat.
        assert_eq!(&maps.layers[1][..4], &[255, 128, 0, 0]);
        assert_eq!(&maps.layers[3][..4], &[255, 255, 0, 0]);
        assert_eq!(&maps.layers[2][..4], &[128, 128, 255, 255]);
        let n = &maps.layers[0][..3];
        assert!(n[0] > 190 && n[2] > 190, "the ripple's tilted normal kept: {n:?}");
        // The dirt slot's values are what it resolves to without the pack.
        let plain = MaterialPackSet::default();
        let without = adapt_with_pbr(&r, Look::Enhanced, true, true, 100.0, Some(&PbrAdapt { packs: &plain, track: Some("WORLD\\TESTTRK.SIT") }));
        let without = without.scene.ground_tiles.unwrap();
        assert_eq!(gt.pbr_slots[3], without.pbr_slots[3]);
        assert!(without.pbr_maps.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod collision_overlay_tests {
    use super::{collision_boxes, collision_overlay_boxes};
    use omc_assets::render_data::{Bounds, Keyframe, Model, ModelMesh, ObjectKind, PlacedObject, RenderData};
    use omc_assets::sim_data::{CollisionBox, TrackSim};
    use omc_render::MovedObject;
    use openphotex_sim::mtm2::{create_level_box, LevelBoxSource};

    #[test]
    fn model_bounds_stay_xyz_and_sit_ramps_use_width_height_length() {
        use omc_assets::{render_data::Bounds, sim_data::Ramp};
        let size_ft = Some([7.0, 3.0, 5.0]);
        let bounds = Some(Bounds { min: [-1.0; 3], max: [3.0, 5.0, 7.0] });
        let b = CollisionBox { size_ft, bounds, ..Default::default() };
        let ramp = Ramp { position_ft: [0.0; 3], theta: 0.0, phi: 0.0, psi: 0.0, size_ft, mass: 0.0, modern_ramp: None, bounds: None };
        let sim = TrackSim { boxes: vec![b], ramps: vec![ramp], ..Default::default() };
        let shapes = collision_boxes(&sim);
        let spans = shapes.iter().map(|b| [b.matrix[0], b.matrix[5], b.matrix[10]]).collect::<Vec<_>>();
        assert_eq!(spans, [[4.0, 6.0, 8.0], [3.0, 5.0, 7.0]]);
    }

    #[test]
    fn overlay_matches_rotated_level_box() {
        for size in [[2.0, 2.0, 20.0], [4.0, 4.0, 20.0], [7.0, 3.0, 5.0]] {
            let b = CollisionBox { size_ft: Some(size), psi: 0.71, ..Default::default() };
            let src = LevelBoxSource { position_ft: Some(b.position_ft), size_ft: b.size_ft, psi: b.psi, ..Default::default() };
            let shape = create_level_box(&src, None).unwrap();
            let sim = TrackSim { boxes: vec![b], ..Default::default() };
            let m = collision_boxes(&sim)[0].matrix;
            for (axis, col) in m[..12].as_chunks::<4>().0.iter().enumerate() {
                let span = col[0].hypot(col[1]).hypot(col[2]);
                assert!((span - 2.0 * shape.half[axis] as f32).abs() < 1e-5, "{size:?} axis {axis} span {span}");
            }
        }
    }
    #[test]
    fn animated_objects_without_collision_boxes_get_boxes_over_all_their_frames() {
        let frame = |x: f32| Keyframe { meshes: vec![(vec![-x, -1.0, -1.0, x, 1.0, 1.0], Vec::new())] };
        let model = Model {
            meshes: vec![ModelMesh { positions: vec![-1.0, -1.0, -1.0, 1.0, 1.0, 1.0], ..Default::default() }],
            keyframes: vec![frame(1.0), frame(2.0)],
            ..Default::default()
        };
        let render = RenderData {
            models: vec![model],
            objects: vec![PlacedObject {
                model: 0, kind: ObjectKind::Box(8), sit_index: Some(9),
                matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 10.0, 20.0, -30.0, 1.0],
                billboard: false, forest: false, tree: None, moving: false, crush: None, frame_seconds: None, far: None, tilt: None,
            }],
            ..Default::default()
        };
        let shapes = collision_overlay_boxes(&TrackSim::default(), &render);
        assert_eq!(shapes.boxes().len(), 1);
        let m = shapes.boxes()[0].matrix;
        assert_eq!([m[0], m[5], m[10]], [4.0, 2.0, 2.0]);
        assert_eq!([m[12], m[13], m[14]], [10.0, 20.0, -30.0]);
    }

    #[test]
    fn moved_boxes_follow_their_pose_with_draw_offset_undone() {
        let b = CollisionBox {
            sit_index: 4,
            bounds: Some(Bounds { min: [-1.0; 3], max: [1.0; 3] }),
            draw_offset: Some([0.0, 2.0, 0.0]),
            ..Default::default()
        };
        let sim = TrackSim { boxes: vec![b], ..Default::default() };
        let mut shapes = collision_overlay_boxes(&sim, &RenderData::default());
        shapes.update(&[MovedObject { sit_index: 4, pos: [10.0, 12.0, 20.0], matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] }], 8192.0, [0.0; 3]);
        let m = shapes.boxes()[0].matrix;
        assert_eq!([m[0], m[5], m[10]], [2.0, 2.0, 2.0]);
        assert_eq!([m[12], m[13], m[14]], [10.0, 10.0, -20.0]);
    }

}
