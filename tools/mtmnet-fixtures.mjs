/*
  Conformance fixtures for the protocol port (crates/mtmnet, docs/PARITY.md, Phase 6).

  Imports the protocol OpenMTM2 runs, its vendored copy of the OpenMTM2 Server project's protocol/ (OpenMTM2
  src/net/vendor/mtmnet/: mtm2-packets.js, room-messages.js, track-crc.js), and writes what it gives for fixed inputs:

    crates/mtmnet/fixtures/packets.json     every packet type of every profile: bytes, their decoding, the bytes again
    crates/mtmnet/fixtures/rejections.json  what strict decoding refuses and why, and what encoding refuses
    crates/mtmnet/fixtures/state.json       the truck state (0x02) in game units, angles and ping times
    crates/mtmnet/fixtures/profiles.json    sizes, guaranteed types, names and versions by profile
    crates/mtmnet/fixtures/room.json        room messages checked, race events, state and relay frames, room codes
    crates/mtmnet/fixtures/crc.json         track checksums of sample inputs

  The Rust tests (crates/mtmnet/tests/fixtures.rs) read them and must give the same: integers, bytes and text exactly,
  floats exactly too where the JavaScript computes in doubles from the same f32 values. Bytes are hex. Every input is
  generated here from a fixed seed, so a run gives the same files; no game data is read, and the fixtures are committed.

    node tools/mtmnet-fixtures.mjs

  Paths: OPENMTM2 (default ../OpenMTM2).
*/
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const OMC = resolve(HERE, "..");
const OPENMTM2 = resolve(process.env.OPENMTM2 ?? join(OMC, "../OpenMTM2"));
const VENDOR = join(OPENMTM2, "src/net/vendor/mtmnet");
const OUT = join(OMC, "crates/mtmnet/fixtures");

const P = await import(join(VENDOR, "mtm2-packets.js"));
const R = await import(join(VENDOR, "room-messages.js"));
const C = await import(join(VENDOR, "track-crc.js"));

/** mulberry32: a small fixed-seed generator, so every run writes the same fixtures. */
function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const hex = (bytes) => Buffer.from(bytes).toString("hex");
const bytesOf = (n, random) => Uint8Array.from({ length: n }, () => Math.floor(random() * 256));
/** Whether a decoded value holds only JSON-safe numbers (no NaN or infinity, which JSON cannot carry). */
const finite = (v) => (typeof v === "number" ? Number.isFinite(v) : Array.isArray(v) ? v.every(finite) : v && typeof v === "object" ? Object.values(v).every(finite) : true);
/** A decoded packet without its `bytes` (a rejection keeps them; the fixture has them already). */
const plain = (d) => Object.fromEntries(Object.entries(d).filter(([k]) => k !== "bytes"));
const write = (name, value) => {
  writeFileSync(join(OUT, name), JSON.stringify(value, null, 1) + "\n");
  return Array.isArray(value) ? value.length : Object.values(value).reduce((n, v) => n + (Array.isArray(v) ? v.length : 1), 0);
};
mkdirSync(OUT, { recursive: true });
const counts = {};

// ---- Packets ----

