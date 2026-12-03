/*
  Reference traces for the simulation port (docs/PARITY.md, Phase 2).

  Runs OpenMTM2's own simulation session (src/worker/sim-worker.js `createSession`) headless in Node, the way
  OpenMTM2's tools/cpu-laps.mjs does, on the reference tracks under each physics model, and writes for every case:

    fixtures/sim/<case>/init.json   the session's init payload, typed arrays as {$typed, base64} (exact bytes)
    fixtures/sim/<case>/trace.json  every truck at 10 Hz, the race's figures at the end
    fixtures/sim/<case>/envelope.json  the same with every start moved 1e-9 ft: how far OpenMTM2 drifts from itself

  The Rust session (crates/omc-sim) builds from init.json and is checked against trace.json within tolerances: the
  same trajectories over the opening seconds, the same race (laps, checkpoints, lap times) over the whole run. The
  script also proves each fixture complete: a second session built from the decoded JSON must replay the same trace.

    node tools/sim-traces.mjs                       every case
    node tools/sim-traces.mjs --only TPARK          the cases of one track
    node tools/sim-traces.mjs --seconds 30          a shorter run

  Paths: OPENMTM2 (default ../OpenMTM2), OPENMTM2_GAMES (default ~/games, the MTM2 install in its mtm2 folder and
  the other games' in evo1, evo2 and cpr), OMC_TRACK_PODS (default ~/dev, where the converters keep CHICAGO.POD,
  LIBCITY.POD and BEAVER.POD). Reads local game files: the fixtures are git-ignored and never committed.

  The other games' tracks (4x4 Evolution 1 and 2, CART Precision Racing) are raced with their own vehicles under their
  own physics: each game folder is added beside the MTM2 install as OpenMTM2's POD manager adds one (its POD.INI's
  archives, else every POD, all of the folder's game family; worker/addon-store.js `addGameFolder`), and the track is
  built as the catalogue's scope sees it (worker/asset-worker.js `trackRender`). The MTM2 tracks keep MTM2's archives
  alone, as before.
*/
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const OMC = resolve(HERE, "..");
const OPENMTM2 = resolve(process.env.OPENMTM2 ?? join(OMC, "../OpenMTM2"));
const HOME = process.env.HOME ?? "";
const GAMES = process.env.OPENMTM2_GAMES ?? join(HOME, "games");
const STOCK = join(GAMES, "mtm2");
const TRACK_PODS = process.env.OMC_TRACK_PODS ?? join(HOME, "dev");
const OUT = join(OMC, "fixtures/sim");

const { parsePod, readPodEntry } = await import(join(OPENMTM2, "src/vendor/openphotex/index.js"));
const { createVfs } = await import(join(OPENMTM2, "src/worker/vfs.js"));
const { buildTrackRender } = await import(join(OPENMTM2, "src/worker/track-build.js"));
const { createSession, STEP } = await import(join(OPENMTM2, "src/worker/sim-worker.js"));
const { simGroundOfBuild } = await import(join(OPENMTM2, "src/shared/build-terrain.js"));
const { resolveAiBehaviour } = await import(join(OPENMTM2, "src/app/settings.js"));
const { parsePodIni } = await import(join(OPENMTM2, "src/install/pod-ini.js"));

const args = Object.fromEntries(process.argv.slice(2).map((a, i, arr) => a.startsWith("--")
  ? [a.slice(2), arr[i + 1] === undefined || arr[i + 1].startsWith("--") ? true : arr[i + 1]] : null).filter(Boolean));
const SECONDS = Number(args.seconds ?? 60);
/** One sample every SAMPLE steps: 10 Hz. */
const SAMPLE = 6;

