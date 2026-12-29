import { QueryClient, QueryObserver, type UseQueryResult } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, onTestFinished, vi } from "vitest";
import type { Approval, Event, Run } from "@/contracts";
import { Engine, EngineError } from "@/engine/client";
import { listenForQueryEvents } from "@/engine/query-events";
import { opQuery } from "@/engine/react";
import ApprovalPanel from "@/features/approvals/approval-panel";
import { ApprovalById } from "@/features/approvals/by-id";
import { ApprovalCard } from "@/features/approvals/card";
import { ownPermissionStanding } from "@/features/approvals/own-permission";
import { TipProvider } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { t } from "@/i18n";

const { answer, read, mayReadRun } = vi.hoisted(() => ({
  answer: vi.fn(),
  read: vi.fn(),
  mayReadRun: vi.fn(() => true),
}));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "ws-fixture", currency: "INR" }),
  useAction: () => answer() ?? {},
  useOp: (op: string, input: unknown, options: unknown) => read(op, input, options) ?? {},
  useHas: () => true,
  useFileUrl: () => ({}),
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => true,
  useCan: () => () => true,
  useMay: mayReadRun,
}));
vi.mock("@/features/agents/use-agents", () => ({
  Face: () => null,
  useWho: () => ({ actor: () => "Sample agent", agentOf: () => undefined }),
}));
vi.mock("@/features/permissions/grant", () => ({ useWideAsk: () => false, GrantAsked: () => null }));
vi.mock("@/kit/time", async (load) => ({
  ...(await load<typeof import("@/kit/time")>()),
  useNow: Date.now,
  Time: () => null,
}));

const request: Approval = {
  id: "apr-fixture",
  workspace_id: "ws-fixture",
  tool: "runs.own_tool",
  title: "Let a program use its own tool",
  summary: "Sample program requests a tool",
  effect: "admin",
  input: {
    run_id: "run-fixture",
    act: { program: "Sample program", kind: "command", what: "pwd", paths: [], confined: true, request: {} },
  },
  facts: {},
  because: "",
  actor: { kind: "agent", run_id: "run-fixture", agent_id: "agent-fixture" },
  agents: [],
  state: "done",
  result: { allowed: true, what: "pwd" },
  expires_at: Number.MAX_SAFE_INTEGER,
  created_at: 0,
  updated_at: 1,
};
const run = {
  id: "run-fixture",
  agent_id: "agent-fixture",
  workspace_id: "ws-fixture",
  state: "failed",
  error: { code: "uncertain", message: "Sample internal details" },
} satisfies Pick<Run, "id" | "agent_id" | "workspace_id" | "state" | "error">;

type Evidence = Parameters<typeof ownPermissionStanding>[0]["native_permission_delivery"];

const card = (changes?: Partial<Approval> & { native_permission_delivery?: Evidence }) =>
  renderToStaticMarkup(<ApprovalCard approval={{ ...request, ...changes }} said />);

function approvalViews(
  chat: UseQueryResult<Approval, EngineError>,
  detail: UseQueryResult<Approval, EngineError> = chat,
) {
  read.mockImplementation((op) => (op === "approvals.get" ? chat : undefined));
  const inChat = renderToStaticMarkup(<ApprovalById id={request.id} said />);
  read.mockImplementation((op) => (op === "approvals.get" ? detail : undefined));
  const inDetail = renderToStaticMarkup(
    <TipProvider>
      <ApprovalPanel id={request.id} />
    </TipProvider>,
  );
  return [inChat, inDetail];
}

afterEach(() => {
  vi.useRealTimers();
  prefs.set((p) => ({ ...p, language: "en" }));
  answer.mockReset();
  read.mockReset();
  mayReadRun.mockClear().mockReturnValue(true);
});

it("labels the pending decision as one-time permission", () => {
  const html = card({ state: "pending", expires_at: Date.now() + 60_000 });
  expect(html).toContain("The command it asked to run");
  expect(html).toContain("Allow once");
  expect(html).toContain("Decline permission");
  expect(html).not.toContain("Yes, do it");
});

it("renders native decisions in English and Hindi without claiming the action ran", () => {
  const html = card();
  expect(html).toContain("Approval recorded");
  expect(html).toContain("Permission delivery is unconfirmed");
  expect(html).not.toContain(">Done<");
  expect(card({ tool: "files.write" })).toContain(">Done<");

  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(card()).toContain("मंज़ूरी दर्ज हुई");
  expect(card()).toContain("प्रोग्राम को अनुमति मिलने की पुष्टि बाकी है");
});

