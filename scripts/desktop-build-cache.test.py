"""Run with python3 scripts/desktop-build-cache.test.py. No Git checkout, compiler or app needed."""
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parent
OLD = 1_600_000_000_123_456_789


def write(path, body, executable=False):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(body)
    if executable:
        path.chmod(0o755)


class DesktopBuild(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="build cache ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.tree = self.root / "committed"
        self.cache = self.root / "target/app"
        self.src = self.cache / "src"
        self.bundle = self.root / "target-desktop/release/bundle"
        self.dist = self.root / "dist/desktop"
        self.script = self.root / "scripts/app-from-commit.sh"
        self.script.parent.mkdir()
        shutil.copy2(SCRIPTS / self.script.name, self.script)
        for d in ("ui", "apps/desktop"):
            (self.root / d / "node_modules").mkdir(parents=True)
        write(self.tree / "Cargo.toml", 'version = "1.2.3"\n')
        write(self.tree / "crates/server/assets/icon.svg", "icon")
        write(self.tree / "playbooks/demo/playbook.yaml", "demo")
        write(self.tree / "ui/index.html", "page")
        write(self.tree / "apps/desktop/src-tauri/src/lib.rs", "code")
        write(self.tree / "scripts/app-place.sh", """#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
mkdir -p dist/desktop
cp -R "$1" dist/desktop/
echo "$2" > dist/desktop/built-from.txt
echo "$2" >> "$FIXTURE/placements"
""", True)
        shutil.copy2(self.tree / "scripts/app-place.sh", self.script.parent)
        for name in ("desktop.sh", "reuse-build-times.py"):
            shutil.copy2(SCRIPTS / name, self.tree / "scripts")

        def stub(name, body):
            write(self.root / "bin" / name, "#!/bin/sh\nset -eu\n" + body, True)

        stub("git", """
if [ "$1" = -C ]; then shift 2; fi
case "$*" in
  'rev-parse --show-toplevel') echo "$FIXTURE" ;;
  'rev-parse HEAD') echo 123456789abcdef ;;
  'rev-parse --short 123456789abcdef') echo 123456789 ;;
  'log -1 --format=%h %s 123456789abcdef') echo "123456789 fake commit" ;;
  'archive 123456789abcdef') cat "$FIXTURE/archive.tar"; exit "${FAIL_ARCHIVE:-0}" ;;
  *) exit 99 ;;
esac
""")
        stub("rustc", 'echo "host: aarch64-apple-darwin"')
        stub("node", """
echo "$*" >> "$FIXTURE/node-calls"
if [ "$1" = -p ]; then echo 1234; fi
if [ "$1" = scripts/desktop-updates.mjs ] && [ "${UPDATER:-}" = 1 ]; then echo '{}'; fi
if [ "${2:-}" = check ]; then exit "${FAIL_UPDATE:-0}"; fi
""")
        record = """
echo "$CHAUSAR_BUILD ${CARGO_PROFILE_RELEASE_LTO:-default} ${CARGO_PROFILE_RELEASE_OPT_LEVEL:-default} ${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-default} ${CARGO_INCREMENTAL:-default} $(cd "$CARGO_TARGET_DIR" && pwd -P) $*" >> "$FIXTURE/builds"
"""
        stub("cargo", record + """
mkdir -p "$CARGO_TARGET_DIR/release"
echo "$CHAUSAR_BUILD" > "$CARGO_TARGET_DIR/release/chausar"
""")
        stub("npm", 'test "$*" = "run build"; mkdir dist; cp index.html dist/')
        stub("npx", record + """
[ "${NO_OUTPUT:-}" != 1 ] || exit 0
out="$CARGO_TARGET_DIR/release/bundle"
res="$out/macos/Chausar.app/Contents/Resources"
mkdir -p "$res/playbooks/demo"
if [ "${NO_PLAYBOOK:-}" != 1 ]; then touch "$res/playbooks/demo/playbook.yaml"; fi
if [ -n "${INSTALLER:-}" ]; then
  mkdir -p "$out/dmg"
  echo "$CHAUSAR_BUILD" > "$out/dmg/$INSTALLER.dmg"
fi
""")
        stub("cp", """
case "$1" in
  *.dmg)
    if [ "${FAIL_COPY:-}" = "$2" ]; then
      echo partial > "$2/${1##*/}"
      exit 17
    fi
    ;;
esac
exec /bin/cp "$@"
""")
        stub("open", 'touch "$FIXTURE/launched"; exit 1')
        stub("codesign", """
echo "$*" >> "$FIXTURE/codesign"
exit "${FAIL_SIGN:-0}"
""")
        self.env = dict(PATH=f"{self.root}/bin:/usr/bin:/bin", HOME=str(self.root),
                        CODEX_HOME=str(self.root / "codex"), CHAUSAR_HOME=str(self.root / "home"),
                        FIXTURE=str(self.root))

    def archive(self):
        # Every input has the same old timestamp, including changes on a branch switch.
        def old(info):
            info.mtime = OLD // 10**9
            return info
        with tarfile.open(self.root / "archive.tar", "w") as out:
            for child in self.tree.iterdir():
                out.add(child, child.name, filter=old)

    def build(self, *args, success=True, expected_code=None, **env):
        result = subprocess.run([self.script, *args], env={**self.env, **env}, cwd=self.root,
                                text=True, capture_output=True, timeout=15)
        self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
        if expected_code is not None:
            self.assertEqual(result.returncode, expected_code, result.stdout + result.stderr)
        return result.stdout

    def test_committed_check_reuses_only_unchanged_sources(self):
        self.script = self.root / "scripts/committed.sh"
        shutil.copy2(SCRIPTS / self.script.name, self.script)
        write(self.root / "bin/cargo", """#!/bin/sh
set -eu
test "$*" = 'check --workspace --all-targets --locked --quiet'
test -f crates/check/src/lib.rs
test ! -e stray
echo checked >> "$FIXTURE/checks"
""", True)
        write(self.root / "bin/npx", '#!/bin/sh\ntest "$*" = "tsc --noEmit"\n', True)
        src = self.root / "target/committed/src"
        same = "crates/check/src/lib.rs"
        changed = "crates/check/src/other.rs"
        write(self.tree / same, "original")
        write(self.tree / changed, "left")
        self.archive()
        self.build()
        for path in [same, changed]:
            os.utime(src / path, ns=(OLD, OLD))
        write(src / "stray", "a build artifact")
        write(self.tree / changed, "next")
        self.archive()
        # An archive command that exits unsuccessfully can still emit valid tar.
        self.build(success=False, FAIL_ARCHIVE="1")
        self.assertEqual((src / changed).read_text(), "left")
        self.build()
        self.assertEqual((src / same).stat().st_mtime_ns, OLD)
        self.assertGreater((src / changed).stat().st_mtime_ns, OLD)
        self.assertEqual((src / changed).read_text(), "next")
        self.assertEqual((self.root / "checks").read_text().splitlines(), ["checked", "checked"])

    def test_archive_and_generated_inputs(self):
        same = ["crates/server/assets/icon.svg", "playbooks/demo", "playbooks/demo/playbook.yaml",
                "apps/desktop/frontend/icons/icon.svg",
                "apps/desktop/src-tauri/binaries/chausar-aarch64-apple-darwin"]
        changed = ["apps/desktop/src-tauri/src/lib.rs", "ui/index.html", "apps/desktop/frontend/index.html"]
        write(self.tree / "playbooks/removed", "delete")
        write(self.tree / "before", "rename")
        write(self.tree / "cmd", "mode")
        write(self.tree / "nested/child", "same")
        self.archive()
        self.build()
        for name in same + changed + ["cmd", "before", "playbooks"]:
            os.utime(self.src / name, ns=(OLD, OLD))
        write(self.src / "stray", "build output")
        (self.src / "nested").rename(self.root / "outside")
        os.utime(self.root / "outside/child", ns=(OLD, OLD))
        (self.src / "nested").symlink_to(self.root / "outside")
        (self.tree / "playbooks/removed").unlink()
        (self.tree / "before").rename(self.tree / "after")
        (self.tree / "cmd").chmod(0o755)
        write(self.tree / changed[0], "edit")
        write(self.tree / changed[1], "next")
        self.archive()
        self.build()
        for name in same:
            self.assertEqual((self.src / name).stat().st_mtime_ns, OLD, name)
        for name in changed + ["after", "cmd", "playbooks", "nested/child"]:
            self.assertGreater((self.src / name).stat().st_mtime_ns, OLD, name)
        for name in ["stray", "playbooks/removed", "before"]:
            self.assertFalse((self.src / name).exists())
        self.assertEqual((self.src / changed[0]).read_text(), "edit")
        self.assertEqual((self.src / changed[2]).read_text(), "next")
        self.assertTrue(os.access(self.src / "cmd", os.X_OK))
        self.assertTrue((self.src / "ui/node_modules").is_symlink())
        self.assertEqual((self.root / "outside/child").stat().st_mtime_ns, OLD)
        self.assertIn("1.2.3+123456789 default default default default " +
                      str(self.root / "target-desktop") + " build --release", (self.root / "builds").read_text())
        self.assertEqual((self.root / "dist/desktop/built-from.txt").read_text(), "123456789\n")

    def test_archive_failure_and_recovery_between_renames(self):
        self.archive()
        self.build()
        self.src.rename(self.cache / "previous")
        write(self.cache / "incoming/partial", "incomplete")
        write(self.tree / "added", "new")
        self.archive()
        self.build(success=False, FAIL_ARCHIVE="1")
        self.assertTrue((self.src / "Cargo.toml").exists())
        self.assertFalse((self.src / "added").exists())
        self.assertFalse((self.cache / "incoming").exists())
        self.assertFalse((self.cache / "previous").exists())
        self.assertEqual(len((self.root / "placements").read_text().splitlines()), 2)
        self.build()
        self.assertTrue((self.src / "added").exists())

    def test_lock_spans_packaging_and_is_released_after_failure(self):
        self.archive()
        # Try a separate open of the same lock while Tauri runs.
        with (self.root / "bin/npx").open("a") as script:
            script.write("""
python3 - <<'CHECK'
import fcntl
from pathlib import Path
with Path("../../../build.lock").open() as lock:
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        pass
    else:
        raise SystemExit("staging lock lost before packaging")
CHECK
""")
        self.build(success=False, FAIL_SIGN="1")
        self.assertFalse((self.root / "placements").exists())
        self.build()

    def test_success_without_output_cannot_reuse_cached_app(self):
        self.archive()
        self.build()
        checked = self.dist / "Chausar.app/checked"
        write(checked, "keep")
        write(self.bundle / "macos/Other.app/keep", "other")
        self.build(success=False, NO_OUTPUT="1")
        self.assertFalse((self.bundle / "macos/Chausar.app").exists())
        self.assertEqual((self.bundle / "macos/Other.app/keep").read_text(), "other")
        self.assertEqual(checked.read_text(), "keep")
        self.assertEqual(len((self.root / "placements").read_text().splitlines()), 2)
        self.build("--local-fast")
        self.build("--local-fast", success=False, NO_OUTPUT="1")

    def test_only_fresh_requested_installers_reach_dist(self):
        self.archive()
        self.build(BUNDLES="app,dmg", INSTALLER="Old")
        self.build(BUNDLES="app,dmg", INSTALLER="New build")
        self.assertEqual(list(self.dist.glob("*.dmg")), [self.dist / "New build.dmg"])
        self.assertEqual((self.dist / "New build.dmg").read_text(), "1.2.3+123456789\n")
        self.build("--local-fast")
        self.assertTrue((self.dist / "New build.dmg").exists())
        self.build(BUNDLES="app,dmg", success=False)
        self.assertFalse(list(self.dist.glob("*.dmg")))
        self.assertFalse(list((self.bundle / "dmg").glob("*.dmg")))
        self.assertEqual(len((self.root / "placements").read_text().splitlines()), 4)
        write(self.dist / "old.dmg", "old")
        self.build()
        self.assertFalse(list(self.dist.glob("*.dmg")))

    def test_installer_copy_failure_stops_before_root_placement(self):
        self.archive()
        for destination in (self.src / "dist/desktop", self.dist):
            with self.subTest(destination=destination):
                self.build(BUNDLES="app,dmg", INSTALLER="App", success=False, expected_code=17,
                           FAIL_COPY=f"{destination}/")
                self.assertFalse((destination / "App.dmg").exists())
                self.assertFalse((self.dist / "built-from.txt").exists())
                self.assertFalse((self.dist / "App.dmg").exists())

    def test_update_and_playbook_checks_still_gate_placement(self):
        self.archive()
        self.build(success=False, UPDATER="1", FAIL_UPDATE="1")
        self.assertIn("desktop-updates.mjs check ", (self.root / "node-calls").read_text())
        self.build(success=False, NO_PLAYBOOK="1")
        self.assertFalse((self.root / "placements").exists())

    def test_fast_build_is_isolated_and_still_checked_for_safety(self):
        self.archive()
        for setting in ("UPDATER", "GITHUB_REF_TYPE", "APPLE_SIGNING_IDENTITY",
                        "TAURI_SIGNING_PRIVATE_KEY", "SKIP_ENGINE", "BUNDLES"):
            self.build("--local-fast", success=False, **{setting: "tag" if setting == "GITHUB_REF_TYPE" else "1"})
        self.assertFalse((self.root / "builds").exists())
        self.build("--local-fast", success=False, FAIL_SIGN="1")
        output = self.build("--local-fast")
        self.assertIn("Local iteration only", output)
        self.assertIn("disposable CHAUSAR_HOME and CODEX_HOME", output)
        self.assertIn("separate bundle identifier", output)
        for line in (self.root / "builds").read_text().splitlines():
            self.assertTrue(line.startswith("1.2.3+local-fast.123456789 off 1 16 1 " +
                                            str(self.root / "target/app-local-fast/cargo") + " "), line)
        self.assertIn("tauri build --bundles app ", (self.root / "builds").read_text())
        self.assertIn("--verify --deep --strict", (self.root / "codesign").read_text())
        self.assertIn("--test scripts/desktop-permissions", (self.root / "node-calls").read_text())
        self.assertIn("scripts/desktop-updates.mjs", (self.root / "node-calls").read_text())
        for name in ("launched", "placements", "dist", "target-desktop", "target/app"):
            self.assertFalse((self.root / name).exists())


if __name__ == "__main__":
    unittest.main()
