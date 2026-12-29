// Local, read-only release check. Never load or run anything from the bundle.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  closeSync,
  constants,
  lstatSync,
  openSync,
  readFileSync,
  readSync,
  readdirSync,
  realpathSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const source = fileURLToPath(new URL("../", import.meta.url));
const help = `node scripts/check-desktop-package.mjs [folder or Chausar.app] [options]

Checks dist/desktop by default. Pass dist/desktop/next to check a staged build.
  --commit HASH          Exact built-from.txt revision, normally git rev-parse --short HEAD
  --frontend FOLDER      Compare all UI files with a trusted apps/desktop/frontend or ui/dist
  --require-media        Require bundled whisper-cli, ffmpeg and ffprobe
  --distribution TEAM    Require Developer ID Application signatures for this Apple team

Run from the source revision you built. This checks package consistency and local
signatures, not source provenance, notarization, or whether the app starts.`;

function requireThat(ok, reason) {
  if (!ok) throw Error(reason);
}

function system(program, args) {
  const r = spawnSync("/usr/bin/" + program, args, {
    cwd: source,
    env: { PATH: "/usr/bin:/bin", LC_ALL: "C" },
    encoding: "utf8",
    timeout: 60_000,
    maxBuffer: 1024 * 1024,
  });
  if (r.status !== 0 && args.some((arg) => arg.startsWith("-R=")))
    throw Error(
      `Cannot verify a Developer ID Application signature for the specified team on ${basename(args.at(-1))}.`,
    );
  requireThat(
    r.status === 0,
    program === "git"
      ? "Cannot read the source revision. Pass --commit with the expected build hash."
      : `${program} could not verify ${basename(args.at(-1))}. Check the original build on a Mac.`,
  );
  return program === "codesign" ? r.stderr : r.stdout;
}

function checkPath(path, directory = false) {
  const s = lstatSync(path, { throwIfNoEntry: false });
  requireThat(
    s && (directory ? s.isDirectory() : s.isFile() && s.size > 0),
    `Missing, empty or linked ${directory ? "folder" : "file"} at ${path}.`,
  );
  return s;
}

function small(path, limit = 1024 * 1024) {
  requireThat(
    checkPath(path).size <= limit,
    `Unexpectedly large file at ${path}.`,
  );
  return readFileSync(path, "utf8");
}

// Check every path before giving the bundle to system tools. This app has no
// framework symlinks. Do not follow links into other folders or open pipes.
function files(folder) {
  const names = new Set();
  let entries = 0;
  function visit(dir, depth) {
    requireThat(depth <= 32, "Package folders are nested too deeply.");
    for (const entry of readdirSync(join(folder, dir), {
      withFileTypes: true,
    })) {
      const name = join(dir, entry.name);
      requireThat(
        ++entries <= 50000,
        "Unexpectedly many files in the package.",
      );
      if (entry.isDirectory()) visit(name, depth + 1);
      else {
        requireThat(
          entry.isFile(),
          `Unexpected link or special file at ${name}.`,
        );
        names.add(name);
      }
    }
  }
  checkPath(folder, true);
  visit("", 0);
  return names;
}

function chunks(file, visit) {
  const fd = openSync(file, constants.O_RDONLY | constants.O_NOFOLLOW);
  try {
    const block = Buffer.alloc(256 * 1024);
    for (;;) {
      const n = readSync(fd, block, 0, block.length, null);
      if (!n) return;
      visit(block.subarray(0, n));
    }
  } finally {
    closeSync(fd);
  }
}

function hash(file) {
  const h = createHash("sha256");
  chunks(file, (b) => h.update(b));
  return h.digest("hex");
}

function compare(expected, actual, label) {
  requireThat(
    checkPath(actual).size === checkPath(expected).size &&
      hash(actual) === hash(expected),
    `Stale ${label}. Rebuild from the expected source.`,
  );
}

function compareTree(reference, packaged, extraIcon = false) {
  const left = files(reference);
  const right = files(packaged);
  if (extraIcon && !left.has("icons/icon.svg")) right.delete("icons/icon.svg");
  for (const name of left) {
    compare(join(reference, name), join(packaged, name), name);
    right.delete(name);
  }
  requireThat(
    right.size === 0,
    `Unexpected file in ${basename(packaged)}: ${right.values().next().value}`,
  );
  return left;
}

