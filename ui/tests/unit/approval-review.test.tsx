import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Approval } from "@/contracts";
import { READ_MS } from "@/features/approvals/answer";
import { ApprovalCard } from "@/features/approvals/card";
import { FutureAccess } from "@/features/approvals/future-access";
import Approvals from "@/features/approvals/screen";
import { TipProvider } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const { answer, list, issue, member } = vi.hoisted(() => ({
  answer: vi.fn(),
  list: vi.fn(),
  issue: vi.fn(),
  member: vi.fn(),
}));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "shop", currency: "INR" }),
  useAction: (op: string) => (op === "approvals.answer" ? { mutate: answer, error: issue() } : {}),
  useOp: (op: string) => {
    if (op === "approvals.list") return { data: list() };
    if (op === "tools.call") return member() ?? {};
    return {};
  },
  useHas: () => true,
  useFileUrl: () => ({}),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => !member(), useCan: () => () => false }));
vi.mock("@/shell/page-bar", () => ({ PageBar: () => null }));
vi.mock("@/features/approvals/batch", () => ({ FileBatches: () => null }));
vi.mock("@/features/agents/use-agents", () => ({
  useWho: () => ({ actor: () => "Sample agent" }),
}));
vi.mock("@/features/permissions/grant", () => ({ useWideAsk: () => false, GrantAsked: () => null }));
vi.mock("@/kit/time", async (load) => ({
  ...(await load<typeof import("@/kit/time")>()),
  useNow: Date.now,
  Time: () => null,
}));

function email(to: string, version: number): Approval {
  return {
    id: "review",
    workspace_id: "shop",
    tool: "gmail.send",
    title: "Send email",
    summary: "Send the invoice",
    effect: "send",
    state: "pending",
    created_at: 1,
    updated_at: version,
    expires_at: Date.now() + 60_000,
    actor: { kind: "agent", agent_id: "agent", run_id: "run" },
    agents: [],
    because: "No standing permission covers this yet.",
    input: { to, text: "Your invoice", draft_revision: version },
    facts: {
      connector: "gmail",
      recipient: to,
      recipient_name: "Meera",
      bound: "version-" + version,
      shown: [
        { label: "To", text: to },
        { label: "From", text: "billing@example.test" },
        { label: "File", text: "invoice.pdf · v3, 34 KB" },
        { label: "Message", text: "Your invoice" },
      ],
    },
  };
}

const original = prefs.get();
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
  prefs.set(original);
});

const html = (approval: Approval, said = true) =>
  renderToStaticMarkup(
    <TipProvider>
      <ApprovalCard approval={approval} said={said} />
    </TipProvider>,
  );

it("one pending queue item has emphasis, with the same complete review as chat", () => {
  const first = email("meera@example.test", 7);
  list.mockReturnValue([first, { ...email("asha@example.test", 3), id: "next" }]);
  const queue = renderToStaticMarkup(
    <TipProvider>
      <Approvals />
    </TipProvider>,
  );
  expect(queue.match(/\bbg-accent text-accent-ink\b/g)).toHaveLength(1);
  expect(queue).toContain("2 requests waiting");
  expect(queue).toContain("asha@example.test");
  for (const review of [queue, html(first)]) {
    for (const fact of [
      "Meera",
      "meera@example.test",
      "billing@example.test",
      "invoice.pdf · v3",
      "Draft revision",
      ">7<",
      "Edit first",
      "Send it",
      ">No<",
    ])
      expect(review).toContain(fact);
    expect(review).not.toMatch(/bg-inner|>\?<|line-clamp/);
  }
});

