/*
  Reference summaries of the track build's render part (docs/PARITY.md, Phase 3).

  Runs OpenMTM2's own track build (src/worker/track-build.js `buildTrackRender`) headless in Node on the reference
  tracks, mounted as tools/sim-traces.mjs mounts them, and writes for each track

    fixtures/render/<track>.json   counts of objects, models, vertices, triangles and textures, their sizes, bounds,
                                   and sampled vertices and texels, and how long the build took in Node

  which crates/omc-assets/tests/render_build.rs compares with the Rust build. The base look ("Off" preset: no visuals)
  is built. The browser's PNG decoding (createImageBitmap and a canvas) is stood in for with OpenPhotex's PNG reader,
  expanded to 8-bit RGBA as crates/omc-assets/src/image.rs does, so the HD art the converter tracks carry is decoded
  on both sides alike. Normal and occlusion maps (`<stem>_N`, `<stem>_AO`) are left out of the summary: the Rust
  build loads them in Phase 5.

    node tools/render-build.mjs                 every track
    node tools/render-build.mjs --only TPARK    one track
    node tools/render-build.mjs --runs 3        the best of three timed builds

  Paths as tools/sim-traces.mjs. The fixtures come from local game files and are never committed.
*/
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const OMC = resolve(HERE, "..");
const OPENMTM2 = resolve(process.env.OPENMTM2 ?? join(OMC, "../OpenMTM2"));
const HOME = process.env.HOME ?? "";
const GAMES = process.env.OPENMTM2_GAMES ?? join(HOME, "games");
const STOCK = join(GAMES, "mtm2");
const TRACK_PODS = process.env.OMC_TRACK_PODS ?? join(HOME, "dev");
const OUT = join(OMC, "fixtures/render");

const { parsePod, readPodEntry, decodePngSamples } = await import(join(OPENMTM2, "src/vendor/openphotex/index.js"));
const { createVfs } = await import(join(OPENMTM2, "src/worker/vfs.js"));
const { buildTrackRender } = await import(join(OPENMTM2, "src/worker/track-build.js"));
const { parsePodIni } = await import(join(OPENMTM2, "src/install/pod-ini.js"));

const args = Object.fromEntries(process.argv.slice(2).map((a, i, arr) => a.startsWith("--")
  ? [a.slice(2), arr[i + 1] === undefined || arr[i + 1].startsWith("--") ? true : arr[i + 1]] : null).filter(Boolean));
const RUNS = Number(args.runs ?? 1);

// ---- the browser's image decoding, stood in for ----

/** A PNG as 8-bit RGBA, as crates/omc-assets/src/image.rs `decode_png_rgba` expands it. */
function pngRgba(bytes) {
  const png = decodePngSamples(bytes);
  const { width, height, bitDepth, colorType, channels, samples } = png;
  const to8 = (v) => (bitDepth === 16 ? v >> 8 : bitDepth === 8 ? v : Math.floor((v * 255) / ((1 << bitDepth) - 1)));
  const rgba = new Uint8ClampedArray(width * height * 4);
  for (let i = 0; i < width * height; i++) {
    const s = i * channels, o = i * 4;
    let r, g, b, a = 255;
    if (colorType === 0) { r = g = b = to8(samples[s]); if (png.transparentKey && png.transparentKey[0] === samples[s]) a = 0; }
    else if (colorType === 2) {
      r = to8(samples[s]); g = to8(samples[s + 1]); b = to8(samples[s + 2]);
      const k = png.transparentKey;
      if (k && k.length >= 3 && k[0] === samples[s] && k[1] === samples[s + 1] && k[2] === samples[s + 2]) a = 0;
    } else if (colorType === 3) {
      const idx = samples[s], pal = png.palette ?? [];
      r = pal[idx * 3] ?? 0; g = pal[idx * 3 + 1] ?? 0; b = pal[idx * 3 + 2] ?? 0; a = png.paletteAlpha?.[idx] ?? 255;
    } else if (colorType === 4) { r = g = b = to8(samples[s]); a = to8(samples[s + 1]); }
    else { r = to8(samples[s]); g = to8(samples[s + 1]); b = to8(samples[s + 2]); a = to8(samples[s + 3]); }
    rgba[o] = r; rgba[o + 1] = g; rgba[o + 2] = b; rgba[o + 3] = a;
  }
  return { width, height, rgba };
}
globalThis.createImageBitmap = async (blob) => {
  const image = pngRgba(new Uint8Array(await blob.arrayBuffer()));
  return { width: image.width, height: image.height, image, close() {} };
};
globalThis.OffscreenCanvas = class {
  constructor(width, height) { this.width = width; this.height = height; }
  getContext() {
    let drawn = null;
    return { drawImage: (bitmap) => { drawn = bitmap.image; }, getImageData: () => ({ data: drawn.rgba }) };
  }
};

