import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Comment, Dashboard, DashboardRevision } from "@/contracts";
import { prefs } from "@/kit/prefs";
import { Comments } from "@/features/dashboards/notes";
import { Document, dispatch, type Element } from "./fake-dom";

type Field = { onChange: (e: { target: { value: string } }) => void; value: string };
const { world } = vi.hoisted(() => ({
  world: {
    owner: true,
    may: new Set<string>(),
    answers: new Map<string, unknown>(),
    sent: [] as [string, unknown][],
    call: vi.fn(),
    confirm: vi.fn(),
    field: undefined as unknown as Field,
    choose: undefined as unknown as (v: string) => void,
  },
}));

vi.mock("@/engine", () => ({
  asError: (e: unknown) => e,
  useHas: () => true,
  useCall: () => world.call,
  useOp: (op: string) => ({
    data: world.answers.get(op),
    refetch: async () => ({ data: world.answers.get(op) }),
  }),
  useAction: (op: string, opts: { onSuccess?: (v: unknown) => void } = {}) => ({
    reset: () => {},
    mutate: (input: unknown) => {
      world.sent.push([op, input]);
      opts.onSuccess?.(world.answers.get(op));
    },
  }),
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => world.owner,
  useMay: (op: string) => world.may.has(op),
  useCan: () => (op: string) => world.may.has(op),
}));
vi.mock("@/kit", () => {
  type Any = Record<string, never> & { children?: React.ReactNode };
  const Box = ({ children }: Any) => <div>{children}</div>;
  return {
    confirm: world.confirm,
    toast: vi.fn(),
    Button: ({ children, onClick, disabled, why, busy }: Any) => (
      <button disabled={!!(disabled || why || busy)} onClick={onClick}>
        {children}
      </button>
    ),
    Checkbox: ({ label, checked, onChange }: Any) => (
      <button onClick={() => (onChange as unknown as (on: boolean) => void)(!checked)}>{label}</button>
    ),
    Dialog: ({ title, about, children, actions }: Any) => (
      <div>
        <h1>{title}</h1>
        <p>{about}</p>
        {children}
        {actions}
      </div>
    ),
    Row: ({ title, sub, children }: Any) => (
      <li>
        {title}
        {sub}
        {children}
      </li>
    ),
    Load: ({ query, children }: { query: { data?: unknown }; children: (v: unknown) => React.ReactNode }) =>
      query.data === undefined ? null : children(query.data),
    Select: ({ onChange }: { onChange: (v: string) => void }) => {
      world.choose = onChange;
      return null;
    },
    Textarea: (props: Field) => {
      world.field = props;
      return null;
    },
    List: Box,
    Field: Box,
    ErrorNote: ({ error }: { error: { message: string; recovery?: string } }) => (
      <p>
        {error.message} {error.recovery}
      </p>
    ),
    Time: () => null,
  };
});

const board = {
  id: "dsh",
  title: "Week",
  version: 3,
  published: false,
  created_by: "owner",
  created_at: 1,
  updated_at: 1,
  pages: [
    {
      id: "plan",
      title: "Plan",
      widgets: [
        {
          id: "oven",
          kind: "text",
          title: "Oven",
          options: { text: "Heat at six" },
          layout: { x: 0, y: 0, w: 6, h: 3 },
        },
      ],
    },
  ],
} satisfies Dashboard;
const comment: Comment = {
  id: "cmt",
  widget_id: "oven",
  text: "Say seven",
  actor: "owner",
  at: 1,
  version: 3,
  section: "Oven",
  state: "open",
  stamp: 4,
  current: true,
  may_resolve: true,
};
const revision: DashboardRevision = {
  id: "rvs",
  comment_id: "cmt",
  base_version: 3,
  state: "ready",
  at: 1,
  current: true,
  changes: [{ widget_id: "oven", card: "Oven", field: "title", before: "Oven", after: "Ovens" }],
};

let page: Document;
let host: Element;
let root: Root;
const render = (d: Dashboard = board, widget?: string) =>
  act(async () => root.render(<Comments d={d} widget={widget} close={() => {}} />));
const button = (name: string) =>
  host.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0] as Element | undefined;
const click = async (name: string) => {
  const found = button(name);
  if (!found) throw new Error(`No button ${name} in ${host.textContent}`);
  await act(async () => void dispatch(host, found, "click"));
};
const type = (value: string) => act(async () => world.field.onChange({ target: { value } }));

