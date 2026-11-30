/*
  Byte fixtures for the LAN wire codecs (docs/PARITY.md, Phase 6): classic MTM2's DirectPlay 4 messages and
  Community Patch 3's direct connect datagrams, as the OpenMTM2 Server project's codecs write and read them.

    crates/mtmnet/fixtures/dplay/cases.json    dplay/codec.js: GUIDs, strings, prefixes, framing, the TCP stream
                                               reader, every message encoder, decodeSystem on the encoded messages,
                                               on every truncation of them and on seeded corruptions, player
                                               messages, the ID allocator
    crates/mtmnet/fixtures/cp3udp/cases.json   cp3udp/codec.js: datagrams, names, IDs, the roster, the same way

  The Rust modules (crates/mtmnet/src/dplay.rs, cp3udp.rs) are checked against them byte for byte: every encoded
  message, every decoded value, every rejected input. Unlike the simulation's fixtures these hold no game data
  (sample values only), so they are committed with the crate.

    node tools/lan-codec-fixtures.mjs

  Paths: OPENMTM2_SERVER (default ../OpenMTM2-Server).

  Bytes are lowercase hex. Text decoded from UTF-16 is written with lone surrogates replaced by U+FFFD
  (String.prototype.toWellFormed), which is what Rust's String::from_utf16_lossy gives.
*/
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const OMC = resolve(HERE, "..");
const SERVER = resolve(process.env.OPENMTM2_SERVER ?? join(OMC, "../OpenMTM2-Server"));
const OUT = join(OMC, "crates/mtmnet/fixtures");

const dp = await import(join(SERVER, "dplay/codec.js"));
const cp = await import(join(SERVER, "cp3udp/codec.js"));

// ---- Helpers ----

const hex = (b) => Buffer.from(b.buffer ?? b, b.byteOffset ?? 0, b.byteLength ?? b.length).toString("hex");
const unhex = (h) => new Uint8Array(Buffer.from(h, "hex"));
/** A decoded value as JSON: bytes as hex, text well formed. */
function json(v) {
  if (v instanceof Uint8Array) return hex(v);
  if (typeof v === "string") return v.toWellFormed();
  if (Array.isArray(v)) return v.map(json);
  if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, json(x)]));
  return v;
}
/** Seeded PRNG (mulberry32), so the corrupted inputs are the same on every run. */
function prng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const rnd = prng(0x4f4d43);
const pick = (n) => Math.floor(rnd() * n);
/** Copies of `bytes` with one to three bytes replaced: small values, 0xff, or anything. */
function corruptions(bytes, count) {
  const out = [];
  for (let k = 0; k < count && bytes.length; k++) {
    const b = Uint8Array.from(bytes);
    const n = 1 + pick(3);
    for (let i = 0; i < n; i++) {
      const at = pick(b.length);
      const r = rnd();
      b[at] = r < 0.5 ? pick(64) : r < 0.7 ? 0xff : pick(256);
    }
    out.push(b);
  }
  return out;
}
/** Every truncation of a short input; a spread of them for a long one; three for a huge one (the fixture's size). */
function truncations(bytes) {
  if (bytes.length <= 600) return Array.from({ length: bytes.length }, (_, n) => bytes.subarray(0, n));
  if (bytes.length > 4000) return [140, bytes.length - 40, bytes.length - 1].map((n) => bytes.subarray(0, n));
  const cuts = new Set([0, 1, 4, 8, 20, 28, 36, 100, bytes.length - 1]);
  while (cuts.size < 60) cuts.add(pick(bytes.length));
  return [...cuts].sort((a, b) => a - b).map((n) => bytes.subarray(0, n));
}
const attempt = (fn) => {
  try { return { ok: fn() }; } catch (err) { return { error: err instanceof RangeError ? "range" : String(err.message) }; }
};

// ---- DirectPlay ----

const MTM2 = "{6CD1C6E0-96FB-11D1-A268-00A024F2C995}";
const app = dp.guidBytes(MTM2);
const d = {};

