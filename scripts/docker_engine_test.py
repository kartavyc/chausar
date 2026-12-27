"""Offline contract tests. Never invoke Docker, sudo or an AppArmor tool."""
import configparser
import contextlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

DEPLOY = Path(__file__).resolve().parents[1] / "deploy"
sys.dont_write_bytecode = True
sys.path.insert(0, str(DEPLOY))
import docker_engine as engine


class Policy(unittest.TestCase):
    def setUp(self):
        self.policy = json.loads(engine.SECCOMP.read_text())

    def decision(self, name, *args):
        # Evaluate only the OCI comparisons we ship. Multiple arguments in one
        # rule are ANDed. Separate rules are alternatives.
        def matches(test):
            value = args[test["index"]]
            if test["op"] == "SCMP_CMP_EQ":
                return value == test["value"]
            self.assertEqual(test["op"], "SCMP_CMP_MASKED_EQ")
            return value & test["value"] == test["valueTwo"]

        found = []
        for rule in self.policy["syscalls"]:
            if name in rule["names"] and all(matches(t) for t in rule.get("args", [])):
                found.append((rule["action"], rule.get("errnoRet")))
        self.assertLessEqual(len(found), 1, name)
        return found[0] if found else (self.policy["defaultAction"], self.policy["defaultErrnoRet"])

    def test_native_static_engine(self):
        self.assertEqual(set(self.policy), {"defaultAction", "defaultErrnoRet", "syscalls"})
        for rule in self.policy["syscalls"]:
            self.assertFalse(rule.keys() - {"action", "names", "args", "errnoRet"})
            self.assertIn(rule["action"], ["SCMP_ACT_ALLOW", "SCMP_ACT_ERRNO"])
            if "args" in rule:
                self.assertTrue(set(rule["names"]) <= {"clone", "socket"})
                indices = [t["index"] for t in rule["args"]]
                self.assertEqual(len(indices), len(set(indices)))
        for name in """
            execve arch_prctl set_tid_address futex mmap mprotect getrandom rt_sigaction
            epoll_wait epoll_pwait eventfd2 open openat newfstatat statx statfs flock fcntl
            pread64 pwrite64 fdatasync fsync ftruncate readlink readlinkat rename renameat
            mkdir mkdirat unlink unlinkat getdents64 link linkat copy_file_range
            bind listen accept4 connect sendto recvfrom sendmsg recvmsg
        """.split():
            self.assertEqual(self.decision(name), ("SCMP_ACT_ALLOW", None), name)
        for name in """
            unknown_syscall mount umount2 pivot_root open_tree fsopen move_mount setns unshare
            fork vfork ptrace bpf perf_event_open kexec_load init_module finit_module reboot
            keyctl add_key request_key process_vm_writev userfaultfd io_uring_setup
            open_by_handle_at setuid setgid capset mknod socketpair
        """.split():
            self.assertEqual(self.decision(name), ("SCMP_ACT_ERRNO", 1), name)

    def test_thread_creation_without_new_namespaces(self):
        musl = 0x7D0F00
        self.assertEqual(self.decision("clone", musl), ("SCMP_ACT_ALLOW", None))
        self.assertEqual(self.decision("clone3"), ("SCMP_ACT_ERRNO", 38))  # ENOSYS
        for flags in (0, 17, musl & ~0x10000, *(musl | 1 << n for n in (7, 13, 17, 23, 25, 26, 27, 28, 29, 30, 31))):
            self.assertEqual(self.decision("clone", flags), ("SCMP_ACT_ERRNO", 1), hex(flags))

    def test_socket_domain_and_kind_are_checked_together(self):
        for domain in (1, 2, 10, 16, 17, 40):
            for kind in (1, 2, 3, 5):
                for flags in (0, 0x80800):  # NONBLOCK | CLOEXEC
                    allow = domain in (2, 10) and kind in (1, 2)
                    expected = ("SCMP_ACT_ALLOW", None) if allow else ("SCMP_ACT_ERRNO", 1)
                    self.assertEqual(self.decision("socket", domain, kind | flags), expected)

    def test_apparmor_grants(self):
        # Bound every grant, including newly added lines. This is a review of
        # our simple rules, not a replacement for apparmor_parser on Linux.
        lines = (DEPLOY / "chausar.apparmor").read_text().splitlines()
        rules = [s.strip() for s in lines if s.strip() and not s.strip().startswith("# ")]
        self.assertEqual(rules.pop(0), f"profile {engine.PROFILE} flags=(mediate_deleted) {{")
        self.assertEqual(rules.pop(), "}")
        files, other = {}, set()
        for rule in rules:
            if not rule.startswith("/"):
                other.add(rule)
                continue
            match = re.fullmatch(r"(/\S*) ([rmixwkl]+),", rule)
            self.assertIsNotNone(match, rule)
            path, perms = match.groups()
            self.assertNotIn(path, files)
            files[path] = perms
        self.assertEqual({p: v for p, v in files.items() if v != "r"}, {
            "/chausar": "mrix", "/dev/null": "rw", "/data/": "rw", "/data/**": "rwkl",
            "/.chausar-marks/": "rw", "/.chausar-marks/*": "rw", "/tmp/": "rw", "/tmp/**": "rwk",
        })
        self.assertEqual({p for p, v in files.items() if v == "r"}, {
            "/ui/", "/ui/**", "/playbooks/", "/playbooks/**", "/etc/hosts", "/etc/hostname",
            "/etc/resolv.conf", "/etc/ssl/certs/", "/etc/ssl/certs/ca-certificates.crt",
            "/dev/urandom", "/proc/", "/proc/stat", "/proc/meminfo", "/proc/cpuinfo",
            "/proc/uptime", "/sys/devices/system/cpu/online", "/sys/fs/cgroup/cpu.max",
            *("/proc/[0-9]*/" + f for f in ("", "exe", "stat", "statm", "status", "io", "cgroup", "mountinfo")),
        })
        self.assertEqual(other, {
            "network inet stream,", "network inet dgram,", "network inet6 stream,", "network inet6 dgram,",
            "signal (receive) set=(term, int, hup, kill, quit, exists),",
            f"signal (send, receive) peer={engine.PROFILE},",
        })