// The 19 archives retail MTM2's POD.INI lists, in its order, then GAME.POD (CIRC5, DEMO).
const RETAIL = ["STARTUP.POD", "MUSIC.POD", "SOUND.POD", "TRUCK2.POD", "COCKPIT.POD", "UI.POD", "TPARK.POD", "ALASKA.POD",
  "JUNK.POD", "CRAZY98.POD", "SNAKE.POD", "MAIN.POD", "AZTEC.POD", "OUTBACK.POD", "ROCKQRY.POD", "BAJA.POD",
  "SUMMIT1.POD", "SUMMIT2.POD", "SUMMIT3.POD", "GAME.POD"];

/** The reference tracks (docs/PARITY.md): the SIT path, and the archive it comes in when it is not retail. */
const TRACKS = [
  { name: "TPARK", sit: "WORLD\\TPARK.SIT" },
  { name: "SNAKE", sit: "WORLD\\SNAKE.SIT" },
  { name: "CIRC5", sit: "WORLD\\CIRC5.SIT" },
  { name: "DEMO", sit: "WORLD\\DEMO.SIT" },
  { name: "ZO0NKITC", sit: "WORLD\\ZO0NKITC.SIT", pod: join(STOCK, "Zo0NKitchen2.pod") },
  { name: "BEAVER", sit: null, pod: join(TRACK_PODS, "carma2conversion/out/BEAVER.POD") },
  { name: "CHICAGO", sit: null, pod: join(TRACK_PODS, "mm1conversion/out/CHICAGO.POD") },
  { name: "LIBCITY", sit: null, pod: join(TRACK_PODS, "gta3conversion/out/LIBCITY.POD") },
];
/**
  The other games' tracks: the game, its folder under OPENMTM2_GAMES, the SIT, the physics and the vehicles of the grid
  (slot i drives vehicles[i % n], `<GAME>:<file>` as the catalogue names them). Aspen (Evo 1) and Quarry and Desert
  (Evo 2) have object paths, Quarry and Desert a track script; every Evo track has an AI line, rocks and decks (mesh
  ground and faces, but The Hill) and trees; Laguna Seca (a road course) and Michigan (an oval) have CPR's road layer,
  walls and centreline.
*/
const EVO1_VEHICLES = ["CBLS24", "DDRT", "GJST4D4", "LRX300A", "PATHXE4", "T4SR54", "TTAX4", "CBLS2D2"].map((f) => `EVO1:${f}.TRK`);
const EVO2_VEHICLES = ["AJWS", "AMT", "CBK54", "DR1RS4", "FRSC4", "JGCRSUV", "IQX441", "CBLS2D2"].map((f) => `EVO2:${f}.TRK`);
const CPR_VEHICLES = ["DAVIS", "PENSKE1", "RAHAL1", "TARGET1", "NEWMAN1", "WALKER", "PACWEST1", "GREEN"].map((f) => `CPR:${f}.CAR`);
const FOREIGN = [
  { name: "ASPEN", game: "EVO1", dir: "evo1", sit: "WORLD\\ASPEN.SIT", rules: "evo1", vehicles: EVO1_VEHICLES },
  { name: "THEHILL", game: "EVO1", dir: "evo1", sit: "WORLD\\THEHILL.SIT", rules: "evo1", vehicles: EVO1_VEHICLES },
  { name: "QUARRY", game: "EVO2", dir: "evo2", sit: "WORLD\\QUARRY.SIT", rules: "evo2", vehicles: EVO2_VEHICLES },
  { name: "DESERT", game: "EVO2", dir: "evo2", sit: "WORLD\\DESERT.SIT", rules: "evo2", vehicles: EVO2_VEHICLES },
  { name: "LAGUNA", game: "CPR", dir: "cpr", sit: "WORLD\\LAGUNA.SIT", rules: "cpr", vehicles: CPR_VEHICLES },
  { name: "MICHIGAN", game: "CPR", dir: "cpr", sit: "WORLD\\MICHIGAN.SIT", rules: "cpr", vehicles: CPR_VEHICLES },
];
const RULES = ["omtm2", "mtm2", "cp4"];
/** MTM2 tracks raced under another model too, with MTM2's trucks: TPARK under 4x4 Evolution 2's (`evoSpecFromMtm2`). */
const EXTRA_RULES = { TPARK: ["evo2"] };
/** Every grid truck drives this when the grid names one the install lacks (a stand-in `truck: {}` gives false results). */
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
/** A game folder's archives as OpenMTM2 adds one: its POD.INI's, in order, else every POD in it; null when absent. */
function gameFolder(game, dir) {
  const path = join(GAMES, dir);
  if (!existsSync(path)) return null;
  const files = readdirSync(path);
  const ini = files.find((f) => /^pod\.ini$/i.test(f));
  const names = ini ? parsePodIni(readFileSync(join(path, ini), "latin1")).paths : files.filter((f) => /\.pod$/i.test(f)).sort();
  return names.map((n) => files.find((f) => f.toUpperCase() === n.toUpperCase())).filter(Boolean).map((f) => mount(join(path, f), game));
}