it.each([
  ["approved", undefined, "Checking approval", "मंज़ूरी की जाँच हो रही है"],
  ["done", request.result, "Approval recorded", "मंज़ूरी दर्ज हुई"],
  ["withdrawn", undefined, "Permission request cancelled", "अनुमति का अनुरोध रद्द हुआ"],
  ["expired", undefined, "Permission request expired", "अनुमति माँगने की समय-सीमा खत्म हुई"],
  ["declined", undefined, "Permission declined", "अनुमति देने से मना किया गया"],
  ["failed", { code: "cancelled" }, "Permission delivery cancelled", "अनुमति भेजना रद्द हुआ"],
  ["failed", { code: "conflict" }, "Permission withheld", "अनुमति रोक दी गई"],
] as const)("uses precise decision wording in the history for %s", (state, result, en, hi) => {
  const decision = ownPermissionStanding({ ...request, state, result });
  expect(decision?.[1]).toBe(en);
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(t(decision?.[1] ?? "")).toBe(hi);
});

it("distinguishes explicit cancellation from an approval with unconfirmed delivery", () => {
  const html = card({ state: "failed", result: { code: "cancelled" } });
  expect(html).toContain("Permission delivery cancelled");
  expect(html).toContain("Ask the agent for a new permission request");
  expect(html).not.toContain("Approval recorded");
  expect(read.mock.calls.some(([op]) => op === "runs.get")).toBe(false);
});

it.each([
  ["waiting", "Sending permission", "अनुमति भेजी जा रही है"],
  ["withheld", "Permission withheld", "अनुमति रोक दी गई"],
  ["cancelled", "Permission delivery cancelled", "अनुमति भेजना रद्द हुआ"],
  ["uncertain", "Permission delivery uncertain", "अनुमति भेजे जाने की पुष्टि नहीं है"],
  ["sent", "Permission sent", "अनुमति भेजी गई"],
] as const)("uses the request's saved %s evidence in the card and history", (evidence, en, hi) => {
  const saved = { ...request, native_permission_delivery: evidence };
  expect(ownPermissionStanding(saved)?.[1]).toBe(en);
  expect(card(saved)).toContain(en);
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(card(saved)).toContain(hi);
});

it("shows sent permission separately from tool activity", () => {
  const html = card({ native_permission_delivery: "sent" });
  expect(html).toContain(
    "Chausar sent the permission reply to the program. Check the run for tool activity.",
  );
  expect(html).not.toContain(">Done<");
  expect(html).not.toContain("Permission delivery is unconfirmed");
});

it("shows uncertainty for this request even without access to the run", () => {
  mayReadRun.mockReturnValue(false);
  const html = card({ native_permission_delivery: "uncertain" });
  expect(html).toContain("The permission may have reached the program");
  expect(html).not.toContain("Open the run");
});

function liveReads() {
  vi.useFakeTimers();
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  const engine = new Engine({ url: "http://localhost", token: "" });
  const call = vi.spyOn(engine, "call");
  let receive!: (event: Event) => void;
  const stop = listenForQueryEvents(client, {
    onEvent: (listener) => {
      receive = listener;
      return () => {};
    },
  });
  onTestFinished(() => {
    stop();
    client.clear();
  });

  const options = (workspace = request.workspace_id) =>
    opQuery(engine, workspace, "approvals.get", { id: request.id });
  const watch = () => {
    const observer = new QueryObserver<Approval, EngineError>(client, options());
    onTestFinished(observer.subscribe(() => {}));
    return observer;
  };
  let seq = 0;
  const delivery = async (evidence: Evidence, workspace = request.workspace_id) => {
    receive({
      seq: ++seq,
      topic: "approvals",
      kind: "delivery_changed",
      workspace_id: workspace,
      entity_id: request.id,
      actor: "system",
      at: seq + 1,
      data: { native_permission_delivery: evidence },
    });
    await vi.advanceTimersByTimeAsync(40);
  };
  return { call, watch, options, delivery, client };
}

it("keeps the dashboard's new detail read alive when the approval event batch flushes", async () => {
  const { call, options, delivery, client } = liveReads();
  const response = Promise.withResolvers<Approval>();
  call.mockReturnValueOnce(response.promise);
  // Dashboard reviews advance their own revision immediately on this event.
  const flush = delivery("withheld");
  const read = options();
  const review = new QueryObserver<Approval, EngineError>(client, {
    ...read,
    queryKey: [...read.queryKey, "dashboard", 1],
    meta: { topics: [] },
  });
  onTestFinished(review.subscribe(() => {}));
  await flush;
  const updated: Approval = { ...request, native_permission_delivery: "withheld" };
  response.resolve(updated);
  await vi.advanceTimersByTimeAsync(0);
  expect(review.getCurrentResult().data).toEqual(updated);
  expect(call).toHaveBeenCalledTimes(1);
});

