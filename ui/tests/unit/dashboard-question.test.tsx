import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Question } from "@/features/dashboards/present";
import { prefs } from "@/kit/prefs";
import type { Dashboard } from "@/contracts";
import { Document, dispatch, type Element } from "./fake-dom";

const world = vi.hoisted(() => ({
  binding: "initial",
  may: true,
  changed: (_value: string) => {},
  send: vi.fn(),
}));
vi.mock("@/engine", () => ({
  useHasAll: () => true,
  useEvents: () => {},
  useOp: () => ({
    data: {
      binding: world.binding,
      agent: "Ira",
      page_title: "Totals",
      group: true,
      chat: "Paper",
      conversation_id: "cnv_paper",
    },
  }),
  useAction: (op: string) => ({ reset: () => {}, mutate: (input: unknown) => world.send(op, input) }),
}));
vi.mock("@/shell/role", () => ({ useMay: () => world.may }));
vi.mock("@/shell/layout", () => ({ useNarrow: () => false }));
vi.mock("@/shell/router", () => ({ Link: ({ children }: { children: string }) => <span>{children}</span> }));
vi.mock("@/features/dashboards/pinned", () => ({ isPin: (w: { id: string }) => w.id === "pin" }));
vi.mock("@/features/dashboards/widget", () => ({ Widget: () => null }));
vi.mock("@/features/dashboards/report-view", () => ({ ReportView: () => null }));
vi.mock("@/features/dashboards/board-data", () => ({ useBoardData: () => null }));
vi.mock("@/kit", () => {
  type Props = {
    children?: React.ReactNode;
    label: string;
    checked: boolean;
    disabled: boolean;
    onClick: () => void;
    onChange: (v: boolean) => void;
  };
  return {
    Button: ({ children, disabled, onClick }: Props) => (
      <button disabled={disabled} onClick={onClick}>
        {children}
      </button>
    ),
    IconButton: ({ label, onClick }: Props) => <button onClick={onClick}>{label}</button>,
    Field: ({ children }: Props) => <div>{children}</div>,
    Dialog: ({ children, actions }: Props & { actions: React.ReactNode }) => (
      <div>
        {children}
        {actions}
      </div>
    ),
    Checkbox: ({ label, onChange, checked }: Props) => (
      <button onClick={() => onChange(!checked)}>{label}</button>
    ),
    Textarea: ({ onChange }: { onChange: (e: { target: { value: string } }) => void }) => {
      world.changed = (value) => onChange({ target: { value } });
      return null;
    },
    Time: () => null,
  };
});

const page = {
  id: "here",
  title: "Totals",
  widgets: [
    { id: "count", kind: "stat", title: "New orders" },
    { id: "note", kind: "text", title: "Private note", options: { text: "Staff schedule" } },
    { id: "pin", kind: "stat", title: "Pinned detail" },
    { id: "list", kind: "records", title: "Customer names" },
  ],
};
const d = {
  id: "dsh",
  version: 3,
  title: "Week",
  created_by: "owner",
  published: false,
  created_at: 1,
  updated_at: 1,
  pages: [page],
} satisfies Dashboard;
let root: Root;
let host: Element;
const render = (total = 7) =>
  act(async () =>
    root.render(
      <Question
        d={d}
        page={page}
        at={1}
        data={{ count: { total, rows: [{ name: "Private name" }] }, pin: { total: 90 }, list: { total: 80 } }}
      />,
    ),
  );
async function click(name: string) {
  const button = host.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0];
  if (!button) throw new Error(host.textContent);
  await act(async () => void dispatch(host, button, "click"));
}
beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  world.binding = "initial";
  world.may = true;
  world.send.mockReset();
});
afterEach(async () => {
  prefs.set((p) => ({ ...p, language: "en" }));
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});
it("freezes only the displayed totals, leaves sharing off and never substitutes a new audience", async () => {
  await render();
  await click("Ask about this page");
  expect(host.textContent).toContain("group chat “Paper”");
  expect(host.textContent).not.toMatch(/Private|Pinned detail|Customer names|Staff schedule/);
  await act(async () => world.changed("What changed?"));
  await click("Ask");
  expect(world.send).toHaveBeenCalledWith("dashboards.page_ask", {
    target: { id: "dsh", page: "here", version: 3 },
    binding: "initial",
    key: expect.any(String),
    question: "What changed?",
    figures: null,
  });
  await render(33);
  await click("Include the figures shown above");
  await click("Ask");
  const withFigures = world.send.mock.calls[1]![1];
  expect(JSON.parse(withFigures.figures)).toEqual([{ title: "New orders", value: "7" }]);
  expect(withFigures.key).not.toBe(world.send.mock.calls[0]![1].key);
  world.binding = "different";
  await render();
  expect(host.textContent).toContain("Reopen the page");
  expect(host.textContent).not.toContain("Paper");
  await click("Ask");
  expect(world.send).toHaveBeenCalledTimes(2);
});
it("hides the action without write access and explains the audience in Hindi", async () => {
  world.may = false;
  await render();
  expect(host.textContent).toBe("");
  world.may = true;
  prefs.set((p) => ({ ...p, language: "hi" }));
  await render();
  await click("इस पेज के बारे में पूछें");
  expect(host.textContent).toContain("ग्रुप चैट “Paper”");
  expect(host.textContent).toContain("ऊपर दिखाए गए आँकड़े साथ भेजें");
});