// ---- JSON with exact typed arrays ----

const TYPED = { Float32Array, Float64Array, Uint8Array, Int8Array, Uint16Array, Int16Array, Uint32Array, Int32Array, Uint8ClampedArray };
function encode(value) {
  return JSON.stringify(value, (key, v) => {
    if (v instanceof ArrayBuffer) return { $typed: "ArrayBuffer", base64: Buffer.from(v).toString("base64") };
    if (ArrayBuffer.isView(v)) return { $typed: v.constructor.name, base64: Buffer.from(v.buffer, v.byteOffset, v.byteLength).toString("base64") };
    if (typeof v === "number" && !Number.isFinite(v)) return { $number: String(v) };
    if (typeof v === "function") throw new Error(`a function in the init payload at "${key}"`);
    return v;
  });
}
function decode(text) {
  return JSON.parse(text, (key, v) => {
    if (v && typeof v === "object" && typeof v.$typed === "string") {
      const bytes = Buffer.from(v.base64, "base64");
      const buf = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
      return v.$typed === "ArrayBuffer" ? buf : new TYPED[v.$typed](buf);
    }
    if (v && typeof v === "object" && typeof v.$number === "string" && Object.keys(v).length === 1) return Number(v.$number);
    return v;
  });
}

// ---- the session init, as ui/screens/race.js builds it ----

