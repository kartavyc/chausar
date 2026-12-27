#!/usr/bin/env python3
"""A CycloneDX 1.5 SBOM for the engine (Rust, from `cargo metadata`, normal dependencies of
chausar-cli for the host or a --target) and the UI (production npm packages). Standard library only.
Usage: scripts/sbom.py [OUT] [--target TRIPLE]"""
import json, os, subprocess, sys, uuid, datetime

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
args = sys.argv[1:]
target = None
if "--target" in args:
    i = args.index("--target"); target = args[i + 1]; del args[i:i + 2]
out = args[0] if args else os.path.join(root, "dist", "sbom.cdx.json")

cmd = ["cargo", "metadata", "--format-version", "1", "--locked"]
cmd += ["--filter-platform", target or subprocess.check_output(["rustc", "-vV"], text=True).split("host: ")[1].split()[0]]
meta = json.loads(subprocess.check_output(cmd, cwd=root))
pkgs = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
start = next(p["id"] for p in meta["packages"] if p["name"] == "chausar-cli")
keep, todo = set(), [start]
while todo:
    i = todo.pop()
    if i in keep: continue
    keep.add(i)
    for d in nodes[i]["deps"]:
        if any(k["kind"] in (None, "build") for k in d["dep_kinds"]):
            todo.append(d["pkg"])

def purl_cargo(p): return f"pkg:cargo/{p['name']}@{p['version']}"
components, deps = [], []
for i in sorted(keep):
    p = pkgs[i]
    if p["source"] is None and p["name"].startswith("chausar"):
        continue
    c = {"type": "library", "bom-ref": purl_cargo(p), "name": p["name"], "version": p["version"], "purl": purl_cargo(p)}
    if p.get("license"): c["licenses"] = [{"expression": p["license"]}]
    components.append(c)

ui = os.path.join(root, "ui")
lock = os.path.join(ui, "package-lock.json")
if os.path.exists(lock):
    data = json.load(open(lock))
    for path, info in data.get("packages", {}).items():
        if not path or info.get("dev") or info.get("devOptional"): continue
        name = info.get("name") or path.split("node_modules/")[-1]
        purl = f"pkg:npm/{name.replace('@', '%40')}@{info.get('version')}"
        c = {"type": "library", "bom-ref": purl, "name": name, "version": info.get("version", ""), "purl": purl}
        if info.get("license"): c["licenses"] = [{"expression": info["license"]}] if isinstance(info["license"], str) else []
        components.append(c)

version = pkgs[start]["version"]
bom = {
    "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
    "serialNumber": f"urn:uuid:{uuid.uuid4()}",
    "metadata": {
        "timestamp": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "component": {"type": "application", "bom-ref": f"pkg:generic/chausar@{version}", "name": "chausar", "version": version,
                       "licenses": [{"license": {"id": "AGPL-3.0-only"}}]},
        "tools": {"components": [{"type": "application", "name": "scripts/sbom.py"}]},
    },
    "components": components,
}
os.makedirs(os.path.dirname(out), exist_ok=True)
json.dump(bom, open(out, "w"), indent=1)
print(f"{out}: {len(components)} components")
