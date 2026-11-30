# Bugs found in OpenMTM2 during the port

OpenMetalCrush matches OpenMTM2 1:1, bugs included, until the port is done. Bugs found in OpenMTM2 while porting
are listed here, then fixed in both builds (OpenMTM2 first, then OMC) after the port.

Each entry names the OpenMTM2 source, what goes wrong, and where OMC copies it.

## Open

### Time Attack's ghost is never kept

- **OpenMTM2:** `src/ui/screens/race.js` (`ghostKey = \`ghost:${track.file}\``) with `src/worker/user-data.js`
  `validKey` (`/^[a-z0-9-]+$/`).
- **What happens:** the ghost's key has a colon, capitals and a dot, so `readUserData` and `writeUserData` throw
  "Bad data key" and race.js's `.catch(() => {})` swallows it: a beaten lap's ghost is never saved and never read back,
  so every Time Attack session starts without a ghost and races only the ghost of its own laps. Fix: a key the store
  takes (`ghost-tpark-sit`), or a store that keeps any key.
- **OMC:** `race_mode` asks `user_data::UserData` for the same key, whose `valid_key` refuses it the same way.

### Night 2D cockpit speckle

- **OpenMTM2:** `src/render/cockpit-art.js`, the night shading of the 2D cockpit art.
- **What happens:** at night the 2D cockpit shows speckles. The shading uses VGA.LTE's light table on cockpit
  art drawn with the cockpit's own palettes, so some entries land on unrelated colours.
- **OMC:** the cockpit port does the same, to match OpenMTM2.

### Room messages accept a list as the message type

- **OpenMTM2:** `src/net/vendor/mtmnet/room-messages.js` (generated from OpenMTM2-Server 0.4.3 `protocol/room-messages.js`),
  `checkClient`.
- **What happens:** the type is looked up with `Object.hasOwn(CLIENT_MESSAGES, m.type)`, which turns the value into
  text, so `{"type":["hello"]}` passes as a `hello` and keeps `type: ["hello"]`. `{"type":["race"],"e":{...}}` passes
  without its race event being checked, since that check runs only for the string `"race"`. Fix: require
  `typeof m.type === "string"`.
- **OMC:** `mtmnet::room::check_client` does the same (its fixtures record both cases).

### Joining a room without its track shows no notice

- **OpenMTM2:** `src/net/room-session.js` `createRoomSession`.
- **What happens:** `adopt(room)` runs `checkTrack()` before any listener is attached, so a player joining a room
  whose track they lack never sees "You do not have this track". The profile with crc -1 is still sent.
- **OMC:** `omc_net::room_session` does the same.

### A CP4 relay room shows no room code, and its chat box counts to 160

- **OpenMTM2:** `src/ui/screens/multiplayer.js` (`rooms = session.state().kind === "rooms"`) and `src/ui/race-chat.js`
  (`CHAT_MAX[net.kind === "rooms" ? "rooms" : "classic"]`), with `src/app/net.js` `attachRoom`.
- **What happens:** a CP4 relay room runs the classic session, whose `state()` has no `kind` and no `room`, so the
  Multiplayer screen shows it as a classic game: no room code, no Copy invite. The race chat goes by `net.kind`, which
  is "rooms" there, so its box allows 160 characters while the classic session cuts a line to the game's 81.
- **OMC:** the same: `omc_net::game::GameState::rooms` is the room session's alone, and the race chat's limit follows
  `NetRaceParams::rooms`.

### HD backdrop panels show a faint light line far off

- **OpenMTM2:** `src/render/track-scene.js` `createBackdrops` (`sealPanels`, reach 3) with `modelTexture`
  (`cp4MipChain`, src/shared/cp4-mips.js).
