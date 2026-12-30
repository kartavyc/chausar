#!/usr/bin/env python3
"""On macOS: python3 packaged_quit.py [--native-source] /path/to/local/ad-hoc/Chausar.app

Use the packaged shell and CLI, with a test driver only in a disposable clone.
Requires Command Line Tools, APFS and a Mac desktop session. No Cargo build.
For an older package only, --native-source compiles the new AppKit delegate
into the test driver and connects it to the package's existing Quit menu.
Omit the flag to test the package's own installed delegate.
"""
import argparse
import fcntl
import json
import os
from pathlib import Path
import plistlib
import pwd
import secrets
import subprocess
import sys
import tempfile
import time


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


def wait_for(what, ready, child):
    deadline = time.monotonic() + 30
    while not ready():
        check(child.poll() is None, f"child exited before {what}")
        check(time.monotonic() < deadline, f"timeout waiting for {what}")
        time.sleep(0.05)


def prepare(source, root, identifier, native_source):
    signature = subprocess.run(["/usr/bin/codesign", "-dv", source], stderr=subprocess.PIPE, check=True)
    check(b"Signature=adhoc" in signature.stderr, "expected a local ad-hoc test package")
    app = root / "copy"
    subprocess.run(["/bin/cp", "-cR", source, app], check=True)
    check(not any(p.is_symlink() for p in app.rglob("*")), "unexpected symlink in test copy")
    contents = app / "Contents"
    plist = contents / "Info.plist"
    info = plistlib.loads(plist.read_bytes())
    original = "dev.chausar.desktop"
    check(info["CFBundleIdentifier"] == original and info["CFBundleExecutable"] == "chausar-desktop",
          "unexpected package")
    info.pop("CFBundleURLTypes", None)
    info.update(CFBundleIdentifier=identifier, CFBundleName="Quit proof",
                CFBundleDisplayName="Quit proof", LSUIElement=True)
    plist.write_bytes(plistlib.dumps(info))

    # Tauri uses its compiled identifier for the single-instance socket and
    # settings. A plist-only rename could wake up a real running desktop.
    desktop = contents / "MacOS/chausar-desktop"
    binary = desktop.read_bytes()
    key = original.encode()
    check(len(identifier) == len(key) and key + b"default-src" in binary,
          "cannot identify the embedded Tauri configuration")
    desktop.write_bytes(binary.replace(key, identifier.encode()))
    app = app.rename(root / "Proof.app")
    desktop = app / "Contents/MacOS/chausar-desktop"
    subprocess.run(["/usr/bin/codesign", "-fs", "-", "--timestamp=none", app], check=True)
    subprocess.run(["/usr/bin/codesign", "--verify", app], check=True)
    check(key not in desktop.read_bytes(), "original identifier still present")

    driver = root / "driver.dylib"
    flags = ["-DTEST_NATIVE_SOURCE"] if native_source else []
    subprocess.run(["/usr/bin/clang", *flags, "-dynamiclib", "-fobjc-arc", "-fno-modules", "-Wall", "-Wextra", "-Werror",
                    "-framework", "AppKit", "-framework", "Carbon", Path(__file__).with_suffix(".m"),
                    "-o", driver], check=True)
    return desktop, desktop.with_name("chausar"), driver


# Only the test harness owns the server child. Detect even a failed second
# start, and never let the desktop invoke the general CLI stop fallback.
PROBE = """#!/bin/sh
if [ "$1" = --version ] || { [ "$1" = --home ] && [ "$2" = "$CHAUSAR_HOME" ] && [ "$3" = status ]; }; then
    exec "$TEST_CLI" "$@"
fi
touch "$CHAUSAR_HOME/unexpected-command"
exit 1
"""

PROFILE = """(version 1)
(allow default)
(deny file-read* file-write* (subpath (param "OWNER")))
(deny process-exec (literal "/usr/bin/open"))
(deny network-outbound (remote ip "*:*"))
(allow network-outbound (remote ip "localhost:*"))
"""


