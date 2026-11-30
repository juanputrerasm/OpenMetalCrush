// Cross-play check of an extension mode in an online room: browser OpenMTM2's own code (src/net/room-transport.js,
// room-session.js, net-race.js, and the mode's runtime and wire: game/extensions/session-loader.js, race-loader.js),
// imported from the OpenMTM2 checkout unchanged, plays one room with a hidden OpenMetalCrush client
// (`OMC_NET_TEST`), either side owning it. The OpenMTM2 side runs the mode's runtime on a small world of its own (as
// OpenMTM2's tests/net-extension.test.mjs does: no physics, its truck driven along a line), sends its truck and the
// mode's state through net-race.js as race.js does, and takes the other machine's. It prints what it heard, one JSON
// object a line, and a last `{ done }` line with the counts. Run by tools/net/rooms-mode-crossplay.sh.
//
//   node tools/net/rooms-mode-crossplay.mjs <ws://server/play> <host|join> <mode> [seconds]
//
// As host it makes a room on Tamarack Park with the mode and starts once the other player is ready; as join it joins
// the first room the server lists. OPENMTM2_DIR is the OpenMTM2 checkout (default ../OpenMTM2 next to this
// repository). Node 22 or newer.
import { fileURLToPath, pathToFileURL } from "node:url";
import path from "node:path";

const [url, part = "join", mode = "combat", secondsArg = "12"] = process.argv.slice(2);
const seconds = Number(secondsArg) || 12;
const host = part === "host";
const here = path.dirname(fileURLToPath(import.meta.url));
const dir = process.env.OPENMTM2_DIR ?? path.resolve(here, "../../../OpenMTM2");
const load = (p) => import(pathToFileURL(path.join(dir, p)).href);
const { connectRooms } = await load("src/net/room-transport.js");
const { createRoomSession } = await load("src/net/room-session.js");
const { createNetRace } = await load("src/net/net-race.js");
const { createExtensionSession } = await load("src/game/extensions/session-loader.js");
const wireOf = await load("src/game/extensions/race-loader.js");

const log = (o) => console.log(JSON.stringify(o));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const giveUp = setTimeout(() => { log({ error: "timed out" }); process.exit(1); }, (seconds + 90) * 1000);

/** The mode's payload as the race data would give it (race-loader.js `prepare`'s `simulation`, with its defaults). */
const PAYLOADS = {
  combat: { mode: "combat", laps: 3, toughness: "normal", credits: true, startCredits: 500, aggression: "low" },
  deathmatch: { mode: "deathmatch", minutes: 5, toughness: "normal", respawn: true, repairs: false, cpuRepairs: false, aggression: "normal", helicopter: false, spots: [] },
  tag: { mode: "tag", minutes: 5, it: 0 },
};

const server = await connectRooms({ url, name: "Node", client: "OpenMTM2", caps: ["room-race/1"] });
let room;
if (host) {
  ({ room } = await server.request("create", { name: "Node's room", maxPlayers: 8, public: true }));
} else {
  let code = null;
  for (let k = 0; k < 200 && !code; k++) {
    const { rooms } = await server.request("list");
    code = rooms?.[0]?.code ?? null;
    if (!code) await sleep(200);
  }
  ({ room } = await server.request("join", { room: code }));
}
const session = createRoomSession({ server, room, me: { name: "Node", truck: "GRAVE.TRK", skill: 1 }, hasTrack: () => true, trackCrc: async () => 0x12345678 });
log({ part, room: room.code, you: server.info.you.id, mode });
const upkeep = setInterval(() => session.update(), 1000);

let ready = false, started = false, set = false;
session.on("change", async (st) => {
  if (host) {
    if (!set) {
      set = true;
      session.setMode(mode);
      await session.setTrack({ sit: "TPARK.SIT", name: "Tamarack Park" });
    }
    if (!started && session.canStart() && st.players?.length > 1) {
      started = true;
      session.start();
    }
  } else if (st.game.track && !ready && !st.racing) {
    ready = true;
    session.setReady(true);
    log({ ready: true, track: st.game.track.sit, mode: st.game.mode ?? null });
  }
});
// The owner may already be able to start when the other joins between changes.
const startCheck = host ? setInterval(() => { if (!started && session.canStart() && session.state().players.length > 1) { started = true; session.start(); } }, 500) : null;

