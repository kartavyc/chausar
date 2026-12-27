#!/usr/bin/env python3
"""Engine performance on this machine: cold start, idle CPU and memory, op latency and queue
throughput. Each run uses a fresh temporary home and its own port, and stops what it starts.
Usage: scripts/perf.py [--bin PATH] [--port 48850] [--out docs/verification/performance.md]"""
import argparse, http.client, json, os, platform, shutil, statistics, subprocess, sys, tempfile, time

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ap = argparse.ArgumentParser()
ap.add_argument("--bin", default=os.path.join(root, "target-infra/release/chausar"))
ap.add_argument("--port", type=int, default=48850)
ap.add_argument("--out", default=os.path.join(root, "docs/verification/performance.md"))
ap.add_argument("--runs", type=int, default=5)
a = ap.parse_args()
env = dict(os.environ, CHAUSAR_KEY="file", CHAUSAR_HEADLESS="1")

def sh(*args, home):
    return subprocess.run([a.bin, "--home", home, *args], env=env, capture_output=True, text=True)

def health(port):
    try:
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=1); c.request("GET", "/health")
        return c.getresponse().status == 200
    except OSError:
        return False

def engine_pid(home):
    return json.load(open(os.path.join(home, "engine.json")))["pid"]

def proc(pid):
    out = subprocess.check_output(["ps", "-o", "rss=,time=", "-p", str(pid)], text=True).split()
    t = out[1]; parts = [float(x) for x in t.replace("-", ":").split(":")]
    secs = sum(v * 60 ** i for i, v in enumerate(reversed(parts)))
    return int(out[0]) * 1024, secs

class Op:
    def __init__(self, port, token):
        self.c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        self.h = {"authorization": f"Bearer {token}", "content-type": "application/json"}
    def __call__(self, name, body=None):
        self.c.request("POST", f"/api/op/{name}", json.dumps(body or {}), self.h)
        r = self.c.getresponse(); data = json.loads(r.read())
        if "ok" not in data: raise RuntimeError(f"{name}: {data}")
        return data["ok"]

def pct(xs, p):
    xs = sorted(xs); return xs[min(len(xs) - 1, int(round(p / 100 * (len(xs) - 1))))]

results = {}
# 1. Cold start: process launch to /health answering, fresh home each time (includes creating
#    the database and running every module's migrations).
starts = []
for i in range(a.runs):
    home = tempfile.mkdtemp(prefix="chausar-perf-")
    port = a.port + 1 + i
    t0 = time.perf_counter()
    p = subprocess.Popen([a.bin, "--home", home, "serve", "--addr", f"127.0.0.1:{port}"], env=env,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    while not health(port):
        if p.poll() is not None: sys.exit(f"engine exited: {p.returncode}")
        time.sleep(0.005)
    starts.append((time.perf_counter() - t0) * 1000)
    # warm start: same home again
    p.terminate(); p.wait()
    t0 = time.perf_counter()
    p = subprocess.Popen([a.bin, "--home", home, "serve", "--addr", f"127.0.0.1:{port}"], env=env,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    while not health(port): time.sleep(0.005)
    results.setdefault("warm", []).append((time.perf_counter() - t0) * 1000)
    p.terminate(); p.wait(); shutil.rmtree(home, ignore_errors=True)
results["cold"] = starts

# 2-4 on one engine.
home = tempfile.mkdtemp(prefix="chausar-perf-")
port = a.port
r = sh("start", "--addr", f"127.0.0.1:{port}", home=home)
if r.returncode: sys.exit(r.stderr)
try:
    pid = engine_pid(home)
    token = open(os.path.join(home, "owner.token")).read().strip()
    op = Op(port, token)
    time.sleep(5)
    rss0, cpu0 = proc(pid); t0 = time.time()
    time.sleep(30)
    rss1, cpu1 = proc(pid); idle_cpu = (cpu1 - cpu0) / (time.time() - t0) * 100
    results["idle"] = {"rss_mb": rss1 / 1e6, "cpu_pct": idle_cpu}

    for name, body in [("system.health", {}), ("devices.list", {}), ("workspaces.list", {})]:
        try: op(name, body)
        except Exception: continue
        lat = []
        for _ in range(1000):
            t = time.perf_counter(); op(name, body); lat.append((time.perf_counter() - t) * 1000)
        results[f"op {name}"] = lat

    # Writes: each create is a transaction with an event.
    lat = []
    try:
        for i in range(300):
            t = time.perf_counter(); op("workspaces.create", {"name": f"Perf {i}", "kind": "business"}); lat.append((time.perf_counter() - t) * 1000)
        results["op workspaces.create (write)"] = lat
    except Exception as e:
        results["write_error"] = str(e)

    # Queue throughput: durable job steps, each a claimed job run that commits progress and an event.
    steps = 2000
    job = op("diagnostics.soak", {"steps": steps, "every_ms": 0, "label": "perf"})
    t = time.perf_counter()
    while True:
        s = op("diagnostics.soak_state", {"job_id": job["job_id"]})
        if s["state"] == "done": break
        if time.perf_counter() - t > 300: break
        time.sleep(0.05)
    dt = time.perf_counter() - t
    results["queue"] = {"steps": s["done"], "secs": dt, "per_sec": s["done"] / dt}
    rss2, _ = proc(pid); results["after_rss_mb"] = rss2 / 1e6
finally:
    sh("stop", home=home); shutil.rmtree(home, ignore_errors=True)

def row(name, xs):
    return f"| {name} | {statistics.median(xs):.2f} | {pct(xs, 95):.2f} | {pct(xs, 99):.2f} | {max(xs):.2f} | {len(xs)} |"

cpu = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True, text=True).stdout.strip() or platform.processor()
size = os.path.getsize(a.bin) / 1e6
lines = [
    "# Performance", "",
    f"Measured by `scripts/perf.py` on {time.strftime('%Y-%m-%d')}: {cpu}, {platform.system()} {platform.release()}, "
    f"release build ({size:.1f} MB binary). Each run uses a new temporary home; numbers are wall-clock from a local client over loopback HTTP.", "",
    "## Start", "",
    "| | median ms | p95 | p99 | max | runs |", "|---|---|---|---|---|---|",
    row("cold start, new home (create database, all migrations) to /health", results["cold"]),
    row("warm start, existing home to /health", results["warm"]), "",
    "## Idle", "",
    f"- Memory after start, idle: {results['idle']['rss_mb']:.1f} MB resident",
    f"- CPU while idle over 30 s: {max(results['idle']['cpu_pct'], 0):.2f} % of one core (ps resolution 10 ms, so under 0.04 % reads as 0)",
    f"- Memory after the latency and queue runs: {results['after_rss_mb']:.1f} MB resident", "",
    "## Operation latency", "",
    "One client, keep-alive, sequential calls through `/api/op` (authentication, the Gate, the op and its transaction).", "",
    "| op | median ms | p95 | p99 | max | calls |", "|---|---|---|---|---|---|",
]
lines += [row(k[3:], v) for k, v in results.items() if k.startswith("op ")]
if "write_error" in results: lines.append(f"\nWrite op not measured: {results['write_error']}")
q = results["queue"]
lines += ["", "## Queue throughput", "",
          f"`diagnostics.soak` with {q['steps']} steps and no pause: every step is a durable job run (claim, step, event, commit, reschedule). "
          f"{q['steps']} steps in {q['secs']:.1f} s, **{q['per_sec']:.0f} steps per second**.", "",
          "Re-run with `just perf`."]
os.makedirs(os.path.dirname(a.out), exist_ok=True)
open(a.out, "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