const PROFILE_NAMES = ["retail", "cp3", "cp4"];
const typesOf = (prof) => Array.from({ length: 256 }, (_, t) => t).filter((t) => P.packetSize(t, prof) !== null);
{
  const random = rng(0x6d746d32);
  const cases = [];
  const add = (profile, bytes, note) => {
    const decoded = P.decodePacket(bytes, profile);
    if (decoded.kind === null) throw new Error(`sample ${note} is refused: ${decoded.reason}`);
    const again = P.encodePacket(decoded.kind, decoded, decoded.sender, profile);
    cases.push({ profile, note, bytes: hex(bytes), decoded: plain(decoded), encoded: hex(again) });
  };
  for (const profile of PROFILE_NAMES) {
    for (const type of typesOf(profile)) {
      const size = P.packetSize(type, profile);
      // All zero but the type: what `encodePacket(type)` gives with no fields.
      add(profile, P.encodePacket(type, {}, 0, profile), "zero");
      // Random payloads: every byte of the layout, strings cut at their NUL, garbage after it dropped on encoding.
      for (let n = 0; n < 6; n++) {
        let bytes, d;
        do {
          bytes = bytesOf(size, random);
          bytes[0] = type;
          if (type === 0x02 && profile === "cp4") bytes[0x41] %= 3;
          d = P.decodePacket(bytes, profile);
        } while (!finite(plain(d)));
        add(profile, bytes, `random ${n}`);
      }
    }
  }
  // The tests' own values, encoded from fields.
  const named = [
    ["retail", "state", { pos: [1, 2, 3], bvel: [4, 5, 6], theta: 7, phi: 8, psi: 9, steer: 10, throttle: 255, brake: 128, gear: 4, autoShift: 1, vehicle: 3, score: 42.5 }, 7],
    ["retail", "go", {}, 0x12345678],
    ["retail", "track", { sit: "TPARK.SIT", name: "Farm Road 29" }, 1],
    ["retail", "truck", { truck: "X".repeat(40) }, 2],
    ["retail", "truck", { truck: "Café ÿĀ\u{1f600}" }, 2],
    ["retail", "info", { truck: "Bigfoot", version: P.MTM2_NET_VERSION, skill: 2, setup: [1, 1, 600, 1, 0], unknown1: -5, unknown2: 32767, status: 1, location: 3, team: 4 }, 3],
    ["retail", "positions", { positions: Array.from({ length: 9 }, (_, i) => [i, i * 2, i * 3]) }, 1],
    ["retail", "start", { sit: "A.SIT", laps: -3, weather: 2 }, 1],
    ["retail", "barrier", { code: P.BARRIER.SYNC }, 1],
    ["retail", "result", { code: P.BARRIER.RESULTS, lapsLed: 2, laps: 3, total: 181.37, best: 58.125 }, 1],
    ["retail", "chat", { flag: 1, private: 1, text: "hello there" }, 5],
    ["retail", "weather", { weather: -1 }, 5],
    ["retail", "horn", { truck: -2 }, 5],
    ["retail", "slot", { dpid: 0xfedcba98, slot: 65535 }, 5],
    ["retail", "listState", { a: 1, b: 2, c: 255 }, 5],
    ["retail", "checksum", { sit: "TPARK.SIT", name: "Farm Road 29", crc: 0xdeadbeef }, 1],
    ["cp3", "progress", { truck: 4, segments: 37, total: 81.25 }, 1],
    ["cp3", "collision", { target: 1, source: 6, linear: [1.5, -2, 3], angular: [0.25, 0.5, -1] }, 1],
    ["cp4", "start", { sit: "TPARK.SIT", laps: 3, weather: 1, raceId: (0x1234567 ^ (2 << 20)) | 1 }, 1],
    ["cp4", "raceLoaded", { raceId: 0x80000001 }, 2],
    ["cp4", "raceRelease", { raceId: 7 }, 2],
    ["cp4", "originalPhysics", { value: 1 }, 1],
    ["cp4", "parallelPenalty", { truck: 1, totalMs: 10000 }, 2],
  ];
  for (const [profile, kind, fields, sender] of named) add(profile, P.encodePacket(kind, fields, sender, profile), `${kind} fields`);
  counts.packets = write("packets.json", cases);
}

// ---- Rejections ----
{
  const random = rng(0x72656a);
  const cases = [];
  const reject = (profile, bytes, note) => {
    let out;
    try {
      const d = P.decodePacket(bytes, profile);
      out = { type: d.type, kind: d.kind, sender: d.sender, reason: d.reason ?? null };
    } catch (e) {
      out = { error: e.message };
    }
    cases.push({ profile, note, bytes: hex(bytes), ...out });
  };
  for (const profile of PROFILE_NAMES) {
    for (let n = 0; n < 12; n++) reject(profile, bytesOf(n, random), `short ${n}`);
    for (const type of typesOf(profile)) {
      const size = P.packetSize(type, profile);
      for (const len of [size - 1, size + 1, size + 8]) {
        const b = bytesOf(len, random);
        b[0] = type;
        reject(profile, b, `0x${type.toString(16)} at ${len} bytes`);
      }
    }
    // Types the profile does not have.
    for (let type = 0; type < 256; type++) {
      if (P.packetSize(type, profile) !== null) continue;
      const b = bytesOf(12 + (type % 40), random);
      b[0] = type;
      reject(profile, b, `type 0x${type.toString(16)}`);
    }
    for (const len of [12, 19, 20, 64]) {
      const b = bytesOf(len, random);
      b[0] = P.RADIO;
      reject(profile, b, `radio at ${len}`);
    }
  }
  // CP4's older poses: more than two is dropped.
  for (const count of [0, 1, 2, 3, 4, 255]) {
    const b = P.encodePacket("state", {}, 9, "cp4");
    b[0x41] = count;
    reject("cp4", b, `${count} older poses`);
  }
  const encoding = [];
  for (const profile of PROFILE_NAMES) {
    for (const kind of Object.keys(P.TYPES)) {
      try {
        P.encodePacket(kind, {}, 1, profile);
      } catch (e) {
        encoding.push({ profile, kind, error: e.message });
      }
    }
  }
  counts.rejections = write("rejections.json", { decoding: cases, encoding });
}

