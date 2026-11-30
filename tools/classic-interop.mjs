#!/usr/bin/env node
/*
  The other machine in omc-net's classic interop tests (crates/omc-net/tests/interop.rs): the OpenMTM2 Server
  project's own DirectPlay provider (dplay/provider.js) or CP3 direct connect node (cp3udp/node.js), driven over
  stdin and stdout so the Rust test can play against it. Localhost only; nothing is installed or changed in the
  server project, which is only imported.

      node tools/classic-interop.mjs <OpenMTM2-Server dir> <dplay|cp3> <host|join> '<options JSON>'

  Options: { bind, playerName, name, ip, port, enumPort, timeoutMs, session, openmtm2 }.
  With `session` (and `openmtm2`, the OpenMTM2 checkout), the node carries OpenMTM2's own classic session
  (src/net/legacy-session.js) over a transport made as src/net/bridge-transport.js makes it, and reports its
  "state" (on every change), "start", "chat", "notice" and "left"; commands then also take { cmd: "ready" },
  { cmd: "chat", text }, { cmd: "track", sit, name } and { cmd: "start" }.
  Out (one JSON object a line): { ev: "ready", ... } once hosting or joined, then "player", "host", "message"
  ({ from, to, hex }), "lost", "log", "error" ({ message }).
  In (one JSON object a line): { cmd: "send", to, hex, guaranteed }, { cmd: "leave" }, { cmd: "players" }.
*/
import path from "node:path";
import readline from "node:readline";
import { pathToFileURL } from "node:url";

const [serverDir, kind, role, json = "{}"] = process.argv.slice(2);
const opts = JSON.parse(json);
const out = (obj) => process.stdout.write(`${JSON.stringify(obj)}\n`);
const hex = (bytes) => Buffer.from(bytes).toString("hex");
/** What a session would hear: kept until it listens, as bridge-transport.js keeps a join's early events. */
const early = [];
let deliver = null;
const load = (rel) => import(pathToFileURL(path.join(serverDir, rel)).href);

async function main() {
  let node;
  if (kind === "dplay") {
    const { createDirectPlay } = await load("dplay/provider.js");
    const { MTM2_APPLICATION } = await load("protocol/mtm2-packets.js");
    node = createDirectPlay({ application: MTM2_APPLICATION, bind: opts.bind ?? "127.0.0.1", ...(opts.enumPort ? { enumPort: opts.enumPort } : {}) });
  } else {
    const { createDirectConnect } = await load("cp3udp/node.js");
    node = createDirectConnect({ bind: opts.bind ?? "127.0.0.1" });
  }
  const relay = (name, ...args) => (deliver ? deliver(name, ...args) : early.push([name, args]));
  node.on("player", (p) => relay("player", p));
  node.on("host", (h) => relay("host", h));
  node.on("lost", (l) => relay("lost", l));
  node.on("message", (m) => relay("message", m));
  node.on("player", (p) => out({ ev: "player", ...p }));
  node.on("host", (h) => out({ ev: "host", ...h }));
  node.on("lost", (l) => out({ ev: "lost", ...l }));
  node.on("log", (text) => out({ ev: "log", text }));
  node.on("message", ({ from, to, payload }) => out({ ev: "message", from, to, hex: hex(payload) }));

  if (kind === "dplay" && role === "host") {
    const ids = await node.host({ name: opts.name ?? "Node's Truckin' Game", playerName: opts.playerName ?? "Node" });
    out({ ev: "ready", ...ids, ports: node.ports() });
  } else if (kind === "dplay") {
    const found = await node.enumerate(opts.ip ?? "127.0.0.1", { timeoutMs: opts.timeoutMs ?? 500 });
    if (!found.length) throw new Error("no session found");
    const ids = await node.join(found[0], { playerName: opts.playerName ?? "Node" });
    out({ ev: "ready", ...ids, session: found[0].name, hostId: node.hostId(), players: node.players() });
  } else if (role === "host") {
    const r = await node.host({ playerName: opts.playerName ?? "Node", port: opts.port ?? 0 });
    out({ ev: "ready", ...r, port: node.ports().udpPort });
  } else {
    const r = await node.join({ ip: opts.ip ?? "127.0.0.1", port: opts.port, playerName: opts.playerName ?? "Node" });
    out({ ev: "ready", ...r, hostId: node.hostId() });
  }

  const session = opts.session ? await startSession(node) : null;
  if (!session) deliver = () => {};

  const rl = readline.createInterface({ input: process.stdin });
  rl.on("line", (line) => {
    let c;
    try { c = JSON.parse(line); } catch { return; }
    if (c.cmd === "send") {
      const n = node.send(c.to ?? 0, new Uint8Array(Buffer.from(c.hex, "hex")), { guaranteed: !!c.guaranteed });
      out({ ev: "sent", n });
    } else if (c.cmd === "players") {
      out({ ev: "players", players: node.players(), isHost: node.isHost() });
    } else if (c.cmd === "ready") {
      session.setReady(true);
    } else if (c.cmd === "chat") {
      session.chat(c.text);
    } else if (c.cmd === "track") {
      session.setTrack({ sit: c.sit, name: c.name });
    } else if (c.cmd === "start") {
      session.start({ resolveWeather: () => 1 });
    } else if (c.cmd === "leave") {
      if (session) session.leave(); else node.leave();
      setTimeout(() => process.exit(0), 400);
    }
  });
  rl.on("close", () => { node.stop?.(); setTimeout(() => process.exit(0), 400); });
}