d.guid = [MTM2, "{A052A50B-FFE0-CF11-9C4E-00A0C905425E}", "6cd1c6e096fb11d1a26800a024f2c995", "{00000000-0000-0000-0000-000000000000}",
  "{6CD1C6E0-96FB-11D1-A268-00A024F2C99}", "{6CD1C6E0-96FB-11D1-A268-00A024F2C9950}", "{6CD1C6E0-96FB-11D1-A268-00A024F2C99G}",
  "{{6CD1-C6E0-96FB-11D1-A268-00A0-24F2-C995}}", "", " 6CD1C6E096FB11D1A26800A024F2C995"]
  .map((text) => {
    const r = attempt(() => dp.guidBytes(text));
    return r.ok ? { text, bytes: hex(r.ok), back: dp.guidText(r.ok) } : { text, error: true };
  });

d.ip = ["0.0.0.0", "10.0.0.5", "192.168.1.20", "255.255.255.255", "127.0.0.1", "1.2.3.4"].map((ip) => ({ ip, int: dp.ipToInt(ip), back: dp.intToIp(dp.ipToInt(ip)) }));

const texts = ["", "Juan", "Juan's Truckin' Game", "Ñandú", "日本語", "🚚 Truck", "a\u0000b"];
d.utf16z = texts.map((text) => ({ text, hex: hex(dp.utf16z(text)) }));
const view = (b) => new DataView(b.buffer, b.byteOffset, b.byteLength);
d.readUtf16z = [
  ["4a0075000000", 0], ["4a0075000000", 2], ["4a007500", 0], ["4a00750000", 0], ["4a0075", 0], ["", 0], ["4a000000", 4],
  ["4a000000", 9], ["00d84a000000", 0], ["3dd89ade00000000", 0], ["4a0075000000", 1],
].map(([h, at]) => { const r = dp.readUtf16z(view(unhex(h)), at); return { hex: h, at, text: r.text.toWellFormed(), end: r.end }; });

d.prefix = [[20, 2300, dp.TOKEN.REMOTE], [70, 2300, dp.TOKEN.REMOTE], [0xfffff, 65535, dp.TOKEN.FORWARD], [128, 0, dp.TOKEN.SERVER], [0x100005, 2301, 0x1fab]]
  .map(([total, port, token]) => ({ total, port, token, hex: hex(dp.prefix(total, port, token)) }));

const readPrefixJson = (p) => (p ? { size: p.size, token: p.token, sockaddr: p.sockaddr } : null);

// Every message encoder on sample values.
const desc1 = { flags: 0x404, instance: dp.guidBytes("{21FAA08E-42FC-B546-AFD3-5E1584FBBB60}"), application: app, maxPlayers: 1000, currentPlayers: 1, reserved1: 0x1e52a0a1, user: [0, 2, 3, 4] };
const desc2 = { flags: 0x46, instance: new Uint8Array(16).fill(1), application: app, maxPlayers: 8, reserved1: 0xdeadbeef };
const desc3 = { flags: 0xffffffff, instance: new Uint8Array(16).map((_, i) => i * 17), application: dp.GUID_NULL, maxPlayers: 0xffffffff, currentPlayers: 7, reserved1: 1, reserved2: 0x80000000, user: [0xffffffff, 1, 0x7fffffff, 0x12345678] };
const pJuan = { id: 7, flags: dp.PLAYER.SYSTEM | dp.PLAYER.INGROUP, shortName: "Juan", longName: "Juan P", tcp: { port: 2301, ip: "10.0.0.5" }, udp: { port: 2351, ip: "10.0.0.5" }, systemPlayerId: 7, version: 14 };
const pBare = { id: 0x9abcdef0 };
const pOwn = { id: 0x12340001, flags: 0, shortName: "Driver", longName: "Driver", systemPlayerId: 0x12340000, version: 14, tcp: { port: 2300, ip: 0 }, udp: { port: 2350, ip: 0 } };
const pData = { id: 3, flags: 0, shortName: "Ñandú 🚚", longName: "", tcp: { port: 2302, ip: "192.168.1.20" }, udp: { port: 2352, ip: "192.168.1.20" }, data: Uint8Array.from({ length: 5 }, (_, i) => i + 1), systemPlayerId: 2, version: 11 };
const players = [
  { id: 1, flags: dp.PLAYER.SYSTEM | dp.PLAYER.NAMESERVER | dp.PLAYER.INGROUP, tcp: { port: 2300 }, udp: { port: 2350 }, version: 14 },
  { id: 2, flags: 0, shortName: "Host", longName: "Host", tcp: { port: 2300 }, udp: { port: 2350 }, systemPlayerId: 1 },
  { id: 3, flags: dp.PLAYER.SYSTEM | dp.PLAYER.INGROUP, tcp: { port: 2301, ip: "10.0.0.9" }, udp: { port: 2351, ip: "10.0.0.9" }, version: 11 },
];
const bigData = [
  { id: 4, flags: 0, shortName: "Big", data: Uint8Array.from({ length: 300 }, (_, i) => i & 255), systemPlayerId: 3 },
  { id: 5, flags: dp.PLAYER.SYSTEM, data: Uint8Array.from({ length: 255 }, (_, i) => 255 - (i & 255)) },
  { id: 6, flags: 0, longName: "No system id" },
];
/** Player data long enough for a 4-byte length (2.2.3). */
const hugeData = { id: 8, flags: 0, data: Uint8Array.from({ length: 65536 }, (_, i) => (i * 7) & 255), systemPlayerId: 1 };

