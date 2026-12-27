"""Process-level tests with only stand-ins on PATH. No display or network access."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest

LAUNCHER = Path(__file__).resolve().parents[1] / "deploy" / "agent_display.py"
TOOLS = ("xauth", "Xvfb", "xdotool", "openbox", "wmctrl", "chausar")
STAND_IN = r"""
import json, os, re, signal, sys, time
from pathlib import Path

tool = Path(sys.argv[0]).name
args = sys.argv[1:]
state = Path(sys.argv[0]).parent.parent
mode = (state / "mode").read_text()
env = os.environ
home = Path(env["HOME"])
runtime = Path(env["XDG_RUNTIME_DIR"])
root = Path(env["TMPDIR"])
auth = home / ".Xauthority"
assert home.parent == runtime.parent == root
assert all(folder.stat().st_mode & 0o777 == 0o700 for folder in (home, runtime, root))
assert not {"WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DBUS_SESSION_BUS_ADDRESS", "SESSION_MANAGER",
            "XDG_CONFIG_HOME", "XAUTHLOCALHOSTNAME", "GDK_BACKEND", "CODEX_HOME"} & env.keys()
assert env["XDG_SESSION_TYPE"] == "x11"
if tool != "chausar":
    assert not any(key.startswith("CHAUSAR_") for key in env)
if tool == "xauth":
    assert args[:2] == ["-q", "-f"]
    path = Path(args[2])
    line = sys.stdin.readline()
    display, protocol, cookie = line.split()[1:]
    assert protocol == "MIT-MAGIC-COOKIE-1" and re.fullmatch("[0-9a-f]{32}", cookie)
    assert cookie not in sys.argv and cookie not in env.values()
    assert path.stat().st_mode & 0o777 == 0o600
    if mode == "bad-key":
        print(line, file=sys.stderr)
        sys.exit(1)
    if path == auth:
        assert display == env["DISPLAY"]
        assert cookie == (root / "server.auth").read_text().split()[-1]
    else:
        assert path == root / "server.auth" and "DISPLAY" not in env
    path.write_text(line)
    if mode == "public-key":
        path.chmod(0o644)
    sys.exit(0)

def stopped(sig, frame):
    with (state / "stops").open("a") as out:
        print(tool, file=out)
    sys.exit(0)

def ready(name, text):
    tmp = state / (name + ".tmp")
    tmp.write_text(text)
    tmp.rename(state / name)

signal.signal(signal.SIGTERM, stopped)
if tool == "Xvfb":
    assert "DISPLAY" not in env
    assert "-ac" not in args and "-listen" not in args and "-noreset" in args
    assert args[args.index("-nolisten")+1] == "tcp"
    assert Path(args[args.index("-auth")+1]) == root / "server.auth"
    assert (root / "server.auth").read_text()
    screen = args.index("-screen")
    assert args[screen+1] == "0" and args[screen+2].endswith("x24")
    (state / "size").write_text(args[screen+2][:-3])
    fd = int(args[args.index("-displayfd")+1])
    number = os.getpid() % 65000
    (state / "display").write_text(":" + str(number))
    ready(tool, str(os.getpid()))
    if mode == "bad-display":
        os.write(fd, b"remote:8\n")
    elif mode != "stall":
        os.write(fd, f"{number}\n".encode())
    if mode != "stall":
        os.close(fd)
