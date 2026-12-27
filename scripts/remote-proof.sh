#!/bin/sh
# Proof, on one machine, that a second engine keeps working on its own and that clients lose
# nothing across network cuts and engine crashes:
#   1. two engines (A, B) on two homes and ports; A adds B as a server with a pairing code
#   2. through A, work is assigned to B (60 numbered steps, one every 250 ms)
#   3. A is stopped (the "first engine and UI closed"); B carries on
#   4. a viewer device follows B's events through a proxy that cuts every connection every ~1.5 s
#   5. B is killed with SIGKILL mid-way and started again; the work resumes from where it was
#   6. the follower must print every step exactly once, in order, and B must report all done
set -eu
umask 077
export CHAUSAR_KEY=file
cd "$(dirname "$0")/.."
B=${CHAUSAR_BIN:-$PWD/target-infra/debug/chausar}
ROOT=$(mktemp -d); A_HOME=$ROOT/a; B_HOME=$ROOT/b
PA=${PA:-48801}; PB=${PB:-48802}; PX=${PX:-48803}; STEPS=${STEPS:-60}
say() { printf '\n== %s\n' "$*"; }
cleanup() {
  for pid in "${PROXY:-}" "${FOLLOW:-}"; do
    if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; fi
  done
  "$B" --home "$A_HOME" stop >/dev/null 2>&1 || true
  "$B" --home "$B_HOME" stop >/dev/null 2>&1 || true
}
trap cleanup EXIT
json() { python3 -c "import sys,json; d=json.load(sys.stdin); print(eval('d'+sys.argv[1]))" "$1"; }

say "start two engines"
"$B" --home "$A_HOME" start --addr 127.0.0.1:$PA
"$B" --home "$B_HOME" start --addr 127.0.0.1:$PB

say "A adds B with a one-time code made on B"
CODE=$("$B" --home "$B_HOME" pair --role owner --name "Engine A" | sed -n 's/^Code: //p')
"$B" --home "$A_HOME" call --url http://127.0.0.1:$PA servers.add "{\"name\":\"B\",\"url\":\"http://127.0.0.1:$PB\",\"code\":\"$CODE\"}" > "$ROOT/server.json"
SID=$(json "['id']" < "$ROOT/server.json")
"$B" --home "$A_HOME" call --url http://127.0.0.1:$PA servers.health "{\"id\":\"$SID\"}" | head -5

say "a viewer for one workspace on B"
# A viewer receives workspace events, never the engine's private diagnostics.
WS=$("$B" --home "$B_HOME" call --url http://127.0.0.1:$PB workspaces.list '{}' | json "[0]['id']")
VCODE=$("$B" --home "$B_HOME" call --url http://127.0.0.1:$PB devices.pair_start "{\"role\":\"viewer\",\"name\":\"Phone\",\"workspaces\":[\"$WS\"]}" | json "['code']")
mkdir "$ROOT/viewer"
curl -fsS -X POST -H 'content-type: application/json' -d "{\"code\":\"$VCODE\"}" http://127.0.0.1:$PB/api/pair | json "['ok']['token']" > "$ROOT/viewer/owner.token"

say "flaky proxy :$PX -> B :$PB"
python3 scripts/flaky-proxy.py $PX $PB 1.5 > "$ROOT/proxy.log" 2>&1 & PROXY=$!
sleep 0.5

say "assign $STEPS steps of work to B, through A"
"$B" --home "$A_HOME" call --url http://127.0.0.1:$PA servers.call "{\"id\":\"$SID\",\"workspace\":\"$WS\",\"op\":\"diagnostics.soak\",\"input\":{\"steps\":$STEPS,\"every_ms\":250,\"label\":\"proof\"}}" > "$ROOT/job.json"
JOB=$(json "['job_id']" < "$ROOT/job.json"); echo "job $JOB"

"$B" --home "$ROOT/viewer" events --url http://127.0.0.1:$PX --from 0 --topic soak --count $STEPS > "$ROOT/events.jsonl" 2> "$ROOT/follow.err" & FOLLOW=$!

say "stop engine A (the first engine and its UI are gone)"
"$B" --home "$A_HOME" stop

sleep 4
say "kill B hard mid-way, then start it again"
BPID=$(python3 -c "import json;print(json.load(open('$B_HOME/engine.json'))['pid'])")
kill -9 "$BPID"; sleep 1
"$B" --home "$B_HOME" start --addr 127.0.0.1:$PB

say "wait for the follower"
i=0; while kill -0 $FOLLOW 2>/dev/null && [ $i -lt 120 ]; do sleep 1; i=$((i+1)); done
kill -0 $FOLLOW 2>/dev/null && { echo "follower did not finish"; exit 1; }

wait "$FOLLOW"
FOLLOW=
say "check"
STATE=$(curl -fsS -X POST -H "authorization: Bearer $(cat $B_HOME/owner.token)" -H 'content-type: application/json' \
  -d "{\"job_id\":\"$JOB\"}" http://127.0.0.1:$PB/api/op/diagnostics.soak_state)
echo "B reports: $STATE"
python3 - "$ROOT/events.jsonl" "$STEPS" "$STATE" <<'PY'
import json, sys
lines = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
steps = int(sys.argv[2]); state = json.loads(sys.argv[3])["ok"]
ns = [e["data"]["n"] for e in lines]
seqs = [e["seq"] for e in lines]
assert ns == list(range(1, steps + 1)), f"steps seen: {ns}"
assert seqs == sorted(set(seqs)), "duplicate or out of order sequence numbers"
assert state["done"] == steps and state["state"] == "done", state
print(f"OK: {steps} steps seen exactly once and in order; B says {state['done']}/{state['steps']} {state['state']}")
PY
echo "connection cuts by the proxy: $(grep -c cut "$ROOT/proxy.log")"
echo "reconnects by the follower: $(grep -c reconnecting "$ROOT/follow.err" || true)"
