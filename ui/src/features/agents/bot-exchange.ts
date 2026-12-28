import type { AgentBundle } from "@/contracts";
import { t } from "@/i18n";
import { largeBotFile, maxBotFile, readBotZip, writeBotZip } from "./bot-zip";
import {
  checkText,
  invalidAgentFile,
  maxSize,
  privateProfileText,
  readAgentFile,
  transferCopy,
} from "./exchange";
import { openBotProfiles } from "./openbot";

const invalidSetup = () => new Error(t("A bot setup export is incomplete or cannot be read."));
const currentVersion = () => new Error(t("Choose a version 1 bot setup export."));
const tooMany = () => new Error(t("Choose an export with at most 100 bots and 100 groups."));

type Row = Record<string, unknown>;
type Profile = AgentBundle["agents"][number]["agent"];
type Bot = { id?: string; profile: Profile; apps: string[] };
type Group = { id?: string; name: string; members: string[] };
type Setup = { source: "rakazo" | "grok"; bots: Bot[]; groups: Group[] };
export type BotReview = {
  source: Setup["source"];
  apps: string[][];
  groups: { name: string; members: number[]; missing: number }[];
};
export type AgentFileReview =
  | { kind: "native" | "profile"; bundle: AgentBundle }
  | { kind: "openbot"; bundle: AgentBundle; selected: boolean[] }
  | { kind: "bots"; bundle: AgentBundle; setup: BotReview };

