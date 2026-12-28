import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Agent, Health, Me, UsageRow, Workspace } from "@/contracts";
import { Engine, EngineError, EngineProvider, WorkspaceScope } from "@/engine";
import { DraftOffer } from "@/features/chat/draft-offer";
import { draftStore } from "@/features/chat/drafts";
import type { NewChatArea } from "@/features/chat/new-draft";
import { Diagnostics } from "@/features/privacy/diagnostics";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const go = vi.hoisted(() => vi.fn());
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  go,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  useNow: () => Date.parse("2026-12-28T20:00:00Z"),
  Select: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (id: string) => void;
  }) => (
    <>
      {options.map(({ label, value }) => (
        <button key={value} onClick={() => onChange(value)}>
          {label}
        </button>
      ))}
    </>
  ),
}));

const workspace = { id: "ws-support-fixture", state: "active", timezone: "Asia/Kolkata" } as Workspace;
const agent = {
  id: "agt_fixture",
  workspace_id: workspace.id,
  name: "Ink assistant",
  state: "active",
} as Agent;
const paused = { ...agent, id: "agt_paused", name: "Paused assistant", state: "paused" } satisfies Agent;
const other = { ...agent, id: "agt_other", name: "Other assistant", workspace_id: "other" } satisfies Agent;
const owner: Me = { role: "owner", device_id: "device-fixture" };
const health = {
  version: "2.3.4+private-build",
  database: "private database error at /private/example.sqlite",
  last_seq: 273,
  jobs: { failed: 17, private_job: 21 },
  uncertain_receipts: 4,
  pending_approvals: 3,
  logs: ["private log"],
} satisfies Health & { logs: string[] };
const usage: UsageRow[] = [
  {
    key: "2026-12-28",
    label: "private fixture label",
    tokens_in: 100,
    tokens_out: 35,
    tokens_cached: 27,
    turns: 2,
    runs: 1,
    turns_without_tokens: 1,
    turns_without_cost: 2,
  },
  {
    key: "2026-12-29",
    tokens_in: 0,
    tokens_out: 0,
    tokens_cached: 0,
    turns: 1,
    runs: 1,
    turns_without_tokens: 1,
    turns_without_cost: 1,
  },
];
const ops = [
  "people.me",
  "system.health",
  "usage.summary",
  "agents.list",
  "conversations.create",
  "messages.send",
];
const area: NewChatArea = 'new:["agt_fixture"]';
const key = (server: string, dest: NewChatArea) => JSON.stringify([server, workspace.id, dest]);
const initialLanguage = prefs.get().language;

let root: ReturnType<typeof createRoot>;
let host: Element;
let server: { id: string; name: string; url: string; token: string };
let serial = 0;
let currentPerson: Me;
let reviewedPerson: Me;
let currentRoster: Agent[] | Promise<Agent[]>;
let usageResult: UsageRow[] | EngineError;

const command = vi.fn(
  async (op: string, _input: unknown, options?: { repeatable?: boolean }): Promise<unknown> => {
    switch (op) {
      case "system.operations":
        return ops.map((name) => ({ name }));
      case "people.me":
        return options?.repeatable ? currentPerson : reviewedPerson;
      case "system.health":
        return health;
      case "usage.summary":
        if (usageResult instanceof EngineError) throw usageResult;
        return usageResult;
      case "agents.list":
        return options?.repeatable ? [agent, paused, other] : currentRoster;
      default:
        throw new Error(`Unexpected fixture operation ${op}`);
    }
  },
);

beforeEach(() => {
  const doc = new Document();
  const storage = new Map<string, string>();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  });
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.spyOn(Engine.prototype, "open").mockImplementation(function (this: Engine) {
    this.status = { state: "online", version: "fixture" };
  });
  vi.spyOn(Engine.prototype, "close").mockImplementation(() => {});
  vi.spyOn(Engine.prototype, "call").mockImplementation(command as Engine["call"]);
  server = {
    id: `support-fixture-${++serial}`,
    name: "Fixture server",
    url: "http://127.0.0.1:1",
    token: "fixture",
  };
  currentPerson = reviewedPerson = owner;
  currentRoster = [agent];
  usageResult = usage;
  command.mockClear();
  go.mockClear();
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(async () => {
    root.unmount();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  expect(command.mock.calls.map(([op]) => op)).not.toContain("system.logs");
  expect(command.mock.calls.map(([op]) => op)).not.toContain("conversations.create");
  expect(command.mock.calls.map(([op]) => op)).not.toContain("messages.send");
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const until = (assertion: () => void) =>
  vi.waitFor(
    async () => {
      await act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));
      assertion();
    },
    { interval: 5 },
  );
const button = (name: string) =>
  host.find((element) => element.tagName === "BUTTON" && element.textContent === name)[0];
async function click(name: string) {
  await until(() => expect(button(name)).toBeDefined());
  await act(async () => void dispatch(host, button(name)!, "click", { button: 0 }));
}
const render = (draft?: NewChatArea, ws = workspace) =>
  act(() =>
    root.render(
      <EngineProvider server={server}>
        <WorkspaceScope workspace={ws}>
          {draft ? <DraftOffer area={draft} after={() => {}} /> : <Diagnostics />}
        </WorkspaceScope>
      </EngineProvider>,
    ),
  );
