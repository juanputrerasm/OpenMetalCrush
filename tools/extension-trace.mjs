// The race a truck drives with MTM Drivetrain, and with Simulation Drivetrain, on in OpenMTM2, and the places 32 Trucks
// gives a grid there, for crates/omc-assets/tests/extensions.rs to do again:
//   OPENMTM2=~/dev/OpenMTM2 node tools/extension-trace.mjs
import { readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { pathToFileURL } from "node:url";

const root = pathToFileURL(`${process.env.OPENMTM2 ?? `${homedir()}/dev/OpenMTM2`}/`);
const load = (path) => import(new URL(path, root));
const { loadEngine } = await load("src/worker/script-host.js");
const { startMutators } = await load("src/worker/imported-mutators.js");
const { extensionCode, installedExtensions } = await load("src/worker/extension-store.js");
const { mutatorsFor } = await load("src/game/extensions/mutators.js");
const { indexPodFile, readPodEntryBytes } = await load("src/worker/pod-index.js");
const { createSession } = await load("src/worker/sim-worker.js");

const here = new URL("../crates/omc-assets/tests/fixtures/", import.meta.url);
loadEngine(readFileSync(new URL("src/vendor/omc-script/script.wasm", root)));
const { moreStartPlaces, settingsByTruck } = await load("src/app/extensions.js");
/** The mutator `id` of the sample `pod` as a race under `physics` runs it, its settings `over` the defaults. */
async function mutator(pod, id, physics, over = {}, own = {}) {
  const file = new File([readFileSync(new URL(pod, here))], pod);
  const mounts = [{ key: "a", name: file.name, archive: await indexPodFile(file), readEntry: (entry) => readPodEntryBytes(file, entry) }];
  const records = await installedExtensions(mounts);
  const [chosen] = mutatorsFor(records, { extensions: { [id]: over }, extensionTrucks: { [id]: own } }, { version: "0.9.0", physics });
  return { ...chosen, source: await extensionCode(mounts, records, id) };
}
const save = (name, out) => writeFileSync(new URL(name, here), `${JSON.stringify(out)}\n`);

const scrapePoints = [9.2, -9.2].flatMap((z) => [-3.67, 3.67].flatMap((x) => [0, 2.56, -1].map((y) => [x, y, z])));
async function drive(rules, chosen) {
  const init = { heights: new Uint8Array(65536).fill(20).buffer, weather: 0, difficulty: 1, rules, trucks: [{ truck: { scrapePoints }, start: { pos: [4000, 46, 4000], heading: 0 }, autopilot: false }] };
  const session = createSession(init, await startMutators([chosen], { seed: 1 })), rows = [];
  // Away with the wheels spinning, a turn, the handbrake, then the other way, and last the Extension Action key.
  for (let i = 1; i <= 240; i++) {
    const t = i / 30;
    session.advance(t, { accelerate: t < 4 || t > 5.5, left: t > 2.5 && t < 5, handbrake: t > 4 && t < 5, brake: t > 5 && t < 5.5, extra: t > 6.5 });
    if (i % 30 === 0) rows.push([...session.state.pos, ...session.state.bvel, ...session.state.tires.map((w) => w.spin), session.state.rpm]);
  }
  return rows;
}
const HULL = [[-3.67, 0, 9.2], [3.67, 0, 9.2], [-3.67, 2.56, 9.2], [3.67, 2.56, 9.2], [-2.61, 5.23, 1.89], [2.61, 5.23, 1.89], [-2.14, 5.23, -0.8], [2.1, 5.23, -0.8],
  [-3.67, 2.82, -9.2], [3.67, 2.82, -9.2], [-3.67, 0, -9.2], [3.67, 0, -9.2]];
const mtm = {}, sim = {};
for (const rules of ["mtm1", "mtm2", "omtm2", "cp4"]) mtm[rules] = await drive(rules, await mutator("MTMDRIVE.POD", "mtm-drivetrain", rules));
save("mtmdrive-trace.json", mtm);
// As it comes, then with everything of it changed.
const CHANGED = { frontDiff: "open", centerDiff: "limited", rearDiff: "locked", frontShare: 35, diesel: true, fiveSpeed: true, supercharger: true, nitrous: true, powerShare: 130 };
for (const rules of ["mtm2", "cp4"]) sim[rules] = await drive(rules, await mutator("SIMDRIVE.POD", "simulation-drivetrain", rules, rules === "cp4" ? CHANGED : {}));
save("simdrive-trace.json", sim);

// A 4x4 Evolution vehicle on its own physics, of figures made up here, through its transfer case's three places, and what
// the script draws, the last row's.
const evo = {
  game: 2, dryWeightLb: 4200, fuelWeightLb: 120, axleWeightLb: [500, 500], inertia: [2300, 2600, 3500], refArea: [120, 140, 70], cy: 5, cl: 0.1, cd: 0.45,
  clp: -0.2, cmq: -0.2, cnr: -0.4, cgModifier: [0, 0, 0.3], cgOffset: null, maxBrakePct: 0.9, brakeBalance: 0.5, driveType: 1, torquePct: [0.4, 0.6], axleBias: [1, 1.5],
  slipDiffType: [0, 2], springRate: [2600, 2400], damping: [170, 165], maxCompr: [0.9, 0.9], maxAngle: [0.4, 0.4], springArmFt: 2.5, tireCF: [1.6, 1.6, 1.6, 1.6],
  gearRatios: [0, -2.4, 0, 2.6, 1.5, 1, 0.72], gearInertia: [], maxGear: 7, finalDrive: 3.9, axleRatio: 1, xfrLowRatio: 2.4, redline: 5600, ratedHp: 230,
  upshiftRpm: 4800, dnshiftRpm: 2100, torqueTable: [0, 120, 190, 235, 262, 280, 288, 284, 270, 248, 220, 185], rearSteer: false,
  wheelAnchors: [4.4, -4.7].flatMap((z) => [2.4, -2.4].map((x) => [x, -1.1, z])), scrapePoints: HULL.map(([x, y, z]) => [x * 0.75, y * 0.8, z * 0.75]),
};
const evos = { evo };
for (const [rules, driveType, over] of [["evo1", 1, {}], ["evo2", 2, { supercharger: true, nitrous: true }]]) {
  const truck = { scrapePoints: evo.scrapePoints, anchors: evo.wheelAnchors, tire: { radiusFt: 1.35, widthFt: 0.85 }, evo: { ...evo, driveType } };
  const session = createSession({ heights: new Uint8Array(65536).fill(20).buffer, weather: 0, difficulty: 1, rules, trucks: [{ truck, start: { pos: [4000, 44, 4000], heading: 0 }, autopilot: false }] },
    await startMutators([await mutator("SIMDRIVE.POD", "simulation-drivetrain", rules, over)], { seed: 1 })), rows = [];
  let hud = null;
  for (let i = 1; i <= 360; i++) {
    const t = i / 30;
    hud = session.advance(t, { accelerate: t < 7 || t > 8, left: t > 5 && t < 6, handbrake: t > 7 && t < 7.5, brake: t > 7.5 && t < 8, extra: t > 10, driveMode: i === 100 || i === 270 }).hud ?? hud;
    if (i % 30 === 0) rows.push([...session.state.pos, ...session.state.bvel, ...session.state.tires.map((w) => w.spin), session.state.rpm, session.state.controls.gear, session.state.evo.transfer]);
  }
  evos[rules] = rows;
  evos[`${rules} hud`] = hud.map((m) => [...m.from, ...m.color, m.opacity, ...Object.values(m.shape).flat().filter((v) => typeof v === "number")]);
  evos[`${rules} text`] = hud.flatMap((m) => m.shape.text ?? []);
}
save("simdrive-evo-trace.json", evos);

// Into the back of a truck that stands still, with settings of the truck's own: the crash by the trucks' weights, and
// what the script sounds and shows, each reply's.
const LOUD = { ...CHANGED, flames: true, smoke: true };
const chosen = await mutator("SIMDRIVE.POD", "simulation-drivetrain", "mtm2", {}, { "BIGFOOT.TRK": LOUD });
chosen.trucks = settingsByTruck(chosen, ["bigfoot.trk", "OTHER.TRK"]);
const start = (z) => ({ truck: { scrapePoints: HULL }, start: { pos: [4000, 46, z], heading: 0 } });
const session = createSession({ heights: new Uint8Array(65536).fill(20).buffer, weather: 0, difficulty: 1, rules: "mtm2", trucks: [start(4000), start(4100)] }, await startMutators([chosen], { seed: 1 }));
const crash = [];
for (let i = 1; i <= 180; i++) {
  const { effects } = session.advance(i / 30, { accelerate: true, extra: i > 60 });
  if (i % 15) continue;
  const [mine, other] = effects;
  if (other) throw new Error("the other truck is not the player's");
  crash.push([...session.trucks.flatMap(({ state: s }) => [...s.pos, ...s.bvel]), mine.engine, ...[mine.loops, mine.shots].flatMap((list) => list.sort((a, b) => (a[0] < b[0] ? -1 : 1))).flatMap(([, volume, rate]) => [volume, rate]), ...mine.puffs]);
}
save("crash-trace.json", crash);

// A grid of eight in pairs on a road that comes round a corner behind it, and 32 trucks.
const grid = Array.from({ length: 8 }, (_, i) => ({ file: "", pos: [4010 - (i % 2) * 20, 26, 4000 - Math.floor(i / 2) * 30], heading: 0.02 }));
const at = (x, z) => [x, 20, z];
const course = [[at(4000, 3800), at(4000, 4600)], [at(4000, 4600), at(4900, 4600)], [at(4900, 4600), at(4900, 3500)], [at(4900, 3500), at(4000, 3800)]].map(([startFt, endFt]) => ({ startFt, endFt }));
const room = await moreStartPlaces(await mutator("TRUCKS32.POD", "trucks-32", "mtm2"), { grid, count: 32, course, closed: true, worldFt: 8192, heightAt: (x, z) => 20 + (z - 4000) / 100 });
if (room.problem) throw new Error(room.problem.join(" "));
save("trucks32-trace.json", { grid: grid.map((s) => [...s.pos, s.heading]), course: course.map((s) => [s.startFt, s.endFt]), places: room.grid.map((s) => [...s.pos, s.heading]) });
