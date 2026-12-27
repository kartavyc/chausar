"""Check the local Linux Docker setup. Start the headless engine only with --run."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
SECCOMP = HERE / "chausar-seccomp.json"
PROFILE = "chausar-engine"
PROFILES = Path("/sys/kernel/security/apparmor/profiles")
DOCKER = ["docker", "--host=unix:///var/run/docker.sock"]


def check_apparmor():
    expected = PROFILE + " (enforce)"
    try:
        active = expected in PROFILES.read_text().splitlines()
    except PermissionError:
        # Some kernels restrict the list to administrators. Never elevate Docker.
        active = subprocess.run(
            ["sudo", "-n", "/usr/bin/grep", "-Fxq", expected, str(PROFILES)]
        ).returncode == 0
    if not active:
        raise ValueError(f"Cannot confirm {expected}. Check sudo access and load chausar.apparmor in enforce mode.")


def check_account():
    if sys.platform != "linux" or os.getuid() == 0 or os.getgid() == 0:
        raise ValueError("Use an ordinary Linux account with access to the local Docker daemon.")


def check_host():
    policy = json.loads(SECCOMP.read_text())
    if (not isinstance(policy, dict) or policy.get("defaultAction") != "SCMP_ACT_ERRNO"
            or policy.get("defaultErrnoRet") != 1
            or not isinstance(policy.get("syscalls"), list) or not policy["syscalls"]):
        raise ValueError("Restore the supplied default-deny chausar-seccomp.json.")
    info = subprocess.check_output(
        DOCKER + ["info", "--format", "{{.OSType}}/{{.Architecture}} {{.ServerVersion}} {{json .SecurityOptions}}"],
        text=True, timeout=15,
    )
    target, version, options = info.strip().split(" ", 2)
    if target not in {"linux/x86_64", "linux/aarch64", "linux/amd64", "linux/arm64"}:
        raise ValueError("Use a native x86_64 or arm64 Linux Docker engine.")
    major = version.split(".")[0]
    if not major.isdecimal() or int(major) < 28:
        raise ValueError("Use Docker Engine 28 or later for loopback-only port publishing.")
    security = json.loads(options) or []
    if not isinstance(security, list) or not all(isinstance(option, str) for option in security):
        raise ValueError("Cannot read Docker security options.")
    names = {option.split(",")[0] for option in security}
    if not {"name=seccomp", "name=apparmor"} <= names:
        raise ValueError("Docker must report both seccomp and AppArmor. See docker.md for other hosts.")
    if names & {"name=rootless", "name=userns"}:
        raise ValueError("These bind mounts require direct UID mapping. See docker.md for rootless installs.")
    check_apparmor()


def command(state):
    args = DOCKER + [
        "run", "--pull=never", "--detach", "--name=chausar",
        f"--user={os.getuid()}:{os.getgid()}", "--read-only", "--cap-drop=ALL",
        "--security-opt=no-new-privileges=true", f"--security-opt=seccomp={SECCOMP}",
        f"--security-opt=apparmor={PROFILE}", "--publish=127.0.0.1:4680:4680",
        "--tmpfs=/tmp:rw,nosuid,nodev,noexec,mode=1777", "--stop-timeout=30",
    ]
    state = state.resolve(strict=True)
    for folder, target in [("data", "/data"), ("marks", "/.chausar-marks")]:
        path = state / folder
        if not path.is_dir() or path.is_symlink() or any(c in str(path) for c in ',\n\r"'):
            raise ValueError(f"Use a private directory without links, quotes or commas for {folder}.")
        info = path.stat()
        if info.st_uid != os.getuid() or info.st_mode & 0o777 != 0o700:
            raise ValueError(f"Make {folder} yours with permissions 0700.")
        args.append(f"--mount=type=bind,src={path},dst={target}")
    return args + ["chausar:local"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("state", type=Path, help="private folder containing data/ and marks/")
    parser.add_argument("--run", action="store_true", help="start the checked configuration")
    args = parser.parse_args()
    try:
        check_account()
        run = command(args.state)
        check_host()
        if args.run:
            return subprocess.run(run).returncode
        print("Docker reports both protections and the named profile is enforcing. No container started.")
        return 0
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"Docker check failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
