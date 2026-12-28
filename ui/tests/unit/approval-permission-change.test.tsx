import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Approval, Shown } from "@/contracts";
import { ApprovalById } from "@/features/approvals/by-id";
import { TipProvider } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";

const { answer, owner, read, grantAsked } = vi.hoisted(() => ({
  answer: vi.fn(),
  owner: vi.fn(() => true),
  read: vi.fn(),
  grantAsked: vi.fn(() => null),
}));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "ws-sample", currency: "INR" }),
  useAction: () => answer() ?? {},
  useOp: (op: string, input: unknown, options: unknown) => read(op, input, options) ?? {},
  useHas: () => true,
  useFileUrl: () => ({}),
}));
vi.mock("@/shell/role", () => ({ useOwner: owner, useCan: () => () => true }));
vi.mock("@/features/agents/use-agents", () => ({
  Face: () => null,
  useWho: () => ({ actor: () => "Sample agent" }),
}));
vi.mock("@/features/permissions/grant", () => ({ useWideAsk: () => false, GrantAsked: grantAsked }));
vi.mock("@/kit/time", async (load) => ({
  ...(await load<typeof import("@/kit/time")>()),
  useNow: Date.now,
  Time: () => null,
}));

const shown = [
  { label: "Name", text: "Site publishing" },
  { label: "Rule", before: "Always ask first", text: "Never allow" },
  { label: "Tools", before: "Write files (files.write)", text: "Publish (browser.publish)" },
  { label: "For", text: "every agent and workflow" },
  { label: "To", text: "anyone" },
  { label: "Through", text: "any account" },
  { label: "About", before: "anything", text: "browser:sample.example:button:Publish" },
  { label: "Limits", before: "at most 2 a day\nwith no end date", text: "with no end date" },
  { label: "Switched on", text: "yes" },
] satisfies Shown[];

const request: Approval = {
  id: "apr-sample",
  workspace_id: "ws-sample",
  tool: "permissions.save",
  title: "Save a standing permission",
  summary: "Never allow: browser.publish",
  effect: "admin",
  input: { id: "pol-sample", policy: { title: "Site publishing", rule: "deny" } },
  facts: {
    bound: "sample-version-1",
    object_id: "pol-sample",
    shown,
    stamps: [
      {
        id: "pol-sample",
        kind: "policies",
        values: { title: "Draft files", enabled: "0", scope: '{"effects":["write"]}' },
        version: "sample-policy-version",
      },
    ],
  },
  because: "Changing what Chausar may do always needs you.",
  actor: { kind: "agent", agent_id: "agt-sample", run_id: "run-sample" },
  agents: [],
  state: "pending",
  created_at: 0,
  updated_at: 1,
  expires_at: Number.MAX_SAFE_INTEGER,
};

function chat(approval = request, canSendMail = false, scoped = false) {
  read.mockImplementation((op, input) => {
    if (op === "approvals.get" && scoped) return { error: { code: "denied", message: "Ask the owner" } };
    if (op === "approvals.get") return { data: approval };
    if (op === "tools.call" && input.name === "approvals.mail_confirmation") {
      return { data: canSendMail ? approval : null };
    }
    if (op === "permissions.list") return { data: [{ id: "pol-sample", title: "Saved elsewhere" }] };
  });
  return renderToStaticMarkup(
    <TipProvider>
      <ApprovalById id={approval.id} said />
    </TipProvider>,
  );
}

afterEach(() => {
  answer.mockReset();
  grantAsked.mockClear();
  owner.mockReturnValue(true);
  read.mockReset();
  prefs.set((p) => ({ ...p, language: "en" }));
});

const mail: Approval = {
  ...request,
  tool: "inbox.send",
  title: "Send an email",
  effect: "send",
  input: { draft_id: "msg-sample", key: "sample-letter" },
  facts: {
    bound: "sample-version-1",
    connector: "mail",
    shown: [
      { label: "To", text: "reader@example.test" },
      { label: "From", text: "desk@example.test" },
      { label: "Subject", text: "April report" },
      { label: "Message", text: "Here is the report." },
    ],
  },
};

it.each([
  ["en", "inbox.send", "Send this email"],
  ["hi", "mail.send", "यह ईमेल भेजें"],
] as const)("lets a member review and confirm granted mail in %s via %s", (language, tool, send) => {
  owner.mockReturnValue(false);
  prefs.set((p) => ({ ...p, language }));
  const html = chat({ ...mail, tool }, true, true);
  for (const detail of [
    "reader@example.test",
    "desk@example.test",
    "April report",
    "Here is the report.",
    send,
  ]) {
    expect(html).toContain(detail);
  }
  expect(html).not.toContain("Edit first");
  expect(html).not.toContain("More answers");
});