function sessionInit(build, rules, difficulty, vehicles = null) {
  const raceCourse = (difficulty === 2 && build.sim.proRaceCourse) || build.sim.raceCourse || build.sim.course;
  const cp4TrackTriangles = !!build.sim.cp4Track && rules === "omtm2";
  // Any other track under the OpenMTM2 physics: its surface models collide by their triangles (OpenMTM2 7b6a923).
  const surfaceTriangles = !build.sim.cp4Track && rules === "omtm2";
  const fallback = build.truckModels[FALLBACK_TRUCK] ?? Object.values(build.truckModels).find(Boolean);
  return {
    ...simGroundOfBuild(build),
    startOnNearestSegment: !!build.sim.startOnNearestSegment,
    opponentFps: 30, looseWheels: false, aiSpeed: 100, cprSkill: "rookie",
    clr: build.sim.clr.slice().buffer, textureValues: build.sim.textureValues.slice().buffer,
    dirtEverywhere: !!build.sim.dirtEverywhere,
    groundBoxStepFt: build.sim.groundBoxStepFt ?? null, groundBoxDepth: build.sim.groundBoxDepth ?? 8, groundBoxBaseFt: build.sim.groundBoxBaseFt ?? 0,
    ra0: build.sim.ra0?.slice().buffer ?? null, ra1: build.sim.ra1?.slice().buffer ?? null,
    boxes: build.sim.boxes, paths: build.sim.paths ?? [], script: build.sim.script ?? null,
    ramps: build.sim.ramps, topCrush: build.sim.topCrush ?? [],
    course: raceCourse, routeCourses: (build.sim.routeCourses ?? []).filter((c) => c && c !== raceCourse),
    sonicTrack: !!build.sim.sonicTrack,
    waterLevelFt: build.sim.waterLevelFt !== undefined ? build.sim.waterLevelFt : build.waterLevelFt,
    weather: 0, rules,
    cp4Collision: "triangles", cp4SubstepsOffline: false,
    collisionSoups: rules === "cp4" || cp4TrackTriangles || surfaceTriangles ? build.sim.collisionSoups ?? null : null,
    // CP4 beta 0.54 hotfix 2's keyframed shapes, and a version 6 world for its classic drag AI (OpenMTM2 0a7455a).
    keyframedSoups: rules === "cp4" ? build.sim.keyframedSoups ?? null : null,
    v6World: !!build.formatV6,
    cp4TrackTriangles, surfaceTriangles, difficulty, autoShift: true, shiftInAuto: true, checkpointHeli: false,
    aiBehaviour: resolveAiBehaviour("physics", rules), evoLine: build.sim.evoLine ?? null,
    steeringResponse: 10, steerCurveMode: 0, steerRange: 90, steerExpo: 100, steerSpeedSens: 35,
    trucks: build.sim.grid.map((g, slot) => {
      const model = (vehicles ? build.truckModels[vehicles[slot % vehicles.length]] : build.truckModels[g.file]) ?? fallback;
      return {
        truck: { anchors: model.anchors, scrapePoints: model.scrapePoints, tire: model.tire ?? null, evo: model.evoSpec ?? null, cpr: model.game === "CPR", restHubs: model.restHubs ?? null },
        start: { pos: g.pos, heading: g.heading }, autopilot: true, remote: false, remoteComputer: false, lane: slot,
      };
    }),
    checkpointGates: build.sim.checkpoints ?? [],
    race: { checkpoints: build.sim.checkpoints, laps: 99, mode: "circuit" },
    extension: null, net: null,
  };
}

// ---- the run ----

const r6 = (x) => Math.round(x * 1e6) / 1e6;
/** `perturbFt` moves every truck's start that far in x: OpenMTM2 against itself, the chaos the tolerances allow. */
function run(init, perturbFt = 0) {
  if (perturbFt) for (const t of init.trucks) t.start.pos = [t.start.pos[0] + perturbFt, t.start.pos[1], t.start.pos[2]];
  const session = createSession(init);
  const n = session.trucks.length;
  const samples = [];
  const steps = Math.round(SECONDS / STEP);
  for (let k = 1; k <= steps; k++) {
    session.step({});
    if (k % SAMPLE) continue;
    samples.push({
      step: k,
      trucks: session.trucks.map((t, i) => {
        const s = t.state, rt = session.race?.trucks?.[i];
        return {
          pos: [...s.pos].map(r6), euler: [...s.euler].map(r6), bvel: [...s.bvel].map(r6),
          segment: s.ap?.segment ?? null, heli: s.heliTimer > 0, wheelsDown: s.tires.filter((w) => w.onGround).length,
          checkpoint: rt?.checkpoint ?? null, passed: rt?.passed ?? null, laps: rt?.laps ?? null, raceState: rt?.state ?? null,
        };
      }),
    });
  }
  const race = session.race ? session.race.trucks.slice(0, n).map((rt) => ({
    laps: rt.laps, passed: rt.passed, fastestLap: Number.isFinite(rt.fastestLap) ? rt.fastestLap : null,
    lapTimes: rt.lapTimes ? [...rt.lapTimes] : null,
  })) : null;
  return { steps, sampleEvery: SAMPLE, step: STEP, samples, race };
}

const only = typeof args.only === "string" ? args.only.toUpperCase().split(",") : null;
const retail = RETAIL.map((n) => mount(caseFile(join(STOCK, n))));
mkdirSync(OUT, { recursive: true });
const index = [];

