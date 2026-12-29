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

const mixed: Partial<Approval> = {
  input: {
    id: "agt-lina",
    deferred: ["portrait", "further_access", "personal_notifications"],
    changes: {
      name: "Lina",
      role: "Dispatch coordinator",
      instructions: "Check stock before packing.",
      ai: { provider_id: "studio", model: "studio-pro", effort: "high" },
      fallbacks: [{ provider_id: "east", model: "east-fast", effort: "low" }, { provider_id: "west" }],
      tools: ["fixture.find"],
      network: false,
      notify: "needs_you",
      wait_for_ai: false,
    },
  },
  facts: {
    bound: "one-review",
    object_id: "agt-lina",
    shown: [
      { label: "Agent", before: "Leena", text: "Lina" },
      { label: "Role", before: "Intake", text: "Dispatch coordinator" },
      { label: "Instructions", before: "Record orders.", text: "Check stock before packing." },
      { label: "AI account", before: "Bindery", text: "Studio desk (studio)" },
      { label: "AI model", before: "", text: "studio-pro" },
      { label: "Reasoning effort", before: "", text: "high" },
      {
        label: "Backup AI accounts, models and reasoning",
        before: "West desk (west) /  / \nEast desk (east) /  / ",
        text: "East desk (east) / east-fast / low\nWest desk (west) /  / ",
      },
      { label: "Automatic AI backups", before: "Off", text: "Use configured backups" },
      { label: "May use", before: "Everything its permissions allow", text: "fixture.find" },
      { label: "Internet for its commands", before: "Yes", text: "No" },
      { label: "Tells you about", before: "Nothing", text: "Only when it needs you" },
      {
        label: "Still to do",
        text: "Choose and review the picture separately in the profile chat or agent settings.",
      },
      { label: "Still to do", text: "Review other access changes in the agent’s settings." },
      partial,
    ],
  },
};

it.each(["en", "hi"] as const)(
  "shows the whole route and carries only reviewed follow-ups to the saved target in %s",
  (language) => {
    const hindi = language === "hi";
    prefs.set((p) => ({ ...p, language }));
    const review = card(mixed);
    for (const phrase of [
      "Leena",
      "Lina",
      "Dispatch coordinator",
      "Check stock before packing.",
      "Studio desk (studio)",
      "studio-pro",
      "fixture.find",
      hindi ? "ज़्यादा" : "A lot",
      hindi ? "सिर्फ़ जब उसे आपकी ज़रूरत हो" : "Only when it needs you",
      hindi ? "जाँचे गए बदलाव सहेजें" : "Save reviewed changes",
      hindi
        ? "1. East desk (east) / east-fast / थोड़ा\n2. West desk (west) / खाते का डिफ़ॉल्ट / तर्क का डिफ़ॉल्ट स्तर"
        : "1. East desk (east) / east-fast / A little\n2. West desk (west) / Account default / Default reasoning",
    ])
      expect(review).toContain(phrase);
    expect(review).not.toContain("/agents/agt-lina");
    const saved = card({ ...mixed, state: "done" });
    expect(saved).toContain(hindi ? "तस्वीर जाँचें" : "Review picture");
    expect(saved).toContain("/agents/agt-lina?tab=details");
    expect(saved).toContain("/agents/agt-lina?tab=may");
    expect(saved).not.toContain("/agents/agt-sample");
    expect(saved).not.toContain("Generate a portrait");
    for (const state of ["declined", "failed", "withdrawn", "expired", "approved"] as const)
      expect(card({ ...mixed, state })).not.toContain("/agents/agt-lina");
    expect(card({ ...mixed, state: "done", facts: { ...mixed.facts, object_id: "other" } })).not.toContain(
      "/agents/",
    );
    session.owner = false;
    expect(card({ ...mixed, state: "done" })).not.toContain("/agents/agt-lina");
    session.owner = true;
    session.workspace = "other";
    expect(card({ ...mixed, state: "done" })).not.toContain("/agents/agt-lina");
  },
);

it("explains a conflict after approval without offering a generic resend or deferred changes", () => {
  const failed = card({
    ...mixed,
    state: "failed",
    result: { code: "conflict", data: { changed: "content" } },
  });
  expect(failed).toContain("The profile or AI account changed. Ask the agent for a new proposal.");
  expect(failed).not.toContain("Ask again");
  expect(failed).not.toContain("Review picture");
});