- **What happens:** an HD backdrop's see-through texels are white (Community Patch 3's backdropsHD.pod, TPARK's
  EE4DROP.PNG). The seal makes solid only the 3 texels round each panel; the smaller mip levels still take the white
  beyond them (Community Patch 4's chain keeps a texel solid if any of its four is, and counts white as a colour). Where
  the picture is drawn small (a wide view, at 1600 x 400 the TPARK panels are read at mip 1 to 2) a faint light line
  shows at some panel joins, and the skyline has a light fringe. A seal wide enough to cover the levels used (24 texels
  tried) removes the line but smears the skyline up into the sky. Fix: make the mips from the sealed picture with the
  see-through texels left out of the colour, or seal by panel rather than by distance.
- **OMC:** `track_scene.rs` `seal_panels` and the CP4 chain do the same, to match OpenMTM2.

### Coplanar model faces z-fight on converted city tracks

- **OpenMTM2:** `src/render/track-scene.js` `modelMaterial` and `placeObjects` (InstancedMesh: `instanceMatrix` then
  `modelViewMatrix`, so a vertex is in world feet before the camera is taken off), `src/ui/screens/race.js` (camera
  near 0.5 ft, far the draw distance, the default 24-bit depth).
- **What happens:** Community Patch 4 tracks converted from other games (Crazy Taxi's CTARCADE.POD) have faces laid
  on others in the same plane: lane marks and kerb strips over the road (CAB101.BIN's CA119 over CA84, both at 99.9
  ft), leaf cards on leaf cards, and pairs of faces back to back. A Community Patch 3 material's TWOSIDED draws both
  of a back-to-back pair from either side (CTARCADE: about 60 such pairs on 0x81 and 0x89 materials). Nothing offsets
  them (no `polygonOffset` on model parts), and the vertex math at 10,000 ft from the origin rounds each vertex by
  about 1/1000 ft, so the two faces win pixel by pixel as the camera moves. Fix: a small depth offset for a part that
  lies on another of its model (found at build time), or the camera taken off in double precision (`modelViewMatrix`
  per placement).
- **OMC:** the same: `crates/omc-render/src/shaders/world.wgsl` works the vertex out in world feet and then
  `view.view_proj`, no bias on model parts, and `omc-assets` `model.rs` takes TWOSIDED as OpenMTM2 does. Tried and
  kept out (no change seen on CTARCADE's marks): the opaque pipelines' compare as three.js's LessEqual, and the
  camera taken off per instance before the projection.

### Hockey's rink drops the race's physics rules

- **OpenMTM2:** `src/game/extensions/hockey.js` `rinkGround`, used by `src/worker/sim-worker.js` as every truck's
  `ownGround` (`extensionSessionGround`).
- **What happens:** the rink's ground is a new object with `height`, `normal`, `ramps`, `waterLevelFt`, `weather` and
  `surface` only. The worker sets `rules` on the track's ground before the rink is made from it, so the rink has none,
  and the truck step's `ctx.ground.rules` is undefined: on Breakneck Ridge's rink every truck runs by plain MTM2's
  rules whatever the physics chosen (OMTM2's handling, CP4's limits, the weather grip rule are not applied). It has no
  `tireSurface`, `waterLevelAt` or `worldFt` either. Fix: give the rink the ground's `rules` (and the rest) through,
  as it does the weather.
- **OMC:** `omc-sim` `extensions::hockey::RinkGround` answers `rules()` with none, the other three as their defaults.

### Cops & Robbers' labels are one line

- **OpenMTM2:** `src/game/extensions/race-loader.js` `CNR.labels` (`` `${label}\n${role}` ``), drawn by
  `src/render/name-tags.js`.
- **What happens:** the label is made one string with a newline in it, where the other modes add a line to the
  label's list. The name tags take a string as one line, so the role is not drawn on a line of its own; with the
  Names key on both names the label is a list, and the string joins it with a comma ("Mark,Bigfoot\nCop"). Fix: add
  the role as a line (`withLine`), as Hockey's teams and Race & Rumble's roles are.
- **OMC:** `omc-rules` `extensions::party_race::labels` makes the same one line.

### A Terminal Velocity, Fury3 or Hellbender level's replay never loads

- **OpenMTM2:** `src/ui/screens/race.js` (`level: track.path.split(/[\\/]/).pop().toLowerCase()`) with
  `src/game/replay.js` `levelPath` (`` `WORLD\\${...}` ``) and `src/ui/screens/replay.js`.
- **What happens:** the replay keeps the level's file name (`canyon.lvl`) and the replay screen looks the track up as
  `WORLD\CANYON.LVL`, but a level is `LEVELS\CANYON.LVL`: the build reads nothing and fails with "is not a Terminal
  Velocity, Fury3 or Hellbender surface level", so the Winner's Circle's replay and a saved one of these levels never
  play. Fix: keep the folder for a `.LVL` (`LEVELS\`), or look the level up in the catalogue by its file.
- **OMC:** `omc_rules::replay::level_path` makes the same `WORLD\` path, and `omc_assets::tv_track` refuses it the
  same way.

### A Terminal Velocity, Fury3 or Hellbender level's dust takes the first tile's tone everywhere

- **OpenMTM2:** `src/worker/tv-track-build.js` (`sim.clr: new Uint16Array(GRID * GRID)`) with `src/render/scenery.js`
  (`const cells = ... build.sim.clr`, `textures` by `tileTones(build.terrain.atlas)`).
- **What happens:** the effects find a cell's tile in `sim.clr`, which these levels leave all 0 (the simulation reads
  no surface table there), so the dust and the ruts take tile 0's mean colour on every cell, whatever tile the ground
  draws. Fix: hand the effects the drawn tile grid (the level's `.CLR` words) apart from the simulation's.
- **OMC:** `openmetalcrush` `race_effects::prepare` reads the same all-0 `sim.clr`.

### Lens effects' glow is too strong on white

- **OpenMTM2:** `src/game/lighting.js` `LENS` (`glowFrom: 0.95`, `glowFull: 1.5`) with `src/render/lens.js` (`GLOW_STRENGTH
  0.42`, `GLOW_RADIUS 0.55`).
- **What happens:** the glow starts at 95% of white, so a white surface lit near full white (Zo0N Kitchen 2's floor
  tiles, white walls) glows and bleeds over what is next to it, hazing the whole picture (a black pot beside a white
  counter turns grey). The user finds it too strong (2026-11-30). Fix: `glowFrom` 1.2, `glowFull` 2.0.
- **OMC:** already changed (the user's call, reported twice): `omc-rules` `lighting::LENS` is 1.2 to 2.0. OpenMTM2 is to
  follow, which brings the two back in step.

## Found in OpenMTM2-Server (the LAN codecs OMC ports natively)

These are in the server project's code that OMC speaks directly instead of through the desktop helper. They are
listed here so they are fixed in the same pass.

- **`dplay/codec.js` `writeSuperPackedPlayer`:** a non-system player without `systemPlayerId` gets 0, where
  `writePackedPlayer` writes the player's own id (`?? p.id`). The provider always sets it.
- **`dplay/codec.js` `frame`/`prefix`:** a body of 1 MiB minus 20 bytes or more wraps the 20-bit size and corrupts
  the stream without an error.
- **`dplay/codec.js` `splitDatagram`:** a bare UDP player message can be misread as prefixed when its idFrom's top
  12 bits form a valid token and idTo's low 16 bits are 2 (rare; ids are XORed with a random key).
- **`dplay/provider.js` PING:** `machineOf(msg.fromId).chatter++` throws when the player is known but its machine is
  not (caught and logged).
- **`cp3udp/node.js`:** DATA and RELIABLE trust the sender id in field B, and DATA is taken from unknown addresses,
  so anyone on the network can inject or spoof messages, which the host relays.
- **`cp3udp/codec.js` `encodeRoster`:** an address of more than 4 parts writes into the next entry or throws
  `RangeError` (cannot happen with real peer addresses).
- **`dplay/provider.js` with OpenMTM2's `src/net/legacy-session.js`, no seating at a joiner's start:** the host
  sends the 0x87 slots and 0x8a over UDP but the 0x14 start over TCP, and Node's async `dgram.send` lets the start
  overtake the slots, so the joiner's start event has no entrants (seen JS against JS). OMC joining a JS host does
  the same; the slots land just after.
- **`dplay/provider.js` `join()`:** a failed second REQUESTPLAYERREPLY leaves `session` set, so the next join says
  "Already in a session"; `host()` does the same when 47624 is taken.
- **`dplay/provider.js` `onAddForwardRequest`:** a session reset while the ADDFORWARDACKs are pending makes the
  reply read `session.name` on null, an unhandled rejection that kills the helper.
- **`dplay/provider.js` `resetSession`:** its 200 ms timer ends every outgoing connection, including ones a new
  session opened in that time.
- **`dplay/provider.js` `start()`:** when TCP binds and UDP fails, it never retries and UDP sends are dropped silently.
- **`cp3udp/node.js`:** the host relaying a payload over 1200 bytes throws inside the datagram handler, so one
  datagram can crash the host. OMC's port drops that relay instead of crashing (the one place it differs).
