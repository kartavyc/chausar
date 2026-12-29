import type { ComponentProps } from "react";
import type { Conversation } from "@/contracts";
import type { ConversationMenu } from "@/features/chat/menu";
import type { ChatFind } from "@/features/chat/find-here";
import { DesktopHeader } from "@/features/chat/desktop-header";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { Beside, useBeside } from "@/features/plans/beside";
import { prefs } from "@/kit/prefs";

const state = vi.hoisted(() => ({
  denied: new Set<string>(),
  failed: new Set<string>(),
  unavailable: new Set<string>(),
  data: {} as Record<string, unknown>,
  messages: [] as unknown[],
  open: vi.fn(),
  menu: vi.fn<(props: ComponentProps<typeof ConversationMenu>) => null>(() => null),
}));
vi.mock("@/engine", () => ({
  useHas: (op: string) => !state.unavailable.has(op),
  useHasAll: (ops: string[]) => ops.every((op) => !state.unavailable.has(op)),
  useWorkspace: () => ({ id: "studio" }),
  // A disabled or failed query may still contain a previously successful read.
  useOp: (op: string) => ({ data: state.data[op], error: state.failed.has(op) }),
}));
vi.mock("@/features/chat/live", () => ({
  useOpenTranscript: () => ({ reader: "owner", messages: state.messages }),
}));
vi.mock("@/shell/role", () => ({ useCan: () => (op: string) => !state.denied.has(op) }));
vi.mock("@/shell/panel", () => ({ openPanel: state.open }));
vi.mock("@/shell/layout", () => ({ useNarrow: () => false }));
vi.mock("@/kit", () => ({
  Button: ({ children, ...props }: ComponentProps<"button">) => (
    <button aria-pressed={props["aria-pressed"]}>{children}</button>
  ),
  clock: () => "09:30",
}));
vi.mock("@/features/agents/use-agents", () => ({ useAgents: () => ({ byId: new Map() }) }));
vi.mock("@/features/chat/menu", () => ({ ConversationMenu: state.menu }));
vi.mock("@/features/chat/find-here", () => ({ FindHereButton: () => null }));
vi.mock("@/features/chat/find", () => ({}));
vi.mock("@/features/chat/team", () => ({}));
vi.mock("@/features/chat/agent-model", () => ({}));

function actions() {
  let links: ReturnType<typeof useBeside> = [];
  function Read() {
    links = useBeside("brief");
    return null;
  }
  renderToStaticMarkup(<Read />);
  return links;
}
beforeEach(() => {
  state.data = {};
  state.messages = [];
  state.denied.clear();
  state.failed.clear();
  state.unavailable.clear();
  state.open.mockReset();
});

it("offers only matching work, leading with the saved plan and opening it only on request", () => {
  state.data = {
    "plans.list": [
      { id: "unrelated", conversation_id: "other" },
      { id: "week", conversation_id: "brief" },
    ],
    "options.list": [{ conversation_id: "brief" }],
    "profile.get": { facts: [{ origin: { kind: "message", conversation_id: "brief" } }] },
  };
  const links = actions();
  expect(links.map((x) => x.label)).toEqual(["Plan", "Ways to earn", "What we know about you"]);
  const web = renderToStaticMarkup(<Beside conversation="brief" />);
  expect(web).toMatch(/What we know about you.*Ways to earn.*Plan/);
  expect(state.open).not.toHaveBeenCalled();
  links[0]!.onSelect();
  expect(state.open).toHaveBeenCalledExactlyOnceWith("plan", "week");
  state.denied.add("plans.get");
  state.failed.add("options.list");
  state.unavailable.add("profile.get");
  expect(actions()).toEqual([]);
  state.denied.clear();
  state.failed.add("plans.list");
  expect(actions()).toEqual([]);
});