async function chooseAgent() {
  await render();
  await click("Review diagnostics");
  await click("Review with an agent");
  await click("Ink assistant");
}

describe("diagnostics and support", () => {
  it("loads only the active workspace’s recorded daily use on demand", async () => {
    await render();
    await until(() => expect(button("Daily AI usage")).toBeDefined());
    expect(command.mock.calls.map(([op]) => op)).not.toContain("usage.summary");
    expect(command.mock.calls.map(([op]) => op)).not.toContain("system.health");
    await click("Daily AI usage");
    await until(() => expect(host.find((e) => e.tagName === "TABLE")).toHaveLength(1));
    expect(command).toHaveBeenCalledWith(
      "usage.summary",
      {
        workspace_id: workspace.id,
        by: "day",
        from: Date.parse("2026-12-22T18:30:00Z"),
        to: Date.parse("2026-12-29T18:30:00Z"),
      },
      expect.objectContaining({ workspace: workspace.id, repeatable: true }),
    );
    expect(host.textContent).toContain("135");
    expect(host.textContent).toContain("In progress");
    expect(host.textContent).toContain("Unavailable");
    expect(host.textContent).not.toContain("private fixture label");
  });

  it("shows a retry for unavailable usage and distinguishes a successful empty result", async () => {
    usageResult = new EngineError({ code: "denied", message: "private usage failure" });
    await render();
    await click("Daily AI usage");
    await until(() => expect(host.textContent).toContain("Daily AI usage is unavailable."));
    expect(host.textContent).not.toContain("private usage failure");
    usageResult = [];
    await click("Try again");
    await until(() => expect(host.textContent).toContain("No AI usage recorded in this period."));
  });

  it("offers only redacted fields to the chosen agent and keeps existing text until consent", async () => {
    await chooseAgent();
    expect(button("Paused assistant")).toBeUndefined();
    expect(button("Other assistant")).toBeUndefined();
    const draft = draftStore(key(server.id, area));
    draft.set((current) => ({ ...current, text: "My earlier synthetic draft" }));
    expect(go).not.toHaveBeenCalled();
    await click("Review chat draft");
    await until(() => expect(go).toHaveBeenCalledExactlyOnceWith("/chat/new?with=agt_fixture"));
    expect(draft.get().text).toBe("My earlier synthetic draft");
    await render('new:["agt_wrong"]');
    expect(button("Add to your draft")).toBeUndefined();
    await render(area);
    expect(host.textContent).toContain("Version · 2.3.4");
    expect(host.textContent).toContain("Database check · Needs attention");
    expect(host.textContent).toContain("Any failed jobs? · Yes");
    expect(host.textContent).not.toMatch(/private|example.sqlite|273|17/);
    await click("Add to your draft");
    expect(draft.get().text).toBe(
      [
        "My earlier synthetic draft\n",
        "Please help me understand these Chausar diagnostics.",
        "Version · 2.3.4",
        "Database check · Needs attention",
        "Any failed jobs? · Yes",
      ].join("\n"),
    );
    expect(draft.get().files).toEqual([]);
    expect(button("Add to your draft")).toBeUndefined();
  });

  it.each(["owner revoked", "device changed", "agent archived"])(
    "blocks an out-of-date offer when %s",
    async (change) => {
      await chooseAgent();
      if (change === "owner revoked") reviewedPerson = { ...owner, role: "viewer" };
      else if (change === "device changed") reviewedPerson = { ...owner, device_id: "other-fixture-device" };
      else currentRoster = [{ ...agent, state: "archived" }];
      await click("Review chat draft");
      await until(() => expect(host.textContent).toContain("Could not open the draft."));
      expect(go).not.toHaveBeenCalled();
      expect(draftStore(key(server.id, area)).get().text).toBe("");
    },
  );

  it("drops an in-flight draft review when the workspace changes", async () => {
    const roster = Promise.withResolvers<Agent[]>();
    currentRoster = roster.promise;
    await chooseAgent();
    await click("Review chat draft");
    await render(undefined, { ...workspace, id: "ws-other-fixture" });
    await act(async () => roster.resolve([agent]));
    expect(go).not.toHaveBeenCalled();
    expect(draftStore(key(server.id, area)).get().text).toBe("");
  });

  it("does not offer diagnostics or usage to a viewer", async () => {
    currentPerson = reviewedPerson = { ...owner, role: "viewer" };
    await render();
    await until(() => expect(command.mock.calls.map(([op]) => op)).toContain("people.me"));
    expect(host.textContent).toBe("");
    expect(command.mock.calls.map(([op]) => op)).not.toContain("system.health");
    expect(command.mock.calls.map(([op]) => op)).not.toContain("usage.summary");
    expect(command.mock.calls.map(([op]) => op)).not.toContain("agents.list");
  });
});
