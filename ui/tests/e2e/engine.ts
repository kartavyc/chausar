/** Starts the real engine on a throwaway home. Used by Playwright and by `npm run world`. */
import { type ChildProcess, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { caller, seedKernel } from "./seed";

const root = new URL("../../../", import.meta.url).pathname;

/** `CHAUSAR_BIN`, or the newest build in any target folder. */
export function engineBinary(): string {
  if (process.env.CHAUSAR_BIN) return process.env.CHAUSAR_BIN;
  const built = readdirSync(root)
    .filter((d) => d.startsWith("target"))
    .flatMap((d) => ["debug", "release"].map((p) => join(root, d, p, "chausar")))
    .filter(existsSync)
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  if (!built[0]) throw new Error("Build the engine first: cargo build -p chausar-cli");
  return built[0];
}

// A restarting engine removes the previous announcement before writing its own.
// Checking existence and opening separately would race with that removal.
function announcement(home: string): { pid: number; addr: string } | undefined {
  try {
    return JSON.parse(readFileSync(join(home, "engine.json"), "utf8"));
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return undefined;
    throw error;
  }
}

export type World = {
  url: string;
  token: string;
  home: string;
  call: ReturnType<typeof caller>;
  restart(port?: number): Promise<void>;
  kill(): Promise<void>;
  stop(): void;
};

export async function startEngine(
  port: number,
  opts: { ui?: string; env?: Record<string, string> } = {},
): Promise<World> {
  const home = mkdtempSync(join(tmpdir(), "chausar-ui-"));
  // Never the owner's own Codex: every run there shows in their Codex app (AGENTS.md, limits).
  const codex = mkdtempSync(join(tmpdir(), "chausar-codex-"));
  let url = "";
  let child: ChildProcess | null = null;
  // SIGKILL requests termination. Until the process actually exits it may
  // answer /health or keep the next engine from taking the same home.
  let exited = Promise.resolve();
  const start = async () => {
    if (child) throw new Error("Stop the test engine before restarting it");
    await exited;
    url = "";
    const args = ["serve", "--addr", `127.0.0.1:${port}`, ...(opts.ui ? ["--ui", opts.ui] : [])];
    const proc = spawn(engineBinary(), args, {
      env: { ...process.env, CHAUSAR_HOME: home, CODEX_HOME: codex, RUST_LOG: "error", ...opts.env },
      stdio: "inherit",
    });
    child = proc;
    let failure: Error | undefined;
    proc.once("error", (error) => {
      failure = error;
    });
    exited = new Promise<void>((resolve) => proc.once("close", () => resolve()));
    for (let i = 0; i < 200; i++) {
      if (failure) throw failure;
      if (proc.exitCode !== null || proc.signalCode !== null)
        throw new Error(`Test engine exited before startup (${proc.signalCode ?? proc.exitCode})`);
      // Trust only this child's announcement. A failed launch must not
      // connect to a different process already listening on the same port.
      if (!url) {
        const info = announcement(home);
        if (info && info.pid === proc.pid) {
          const selected = Number(/^127\.0\.0\.1:(\d+)$/.exec(info.addr)?.[1]);
          if (!selected || selected > 65535 || (port && port !== selected))
            throw new Error("Unexpected test engine address");
          // Reuse the selected port unless a restart explicitly requests another.
          port = selected;
          url = "http://127.0.0.1:" + port;
        }
      }
      if (
        url &&
        existsSync(join(home, "owner.token")) &&
        (await fetch(`${url}/health`, { headers: { connection: "close" }, signal: AbortSignal.timeout(1000) })
          .then(async (r) => r.ok && (await r.json()).ok === true)
          .catch(() => false))
      )
        return;
      await new Promise((r) => setTimeout(r, 50));
    }
    proc.kill("SIGKILL");
    throw new Error("The engine did not start");
  };
  const kill = () => {
    child?.kill("SIGKILL");
    child = null;
    return exited;
  };
  const clean = () => {
    kill();
    for (const dir of [home, codex])
      rmSync(dir, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  };
  let token: string;
  try {
    await start();
    token = readFileSync(join(home, "owner.token"), "utf8").trim();
  } catch (e) {
    kill();
    await exited;
    clean();
    throw e;
  }
  return {
    get url() {
      return url;
    },
    token,
    home,
    call: (...args) => caller(url, token)(...args),
    kill,
    async restart(nextPort = port) {
      port = nextPort;
      await start();
      // Confirm this is the same fixture, not just a server on the right port.
      const workspaces = await caller(url, token)("workspaces.list");
      if (!Array.isArray(workspaces))
        throw new Error("The restarted test engine did not recognize its owner");
    },
    stop: clean,
  };
}
export { seedKernel };