session.on("start", async (e) => {
  clearInterval(startCheck);
  const link = session.raceLink();
  // This machine's own truck first, as the race screen orders them (race.js: the player is truck 0).
  const order = [...e.entrants.filter((x) => x.local), ...e.entrants.filter((x) => !x.local)];
  log({ start: order.map((x) => [x.vehicle, x.name, x.local, !!x.computer]), mode: e.mode ?? null });
  const owned = order.map((x) => x.local || (host && x.computer));
  const trucks = order.map((x, i) => ({
    state: {
      pos: [1000 + i * 40, 0, 1000], euler: [0, 0, 0], heliTimer: 0, bvel: [0, 0, 0], matrix: [1, 0, 0, 0, 1, 0, 0, 0, 1],
      controls: { throttle: 0, brakeFront: 0, brakeRear: 0, gear: 4 }, tires: [0, 1, 2, 3].map(() => ({ penetration: -1, onGround: true, grip: 1 })), ap: { segment: 0 },
    },
    remote: !owned[i], params: { hubs: [[3, -2, 5], [-3, -2, 5], [3, -2, -5], [-3, -2, -5]], tireWidthFt: 2, tireRadiusFt: 2.5 }, recovery: {},
  }));
  const race = { clock: 0, startTime: 0, checkpoints: [], course: [], trucks: trucks.map(() => ({ place: 0, finished: false, lap: 1, laps: 0, checkpoint: 0 })), over: false };
  const env = {
    step: 1 / 60, trucks, race, levelBoxes: [], walls: [], course: [], specs: trucks.map((t) => ({ start: { pos: t.state.pos } })),
    ramps: [], ground: { height: () => 0, waterLevelFt: -1000 }, weather: () => 0, watchHeadway: () => {}, net: { authority: host ? "owner" : "follower" },
  };
  const runtime = createExtensionSession(PAYLOADS[mode], env);
  const wire = {
    toWire: (s, vOf) => wireOf.extensionNetToWire(mode, s, vOf),
    fromWire: (d, lOf, n) => wireOf.extensionNetFromWire(mode, d, lOf, n),
    ownToWire: (s, vOf) => wireOf.extensionNetOwnToWire(mode, s, vOf),
    ownFromWire: (d, lOf, n) => wireOf.extensionNetOwnFromWire(mode, d, lOf, n),
  };
  const net = createNetRace({ entrants: order.map((x, i) => ({ vehicle: x.vehicle, owned: owned[i] })), rateHz: 20, mode: wire });
  const heard = { state: 0, mode: 0, modeTruck: 0 };
  let lastMode = null, lastOwn = null;
  link.on("event", (ev) => {
    if (ev.kind in heard) heard[ev.kind]++;
    if (ev.kind !== "state") log({ event: ev.kind, vehicle: ev.vehicle });
    net.receive(ev);
  });
  await link.sync();
  log({ synced: true });
  const t0 = Date.now();
  let hurt = false;
  while (Date.now() - t0 < seconds * 1000) {
    for (const c of net.commands()) {
      if (c.name === "mode") { lastMode = c.value; runtime.applyNet?.(c.value); }
      else if (c.name === "modeOwn") { lastOwn = c.value; runtime.applyNetOwn?.(c.value); }
      else if (c.name === "remote") for (const u of c.value) { const t = trucks[u.truck]; if (t && u.pos) t.state.pos = [...u.pos]; }
      else if (c.name === "modeAuthority") env.net.authority = c.value ? "owner" : "follower";
    }
    race.clock = (Date.now() - t0) / 1000;
    const me = trucks[0].state;
    me.pos[2] += 1;
    // Halfway, this machine's truck is hurt and loses a wheel (Combat, Deathmatch): told at once to the other.
    if (!hurt && race.clock > seconds / 2 && runtime.debug?.combat) {
      hurt = true;
      runtime.debug.combat.trucks[0].global *= 0.4;
      runtime.debug.combat.trucks[0].lost[2] = true;
      log({ hurt: true });
    }
    runtime.tick();
    const reply = {
      net: [{ truck: 0, pos: me.pos, bvel: [0, 0, 60], euler: me.euler, steer: 0, throttle: 1, brakeRear: 0, brakeFront: 0, gear: 4, autoShift: true, score: runtime.score?.(0) ?? 0 }],
      race: { started: true, clock: race.clock, trucks: race.trucks.map((rt) => ({ laps: rt.laps, checkpoint: rt.checkpoint })) },
      modeNet: env.net.authority === "owner" ? runtime.netState?.() ?? null : null,
      modeOwn: runtime.netOwn?.() ?? null,
    };
    for (const ev of net.collect(reply, Date.now())) link.outgoing(ev);
    await sleep(50);
  }
  const view = runtime.view(race.clock);
  log({ done: true, heard, lastMode, lastOwn, view: { trucks: view.trucks?.map((t) => ({ hp: t.hp, wheels: t.wheels })) ?? null, it: view.it ?? null } });
  link.leave();
  session.leave();
  await sleep(300);
  clearInterval(upkeep);
  clearTimeout(giveUp);
  server.close();
  process.exit(0);
});