it("a refusal with a new recipient blocks a second press until that version has been read", async () => {
  vi.useFakeTimers();
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    setTimeout,
    clearTimeout,
    HTMLIFrameElement: class {},
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("requestAnimationFrame", setTimeout);
  vi.stubGlobal("cancelAnimationFrame", clearTimeout);
  vi.stubGlobal("getComputedStyle", () => ({ animationName: "none", display: "block" }));
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  const host = doc.createElement("div");
  doc.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const old = email("old@example.test", 1);
  const fresh = email("current@example.test", 2);
  const render = () =>
    act(() =>
      root.render(
        <TipProvider>
          <ApprovalCard approval={old} said />
        </TipProvider>,
      ),
    );
  const send = () => host.find((el: Element) => el.tagName === "BUTTON" && el.textContent === "Send it")[0]!;
  const click = () =>
    act(async () => {
      dispatch(host, send(), "click", { button: 0 });
    });
  const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
  try {
    await render();
    await click();
    expect(answer.mock.calls[0]?.[0]).toMatchObject({ approve: true, seen: "version-1" });
    issue.mockReturnValue({
      code: "conflict",
      data: {
        changed: "since_seen",
        approval: fresh,
        changes: [{ label: "To", before: old.facts.recipient, after: fresh.facts.recipient }],
      },
    });
    await render();
    expect(host.textContent).toContain("Read it again before you answer.");
    expect(host.textContent).toContain("current@example.test");
    expect(send().getAttribute("aria-disabled")).toBe("true");
    await wait(10);
    await click();
    expect(answer).toHaveBeenCalledTimes(1);
    await wait(READ_MS + 20);
    await click();
    expect(answer).toHaveBeenCalledTimes(2);
    expect(answer.mock.calls[1]?.[0]).toMatchObject({ approve: true, seen: "version-2", remember: "no" });
  } finally {
    await act(() => root.unmount());
  }
});

it("a missing sender cannot be supplied by the requester, even for a member with a matching grant", () => {
  const request = email("meera@example.test", 1);
  request.tool = "inbox.send";
  request.facts.connector = "mail";
  request.facts.shown!.find((item) => item.label === "From")!.written = true;
  const owner = html(request);
  expect(owner).toContain("Ask for a new email review.");
  expect(owner).toMatch(/<button[^>]*aria-disabled="true"[^>]*>Send it<\/button>/);
  expect(owner).toContain(">No<");
  member.mockReturnValue({ data: request });
  expect(html(request)).toMatch(/<button[^>]*aria-disabled="true"[^>]*>Send this email<\/button>/);
  member.mockReturnValue({ data: request, error: { code: "denied" } });
  expect(html(request)).not.toContain("Send this email");
});

it("localizes the workspace kind in both old and checked requests without replacing customer content", () => {
  prefs.set({ ...original, language: "hi" });
  const workspace: Approval = {
    ...email("meera@example.test", 1),
    tool: "workspaces.create",
    effect: "write",
    summary: "Create a separate workspace called Kaveri Academy",
    input: { kind: "business", name: "Kaveri Academy" },
    facts: {},
  };
  for (const facts of [{}, { shown: [{ label: "Kind", written: true, text: "business" }] }]) {
    const text = html({ ...workspace, facts }, false);
    expect(text).toContain("व्यवसाय");
    expect(text).toContain("Kaveri Academy");
    expect(text).not.toContain("business");
  }
  const message = email("business@example.test", 2);
  message.facts.shown!.push({ label: "Message", text: "business" });
  expect(html(message)).toContain(">business<");
});

it("keeps the actual price, currency, reference and consequence in the Hindi review", () => {
  prefs.set({ ...original, language: "hi" });
  const order: Approval = {
    ...email("meera@example.test", 1),
    tool: "content.generate",
    effect: "spend",
    summary: "Generate a video with Studio: business",
    input: { kind: "video", prompt: "business", seconds: 5 },
    facts: {
      bound: "current",
      amount: { minor: 35, currency: "USD" },
      shown: [
        { label: "It makes", text: "A video" },
        { label: "Prompt", text: "business" },
        { label: "Sent along", text: "garden.png, 24 KB" },
        {
          label: "How it is priced",
          text: "5 seconds at $0.0700 each, from the provider's published prices (2026-12-16).",
        },
        {
          label: "After your yes",
          text: "The request is sent once, and the provider charges your account for it.",
        },
      ],
    },
  };
  const review = html(order);
  for (const text of [
    "एक वीडियो",
    "business",
    "0.35 USD",
    "garden.png",
    "$0.0700",
    "2026-12-16",
    "प्रदाता इसके लिए आपके खाते से पैसे लेता है",
  ])
    expect(review).toContain(text);
  expect(review).not.toMatch(/A video|provider charges|seconds at/);
});

