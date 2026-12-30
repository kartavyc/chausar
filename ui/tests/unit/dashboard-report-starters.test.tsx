import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Dashboard, Query, Run, Summary, ThreadRow } from "@/contracts";
import { reportTopic, toolsFor, supportsReport } from "@/features/dashboards/report-assistant";
import { ReportEditor } from "@/features/dashboards/report-editor";
import { candidates, inboxLines, withInbox } from "@/features/dashboards/report-inbox";
import { ReportRequests } from "@/features/dashboards/report-requests";
import { moneyBlock } from "@/features/dashboards/report-money";
import { moneyCopy, moneyEvidence } from "@/features/dashboards/report-sources";
import { outlineFor, requestFor, starter, topics, workspaceDay } from "@/features/dashboards/report-starters";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const state = vi.hoisted(() => ({
  go: vi.fn(),
  call: vi.fn(),
  offer: vi.fn(),
  open: vi.fn(),
  read: vi.fn(),
  denied: new Set<string>(),
  change: new Map<number, (text: string) => void>(),
}));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "shop", timezone: "Asia/Kolkata" }),
  useHasAll: () => true,
  useStatus: () => ({ state: "online" }),
  useCall: () => state.call,
  asError: (error: Error) => error,
  useOp: (op: string, input: Query, options: { enabled?: boolean }) =>
    options.enabled === false ? {} : state.read(op, input),
}));
vi.mock("@/shell/role", () => ({ useCan: () => (op: string) => !state.denied.has(op) }));
vi.mock("@/shell/panel", () => ({ canOpen: () => true, openPanel: state.open }));
vi.mock("@/shell/router", () => ({ go: state.go }));
vi.mock("@/features/chat/draft-offer", () => ({ useOfferDraft: () => state.offer }));
vi.mock("@/features/money/figures", () => ({
  FigureLink: ({ f }: { f: { ids: string[] } }) => <button>{f.ids.join(", ")}</button>,
}));
vi.mock("@/features/dashboards/report-view", () => ({ ReportFrame: () => <div>Preview</div> }));
vi.mock("@/kit", async () => ({
  ...(await import("@/kit/format")),
  cx: () => "",
  SearchField: ({ onChange }: { onChange: (v: string) => void }) => {
    state.change.set(1, onChange);
    return null;
  },
  Menu: ({ trigger }: { trigger: ReactNode }) => trigger,
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Input: ({ value, onChange }: ComponentProps<"input">) => {
    state.change.set(0, (value) => onChange!({ target: { value } } as never));
    return <span>{value}</span>;
  },
  Select: () => null,
  Checkbox: ({
    checked,
    label,
    onChange,
  }: {
    checked: boolean;
    label: string;
    onChange: (v: boolean) => void;
  }) => <button onClick={() => onChange(!checked)}>{label}</button>,
  Segmented: () => null,
  toast: vi.fn(),
  Button: ({ children, why, onClick }: ComponentProps<"button"> & { why?: string }) => (
    <button disabled={!!why} onClick={onClick}>
      {children}
    </button>
  ),
  Field: ({ children, label }: { children: ReactNode; label: string }) => (
    <label>
      {label}
      {children}
    </label>
  ),
  Textarea: ({ value, rows, onChange }: ComponentProps<"textarea">) => {
    state.change.set(rows ?? 3, (value) => onChange!({ target: { value } } as never));
    return <span>{value}</span>;
  },
  ErrorNote: ({ error }: { error: Error }) => <p>{error.message}</p>,
  StateLabel: ({ state }: { state: string }) => <span>{state}</span>,
}));

