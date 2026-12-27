#!/usr/bin/env python3
"""Run one foreground Chausar server with its own local X11 desktop. See deploy/README.md."""
import argparse
from contextlib import ExitStack, suppress
import os
from pathlib import Path
import re
import secrets
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import time

START_TIMEOUT = 10


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--home", required=True, type=Path, help="Persistent Chausar data directory")
    parser.add_argument("--engine", default="chausar", help="Chausar executable")
    parser.add_argument("--port", default=4680, type=int, help="Engine port on 127.0.0.1")
    parser.add_argument("--size", default="1280x800", help="Display size in pixels")
    args = parser.parse_args()
    if not 1 <= args.port <= 65535:
        parser.error("Choose a port from 1 to 65535.")
    size = re.fullmatch(r"([1-9][0-9]{2,3})x([1-9][0-9]{2,3})", args.size)
    if not size or not (640 <= int(size[1]) <= 2576 and 480 <= int(size[2]) <= 2576):
        parser.error("Choose WIDTHxHEIGHT from 640x480 to 2576x2576.")
    args.home = args.home.absolute()
    return args


def desktop_environment(root):
    # Linux's computer adapter keeps HOME and DISPLAY but filters XAUTHORITY. Give
    # even those clients a private default .Xauthority, never the login session's.
    home, runtime = root / "home", root / "run"
    home.mkdir(mode=0o700)
    runtime.mkdir(mode=0o700)
    keep = ("PATH", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TZ", "SHELL")
    env = {key: os.environ[key] for key in keep if key in os.environ}
    env.update(HOME=str(home), XDG_RUNTIME_DIR=str(runtime), XDG_SESSION_TYPE="x11",
               TMPDIR=str(root), XAUTHORITY=str(home / ".Xauthority"))
    return env


def utility(env, *command, data=b""):
    # Never echo xauth input, even on an error.
    return subprocess.run(command, env=env, input=data, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, timeout=2)


def authority(env, path, display, cookie):
    path.touch(mode=0o600, exist_ok=False)
    result = utility(env, "xauth", "-q", "-f", str(path),
                     data=f"add {display} MIT-MAGIC-COOKIE-1 {cookie}\n".encode())
    if result.returncode or not path.stat().st_size or path.stat().st_mode & 0o077:
        raise RuntimeError("xauth could not create a private display key.")


def stop(process, grace):
    # Each service owns a new process group, including any apps it leaves behind.
    with suppress(ProcessLookupError):
        os.killpg(process.pid, signal.SIGTERM)
    with suppress(subprocess.TimeoutExpired):
        process.wait(timeout=grace)
    with suppress(ProcessLookupError):
        os.killpg(process.pid, signal.SIGKILL)
    process.wait()


def check_access(env, size):
    # Probe like the adapter, then make sure an unauthenticated client fails.
    client = env.copy()
    del client["XAUTHORITY"]
    geometry = utility(client, "xdotool", "getdisplaygeometry")
    if geometry.returncode or geometry.stdout.split() != size.encode().split(b"x"):
        raise RuntimeError("The private X11 display did not pass the size and access check.")
    anonymous = utility(dict(env, XAUTHORITY=os.devnull), "xdotool", "getdisplaygeometry")
    if anonymous.returncode <= 0:
        raise RuntimeError("Could not verify that Xvfb refuses clients without the private key.")


class Stopped(Exception):
    pass


class Desktop:
    def __init__(self, stack):
        self.stack = stack
        self.services = []
        self.stopping = False

    def request_stop(self, signum, frame):
        self.stopping = True

    def check(self):
        if self.stopping:
            raise Stopped
        for service in self.services:
            # On Linux keep the process ID reserved until cleanup, even if the
            # engine takes a while to shut down after a display process dies.
            if hasattr(os, "waitid"):
                exited = os.waitid(os.P_PID, service.pid, os.WEXITED | os.WNOHANG | os.WNOWAIT)
            else:
                exited = service.poll()
            if exited is not None:
                raise RuntimeError(f"{service.args[0]} stopped. Check the Linux display tools.")

    def start(self, env, *command, pass_fds=(), engine=False):
        self.check()
        process = subprocess.Popen(command, env=env, stdin=subprocess.DEVNULL,
                                   pass_fds=pass_fds, start_new_session=True)
        self.stack.callback(stop, process, 15 if engine else 2)
        if not engine:
            self.services.append(process)
        return process

    def display(self, env, size, auth):
        # Let Xvfb claim a free number atomically. Never guess a display, reuse
        # one from the environment, or remove another server's lock or socket.
        read, write = os.pipe()
        with os.fdopen(read, "rb", buffering=0) as reader:
            with os.fdopen(write, "wb") as writer:
                self.start(env, "Xvfb", "-displayfd", str(write), "-auth", str(auth),
                           "-nolisten", "tcp", "-noreset", "-wr", "-screen", "0", size + "x24",
                           pass_fds=(writer.fileno(),))
            deadline = time.monotonic() + START_TIMEOUT
            line = b""
            while time.monotonic() < deadline:
                self.check()
                if not select.select([reader], [], [], 0.1)[0]:
                    continue
                part = reader.read(16)
                line += part
                if not part or len(line) > 6 or b"\n" in line:
                    if re.fullmatch(rb"[0-9]{1,5}\n", line) and int(line) <= 65535:
                        return f":{int(line)}"
                    raise RuntimeError("Xvfb did not report a valid local display.")
            raise RuntimeError("Timed out waiting for Xvfb.")

    def window_manager(self, env):
        self.start(env, "openbox", "--sm-disable")
        client = env.copy()
        del client["XAUTHORITY"]
        deadline = time.monotonic() + START_TIMEOUT
        while time.monotonic() < deadline:
            self.check()
            wm = utility(client, "wmctrl", "-m")
            if not wm.returncode and b"Name: Openbox" in wm.stdout:
                return
            time.sleep(0.1)
        raise RuntimeError("Timed out waiting for Openbox. Check wmctrl and Openbox.")

    def serve(self, args, root):
        env = desktop_environment(root)
        cookie = secrets.token_hex(16)
        # X servers load keys by protocol and value, before the display number
        # is known. Only the client file needs the actual allocated number.
        server_key = root / "server.auth"
        authority(env, server_key, ":0", cookie)
        env["DISPLAY"] = self.display(env, args.size, server_key)
        self.check()
        authority(env, Path(env["XAUTHORITY"]), env["DISPLAY"], cookie)
        check_access(env, args.size)
        self.window_manager(env)

        # Only the engine gets Chausar settings. Its data outlives the display.
        env.update((k, v) for k, v in os.environ.items() if k.startswith("CHAUSAR_"))
        env.update(CHAUSAR_HEADLESS="1", CHAUSAR_HOME=str(args.home))
        engine = self.start(env, args.engine, "--home", str(args.home), "serve",
                            "--addr", f"127.0.0.1:{args.port}", engine=True)
        while True:
            self.check()
            status = engine.poll()
            if status is not None:
                return status if status >= 0 else 128 - status
            time.sleep(0.2)


def main():
    args = arguments()
    for tool in ("Xvfb", "xauth", "openbox", "xdotool", "wmctrl", args.engine):
        if not shutil.which(tool):
            print(f"Agent display needs {tool}. Check the installation and PATH.", file=sys.stderr)
            return 1
    os.umask(0o077)
    try:
        with ExitStack() as stack:
            desktop = Desktop(stack)
            for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
                signal.signal(sig, desktop.request_stop)
            folder = stack.enter_context(tempfile.TemporaryDirectory(prefix="chausar-display-"))
            return desktop.serve(args, Path(folder))
    except Stopped:
        return 0
    except (RuntimeError, OSError, subprocess.TimeoutExpired) as error:
        print(f"Agent display failed. {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