const samples = [
  ["enumSessions", { application: app }, 14],
  ["enumSessions", { application: dp.guidBytes("{A052A50B-FFE0-CF11-9C4E-00A0C905425E}"), flags: dp.ENUM.ALL, password: "Password" }, 14],
  ["enumSessions", { application: app, flags: dp.ENUM.AVAILABLE | dp.ENUM.PASSWORDREQUIRED, password: "日本" }, 9],
  ["enumSessionsReply", { desc: desc1, name: "LOTHAIR" }, 14],
  ["enumSessionsReply", { desc: desc2, name: "" }, 11],
  ["enumSessionsReply", { desc: desc3, name: "Juan's Truckin' Game 🚚" }, 13],
  ["requestPlayerId", { flags: dp.PLAYER.SYSTEM | dp.PLAYER.LOCAL }, 14],
  ["requestPlayerId", { flags: dp.PLAYER.LOCAL }, 10],
  ["requestPlayerReply", { id: 0x12345678, result: 0x8877014a }, 14],
  ["requestPlayerReply", { id: 1 }, 12],
  ["addForwardRequest", { playerId: 7, player: pJuan, password: "", tick: 99 }, 14],
  ["addForwardRequest", { toId: 5, playerId: 0xfffffffe, player: pData, password: "secret", tick: 0xfffffff0 }, 11],
  ["addForwardRequest", { playerId: 0x9abcdef0, player: pBare }, 9],
  ["addForward", { toId: 3, playerId: 7, player: pJuan }, 14],
  ["addForward", { playerId: 0x12340001, player: pOwn }, 13],
  ["addForwardAck", { id: 0x12340001 }, 14],
  ["addForwardReply", { error: 0x88770154 }, 14],
  ["superEnumPlayersReply", { desc: desc2, name: "Juan's Truckin' Game", players }, 14],
  ["superEnumPlayersReply", { desc: desc1, name: "", password: "pw", players: [] }, 14],
  ["superEnumPlayersReply", { desc: desc3, name: "Ñ", password: "🚚", players: [pJuan, pOwn, pData, pBare] }, 12],
  ["superEnumPlayersReply", { desc: desc2, name: "Big", players: bigData }, 14],
  ["superEnumPlayersReply", { desc: desc2, name: "Huge", players: [hugeData] }, 14],
  ["createPlayer", { playerId: 0x12340001, player: pOwn }, 14],
  ["createPlayer", { playerId: 3, player: pData }, 9],
  ["createPlayerVerify", { playerId: 0x12340001, player: pOwn }, 14],
  ["deletePlayer", { playerId: 0xdeadbeef }, 14],
  ["ping", { fromId: 1, tick: 2 }, 14],
  ["ping", { fromId: 0xffffffff, tick: 0x80000000 }, 9],
  ["pingReply", { fromId: 0x12340000, tick: 123456 }, 14],
  ["youAreDead", {}, 14],
  ["iAmNameServer", { hostId: 0x12340000, tcpPort: 2300, udpPort: 2350 }, 14],
  ["iAmNameServer", { toId: 9, hostId: 1, flags: 0x7, tcpPort: 65535, udpPort: 0 }, 11],
  ["playerWrapper", { message: unhex("706c61790600000001") }, 14],
  ["playerWrapper", { message: new Uint8Array(0) }, 14],
];

