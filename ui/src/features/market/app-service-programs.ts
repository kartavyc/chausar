import type { Transport } from "@/contracts";

export type ProgramField = {
  env: string;
  label: "api_key" | "service_key";
};

export type LocalProgramFlags = {
  macOnly?: boolean;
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
};

export type LocalTransport = Extract<Transport, { kind: "stdio" }>;

// Exact local stdio commands and environment requirements from the pinned reference manifests.
// These identify older installations only. Never use a manifest as a launch configuration.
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
  ["Paper", "~/.paper/bin/paper", ["mcp"], {}, []],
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

// These launchers can download a package even when given an exact version.
export function packageLauncher(command: string) {
  return /^(?:npx|bunx|pnpx|uvx|npm|pnpm|yarn|pipx|uv)(?:\.(?:cmd|bat|exe))?$/i.test(commandBase(command));
}

function safeText(value: string) {
  return !/[\p{Cc}\p{Cs}\p{Bidi_Control}\u2028\u2029]/u.test(value);
}

function fullPath(value: string) {
  return safeText(value) && /^(?:\/|[A-Za-z]:[\\/])/.test(value);
}

// Never interpret quoting, expansions or escape sequences as a shell would.
// Use JSON for everything other than plain words, including paths with spaces.
const word = /^[\p{L}\p{M}\p{N}._:@/+,=-]+$/u;
export function formatProgramArgs(args: readonly string[]) {
  return args.every((arg) => word.test(arg)) ? args.join(" ") : JSON.stringify(args);
}

export function parseProgramArgs(raw: string): string[] | null {
  if (!safeText(raw)) return null;
  if (!raw.trimStart().startsWith("[")) {
    const args = raw.split(" ").filter(Boolean);
    return args.every((arg) => word.test(arg)) ? args : null;
  }
  try {
    const values: unknown = JSON.parse(raw);
    return Array.isArray(values) && values.every((value) => typeof value === "string" && safeText(value))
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
    if (commandBase(transport.command) !== "npx" || args.length !== 2 || args[0] !== "-y") return false;
    const pkg = args[1]!;
    return (
      pkg === program.packageName ||
      (pkg.startsWith(program.packageName + "@") &&
        /^\d+\.\d+\.\d+$/.test(pkg.slice(program.packageName.length + 1)))
    );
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

export type LocalTransportProblem = "command" | "launcher" | "args" | "cwd" | "env" | "private";

export function buildLocalTransport(
  program: LocalProgramPlan,
  config: { command: string; args: string; cwd: string },
  values: string[],
): { transport: LocalTransport } | { problem: LocalTransportProblem; invalid?: number } {
  const { command, cwd } = config;
  if (!fullPath(command) || command !== command.trim() || !commandBase(command))
    return { problem: "command" };
  if (packageLauncher(command)) return { problem: "launcher" };
  const args = parseProgramArgs(config.args);
  if (!args) return { problem: "args" };
  if (cwd && (!fullPath(cwd) || cwd !== cwd.trim())) return { problem: "cwd" };
  // Arguments are public configuration. The engine also checks for embedded credentials.
  if (
    args.some((arg) =>
      /(?:^|[\s?&#])(?:--?)?(?:[\w-]*[_-])?(?:key|token|secret|password|authorization|bearer|auth|signature|sig)(?:[=:\s]|$)|:\/\/[^/\s]+@/i.test(
        arg,
      ),
    )
  ) {
    return { problem: "private" };
  }
  const env: Record<string, string> = { ...program.env };
  for (const [index, field] of program.fields.entries()) {
    const raw = values[index] ?? "";
    const value = raw.trim();
    if (!value || /[^\x20-\x7e]/.test(raw) || /\s/.test(value)) {
      return { problem: "env", invalid: index };
    }
    if (
      [command, cwd, ...args].some((part) => part === value || (value.length >= 8 && part.includes(value)))
    ) {
      return { problem: "private" };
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
