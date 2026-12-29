import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { EngineError, type Input, type Output } from "@/engine";
import { PlaybookRecovery } from "@/features/market/playbook-recovery";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

type Review = NonNullable<Output<"playbooks.change_review">>;
type Continue = Input<"playbooks.change_continue">;

const { read, continueChange, session } = vi.hoisted(() => ({
  read: vi.fn<(input: Input<"playbooks.change_review">) => Promise<Review | null>>(),
  continueChange: vi.fn<(input: Continue) => Promise<Output<"playbooks.change_continue">>>(),
  session: { owner: true, canAct: true, workspace: "ws_fixture" },
}));

vi.mock("@/engine", async (original) => {
  const { useMutation, useQuery } = await import("@tanstack/react-query");
  return {
    ...(await original<typeof import("@/engine")>()),
    useCurrentServer: () => ({ id: "fixture_engine" }),
    useWorkspace: () => ({ id: session.workspace }),
    useHas: (op: string) => op === "playbooks.change_review" || session.canAct,
    useOp: (op: string, input: Input<"playbooks.change_review">) =>
      useQuery({ queryKey: [op, session.workspace, input], queryFn: () => read(input) }),
    useAction: () => useMutation({ mutationFn: (input: Continue) => continueChange(input) }),
  };
});
vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useOwner: () => session.owner,
}));

const installation = "install_fixture";
const resolved = vi.fn();
const check = "Check current changes";
const resume = "Resume interrupted change";
const ordinary = "Continue reviewed change";
const discard = "Keep installed version";
const proof: Review = {
  fingerprint: "first-read",
  direction: "update",
  from_version: "1.0",
  to_version: "1.1",
  status: "needs_owner",
  can_discard: false,
  resolution: { kind: "verified_prefix", part: "monthly", operation: null },
  actions: [
    {
      key: "weekly",
      title: "Weekly checklist",
      kind: "workflow",
      status: "recorded",
      id: "workflow_fixture",
      operation: "workflows.save",
    },
    { key: "monthly", title: "Monthly report", kind: "workflow", status: "not_started", operation: "" },
  ],
  parts: [
    {
      key: "weekly",
      title: "Weekly checklist",
      kind: "workflow",
      what: "updated",
      says: "Update the weekly checklist.",
    },
  ],
};
const ambiguous: Review = {
  ...proof,
  fingerprint: "ambiguous",
  resolution: null,
  actions: [
    {
      key: "weekly",
      title: "Weekly checklist",
      kind: "workflow",
      status: "unconfirmed",
      operation: "workflows.save",
      error: "The last operation did not return a result.",
    },
  ],
};
const unwritten: Review = {
  ...ambiguous,
  fingerprint: "unwritten",
  direction: "rollback",
  from_version: "1.1",
  to_version: "1.0",
  can_discard: true,
  resolution: { kind: "unwritten_step", part: "weekly", operation: "workflows.save" },
  actions: ambiguous.actions.map((entry) => ({ ...entry, status: "failed", error: "The save failed." })),
};

let host: Element;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
const initialLanguage = prefs.get().language;

beforeEach(() => {
  Object.assign(session, { owner: true, canAct: true, workspace: "ws_fixture" });
  read.mockReset().mockResolvedValue(proof);
  continueChange.mockReset().mockResolvedValue({ outcome: "updated" });
  resolved.mockReset();
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.body;
  root = createRoot(host as unknown as HTMLElement);
  client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
});

afterEach(async () => {
  await act(() => root.unmount());
  client.clear();
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.unstubAllGlobals();
});

const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));

async function show() {
  await act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <PlaybookRecovery installation={installation} onResolved={resolved} />
      </QueryClientProvider>,
    ),
  );
  await settle();
}

async function press(label: string, clicks = 1) {
  const target = button(label);
  expect(target, label).toBeDefined();
  if (!target) throw new Error(`Missing button ${label}`);
  await act(async () => {
    for (let i = 0; i < clicks; i++) dispatch(host, target, "click", { button: 0 });
  });
  await settle();
}

it("checks a verified prefix again, shows its consequences, and resumes once with the displayed fingerprint", async () => {
  read.mockResolvedValueOnce(proof).mockResolvedValueOnce({ ...proof, fingerprint: "checked" });
  await show();
  expect(host.textContent).toContain("Resuming keeps them and applies the rest of the reviewed change.");
  expect(host.textContent).toContain("Weekly checklist");
  expect(host.textContent).toContain("Next partMonthly report");
  expect(host.textContent).toContain("workflows.save");
  expect(host.textContent).toContain("Update the weekly checklist.");
  expect(button(resume)).toBeUndefined();
  expect(button(ordinary)).toBeUndefined();
  expect(button(discard)).toBeUndefined();
  await press(check);
  expect(read.mock.calls).toEqual([[{ installation }], [{ installation }]]);
  expect(continueChange).not.toHaveBeenCalled();
  expect(host.textContent).toContain("Current changes checked. Review the details above before resuming.");
  await press(resume, 2);
  expect(continueChange.mock.calls).toEqual([[{ installation, fingerprint: "checked", resolve: true }]]);
  expect(resolved).toHaveBeenCalledOnce();
});