function record(value: unknown): value is Row {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function list(value: unknown): unknown[] {
  if (!Array.isArray(value)) throw invalidSetup();
  return value;
}

function text(value: unknown): string {
  if (typeof value !== "string") throw invalidSetup();
  return value.trim();
}

function kept(value: unknown): string {
  const result = text(value);
  if (result) checkText(result);
  return result;
}

function label(value: unknown): string {
  const result = kept(value);
  if (!result || result.length > 300 || /[\p{Cc}\u202a-\u202e\u2066-\u2069]|:\/\//u.test(result)) {
    throw invalidSetup();
  }
  return result;
}

function optionalText(value: unknown): string | undefined {
  return value === undefined ? undefined : kept(value);
}

function id(value: unknown): string | undefined {
  if (value === undefined) return undefined;
  const result = text(value);
  if (!result || result.length > 300 || /\p{Cc}/u.test(result)) throw invalidSetup();
  return result;
}

// Project the authorized single-agent export before review and again after edits.
// Never spread a native agent or its skill files into a portable setup.
export function rakazoProfile(bundle: AgentBundle) {
  const agent = bundle.agents[0]?.agent;
  if (!agent || bundle.agents.length !== 1) throw new Error(t("The team changed. Select the agent again."));
  return {
    name: label(agent.name),
    description: kept(agent.description ?? ""),
    instructions: kept(agent.instructions ?? ""),
  };
}

export function rakazoManifest(bundle: AgentBundle) {
  const bot = rakazoProfile(bundle);
  // Respect both products' creation limits without silently cutting reviewed text.
  if ([...bot.name].length > 60 || bot.name.length > 80)
    throw new Error(t("Use a shorter name for this bot."));
  if (bot.description.length > 4000 || bot.instructions.length > 20000)
    throw new Error(t("Use up to 4,000 characters for the description and 20,000 for the instructions."));
  // Free text still needs human review. Refuse common pasted contact and account details.
  for (const value of Object.values(bot)) {
    if (privateProfileText(value))
      throw new Error(
        t("Remove contact details, private paths, sign-in details and hidden characters before downloading."),
      );
  }
  return {
    version: 1,
    exportedAt: new Date().toISOString(),
    bot,
    memory: [],
    routines: [],
    files: [],
    history: [],
  };
}

export const maxGroupAgents = 100;

// Errors in a group say which agent to fix.
function named<T>(name: string | null | undefined, act: () => T): T {
  try {
    return act();
  } catch (error) {
    const who = name?.trim() || t("Unnamed agent");
    throw new Error(`${who} · ${error instanceof Error ? error.message : t("The file could not be read.")}`, {
      cause: error,
    });
  }
}

/** The portable fields of each exported agent. */
export function rakazoProfiles(bundle: AgentBundle) {
  return bundle.agents.map((entry) => {
    const one = () => rakazoProfile({ format: bundle.format, agents: [entry] });
    return bundle.agents.length > 1 ? named(entry.agent.name, one) : one();
  });
}

/** Rakazo keeps one v1 export per bot, so several bots travel as one ZIP of them. */
export function rakazoArchive(bundle: AgentBundle) {
  if (!bundle.agents.length || bundle.agents.length > maxGroupAgents)
    throw new Error(t("Choose up to 100 agents."));
  // The import checks the profiles together too. Never write a ZIP it would refuse.
  if (new Blob([JSON.stringify(transferCopy(bundle, false), null, 2)]).size > maxSize)
    throw new Error(t("These agents are too large for one ZIP. Choose fewer agents."));
  const used = new Set<string>();
  return writeBotZip(
    bundle.agents.map((entry) =>
      named(entry.agent.name, () => {
        const manifest = rakazoManifest({ format: bundle.format, agents: [entry] });
        const text = JSON.stringify(manifest, null, 2);
        checkText(text);
        const stem =
          manifest.bot.name
            .toLowerCase()
            .normalize("NFC")
            .replace(/[^\p{L}\p{M}\p{N}]+/gu, "-")
            .replace(/^-+|-+$/g, "") || "bot";
        // Different names can make the same file name. Never replace one with another.
        let name = `${stem}-export.json`;
        for (let copy = 2; used.has(name); copy++) name = `${stem}-${copy}-export.json`;
        used.add(name);
        return { name, text };
      }),
    ),
  );
}

function rakazo(document: Row): Setup {
  if (document.version !== 1) throw currentVersion();
  const bot = document.bot;
  if (!record(bot)) throw invalidSetup();
  // Only validate the shape of the discarded collections. Their contents may
  // include private conversations, files and memory that must stay on device.
  list(document.memory);
  list(document.routines);
  if (document.files !== undefined) list(document.files);
  if (document.history !== undefined) list(document.history);
  return {
    source: "rakazo",
    bots: [
      {
        profile: {
          name: label(bot.name),
          instructions: kept(bot.instructions),
          description: kept(bot.description),
        },
        apps: [],
      },
    ],
    groups: [],
  };
}

function grok(document: Row): Setup {
  if (document.version !== 1) throw currentVersion();
  const bots = list(document.bots ?? []);
  const groups = list(document.groups ?? []);
  if (bots.length > 100 || groups.length > 100) throw tooMany();
  return {
    source: "grok",
    bots: bots.map((bot) => {
      if (!record(bot)) throw invalidSetup();
      const apps = [bot.apps, bot.plugins, bot.integrations].flatMap((value) =>
        value === undefined ? [] : list(value),
      );
      if (apps.length > 100) throw invalidSetup();
      return {
        id: id(bot.export_id ?? bot.exportId),
        profile: {
          name: label(bot.name),
          role: optionalText(bot.title),
          description: optionalText(bot.description),
          instructions: optionalText(bot.instructions),
        },
        // Only a display name survives. Endpoints, headers and sign-ins never
        // become links, configuration or part of the import request.
        apps: [...new Set(apps.map((app) => label(record(app) ? (app.name ?? app.label) : app)))],
      };
    }),
    groups: groups.map((group) => {
      if (!record(group)) throw invalidSetup();
      const members = list(group.members);
      if (members.length > 100) throw invalidSetup();
      const refs = members.map((member) => {
        const ref = id(member);
        if (!ref) throw invalidSetup();
        return ref;
      });
      return {
        id: id(group.export_id ?? group.exportId),
        name: label(group.name),
        members: [...new Set(refs)],
      };
    }),
  };
}

function readSetup(document: unknown): Setup | undefined {
  if (!record(document)) return;
  if (document.format === "grok-bot-export") return grok(document);
  if (typeof document.format === "string" && document.format.startsWith("chausar.agents/")) return;
  if ("bot" in document && ["memory", "routines", "exportedAt"].some((field) => field in document))
    return rakazo(document);
}

function parse(source: string): unknown {
  try {
    return JSON.parse(source);
  } catch {
    return undefined;
  }
}

function join(a: string | null | undefined, b: string | null | undefined) {
  if (!a || b?.includes(a)) return b;
  if (!b || a.includes(b)) return a;
  return `${a}\n\n${b}`;
}

function combine(setups: Setup[]): AgentFileReview {
  const source = setups[0]?.source;
  if (!source) throw invalidAgentFile();
  const keys = new Map<string, number>();
  const bots: Bot[] = [];
  const groups = new Map<string | symbol, Group>();
  for (const setup of setups) {
    if (setup.source !== source) throw invalidSetup();
    for (const bot of setup.bots) {
      const i = bot.id === undefined ? undefined : keys.get(bot.id);
      if (i === undefined) {
        if (bot.id !== undefined) keys.set(bot.id, bots.length);
        bots.push(bot);
        continue;
      }
      const earlier = bots[i]!;
      if (earlier.profile.name !== bot.profile.name) throw invalidSetup();
      earlier.profile.instructions = join(earlier.profile.instructions, bot.profile.instructions);
      earlier.profile.description = join(earlier.profile.description, bot.profile.description);
      earlier.profile.role ??= bot.profile.role;
      earlier.apps = [...new Set([...earlier.apps, ...bot.apps])];
      if (earlier.apps.length > 100) throw invalidSetup();
    }
    for (const group of setup.groups) {
      const key = group.id ?? Symbol();
      const earlier = groups.get(key);
      if (earlier && earlier.name !== group.name) throw invalidSetup();
      const members = [...new Set([...(earlier?.members ?? []), ...group.members])];
      if (members.length > 100) throw invalidSetup();
      groups.set(key, { ...group, members });
    }
    if (bots.length > 100 || groups.size > 100) throw tooMany();
  }
  if (!bots.length) throw invalidSetup();
  const bundle = transferCopy(
    { format: "chausar.agents/2", agents: bots.map(({ profile }) => ({ agent: profile })) },
    false,
  );
  checkText(JSON.stringify(bundle));
  return {
    kind: "bots",
    bundle,
    setup: {
      source,
      apps: bots.map(({ apps }) => apps),
      groups: [...groups.values()].map(({ name, members }) => {
        const known = members.flatMap((member) => {
          const i = keys.get(member);
          return i === undefined ? [] : [i];
        });
        return { name, members: known, missing: members.length - known.length };
      }),
    },
  };
}

export async function reviewAgentFile(file: File): Promise<AgentFileReview> {
  const archive = /\.zip$/i.test(file.name);
  const json = /\.json$/i.test(file.name);
  if (!(archive || json) && file.size > maxSize) throw new Error(t("Choose a file smaller than 2 MB."));
  if (file.size > maxBotFile) throw largeBotFile();
  const buffer = await file.arrayBuffer().catch(() => {
    throw new Error(t("The file could not be read."));
  });
  if (archive) {
    const setups: Setup[] = [];
    for await (const entry of readBotZip(buffer)) {
      if (entry.paths) {
        const bundle = openBotProfiles(parse(entry.text), entry.paths);
        return { kind: "openbot", bundle, selected: bundle.agents.map(() => bundle.agents.length === 1) };
      }
      const setup = readSetup(parse(entry.text));
      if (setup) setups.push(setup);
      else if (/(?:-export\.json$|^grok-bot-export)/i.test(entry.name)) throw invalidSetup();
    }
    return combine(setups);
  }
  let source: string;
  try {
    source = new TextDecoder("utf-8", { fatal: true }).decode(buffer);
  } catch {
    throw invalidAgentFile();
  }
  if (json) {
    const setup = readSetup(parse(source));
    if (setup) return combine([setup]);
    if (file.size > maxSize) throw new Error(t("Choose a file smaller than 2 MB."));
  }
  return { kind: json ? "native" : "profile", bundle: readAgentFile(file.name, source) };
}