it("hides the member confirmation after mailbox access is revoked", () => {
  owner.mockReturnValue(false);
  expect(chat(mail, true)).toContain("Send this email");
  const revoked = chat(mail);
  expect(revoked).toContain("Only the owner can answer this.");
  expect(revoked).not.toContain("Send this email");
});

it("compares the existing and proposed permission in the chat card", () => {
  const html = chat();
  expect(html).toMatch(/<caption[^>]*>Standing permission in this workspace<\/caption>/);
  expect(html).toMatch(/<th scope="col"[^>]*>Existing permission<\/th>/);
  expect(html).toMatch(/<th scope="col"[^>]*>Proposed permission<\/th>/);
  expect(html).toMatch(
    /<th scope="row"[^>]*>Rule<\/th><td[^>]*>Always ask first<\/td><td[^>]*>Never allow<\/td>/,
  );
  for (const detail of [
    "Write files (files.write)",
    "Publish (browser.publish)",
    "browser:sample.example:button:Publish",
    "Draft files",
    "Site publishing",
    "Changing records in Chausar",
    "No action type filter",
    "at most 2 a day",
    "Save permission change",
  ]) {
    expect(html).toContain(detail);
  }
  expect(html).not.toContain("Saved elsewhere");
  expect(grantAsked).not.toHaveBeenCalled();
  expect(read.mock.calls.some(([op]) => op === "permissions.list")).toBe(false);
});

it("translates the comparison while preserving literal tool and site identifiers", () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  const html = chat();
  for (const detail of [
    "मौजूदा अनुमति",
    "प्रस्तावित अनुमति",
    "हमेशा पहले पूछें",
    "कभी अनुमति न दें",
    "हर एजेंट और वर्कफ़्लो",
    "कोई भी खाता",
    "दिन में ज़्यादा से ज़्यादा 2",
    "अनुमति में बदलाव सहेजें",
    "browser.publish",
    "browser:sample.example:button:Publish",
  ]) {
    expect(html).toContain(detail);
  }
});

it("uses the refreshed approval after a stale answer", () => {
  const fresh = {
    ...request,
    input: structuredClone(request.input),
    updated_at: 2,
    facts: {
      ...request.facts,
      bound: "sample-version-2",
      shown: shown.map((item) =>
        item.label === "Rule" ? { ...item, before: "Allow without asking" } : item,
      ),
    },
  };
  answer.mockReturnValue({
    error: { code: "conflict", data: { changed: "since_seen", approval: fresh } },
  });
  const html = chat();
  expect(html).toContain("Allow without asking");
  expect(html).not.toContain("Always ask first");
  expect(html).toContain("This has changed since you opened it. Read it again before you answer.");
  expect(read).toHaveBeenCalledWith(
    "approvals.preview",
    { id: request.id, input: fresh.input },
    { enabled: false },
  );
});

it("shows when the earlier filter was omitted and keeps requester-written details separate", () => {
  const html = chat({
    ...request,
    facts: {
      ...request.facts,
      stamps: [],
      shown: [
        ...shown,
        { label: "Rule", text: "Allow without asking", written: true },
        { label: "Still asks", text: "about every payment on a web page, whatever this rule says" },
      ],
    },
  });
  const table = html.slice(0, html.indexOf("</table>"));
  expect(table).toMatch(/Action types<\/th><td[^>]*>Not recorded<\/td><td[^>]*>No action type filter<\/td>/);
  expect(table).not.toContain("Allow without asking");
  expect(html).toContain('data-written=""');
  expect(html).toContain("about every payment on a web page, whatever this rule says");
});

it("keeps the comparison read-only for members and reports a declined answer", () => {
  owner.mockReturnValue(false);
  const member = chat();
  expect(member).toContain("Existing permission");
  expect(member).toContain("Only the owner can answer this.");
  expect(member).not.toContain("Save permission change");
  const declined = chat({ ...request, state: "declined", answer_note: "Keep the sample rule." });
  expect(declined).toContain("You said no");
  expect(declined).toContain("Keep the sample rule.");
  expect(declined).not.toContain("Save permission change");
});

it.each(["permissions.save", "permissions.remove"] as const)(
  "keeps the normal approval review for %s outside an update",
  (tool) => {
    const html = chat({
      ...request,
      tool,
      input:
        tool === "permissions.save" ? { policy: { title: "New rule", rule: "ask" } } : { id: "pol-sample" },
      facts: { bound: "sample-version-1" },
    });
    expect(grantAsked).toHaveBeenCalledWith(expect.objectContaining({ tool }), undefined);
    expect(html).toContain("Allow this");
    expect(html).not.toContain("Existing permission");
  },
);