/** The fields as the Rust side builds them: bytes in hex, addresses dotted. */
function fieldsJson(v) {
  if (v instanceof Uint8Array) return hex(v);
  if (Array.isArray(v)) return v.map(fieldsJson);
  if (v && typeof v === "object") {
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, k === "ip" && typeof x === "number" ? dp.intToIp(x) : fieldsJson(x)]));
  }
  return v;
}

d.encode = samples.map(([fn, fields, version]) => ({ fn, fields: fieldsJson(fields), version, hex: hex(dp.encode[fn](fields, version)) }));

// Bodies no encoder writes, built by hand.
const manual = [];
{
  // SESSIONDESCCHANGED: header, IDTo, name offset, password offset, the description, the name.
  const name = dp.utf16z("Renamed");
  const w = new Uint8Array(20 + 80 + name.length);
  const v = new DataView(w.buffer);
  v.setUint32(0, dp.SIGNATURE, true); v.setUint16(4, dp.CMD.SESSIONDESCCHANGED, true); v.setUint16(6, 14, true);
  v.setUint32(8, 3, true); v.setUint32(12, 100, true);
  const descBody = dp.encode.enumSessionsReply({ desc: desc1, name: "" }, 14);
  w.set(descBody.subarray(8, 88), 20);
  w.set(name, 100);
  manual.push(w);
  const w2 = Uint8Array.from(w);
  new DataView(w2.buffer).setUint32(12, 0, true);
  manual.push(w2.subarray(0, 100));
  // REQUESTGROUPID, and a command the decoder does not read (PACKET).
  manual.push(unhex("706c61790600" + "0e00" + "05000000"));
  manual.push(unhex("706c61791500" + "0e00" + "0102030405"));
  manual.push(unhex("706c61793900" + "0e00"));
  // A SuperEnumPlayersReply with a group: members, a parent, shortcuts, and data of every length size.
  const sp = [];
  const u32 = (n) => { const b = new Uint8Array(4); new DataView(b.buffer).setUint32(0, n >>> 0, true); return [...b]; };
  const u16 = (n) => [n & 255, n >> 8];
  // A group: mask 0x1 short name, data 1-byte length, members 1-byte count, parent, shortcuts 2-byte count.
  sp.push(...u32(16), ...u32(0), ...u32(0x55), ...u32(0x1 | (1 << 4) | (1 << 6) | 0x100 | (2 << 9)), ...u32(1),
    ...dp.utf16z("Team"), 3, 9, 8, 7, 2, ...u32(2), ...u32(3), ...u32(0x77), ...u16(1), ...u32(0x99));
  // A player: data 2-byte length, SP data 4-byte length (mask code 3), no names.
  sp.push(...u32(16), ...u32(0), ...u32(0x66), ...u32((2 << 4) | (3 << 2)), ...u32(1), ...u16(2), 0xaa, 0xbb, ...u32(32),
    ...[...dp.frame(new Uint8Array(0), 0)].slice(4, 20), ...[...dp.frame(new Uint8Array(0), 0)].slice(4, 20));
  // A data length with a 4-byte size, and a size field of 0 (taken as 16).
  sp.push(...u32(0), ...u32(dp.PLAYER.SYSTEM), ...u32(0x67), ...u32(3 << 4), ...u32(12), ...u32(3), 1, 2, 3);
  const head = [...u32(dp.SIGNATURE)].slice(0, 4).concat(u16(dp.CMD.SUPERENUMPLAYERSREPLY), u16(14),
    u32(1), u32(1), u32(36 + 80), u32(1), u32(36), u32(0), u32(0));
  const descBytes = [...descBody.subarray(8, 88)];
  // The first record counts as a player, the second as a group, the third as a shortcut (read, then dropped).
  manual.push(Uint8Array.from([...head, ...descBytes, ...sp]));
  // The same with the counts swapped so all three are players.
  const h2 = Uint8Array.from([...head, ...descBytes, ...sp]);
  const v2 = new DataView(h2.buffer);
  v2.setUint32(8, 3, true); v2.setUint32(12, 0, true); v2.setUint32(20, 0, true);
  manual.push(h2);
}