def exercise(source, root, native_source):
    # The optimized shell also inlines the last three bytes of the ID.
    identifier = "test.q" + secrets.token_hex(5) + "top"
    socket = Path("/tmp") / (identifier.replace(".", "_") + "_si.sock")
    check(not os.path.lexists(socket), "test socket already exists")
    desktop, cli, driver = prepare(source, root, identifier, native_source)
    home = root / "engine"
    home.mkdir()
    probe = root / "probe"
    probe.write_text(PROBE)
    probe.chmod(0o700)
    env = dict(PATH="/usr/bin:/bin", HOME=str(root), CFFIXED_USER_HOME=str(root), TMPDIR=str(root),
               CHAUSAR_HOME=str(home), CODEX_HOME=str(root / "codex"), CHAUSAR_KEY="file",
               CHAUSAR_ADDR="127.0.0.1:0", CHAUSAR_BIN=str(probe), TEST_CLI=str(cli), QUIT_ID=identifier)
    owner = Path(pwd.getpwuid(os.getuid()).pw_dir).resolve()
    sandbox = ["/usr/bin/sandbox-exec", "-D", f"OWNER={owner}", "-p", PROFILE]
    options = dict(cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    record = home / "engine.json"
    server = subprocess.Popen([*sandbox, cli, "serve", "--addr", env["CHAUSAR_ADDR"]], **options)
    shell = None

    def same_engine():
        check(server.poll() is None and record.read_bytes() == launch, "engine changed")
        check(not (home / "unexpected-command").exists(), "unexpected engine start or stop")

    def open_app():
        nonlocal shell
        shell = subprocess.Popen([*sandbox, "/usr/bin/env", f"DYLD_INSERT_LIBRARIES={driver}", desktop],
                                 **options)
        marker("opened")
        check(socket.is_socket(), "missing isolated single-instance socket")
        same_engine()

    def marker(name):
        path = root / name
        wait_for(name, path.exists, shell)
        path.unlink()

    def choose(button):
        (root / button).touch()
        marker(button + ".chosen")

    def call(op, args, workspace=None):
        same_engine()
        command = [*sandbox, cli, "call", op, json.dumps(args)]
        if workspace:
            command.extend(["--workspace", workspace])
        return json.loads(subprocess.check_output(command, env=env, cwd=root, timeout=10))

    def close_during(run):
        (root / "close").touch()
        marker("hidden")
        state(run, "waiting")

    def state(run, expected):
        def ready():
            view = call("workflows.run_get", {"id": run}, ws)
            check(view["id"] == run and view["workflow_id"] == flow, "different workflow run")
            if view["state"] == "done":
                check(expected == "done" and view["output"] == "Ready", "unexpected timer result")
            return view["state"] == expected
        wait_for(expected, ready, server)

    def start():
        run = call("workflows.run", {"id": flow, "input": {}}, ws)["id"]
        state(run, "waiting")
        return run

    try:
        wait_for("engine", record.is_file, server)
        launch = record.read_bytes()
        info = json.loads(launch)
        check(info["pid"] == server.pid and info["home"] == str(home) and
              info["addr"].startswith("127.0.0.1:"), "unexpected server")
        open_app()
        ws = call("workspaces.list", {})[0]["id"]
        flow = call("workflows.save", {"title": "Local timer", "definition": {
            "nodes": [{"id": "start", "kind": "trigger", "config": {"on": "manual"}},
                      {"id": "pause", "kind": "wait", "config": {"for": "5s"}},
                      {"id": "finish", "kind": "end", "config": {"result": "Ready"}}],
            "edges": [{"from": "start", "to": "pause"}, {"from": "pause", "to": "finish"}]
        }}, ws)["id"]
        call("workflows.publish", {"id": flow}, ws)
        run = start()
        close_during(run)
        state(run, "done")
        (root / "reopen").touch()
        marker("reopened")
        same_engine()
        print(f"{identifier} engine {server.pid}: {run} completed hidden, same window reopened", flush=True)

        run = start()
        close_during(run)
        choose("Cancel")
        state(run, "waiting")
        choose("Keep work running")
        check(shell.wait(timeout=10) == 0, "Keep did not exit normally")
        state(run, "waiting")
        state(run, "done")
        open_app()
        state(run, "done")
        print(f"{run} survived close, Cancel and Keep, new shell attached to engine {server.pid}", flush=True)

        choose("Stop server")
        check(shell.wait(timeout=35) == 0 and server.wait(timeout=5) == 0, "unclean shutdown")
        check(not record.exists() and not (home / "unexpected-command").exists(), "unexpected restart")
        with (home / "engine.lock").open("r+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        print("Stop server exited cleanly and released the engine lock")
    finally:
        for child in (shell, server):
            if child and child.poll() is None:
                child.kill()
                child.wait()
        if socket.is_socket():
            socket.unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native-source", action="store_true")
    parser.add_argument("app", type=Path)
    args = parser.parse_args()
    check(sys.platform == "darwin", __doc__)
    if args.native_source:
        print("Testing the source AppKit quit callback with the packaged menu", flush=True)
    with tempfile.TemporaryDirectory(dir="/private/tmp", prefix="quit-proof-") as temp:
        exercise(args.app.resolve(strict=True), Path(temp), args.native_source)