/** Records the cases of one built track: each rules name, the grid driving `vehicles` when given. */
function record(track, sit, build, buildMs, rulesList, vehicles = null) {
  for (const rules of rulesList) {
    const name = `${track}-${rules}`;
    const difficulty = 2;
    const initText = encode(sessionInit(build, rules, difficulty, vehicles));
    const t1 = performance.now();
    const trace = run(decode(initText));
    const runMs = performance.now() - t1;
    // The fixture holds everything the session reads: a second session from the same JSON replays the same trace.
    const again = run(decode(initText));
    if (JSON.stringify(again) !== JSON.stringify(trace)) throw new Error(`${name}: the session is not reproducible from init.json`);
    const dir = join(OUT, name);
    rmSync(dir, { recursive: true, force: true });
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "init.json"), initText);
    writeFileSync(join(dir, "trace.json"), JSON.stringify({ track, sit, rules, difficulty, seconds: SECONDS, runMs: Math.round(runMs), ...trace }));
    // The envelope: the same race with every start moved 1e-9 ft, which the Rust session is measured against.
    const envelope = run(decode(initText), 1e-9);
    writeFileSync(join(dir, "envelope.json"), JSON.stringify({ track, sit, rules, difficulty, seconds: SECONDS, ...envelope }));
    const laps = trace.race?.reduce((a, r) => a + r.laps, 0) ?? 0;
    console.log(`${name.padEnd(18)} ${trace.samples[0].trucks.length} trucks, build ${buildMs.toFixed(0)} ms, ${SECONDS} s in ${runMs.toFixed(0)} ms, laps ${laps}, init ${(initText.length / 1e6).toFixed(1)} MB`);
    index.push({ name, track, sit, rules, trucks: trace.samples[0].trucks.length, seconds: SECONDS });
  }
}

for (const track of TRACKS) {
  if (only && !only.includes(track.name)) continue;
  if (track.pod && !existsSync(track.pod)) { console.log(`skip ${track.name}: ${track.pod} is not present`); continue; }
  const extra = track.pod ? mount(track.pod) : null;
  const vfs = createVfs([...(extra ? [extra] : []), ...retail]);
  // A converter's POD holds one level: its SIT, SI2 or SI3.
  const sit = track.sit ?? extra.archive.entries.map((e) => e.name).find((n) => /^WORLD\\[^\\]+\.SI[T23]$/i.test(n));
  if (!sit) throw new Error(`${track.name}: no level in ${track.pod}`);
  const t0 = performance.now();
  const build = await buildTrackRender(vfs, sit, { truckFiles: [FALLBACK_TRUCK] });
  record(track.name, sit, build, performance.now() - t0, [...RULES, ...(EXTRA_RULES[track.name] ?? [])]);
}

// The other games' tracks: every game folder present added beside the MTM2 install, the track built in its game's scope.
const folders = Object.fromEntries([["EVO1", "evo1"], ["EVO2", "evo2"], ["CPR", "cpr"]].map(([game, dir]) => [game, gameFolder(game, dir)]));
const foreignVfs = createVfs([...retail, ...Object.values(folders).filter(Boolean).flat()]);
for (const track of FOREIGN) {
  if (only && !only.includes(track.name)) continue;
  if (!folders[track.game]) { console.log(`skip ${track.name}: ${join(GAMES, track.dir)} is not present`); continue; }
  const t0 = performance.now();
  const build = await buildTrackRender(foreignVfs.scoped(track.game), track.sit, { truckFiles: track.vehicles });
  for (const v of track.vehicles) if (!build.truckModels[v]) throw new Error(`${track.name}: ${v} was not built`);
  record(track.name, track.sit, build, performance.now() - t0, [track.rules], track.vehicles);
}
if (!only) writeFileSync(join(OUT, "index.json"), JSON.stringify(index, null, 1));