const decodeJson = (body) => {
  const r = attempt(() => dp.decodeSystem(body));
  return r.ok ? { ok: json(r.ok) } : { error: r.error };
};
const bodies = [...d.encode.map((c) => unhex(c.hex)), ...manual];
d.decodeSystem = [];
for (const b of bodies) {
  d.decodeSystem.push({ hex: hex(b), ...decodeJson(b) });
  for (const t of truncations(b)) d.decodeSystem.push({ hex: hex(t), ...decodeJson(t) });
  if (b.length <= 2000) for (const c of corruptions(b, 60)) d.decodeSystem.push({ hex: hex(c), ...decodeJson(c) });
}
d.decodeSystem.push({ hex: "", ...decodeJson(new Uint8Array(0)) });
d.decodeSystem.push({ hex: "706c6179", ...decodeJson(unhex("706c6179")) });
d.decodeSystem.push({ hex: "504c415906000e00", ...decodeJson(unhex("504c415906000e00")) });

// Packed players on their own (2.2.2, 2.2.3).
d.packedPlayer = [pJuan, pBare, pOwn, pData, ...players, ...bigData.slice(0, 3)].map((p) => {
  const body = dp.encode.addForward({ playerId: p.id, player: p }, 14).subarray(28);
  return { player: fieldsJson(p), hex: hex(body), read: json(dp.readPackedPlayer(view(body), 0)) };
});
d.superPackedPlayer = [pJuan, pBare, pOwn, pData, ...players, ...bigData, hugeData].map((p) => {
  const body = dp.encode.superEnumPlayersReply({ desc: desc2, name: "", players: [p] }, 14).subarray(116);
  return { player: fieldsJson(p), hex: hex(body), read: json(dp.readSuperPackedPlayer(view(body), 0)) };
});

// Framing and the datagram split.
const frames = [dp.encode.ping({ fromId: 1, tick: 2 }, 14), dp.playerMessage(1, 2, new Uint8Array(61), 14), new Uint8Array(0), unhex("01")];
d.frame = frames.flatMap((body) => [0, 2300, 47624].map((port) => ({ body: hex(body), port, hex: hex(dp.frame(body, port)) })));

const datagrams = [
  dp.frame(dp.encode.ping({ fromId: 1, tick: 2 }, 14), 2300),
  dp.playerMessage(1, 2, new Uint8Array(61), 14),
  dp.frame(dp.playerMessage(3, 4, unhex("0909"), 14), 2301),
  new Uint8Array(0), unhex("00"),
];
{
  // A prefix whose size runs past the datagram, one with another family, one with a bad token, a size below 20.
  const f = dp.frame(dp.encode.ping({ fromId: 1, tick: 2 }, 14), 2300);
  datagrams.push(f.subarray(0, f.length - 1));
  const g = Uint8Array.from(f); g[4] = 23; datagrams.push(g);
  const h = Uint8Array.from(f); h[3] = 0xfa; datagrams.push(h);
  const k = Uint8Array.from(f); k[0] = 19; k[1] = 0; k[2] = 0xb0; datagrams.push(k);
  const l = Uint8Array.from([...f, 1, 2, 3]); datagrams.push(l);
  datagrams.push(f.subarray(0, 23), f.subarray(0, 24), dp.prefix(24, 2300, dp.TOKEN.FORWARD).slice(), Uint8Array.from([...dp.prefix(24, 9, dp.TOKEN.SERVER), 1, 2, 3, 4]));
  for (const c of corruptions(f, 40)) datagrams.push(c);
}
d.splitDatagram = datagrams.map((b) => { const s = dp.splitDatagram(b); return { hex: hex(b), prefix: readPrefixJson(s.prefix), body: hex(s.body) }; });
d.readPrefix = datagrams.map((b) => ({ hex: hex(b), result: readPrefixJson(dp.readPrefix(b)) }));
d.isSystem = [...bodies.slice(0, 6), dp.playerMessage(5, 6, unhex("02000000"), 14), unhex("706c6179"), unhex("706c617900000000"), new Uint8Array(0)]
  .map((b) => ({ hex: hex(b), system: dp.isSystem(b) }));