it("shows native file access, the entire change and one-time consequence using the redacted request", () => {
  const content = [
    { type: "diff", path: "/sample/notes", oldText: "Old draft", newText: "Line\n".repeat(12) + "Last line" },
  ];
  const request: Approval = {
    ...email("meera@example.test", 1),
    summary: "Change notes",
    tool: "runs.own_tool",
    effect: "write",
    input: {
      act: {
        kind: "change",
        program: "Sample editor",
        what: "Edit notes",
        confined: false,
        paths: ["/sample/notes"],
        request: { content, rawInput: { key: "unreviewed field" } },
      },
    },
    facts: {
      bound: "reviewed",
      shown: [
        { label: "File", text: "/sample/notes, 14 bytes" },
        {
          label: "As the program asked it",
          written: true,
          text: JSON.stringify({ content, rawInput: { key: "[redacted]", network: "outbound" } }),
        },
        { label: "After your yes", text: "It does this one thing. The next thing it asks is asked again." },
      ],
    },
  };
  const review = html(request);
  for (const text of [
    "14 bytes",
    "Old draft",
    "Last line",
    "outbound",
    "anything you can reach",
    "asked again",
    "[redacted]",
  ])
    expect(review).toContain(text);
  expect(review).not.toMatch(/line-clamp|unreviewed field/);
});

const path = "Captions/first.z93q";
const input = { path, text: "Hidden captions", note: "Hidden note", attach_to_reply: true };
function replyFile(changes: Partial<Approval> = {}): Approval {
  return {
    ...email("unused@example.test", 1),
    tool: "files.write",
    title: "Write a file",
    summary: "Write " + path,
    effect: "write",
    input,
    facts: {
      bound: "b".repeat(64),
      effect: "write",
      shown: [
        { label: "Where", text: path },
        { label: "In the reply", text: "Show the finished file in the workspace chat." },
        { label: "It is", text: "A new file. Any folders it needs are made." },
        { label: "Written", text: path + ", 15 bytes", digest: "d".repeat(64) },
        { label: "Text", text: input.text },
        { label: "Note kept with it", text: input.note },
        { label: "After your yes", text: "The file is made with exactly this." },
      ],
    },
    ...changes,
  };
}

it.each([{}, { private_reply: true, input: { ...input, expect_id: "draft", expect_version: 1 } }])(
  "keeps the private text and note out of details, history and mixed queues",
  (fields) => {
    const a = replyFile(fields);
    const ordinary = replyFile({
      id: "other",
      input: { path: "other.txt", text: "Editable draft" },
      summary: "Write other.txt",
      facts: { bound: "other" },
    });
    list.mockReturnValue([a, ordinary]);
    const queue = renderToStaticMarkup(
      <TipProvider>
        <Approvals />
      </TipProvider>,
    );
    const detail = renderToStaticMarkup(
      <TipProvider>
        <ApprovalCard approval={a} all />
      </TipProvider>,
    );
    for (const review of [html(a), detail, queue]) {
      expect(review).toContain(path);
      expect(review).toContain("15 bytes");
      expect(review).toContain("Allow once");
      expect(review).toContain("A note will be saved");
      expect(review).not.toMatch(/Hidden captions|Hidden note|The file is made with exactly this/);
    }
    const binary = html(
      replyFile({
        input: { path, attach_to_reply: true, base64: "QUJDRA==", expect_version: 0 },
        facts: { bound: "file" },
      }),
    );
    expect(binary).toContain("Allow once");
    expect(binary).not.toMatch(/QUJDRA|Edit first|Technical details/);
    expect(detail).not.toMatch(/Edit first|>More<|Technical details|No standing permission/);
    expect(queue).toContain("Editable draft");
    expect(queue.match(/Edit first/g)).toHaveLength(1);
    expect(queue.match(/>More</g)).toHaveLength(1);
    for (const state of ["done", "declined", "withdrawn", "expired"] as const)
      expect(html({ ...a, state })).not.toMatch(/Hidden|first.z93q|Allow once|Request details/);
  },
);

