import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Approval, Run } from "@/contracts";
import { ApprovalCard } from "@/features/approvals/card";
import { ownPermissionStanding } from "@/features/approvals/own-permission";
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
  useWho: () => ({ actor: () => "Sample agent" }),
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

afterEach(() => {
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