else:
    assert env["DISPLAY"] == (state / "display").read_text()
    assert auth.read_text().split()[1] == env["DISPLAY"]
    if tool == "xdotool":
        assert args == ["getdisplaygeometry"]
        if env.get("XAUTHORITY") == os.devnull and mode != "open":
            sys.exit(1)
        assert env.get("XAUTHORITY") in (None, os.devnull)
        print("1 1" if mode == "bad-size" else (state / "size").read_text().replace("x", " "))
        sys.exit(0)
    if tool == "wmctrl":
        assert "XAUTHORITY" not in env and args == ["-m"]
        if not (state / "openbox").exists() or mode == "no-wm":
            sys.exit(1)
        print("Name: Openbox")
        sys.exit(0)
    assert Path(env["XAUTHORITY"]) == auth
    if tool == "openbox":
        assert args == ["--sm-disable"]
        if mode == "wm-exit":
            sys.exit(1)
        if mode == "ignore-term":
            signal.signal(signal.SIGTERM, signal.SIG_IGN)
    if tool == "chausar":
        assert (state / "openbox").exists()
        assert env["CHAUSAR_KEY"] == "file" and env["CHAUSAR_HEADLESS"] == "1"
        assert env["CHAUSAR_HOME"] == args[1]
        ready("engine", json.dumps([args, str(root), str(auth), env["DISPLAY"]]))
    ready(tool, str(os.getpid()))
while not (state / (tool + ".exit")).exists():
    time.sleep(.02)