it.each([
  ["sent", "Permission sent"],
  ["withheld", "Permission withheld"],
  ["cancelled", "Permission delivery cancelled"],
  ["uncertain", "Permission delivery uncertain"],
] as const)(
  "shows %s in chat and details when a delivery event overtakes the first read",
  async (evidence, label) => {
    const { call, watch, delivery } = liveReads();
    const first = Promise.withResolvers<Approval>();
    const fresh = Promise.withResolvers<Approval>();
    call.mockReturnValueOnce(first.promise).mockReturnValueOnce(fresh.promise);
    const chat = watch();
    const detail = watch();
    expect(call).toHaveBeenCalledTimes(1);

    await delivery(evidence);
    const stale: Approval = { ...request, native_permission_delivery: "waiting" };
    const saved = { ...request, updated_at: 2, native_permission_delivery: evidence };
    first.resolve(stale);
    fresh.resolve(saved);
    await chat.getCurrentQuery().promise;

    for (const html of approvalViews(chat.getCurrentResult(), detail.getCurrentResult())) {
      expect(html).toContain(label);
      expect(html).not.toContain("Sending permission");
    }
    expect(call.mock.calls[0]?.[2]?.signal?.aborted).toBe(true);
    expect(call).toHaveBeenCalledTimes(2);
  },
);

it("offers a retry in chat and details when updating a loaded approval fails", async () => {
  const { call, watch, delivery } = liveReads();
  const waiting = { ...request, native_permission_delivery: "waiting" };
  const failed = new EngineError({ code: "not_found", message: "Approval is unavailable." });
  call.mockResolvedValueOnce(waiting).mockRejectedValueOnce(failed);
  const open = watch();
  await open.getCurrentQuery().promise;

  await delivery("sent");
  for (const html of approvalViews(open.getCurrentResult())) {
    expect(html).toContain("Approval is unavailable.");
    expect(html).toContain("Try again");
    expect(html).not.toContain("Sending permission");
  }
  expect(call).toHaveBeenCalledTimes(2);

  const sent: Approval = { ...request, native_permission_delivery: "sent" };
  call.mockResolvedValueOnce(sent);
  const retried = await open.refetch();
  for (const html of approvalViews(retried)) expect(html).toContain("Permission sent");
});

it("keeps the result of a switched workspace read when an old approval refresh finishes", async () => {
  const { call, watch, options, delivery } = liveReads();
  const first = Promise.withResolvers<Approval>();
  const refresh = Promise.withResolvers<Approval>();
  const failed = new EngineError({ code: "not_found", message: "Approval is unavailable." });
  call.mockReturnValueOnce(first.promise).mockReturnValueOnce(refresh.promise).mockRejectedValueOnce(failed);
  const open = watch();

  await delivery("sent");
  const otherWorkspace = "ws-other";
  open.setOptions(options(otherWorkspace));
  await expect(open.getCurrentQuery().promise).rejects.toBe(failed);
  first.resolve(request);
  const sent: Approval = { ...request, native_permission_delivery: "sent" };
  refresh.resolve(sent);

  await delivery("sent");
  expect(open.getCurrentResult()).toMatchObject({ error: failed, data: undefined });
  expect(call).toHaveBeenCalledTimes(3);

  const current = { ...request, workspace_id: otherWorkspace, native_permission_delivery: "cancelled" };
  call.mockResolvedValueOnce(current);
  await delivery("cancelled", otherWorkspace);
  expect(open.getCurrentResult().data).toEqual(current);
  expect(call).toHaveBeenCalledTimes(4);
});

it("keeps a completed result when its acknowledgement has the same timestamp", () => {
  const saved = { ...request, tool: "agents.propose_profile", state: "done" as const };
  answer.mockReturnValue({ isSuccess: true, data: { ...saved, state: "approved" } });
  const html = card(saved);
  expect(html).toContain("Profile changes saved");
  expect(html).not.toContain("Approved, awaiting result");
});

it("reads the saved state if the provider stops waiting while the owner answers", () => {
  answer.mockReturnValue({ error: { code: "not_allowed_now" } });
  read.mockImplementation((op) =>
    op === "approvals.get" ? { data: { ...request, state: "withdrawn", updated_at: 2 } } : undefined,
  );
  const html = card({ state: "pending", expires_at: Date.now() + 60_000 });
  expect(read).toHaveBeenCalledWith("approvals.get", { id: request.id }, { enabled: true });
  expect(html).toContain("Permission request cancelled");
  expect(html).not.toContain("Permission request expired");
});

