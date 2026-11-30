#!/bin/sh
# Cross-play of the extension modes in an online room: starts OpenMTM2 Server's openmtm2d on a free local port (hidden,
# in the background), then for each mode plays one room between a hidden OpenMetalCrush client (`OMC_NET_TEST`) and
# OpenMTM2's own room session, net-race and mode runtime under Node (tools/net/rooms-mode-crossplay.mjs), once with
# each side owning the room. It checks that the mode's states crossed both ways (the owner's `mode`, each machine's
# `modeTruck` in Combat and Deathmatch), then stops the server. No window is shown.
#
#   tools/net/rooms-mode-crossplay.sh [modes...]   default: combat deathmatch tag
#   OPENMTM2_SERVER_DIR, OPENMTM2_DIR: the checkouts (default next to this one); OMC_BIN: the built app
#   (default target/release/openmetalcrush)
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd)
server_dir=${OPENMTM2_SERVER_DIR:-$here/../OpenMTM2-Server}
bin=${OMC_BIN:-$here/target/release/openmetalcrush}
modes=${*:-combat deathmatch tag}
state=$(mktemp -d)
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')
node "$server_dir/bin/openmtm2d.mjs" --host 127.0.0.1 --port "$port" --state-dir "$state" --log-format text --log-level warn >"$state/server.log" 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true; wait $pid 2>/dev/null || true; rm -rf "$state"' EXIT INT TERM
i=0
until curl -sf "http://127.0.0.1:$port/healthz" >/dev/null 2>&1; do
  i=$((i + 1))
  if [ $i -gt 100 ]; then echo "openmtm2d did not start:"; cat "$state/server.log"; exit 1; fi
  sleep 0.1
done
url="ws://127.0.0.1:$port/play"
fail=0
for mode in $modes; do
  for owner in omc node; do
    if [ $owner = omc ]; then omc_part=host; node_part=join; else omc_part=join; node_part=host; fi
    if [ $owner = node ]; then
      node "$here/tools/net/rooms-mode-crossplay.mjs" "$url" $node_part "$mode" 12 >"$state/node.log" 2>&1 &
      npid=$!
      sleep 1
    fi
    OMC_NET_TEST=$omc_part OMC_NET_SERVER=$url OMC_NET_MODE=$mode OMC_NET_SECONDS=14 OMC_NET_REPORT="$state/omc.json" \
      "$bin" --hidden --autopilot >"$state/omc.log" 2>&1 &
    opid=$!
    if [ $owner = omc ]; then
      sleep 2
      node "$here/tools/net/rooms-mode-crossplay.mjs" "$url" $node_part "$mode" 12 >"$state/node.log" 2>&1 &
      npid=$!
    fi
    wait $npid || true
    wait $opid || true
    if python3 - "$mode" "$owner" "$state/omc.json" "$state/node.log" <<'PY'
import json, sys
mode, owner, omc_path, node_path = sys.argv[1:]
omc = json.load(open(omc_path))
node = [json.loads(l) for l in open(node_path) if l.startswith("{")]
done = next((l for l in node if l.get("done")), None)
judged = mode in ("combat", "deathmatch")
problems = []
if not done: problems.append("the OpenMTM2 side did not finish: " + json.dumps(node[-3:]))
else:
    heard = done["heard"]
    if heard["state"] == 0: problems.append("OpenMTM2 heard no truck state")
    if owner == "omc" and heard["mode"] == 0: problems.append("OpenMTM2 heard none of the owner's mode states")
    if judged and heard["modeTruck"] == 0: problems.append("OpenMTM2 heard none of OMC's own trucks' states")
if not omc.get("ok"): problems.append("OMC did not race or heard no trucks")
if owner == "node" and not omc.get("modeStates"): problems.append("OMC took none of the owner's mode states")
if judged and not omc.get("ownStates"): problems.append("OMC took none of OpenMTM2's own trucks' states")
if judged and owner == "node" and omc.get("lastOwn") and not any(t and t.get("l", [0, 0, 0])[2] for t in omc["lastOwn"].get("trucks", [])):
    problems.append("OpenMTM2's lost wheel did not reach OMC")
print(f"{mode} ({owner} owns): " + ("ok" if not problems else "; ".join(problems)))
if done: print("  OpenMTM2 heard", done["heard"], "| OMC modeStates", omc.get("modeStates"), "ownStates", omc.get("ownStates"), "events", omc.get("eventsHeard"))
sys.exit(1 if problems else 0)
PY
    then :; else fail=1; echo "--- node log"; tail -5 "$state/node.log"; echo "--- omc log"; tail -5 "$state/omc.log"; fi
  done
done
exit $fail