/** OpenMTM2's classic session over this node, its transport as bridge-transport.js's `makeTransport`. */
async function startSession(node) {
  const { createLegacySession } = await import(pathToFileURL(path.join(opts.openmtm2, "src/net/legacy-session.js")).href);
  const { createEmitter } = await import(pathToFileURL(path.join(opts.openmtm2, "src/net/transport.js")).href);
  const tEvents = createEmitter();
  const me = node.self().playerId;
  const hostPlayer = () => node.players().find((p) => p.systemPlayerId === node.hostId())?.id ?? null;
  const peers = new Map(node.players().filter((p) => !p.local).map((p) => [p.id, p]));
  let host = node.isHost() ? me : hostPlayer();
  const t = {
    self: me,
    peers: () => [...peers.keys()],
    host: () => host,
    isHost: () => host === me,
    send: (to, bytes, { reliable = false } = {}) => node.send(to ?? 0, bytes, { guaranteed: reliable }),
    on: tEvents.on,
    close: () => node.leave(),
  };
  const session = createLegacySession({
    transport: t, me: { name: opts.playerName ?? "Node", truck: "GRAVE.TRK", skill: 2 }, hasTrack: () => true, trackCrc: async () => 0x1234,
  });
  const brief = (st) => ({
    self: st.self, hostId: st.hostId, isHost: st.isHost, canStart: st.canStart, track: st.game.track?.name ?? null, laps: st.game.laps,
    players: st.players.map((p) => ({ dpid: p.dpid, name: p.name, truck: p.truck, ready: p.ready, version: p.version })),
  });
  session.on("change", (st) => out({ ev: "state", state: brief(st) }));
  session.on("start", (e) => out({ ev: "start", sit: e.sit, weather: e.weather, laps: e.laps, entrants: e.entrants.map((x) => [x.dpid, x.vehicle]) }));
  session.on("chat", (c) => out({ ev: "chat", from: c.from, name: c.name, text: c.text }));
  session.on("notice", (n) => out({ ev: "notice", code: n.code, text: n.text }));
  session.on("left", (l) => out({ ev: "left", reason: l.reason }));
  const handle = (name, a) => {
    if (name === "player" && !a.local) {
      if (a.joined) peers.set(a.id, a); else peers.delete(a.id);
      tEvents.emit("peer", { id: a.id, name: a.name, joined: a.joined });
    } else if (name === "host") {
      host = a.local ? me : hostPlayer();
      tEvents.emit("host", host);
    } else if (name === "lost") tEvents.emit("lost", a.reason);
    else if (name === "message") tEvents.emit("message", a.from, a.payload);
  };
  // The session listens now; what came before follows right after, then everything as it comes.
  setTimeout(() => { for (const [name, args] of early.splice(0)) handle(name, ...args); deliver = handle; }, 0);
  setInterval(() => session.update(), 100).unref();
  out({ ev: "state", state: brief(session.state()) });
  return session;
}

main().catch((err) => { out({ ev: "error", message: err.message }); process.exit(1); });
