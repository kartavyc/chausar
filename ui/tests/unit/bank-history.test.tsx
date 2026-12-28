import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { BankLine, Transition } from "@/contracts";
import { Bank } from "@/features/money/bank";
import { Document, dispatch } from "./fake-dom";

const { session, readHistory, openPanel } = vi.hoisted(() => ({
  session: { owner: true, workspace: "ws_fixture" },
  readHistory: vi.fn(),
  openPanel: vi.fn(),
}));

const old = `paym_${"1".repeat(32)}`;
const older = `paym_${"2".repeat(32)}`;
const current = `paym_${"3".repeat(32)}`;
const line: BankLine = {
  id: "bnk_fixture",
  on_date: "2026-01-06",
  amount_minor: 2500,
  currency: "INR",
  description: "Transfer",
  reference: "TEST-25",
  state: "matched",
  payment_id: current,
  source: "owner_csv",
};
const release: Transition = {
  entity_id: line.id,
  machine: "bank_line",
  event: "unmatch",
  from: "matched",
  to: "unmatched",
  reason: old,
  actor: "owner",
  at: Date.UTC(2026, 0, 9),
};

vi.mock("@/engine", () => ({
  useAction: () => ({}),
  useCurrentServer: () => ({ id: "server_fixture" }),
  useHas: () => true,
  useWorkspace: () => ({ id: session.workspace, timezone: "Asia/Kolkata" }),
  useOp: (op: string, input: unknown, options: unknown) =>
    op === "activity.states" ? readHistory(input, options) : { data: [line] },
}));
vi.mock("@/shell/role", () => ({ useOwner: () => session.owner }));
vi.mock("@/shell/panel", () => ({ openPanel }));
vi.mock("@/features/money/bank-match", () => ({
  BankMatch: () => null,
  statementSource: () => "Owner CSV",
}));
vi.mock("@/kit", () => ({
  Button: ({
    kind: _kind,
    size: _size,
    children,
    ...props
  }: ComponentProps<"button"> & {
    kind?: string;
    size?: string;
  }) => <button {...props}>{children}</button>,
  Dialog: ({
    title,
    about,
    children,
    actions,
  }: {
    title: string;
    about: string;
    children: ReactNode;
    actions: ReactNode;
  }) => (
    <div role="dialog" aria-label={title}>
      {about}
      {children}
      {actions}
    </div>
  ),
  Empty: () => null,
  ErrorNote: ({ error, onRetry }: { error: Error; onRetry: () => void }) => (
    <div role="alert">
      {error.message}
      <button onClick={onRetry}>Try again</button>
    </div>
  ),
  Load: ({ query, children }: { query: { data: unknown }; children: (data: unknown) => ReactNode }) =>
    children(query.data),
  Section: ({ children }: { children: ReactNode }) => children,
  Segmented: () => null,
  StateLabel: () => null,
  Table: ({
    rows,
    columns,
    onOpen,
  }: {
    rows: BankLine[];
    columns: { id: string; cell: (row: BankLine) => ReactNode }[];
    onOpen: (row: BankLine) => void;
  }) =>
    rows.map((r) => (
      <div key={r.id}>
        <button onClick={() => onOpen(r)}>Open current match</button>
        {columns.map((column) => (
          <div key={column.id}>{column.cell(r)}</div>
        ))}
      </div>
    )),
  date: () => "6 Jan 2026",
  full: (at: number) => new Date(at).toISOString().slice(0, 10),
  money: () => "₹25",
}));

let dom: Document;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  dom.defaultView = window;
  root = createRoot(dom.body as never);
  Object.assign(session, { workspace: "ws_fixture", owner: true });
  openPanel.mockReset();
  readHistory.mockReset().mockReturnValue({ data: [] });
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

const render = () => act(async () => root.render(<Bank />));
const dialog = () => dom.body.find((el) => el.getAttribute("role") === "dialog")[0];
const button = (text: string) => dom.body.find((el) => el.tagName === "BUTTON" && el.textContent === text)[0];
async function click(text: string) {
  const el = button(text);
  expect(el, text).toBeDefined();
  await act(async () => dispatch(dom.body, el!, "click"));
}

it("opens each historical payment independently of a later match and displays only the reversal dates", async () => {
  readHistory.mockReturnValue({
    data: [
      { ...release, reason: older, at: Date.UTC(2026, 0, 8) },
      release,
      { ...release, event: "match", reason: current },
      { ...release, entity_id: "bnk_elsewhere", reason: current },
      { ...release, machine: "payment", reason: current },
      { ...release, reason: "erased-fixture@example.test" },
    ],
  });
  await render();
  expect(readHistory).not.toHaveBeenCalled();
  await click("Open current match");
  expect(openPanel).toHaveBeenLastCalledWith("doc", current);
  await click("Reversal history");
  expect(readHistory).toHaveBeenLastCalledWith({ id: line.id }, { topics: ["money", "privacy"] });
  expect(dialog()!.textContent).toContain("₹25");
  expect(dialog()!.textContent).toContain("Payment reversed on 2026-01-09");
  expect(dialog()!.textContent).toContain("Payment reversed on 2026-01-08");
  expect(dialog()!.textContent).not.toMatch(/paym_|example\.test|TEST-25|Transfer/);
  await click("Payment reversed on 2026-01-09");
  expect(openPanel).toHaveBeenLastCalledWith("doc", old);
  expect(dialog()).toBeUndefined();
  await click("Reversal history");
  await click("Payment reversed on 2026-01-08");
  expect(openPanel).toHaveBeenLastCalledWith("doc", older);
});

it("closes on a workspace switch or loss of owner access and hides the action for teammates", async () => {
  await render();
  await click("Reversal history");
  expect(dialog()!.textContent).toContain("No earlier matches were released by a reversal.");
  session.workspace = "ws_other";
  await render();
  expect(dialog()).toBeUndefined();
  await click("Reversal history");
  readHistory.mockClear();
  session.owner = false;
  await render();
  expect(dialog()).toBeUndefined();
  expect(button("Reversal history")).toBeUndefined();
  expect(readHistory).not.toHaveBeenCalled();
});

it("hides stale links after a failed read and can retry", async () => {
  const refetch = vi.fn();
  readHistory.mockReturnValue({ data: [release], error: new Error("Read failed"), refetch });
  await render();
  await click("Reversal history");
  expect(dialog()!.textContent).toContain("Read failed");
  expect(button("Payment reversed on 2026-01-09")).toBeUndefined();
  await click("Try again");
  expect(refetch).toHaveBeenCalledOnce();
});