// ---- the mounts, as tools/sim-traces.mjs ----

const RETAIL = ["STARTUP.POD", "MUSIC.POD", "SOUND.POD", "TRUCK2.POD", "COCKPIT.POD", "UI.POD", "TPARK.POD", "ALASKA.POD",
  "JUNK.POD", "CRAZY98.POD", "SNAKE.POD", "MAIN.POD", "AZTEC.POD", "OUTBACK.POD", "ROCKQRY.POD", "BAJA.POD",
  "SUMMIT1.POD", "SUMMIT2.POD", "SUMMIT3.POD", "GAME.POD"];
const TRACKS = [
  { name: "TPARK", sit: "WORLD\\TPARK.SIT" },
  { name: "SNAKE", sit: "WORLD\\SNAKE.SIT" },
  { name: "CIRC5", sit: "WORLD\\CIRC5.SIT" },
  { name: "DEMO", sit: "WORLD\\DEMO.SIT" },
  { name: "ZO0NKITC", sit: "WORLD\\ZO0NKITC.SIT", pod: join(STOCK, "Zo0NKitchen2.pod") },
  { name: "BEAVER", sit: null, pod: join(TRACK_PODS, "carma2conversion/out/BEAVER.POD") },
  { name: "CHICAGO", sit: null, pod: join(TRACK_PODS, "mm1conversion/out/CHICAGO.POD") },
  { name: "LIBCITY", sit: null, pod: join(TRACK_PODS, "gta3conversion/out/LIBCITY.POD") },
  { name: "CTARCADE", sit: null, pod: join(TRACK_PODS, "crazytaxiconversion/out/CTARCADE.POD") },
];
const EVO1 = ["CBLS24", "DDRT", "GJST4D4", "LRX300A", "PATHXE4", "T4SR54", "TTAX4", "CBLS2D2"].map((f) => `EVO1:${f}.TRK`);
const EVO2 = ["AJWS", "AMT", "CBK54", "DR1RS4", "FRSC4", "JGCRSUV", "IQX441", "CBLS2D2"].map((f) => `EVO2:${f}.TRK`);
const CPR = ["DAVIS", "PENSKE1", "RAHAL1", "TARGET1", "NEWMAN1", "WALKER", "PACWEST1", "GREEN"].map((f) => `CPR:${f}.CAR`);
const FOREIGN = [
  { name: "ASPEN", game: "EVO1", dir: "evo1", sit: "WORLD\\ASPEN.SIT", vehicles: EVO1 },
  { name: "THEHILL", game: "EVO1", dir: "evo1", sit: "WORLD\\THEHILL.SIT", vehicles: EVO1 },
  { name: "QUARRY", game: "EVO2", dir: "evo2", sit: "WORLD\\QUARRY.SIT", vehicles: EVO2 },
  { name: "DESERT", game: "EVO2", dir: "evo2", sit: "WORLD\\DESERT.SIT", vehicles: EVO2 },
  { name: "LAGUNA", game: "CPR", dir: "cpr", sit: "WORLD\\LAGUNA.SIT", vehicles: CPR },
  { name: "MICHIGAN", game: "CPR", dir: "cpr", sit: "WORLD\\MICHIGAN.SIT", vehicles: CPR },
];
const FALLBACK_TRUCK = "BIGFOOT.TRK";