beforeEach(async () => {
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document: page, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = page.createElement("div");
  page.body.appendChild(host);
  root = createRoot(host as never);
  world.owner = true;
  world.may = new Set([
    "agents.ask",
    "dashboards.save",
    "dashboards.comments",
    "dashboards.comment",
    "dashboards.comment_resolve",
  ]);
  world.sent = [];
  world.answers = new Map<string, unknown>([["dashboards.comments", [comment]]]);
  world.call.mockReset();
  world.confirm.mockReset().mockResolvedValue(true);
});
afterEach(async () => {
  prefs.set((p) => ({ ...p, language: "en" }));
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

it("posts on the chosen card and the version that was on screen", async () => {
  await render();
  expect(host.textContent).toContain("You · Oven · Version 3");
  await act(async () => world.choose("oven"));
  await type("Too early");
  await click("Comment");
  expect(world.sent).toEqual([
    ["dashboards.comment", { id: "dsh", text: "Too early", widget: "oven", version: 3 }],
  ]);
});

it("keeps the words but does not post them on a version nobody looked at", async () => {
  await render();
  await type("Too early");
  await render({ ...board, version: 4 });
  expect(world.field.value).toBe("Too early");
  await click("Comment");
  expect(world.sent).toEqual([]);
  await click("Comment on version 4");
  await click("Comment");
  expect(world.sent).toEqual([
    ["dashboards.comment", { id: "dsh", text: "Too early", widget: null, version: 4 }],
  ]);
});

it("offers a teammate only what they wrote, and nothing about drafts", async () => {
  world.owner = false;
  world.answers.set("dashboards.comments", [
    { ...comment, may_resolve: false },
    { ...comment, id: "mine", text: "Mine", actor: "person:phone", stamp: 0 },
  ]);
  await render();
  expect(host.textContent).toContain("The owner · Oven");
  expect(host.find((e) => e.textContent === "Resolve" && e.tagName === "BUTTON")).toHaveLength(1);
  expect(button("Draft a revision")).toBeUndefined();
  await click("Resolve");
  expect(world.sent).toEqual([
    ["dashboards.comment_resolve", { id: "dsh", comment: "mine", resolved: true, stamp: 0, draft: null }],
  ]);
});

it("sends the seen stamp and draft, and asks before a draft is lost", async () => {
  world.answers.set("dashboards.comments", [{ ...comment, draft: "rvs" }]);
  await render();
  world.confirm.mockResolvedValueOnce(false);
  await click("Resolve");
  expect(world.sent).toEqual([]);
  await click("Resolve");
  expect(world.sent).toEqual([
    ["dashboards.comment_resolve", { id: "dsh", comment: "cmt", resolved: true, stamp: 4, draft: "rvs" }],
  ]);
});

it("folds resolved comments away and can open one again", async () => {
  world.answers.set("dashboards.comments", [{ ...comment, state: "resolved", published_version: 5 }]);
  await render();
  expect(host.textContent).toContain("No open comments");
  await click("Show resolved comments (1)");
  expect(host.textContent).toContain("Published as version 5");
  expect(button("Draft a revision")).toBeUndefined();
  await click("Reopen");
  expect(world.sent[0]![1]).toMatchObject({ resolved: false, stamp: 4 });
});

it("does not draft from a comment whose card has changed", async () => {
  world.answers.set("dashboards.comments", [{ ...comment, current: false }]);
  await render();
  expect(host.textContent).toContain("Changed since this comment");
  expect(button("Draft a revision")).toBeUndefined();
});

it("saves accepted suggestions as a draft and never as the dashboard", async () => {
  world.call.mockImplementation(async (op: string) => {
    if (op === "dashboards.get") return board;
    if (op === "dashboards.comments") return [comment];
    if (op === "agents.ask") return { data: { changes: [{ card: 1, field: "title", value: "Ovens" }] } };
    return revision;
  });
  await render();
  await click("Draft a revision");
  expect(host.textContent).toContain("Say seven");
  await click("Review request");
  await click("Ask AI");
  await click("Title · Oven");
  await click("Save draft (1)");
  const [op, input] = world.call.mock.calls.at(-1)!;
  expect(op).toBe("dashboards.revision_draft");
  expect(input).toMatchObject({ id: "dsh", comment: "cmt", stamp: 4, version: 3 });
  expect(input.pages[0].widgets[0].title).toBe("Ovens");
  expect(world.call.mock.calls.map((c) => c[0])).not.toContain("dashboards.save");
  expect(world.sent).toEqual([]);
});

it("shows every change and publishes in a step of its own", async () => {
  world.answers.set("dashboards.comments", [{ ...comment, draft: "rvs" }]);
  world.answers.set("dashboards.revision", revision);
  world.answers.set("dashboards.revision_publish", { ...board, version: 4 });
  await render();
  await click("Review draft");
  expect(host.textContent).toContain("Title · Oven");
  expect(host.textContent).toContain("Ovens");
  expect(world.sent).toEqual([]);
  await click("Publish to dashboard");
  expect(world.sent).toEqual([["dashboards.revision_publish", { id: "dsh", revision: "rvs" }]]);
});

it("cannot publish a draft the dashboard has moved past, only discard it", async () => {
  world.answers.set("dashboards.comments", [{ ...comment, draft: "rvs" }]);
  world.answers.set("dashboards.revision", revision);
  await render();
  await click("Review draft");
  await render({ ...board, version: 4 });
  expect(host.textContent).toContain("cannot be published");
  await click("Publish to dashboard");
  expect(world.sent).toEqual([]);
  await click("Discard draft");
  expect(world.sent).toEqual([["dashboards.revision_discard", { id: "dsh", revision: "rvs" }]]);
});

const scope = {
  id: "dsh",
  page: "plan",
  version: 3,
  stamp: 4,
  comment: "cmt",
  cards: ["oven"],
  notes: false,
  request: "Use a plural",
};
const asked = { id: "first", scope, agent_id: "maker", at: 2, state: "working", left_out: 0 };
const preview = {
  agent_id: "maker",
  instructions: "Engine instructions",
  content: "the exact brief",
  context: {
    request: "Use a plural",
    cards: [{ card: 1, title: "Oven", kind: "text", height: 3, width: 6, change_chart: false }],
    comments: [{ card: 1, text: "Say seven" }],
  },
};
function origin() {
  world.answers.set("dashboards.page_routines", [
    { page: "plan", origin: { agent_id: "maker", conversation_id: "chat" }, routines: [] },
  ]);
  world.answers.set("agents.list", [{ id: "maker", name: "Baker" }]);
  world.answers.set("conversations.get", { id: "chat", title: "Morning shift" });
}

it("only offers the original agent on its own page and to the owner", async () => {
  await render();
  expect(button("Ask the original agent")).toBeUndefined();
  world.answers.set("dashboards.page_routines", [{ page: "other", origin: { agent_id: "elsewhere" } }]);
  await render();
  expect(button("Ask the original agent")).toBeUndefined();
  origin();
  world.owner = false;
  world.answers.set("dashboards.comments", [{ ...comment, request: asked }]);
  await render();
  expect(host.textContent).not.toContain("original agent");
  expect(button("Stop request")).toBeUndefined();
  expect(world.call).not.toHaveBeenCalled();
});

it("shows the engine's exact preview and binds the send to the reviewed choices", async () => {
  origin();
  world.call.mockResolvedValueOnce(preview).mockResolvedValueOnce(asked);
  await render();
  await click("Ask the original agent");
  await type("Use a plural");
  await click("Review request");
  expect(world.call.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["dashboards.revision_brief", scope],
  ]);
  expect(host.textContent).toContain("Original agent · Baker");
  expect(host.textContent).toContain("Original chat · Morning shift");
  expect(host.textContent).toContain(preview.instructions);
  expect(host.textContent).toContain(JSON.stringify(preview.context, null, 2));
  expect(host.textContent).not.toContain("Heat at six");
  expect(button("Ask AI")).toBeUndefined();
  await click("Request draft");
  expect(world.call.mock.calls[1]?.slice(0, 2)).toEqual([
    "dashboards.revision_ask",
    { scope, content: preview.content, after: null },
  ]);
  expect(world.sent).toEqual([]);
});

it("rejects a stale preview and never reuses it after editing or a failed send", async () => {
  origin();
  world.call
    .mockResolvedValueOnce(preview)
    .mockResolvedValueOnce({ ...preview, content: "new brief" })
    .mockRejectedValueOnce({ code: "conflict", message: "Changed on another screen." });
  await render();
  await click("Ask the original agent");
  await click("Review request");
  await click("Edit request");
  await type("Use a plural");
  await click("Include text from selected notes");
  await click("Review request");
  await click("Request draft");
  expect(world.call.mock.calls[2]?.[1]).toMatchObject({ scope: { notes: true }, content: "new brief" });
  expect(host.textContent).toContain("Changed on another screen.");
  expect(button("Request draft")).toBeUndefined();
  world.call.mockResolvedValueOnce(preview);
  await click("Review request");
  await render({ ...board, version: 4 });
  await click("Request draft");
  expect(world.call).toHaveBeenCalledTimes(4);
  expect(host.textContent).toContain("changed");
});

it("shows a pending request, protects it on resolve, and stops just that request", async () => {
  origin();
  world.answers.set("dashboards.comments", [{ ...comment, request: asked }]);
  await render();
  expect(host.textContent).toContain("working on a draft");
  expect(button("Draft a revision")).toBeUndefined();
  expect(button("Ask the original agent again")).toBeUndefined();
  world.confirm.mockResolvedValueOnce(false);
  await click("Resolve");
  expect(world.sent).toEqual([]);
  await click("Stop request");
  expect(world.sent).toEqual([["dashboards.revision_stop", { id: "dsh", request: "first" }]]);
  world.answers.set("dashboards.comments", [{ ...comment, request: { ...asked, state: "stopped" } }]);
  await render();
  expect(host.textContent).toContain("Request stopped");
  expect(button("Ask the original agent again")).toBeDefined();
});

it("retries after failure with a new preview and the previous request ID", async () => {
  origin();
  world.answers.set("dashboards.comments", [
    {
      ...comment,
      request: { ...asked, state: "failed", problem: { message: "No draft.", recovery: "Be specific." } },
    },
  ]);
  world.call.mockResolvedValueOnce(preview).mockResolvedValueOnce({ ...asked, id: "next" });
  await render();
  expect(host.textContent).toContain("No draft. Be specific.");
  await click("Ask the original agent again");
  expect(world.field.value).toBe("Use a plural");
  await click("Review request");
  await click("Request draft");
  expect(world.call.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["dashboards.revision_brief", scope],
    ["dashboards.revision_ask", { scope, content: preview.content, after: "first" }],
  ]);
});

