// Cross-play check for OpenMetalCrush's online rooms: browser OpenMTM2's own room client (src/net/room-transport.js
// and src/net/room-session.js, imported from the OpenMTM2 checkout, unchanged) joins a room an OMC client made, gets
// ready once the owner sets a track, races, sends its truck's state and a horn, and prints what it hears, one JSON
// object a line. Run by crates/omc-net/tests/rooms_live.rs (tools/net/rooms-live.sh).
//
//   node tools/net/rooms-crossplay.mjs <ws://server/play> <ROOM CODE>
//
// OPENMTM2_DIR is the OpenMTM2 checkout (default ../OpenMTM2 next to this repository). Node 22 or newer: its global
// WebSocket stands in for the browser's.
import { fileURLToPath, pathToFileURL } from "node:url";
import path from "node:path";

const [url, code] = process.argv.slice(2);
const here = path.dirname(fileURLToPath(import.meta.url));
const dir = process.env.OPENMTM2_DIR ?? path.resolve(here, "../../../OpenMTM2");
const load = (p) => import(pathToFileURL(path.join(dir, p)).href);
const { connectRooms } = await load("src/net/room-transport.js");
const { createRoomSession } = await load("src/net/room-session.js");

const log = (o) => console.log(JSON.stringify(o));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const giveUp = setTimeout(() => { log({ error: "timed out" }); process.exit(1); }, 30000);

const server = await connectRooms({ url, name: "Node", client: "OpenMTM2", caps: ["room-race/1"] });
const { room } = await server.request("join", { room: code });
const session = createRoomSession({ server, room, me: { name: "Node", truck: "GRAVE.TRK", skill: 1 }, hasTrack: () => true, trackCrc: async () => 0x12345678 });
log({ joined: room.code, you: server.info.you.id });
const upkeep = setInterval(() => session.update(), 1000);

let ready = false;
session.on("change", (st) => {
  if (st.game.track && !ready && !st.racing) {
    ready = true;
    session.setReady(true);
    log({ ready: true, track: st.game.track.sit });
  }
});
session.on("start", async (e) => {
  const link = session.raceLink();
  const mine = e.entrants.find((x) => x.local);
  log({ start: e.entrants.map((x) => [x.vehicle, x.name, x.local]) });
  let heard = 0;
  link.on("event", (ev) => {
    if (ev.kind === "state") { heard++; log({ state: { vehicle: ev.vehicle, pos: ev.pos, gear: ev.gear, seq: ev.seq } }); }
    else log({ event: ev.kind, vehicle: ev.vehicle });
  });
  await link.sync();
  log({ synced: true });
  for (let i = 0; i < 10; i++) {
    link.outgoing({ kind: "state", vehicle: mine.vehicle, pos: [0.5 + i, 2, 3], bvel: [0, 0, 5], euler: [0, 0, 1], steer: 0.25, throttle: 1, brakeRear: 0, brakeFront: 0, gear: 5, autoShift: true, score: 0 });
    await sleep(100);
  }
  link.outgoing({ kind: "horn", vehicle: mine.vehicle });
  while (heard < 5) await sleep(50);
  log({ done: true, heard });
  link.leave();
  session.leave();
  await sleep(200);
  clearInterval(upkeep);
  clearTimeout(giveUp);
  server.close();
  process.exit(0);
});