it("blocks an unseen or changed file while keeping refusal available", () => {
  for (const a of [
    replyFile({ facts: {} }),
    replyFile({ input: { attach_to_reply: true } }),
    replyFile({ input: {}, facts: {}, because: "", summary: "Write a file" }),
  ]) {
    const review = html(a);
    expect(review).toContain("This file request is incomplete.");
    expect(review).toContain('aria-disabled="true"');
    expect(review).toContain(">No<");
    expect(review).not.toMatch(/Hidden|Edit first|>More</);
  }
  issue.mockReturnValue({
    code: "conflict",
    message: "This request changed. Ask the agent to make a new request.",
  });
  const stale = html(replyFile());
  expect(stale).toContain('aria-disabled="true"');
  expect(stale).toContain("Decline with a reason");
});

it("hides private metadata and controls outside the owner's workspace", () => {
  const wrong = html(replyFile({ workspace_id: "other" }));
  member.mockReturnValue({});
  const readOnly = html(replyFile());
  for (const review of [wrong, readOnly])
    expect(review).not.toMatch(/Hidden|first.z93q|Allow once|>No<|Edit first|>More</);
  expect(readOnly).toContain("Only the owner can answer this.");
});

it.each(["en", "hi"] as const)(
  "distinguishes a future recipient list from every recipient in %s",
  (language) => {
    prefs.set((p) => ({ ...p, language }));
    const a = email("meera@example.test", 2);
    a.facts.recipients = ["asha@example.test", "nila@example.test"];
    const review = (scope: "same" | "tool") =>
      renderToStaticMarkup(<FutureAccess approval={a} name="Neel" scope={scope} />);
    const same = review("same");
    const all = review("tool");
    for (const address of ["meera@example.test", "asha@example.test", "nila@example.test"]) {
      expect(same).toContain(address);
      expect(all).not.toContain(address);
    }
    for (const notice of [same, all]) {
      expect(notice).toContain("Neel");
      expect(notice).toContain(language === "hi" ? "किसी भी उपलब्ध खाते" : "any available account");
      expect(notice).toContain(language === "hi" ? "कोई आखिरी तारीख नहीं" : "no end date");
    }
    expect(all).toContain(language === "hi" ? "किसी भी व्यक्ति" : "anyone and anything");
  },
);

it("shows the command, folder, and single use independently of the program's title", () => {
  const review = html({
    ...email("unused@example.test", 1),
    summary: "Review sample command",
    tool: "runs.own_tool",
    effect: "admin",
    input: {
      act: {
        kind: "command",
        program: "Sample tool",
        what: "wc -l labels.txt",
        confined: true,
        paths: ["labels.txt"],
        request: { rawInput: { cwd: "/sample/packing" } },
      },
    },
    facts: { bound: "command-version" },
  });
  for (const text of ["wc -l labels.txt", "/sample/packing", "Allow once", "Decline permission"])
    expect(review).toContain(text);
  expect(review).not.toContain("Edit first");
});

it("shows the media estimate once, preserves checked differences and hides order settings", () => {
  const approval: Approval = {
    ...email("meera@example.test", 1),
    tool: "content.generate",
    summary: "Generate a picture with Studio: Chai",
    effect: "spend",
    input: { kind: "image", prompt: "Chai", confirm_cost: true, expected_quote: { paid: true } },
    facts: {
      bound: "cup",
      amount: { minor: 1, currency: "USD" },
      shown: [
        { label: "Price", text: "$0.01" },
        { label: "Prompt", text: "Chai" },
        { label: "Price", text: "$0.02", before: "$0.03", warning: "Check this price" },
        { label: "Price", text: "written amount", written: true },
      ],
    },
  };
  for (const state of ["pending", "done", "declined"] as const) {
    const review = renderToStaticMarkup(
      <TipProvider>
        <ApprovalCard approval={{ ...approval, state }} all />
      </TipProvider>,
    );
    expect(review.match(/\$0\.01/g)).toHaveLength(1);
    expect(review).toContain("Estimated $0.01 USD");
    for (const text of ["$0.02", "$0.03", "Check this price", "written amount", "Technical details"])
      expect(review).toContain(text);
    expect(review).not.toMatch(/Confirm cost|confirm_cost|Expected quote|>Paid<|<pre/);
  }
});
