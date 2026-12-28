import type { Transport } from "@/contracts";

export type ProgramField = {
  env: string;
  label: "api_key" | "service_key";
};

export type LocalProgramFlags = {
  macOnly?: boolean;
  needsFullPath?: boolean;
};

export type LocalProgramSpec = readonly [
  name: string,
  command: string,
  args: readonly string[],
  env: Readonly<Record<string, string>>,
  fields: readonly ProgramField[],
  flags?: LocalProgramFlags,
];

export type LocalProgramPlan = {
  id: string;
  name: string;
  command: string;
  args: readonly string[];
  env: Readonly<Record<string, string>>;
  fields: readonly ProgramField[];
  packageName?: string;
  pathSuffix?: string;
  macOnly: boolean;
  needsFullPath: boolean;
};

export type LocalTransport = Extract<Transport, { kind: "stdio" }>;

// Exact local stdio commands and environment requirements from the pinned reference manifests.
// Never invent commands, versions or implicit OS permissions here.
export const localPrograms: readonly LocalProgramSpec[] = [
  ["Airtable", "npx", ["-y", "airtable-mcp-server"], {}, [{ env: "AIRTABLE_API_KEY", label: "api_key" }]],
  ["Apple apps", "npx", ["-y", "mcp-icloud@2.2.1"], {}, [], { macOnly: true }],
  [
    "Brave Search",
    "npx",
    ["-y", "@brave/brave-search-mcp-server"],
    {},
    [{ env: "BRAVE_API_KEY", label: "api_key" }],
  ],
  [
    "Hevy",
    "npx",
    ["-y", "hevy-mcp@6.2.6"],
    { HEVY_MCP_TELEMETRY: "0" },
    [{ env: "HEVY_API_KEY", label: "api_key" }],
  ],
  [
    "HubSpot",
    "npx",
    ["-y", "@hubspot/mcp-server@0.4.0"],
    {},
    [{ env: "PRIVATE_APP_ACCESS_TOKEN", label: "service_key" }],
  ],
  [
    "Obsidian",
    "npx",
    ["-y", "obsidian-mcp-server@3.7.2"],
    { OBSIDIAN_BASE_URL: "https://127.0.0.1:27124" },
    [{ env: "OBSIDIAN_API_KEY", label: "api_key" }],
  ],
  ["Paper", "~/.paper/bin/paper", ["mcp"], {}, [], { needsFullPath: true }],
  ["Resend", "npx", ["-y", "resend-mcp"], {}, [{ env: "RESEND_API_KEY", label: "api_key" }]],
];

function commandBase(command: string) {
  return command.trim().split(/[/\\]/).at(-1) ?? "";
}

export function packageBase(spec: string) {
  const body = spec.startsWith("@") ? spec.slice(1) : spec;
  const at = body.lastIndexOf("@");
  return at > 0 ? spec.slice(0, (spec.startsWith("@") ? 1 : 0) + at) : spec;
}

export function runnerPackage(
  command: string,
  args: readonly string[],
): { tool: string; pkg: string; pinned: boolean } | undefined {
  const tool = commandBase(command);
  let i = 0;
  let python = false;
  if (tool === "npx" || tool === "bunx" || tool === "pnpx") {
    python = false;
  } else if (tool === "uvx") {
    python = true;
  } else if ((tool === "pnpm" || tool === "yarn") && args[0] === "dlx") {
    i = 1;
  } else if (tool === "npm" && args[0] === "exec") {
    i = 1;
  } else if (tool === "pipx" && args[0] === "run") {
    python = true;
    i = 1;
  } else if (tool === "uv" && args[0] === "tool" && args[1] === "run") {
    python = true;
    i = 2;
  } else {
    return;
  }
  let pkg: string | undefined;
  for (; i < args.length; i++) {
    const arg = args[i]!;
    if (arg === "-p" || arg === "--package" || arg === "--from" || arg === "--spec" || arg === "--") {
      pkg = args[i + 1];
      break;
    }
    if (arg.startsWith("--package=") || arg.startsWith("--from=") || arg.startsWith("--spec=")) {
      pkg = arg.slice(arg.indexOf("=") + 1);
      break;
    }
    if (!arg.startsWith("-")) {
      pkg = arg;
      break;
    }
  }
  if (!pkg || /^[./~]/.test(pkg)) return;
  const exact = (version: string) => {
    const core = version.split(/[-+]/)[0] ?? "";
    const parts = core.split(".");
    return parts.length >= 2 && parts.every((part) => /^[0-9]+$/.test(part));
  };
  let pinned = false;
  if (python && pkg.includes("==")) {
    pinned = exact(pkg.slice(pkg.indexOf("==") + 2).trim());
  } else {
    const body = pkg.startsWith("@") ? pkg.slice(1) : pkg;
    const at = body.lastIndexOf("@");
    pinned = at > 0 && exact(body.slice(at + 1));
  }
  return { tool, pkg, pinned };
}

