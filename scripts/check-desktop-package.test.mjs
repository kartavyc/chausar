import assert from "node:assert/strict";
import {
  chmodSync,
  cpSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { checkPackage } from "./check-desktop-package.mjs";

const team = "ABC1234567";
const revision = "a1b2c3d";
const stamp = "0.8.1+" + revision;

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), "chausar-package-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dir = join(root, "dist/desktop");
  const app = join(dir, "Chausar.app");
  const contents = join(app, "Contents");
  const resources = join(contents, "Resources");
  const ui = join(resources, "ui");
  const bin = join(contents, "MacOS");
  const frontend = join(root, "ui/dist");
  const put = (name, data = "fixture") => {
    mkdirSync(dirname(name), { recursive: true });
    writeFileSync(name, data);
  };
  const tool = (name, data = "made up bytes") => {
    const path = join(bin, name);
    put(path, data);
    chmodSync(path, 0o755);
  };
  const media = () => {
    tool("ffmpeg");
    tool("ffprobe");
    tool("whisper-cli");
    put(
      join(resources, "licences/ffmpeg.txt"),
      "GNU Lesser General Public License",
    );
    put(
      join(resources, "licences/whisper.cpp.txt"),
      "Permission is hereby granted",
    );
  };
  const id = "dev.chausar.desktop";
  const info = {
    CFBundleExecutable: "chausar-desktop",
    CFBundleIdentifier: id,
    CFBundleShortVersionString: "1.0.1",
    CFBundleVersion: "1.0.1",
    CFBundleIconFile: "icon.icns",
  };
  put(join(root, "Cargo.toml"), 'version = "0.8.1"');
  put(
    join(root, "apps/desktop/src-tauri/tauri.conf.json"),
    JSON.stringify({ version: "1.0.1", identifier: id }),
  );
  put(join(dir, "built-from.txt"), revision + "\n");
  put(join(contents, "Info.plist"));
  tool("chausar-desktop");
  // Build text is not a separate file and can straddle a read boundary.
  tool("chausar", "x".repeat(256 * 1024 - 5) + stamp + "could not write");
  for (const file of [
    "apps/desktop/src-tauri/icons/icon.icns",
    "ui/public/icon.svg",
    "ui/public/appearance.js",
    "crates/server/assets/icon.svg",
    "playbooks/demo/playbook.yaml",
    "playbooks/demo/guide.md",
  ])
    put(join(root, file));
  for (const file of [
    "icon.icns",
    "ui/icons/icon.svg",
    "ui/icon.svg",
    "ui/appearance.js",
    "playbooks/demo/playbook.yaml",
    "playbooks/demo/guide.md",
    "ui/assets/site.css",
    "ui/assets/app.js",
    "ui/assets/lazy.js",
  ])
    put(join(resources, file));
  put(join(ui, "assets/third-party-notices.txt"), "Third-party notices");
  put(
    join(ui, "index.html"),
    '<script src="/appearance.js"></script><script type="module" src="/assets/app.js"></script><link rel="stylesheet" href="/assets/site.css">',
  );
  cpSync(ui, frontend, { recursive: true });
  rmSync(join(frontend, "icons"), { recursive: true });

  // Stand in for system tools. No test binary or signing identity is needed.
  const native = { signer: null, fail: false, verified: [], runtime: true };
  const run = (name, args) => {
    if (name === "git") return revision;
    if (name === "plutil") return JSON.stringify(info);
    assert.equal(name, "codesign");
    if (args[0] === "--verify") {
      native.verified.push(args);
      if (native.fail) throw Error("invalid signature");
      return "";
    }
    assert.equal(args[0], "--display");
    const identity = native.signer
      ? `Authority=Developer ID Application: Example\nTeamIdentifier=${native.signer}`
      : "Signature=adhoc";
    return `Format=Mach-O thin (arm64)\nCodeDirectory v=20500 ${native.runtime ? "flags=0x10000(runtime)" : ""}\n${identity}\n`;
  };
  const check = (...args) => checkPackage(args, { root, run });
  return {
    app,
    dir,
    put,
    check,
    native,
    tool,
    media,
    info,
    ui,
    frontend,
    bin,
    resources,
  };
}