it("shows an unwritten step and separate discard consequence in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  read.mockResolvedValue(unwritten);
  await show();
  expect(host.textContent).toContain("1.1 से 1.0 पर वापस जाएँ");
  expect(host.textContent).toContain("रुके हुए चरण में कोई बदलाव सहेजा नहीं गया");
  expect(host.textContent).toContain("उस हिस्से को दोबारा आज़माया जाएगा");
  expect(host.textContent).toContain("इंस्टॉल किया गया संस्करण रखने पर यह संस्करण बदलाव समाप्त हो जाएगा");
  expect(host.textContent).toContain("रुकी हुई कार्रवाईworkflows.save");
  expect(host.textContent).toContain("कार्रवाई में गड़बड़ी दर्ज हुई");
  expect(button("रुका हुआ बदलाव फिर शुरू करें")).toBeUndefined();
  await press("मौजूदा बदलाव जाँचें");
  expect(continueChange).not.toHaveBeenCalled();
  await press("रुका हुआ बदलाव फिर शुरू करें");
  expect(continueChange.mock.calls).toEqual([[{ installation, fingerprint: "unwritten", resolve: true }]]);
});

it("keeps unconfirmed effects visible when a fresh read no longer supports resume", async () => {
  read.mockResolvedValueOnce(proof).mockResolvedValue(ambiguous);
  await show();
  await press(check);
  expect(host.textContent).toContain("Chausar cannot safely resume this version change.");
  expect(host.textContent).toContain("Result unconfirmed");
  expect(host.textContent).toContain("The last operation did not return a result.");
  expect(button("Open part")).toBeDefined();
  for (const label of [check, resume, ordinary, discard]) expect(button(label)).toBeUndefined();
  expect(continueChange).not.toHaveBeenCalled();
});

it("keeps evidence visible and blocks recovery actions after a failed read", async () => {
  read.mockResolvedValue(unwritten);
  await show();
  read.mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "The check is unavailable." }));
  await press(check);
  expect(host.textContent).toContain("The check is unavailable.");
  expect(host.textContent).toContain("Weekly checklist");
  expect(button(resume)).toBeUndefined();
  expect(button(discard)?.getAttribute("disabled")).toBe("");
  expect(continueChange).not.toHaveBeenCalled();
  await press(check);
  await press(resume);
  expect(continueChange).toHaveBeenCalledOnce();
});

it("invalidates a checked snapshot on refresh and requires another fresh review after a conflict", async () => {
  continueChange.mockRejectedValueOnce(new EngineError({ code: "conflict", message: "The change moved." }));
  await show();
  await press(check);
  read.mockResolvedValue({ ...proof, fingerprint: "changed" });
  await act(async () => void (await client.invalidateQueries({ queryKey: ["playbooks.change_review"] })));
  await settle();
  expect(button(resume)).toBeUndefined();
  expect(host.textContent).toContain("This review is out of date.");
  await press(check);
  await press(resume);
  expect(button(resume)?.getAttribute("disabled")).not.toBeNull();
  expect(host.textContent).toContain("This review is out of date.");
  read.mockResolvedValue({ ...proof, fingerprint: "latest" });
  await press(check);
  expect(continueChange).toHaveBeenCalledOnce();
  await press(resume);
  expect(continueChange.mock.calls).toEqual([
    [{ installation, fingerprint: "changed", resolve: true }],
    [{ installation, fingerprint: "latest", resolve: true }],
  ]);
});

it("shows the new review after another interruption and clears confirmation on access changes", async () => {
  await show();
  await press(check);
  continueChange.mockResolvedValueOnce({ outcome: "recovery_required", error: "The change stopped again." });
  read.mockResolvedValue({ ...proof, fingerprint: "interrupted" });
  await press(resume);
  expect(host.textContent).toContain("The change stopped again.");
  expect(button(resume)).toBeUndefined();
  expect(resolved).not.toHaveBeenCalled();
  await press(check);
  session.owner = false;
  await show();
  expect(host.textContent).toContain("The workspace owner can review this version change.");
  expect(button(check)).toBeUndefined();
  expect(host.textContent).not.toContain("Weekly checklist");
  session.owner = true;
  await show();
  expect(button(resume)).toBeUndefined();
  await press(check);
  session.workspace = "other_fixture";
  await show();
  expect(button(resume)).toBeUndefined();
  session.canAct = false;
  await show();
  expect(button(check)).toBeUndefined();
  expect(continueChange).toHaveBeenCalledOnce();
});

it.each([
  { label: ordinary, discard: false },
  { label: discard, discard: true },
])("preserves the ordinary request for $label", async ({ label, discard }) => {
  read.mockResolvedValue({
    ...proof,
    status: "can_continue",
    resolution: null,
    can_discard: true,
    actions: proof.actions.map((entry) => ({ ...entry, status: "not_started", id: null, operation: "" })),
  });
  await show();
  expect(button(check)).toBeUndefined();
  expect(button(resume)).toBeUndefined();
  await press(label);
  expect(continueChange.mock.calls).toEqual([[{ installation, fingerprint: "first-read", discard }]]);
  expect(resolved).toHaveBeenCalledOnce();
});

it("blocks continue and discard when an ordinary recovery review changes in the background", async () => {
  const ready = { ...proof, status: "can_continue", resolution: null, can_discard: true } as const;
  read.mockResolvedValue(ready);
  await show();
  read.mockResolvedValue({ ...ready, fingerprint: "later" });
  await act(async () => void (await client.invalidateQueries({ queryKey: ["playbooks.change_review"] })));
  await settle();
  expect(host.textContent).toContain("This review is out of date.");
  for (const label of [ordinary, discard]) expect(button(label)?.getAttribute("disabled")).toBe("");
  await press(check);
  expect(continueChange).not.toHaveBeenCalled();
  await press(ordinary, 2);
  expect(continueChange.mock.calls).toEqual([[{ installation, fingerprint: "later", discard: false }]]);
  expect(resolved).toHaveBeenCalledOnce();
});
