import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resolved } from "@/features/settings/ai-recipient";
import { AiRecipients } from "@/features/settings/ai-recipients";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";

type Read = { data?: unknown; error?: { message: string } | null };
const hooks = vi.hoisted(() => ({
  owner: true,
  reads: {} as Record<string, Read>,
  asked: [] as string[],
  missing: new Set<string>(),
}));
vi.mock("@/engine", async (original) => {
  const has = (op: string) => !hooks.missing.has(op);
  const never = () => {
    throw new Error("The review must only read.");
  };
  return {
    ...(await original<typeof import("@/engine")>()),
    useWorkspace: () => ({ id: "workshop", name: "Sample workshop" }),
    useHas: has,
    useHasAll: (ops: string[]) => ops.every(has),
    useOp: (op: string) => {
      hooks.asked.push(op);
      return { error: null, ...hooks.reads[op], refetch: vi.fn() };
    },
    // The provider list hook also prepares a look for programs. It must not be used.
    useAction: () => ({ mutate: never, isPending: false, isIdle: true }),
    useCall: () => never,
  };
});
vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useOwner: () => hooks.owner,
}));

const account = (id: string, name: string, more: object = {}) => ({
  id,
  name,
  connected: true,
  state: "ready",
  default: false,
  answered_at: 1,
  models: [{ id: `${id}-model`, name: `${name} model`, is_default: true }],
  ...more,
});
const providers = [
  account("usual", "Usual plan", { account: "owner@sample.invalid" }),
  account("backup", "Backup key", {
    base_url: "https://name:hunter2@models.sample.invalid/v1?key=sk-secret",
  }),
  account("own", "Agent plan"),
  account("chat", "Chat plan"),
  account("morning", "Check-in plan"),
  account("reviewer", "Approval key"),
  account("memory", "Memory key"),
];
const agent = {
  id: "mira",
  workspace_id: "workshop",
  name: "Mira",
  state: "active",
  provider_id: "own",
};
const reviews = {
  revision: "r",
  agent_id: "mira",
  needs_consent: false,
  selection: { provider: "Agent plan", model: "Agent plan model", seen: "s" },
  memory_ai: { choice: { provider_id: "memory", model: "memory-model" }, needs_consent: false },
};

function everything(): Record<string, Read> {
  return {
    "providers.list": { data: providers },
    "providers.choices": {
      data: { default: { provider_id: "usual" }, fallback: [{ provider_id: "backup" }] },
    },
    "agents.required_ai": { data: { choice: null } },
    "agents.list": { data: [agent, { ...agent, id: "old", name: "Archived helper", state: "archived" }] },
    "conversations.list": {
      data: [
        { id: "c1", title: "Sample order", choice: { provider_id: "chat" }, ai_backups: [] },
        { id: "c2", title: "Follows the agent" },
      ],
    },
    "routines.list": {
      data: [
        {
          id: "r1",
          title: "Morning stock",
          state: "paused",
          do: { prompt: "p", choice: { provider_id: "morning", model: "morning-model" } },
        },
        {
          id: "r2",
          title: "Done once",
          state: "finished",
          do: { prompt: "p", choice: { provider_id: "morning", model: "morning-model" } },
        },
        { id: "r3", title: "Follows along", state: "active", do: { prompt: "p" } },
      ],
    },
    "settings.get": {
      data: { reviewers: [{ provider_id: "reviewer", model: "reviewer-model" }], daily_limit_cents: 50 },
    },
    "agents.background_reviews": { data: reviews },
  };
}

const page = () => renderToStaticMarkup(<AiRecipients />);
const language = prefs.get().language;
beforeEach(() => {
  hooks.owner = true;
  hooks.asked = [];
  hooks.missing = new Set();
  hooks.reads = everything();
});
afterEach(() => prefs.set({ ...prefs.get(), language }));