function readyDraft(extraNote = false) {
  const request = { ...asked, state: "ready", left_out: 1 };
  const note = { widget_id: "new", card: "Next steps", field: "add_note", before: "", after: "Open up." };
  world.answers.set("dashboards.comments", [{ ...comment, request, draft: revision.id }]);
  const draft = { ...revision, request, changes: extraNote ? [...revision.changes, note] : revision.changes };
  world.answers.set("dashboards.revision", draft);
  return draft;
}

it("keeps only checked changes as another draft and never silently publishes", async () => {
  readyDraft(true);
  await render();
  await click("Review draft");
  expect(host.textContent).toContain("One suggestion could not be used.");
  expect(button("Publish to dashboard")).toBeUndefined();
  await click("Save draft (0)");
  expect(world.sent).toEqual([]);
  await click("Title · Oven");
  await click("Save draft (1)");
  expect(world.sent).toHaveLength(1);
  expect(world.sent[0]?.[0]).toBe("dashboards.revision_draft");
  expect(world.sent[0]?.[1]).toEqual({
    id: board.id,
    comment: comment.id,
    version: 3,
    stamp: 4,
    pages: [{ ...board.pages[0], widgets: [{ ...board.pages[0]!.widgets[0], title: "Ovens" }] }],
  });
});

it("keeps rejection separate from publication in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  readyDraft();
  await render();
  await click("मसौदा देखें");
  expect(host.textContent).toContain("पेज बनाने वाले एजेंट का मसौदा");
  await click("मसौदा हटाएँ");
  expect(world.sent).toEqual([["dashboards.revision_discard", { id: board.id, revision: revision.id }]]);
});

it("refuses to replace a draft discarded on another screen during selection", async () => {
  const draft = readyDraft(true);
  await render();
  await click("Review draft");
  await click("Title · Oven");
  world.answers.set("dashboards.revision", { ...draft, current: false, state: "discarded" });
  await click("Save draft (1)");
  expect(world.sent).toEqual([]);
});

it("requires an explicit publish even if every suggestion is selected", async () => {
  readyDraft();
  world.answers.set("dashboards.revision_publish", { ...board, version: 4 });
  await render();
  await click("Review draft");
  await click("Title · Oven");
  expect(world.sent).toEqual([]);
  await click("Publish to dashboard");
  expect(world.sent).toEqual([["dashboards.revision_publish", { id: board.id, revision: revision.id }]]);
});