it("offers review for uncertainty in the matching run without exposing its error details", () => {
  read.mockImplementation((op) => (op === "runs.get" ? { data: run } : undefined));
  const html = card();
  expect(html).toContain("The outcome of an action in this run is uncertain");
  expect(html).toContain("Check what happened before trying again");
  expect(html).toContain("Open the run");
  expect(html).not.toContain(run.error.message);
  expect(read).toHaveBeenCalledWith("runs.get", { id: "run-fixture" }, { enabled: true });

  mayReadRun.mockReturnValue(false);
  expect(card()).not.toContain("The outcome of an action");
  expect(card()).not.toContain("Open the run");
  expect(read).toHaveBeenLastCalledWith("runs.get", { id: "run-fixture" }, { enabled: false });
});

it.each([
  { id: "other-run" },
  { workspace_id: "other-workspace" },
  { agent_id: "other-agent" },
  { state: "stopped", error: null },
  { state: "done", error: null },
])("keeps the approval unconfirmed without matching uncertainty evidence (%o)", (change) => {
  read.mockImplementation((op) => (op === "runs.get" ? { data: { ...run, ...change } } : undefined));
  const html = card();
  expect(html).toContain("Permission delivery is unconfirmed");
  expect(html).not.toContain("The outcome of an action");
  expect(html).not.toContain("Permission delivery cancelled");
});

it.each([
  [
    "en",
    "Allow possible payment",
    "Browser action completed. Check the outcome on the site.",
    "Request details",
  ],
  ["hi", "संभावित भुगतान की अनुमति दें", "ब्राउज़र में कार्रवाई पूरी हुई। साइट पर नतीजा जाँचें।", "अनुरोध की जानकारी"],
] as const)(
  "keeps a browser request's risk and destination visible without claiming a payment in %s",
  (language, allow, result, details) => {
    prefs.set((p) => ({ ...p, language }));
    const browser = {
      tool: "browser.pay",
      effect: "spend" as const,
      title: "Checkout",
      summary: "Review this control",
      facts: { quoted: true },
      input: { url: "https://store.example/checkout", label: "Continue" },
    };
    const pending = card({ ...browser, state: "pending" });
    expect(pending).toContain(allow);
    expect(pending).toContain("store.example/checkout");
    expect(pending).toContain("Continue");
    expect(pending).not.toContain(details);
    const settled = card({ ...browser, state: "done" });
    expect(settled).toContain(result);
    expect(settled).toContain(details);
    expect(settled).toContain('aria-expanded="false"');
    expect(settled).not.toMatch(/>Paid<|>Pay<|spinner/);
  },
);

it("does not abbreviate recipients or hide legacy outgoing data behind the extra details control", () => {
  const recipients = ["one@example.test", "two@example.test", "three@example.test", "four@example.test"];
  const html = card({
    state: "pending",
    tool: "notifications.send",
    effect: "send",
    facts: { recipient: recipients[0], recipients: recipients.slice(1), account: "Sample mailbox" },
    input: {
      body: "नमस्ते ".repeat(100) + "last line",
      subject: "A note",
      receipt: "data to send",
      attachment: "bill.pdf",
      format: "plain",
      copies: 4,
      account: "Sample mailbox",
    },
  });
  for (const address of recipients) expect(html).toContain("<bdi>" + address + "</bdi>");
  expect(html).toContain("last line");
  expect(html).toContain("bill.pdf");
  expect(html).toContain("data to send");
  expect(html).not.toMatch(/and 2 more|line-clamp|more details/);
});

it("keeps the full checked message and the engine's warning in view before sending", () => {
  const text = "नमस्ते ".repeat(100) + "अंतिम पंक्ति";
  const html = card({
    state: "pending",
    tool: "notifications.send",
    effect: "send",
    facts: { shown: [{ label: "Message", text, display: text + " [ZWSP]", warning: "Check this space" }] },
    input: { body: text },
  });
  expect(html).toContain("अंतिम पंक्ति [ZWSP]");
  expect(html).toContain("Check this space");
  expect(html).not.toMatch(/line-clamp|Show all of it/);
});

it("separates approval, receipt evidence and completion, even across a stale receipt refresh", () => {
  const mail = {
    tool: "notify.send",
    effect: "send" as const,
    input: { text: "Saved note" },
    summary: "Send a note",
  };
  expect(card({ ...mail, state: "approved" })).toContain("Approved, awaiting result");
  const failure = {
    ...mail,
    state: "failed" as const,
    result: { code: "uncertain", data: { receipt_id: "rct_sample" } },
  };
  const receipt = { id: "rct_sample", state: "confirmed", workspace_id: request.workspace_id };
  read.mockImplementation((op) =>
    op === "receipts.get" ? { data: { ...receipt, workspace_id: "different" } } : undefined,
  );
  expect(card(failure)).toContain("Please check");
  read.mockImplementation((op) => (op === "receipts.get" ? { data: receipt } : undefined));
  expect(card(failure)).toContain("Receipt confirmed. Check the full result.");
  expect(card(failure)).not.toContain(">Sent<");
});