// ---- Profiles ----
{
  const profiles = PROFILE_NAMES.map((name) => {
    const prof = P.PROFILES[name];
    return {
      name, version: prof.version,
      sizes: typesOf(name).map((t) => [t, P.packetSize(t, name)]),
      guaranteed: [...prof.guaranteed].sort((a, b) => a - b),
    };
  });
  const versions = [0, 1, 0x0200, P.MTM2_NET_VERSION, 0x0204, 0x33ff, 0x3400, 0x3401, 0x3402, 0x3403, 0x3404, 0x3405, 0x3406, 0x3407, 0x3500, 0xffff]
    .map((v) => ({ version: v, profile: P.profileForVersion(v).name, known: P.knownVersion(v) }));
  counts.profiles = write("profiles.json", {
    profiles, versions, types: P.TYPES, radio: P.RADIO,
    constants: {
      application: P.MTM2_APPLICATION, mtm2: P.MTM2_NET_VERSION, cp3: P.CP3_NET_VERSION, cp4: P.CP4_NET_VERSION, cp4Beta: P.CP4_BETA_NET_VERSION,
      cpFirst: P.CP_FIRST_VERSION, sync: P.BARRIER.SYNC, results: P.BARRIER.RESULTS, exitCancelled: P.EXIT_CANCELLED,
      skill: P.SKILL, cp4MaxPoses: P.CP4_MAX_POSES, cpTickS: P.CP_TICK_S,
    },
  });
}

// ---- The truck state in game units, angles, ping times ----
{
  const random = rng(0x737461);
  const r = (lo, hi) => lo + (hi - lo) * random();
  const states = [];
  const special = [0, -0.001, 1e-9, Math.PI, -Math.PI, 2 * Math.PI, 7.5, -7.5, 1e6, -1e6];
  for (let n = 0; n < 40; n++) {
    const s = {
      pos: [r(-5000, 5000), r(-100, 500), r(-5000, 5000)], bvel: [r(-50, 50), r(-20, 20), r(-150, 150)],
      euler: n < special.length ? [special[n], -special[n] || 0, special[(n + 3) % special.length]] : [r(-4, 4), r(-4, 4), r(-7, 7)],
      steer: r(-0.8, 0.8), throttle: n % 7 === 0 ? 1.5 : r(-0.2, 1.1), brakeRear: r(0, 1), gear: 1 + (n % 6), autoShift: n % 2 === 0,
      vehicle: n % 10, score: n % 3 ? r(0, 1000) : 0, tick: Math.floor(r(0, 2 ** 32)),
      poses: Array.from({ length: n % 4 }, (_, i) => ({ age: i * 2 + 1 + (n % 3), pos: [r(-5000, 5000), r(-100, 500), r(-5000, 5000)], euler: [r(-4, 4), r(-4, 4), r(-7, 7)] })),
    };
    for (const profile of PROFILE_NAMES) {
      const bytes = P.encodePacket("state", P.stateFields(s, profile), n, profile);
      const back = P.stateFromPacket(P.decodePacket(bytes, profile), profile);
      states.push({ profile, state: s, bytes: hex(bytes), back });
    }
  }
  const angles = [];
  for (const a of [...special, Math.PI / 2, -Math.PI / 2, 0.1, -0.2, 3, 1e300, -1e300, ...Array.from({ length: 40 }, () => r(-20, 20))]) {
    angles.push({ angle: a, byte: P.angleToByte(a) });
  }
  const bytes = [];
  for (const b of [0, 1, 4, 63, 64, 127, 128, 129, 192, 255, 256, 300, -1, -129, 1000.5, 3.75]) bytes.push({ byte: b, angle: P.byteToAngle(b) });
  const ping = [];
  for (const ms of [0, 1, 1000, 1250, 1.5, 3640.888, 3640.889, 1e7, 123456789.123, -1, -1000]) ping.push({ ms, time: P.pingTime(ms) });
  const pingMs = [];
  for (const [a, b] of [[P.pingTime(1000), P.pingTime(1250)], [0, 0x120000], [0xfffffff0, 0x10], [5, 4], [0, 1], [12345, 99999999]]) pingMs.push({ sent: a, now: b, ms: P.pingMs(a, b) });
  counts.state = write("state.json", { states, angles, bytes, ping, pingMs });
}

