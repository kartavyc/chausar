#!/usr/bin/env python3
"""On an unlocked Mac: python3 -B packaged_notice.py /path/to/local/ad-hoc/Chausar.app

Requires Command Line Tools and APFS. Uses the package's shell, WebKit UI and
CLI. Seed a returning desk, private receipt and incoming OS action. The
expected missing provider is what creates an alert for a connection. The
driver refuses global shortcut registration and keeps all windows invisible.
No remote push, notification permissions, delivery, AI provider or global input.
"""
import argparse
from contextlib import ExitStack
import hashlib
import http.client
import json
import os
from pathlib import Path
import pwd
import secrets
import subprocess
import sys
import tempfile
import time

from packaged_quit import PROFILE, PROBE, check, prepare, wait_for


def digest(*values):
    return hashlib.sha256(json.dumps(values, separators=(",", ":")).encode()).hexdigest()


class Engine:
    def __init__(self, stack, root, name, cli, sandbox, env):
        self.home = root / name
        self.home.mkdir()
        self.options = dict(cwd=root, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            env=dict(env, CHAUSAR_HOME=str(self.home), CODEX_HOME=str(self.home / "codex")))
        self.command = [*sandbox, cli]
        self.child = stack.enter_context(subprocess.Popen(
            [*self.command, "serve", "--addr", env["CHAUSAR_ADDR"]], **self.options))
        stack.callback(self.child.kill)
        self.record = self.home / "engine.json"
        wait_for("engine", self.record.is_file, self.child)
        self.launch = self.record.read_bytes()
        info = json.loads(self.launch)
        self.address = info["addr"]
        self.url = info["url"]
        self.version = info["version"]
        check(info["pid"] == self.child.pid and info["home"] == str(self.home) and
              self.address.startswith("127.0.0.1:") and self.url == "http://" + self.address,
              "unexpected engine")

    def verify(self):
        check(self.child.poll() is None and self.record.read_bytes() == self.launch, "engine changed")
        check(not (self.home / "unexpected-command").exists(), "unexpected engine start or stop")

    def call(self, op, args, workspace=None):
        self.verify()
        command = [*self.command, "call", op, json.dumps(args)]
        if workspace:
            command.extend(["--workspace", workspace])
        return json.loads(subprocess.check_output(command, env=self.options["env"],
                                                  cwd=self.home, timeout=10))

    def pair(self):
        code = self.call("devices.pair_start", {"role": "owner", "every": True})["code"]
        conn = http.client.HTTPConnection(self.address, timeout=10)
        try:
            conn.request("POST", "/api/pair", json.dumps({"code": code, "name": "Test desk"}),
                         {"Content-Type": "application/json"})
            response = conn.getresponse()
            check(response.status == 200, "loopback pairing failed")
            return json.load(response)["ok"]["token"]
        finally:
            conn.close()