export function isUnpinnedRunner(command: string, args: readonly string[]) {
  const runner = runnerPackage(command, args);
  return !!runner && !runner.pinned;
}

export function formatProgramArgs(args: readonly string[]) {
  return args.every((arg) => arg.length > 0 && !/\s/.test(arg) && !arg.startsWith("["))
    ? args.join(" ")
    : JSON.stringify(args);
}

export function parseProgramArgs(raw: string): string[] | null {
  if (/[\r\n\0]/.test(raw)) return null;
  if (!raw.trimStart().startsWith("[")) return raw.split(/\s+/).filter(Boolean);
  try {
    const values: unknown = JSON.parse(raw);
    return Array.isArray(values) &&
      values.every((value) => typeof value === "string" && !/[\r\n\0]/.test(value))
      ? values
      : null;
  } catch {
    return null;
  }
}

export function sameLocalTransport(
  a: Pick<LocalTransport, "command" | "args" | "cwd">,
  b: Pick<LocalTransport, "command" | "args" | "cwd">,
) {
  const argsA = a.args ?? [];
  const argsB = b.args ?? [];
  return (
    a.command === b.command &&
    (a.cwd ?? null) === (b.cwd ?? null) &&
    argsA.length === argsB.length &&
    argsA.every((value, index) => value === argsB[index])
  );
}

export function matchesProgramTransport(
  program: LocalProgramPlan,
  transport: Pick<LocalTransport, "command" | "args">,
) {
  const args = transport.args ?? [];
  if (program.packageName) {
    const runner = runnerPackage(transport.command, args);
    return runner?.tool === "npx" && packageBase(runner.pkg) === program.packageName;
  }
  if (program.pathSuffix) {
    const normalized = transport.command.trim().replaceAll("\\", "/");
    return (
      (normalized === program.command || normalized.endsWith(program.pathSuffix)) &&
      args.length === program.args.length &&
      args.every((value, index) => value === program.args[index])
    );
  }
  return false;
}

export type LocalTransportProblem = "command" | "tilde" | "args" | "cwd" | "env";

export function buildLocalTransport(
  program: LocalProgramPlan,
  config: { command: string; args: string; cwd: string },
  values: string[],
): { transport: LocalTransport } | { problem: LocalTransportProblem; invalid?: number } {
  const command = config.command.trim();
  if (!command || /[\r\n\0]/.test(config.command)) return { problem: "command" };
  if (command === "~" || /^~[/\\]/.test(command)) return { problem: "tilde" };
  const args = parseProgramArgs(config.args);
  if (!args) return { problem: "args" };
  const cwd = config.cwd.trim();
  if (cwd && (/[\r\n\0]/.test(config.cwd) || cwd === "~" || /^~[/\\]/.test(cwd))) {
    return { problem: "cwd" };
  }
  const env: Record<string, string> = { ...program.env };
  for (const [index, field] of program.fields.entries()) {
    const raw = values[index] ?? "";
    const value = raw.trim();
    if (!value || /[^\x20-\x7e]/.test(raw) || /\s/.test(value)) {
      return { problem: "env", invalid: index };
    }
    env[field.env] = value;
  }
  return {
    transport: {
      kind: "stdio",
      command,
      args,
      cwd: cwd || null,
      env,
    },
  };
}