sys.exit(int(mode) if tool == "chausar" else 1)
"""


class AgentDisplay(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.base = Path(folder.name)
        for name in ("tmp", "login", "codex", "data", "another"):
            (self.base / name).mkdir()
        self.original = self.base / "login" / ".Xauthority"
        self.original.write_text("untouched")

    def start(self, name, *args, mode="", data="data", missing=None):
        state = self.base / name
        tools = state / "server tools"
        tools.mkdir(parents=True)
        (state / "mode").write_text(mode)
        for tool in TOOLS:
            if tool == missing:
                continue
            path = tools / tool
            path.write_text(f"#!{sys.executable}\n" + STAND_IN)
            path.chmod(0o700)
        env = dict(PATH=str(tools), HOME=str(self.original.parent), TMPDIR=str(self.base / "tmp"),
                   CODEX_HOME=str(self.base / "codex"), CHAUSAR_HOME=str(self.base / "another"),
                   CHAUSAR_KEY="file", DISPLAY=":9999", XAUTHORITY=str(self.original),
                   XDG_RUNTIME_DIR="/unused", XDG_SESSION_TYPE="wayland", WAYLAND_DISPLAY="unused",
                   DBUS_SESSION_BUS_ADDRESS="unused", WAYLAND_SOCKET="9", XAUTHLOCALHOSTNAME="unused",
                   XDG_CONFIG_HOME="/unused", GDK_BACKEND="wayland", SESSION_MANAGER="unused")
        with (state / "log").open("w") as log:
            proc = subprocess.Popen([sys.executable, "-I", "-B", LAUNCHER, "--home", self.base / data,
                                     "--engine", tools / "chausar", *args],
                                    env=env, stdout=log, stderr=subprocess.STDOUT)
        self.addCleanup(self.stop_if_running, proc)
        return state, proc

    @staticmethod
    def stop_if_running(proc):
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=22)

    def wait_for(self, run, tool="chausar"):
        state, proc = run
        deadline = time.monotonic() + 6
        while not (state / tool).exists():
            if proc.poll() is not None or time.monotonic() >= deadline:
                self.fail(f"{tool} did not start. {(state / 'log').read_text()}")
            time.sleep(.02)

    def finished(self, run, status=0, timeout=6):
        state, proc = run
        code = proc.wait(timeout=timeout)
        log = (state / "log").read_text()
        self.assertEqual(code, status, log)
        self.assertNotRegex(log, r"[a-f0-9]{32}|Traceback")
        for tool in ("Xvfb", "openbox", "chausar"):
            if (state / tool).exists():
                with self.assertRaises(ProcessLookupError):
                    os.kill(int((state / tool).read_text()), 0)
        self.assertEqual(self.original.read_text(), "untouched")
        self.assertEqual(list((self.base / "data").iterdir()), [])
        return log

    def clean(self):
        self.assertEqual(list((self.base / "tmp").iterdir()), [])

    def test_start_stop_restart_and_isolation(self):
        one = self.start("one")
        two = self.start("two", "--port", "4700", "--size", "1920x1080", data="another")
        self.wait_for(one)
        self.wait_for(two)
        args, root, auth, display = json.loads((one[0] / "engine").read_text())
        other, other_root, other_auth, other_display = json.loads((two[0] / "engine").read_text())
        self.assertEqual(args, ["--home", str(self.base / "data"), "serve", "--addr", "127.0.0.1:4680"])
        self.assertEqual(other, ["--home", str(self.base / "another"), "serve", "--addr", "127.0.0.1:4700"])
        self.assertEqual((one[0] / "size").read_text(), "1280x800")
        self.assertEqual((two[0] / "size").read_text(), "1920x1080")
        self.assertNotEqual(display, other_display)
        self.assertNotEqual(root, other_root)
        key = Path(auth).read_text().split()[-1]
        self.assertFalse(key == Path(other_auth).read_text().split()[-1])
        one[1].terminate()
        self.finished(one)
        self.assertEqual((one[0] / "stops").read_text().split(), ["chausar", "openbox", "Xvfb"])
        self.assertFalse(Path(root).exists())
        self.assertTrue(Path(other_auth).is_file())
        self.assertIsNone(two[1].poll())
        again = self.start("restart")
        self.wait_for(again)
        _, new_root, new_auth, _ = json.loads((again[0] / "engine").read_text())
        self.assertNotEqual(root, new_root)
        self.assertFalse(key == Path(new_auth).read_text().split()[-1])
        two[1].send_signal(signal.SIGINT)
        self.finished(two)
        again[1].send_signal(signal.SIGHUP)
        self.finished(again)
        self.clean()

    def test_engine_exit_status_survives_cleanup(self):
        for code in (0, 3, 4):
            with self.subTest(code=code):
                run = self.start(str(code), mode=str(code))
                self.wait_for(run)
                (run[0] / "chausar.exit").touch()
                self.finished(run, code)
                self.clean()

    def test_display_failure_stops_engine(self):
        for tool in ("Xvfb", "openbox"):
            with self.subTest(tool=tool):
                run = self.start(tool)
                self.wait_for(run)
                (run[0] / (tool + ".exit")).touch()
                self.assertIn(tool, self.finished(run, 1))
                self.assertIn("chausar", (run[0] / "stops").read_text())
                self.clean()

    def test_startup_failures_never_start_engine(self):
        for mode, message in (("bad-key", "xauth"), ("public-key", "xauth"),
                              ("bad-display", "valid local display"),
                              ("bad-size", "access check"), ("open", "without the private key"),
                              ("wm-exit", "openbox"), ("no-wm", "Timed out")):
            with self.subTest(mode=mode):
                run = self.start(mode, mode=mode)
                self.assertIn(message, self.finished(run, 1, timeout=15))
                self.assertFalse((run[0] / "engine").exists())
                self.clean()

    def test_signal_while_waiting_for_xvfb(self):
        run = self.start("early", mode="stall")
        self.wait_for(run, "Xvfb")
        run[1].terminate()
        self.finished(run)
        self.assertFalse((run[0] / "engine").exists())
        self.clean()

    def test_unresponsive_window_manager_is_reaped(self):
        run = self.start("unresponsive", mode="ignore-term")
        self.wait_for(run)
        run[1].terminate()
        self.finished(run)
        self.clean()

    def test_preflight(self):
        for i, size in enumerate(("1x1", "800x9000", "1000x720 -ac")):
            run = self.start(str(i), "--size", size)
            self.assertIn("WIDTHxHEIGHT", self.finished(run, 2))
        self.assertIn("port", self.finished(self.start("port", "--port", "0"), 2))
        self.assertIn("openbox", self.finished(self.start("missing", missing="openbox"), 1))
        self.clean()


if __name__ == "__main__":
    unittest.main()
