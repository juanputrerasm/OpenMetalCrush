#!/bin/sh
# Online rooms against a real room server: starts OpenMTM2 Server's openmtm2d on a free local port (hidden, in the
# background), runs crates/omc-net/tests/rooms_live.rs against it (two OMC clients, a relay room, and cross-play with
# OpenMTM2's own room client under Node: tools/net/rooms-crossplay.mjs), then stops the server.
#
#   tools/net/rooms-live.sh            OPENMTM2_SERVER_DIR, OPENMTM2_DIR: the checkouts (default next to this one)
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd)
server_dir=${OPENMTM2_SERVER_DIR:-$here/../OpenMTM2-Server}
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
cd "$here"
OMC_ROOM_URL="ws://127.0.0.1:$port/play" OMC_CROSSPLAY_SCRIPT="$here/tools/net/rooms-crossplay.mjs" \
  cargo test -p omc-net --test rooms_live -- --test-threads=1 --nocapture "$@"