// Rust links this value into the engine. It is not necessarily NUL-terminated.
// A match is a useful stale-build check, not an attestation of the source.
function verifyStamp(binary, version) {
  let tail = Buffer.alloc(0);
  let found = false;
  let dirty = false;
  chunks(binary, (block) => {
    const all = Buffer.concat([tail, block]);
    const at = all.indexOf(version);
    if (at >= 0) {
      found = true;
      const end = at + version.length;
      // desktop.sh appends a timestamp when there are local modifications.
      dirty ||= /^\.\d{10}/.test(all.toString("latin1", end, end + 11));
    }
    tail = all.subarray(-version.length - 11);
  });
  requireThat(
    !dirty,
    "The engine carries a local-change timestamp. Rebuild from a clean revision.",
  );
  requireThat(
    found,
    `The bundled engine does not contain build ${version}. Rebuild without SKIP_ENGINE.`,
  );
}

function verifyUi(resources, root, frontend) {
  const ui = join(resources, "ui");
  const index = small(join(ui, "index.html"));
  compare(join(root, "ui/public/icon.svg"), join(ui, "icon.svg"), "UI icon");
  compare(
    join(root, "crates/server/assets/icon.svg"),
    join(ui, "icons/icon.svg"),
    "server icon",
  );
  requireThat(
    small(join(ui, "assets/third-party-notices.txt"), 8 * 1024 * 1024).includes(
      "Third-party notices",
    ),
    "Missing UI licence notices.",
  );
  let script = false,
    style = false;
  for (const [, tag, value] of index.matchAll(
    /<(script|link)\b[^>]*?\s(?:src|href)=["']([^"']+)["']/gi,
  )) {
    if (tag.toLowerCase() === "script" && value === "/appearance.js") {
      compare(
        join(root, "ui/public/appearance.js"),
        join(ui, "appearance.js"),
        "appearance bootstrap",
      );
      continue;
    }
    requireThat(
      /^\/(?:icon\.svg|assets\/[\w.-]+)$/.test(value),
      "Use the built UI with local assets.",
    );
    checkPath(join(ui, value));
    script ||= tag === "script" && value.endsWith(".js");
    style ||= tag === "link" && value.endsWith(".css");
  }
  requireThat(
    script && style,
    "The UI entry page needs both built JavaScript and CSS.",
  );
  if (frontend !== undefined) {
    checkPath(frontend, true);
    requireThat(
      realpathSync(frontend) !== realpathSync(ui),
      "Choose a separate trusted UI build to compare.",
    );
    compareTree(frontend, ui, true);
  }
}

function signature(path, run, team, app) {
  const args = ["--verify", "--strict", "--all-architectures"];
  if (app) args.push("--deep");
  if (team)
    args.push(
      `-R=anchor apple generic and certificate leaf[subject.OU] = "${team}" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists`,
    );
  run("codesign", [...args, path]);
  const details = run("codesign", ["--display", "--verbose=4", path]);
  const label = basename(path);
  requireThat(
    /^Format=.*Mach-O /m.test(details),
    `Expected a signed Mac executable for ${label}.`,
  );
  const adHoc = /^Signature=adhoc$/m.test(details);
  const id = /^TeamIdentifier=([A-Z0-9]{10})$/m.exec(details)?.[1];
  const distribution =
    id && /^Authority=Developer ID Application:/m.test(details);
  if (team) {
    requireThat(
      !adHoc && distribution && id === team,
      `Expected a Developer ID Application signature for team ${team} on ${label}.`,
    );
    requireThat(
      /^CodeDirectory .*\bruntime\b/m.test(details),
      `Missing hardened runtime on ${label}.`,
    );
  }
  return adHoc
    ? "ad hoc (local only)"
    : distribution
      ? "Developer ID Application " + id
      : "other local signature";
}

