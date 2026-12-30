#!/usr/bin/env python3
"""macOS, unlocked session: python3 -B packaged_tray.py /path/to/local/ad-hoc/Chausar.app

The shell, UI, CLI and engine are all the packaged versions. As in packaged_quit,
only an isolated APFS clone runs. No global input, screen or Accessibility access.
"""
import json
import os
from pathlib import Path
import pwd
import secrets
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from packaged_quit import PROFILE, PROBE, check, prepare, wait_for


def exercise(source, root):
    identifier = "test.t" + secrets.token_hex(5) + "top"
    socket = Path("/tmp") / (identifier.replace(".", "_") + "_si.sock")
    check(not os.path.lexists(socket), "test socket already exists")
    # Reuse the Quit proof's identity rewrite, signing and isolation checks.
    # Only load the tray driver. No product source is linked into the package.
    desktop, cli, _ = prepare(source, root, identifier, False)
    # The nested CLI has its own hardened signature. Sign only the clone
    # so the engine can load the same no-access guards as the shell.
    for binary in (cli, root / "Proof.app"):
        subprocess.run(["/usr/bin/codesign", "-fs", "-", "--timestamp=none", binary], check=True)
        subprocess.run(["/usr/bin/codesign", "--verify", binary], check=True)
    driver = root / "tray.dylib"
    subprocess.run(["/usr/bin/clang", "-dynamiclib", "-fobjc-arc", "-fno-modules", "-Wall", "-Wextra",
                    "-Werror", "-framework", "AppKit", "-framework", "Carbon", "-framework", "WebKit",
                    "-framework", "ApplicationServices", Path(__file__).with_suffix(".m"), "-o", driver],
                   check=True)
    (root / "observe.js").write_bytes(Path(__file__).with_suffix(".js").read_bytes())
    home = root / "engine"
    home.mkdir()
    probe = root / "probe"
    probe.write_text(PROBE)
    probe.chmod(0o700)
    env = dict(PATH="/usr/bin:/bin", HOME=str(root), CFFIXED_USER_HOME=str(root), TMPDIR=str(root),
               CHAUSAR_HOME=str(home), CODEX_HOME=str(root / "codex"), CHAUSAR_KEY="file",
               CHAUSAR_ADDR="127.0.0.1:0", CHAUSAR_BIN=str(probe), TEST_CLI=str(cli), TRAY_ID=identifier)
    owner = Path(pwd.getpwuid(os.getuid()).pw_dir).resolve()
    profile = PROFILE + '(deny process-exec (literal "/usr/sbin/screencapture"))\n'
    sandbox = ["/usr/bin/sandbox-exec", "-D", f"OWNER={owner}", "-p", profile]
    guarded = [*sandbox, "/usr/bin/env", f"DYLD_INSERT_LIBRARIES={driver}"]
    options = dict(cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    record = home / "engine.json"
    server = subprocess.Popen([*guarded, cli, "serve", "--addr", env["CHAUSAR_ADDR"]], **options)
    shell = None

    def same_engine():
        check(server.poll() is None and record.read_bytes() == launch, "engine changed")
        check(not (home / "unexpected-command").exists(), "unexpected engine start or stop")

    def call(op, args, workspace=None):
        same_engine()
        command = [*sandbox, cli, "call", op, json.dumps(args)]
        if workspace:
            command.extend(["--workspace", workspace])
        return json.loads(subprocess.check_output(command, env=env, cwd=root, timeout=10))

    def expect(name):
        wait_for(name, (root / name).exists, shell)
        same_engine()
        print(f"{identifier} {name}", flush=True)

    try:
        wait_for("engine", record.is_file, server)
        launch = record.read_bytes()
        info = json.loads(launch)
        check(info["pid"] == server.pid and info["home"] == str(home) and
              info["addr"].startswith("127.0.0.1:") and (root / "guarded").exists(), "unexpected server")
        print(f"Packaged engine {info['version']} pid {server.pid}", flush=True)
        primary = call("workspaces.list", {})[0]["id"]
        env["PRIMARY_WS"] = primary
        shell = subprocess.Popen([*guarded, desktop], **options)
        expect("opened")
        check(socket.is_socket(), "missing isolated single-instance socket")
        target = call("workspaces.create", {"name": "Fictional orchard", "kind": "business"})["id"]
        check(target != primary, "need a distinct workspace")
        (root / "workspace").write_text(target)
        flow = call("workflows.save", {"title": "Local timer", "definition": {
            "nodes": [{"id": "start", "kind": "trigger", "config": {"on": "manual"}},
                      {"id": "pause", "kind": "wait", "config": {"for": "5s"}},
                      {"id": "finish", "kind": "end", "config": {"result": "Ready"}}],
            "edges": [{"from": "start", "to": "pause"}, {"from": "pause", "to": "finish"}]
        }}, primary)["id"]
        call("workflows.publish", {"id": flow}, primary)
        run = call("workflows.run", {"id": flow, "input": {}}, primary)["id"]

        def state():
            view = call("workflows.run_get", {"id": run}, primary)
            check(view["id"] == run and view["workflow_id"] == flow, "wrong workflow")
            return view

        wait_for("timer waiting", lambda: state()["state"] == "waiting", server)
        (root / "close").touch()
        expect("hidden")
        check(state()["state"] == "waiting", "timer finished before close")
        wait_for("timer completed", lambda: state()["state"] == "done", server)
        check(state()["output"] == "Ready", "wrong timer output")
        print(f"Workflow {run} completed while hidden", flush=True)
        (root / "open").touch()
        expect("reopened")

        # Owner pause only, with no agent, app, window or grants. The desktop
        # must discover it via its normal polling, then recheck on each click.
        result = call("computer.hand_over", {"reason": "Check fictional orchard."}, target)
        check(result["state"] == "person", "expected owner handover")
        expect("session-routed")
        expect("row-held")
        check(call("computer.release", {}, target)["state"] == "idle", "session still live")
        (root / "released").touch()
        expect("stale-rejected")
        expect("question-ready")
        expect("routes-verified")
        result = call("computer.hand_over", {"reason": "Second fictional handover."}, target)
        check(result["state"] == "person", "second handover did not start")
        expect("stop-held")
        check(call("computer.release", {}, target)["state"] == "idle", "second handover still live")
        result = call("computer.hand_over", {"reason": "Replacement handover."}, target)
        check(result["state"] == "person", "replacement did not start")
        (root / "replaced").touch()
        expect("old-stop-refused")
        check(call("computer.status", {}, target)["state"] == "person", "old row stopped its replacement")
        (root / "stop-current").touch()
        expect("session-stopped")
        check(call("computer.status", {}, target)["state"] == "stopped", "selected session still running")
        check(call("computer.status", {}, primary)["state"] == "idle", "stop also affected the first workspace")
        (root / "quit").touch()
        wait_for("Quit confirmation", (root / "confirmed").exists, shell)
        check(shell.wait(timeout=35) == 0 and server.wait(timeout=5) == 0, "unclean shutdown")
        check(not record.exists() and not (home / "unexpected-command").exists(), "unexpected restart")
        print(f"Tray Quit stopped the test shell and engine {server.pid}")
    finally:
        for child in (shell, server):
            if child and child.poll() is None:
                child.kill()
                child.wait()
        if socket.is_socket():
            socket.unlink(missing_ok=True)


if __name__ == "__main__":
    check(sys.platform == "darwin" and len(sys.argv) == 2, __doc__)
    with tempfile.TemporaryDirectory(dir="/private/tmp", prefix="tray-proof-") as temp:
        exercise(Path(sys.argv[1]).resolve(strict=True), Path(temp))