describe("who receives AI work", () => {
  it("lists each kind of work with its own account, reading only", () => {
    const html = page();
    for (const text of [
      "Usual plan model",
      "owner@sample.invalid",
      "Backup key",
      "Its usual one",
      "Mira",
      "Agent plan model",
      "Sample order",
      "Chat plan model",
      "No backups for this chat.",
      "Morning stock",
      "Check-in plan model",
      "Approval key model",
      "Memory key model",
    ])
      expect(html).toContain(text);
    for (const text of ["Archived helper", "Done once", "Follows the agent", "Follows along"])
      expect(html).not.toContain(text);
    expect(new Set(hooks.asked)).toEqual(new Set(Object.keys(everything())));
  });

  it("shows where a custom server is without its password, path or key", () => {
    const html = page();
    expect(html).toContain("https://models.sample.invalid");
    for (const secret of ["hunter2", "sk-secret", "/v1"]) expect(html).not.toContain(secret);
  });

  it("does not present unused choices while one AI is set for every agent", () => {
    hooks.reads["agents.required_ai"] = { data: { choice: { provider_id: "chat" } } };
    const html = page();
    expect(html).toContain("Their own choices are kept but not used");
    for (const text of ["Backup key", "Sample order", "Morning stock", "Uses the usual AI"])
      expect(html).not.toContain(text);
    // These have accounts of their own that the rule does not replace.
    expect(html).toContain("Approval key model");
  });

  it("never calls an unread choice off or empty", () => {
    for (const op of Object.keys(hooks.reads)) if (op !== "providers.list") hooks.reads[op] = {};
    const html = page();
    expect(html).not.toMatch(/No shared backups|No chats|No check-in|reviews? (is|are) off/);

    hooks.reads = everything();
    hooks.reads["agents.required_ai"] = { error: { message: "The rule could not be read." } };
    const unknown = page();
    expect(unknown).toContain("The rule could not be read.");
    expect(unknown).not.toContain("Sample order");
  });

  it("marks an old answer as old when the refresh fails", () => {
    hooks.reads["routines.list"]!.error = { message: "Offline." };
    const html = page();
    expect(html).toContain("may be out of date");
    expect(html).toContain("Morning stock");
  });

  it("says when reviews are paused and when an account cannot be used", () => {
    hooks.reads["agents.background_reviews"] = {
      data: { ...reviews, needs_consent: true, selection: null },
    };
    hooks.reads["providers.list"] = {
      data: providers.map((p) => (p.id === "memory" ? { ...p, works_here: false } : p)),
    };
    hooks.reads["settings.get"] = { data: { reviewers: "unreadable" } };
    const html = page();
    expect(html).toContain("Nothing is sent for review until you agree again.");
    expect(html).toContain("cannot be used for reviews now");
    expect(html).toContain("Not allowed in this workspace");
    expect(html).toContain("Review settings need attention.");
    expect(html).not.toContain("Automatic approval review is off.");

    hooks.reads["settings.get"] = { data: null };
    expect(page()).toContain("Automatic approval review is off.");
  });

  it("leaves out what an older server or a teammate cannot read", () => {
    hooks.missing = new Set(["agents.background_reviews", "routines.list"]);
    const html = page();
    expect(html).not.toContain("Morning stock");
    expect(hooks.asked).toContain("providers.choices");
    expect(html).not.toContain("Memory reviews");

    hooks.owner = false;
    expect(page()).toBe("");
  });

  it("fills an empty or partial choice from the usual one", () => {
    const list = providers as never;
    const choices = { default: { provider_id: "usual", model: "picked" }, fallback: [] };
    expect(resolved({}, list, choices)).toEqual({ provider_id: "usual", model: "picked" });
    expect(resolved({ provider_id: "own" }, list, choices)).toEqual({ provider_id: "own" });
  });

  it("has Hindi for every sentence it adds", () => {
    prefs.set({ ...prefs.get(), language: "hi" });
    const source = ["ai-recipient", "ai-recipients"]
      .map((f) => readFileSync(new URL(`../../src/features/settings/${f}.tsx`, import.meta.url), "utf8"))
      .join("\n");
    const sentences = [...source.matchAll(/\bt\(\s*"([^"]+)"/g)].map((m) => m[1]!);
    expect(sentences.length).toBeGreaterThan(40);
    for (const sentence of [...sentences, "Who receives AI work"])
      expect(t(sentence), sentence).not.toBe(sentence);
    expect(page()).toContain("साझा वैकल्पिक खाते");
  });
});