function caseFile(path) {
  const found = [path, path.toUpperCase(), path.toLowerCase()].find(existsSync);
  if (!found) throw new Error(`missing ${path}`);
  return found;
}
function mount(path, game = "MTM2") {
  const bytes = new Uint8Array(readFileSync(path));
  const family = game === "MTM2" || game === "MTM1" ? "MTM" : game;
  return { name: path.split("/").pop(), family, game, archive: parsePod(bytes), readEntry: async (e) => readPodEntry(bytes, e) };
}
function gameFolder(game, dir) {
  const path = join(GAMES, dir);
  if (!existsSync(path)) return null;
  const files = readdirSync(path);
  const ini = files.find((f) => /^pod\.ini$/i.test(f));
  const names = ini ? parsePodIni(readFileSync(join(path, ini), "latin1")).paths : files.filter((f) => /\.pod$/i.test(f)).sort();
  return names.map((n) => files.find((f) => f.toUpperCase() === n.toUpperCase())).filter(Boolean).map((f) => mount(join(path, f), game));
}

// ---- the summary, as crates/omc-assets/tests/render_build.rs computes it from the Rust build ----

/** Sixteen indexes spread over `n`. */
const spread = (n) => (n ? [...new Set(Array.from({ length: 16 }, (_, k) => Math.floor((k * n) / 16)))] : []);
const arr = (a, i, k) => Array.from(a.subarray ? a.subarray(i * k, i * k + k) : a.slice(i * k, i * k + k));
function bounds(positions) {
  const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < positions.length; i++) { const a = i % 3; if (positions[i] < lo[a]) lo[a] = positions[i]; if (positions[i] > hi[a]) hi[a] = positions[i]; }
  return positions.length ? { min: lo, max: hi } : null;
}
function meshSummary(m) {
  if (!m) return null;
  const n = m.positions.length / 3;
  return {
    vertices: n, indices: m.indices?.length ?? 0, bounds: bounds(m.positions),
    samples: spread(n).map((i) => ({ i, p: arr(m.positions, i, 3), n: arr(m.normals, i, 3), uv: arr(m.uvs, i, 2), shade: m.shade ? m.shade[i] : null })),
    indexSamples: m.indices ? spread(m.indices.length).map((i) => m.indices[i]) : [],
  };
}
function texels(image) {
  const n = image.width * image.height;
  return spread(n).map((i) => arr(image.rgba, i, 4));
}
const skipTexture = (name) => /_(N|AO)$/.test(name);