// ---- Room messages ----
{
  const checks = [];
  const check = (message) => checks.push({ input: message, out: R.checkClient(message) });
  const raceChecks = [];
  const race = (e) => raceChecks.push({ input: e, out: R.checkRaceEvent(e) });
  // The tests' own.
  check({ type: "create", id: 3, name: "  Mud Pit  ", maxPlayers: 6, extra: "dropped" });
  check({ type: "create", name: "" });
  check({ type: "create", name: "x", maxPlayers: 40 });
  check({ type: "nope" });
  check({ type: "__proto__" });
  check({ type: "toString" });
  check([]);
  check(null);
  check("hello");
  check(5);
  check({ type: "chat", text: "hi\u0000there" });
  check({ type: "settings", track: { sit: "TPARK.SIT", name: "Farm Road 29", crc: 0x1234 }, laps: 5 });
  check({ type: "settings", track: null });
  check({ type: "race", e: { kind: "horn", vehicle: 3 } });
  check({ type: "race", e: { kind: "mode", data: { it: 2, points: { 1: 100, 2: 98 } } } });
  check({ type: "race", e: { kind: "mode", data: [1] } });
  check({ type: "race", e: { kind: "modeTruck", vehicle: 2, data: { trucks: { 2: { hp: 900 } } } } });
  check({ type: "race", e: { kind: "modeTruck", data: {} } });
  check({ type: "race", e: { kind: "wheels", vehicle: 3, lost: 5, axles: 1, wear: [1, 0.5, 0, 0.25], repairs: 2, pits: 1 } });
  check({ type: "race", e: { kind: "wheels", vehicle: 3, lost: 16, axles: 0 } });
  check({ type: "race", e: { kind: "wheels", vehicle: 3, lost: 1, axles: 0, wear: [2, 0, 0, 0] } });
  check({ type: "settings", wheels: true, wheelsRepairS: 12 });
  check({ type: "settings", rules: { physics: "evo2", aiBehaviour: "omtm2", "ext.combat.names": false, aiSpeed: 1.2 } });
  check({ type: "settings", rules: { nested: { a: 1 } } });
  check({ type: "settings", rules: { "bad key": 1 } });
  check({ type: "settings", rules: { "ext.race-rumble.laps": 3, "ext.cops-robbers.minutes": 5 } });
  check({ type: "settings", rules: Object.fromEntries(Array.from({ length: 200 }, (_, i) => [`k${i}`, "x".repeat(20)])) });
  check({ type: "settings", mode: "deathmatch" });
  check({ type: "settings", rules: {
    "ext.deathmatch.minutes": 5, "ext.deathmatch.toughness": "normal", "ext.deathmatch.respawn": true, "ext.deathmatch.repairs": false,
    "ext.deathmatch.cpuRepairs": true, "ext.deathmatch.helicopter": false, "ext.deathmatch.names": true, "ext.deathmatch.aggression": "high",
  } });
  {
    const truck = (v) => ({
      g: 0.123456789012345, e: 0.987654321098765, b: 0.5555555555555556, w: [0.1111111111111111, 0.2222222222222222, 0.3333333333333333, 1],
      l: [false, true, false, false], cr: 12345, d: 6789, wk: 12, rp: 3, wr: false, q: false, by: v % 8 + 1, sw: 2, dt: 9, rs: 9,
    });
    const data = { trucks: Object.fromEntries(Array.from({ length: 8 }, (_, i) => [i + 1, truck(i + 1)])), owed: Object.fromEntries(Array.from({ length: 8 }, (_, i) => [i + 1, { hp: 123456.789, wrecks: 40 }])) };
    check({ type: "race", e: { kind: "modeTruck", vehicle: 1, data } });
    check({ type: "race", e: { kind: "mode", data: { over: false, winner: 0, rules: { toughness: "tough", respawn: true, repairs: false, helicopter: false } } } });
  }
  // Every message type, good and bad.
  check({ type: "hello", protocol: 1, name: "Ann", client: "OpenMetalCrush 0.7.5", caps: ["cp3-relay/1", "room-race/1"] });
  check({ type: "hello", protocol: 1, name: "Ann" });
  check({ type: "hello", id: 1, protocol: 0, name: "Ann" });
  check({ type: "hello", protocol: 65536, name: "Ann" });
  check({ type: "hello", protocol: 1.5, name: "Ann" });
  check({ type: "hello", protocol: "1", name: "Ann" });
  check({ type: "hello", protocol: 1, name: "A".repeat(24) });
  check({ type: "hello", protocol: 1, name: "A".repeat(25) });
  check({ type: "hello", protocol: 1, name: "\u{1f600}".repeat(12) });
  check({ type: "hello", protocol: 1, name: "\u{1f600}".repeat(13) });
  check({ type: "hello", protocol: 1, name: "   " });
  check({ type: "hello", protocol: 1, name: " ﻿Ann 　\t" });
  check({ type: "hello", protocol: 1, name: "\u0085Ann\u0085" });
  check({ type: "hello", protocol: 1, name: "᠎Ann​" });
  check({ type: "hello", protocol: 1, name: "José" });
  check({ type: "hello", protocol: 1, name: "Åẛ̣ 각" });
  check({ type: "hello", protocol: 1, name: "a\u001fb\u007fc\u0080d" });
  check({ type: "hello", protocol: 1, name: "Ann", caps: [] });
  check({ type: "hello", protocol: 1, name: "Ann", caps: ["Bad-Cap"] });
  check({ type: "hello", protocol: 1, name: "Ann", caps: ["x".repeat(32)] });
  check({ type: "hello", protocol: 1, name: "Ann", caps: ["x".repeat(33)] });
  check({ type: "hello", protocol: 1, name: "Ann", caps: [""] });
  check({ type: "hello", protocol: 1, name: "Ann", caps: [5] });
  check({ type: "hello", protocol: 1, name: "Ann", caps: Array.from({ length: 16 }, (_, i) => `c${i}`) });
  check({ type: "hello", protocol: 1, name: "Ann", caps: Array.from({ length: 17 }, (_, i) => `c${i}`) });
  check({ type: "hello", protocol: 1, name: "Ann", caps: "cp3-relay/1" });
  check({ type: "hello", protocol: 1, name: "Ann", client: null });
  check({ type: "hello", protocol: 1, name: "Ann", client: 5 });
  check({ type: "list" });
  check({ type: "list", id: 0 });
  check({ type: "list", id: 0x7fffffff });
  check({ type: "list", id: 0x80000000 });
  check({ type: "list", id: -1 });
  check({ type: "list", id: 1.5 });
  check({ type: "list", id: null });
  check({ type: "list", id: "1" });
  check({ type: 5 });
  check({ type: null });
  check({});
  check({ type: true });
  check({ type: [1, "a", null, [2, 3]] });
  check({ type: { a: 1 } });
  check({ type: 1e21 });
  check({ type: 0.000001 });
  check({ type: 1e-7 });
  check({ type: -0.5 });
  check({ type: "x".repeat(30) });
  check({ type: "\u{1f600}".repeat(15) });
  // A type is looked up as a property name: a one-item list names the message too.
  check({ type: ["hello"], protocol: 1, name: "Ann" });
  check({ type: ["race"], e: { kind: "bogus" } });
  check({ type: "race", e: { kind: "bogus" } });
  check({ type: "create", name: "Room", password: "pw", maxPlayers: 2, public: true, classic: false, relay: true });
  check({ type: "create", name: "Room", maxPlayers: 1 });
  check({ type: "create", name: "Room", public: "yes" });
  check({ type: "create", name: "R".repeat(41) });
  check({ type: "join", room: "ABC234", password: "" });
  check({ type: "join", room: "" });
  check({ type: "join", room: "x".repeat(17) });
  check({ type: "leave", extra: 1 });
  check({ type: "profile", truck: "BIGFOOT.TRK", skill: 2, location: 99, ready: true, team: 15, latency: 60000, content: { sit: "TPARK.SIT", crc: -1 }, truckCrc: 0xffffffff });
  check({ type: "profile", skill: 3 });
  check({ type: "profile", content: { crc: 5 } });
  check({ type: "profile", content: { sit: "A", crc: 0x100000000 } });
  check({ type: "profile", truckCrc: -2 });
  check({ type: "profile", content: [] });
  check({ type: "chat", text: "hello", to: 5, team: [1, 2, 3] });
  check({ type: "chat", text: "  " });
  check({ type: "chat", text: "x".repeat(160) });
  check({ type: "chat", text: "x".repeat(161) });
  check({ type: "chat", text: "hi", team: [0] });
  check({ type: "chat", text: "hi", team: [null] });
  check({ type: "chat", text: "hi", team: Array.from({ length: 17 }, (_, i) => i + 1) });
  check({ type: "settings", track: { sit: "", crc: 1 } });
  check({ type: "settings", track: { sit: "A.SIT" } });
  check({ type: "settings", track: { sit: "A.SIT", crc: 1, extra: 2 }, laps: 99, weather: -1, mode: "", computers: 15, damage: true, collisions: false });
  check({ type: "settings", laps: 0 });
  check({ type: "settings", weather: 16 });
  check({ type: "settings", wheelsRepairS: 601 });
  check({ type: "settings", rules: [] });
  check({ type: "settings", rules: {} });
  check({ type: "settings", rules: { a: null } });
  check({ type: "settings", rules: { a: [1] } });
  check({ type: "settings", rules: { ["k".repeat(48)]: 1 } });
  check({ type: "settings", rules: { ["k".repeat(49)]: 1 } });
  check({ type: "settings", rules: { "": 1 } });
  check({ type: "settings", rules: { s: "y".repeat(100), t: "\u{1f600}".repeat(40), u: "a\u{1f600}".repeat(30) } });
  check({ type: "settings", rules: { big: 1e21, small: 0.000001, tiny: 1e-7, neg: -0.5, huge: 1.7976931348623157e308, int: 123456789012, frac: 1 / 3 } });
  // The 2048 limit, near its edge: JSON.stringify's length of the kept rules.
  // Each rule added one at a time, every step from 2030 to 2070 characters checked.
  const fillers = [
    (i) => (i % 3 === 0 ? 1e21 * i : i % 3 === 1 ? 0.000001 * i : "é\"\\\n".repeat(3)),
    (i) => (i % 2 ? i / 7 : -i * 1e-9),
    (i) => (i % 2 ? true : 1e300 * i),
  ];
  fillers.forEach((filler, seed) => {
    const rules = {};
    for (let i = 0; JSON.stringify(rules).length < 2070; i++) {
      rules[`r${seed}.${i}`] = filler(i);
      if (JSON.stringify(rules).length >= 2030) check({ type: "settings", rules: { ...rules } });
    }
  });
  check({ type: "kick", member: 1 });
  check({ type: "kick", member: 0 });
  check({ type: "kick" });
  check({ type: "start", weather: 3, computers: [{ name: "CPU 1", truck: "BIGFOOT.TRK", truckCrc: 7 }, { name: "CPU 2", truck: "" }] });
  check({ type: "start", weather: 3, computers: [{ name: "", truck: "X" }] });
  check({ type: "start", weather: 3, computers: [{ name: "C" }] });
  check({ type: "start" });
  check({ type: "loaded" });
  check({ type: "finish" });
  check({ type: "result", laps: 3, total: 181.25, best: 58.5, lapsLed: 1 });
  check({ type: "result", laps: 3, total: -1, best: 58.5 });
  check({ type: "result", laps: 3, total: 1e7, best: -1e7 });
  check({ type: "ping", t: 12345.678 });
  check({ type: "ping", t: 1e16 });
  check({ type: "ping" });
  check({ type: "race" });
  check({ type: "race", e: null });
  check({ type: "race", e: 5 });
  check({ type: "race", e: [] });
  check({ type: "race", id: 9, e: { kind: "split", vehicle: 2, next: 3, split: 12.5, extra: true } });
  // Race events alone.
  race({ kind: "split", vehicle: 2, next: 3, split: 12.5 });
  race({ kind: "split", vehicle: 0, next: 3, split: 12.5 });
  race({ kind: "split", vehicle: 17, next: 3, split: 12.5 });
  race({ kind: "teleport", vehicle: 1 });
  race({ kind: "positions", positions: [null, [1, 2, 3], [4, 5, 6]] });
  race({ kind: "positions", positions: [[1, 2]] });
  race({ kind: "positions", positions: [[1, 2, 3, 4]] });
  race({ kind: "positions", positions: [] });
  race({ kind: "positions", positions: Array.from({ length: 17 }, () => [0, 0, 0]) });
  race({ kind: "positions", positions: Array.from({ length: 18 }, () => [0, 0, 0]) });
  race({ kind: "positions", positions: [[1e8, 0, 0]] });
  race({ kind: "positions", positions: [[null, 0, 0]] });
  race({ kind: "go" });
  race({ kind: "damage", vehicle: 1, code: 0xffffffff });
  race({ kind: "lights", vehicle: 16, lamps: 3 });
  race({ kind: "yeehaw", vehicle: 4 });
  race({ kind: "gone", vehicle: 4 });
  race({ kind: "wheels", vehicle: 3, lost: 15, axles: 3 });
  race({ kind: "wheels", vehicle: 3, lost: 1, axles: 4 });
  race({ kind: "wheels", vehicle: 3, lost: 1, axles: 0, wear: [1, 1, 1, 1, 1] });
  race({ kind: "mode", data: null });
  race({ kind: 5 });
  race(null);
  race([]);
  race({});

  // State frames.
  const random = rng(0x726f6f6d);
  const r = (lo, hi) => lo + (hi - lo) * random();
  const frames = [];
  for (let n = 0; n < 30; n++) {
    const s = {
      vehicle: n % 17, seq: Math.floor(r(0, 65536)), time: Math.floor(r(0, 2 ** 32)),
      pos: [r(-5000, 5000), r(-100, 500), r(-5000, 5000)], bvel: [r(-50, 50), r(-20, 20), r(-150, 150)], euler: [r(-4, 4), r(-4, 4), r(-7, 7)],
      steer: r(-0.8, 0.8), throttle: r(0, 1), brakeRear: r(0, 1), brakeFront: r(0, 1), gear: Math.floor(r(-3, 8)), autoShift: n % 2 === 0, score: r(0, 1000),
    };
    const bytes = R.encodeState(s);
    frames.push({ bytes: hex(bytes), decoded: R.decodeState(bytes) });
  }
  // What decoding refuses.
  const badFrames = [];
  const base = R.encodeState({ vehicle: 1, pos: [1, 2, 3] });
  const bad = (bytes, note) => badFrames.push({ note, bytes: hex(bytes), decoded: R.decodeState(bytes) });
  bad(base.subarray(1), "67 bytes");
  bad(Uint8Array.from([...base, 0]), "69 bytes");
  { const b = base.slice(); b[0] = 2; bad(b, "kind 2"); }
  for (const at of [8, 20, 32, 44, 48, 52, 56, 64]) {
    const b = base.slice();
    new DataView(b.buffer).setFloat32(at, at % 8 ? Infinity : NaN, true);
    bad(b, `non-finite at ${at}`);
  }
  { const b = base.slice(); b[61] = 0xfe; b[62] = 9; b[60] = 0x80; bad(b, "flags without bit 0, reserved set, gear -128"); }
  const seq = [];
  for (const [a, b] of [[1, 65535], [65535, 1], [5, 5], [0x8000, 0], [0x7fff, 0], [0, 0x8000], [100, 99], [99, 100]]) seq.push({ a, b, newer: R.seqNewer(a, b) });

  // Relay frames.
  const relays = [];
  for (const [flags, member, len] of [[0, 0, 0], [1, 7, 10], [0, 0xabcd, 1200], [1, 65535, 1024], [0xfe, 3, 5], [0xff, 3, 1024]]) {
    const payload = bytesOf(len, random);
    relays.push({ flags, member, payload: hex(payload), bytes: hex(R.encodeRelay({ flags, member, payload })) });
  }
  const relayErrors = [];
  for (const [flags, len] of [[0, 1201], [1, 1025], [3, 1025], [2, 1201]]) {
    try {
      R.encodeRelay({ flags, member: 1, payload: new Uint8Array(len) });
      relayErrors.push({ flags, len, error: null });
    } catch (e) {
      relayErrors.push({ flags, len, error: e.message });
    }
  }
  const relayDecode = [];
  const dec = (bytes) => {
    const d = R.decodeRelay(bytes);
    relayDecode.push({ bytes: hex(bytes), decoded: d && { flags: d.flags, member: d.member, payload: hex(d.payload) } });
  };
  dec(new Uint8Array(0));
  dec(Uint8Array.from([0xc3, 0, 1]));
  dec(Uint8Array.from([0xc3, 0, 1, 2]));
  dec(Uint8Array.from([0xc2, 0, 1, 2, 5]));
  dec(Uint8Array.from([1, 0, 1, 2, 5]));
  dec(Uint8Array.from([0xc3, 0x81, 0x34, 0x12, 9, 8, 7]));
  for (const [flags, len] of [[0, 1200], [0, 1201], [1, 1024], [1, 1025], [2, 1201]]) {
    const b = new Uint8Array(4 + len);
    b[0] = 0xc3; b[1] = flags; b[2] = 5;
    const d = R.decodeRelay(b);
    relayDecode.push({ bytes: hex(b.subarray(0, 4)), length: b.length, decoded: d && { flags: d.flags, member: d.member, payloadLength: d.payload.length } });
  }

  // Room codes.
  const codes = [];
  for (let n = 0; n < 10; n++) {
    const values = Array.from({ length: R.LIMITS.code }, () => random());
    if (n === 0) values.fill(0);
    if (n === 1) values.fill(0.999999999);
    if (n === 2) values.fill(0.5);
    let i = 0;
    codes.push({ random: values, code: R.roomCode(() => values[i++]) });
  }
  const isCode = [];
  for (const s of ["ABCDEF", "ABCDE0", "ABCDE", "ABCDEFG", "abcdef", "AB2345", "ZZZZ99", "I23456", "O23456", "", "ABCDEÉ", 5, null])
    isCode.push({ input: s, ok: R.isRoomCode(s) });
  counts.room = write("room.json", {
    checks, raceChecks, frames, badFrames, seq, relays, relayErrors, relayDecode, codes, isCode,
    constants: {
      protocol: R.ROOM_PROTOCOL, path: R.ROOM_PATH, limits: R.LIMITS, error: R.ERROR, caps: R.CAPS, capsMax: R.CAPS_MAX, capLength: R.CAP_LENGTH,
      close: R.CLOSE, roomState: R.ROOM_STATE, raceEvents: R.RACE_EVENTS, codeAlphabet: R.CODE_ALPHABET, stateFrame: R.STATE_FRAME,
      stateSize: R.STATE_SIZE, stateMaxHz: R.STATE_MAX_HZ, relayTag: R.RELAY_TAG, relayHeader: R.RELAY_HEADER, relayMaxPayload: R.RELAY_MAX_PAYLOAD,
      relayReliable: R.RELAY_RELIABLE, relayMaxReliable: R.RELAY_MAX_RELIABLE, relayRate: R.RELAY_RATE,
    },
    relayOnly: [[], ["cp3-relay/1"], ["room-race/1"], ["cp3-relay/1", "room-race/1"], ["other"]].map((c) => ({ caps: c, relayOnly: R.relayOnly(new Set(c)) })),
  });
}

// ---- Track checksums ----
{
  const random = rng(0x637263);
  const cases = [];
  const enc = new TextEncoder();
  for (const bytes of [new Uint8Array(0), enc.encode("123456789"), Uint8Array.of(0), Uint8Array.of(0xff), new Uint8Array(1000), new Uint8Array(1000).fill(0xff), ...[1, 2, 3, 7, 64, 255, 4096, 65537].map((n) => bytesOf(n, random))]) {
    const cut = Math.floor(bytes.length / 3);
    cases.push({
      bytes: hex(bytes), crc: C.trackCrc(bytes),
      split: { at: cut, crc: C.crcUpdate(C.crcUpdate(C.crcStart(), bytes.subarray(0, cut)), bytes.subarray(cut)) },
    });
  }
  counts.crc = write("crc.json", { start: C.crcStart(), cases });
}

console.log(`fixtures in ${OUT}: ${Object.entries(counts).map(([k, n]) => `${k} ${n}`).join(", ")}`);