const summary = {
  from: "2026-12-01",
  to: "2026-12-30",
  received: {
    INR: { minor: 255075, currency: "INR", ids: ["payment-a", "payment-b"] },
    JPY: { minor: 340, currency: "JPY", ids: ["payment-c"] },
  },
  expenses: {},
  outstanding: {},
  billed: {},
  credited: {},
  refunded: {},
  tds: {},
  earned: {},
  profit: {},
} satisfies Summary;
let host: Element;
let root: Root;
const render = () => act(async () => root.render(<ReportRequests />));
async function click(label: string) {
  const button = host.find((x) => x.tagName === "BUTTON" && x.textContent.includes(label))[0];
  if (!button) throw new Error(host.textContent);
  await act(async () => void dispatch(host, button, "click"));
}
beforeEach(() => {
  vi.clearAllMocks();
  state.denied.clear();
  state.change.clear();
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  state.read.mockImplementation((op: string, input: Query) => {
    if (op === "money.summary") return { data: summary };
    if (op === "tasks.board") return { data: { tasks: [], more: false } };
    if (op !== "objects.query") throw new Error(op);
    return {
      data: {
        total: 1,
        rows: [
          {
            id: "record1",
            type: input.type,
            title: "Private supplier terms",
            workspace_id: "shop",
            updated_at: Date.UTC(2026, 11, 30),
            fields: { due_on: "2026-12-30" },
          },
        ],
      },
    };
  });
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("keeps separate edits, checks the selected record and only offers the owner’s text to chat", async () => {
  await render();
  expect(state.read).not.toHaveBeenCalled();
  await click("Meeting briefing");
  await click("Open as draft");
  expect(state.offer).not.toHaveBeenCalled();
  await act(async () => state.change.get(2)!("Workshop on Thursday"));
  await act(async () => state.change.get(5)!("Check the delivery date."));
  await click("Plan my day");
  expect(host.textContent).not.toContain("Workshop on Thursday");
  expect(state.read).toHaveBeenCalledWith(
    "objects.query",
    expect.objectContaining({
      type: "appointment",
      where: expect.arrayContaining([{ field: "starts_at", op: "within_days", value: { next: 0 } }]),
    }),
  );
  await click("Business figures");
  expect(host.textContent).toContain("payment-a, payment-b");
  await click("Status update");
  expect(host.textContent).toContain("No matching tasks");
  await click("Deep research");
  await act(async () => state.change.get(1)!("supplier"));
  expect(state.read).toHaveBeenLastCalledWith(
    "objects.query",
    expect.objectContaining({ type: "evidence", search: "supplier", limit: 4 }),
  );
  await click("Private supplier terms");
  expect(state.open).toHaveBeenCalledWith("entry", "record1");
  expect(state.offer).not.toHaveBeenCalled();
  expect(state.go).not.toHaveBeenCalled();
  await click("Meeting briefing");
  await click("Open as draft");
  expect(state.offer).toHaveBeenCalledExactlyOnceWith("Workshop on Thursday\n\nCheck the delivery date.");
  expect(state.go).toHaveBeenCalledExactlyOnceWith("/chat/new");
});

it("withholds unavailable sources and never treats a failed refresh as an empty result", async () => {
  state.denied.add("messages.send");
  await render();
  expect(host.textContent).toBe("");
  state.denied.clear();
  state.denied.add("objects.get");
  await render();
  await click("Business figures");
  expect(host.textContent).toContain("aren’t available");
  expect(state.read).not.toHaveBeenCalled();
  state.denied.clear();
  state.read.mockReturnValue({ data: summary, error: new Error("Try again later") });
  await render();
  expect(host.textContent).toContain("Try again later");
  expect(host.textContent).not.toMatch(/payment-a|No matching records/);
});

it("keeps the local editor available without a chat grant and never reads chat sources", async () => {
  state.denied.add("messages.send");
  const boards = [{ id: "local", title: "Print shop" } as Dashboard];
  await act(async () => root.render(<ReportRequests boards={boards} start={vi.fn()} />));
  await click("Plan my day");
  expect(host.textContent).toContain("Write on a dashboard");
  expect(host.textContent).not.toMatch(/Open as draft|Request for your AI/);
  expect(state.read).not.toHaveBeenCalled();
  expect(state.offer).not.toHaveBeenCalled();
});

it("uses the workspace day, keeps currencies separate and never fills missing amounts with zero", () => {
  vi.spyOn(Date, "now").mockReturnValue(Date.parse("2026-12-29T20:00:00Z"));
  expect(workspaceDay("Asia/Kolkata")).toBe("2026-12-30");
  expect(workspaceDay("America/New_York")).toBe("2026-12-29");
  const text = moneyCopy(summary);
  expect(text).toContain("2026-12-01 to 2026-12-30");
  expect(text).toContain("₹2,550.75 INR (Source records · 2)");
  expect(text).toContain("340");
  expect(text).toContain("Expenses · No matching records");
  expect(text).not.toMatch(/payment-|₹0/);
  expect(moneyCopy({ ...summary, received: { INR: { minor: 450, currency: "INR", ids: [] } } })).toContain(
    "Amount unavailable",
  );
});

it.each(["en", "hi"] as const)(
  "provides five distinct dated, sourced requests and unsaved report outlines in %s",
  (language) => {
    prefs.set((p) => ({ ...p, language }));
    const requests = topics.map((topic) => requestFor(topic, "2026-12-30", "Asia/Kolkata"));
    expect(new Set(requests).size).toBe(5);
    for (const topic of topics) {
      const request = requestFor(topic, "2026-12-30", "Asia/Kolkata");
      const report = outlineFor(topic, "2026-12-30");
      expect(request).toContain("2026-12-30");
      expect(request).toContain(language === "hi" ? "लिंक और तारीख" : "original source");
      expect(request).toContain(language === "hi" ? "जो जानकारी नहीं मिली" : "what’s missing");
      expect(request).toContain(language === "hi" ? "अनुमान अलग" : "Separate recorded facts from estimates");
      expect(report.title).toContain(starter(topic).title);
      expect(report.body).toContain(language === "hi" ? "स्रोत, तारीखें" : "Sources, dates");
      expect(report.body).not.toMatch(/https?:|₹/);
      if (language === "hi") expect(report.body + starter(topic).context).not.toMatch(/[a-z]/i);
    }
  },
);

it("switches new outlines until edited, and only saves a dated copy after owner review", async () => {
  const base = {
    id: "board",
    title: "Costs",
    version: 2,
    pages: [{ id: "workshop", title: "Workshop", widgets: [] }],
    published: false,
    created_by: "owner",
    created_at: 1,
    updated_at: 2,
  } satisfies Dashboard;
  const done = vi.fn();
  state.call
    .mockResolvedValueOnce(summary)
    .mockResolvedValueOnce({ html: "<p>Report text</p>" })
    .mockResolvedValueOnce(summary)
    .mockResolvedValueOnce({
      ...base,
      pages: [...base.pages, { id: "report", widgets: [{ kind: "report" }] }],
    });
  await act(async () =>
    root.render(<ReportEditor draft={{ base }} current={base} close={vi.fn()} done={done} />),
  );
  await click("Meeting briefing");
  expect(host.textContent).toContain("Last agreement and open promises");
  await act(async () => state.change.get(0)!("Workshop accounts"));
  await click("Business figures");
  expect(host.textContent).not.toContain("Last agreement");
  await click("Insert these figures");
  expect(host.textContent).toContain("₹2,550.75");
  expect(host.textContent).not.toMatch(/payment-a|Insert these figures|Start with an outline/);
  expect(state.call).not.toHaveBeenCalled();
  await click("Preview report");
  expect(state.call).toHaveBeenNthCalledWith(
    1,
    "money.summary",
    { from: summary.from, to: summary.to },
    expect.any(AbortSignal),
  );
  expect(state.call).toHaveBeenNthCalledWith(
    2,
    "dashboards.report_preview",
    {
      format: "markdown",
      body: expect.stringContaining("2026-12-01 to 2026-12-30"),
    },
    expect.any(AbortSignal),
  );
  await click("Save report");
  expect(state.call).toHaveBeenNthCalledWith(
    3,
    "money.summary",
    { from: summary.from, to: summary.to },
    expect.any(AbortSignal),
  );
  expect(state.call).toHaveBeenLastCalledWith(
    "dashboards.report_save",
    {
      id: "board",
      version: 2,
      title: "Workshop accounts",
      format: "markdown",
      body: state.call.mock.calls[1]![1].body,
      page: undefined,
    },
    expect.any(AbortSignal),
  );
  expect(done).toHaveBeenCalledWith("report");
});

it("keeps findings by source, excludes removed records and leaves unknown answers open", () => {
  const { body } = outlineFor(
    "research",
    "2026-12-30",
    {
      records: [{ key: "sheet-1", text: "Price list\n## [extra](sample) <item> · 2026-12-29" }],
      findings: { "sheet-1": "₹75 per pack", "sheet-2": "Not selected" },
      answers: {
        "Estimates and what they depend on": "A day if stock lasts",
        "What is still missing": "Transport",
      },
    },
    "Asia/Kolkata",
  );
  expect(body).toContain("₹75 per pack · Source · Price list");
  expect(body).toContain("## Estimates and what they depend on\n\nA day if stock lasts");
  expect(body).toContain("## What is still missing\n\nTransport");
  expect(body).toContain("- [ ] Where sources disagree");
  expect(body).not.toMatch(/sheet-1|Not selected|\n## \[extra|<item>|\]\(sample\)/);
});

it("can still use due tasks when record access is missing, without reading other workspaces", async () => {
  state.denied.add("objects.get");
  vi.spyOn(Date, "now").mockReturnValue(Date.parse("2026-12-30T09:00:00+05:30"));
  const due = { state: "todo", updated_at: Date.now(), due_at: Date.parse("2026-12-30T23:59:00+05:30") };
  state.read.mockImplementation((op: string) => {
    if (op !== "tasks.board") throw new Error(op);
    return {
      data: {
        more: true,
        tasks: [
          { ...due, id: "ours", title: "Finish binding", workspace_id: "shop" },
          { ...due, id: "foreign", title: "Other workspace", workspace_id: "elsewhere" },
          { ...due, id: "tomorrow", title: "Later work", workspace_id: "shop", due_at: due.due_at + 60000 },
        ],
      },
    };
  });
  await render();
  await click("Plan my day");
  expect(host.textContent).toContain("Finish binding");
  expect(host.textContent).toContain("Some tasks are not shown");
  expect(host.textContent).toContain("aren’t available");
  expect(host.textContent).not.toMatch(/Other workspace|Later work/);
  await click("Finish binding");
  expect(state.open).toHaveBeenCalledExactlyOnceWith("task", "ours");
  expect(state.offer).not.toHaveBeenCalled();
});

it("offers no Inbox read when the operation is unavailable", async () => {
  state.denied.add("inbox.threads");
  const base = {
    id: "shop-report",
    title: "Print shop",
    version: 1,
    pages: [],
    published: false,
    created_by: "owner",
    created_at: 1,
    updated_at: 1,
  } satisfies Dashboard;
  await act(async () =>
    root.render(
      <ReportEditor draft={{ base, topic: "day" }} current={base} close={vi.fn()} done={vi.fn()} />,
    ),
  );
  expect(host.textContent).toContain("Inbox access is unavailable");
  expect(host.textContent).not.toContain("Check recent Inbox messages");
  expect(state.read.mock.calls.map(([op]) => op)).not.toContain("inbox.threads");
  expect(state.call).not.toHaveBeenCalled();
});

it("uses only direct incoming previews in the workspace and never copies private message details", () => {
  const at = Date.parse("2026-01-04T19:15:00Z");
  const checkedAt = at + 60000;
  const incoming = {
    id: "thread-private",
    workspace_id: "shop",
    state: "open",
    channel: "mail",
    group_chat: false,
    created_at: at,
    updated_at: at,
    last_inbound_at: at,
    last_message_at: at,
    preview_direction: "in",
    subject: "Quote\n# [red](sample)\u202e",
    preview: "Do not copy the body",
    external_thread: "private-ref",
    unread: 1,
    person_name: "Private person",
    has_files: false,
    opted_out: false,
  } satisfies ThreadRow;
  const excluded: Partial<ThreadRow>[] = [
    { workspace_id: "elsewhere" },
    { state: "waiting" },
    { state: "closed" },
    { group_chat: true },
    { opted_out: true },
    { preview_direction: "out" },
    { preview_direction: null },
    { delivery: "uncertain" },
    { last_inbound_at: null },
    { last_message_at: at + 1 },
    { last_inbound_at: at + 90000, last_message_at: at + 90000 },
  ];
  const rows = excluded.map((patch) => ({ ...incoming, ...patch }));
  const ahead = { ...incoming, last_inbound_at: checkedAt + 5000, last_message_at: checkedAt + 5000 };
  expect(candidates([ahead], "shop", "Asia/Kolkata", checkedAt)).toMatchObject([
    { id: "thread-private", at: checkedAt + 5000, older: false },
  ]);
  const messages = candidates([...rows, incoming], "shop", "Asia/Kolkata", checkedAt);
  expect(messages).toHaveLength(1);
  expect(
    candidates([...Array<ThreadRow>(25).fill(rows[0]!), incoming], "shop", "Asia/Kolkata", checkedAt),
  ).toEqual([]);
  const picked = { ...messages[0]!, finding: "See <quote>\n# not a heading", heading: "Inbox evidence" };
  const text = withInbox("## Estimates\n\nTwo days", [picked]);
  expect(text).toContain("## Inbox evidence\n\n- Inbox · Email · Quote");
  expect(text).toContain("5 January 2026");
  expect(text).not.toMatch(/private|body|Private person|\u202e|<quote>|\n# |\]\(sample/);
  expect(withInbox("First\n- Inbox · Old\nLast", [{ ...picked, replace: 1 }])).toBe(
    "First\n" + text.split("\n").at(-1) + "\nLast",
  );
});

it("offers old Inbox lines in either language without guessing from the subject", () => {
  const en = "- Inbox · Email · Quote";
  const hi = "- इनबॉक्स · Gmail · दाम";
  const report = ["# Sales", en, "A note about " + en, "- Inbox items", hi, en].join("\n");
  for (const language of ["en", "hi"] as const) {
    prefs.set((p) => ({ ...p, language }));
    expect(inboxLines(report)).toEqual([
      { value: "1", label: en },
      { value: "4", label: hi },
      { value: "5", label: en },
    ]);
    expect(inboxLines()).toEqual([]);
  }
});

it.each(["hi", "en"] as const)(
  "identifies one complete dated Money block and keeps evidence out of the %s text",
  (language) => {
    prefs.set((p) => ({ ...p, language }));
    const item = moneyEvidence(summary);
    expect(moneyBlock("# Shop\n\n" + item.text + "\n\nAfter")).toBe(item.text);
    expect(moneyBlock(item.text + "\n\n" + item.text)).toBeUndefined();
    expect(moneyBlock(item.text.split("\n").slice(0, -1).join("\n"))).toBeUndefined();
    expect(item.text).not.toContain("payment-a");
    const shuffled = {
      ...summary,
      received: { ...summary.received, INR: { ...summary.received.INR, ids: ["payment-b", "payment-a"] } },
    };
    expect(moneyEvidence(shuffled).proof).toBe(item.proof);
  },
);

it("rejects replacement transactions with the same amounts and count and preserves the draft for review", async () => {
  const base = {
    id: "shop",
    title: "Shop",
    pages: [],
    version: 1,
    created_at: 1,
    updated_at: 1,
    created_by: "owner",
    published: false,
  } satisfies Dashboard;
  const changed = {
    ...summary,
    received: { ...summary.received, INR: { ...summary.received.INR, ids: ["other", "payment-b"] } },
  };
  expect(moneyCopy(changed)).toBe(moneyCopy(summary));
  state.call
    .mockResolvedValueOnce(summary)
    .mockResolvedValueOnce({ html: "<p>Preview</p>" })
    .mockResolvedValueOnce(changed);
  await act(async () =>
    root.render(
      <ReportEditor draft={{ base, topic: "figures" }} current={base} close={vi.fn()} done={vi.fn()} />,
    ),
  );
  await click("Insert these figures");
  await click("Preview report");
  await click("Save report");
  expect(host.textContent).toContain("source records changed");
  expect(host.textContent).toContain("₹2,550.75");
  expect(state.call.mock.calls.map(([op]) => op)).toEqual([
    "money.summary",
    "dashboards.report_preview",
    "money.summary",
  ]);
  state.read.mockReturnValue({ data: changed });
  await click("Check Money figures");
  await click("Replace the figures");
  expect(host.textContent).not.toContain("source records changed");
  state.denied.add("money.summary");
  await act(async () =>
    root.render(
      <ReportEditor draft={{ base, topic: "figures" }} current={base} close={vi.fn()} done={vi.fn()} />,
    ),
  );
  await click("Preview report");
  expect(state.call).toHaveBeenCalledTimes(3);
});

it("reviews a historical copy as new owner text without copying the original agent, page or hidden data", async () => {
  const base = {
    id: "shop",
    title: "Shop",
    pages: [],
    version: 7,
    created_at: 1,
    updated_at: 1,
    created_by: "owner",
    published: false,
  } satisfies Dashboard;
  const page = {
    id: "old",
    title: "Stock",
    widgets: [
      {
        kind: "report",
        title: "Stock",
        options: { author: "agent:old", body: "<p>₹85</p>", format: "html" },
      },
    ],
  };
  const done = vi.fn();
  state.call
    .mockResolvedValueOnce({ html: "<article>₹90</article>", omitted_actions: 1, omitted_styles: 2 })
    .mockResolvedValueOnce({ ...base, pages: [{ ...page, id: "new" }] });
  await act(async () =>
    root.render(
      <ReportEditor
        draft={{ base, copy: { page, version: 3 } }}
        current={base}
        close={vi.fn()}
        done={done}
      />,
    ),
  );
  expect(host.textContent).toContain("Copy of Stock");
  expect(host.textContent).toContain("version 3");
  expect(state.read).not.toHaveBeenCalled();
  await act(async () => state.change.get(3)!("<p>₹90</p>"));
  await click("Preview report");
  expect(host.textContent).toContain("Style settings (2)");
  expect(host.textContent).toContain("Review changes");
  expect(host.textContent).not.toMatch(/₹85|₹90|<p>/);
  expect(state.call).toHaveBeenCalledOnce();
  await click("Save report");
  expect(state.call.mock.calls[1]![1]).toEqual({
    id: "shop",
    version: 7,
    page: undefined,
    title: "Copy of Stock",
    body: "<p>₹90</p>",
    format: "html",
  });
  expect(done).toHaveBeenCalledWith("new");
});

it("keeps the reviewed evidence identity through save and offers only a local replacement", async () => {
  const base = {
    id: "shop",
    title: "Shop",
    pages: [],
    version: 2,
    created_at: 1,
    updated_at: 1,
    created_by: "owner",
    published: false,
  } satisfies Dashboard;
  const evidence = {
    id: "proof-local",
    workspace_id: "shop",
    type: "evidence",
    version: 7,
    archived: false,
    title: "Paper [stock]",
    fields: { captured_at: Date.UTC(2026, 0, 5, 4, 30), url: "https://private.test" },
  };
  const foreign = { ...evidence, workspace_id: "elsewhere", title: "Other business" };
  state.read.mockReturnValue({ data: { rows: [evidence, foreign], total: 2 } });
  const conflict = { code: "conflict", get: (key: string) => (key === "source" ? "research" : undefined) };
  const done = vi.fn();
  state.call
    .mockResolvedValueOnce({ html: "<p>Review</p>" })
    .mockRejectedValueOnce(conflict)
    .mockResolvedValueOnce({ ...evidence, version: 8, title: "New stock" })
    .mockRejectedValueOnce(conflict)
    .mockResolvedValueOnce(foreign)
    .mockResolvedValueOnce({ html: "<p>Review</p>" });
  await act(async () =>
    root.render(
      <ReportEditor draft={{ base, topic: "research" }} current={base} close={vi.fn()} done={done} />,
    ),
  );
  expect(host.textContent).not.toContain("Other business");
  await click("Paper [stock]");
  await click("Preview report");
  const preview = state.call.mock.calls[0]![1];
  expect(preview.research).toEqual([{ id: "proof-local", version: 7 }]);
  expect(preview.body).toContain(
    "Saved evidence · Paper \\[stock\\] · Captured on 2026-01-05 10:00 · Asia/Kolkata",
  );
  expect(preview.body).not.toMatch(/proof-local|private.test/);
  await click("Save report");
  expect(state.call.mock.calls[1]![1]).toMatchObject(preview);
  expect(state.call.mock.calls.map(([op]) => op)).toEqual([
    "dashboards.report_preview",
    "dashboards.report_save",
    "objects.get",
  ]);
  expect(host.textContent).toContain("This saved source changed");
  expect(host.textContent).not.toContain("The dashboard changed");
  await click("Use updated source");
  await click("Preview report");
  expect(state.call.mock.calls[3]![1].research).toEqual([{ id: "proof-local", version: 8 }]);
  expect(host.textContent).toContain("This source is unavailable");
  expect(host.textContent).not.toMatch(/Other business|Use updated source/);
  await click("Remove from report");
  await click("Preview report");
  expect(state.call.mock.calls[5]![1]).not.toHaveProperty("research");
  expect(done).not.toHaveBeenCalled();
});

it("recognises only matching finished owner requests in either language and keeps tools read-only", () => {
  const reporter = { state: "active", tools: ["money.summary", "objects.*"] } as Agent;
  expect(supportsReport(reporter, "figures")).toBe(true);
  expect(supportsReport(reporter, "meeting")).toBe(true);
  expect(supportsReport({ ...reporter, tools: ["files.*"] }, "meeting")).toBe(false);
  expect(supportsReport({ ...reporter, state: "paused" }, "figures")).toBe(false);
  const zone = "Asia/Kolkata";
  for (const language of ["hi", "en"] as const) {
    prefs.set((p) => ({ ...p, language }));
    for (const topic of topics) {
      const run = {
        kind: "ask",
        actor: { kind: "owner" },
        state: "done",
        created_at: Date.parse("2026-12-29T18:35Z"),
        title: starter(topic).title + " · 2026-12-30",
        tools: [...toolsFor[topic]],
      } as Run;
      expect(reportTopic(run, zone)).toBe(topic);
      expect(reportTopic({ ...run, tools: [...run.tools!, "tasks.create"] }, zone)).toBeUndefined();
      expect(
        reportTopic({ ...run, actor: { kind: "agent", agent_id: "helper", run_id: "one" } }, zone),
      ).toBeUndefined();
      expect(reportTopic({ ...run, state: "failed" }, zone)).toBeUndefined();
      expect(reportTopic({ ...run, kind: "chat" }, zone)).toBeUndefined();
    }
  }
});

it("preserves an edited request, reuses its key after a lost reply and only asks on an explicit press", async () => {
  const agent = { id: "lead", name: "Chausar", lead: true, state: "active", workspace_id: "shop" };
  state.read.mockImplementation((op) =>
    op === "agents.list" ? { data: [agent] } : op === "runs.list" ? { data: [] } : { data: summary },
  );
  const base = { id: "board", title: "Paper" } as Dashboard;
  await act(async () => root.render(<ReportRequests boards={[base]} start={vi.fn()} />));
  await click("Business figures");
  await act(async () => state.change.get(5)!("Check a disputed sale."));
  await click("Prepare with AI");
  expect(host.textContent).toContain("Check a disputed sale.");
  expect(state.call).not.toHaveBeenCalled();
  state.call
    .mockRejectedValueOnce({ code: "uncertain", message: "Check again." })
    .mockResolvedValueOnce({ run_id: "r" })
    .mockResolvedValueOnce({ id: "r", workspace_id: "shop", agent_id: "lead", conversation_id: "c" });
  await click("Ask in chat");
  await click("Check or retry task");
  const input = state.call.mock.calls[0]![1];
  expect(input).toMatchObject({
    agent_id: "lead",
    background: true,
    key: expect.any(String),
    tools: ["money.summary"],
    prompt: expect.stringContaining("Check a disputed sale."),
  });
  expect(input.prompt).not.toMatch(/payment-a|2,550/);
  expect(state.call.mock.calls[1]![1]).toEqual(input);
  expect(state.go).toHaveBeenCalledExactlyOnceWith("/chat/c");
});

it("checks the exact selected lines again at save and keeps notes on a source conflict", async () => {
  const base = {
    id: "board",
    title: "Print shop",
    version: 1,
    pages: [],
    created_at: 1,
    updated_at: 1,
    created_by: "owner",
    published: false,
  } satisfies Dashboard;
  const source = {
    run_id: "run-secret",
    conversation_id: "chat-secret",
    topic: "status",
    language: "en",
  } as const;
  const draft = {
    heading: "Work · Asia/Kolkata\n\n## From the records\n",
    title: "Status update",
    rows: ["Task · Trim paper", "Task · Private job"],
    revision: "revision-secret",
    more: false,
  };
  const done = vi.fn();
  await act(async () =>
    root.render(
      <ReportEditor draft={{ base, brief: { source, draft } }} current={base} close={vi.fn()} done={done} />,
    ),
  );
  await click("Private job");
  await act(async () => state.change.get(2)!("<paper>\n# Check"));
  state.call
    .mockResolvedValueOnce({ html: "<p>Preview</p>" })
    .mockRejectedValueOnce({ code: "conflict", get: () => "run", message: "Check records again." });
  await click("Preview report");
  const sent = state.call.mock.calls[0]![1];
  expect(sent.brief).toEqual({ source, revision: draft.revision, rows: [0] });
  expect(sent.body).toContain(draft.heading + "\n- Task · Trim paper");
  expect(sent.body).toContain("\\<paper\\> \\# Check");
  expect(sent.body).not.toMatch(/Private|secret/);
  await click("Save report");
  expect(state.call.mock.calls[1]![1]).toMatchObject(sent);
  expect(host.textContent).toContain("Check records again.");
  expect(host.textContent).toContain("<paper>");
  expect(done).not.toHaveBeenCalled();
});