function summary(build) {
  const t = build.terrain;
  const byName = ([a], [b]) => (a < b ? -1 : a > b ? 1 : 0);
  const models = Object.entries(build.models).filter(([, m]) => m).sort(byName);
  const textures = Object.entries(build.modelTextures).filter(([k, v]) => v && !skipTexture(k)).sort(byName);
  const trucks = Object.entries(build.truckModels).filter(([, m]) => m).sort(byName);
  const roadMeshes = build.road?.meshes ?? [];
  return {
    terrain: { ...meshSummary(t), hasLte: !!t.hasLte, atlas: { width: t.atlas.width, height: t.atlas.height, tileSide: t.atlas.tileSide, slots: t.atlas.slots, texels: texels(t.atlas) } },
    groundBoxes: meshSummary(build.groundBoxes),
    road: build.road ? {
      meshes: roadMeshes.length, vertices: roadMeshes.reduce((s, m) => s + m.positions.length / 3, 0), indices: roadMeshes.reduce((s, m) => s + m.indices.length, 0),
      textures: build.road.textures.filter(Boolean).length, fence: !!build.road.fence,
    } : null,
    objects: {
      count: build.objects.length,
      samples: spread(build.objects.length).map((i) => {
        const o = build.objects[i];
        return { i, model: o.model, sitIndex: typeof o.sitIndex === "number" ? o.sitIndex : null, billboard: !!o.billboard, forest: !!o.forest, matrix: Array.from(o.matrix) };
      }),
    },
    models: {
      count: models.length, names: models.map(([k]) => k),
      vertices: models.reduce((s, [, m]) => s + m.meshes.reduce((a, x) => a + x.positions.length / 3, 0), 0),
      samples: spread(models.length).map((i) => {
        const [name, m] = models[i];
        const first = m.meshes[0];
        return {
          name, meshes: m.meshes.length, vertices: m.meshes.reduce((a, x) => a + x.positions.length / 3, 0), bounds: m.bounds ?? null,
          first: first ? { texture: first.textureName ?? "", p: arr(first.positions, 0, 3), n: arr(first.normals, 0, 3), uv: arr(first.uvs, 0, 2), cutout: !!first.cutout } : null,
        };
      }),
    },
    textures: {
      count: textures.length, names: textures.map(([k]) => k),
      samples: spread(textures.length).map((i) => {
        const [name, v] = textures[i];
        return { name, width: v.width, height: v.height, texels: texels(v) };
      }),
    },
    trucks: {
      count: trucks.length, files: trucks.map(([k]) => k),
      samples: trucks.map(([file, m]) => {
        const parts = Object.entries(m.parts).filter(([, p]) => p);
        return { file, parts: parts.map(([k]) => k).sort(), vertices: parts.reduce((s, [, p]) => s + p.meshes.reduce((a, x) => a + x.positions.length / 3, 0), 0) };
      }),
    },
    sky: build.sky ? { name: build.sky.name, width: build.sky.width, height: build.sky.height, texels: texels(build.sky) } : null,
    backdrops: (build.backdrops ?? []).filter((n) => build.models[n]),
    startLightColours: build.startLightColours ?? null,
  };
}

// ---- the run ----

const only = typeof args.only === "string" ? args.only.toUpperCase().split(",") : null;
const retail = RETAIL.map((n) => mount(caseFile(join(STOCK, n))));
mkdirSync(OUT, { recursive: true });

async function record(name, sit, vfs, truckFiles) {
  let best = Infinity, build = null;
  for (let r = 0; r < RUNS; r++) {
    const t0 = performance.now();
    build = await buildTrackRender(vfs, sit, { truckFiles });
    best = Math.min(best, performance.now() - t0);
  }
  writeFileSync(join(OUT, `${name}.json`), JSON.stringify({ track: name, sit, buildMs: Math.round(best), ...summary(build) }, null, 1));
  console.log(`${name.padEnd(10)} ${sit.padEnd(22)} build ${best.toFixed(0)} ms, ${build.objects.length} objects, ${Object.keys(build.modelTextures).length} textures`);
}

for (const track of TRACKS) {
  if (only && !only.includes(track.name)) continue;
  if (track.pod && !existsSync(track.pod)) { console.log(`skip ${track.name}: ${track.pod} is not present`); continue; }
  const extra = track.pod ? mount(track.pod) : null;
  const vfs = createVfs([...(extra ? [extra] : []), ...retail]);
  const sit = track.sit ?? extra.archive.entries.map((e) => e.name).find((n) => /^WORLD\\[^\\]+\.SI[T23]$/i.test(n));
  await record(track.name, sit, vfs, [FALLBACK_TRUCK]);
}
const folders = Object.fromEntries([["EVO1", "evo1"], ["EVO2", "evo2"], ["CPR", "cpr"]].map(([game, dir]) => [game, gameFolder(game, dir)]));
const foreignVfs = createVfs([...retail, ...Object.values(folders).filter(Boolean).flat()]);
for (const track of FOREIGN) {
  if (only && !only.includes(track.name)) continue;
  if (!folders[track.game]) { console.log(`skip ${track.name}: ${join(GAMES, track.dir)} is not present`); continue; }
  await record(track.name, track.sit, foreignVfs.scoped(track.game), track.vehicles);
}