it("never infers a plan from a quote or from an unrelated conversation in either language", () => {
  state.data = {
    "plans.list": [{ id: "old", conversation_id: "other" }],
    "options.list": [{ conversation_id: "other" }],
    "profile.get": { facts: [{ origin: { kind: "message", conversation_id: "other" } }] },
  };
  for (const text of ["Plan for a quote", "योजना बनाओ", "रीना को क्या दाम बताऊँ?"]) {
    state.messages = [
      {
        workspace_id: "studio",
        conversation_id: "brief",
        sender: { kind: "owner" },
        parts: [{ type: "text", text }],
      },
    ];
    expect(actions()).toEqual([]);
  }
  expect(state.open).not.toHaveBeenCalled();
});

it("matches a CV only by the owner's file in the current workspace and chat and hides it after access loss", () => {
  state.data["profile.get"] = { facts: [{ origin: { kind: "document", file_id: "mine", name: "CV.pdf" } }] };
  const cv = {
    workspace_id: "studio",
    conversation_id: "brief",
    sender: { kind: "owner" },
    parts: [{ type: "file", name: "CV.pdf", file_id: "mine" }],
  };
  state.messages = [
    { ...cv, workspace_id: "other" },
    { ...cv, conversation_id: "other" },
    { ...cv, sender: { kind: "agent" } },
    { ...cv, parts: [{ type: "file", name: "CV.pdf", file_id: "other" }] },
  ];
  expect(actions()).toEqual([]);
  state.messages.push(cv);
  const previous = prefs.get();
  try {
    prefs.set((p) => ({ ...p, language: "hi" }));
    expect(actions()[0]?.label).toMatch(/[\u0900-\u097F]/);
  } finally {
    prefs.set(() => previous);
  }
  state.denied.add("messages.list");
  expect(actions()).toEqual([]);
  expect(state.open).not.toHaveBeenCalled();
});

function desktop() {
  const chat = { id: "brief", workspace_id: "studio" } as Conversation;
  const html = renderToStaticMarkup(
    <DesktopHeader chat={chat} find={{} as ChatFind} revisitPin={vi.fn()} showUsage={vi.fn()} />,
  );
  const header = state.menu.mock.lastCall![0].header!;
  return { html, ...header };
}

it("keeps an ordinary reply out of the header and opens its exact receipt from the menu", () => {
  const reply = {
    id: "quote",
    run_id: "run",
    workspace_id: "studio",
    conversation_id: "brief",
    state: "complete",
    sender: { kind: "agent", agent_id: "sales" },
    parts: [{ type: "text", text: "A quote for tomorrow." }],
  };
  state.messages = [reply, { ...reply, id: "working", state: "writing" }];
  const { html, items, showResults } = desktop();
  expect(html).toBe("");
  expect(showResults).toBe(false);
  expect(state.open).not.toHaveBeenCalled();
  const last = items.find(
    (item) => item && item !== "separator" && "label" in item && item.label.startsWith("Last reply"),
  );
  if (!last || last === "separator" || !("label" in last)) throw Error("Missing reply");
  last.onSelect?.();
  expect(state.open).toHaveBeenCalledExactlyOnceWith("run", "run:quote");
  state.denied.add("runs.get");
  expect(JSON.stringify(desktop().items)).not.toContain("Last reply");
});

it("shows one relevant work entry and keeps the alternatives in the menu", () => {
  const file = {
    workspace_id: "studio",
    conversation_id: "brief",
    state: "complete",
    sender: { kind: "owner" },
    parts: [{ type: "file", file_id: "cv" }],
  };
  state.messages = [
    { ...file, workspace_id: "other" },
    { ...file, conversation_id: "other" },
    { ...file, state: "failed" },
  ];
  expect(desktop().showResults).toBe(false);
  state.messages.push(file);
  expect(desktop().showResults).toBe(true);
  state.denied.add("messages.list");
  expect(desktop().showResults).toBe(false);
  state.denied.clear();
  state.data = {
    "plans.list": [{ id: "week", conversation_id: "brief" }],
    "options.list": [{ conversation_id: "brief" }],
  };
  const { html, items, showResults } = desktop();
  expect(html.match(/<button\b/g)).toHaveLength(1);
  expect(html).toContain(">Plan<");
  expect(html).not.toContain("Ways to earn");
  expect(JSON.stringify(items)).toContain("Ways to earn");
  expect(showResults).toBe(false);
  expect(state.open).not.toHaveBeenCalled();
});
