import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Approval } from "@/contracts";
import { ApprovalCard } from "@/features/approvals/card";
import { prefs } from "@/kit/prefs";

const { session } = vi.hoisted(() => ({ session: { owner: true, workspace: "ws-sample" } }));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: session.workspace, currency: "INR" }),
  useAction: () => ({}),
  useOp: () => ({}),
  useHas: () => true,
  useFileUrl: () => ({}),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => session.owner, useCan: () => () => true }));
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

const partial = {
  label: "Still to do",
  text: "Each member can change their own notifications in Agent settings.",
};
const request: Approval = {
  id: "apr-sample",
  workspace_id: "ws-sample",
  tool: "agents.propose_profile",
  title: "Review agent profile changes",
  summary: "Review agent profile changes",
  effect: "admin",
  input: { id: "agt-sample", changes: { role: "Dispatch coordinator", ai: {} } },
  facts: {
    bound: "reviewed-version",
    shown: [
      { label: "Role", before: "Intake assistant", text: "Dispatch coordinator" },
      { label: "AI model", before: "sample-model", text: "" },
      { label: "Reasoning effort", before: "high", text: "" },
    ],
  },
  because: "",
  actor: { kind: "agent", run_id: "run-sample", agent_id: "agt-sample" },
  agents: [],
  state: "pending",
  expires_at: Number.MAX_SAFE_INTEGER,
  created_at: 0,
  updated_at: 1,
};

const card = (changes?: Partial<Approval>) =>
  renderToStaticMarkup(<ApprovalCard approval={{ ...request, ...changes }} said />);

afterEach(() => {
  Object.assign(session, { owner: true, workspace: request.workspace_id });
  prefs.set((p) => ({ ...p, language: "en" }));
});

it("shows the exact old and new values and only one-time decisions", () => {
  const html = card();
  for (const word of [
    "Intake assistant",
    "Dispatch coordinator",
    "sample-model",
    "Account default",
    "Default reasoning",
    "Save changes",
    "Reject",
  ])
    expect(html).toContain(word);
  expect(html).not.toContain("From now on, without asking");
  expect(html).not.toContain("Profile changes saved");
});

it("withholds approval actions from a viewer or a different workspace", () => {
  session.owner = false;
  const viewer = card();
  expect(viewer).toContain("Only the owner can answer this.");
  expect(viewer).not.toContain("Dispatch coordinator");
  expect(viewer).not.toContain("Save changes");
  session.owner = true;
  session.workspace = "ws-other";
  expect(card()).not.toContain("Save changes");
  expect(card()).not.toContain("Dispatch coordinator");
});

it("keeps partial follow-up steps visible after saving and translates them without changing the prose", () => {
  const facts = { ...request.facts, shown: [...request.facts.shown!, partial] };
  expect(card({ facts })).toContain("Still to do");
  expect(card({ facts })).toContain("Save reviewed changes");
  const saved = card({ state: "done", facts });
  expect(saved).toContain("Reviewed profile changes saved");
  expect(saved).toContain(partial.text);
  expect(saved).not.toContain("Save changes");
  expect(card({ state: "done" })).toContain("Profile changes saved");

  prefs.set((p) => ({ ...p, language: "hi" }));
  const review = card({ facts });
  expect(review).toContain("Dispatch coordinator");
  expect(review).toContain("खाते का डिफ़ॉल्ट");
  expect(review).toContain("बाकी काम");
  expect(review).toContain("जाँचे गए बदलाव सहेजें");
  expect(review).toContain("हर सदस्य एजेंट की सेटिंग में अपनी सूचनाएँ बदल सकता है।");
  expect(card({ state: "done", facts })).toContain("जाँचे गए प्रोफ़ाइल बदलाव सहेजे गए");
});

it("reports rejection and a stale failure without a successful save", () => {
  expect(card({ state: "declined" })).toContain("Profile changes rejected");
  const result = {
    code: "conflict",
    message: "The profile proposal is out of date. Ask the agent for a new proposal.",
  };
  const stale = card({ state: "failed", result });
  expect(stale).toContain(result.message);
  expect(stale).not.toContain("Save changes");
  expect(stale).not.toContain("Profile changes saved");
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(card({ state: "declined" })).toContain("प्रोफ़ाइल के बदलाव अस्वीकार किए गए");
  expect(card({ state: "failed", result })).toContain("प्रोफ़ाइल का प्रस्ताव पुराना हो गया है।");
});
