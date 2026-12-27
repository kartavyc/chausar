// One checkout, one local engine, one private Tauri window. See docs/dev-profile.md.
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as wait } from "node:timers/promises";

const root = realpathSync(fileURLToPath(new URL("../", import.meta.url)));
const windows = process.platform === "win32";
const exe = windows ? ".exe" : "";
const privateFile = { flag: "wx", mode: 0o600 };

function directory(path) {
  try {
    mkdirSync(path, { mode: 0o700 });
  } catch (e) {
    if (e.code !== "EEXIST") throw e;
  }
  const stat = lstatSync(path);
  if (
    !stat.isDirectory() ||
    realpathSync(path) !== path ||
    (!windows && (stat.uid !== process.getuid() || stat.mode & 0o077))
  ) {
    throw new Error("Expected a private directory owned by this user at " + path);
  }
  return path;
}

export function profile(checkout) {
  const source = realpathSync(checkout);
  const id = createHash("sha256").update(source).digest("hex").slice(0, 20);
  const base = directory(join(source, ".run"));
  const path = join(base, "dev-" + id);
  const fresh = !existsSync(path);
  directory(path);
  const stamp = join(path, "checkout");
  if (fresh) writeFileSync(stamp, source, privateFile);
  if (!lstatSync(stamp).isFile() || readFileSync(stamp, "utf8") !== source) {
    throw new Error("This development folder belongs to another checkout.");
  }
  const home = directory(join(path, "engine"));
  const user = directory(join(path, "user"));
  const tmp = directory(join(path, "tmp"));
  // Deliberate allowlist. Do not import shell credentials, SDK endpoints, keychain
  // preferences, CLI paths or the person's normal browser and Codex profiles.
  const system = windows
    ? { SystemRoot: process.env.SystemRoot, PATH: join(process.env.SystemRoot, "System32") }
    : { PATH: "/usr/bin:/bin" };
  const env = {
    ...system,
    HOME: user,
    USERPROFILE: user,
    LOCALAPPDATA: user,
    APPDATA: user,
    XDG_DATA_HOME: user,
    XDG_CONFIG_HOME: user,
    XDG_CACHE_HOME: user,
    TMPDIR: tmp,
    TEMP: tmp,
    TMP: tmp,
    CODEX_HOME: directory(join(path, "codex")),
    CHAUSAR_HOME: home,
    CHAUSAR_KEY: "file",
    RUST_LOG: "error",
  };
  // Linux display connection only. No session bus, SSH agent or browser environment.
  if (process.platform === "linux") {
    for (const key of ["DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"]) {
      if (process.env[key]) env[key] = process.env[key];
    }
  }
  return { source, path, home, env, id };
}