// The TCP stream reader: whole messages out of chunks split anywhere, and broken streams.
d.stream = [];
{
  const a = dp.frame(dp.encode.ping({ fromId: 1, tick: 2 }, 14), 2300);
  const b = dp.frame(dp.playerMessage(3, 4, unhex("0909"), 14), 2300);
  const c = dp.frame(dp.encode.superEnumPlayersReply({ desc: desc2, name: "Juan's Truckin' Game", players }, 14), 2301);
  const e = dp.frame(new Uint8Array(0), 2300);
  const all = Uint8Array.from([...a, ...b, ...c, ...e]);
  const streams = [];
  for (const step of [1, 2, 7, 20, 64, all.length]) {
    const chunks = [];
    for (let i = 0; i < all.length; i += step) chunks.push(all.slice(i, i + step));
    streams.push({ chunks, maxSize: 0xfffff });
  }
  // Random cuts, a broken stream after good messages, a message over maxSize, garbage.
  for (let k = 0; k < 10; k++) {
    const chunks = [];
    for (let i = 0; i < all.length;) { const n = 1 + pick(90); chunks.push(all.slice(i, i + n)); i += n; }
    streams.push({ chunks, maxSize: 0xfffff });
  }
  streams.push({ chunks: [Uint8Array.from([...a, ...new Uint8Array(24).fill(0xff)]), b], maxSize: 0xfffff });
  streams.push({ chunks: [a, b, c], maxSize: 60 });
  streams.push({ chunks: [new Uint8Array(24).fill(0xff)], maxSize: 0xfffff });
  streams.push({ chunks: [new Uint8Array(19).fill(0xff), new Uint8Array(1).fill(0xff)], maxSize: 0xfffff });
  streams.push({ chunks: [a.subarray(0, 10), new Uint8Array(0), a.subarray(10)], maxSize: 0xfffff });
  for (const { chunks, maxSize } of streams) {
    const pushes = [];
    let got = [];
    const read = dp.createStreamReader(({ prefix: p, body }) => got.push({ prefix: readPrefixJson(p), body: hex(body) }), maxSize);
    for (const chunk of chunks) {
      got = [];
      let error = false;
      try { read(chunk); } catch { error = true; }
      pushes.push({ messages: got, error });
      if (error) break;
    }
    d.stream.push({ chunks: chunks.map(hex), maxSize, pushes });
  }
}

// Player messages.
d.playerMessage = [
  [5, 6, unhex("02000000"), 14], [dp.SIGNATURE, 6, unhex("01"), 14], [dp.SIGNATURE, 0, new Uint8Array(0), 11], [0, 0, new Uint8Array(0), 14],
  [0xffffffff, 1, Uint8Array.from({ length: 200 }, (_, i) => i), 9], [1, 2, unhex("706c6179"), 14],
].map(([from, to, payload, version]) => ({ from, to, payload: hex(payload), version, hex: hex(dp.playerMessage(from, to, payload, version)) }));
d.decodePlayerMessage = ["", "01020304050607", "0102030405060708", "01020304050607080900", "706c617919000e00"].map((h) => {
  const r = attempt(() => dp.decodePlayerMessage(unhex(h)));
  return r.ok ? { hex: h, ok: json(r.ok) } : { hex: h, error: true };
});

