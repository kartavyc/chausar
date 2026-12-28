import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Comment, Dashboard, DashboardRevision } from "@/contracts";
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
  useOp: (op: string) => ({ data: world.answers.get(op), refetch: vi.fn() }),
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
    ErrorNote: () => <p>Error</p>,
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