class Launcher(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="docker fixture ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        for folder in ("data", "marks"):
            (self.root / folder).mkdir(mode=0o700)
        self.profiles = self.root / "profiles"
        self.profiles.write_text("chausar-engine (enforce)\n")
        self.stub(engine, "PROFILES", self.profiles)
        # CI may itself be root. Match the temp folder owner when checking
        # mount permissions, and exercise the account gate separately.
        self.stub(engine, "check_account")
        self.stub(sys, "argv", ["docker_engine.py", str(self.root)])
        self.stub(os, "getgid").return_value = 1001
        self.info = self.stub(subprocess, "check_output")
        self.info.return_value = 'linux/x86_64 28.0.0 ["name=seccomp,profile=builtin","name=apparmor"]'
        self.run_tool = self.stub(subprocess, "run")
        self.run_tool.return_value.returncode = 0
        self.output = io.StringIO()

    def stub(self, obj, name, *args):
        stub = patch.object(obj, name, *args)
        self.addCleanup(stub.stop)
        return stub.start()

    def invoke(self, run=True):
        sys.argv[2:] = ["--run"] if run else []
        with contextlib.redirect_stdout(self.output), contextlib.redirect_stderr(self.output):
            return engine.main()

    def test_check_is_read_only_and_run_is_pinned(self):
        self.assertEqual(self.invoke(False), 0, self.output.getvalue())
        self.run_tool.assert_not_called()
        self.assertEqual(self.info.call_args.args[0][:3], ["docker", "--host=unix:///var/run/docker.sock", "info"])
        self.info.return_value = self.info.return_value.replace("x86_64", "aarch64")
        self.run_tool.return_value.returncode = 125
        self.assertEqual(self.invoke(), 125)  # Docker rejected it. No weaker retry.
        self.run_tool.assert_called_once()
        self.assertEqual(self.run_tool.call_args.args[0], [
            "docker", "--host=unix:///var/run/docker.sock", "run", "--pull=never", "--detach",
            "--name=chausar", f"--user={os.getuid()}:1001", "--read-only", "--cap-drop=ALL",
            "--security-opt=no-new-privileges=true", f"--security-opt=seccomp={engine.SECCOMP}",
            "--security-opt=apparmor=chausar-engine", "--publish=127.0.0.1:4680:4680",
            "--tmpfs=/tmp:rw,nosuid,nodev,noexec,mode=1777", "--stop-timeout=30",
            f"--mount=type=bind,src={self.root}/data,dst=/data",
            f"--mount=type=bind,src={self.root}/marks,dst=/.chausar-marks", "chausar:local",
        ])

    def test_unsupported_hosts_and_broken_daemon(self):
        for info in ('linux/x86_64 27.5.0 ["name=apparmor","name=seccomp"]',
                     'linux/x86_64 28.0.0 null', 'linux/arm64 28.0.0 ["name=apparmor"]',
                     'linux/amd64 28.0.0 ["name=seccomp"]', 'bad output',
                     'linux/s390x 28.0.0 ["name=apparmor","name=seccomp"]',
                     'linux/arm64 28.0.0 ["name=apparmor","name=seccomp","name=userns"]',
                     'linux/arm64 28.0.0 ["name=apparmor","name=seccomp","name=rootless"]'):
            self.info.return_value = info
            self.assertEqual(self.invoke(), 1, info)
        for error in (FileNotFoundError(), subprocess.TimeoutExpired("docker", 15),
                      subprocess.CalledProcessError(1, "docker")):
            self.info.side_effect = error
            self.assertEqual(self.invoke(), 1)
        self.run_tool.assert_not_called()

    def test_missing_complaining_or_unreadable_profile(self):
        for text in ("", "chausar-engine (complain)", "other-chausar-engine (enforce)"):
            self.profiles.write_text(text)
            self.assertEqual(self.invoke(), 1)
        self.profiles.unlink()
        self.assertEqual(self.invoke(), 1)
        self.run_tool.assert_not_called()
        with patch.object(engine, "PROFILES") as restricted:
            restricted.read_text.side_effect = PermissionError()
            self.run_tool.return_value.returncode = 1
            self.assertEqual(self.invoke(), 1)
            self.run_tool.assert_called_once_with(
                ["sudo", "-n", "/usr/bin/grep", "-Fxq", "chausar-engine (enforce)", str(restricted)]
            )

    def test_privileged_read_never_launches_docker_as_root(self):
        with patch.object(engine, "PROFILES") as restricted:
            restricted.read_text.side_effect = PermissionError()
            self.assertEqual(self.invoke(), 0)
        reads, launch = self.run_tool.call_args_list
        self.assertEqual(reads.args[0][:4], ["sudo", "-n", "/usr/bin/grep", "-Fxq"])
        self.assertEqual(launch.args[0][:3], ["docker", "--host=unix:///var/run/docker.sock", "run"])

    def test_missing_or_open_seccomp_profile(self):
        policy = self.root / "profile"
        self.stub(engine, "SECCOMP", policy)
        self.assertEqual(self.invoke(), 1)
        for source in ("{", "{}", '{"defaultAction":"SCMP_ACT_ALLOW","syscalls":[{}]}'):
            policy.write_text(source)
            self.assertEqual(self.invoke(), 1)
        self.run_tool.assert_not_called()

    def test_refuses_shared_or_linked_mounts(self):
        data = self.root / "data"
        data.chmod(0o755)
        self.assertEqual(self.invoke(), 1)
        data.rmdir()
        data.symlink_to(self.root / "marks")
        self.assertEqual(self.invoke(), 1)
        self.run_tool.assert_not_called()


class Distribution(unittest.TestCase):
    def test_headless_image_and_health_command(self):
        image = (DEPLOY / "Containerfile").read_text()
        self.assertIn("FROM scratch", image)
        self.assertIn("COPY dist/chausar-${ARCH}-linux-musl /chausar", image)
        self.assertIn("COPY ui/dist /ui", image)
        self.assertIn("COPY playbooks /playbooks", image)
        self.assertIn("COPY deploy/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt", image)
        self.assertIn("CHAUSAR_UI=/ui CHAUSAR_HOME=/data CHAUSAR_KEY=file CHAUSAR_HEADLESS=1", image)
        self.assertIn('CMD ["/chausar", "--home", "/data", "call", "system.health"]', image)
        self.assertIn('ENTRYPOINT ["/chausar", "serve", "--addr", "0.0.0.0:4680", "--allow-remote"]', image)
        self.assertNotIn("--no-sandbox", image)

    def test_only_ordinary_linux_users(self):
        for host, uid, gid in (("darwin", 501, 20), ("linux", 0, 1), ("linux", 1000, 0)):
            with patch.object(sys, "platform", host), patch.object(os, "getuid", return_value=uid), \
                    patch.object(os, "getgid", return_value=gid), self.assertRaises(ValueError):
                engine.check_account()

    def test_systemd_service_remains_independent(self):
        unit = configparser.ConfigParser(strict=False)  # Environment repeats.
        unit.read(DEPLOY / "chausar.service")
        service = unit["Service"]
        self.assertEqual(service["User"], "chausar")
        self.assertEqual(service["Group"], "chausar")
        self.assertEqual(service["ExecStart"],
                         "/opt/chausar/bin/chausar --home /var/lib/chausar serve --addr 127.0.0.1:4680")
        self.assertEqual(service["ReadWritePaths"], "/var/lib/chausar")
        self.assertEqual(service["ProtectSystem"], "strict")
        self.assertTrue(service.getboolean("NoNewPrivileges"))
        self.assertTrue(service.getboolean("PrivateTmp"))
        self.assertTrue(service.getboolean("ProtectHome"))
        self.assertEqual(service["RestartPreventExitStatus"], "3 4")
        self.assertNotIn("AppArmorProfile", service)

    def test_without_systemd_uses_the_staged_app_and_loopback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            stage = root / "release"
            (stage / "ui").mkdir(parents=True)
            (stage / "ui/index.html").write_text("local app")
            (stage / "playbooks").mkdir()
            (stage / "playbooks/example").write_text("local playbook")
            binary = stage / "chausar"
            binary.write_text("""#!/bin/sh
if [ "$1" = --version ]; then echo 'chausar 1.2.3'; exit 0; fi
echo "$*" >> "$HOME/calls"
""")
            binary.chmod(0o700)
            curl = root / "curl"
            curl.write_text("""#!/bin/sh
test "$2" = http://127.0.0.1:49783/health || exit 1
echo '{"version":"1.2.3"}'
""")
            curl.chmod(0o700)
            env = dict(HOME=tmp, PATH=f"{root}:/usr/bin:/bin", PORT="49783", NO_SYSTEMD="1",
                       PREFIX=str(root / "opt"), DATA=str(root / "data"),
                       CODEX_HOME=str(root / "codex"), CHAUSAR_HOME=str(root / "data"))
            subprocess.run(["sh", DEPLOY / "install.sh", "install", stage], env=env,
                           cwd=root, check=True, capture_output=True, timeout=5)
            self.assertIn(f"--home {root}/data start --addr 127.0.0.1:49783 --ui {root}/opt/ui",
                          (root / "calls").read_text().splitlines())
            self.assertEqual((root / "opt/ui/index.html").read_text(), "local app")
            self.assertEqual((root / "opt/share/chausar/playbooks/example").read_text(), "local playbook")


if __name__ == "__main__":
    unittest.main()