// The host's player IDs (3.2.5.4).
d.idAllocator = [];
for (const [key, startAt] of [[0x5a5a1234, 0], [0, 0xffff], [0xffffffff, 0x1234], [0xdeadbeef, 0x10005]]) {
  const ids = dp.createIdAllocator(key, startAt);
  const ops = [];
  const given = [];
  for (let k = 0; k < 40; k++) {
    const r = rnd();
    if (r < 0.55 || !given.length) { const id = ids.next(); given.push(id); ops.push(["next", id]); }
    else if (r < 0.85) { const id = given.splice(pick(given.length), 1)[0]; ids.release(id); ops.push(["release", id]); }
    else { const id = pick(0x100000000); ids.claim(id); ops.push(["claim", id]); }
  }
  d.idAllocator.push({ key, start: startAt, ops });
}

// ---- CP3 direct connect ----

const c = {};
const datagramSamples = [
  { type: cp.TYPE.RELIABLE, a: 7, b: 2, c: 0, payload: unhex("800102") },
  { type: cp.TYPE.CONNECT },
  { type: cp.TYPE.CONNECTED, b: 1 },
  { type: cp.TYPE.JOIN, payload: cp.nameBytes("Juan") },
  { type: cp.TYPE.WELCOME, b: 1, payload: cp.idPayload(3) },
  { type: cp.TYPE.DATA, b: 2, c: 3, payload: Uint8Array.from({ length: 61 }, (_, i) => i) },
  { type: cp.TYPE.ACK, a: 0xffffffff, b: 0x80000000 },
  { type: cp.TYPE.PING, a: 0x12345678, b: 1 },
  { type: cp.TYPE.PONG, a: 0x12345678, b: 2 },
  { type: cp.TYPE.LEAVE, b: 2, payload: cp.idPayload(2) },
  { type: cp.TYPE.ROSTER, b: 1, payload: cp.encodeRoster([{ id: 2, ip: "192.168.1.20", port: 51000 }, { id: 3, ip: "10.0.0.5", port: 2350 }]) },
  { type: 255, a: 1, b: 2, c: 3, payload: new Uint8Array(cp.MAX_PAYLOAD).fill(0x5a) },
  { type: 0, payload: new Uint8Array(0) },
];
c.encode = datagramSamples.map((s) => ({ type: s.type, a: s.a ?? 0, b: s.b ?? 0, c: s.c ?? 0, payload: hex(s.payload ?? new Uint8Array(0)), hex: hex(cp.encode(s)) }));
c.encodeRejected = [cp.MAX_PAYLOAD + 1, 2000].map((n) => {
  const r = attempt(() => cp.encode({ type: 1, payload: new Uint8Array(n) }));
  return { payloadLength: n, error: !!r.error };
});
const decodeCp = (b) => { const r = cp.decode(b); return r ? { type: r.type, a: r.a, b: r.b, c: r.c, payload: hex(r.payload) } : null; };
c.decode = [];
for (const s of c.encode) {
  const b = unhex(s.hex);
  c.decode.push({ hex: s.hex, result: decodeCp(b) });
  for (const t of truncations(b)) c.decode.push({ hex: hex(t), result: decodeCp(t) });
  for (const k of corruptions(b.subarray(0, Math.min(b.length, 200)), 20)) c.decode.push({ hex: hex(k), result: decodeCp(k) });
}
{
  // A length field past the end (cut to what came), extra bytes after the payload (dropped), a bad magic.
  const b = unhex(c.encode[0].hex);
  const longer = Uint8Array.from(b); new DataView(longer.buffer).setUint16(6, 500, true); c.decode.push({ hex: hex(longer), result: decodeCp(longer) });
  const extra = Uint8Array.from([...b, 9, 9, 9]); c.decode.push({ hex: hex(extra), result: decodeCp(extra) });
  const bad = Uint8Array.from(b); bad[3] = 0x34; c.decode.push({ hex: hex(bad), result: decodeCp(bad) });
  const shortened = Uint8Array.from(b); new DataView(shortened.buffer).setUint16(6, 1, true); c.decode.push({ hex: hex(shortened), result: decodeCp(shortened) });
}