test("checks the selected app without starting any packaged program", (t) => {
  const f = fixture(t);
  assert.match(f.check(), /ad hoc \(local only\)/);
  assert.match(
    f.check(f.app, "--commit", revision),
    /Not bundled: video, speech/,
  );
  assert.match(f.check(f.dir, "--frontend", f.frontend), /UI matches/);
  assert.ok(
    f.native.verified.every(
      (args) =>
        args.includes("--strict") && args.includes("--all-architectures"),
    ),
  );
  assert.ok(
    f.native.verified.some(
      (args) => args.includes("--deep") && args.at(-1) === f.app,
    ),
  );
  assert.ok(
    f.native.verified.some((args) => args.at(-1) === join(f.bin, "chausar")),
  );
  assert.throws(() => f.check("--frontend", f.ui), /separate trusted/);
  assert.throws(() => f.check("--unknown"), /Unknown/);
});

test("requires an exact clean marker and a matching embedded engine build", (t) => {
  const f = fixture(t);
  assert.throws(() => f.check("--commit", revision + "9"), /built-from/);
  assert.throws(() => f.check("--commit", revision + ".123"), /clean build/);
  f.tool("chausar", stamp + ".1700000000");
  assert.throws(() => f.check(), /local-change/);
  f.tool("chausar", "0.8.1+ddddddd");
  assert.throws(() => f.check(), /bundled engine/);
  f.tool("chausar", stamp);
  f.put(join(f.dir, "built-from.txt"), revision + "\nlocal");
  assert.throws(() => f.check(), /built-from/);
});

test("both versions, identifier, icon and executable must match the source", (t) => {
  const f = fixture(t);
  for (const [key, value] of Object.entries(f.info)) {
    f.info[key] = "stale";
    assert.throws(() => f.check(), new RegExp(key));
    f.info[key] = value;
  }
  chmodSync(join(f.bin, "chausar-desktop"), 0o644);
  assert.throws(() => f.check(), /executable permission/);
});

test("detects changed playbook content, stale frontend and broken entry assets", (t) => {
  const f = fixture(t);
  const guide = join(f.resources, "playbooks/demo/guide.md");
  f.put(guide, "changed");
  assert.throws(() => f.check(), /Stale.*guide/);
  f.put(guide);
  f.put(join(f.ui, "assets/lazy.js"), "stale");
  assert.throws(() => f.check("--frontend", f.frontend), /Stale.*lazy/);
  rmSync(join(f.ui, "assets/app.js"));
  assert.throws(() => f.check(), /app.js/);
});

test("rejects unexpected files and links before calling the signature verifier", (t) => {
  const f = fixture(t);
  f.tool("other");
  assert.throws(() => f.check(), /Unexpected items/);
  symlinkSync(f.frontend, join(f.ui, "outside"));
  assert.throws(() => f.check(), /link or special/);
  assert.equal(f.native.verified.length, 0);
});

test("media tools are optional but always checked when present", (t) => {
  const f = fixture(t);
  assert.throws(() => f.check("--require-media"), /ffmpeg/);
  f.tool("ffmpeg");
  assert.throws(() => f.check(), /ffprobe/);
  f.media();
  assert.match(f.check("--require-media"), /ffprobe, whisper-cli/);
  f.put(join(f.resources, "licences/whisper.cpp.txt"), "wrong licence");
  assert.throws(() => f.check(), /speech licence/);
});

test("distribution checks require a matching Apple team, runtime and signature on every tool", (t) => {
  const f = fixture(t);
  f.media();
  const signed = () => f.check("--distribution", team);
  assert.throws(() => f.check("--distribution", "bad"), /10-character/);
  assert.throws(signed, /Developer ID/);
  f.native.signer = "ABC1234568";
  assert.throws(signed, /Developer ID/);
  f.native.signer = team;
  f.native.runtime = false;
  assert.throws(signed, /hardened runtime/);
  f.native.runtime = true;
  f.native.verified = [];
  assert.match(signed(), /Developer ID Application ABC1234567/);
  assert.equal(f.native.verified.length, 5);
  assert.ok(
    f.native.verified.every((args) =>
      args.some(
        (arg) =>
          arg.startsWith("-R=anchor apple generic") && arg.includes(team),
      ),
    ),
  );
  f.native.fail = true;
  assert.throws(() => f.check(), /invalid signature/);
});

test("checks the appearance script against source and still needs a built app", (t) => {
  const f = fixture(t);
  const index = join(f.ui, "index.html");
  f.put(join(f.ui, "appearance.js"), "different");
  assert.throws(() => f.check(), /appearance bootstrap/);
  f.put(join(f.ui, "appearance.js"));
  f.put(index, '<script src="/appearance.js"></script><link href="/assets/site.css">');
  assert.throws(() => f.check(), /built JavaScript/);
  for (const url of ["/other.js", "https://example.test/appearance.js"]) {
    f.put(index, `<script src="${url}"></script>`);
    assert.throws(() => f.check(), /local assets/);
  }
});