function run(cwd, command, args, env) {
  const result = spawnSync(command, args, { cwd, env, stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error("Could not finish " + command + " " + args.join(" "));
}

export function config(p) {
  const app = JSON.parse(readFileSync(join(p.source, "apps/desktop/src-tauri/tauri.conf.json"), "utf8"));
  return {
    identifier: "dev.chausar.worktree.p" + p.id,
    productName: "Chausar Dev",
    build: { frontendDist: join(p.path, "ui") },
    bundle: { active: false, externalBin: [], resources: [] },
    app: {
      withGlobalTauri: false,
      security: { csp: app.app.security.csp.replace(/connect-src [^;]+/, "connect-src 'none'") },
    },
  };
}

function build(p) {
  const ui = join(p.source, "ui");
  // Keep toolchain discovery for builds only. Never pass this environment to the app.
  const tools = {};
  for (const key of [
    "HOME",
    "PATH",
    "USERPROFILE",
    "SystemRoot",
    "RUSTUP_HOME",
    "CARGO_HOME",
    "RUSTUP_TOOLCHAIN",
    "CARGO_BUILD_JOBS",
    "CARGO_INCREMENTAL",
    "SDKROOT",
    "DEVELOPER_DIR",
    "TMPDIR",
    "TEMP",
    "TMP",
  ]) {
    if (process.env[key]) tools[key] = process.env[key];
  }
  const vite = join(ui, "node_modules/vite/bin/vite.js");
  if (!existsSync(vite)) throw new Error("Run npm ci in ui first, then start the profile again.");
  const engineDir = join(p.source, "target-infra");
  const desktopDir = join(p.source, "target-desktop");
  const settings = config(p);
  directory(settings.build.frontendDist);
  run(ui, process.execPath, [vite, "build", "--outDir", settings.build.frontendDist, "--emptyOutDir"], tools);
  const cargo = ["build", "--locked", "--offline"];
  run(p.source, "cargo", [...cargo, "-p", "chausar-cli"], { ...tools, CARGO_TARGET_DIR: engineDir });
  run(join(p.source, "apps/desktop/src-tauri"), "cargo", [...cargo, "--example", "worktree"], {
    ...tools,
    CARGO_TARGET_DIR: desktopDir,
    TAURI_CONFIG: JSON.stringify(settings),
  });
  return {
    engine: join(engineDir, "debug", "chausar" + exe),
    desktop: join(desktopDir, "debug/examples/worktree" + exe),
  };
}

function child(p, bin, args) {
  const proc = spawn(bin, args, { cwd: p.path, env: p.env, stdio: ["pipe", "ignore", "inherit"] });
  const done = new Promise((resolve) => {
    proc.once("error", () => resolve(-1));
    proc.once("exit", resolve);
  });
  proc.stdin.on("error", () => {}); // The program may exit before receiving its input.
  async function stop() {
    if (proc.pid && proc.exitCode === null && proc.signalCode === null) {
      proc.kill(windows ? "SIGTERM" : "SIGINT");
      const force = setTimeout(() => proc.kill("SIGKILL"), 8000);
      await done;
      clearTimeout(force);
    }
  }
  return { proc, done, stop };
}

function readPrivate(file) {
  if (!lstatSync(file).isFile()) throw new Error("Expected a regular development file.");
  return readFileSync(file, "utf8");
}

async function session(p, proc) {
  const info = join(p.home, "engine.json");
  for (let i = 0; i < 400; i++) {
    if (!proc.pid || proc.exitCode !== null || proc.signalCode !== null) break;
    if (existsSync(info)) {
      const live = JSON.parse(readPrivate(info));
      if (live.pid === proc.pid) {
        if (
          live.home !== p.home ||
          live.remote !== false ||
          !/^http:\/\/127\.0\.0\.1:[1-9]\d{0,4}$/.test(live.url)
        ) {
          throw new Error("The new engine did not start locally for this profile.");
        }
        const token = readPrivate(join(p.home, "owner.token")).trim();
        if (!token) throw new Error("The development engine has no local key.");
        return { id: p.id, url: live.url, token };
      }
    }
    await wait(50);
  }
  throw new Error("Could not start this checkout’s own development engine.");
}

export function operations({ url, token }) {
  return async (op, input = {}, workspace) => {
    const response = await fetch(url + "/api/op/" + op, {
      method: "POST",
      redirect: "error",
      signal: AbortSignal.timeout(10000),
      headers: {
        authorization: "Bearer " + token,
        "content-type": "application/json",
        ...(workspace ? { "x-chausar-workspace": workspace } : {}),
      },
      body: JSON.stringify(input),
    });
    const body = await response.json();
    if (!response.ok || body.error) throw new Error("Could not run " + op + " in the development profile.");
    return body.ok;
  };
}

// Only the first launch creates examples. Reconcile a partially completed seed
// through ordinary reads if the engine was interrupted before the final marker.
async function seed(p, call) {
  const marker = join(p.path, "seeded");
  if (existsSync(marker)) return readPrivate(marker);
  const name = "Cedar Studio · sample";
  const ws =
    (await call("workspaces.list")).find((w) => w.name === name) ??
    (await call("workspaces.create", { name, kind: "business" }));
  const agent = "Mira";
  if (!(await call("agents.list", {}, ws.id)).some((a) => a.name === agent)) {
    await call("agents.create", { name: agent, role: "Project coordinator", autonomy: "prepare" }, ws.id);
  }
  const path = "Launch notes.md";
  if (!(await call("files.list", {}, ws.id)).some((f) => f.name === path)) {
    await call(
      "files.write",
      {
        path,
        text: "# Cedar Studio\n\nSample project. Prepare a two-page launch brief for a pottery class.\n\n- Compare weekday and weekend schedules.\n- Draft an invitation for review only.\n",
      },
      ws.id,
    );
  }
  writeFileSync(marker, ws.id, privateFile);
  return ws.id;
}

export async function launch(p, make, visit, signal) {
  const file = join(p.path, "launch");
  try {
    writeFileSync(file, String(process.pid), privateFile);
  } catch (e) {
    if (e.code !== "EEXIST") throw e;
    throw new Error("Another development window has this profile. Check " + file);
  }
  let server;
  try {
    const bins = make(p);
    signal?.throwIfAborted();
    server = child(p, bins.engine, ["serve", "--addr", "127.0.0.1:0"]);
    const link = await session(p, server.proc);
    link.workspace = await seed(p, operations(link));
    signal?.throwIfAborted();
    return await visit(link, bins.desktop, server.done);
  } finally {
    await server?.stop();
    unlinkSync(file);
  }
}

async function main(args) {
  if (args.length > 1 || (args.length && args[0] !== "--bootstrap-only")) {
    throw new Error("Use node scripts/dev-profile.mjs [--bootstrap-only]");
  }
  const p = profile(root);
  const closing = new AbortController();
  for (const sig of ["SIGTERM", "SIGINT", "SIGHUP"]) process.once(sig, () => closing.abort());
  console.log("Chausar Dev · " + p.id.slice(0, 8) + " · " + p.path);
  await launch(
    p,
    build,
    async (link, bin, serverDone) => {
      const window = child(p, bin, args.length ? ["--check"] : []);
      try {
        window.proc.stdin.end(JSON.stringify(link));
        const result = await Promise.race([
          window.done,
          serverDone.then(() => -1),
          new Promise((resolve) => closing.signal.addEventListener("abort", () => resolve(0))),
        ]);
        if (result !== 0 && !closing.signal.aborted)
          throw new Error("The development window or its engine closed unexpectedly.");
      } finally {
        await window.stop();
      }
    },
    closing.signal,
  );
  console.log("Development profile ready. Engine stopped.");
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch((e) => {
    console.error(e.message);
    process.exitCode = 1;
  });
}