c.nameBytes = ["", "Juan", "Driver", "José", "Ñandú", "日本", "🚚", "x".repeat(31), "y".repeat(32), "z".repeat(40), "a\u0000b", "ÿĀǿ"]
  .map((name) => ({ name, hex: hex(cp.nameBytes(name)) }));
c.readName = ["4a75616e" + "00".repeat(28), "", "4a75616e", "41".repeat(32), "41".repeat(40), "e9ff80" + "00".repeat(29), "00414243", "4100420043"]
  .map((h) => ({ hex: h, name: cp.readName(unhex(h)) }));
c.idPayload = [0, 1, 2, 0xffffffff, 0x12345678].map((id) => ({ id, hex: hex(cp.idPayload(id)) }));
c.readId = ["", "01", "010203", "01000000", "78563412ff", "ffffffff"].map((h) => ({ hex: h, id: cp.readId(unhex(h)) }));

const rosters = [
  [],
  [{ id: 2, ip: "192.168.1.20", port: 51000 }, { id: 3, ip: "10.0.0.5", port: 2350 }],
  Array.from({ length: 10 }, (_, i) => ({ id: i + 1, ip: `10.0.${i}.${255 - i}`, port: 2350 + i })),
  [{ id: 0xffffffff, ip: "255.255.255.255", port: 65535 }, { id: 0, ip: "0.0.0.0", port: 0 }],
];
c.encodeRoster = rosters.map((peers) => ({ peers, hex: hex(cp.encodeRoster(peers)) }));
c.decodeRoster = [];
for (const r of c.encodeRoster) {
  const b = unhex(r.hex);
  c.decodeRoster.push({ hex: r.hex, result: cp.decodeRoster(b) });
  for (const t of truncations(b)) c.decodeRoster.push({ hex: hex(t), result: cp.decodeRoster(t) });
}
{
  // A count over 8 with enough bytes (read as 8), a huge count, extra bytes.
  const ten = unhex(c.encodeRoster[2].hex);
  const tenAsTen = Uint8Array.from([...ten.subarray(0, 4), ...ten.subarray(4), ...new Uint8Array(20)]);
  new DataView(tenAsTen.buffer).setUint32(0, 10, true);
  c.decodeRoster.push({ hex: hex(tenAsTen), result: cp.decodeRoster(tenAsTen) });
  const huge = Uint8Array.from(ten); new DataView(huge.buffer).setUint32(0, 0xffffffff, true);
  c.decodeRoster.push({ hex: hex(huge), result: cp.decodeRoster(huge) });
  const extra = Uint8Array.from([...unhex(c.encodeRoster[1].hex), 1, 2, 3]);
  c.decodeRoster.push({ hex: hex(extra), result: cp.decodeRoster(extra) });
}

// ---- Write ----

const constants = {
  dplay: { SIGNATURE: dp.SIGNATURE, TOKEN: dp.TOKEN, PREFIX: dp.PREFIX, HEADER: dp.HEADER, ENUM_PORT: dp.ENUM_PORT, PORT_RANGE: dp.PORT_RANGE,
    VERSION: dp.VERSION, CMD: dp.CMD, PLAYER: dp.PLAYER, SESSION: dp.SESSION, ENUM: dp.ENUM, DPERR: dp.DPERR },
  cp3udp: { MAGIC: cp.MAGIC, HEADER: cp.HEADER, MAX_PAYLOAD: cp.MAX_PAYLOAD, MAX_RELIABLE: cp.MAX_RELIABLE, DEFAULT_PORT: cp.DEFAULT_PORT,
    HOST_ID: cp.HOST_ID, MAX_PEERS: cp.MAX_PEERS, NAME_BYTES: cp.NAME_BYTES, TYPE: cp.TYPE },
};

for (const [name, cases] of [["dplay", { constants: constants.dplay, ...d }], ["cp3udp", { constants: constants.cp3udp, ...c }]]) {
  const dir = join(OUT, name);
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "cases.json"), JSON.stringify(cases));
  const counts = Object.entries(cases).filter(([k]) => k !== "constants").map(([k, v]) => `${k} ${v.length}`).join(", ");
  console.log(`${name}: ${counts}`);
}
