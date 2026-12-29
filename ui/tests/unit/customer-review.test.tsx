import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { FieldDef } from "@/contracts";
import { ReviewEdit, carryEdits, versionConflict } from "@/features/customers/review-edit";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  workspace: "local",
  mayWrite: true,
  latest: {
    id: "shop",
    workspace_id: "local",
    type: "customer",
    version: 3,
    created_at: 1,
    updated_at: 2,
    archived: false,
    title: "North Studio",
    state: "active",
    fields: { email: "new@example.test" },
  },
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: fixture.workspace }),
  useOp: (name: string) => (name === "objects.get" ? { data: fixture.latest } : {}),
}));
vi.mock("@/shell/role", () => ({
  useCan: () => (op: string) => op === "objects.get" || fixture.mayWrite,
}));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));

beforeEach(() => {
  fixture.workspace = "local";
  fixture.mayWrite = true;
  fixture.latest.state = "active";
});
afterEach(() => prefs.set((p) => ({ ...p, language: "en" })));

const view = (update = false) =>
  renderToStaticMarkup(
    <ReviewEdit
      opened={{ ...fixture.latest, version: 1, fields: { email: "old@example.test" } }}
      fields={[{ key: "email", title: "Email", kind: "email" } as FieldDef]}
      update={update}
      accept={vi.fn()}
    />,
  );

it("keeps only the owner's changes, including clears, when a lead was edited elsewhere", () => {
  const opened = { name: "North", company: "Studio", source: "referral", phone: "111" };
  const draft = { ...opened, name: "North Studio", source: null };
  const latest = { name: "North", company: "Workshop", source: "event", email: "new@example.test" };
  expect(carryEdits(opened, draft, latest)).toEqual({ ...latest, name: "North Studio", source: null });
  expect(
    carryEdits({ tags: ["old", "gone"] }, { tags: ["gone", "mine"] }, { tags: ["old", "their", "mine"] }),
  ).toEqual({ tags: ["their", "mine"] });
});

it.each(["en", "hi"] as const)("shows the new value and a separate review action in %s", (language) => {
  prefs.set((p) => ({ ...p, language }));
  const html = view();
  expect(html).toContain("new@example.test");
  expect(html).not.toContain("old@example.test");
  expect(html).toContain(language === "en" ? "Keep my edits" : "मेरे बदलाव रखें");
  fixture.latest.state = "paused";
  const paused = view(true);
  expect(paused).toContain(language === "en" ? "Keep this draft open" : "यह मसौदा खुला रखें");
  expect(paused).not.toMatch(/Keep my edits|मेरे बदलाव रखें/);
});

it("never carries edits or shows cached details after losing the workspace or the right to edit", () => {
  fixture.workspace = "other";
  expect(view()).not.toMatch(/North Studio|new@example.test|Keep my edits/);
  fixture.workspace = "local";
  fixture.mayWrite = false;
  expect(view()).not.toMatch(/North Studio|new@example.test|Keep my edits/);
});

it("keeps ordinary corrections editable when a duplicate field blocks the save", () => {
  expect(versionConflict({ code: "conflict", data: { field: "email", existing_id: "other" } })).toBe(false);
  expect(versionConflict({ code: "conflict", data: { version: 3 } })).toBe(true);
});