export function checkPackage(argv, { root = source, run = system } = {}) {
  const { values, positionals } = parseArgs({
    args: argv,
    allowPositionals: true,
    options: {
      commit: { type: "string" },
      frontend: { type: "string" },
      distribution: { type: "string" },
      "require-media": { type: "boolean" },
      help: { type: "boolean" },
    },
  });
  if (values.help) return help;
  requireThat(positionals.length <= 1, help);
  const target = resolve(positionals[0] ?? join(root, "dist/desktop"));
  const folder = basename(target) === "Chausar.app" ? dirname(target) : target;
  const app = join(folder, "Chausar.app");
  const team = values.distribution;
  requireThat(
    team === undefined || /^[A-Z0-9]{10}$/.test(team),
    "Use --distribution with the expected 10-character Apple team ID.",
  );
  const commit =
    values.commit ?? run("git", ["rev-parse", "--short", "HEAD"]).trim();
  requireThat(
    /^[a-f0-9]{7,40}$/.test(commit),
    "Use the exact clean build hash, without a timestamp.",
  );
  checkPath(folder, true);
  const marker = small(join(folder, "built-from.txt"), 128);
  requireThat(
    marker === commit || marker === commit + "\n",
    `built-from.txt does not match ${commit}. Check the intended folder, including dist/desktop/next.`,
  );
  files(app);
  const tauri = join(root, "apps/desktop/src-tauri");
  const config = JSON.parse(small(join(tauri, "tauri.conf.json")));
  const version = /^version = "([^"]+)"/m.exec(
    small(join(root, "Cargo.toml")),
  )?.[1];
  requireThat(
    version && config.identifier && config.version,
    "Missing source versions or app identifier.",
  );
  const contents = join(app, "Contents");
  const plist = join(contents, "Info.plist");
  checkPath(plist);
  const info = JSON.parse(
    run("plutil", ["-convert", "json", "-o", "-", plist]),
  );
  for (const [key, value] of Object.entries({
    CFBundleIdentifier: config.identifier,
    CFBundleExecutable: "chausar-desktop",
    CFBundleVersion: config.version,
    CFBundleShortVersionString: config.version,
    CFBundleIconFile: "icon.icns",
  }))
    requireThat(info[key] === value, `Wrong ${key}. Expected ${value}.`);
  const bin = join(contents, "MacOS");
  const resources = join(contents, "Resources");
  const tools = ["chausar-desktop", "chausar"];
  checkPath(bin, true);
  const installed = readdirSync(bin);
  const omitted = [];
  for (const [label, names, licence, words] of [
    [
      "video",
      ["ffmpeg", "ffprobe"],
      "ffmpeg.txt",
      /GNU LESSER GENERAL PUBLIC LICENSE/i,
    ],
    [
      "speech",
      ["whisper-cli"],
      "whisper.cpp.txt",
      /Permission is hereby granted/i,
    ],
  ]) {
    const notice = join(resources, "licences", licence);
    if (
      values["require-media"] ||
      names.some((n) => installed.includes(n)) ||
      lstatSync(notice, { throwIfNoEntry: false })
    ) {
      for (const name of names) checkPath(join(bin, name));
      requireThat(
        words.test(small(notice)),
        `Incomplete ${label} licence in ${licence}.`,
      );
      tools.push(...names);
    } else omitted.push(label);
  }
  requireThat(
    installed.every((name) => tools.includes(name)),
    "Unexpected items in Contents/MacOS. Rebuild in a clean folder.",
  );
  for (const name of tools)
    requireThat(
      checkPath(join(bin, name)).mode & 0o111,
      `Missing executable permission on ${name}.`,
    );
  verifyStamp(join(bin, "chausar"), version + "+" + commit);
  compare(
    join(tauri, "icons/icon.icns"),
    join(resources, "icon.icns"),
    "app icon",
  );
  verifyUi(resources, root, values.frontend);
  const playbooks = compareTree(
    join(root, "playbooks"),
    join(resources, "playbooks"),
  );
  const count = [...playbooks].filter((name) =>
    name.endsWith("/playbook.yaml"),
  ).length;
  requireThat(count > 0, "No playbooks in the source or package.");
  const kind = signature(app, run, team, true);
  for (const name of tools.slice(1)) {
    requireThat(
      signature(join(bin, name), run, team, false) === kind,
      `Different signature type on ${name}.`,
    );
  }
  return [
    `Checked ${app}`,
    `Mac app ${config.version}, engine stamp ${version}+${commit}, strict signature verified: ${kind}.`,
    `Checked ${tools.join(", ")} and ${count} playbooks.`,
    omitted.length ? `Not bundled: ${omitted.join(", ")}.` : "",
    values.frontend
      ? "UI matches the supplied build."
      : "Checked UI entry files. Add --frontend for a full byte comparison.",
    "This check does not establish source provenance, notarization or launch readiness.",
  ]
    .filter(Boolean)
    .join("\n");
}

if (
  process.argv[1] &&
  realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  try {
    console.log(checkPackage(process.argv.slice(2)));
  } catch (error) {
    console.error("Package check failed. " + error.message);
    process.exitCode = 1;
  }
}