def exercise(source, root, stack):
    identifier = "test.n" + secrets.token_hex(5) + "top"
    socket = Path("/tmp") / (identifier.replace(".", "_") + "_si.sock")
    check(not os.path.lexists(socket), "test socket already exists")
    # Share the exact copy, identity rewrite and signing checks. Only the
    # notice driver below is loaded into the copy.
    desktop, cli, _ = prepare(source, root, identifier, False)
    driver = root / "notice.dylib"
    subprocess.run(["/usr/bin/clang", "-dynamiclib", "-fobjc-arc", "-fno-modules", "-Wall",
                    "-Wextra", "-Werror", "-framework", "AppKit", "-framework", "Carbon",
                    "-framework", "WebKit", "-framework", "UserNotifications",
                    Path(__file__).with_suffix(".m"), "-o", driver], check=True)
    probe = root / "probe"
    probe.write_text(PROBE)
    probe.chmod(0o700)
    owner = Path(pwd.getpwuid(os.getuid()).pw_dir).resolve()
    sandbox = ["/usr/bin/sandbox-exec", "-D", f"OWNER={owner}", "-p", PROFILE]
    env = dict(PATH="/usr/bin:/bin", HOME=str(root), CFFIXED_USER_HOME=str(root), TMPDIR=str(root),
               CHAUSAR_KEY="file", CHAUSAR_ADDR="127.0.0.1:0", CHAUSAR_BIN=str(probe),
               TEST_CLI=str(cli), NOTICE_ID=identifier)
    local, remote, other = [Engine(stack, root, name, cli, sandbox, env)
                            for name in ("local", "joined", "different")]
    print(identifier, local.version, local.address, "->", remote.address, flush=True)
    token = remote.pair()
    initial = remote.call("workspaces.list", {})[0]["id"]
    # Keep the fictional studio in daytime without editing notification preferences.
    zone = "UTC" if 8 <= time.gmtime().tm_hour < 20 else "Etc/GMT-12"
    space = remote.call("workspaces.create", {"name": "Test studio", "kind": "business", "timezone": zone})
    ws = space["id"]
    chat = remote.call("conversations.create", {"title": "Sample project"}, ws)["id"]
    message = "Studio sample " + secrets.token_hex(6)
    # A fresh engine with no provider waits for a connection, a real agent_help notice.
    remote.call("messages.send", {"conversation_id": chat, "text": message}, ws)

    def updates():
        snapshot = remote.call("notices.list", {}, ws)
        check(not snapshot["quiet"] and snapshot["workspace_id"] == ws, "wrong or quiet workspace")
        return [n for n in snapshot["list"] if n["kind"] == "agent_help" and n["path"] == "/chat/" + chat]

    wait_for("connection notice", updates, remote.child)
    [line] = updates()
    # Mirror the opaque fingerprints in notify/receipts.rs and joined-notice-access.ts.
    # Neither a URL nor a route is present in the persisted click.
    origin = digest("notice-login", remote.url, token)
    workspace = digest("notice-workspace", ws, space["created_at"])
    scope = digest("joined-notice-scope", remote.url, ["paired-owner", origin], ws, space["created_at"])
    identity = (line["kind"], line["key"], line["at"], line["things"], line["path"])
    joined = dict(source="joined", origin=origin, workspace=workspace, scope=scope,
                  id=digest("joined-notice", *identity))
    direct = dict(source="local", workspace=workspace, briefing=False, id=digest("notice", *identity))
    index = root / "Library/Application Support" / identifier / "notice-receipts-v1.json"
    index.parent.mkdir(parents=True)

    def issue(host=local, target=joined):
        credential = (host.home / "owner.token").read_text().strip()
        owner = digest("notice-owner", list(os.fsencode(host.home)), credential)
        key = secrets.token_hex(16)
        record = dict(key=key, owner=owner, target=target, issued=time.time_ns() // 1_000_000)
        index.touch(mode=0o600)
        index.write_text(json.dumps([record]))
        return key

    def launch(mode, key, host=local, login=token):
        config = dict(mode=mode, local=host.url, initial=initial, workspace=ws, chat=chat, message=message,
                      revision=line["things"][0],
                      remote=dict(id=remote.address, url=remote.url, token=login, name="Studio"))
        observer = Path(__file__).with_suffix(".js").read_text()
        script = root / "observe.js"
        script.touch(mode=0o600, exist_ok=False)
        script.write_text(f"(() => {{\n{observer}\nobserveNotice({json.dumps(config)});\n}})()")
        offered, accept = root / "offered", root / "accept"
        passed = root / "passed"
        for path in (offered, accept, passed):
            path.unlink(missing_ok=True)
        command = [*sandbox, "/usr/bin/env", f"DYLD_INSERT_LIBRARIES={driver}", desktop]
        options = dict(host.options, env=dict(host.options["env"], NOTICE_KEY=key))
        host.verify()
        remote.verify()
        with subprocess.Popen(command, **options) as shell:
            try:
                if mode in ("joined", "stale"):
                    wait_for("Switch server", offered.exists, shell)
                    check(socket.is_socket(), "missing isolated app socket")
                    check(json.loads(index.read_bytes()) == [], "receipt retained before server switch")
                    if mode == "stale":
                        remote.call("conversations.archive", {"id": chat}, ws)
                        check(not updates(), "archived target still current")
                    accept.touch()
                check(shell.wait(timeout=20) == 0 and passed.is_file(), f"{mode} failed")
                check(json.loads(index.read_bytes()) == [], "receipt was not consumed")
                check(not (index.parent / "notices-v1.json").exists(), "notice preferences changed")
                host.verify()
                remote.verify()
                print(f"{mode} passed in desktop {shell.pid} (host {host.address})", flush=True)
            finally:
                if shell.poll() is None:
                    shell.kill()
                    shell.wait()
                if socket.is_socket():
                    socket.unlink(missing_ok=True)

    print(f"Checking {ws} / {chat} from a different saved workspace {initial}", flush=True)
    key = issue()
    launch("joined", key)
    launch("replay", key)
    launch("wrong-profile", issue(), other)
    launch("wrong-login", issue(), login=remote.pair())
    # Attach the shell directly to the same destination for a no-switch launch.
    launch("local", issue(remote, direct), remote)
    launch("stale", issue())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    args = parser.parse_args()
    check(sys.platform == "darwin", __doc__)
    with tempfile.TemporaryDirectory(dir="/private/tmp", prefix="notice-proof-") as temp, ExitStack() as stack:
        exercise(args.app.resolve(strict=True), Path(temp), stack)
