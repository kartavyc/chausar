import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import type { ApprovalDefaults } from "@/contracts";
import { ApprovalDefaultsSection } from "@/features/permissions/approval-defaults";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  online: true,
  supported: true,
  hostOwner: true as boolean | undefined,
  data: {} as ApprovalDefaults,
  read: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "fictional-studio" }),
  useStatus: () => ({ state: fixture.online ? "online" : "connecting" }),
  useHasAll: () => fixture.supported,
  useAction: () => ({ isPending: false }),
  useOp: (op: string, input: unknown, options: unknown) => {
    fixture.read(op, input, options);
    return { data: op === "people.me" ? { role: "owner", host_owner: fixture.hostOwner } : fixture.data };
  },
}));

const view = () => renderToStaticMarkup(<ApprovalDefaultsSection />);

beforeEach(() => {
  fixture.online = true;
  fixture.supported = true;
  fixture.hostOwner = true;
  fixture.data = {
    workspace_id: "fictional-studio",
    revision: "fixture-revision",
    account: "ask_external",
    effective: "ask_external",
    customized: false,
  };
  fixture.read.mockClear();
  const originalPrefs = prefs.get();
  prefs.set({ ...originalPrefs, language: "en" });
  return () => prefs.set(originalPrefs);
});

it.each([{ hostOwner: false }, { hostOwner: undefined }, { online: false }, { supported: false }])(
  "keeps controls and reads gated on confirmed local ownership and support (%o)",
  (access) => {
    Object.assign(fixture, access);
    expect(view()).toBe("");
    expect(fixture.read.mock.calls.map(([op]) => op)).toEqual(["people.me"]);
  },
);

it("renders live inheritance and the standing rule exception", () => {
  const html = view();
  expect(fixture.read).toHaveBeenCalledWith("permissions.approval_defaults", {}, { topics: ["settings"] });
  expect(html).toContain("Ask before sending or publishing");
  expect(html).toContain("Following the account default.");
  expect(html).toContain("Customize this workspace");
  expect(html).toContain("A matching rule can allow sending, publishing or changes without asking.");
  expect(html).toContain("Agent limits still apply in every mode.");
});

it("renders mode labels and inheritance controls in Hindi", () => {
  fixture.data = { ...fixture.data, account: "ask_changes", effective: "ask_changes" };
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(view()).toContain("बदलाव करने से पहले भी पूछें");

  fixture.data = { ...fixture.data, customized: true };
  const html = view();
  expect(html).toContain("मंज़ूरी की डिफ़ॉल्ट सेटिंग्स");
  expect(html).toContain("कार्यक्षेत्र की मंज़ूरी सेटिंग");
  expect(html).toContain("इस कार्यक्षेत्र की अपनी सेटिंग लागू है।");
  expect(html).toContain("खाते की डिफ़ॉल्ट सेटिंग इस्तेमाल करें");
});

it("hides edit controls for a response from another workspace", () => {
  fixture.data = { ...fixture.data, workspace_id: "other-studio" };
  const html = view();
  expect(html).not.toContain('role="combobox"');
  expect(html).not.toContain("Customize this workspace");
});
