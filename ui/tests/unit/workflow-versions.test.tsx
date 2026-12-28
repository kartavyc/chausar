import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { WorkflowVersion, WorkflowView } from "@/contracts";
import type { Names } from "@/features/workflows/names";
import type { Editing } from "@/features/workflows/use-editing";
import { VersionPreview } from "@/features/workflows/version-preview";
import { VersionsSide } from "@/features/workflows/versions-side";
import type { MenuItem } from "@/kit";
import { prefs } from "@/kit/prefs";

const env = vi.hoisted(() => ({
  owner: true,
  latest: 50,
  revoked: false,
  listedHash: "hash-1",
  graphHash: "hash-1",
  read: vi.fn(),
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({ mutate: vi.fn() }),
  useOp: env.read,
}));
vi.mock("@/shell/layout", async (original) => ({
  ...(await original<typeof import("@/shell/layout")>()),
  useNarrow: () => true,
}));
vi.mock("@/shell/role", () => ({ useMay: () => env.owner }));
vi.mock("@/features/workflows/names", () => ({ useNames: () => ({}) }));
vi.mock("@/features/workflows/canvas", () => ({ Canvas: () => null }));
vi.mock("@/features/workflows/side", () => ({ Side: ({ children }: { children: ReactNode }) => children }));
// Render the actions normally mounted in portals so the test can inspect each version's choices.
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: () => null,
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <>
      {children}
      {actions}
    </>
  ),
  Menu: ({ items }: { items: MenuItem[] }) =>
    items.map(
      (item) =>
        item && typeof item === "object" && "label" in item && <button key={item.label}>{item.label}</button>,
    ),
}));

const initial = prefs.get();
const id = "wfl_proof";
const editing = {
  def: { nodes: [], edges: [] },
  saving: "saved",
  hash: () => "draft",
  restore: vi.fn(),
} as unknown as Editing;
const workflow = () =>
  ({
    id,
    version: env.latest,
    state: "live",
    live_version: 1,
    definition: editing.def,
    problems: [],
  }) as unknown as WorkflowView;

env.read.mockImplementation((op, input, options) => {
  if (op === "workflows.get")
    return { data: { ...workflow(), shown_version: input.version, hash: env.graphHash } };
  if (op !== "workflows.versions") throw new Error(op);
  // Even a server that ignores limits and sends the full history must never offer a 51st choice.
  const all: WorkflowVersion[] = Array.from({ length: env.latest }, (_, i) => ({
    version: env.latest - i,
    workflow_id: id,
    hash: i === env.latest - 1 ? env.listedHash : "hash-" + (env.latest - i),
    by: "owner",
    hands: [],
    live: i === env.latest - 1,
    created_at: 1,
    updated_at: 1,
  }));
  return { data: options.select(all), error: env.revoked ? { message: "Access revoked" } : null };
});

afterEach(() => {
  prefs.set(initial);
  env.latest = 50;
  env.revoked = false;
  env.owner = true;
  env.listedHash = "hash-1";
  env.graphHash = "hash-1";
  env.read.mockClear();
});

const panel = () =>
  renderToStaticMarkup(
    <VersionsSide
      workflow={workflow()}
      editing={editing}
      canRestore={env.owner}
      onPreview={vi.fn()}
      onPick={vi.fn()}
      onClose={vi.fn()}
    />,
  );
const preview = (hash = "hash-1") =>
  renderToStaticMarkup(
    <VersionPreview
      id={id}
      version={1}
      hash={hash}
      editing={editing}
      draft={editing.def}
      canRestore={env.owner}
      names={{} as Names}
      view="list"
      onClose={vi.fn()}
    />,
  );

it("shows only the newest 50, including the draft, without an older page", () => {
  env.latest = 49;
  expect(panel()).not.toContain("Showing the latest 50 versions.");
  env.latest = 50;
  expect(panel()).toContain(">Version 1<");
  env.latest = 51;
  const html = panel();
  expect(html).toContain("Showing the latest 50 versions.");
  expect(html).toContain("Version 1 is still live.");
  expect(html.match(/>Version \d+</g)).toHaveLength(50);
  expect(html).toContain(">Version 51<");
  expect(html).toContain(">Version 2<");
  expect(html).not.toContain(">Version 1<");
  expect(html).not.toContain("Older versions");
  expect(html.match(/Bring this one back/g)).toHaveLength(49);
  expect(env.read.mock.calls.every(([, input]) => input.id === id && !("before" in input))).toBe(true);

  env.owner = false;
  prefs.set({ ...initial, language: "hi" });
  const hindi = panel();
  expect(hindi).toContain("सबसे नए 50 संस्करण दिख रहे हैं।");
  expect(hindi).toContain("संस्करण 1 अब भी चालू है।");
  expect(hindi.match(/संस्करण की झलक देखें/g)).toHaveLength(50);
  expect(hindi).not.toContain("इसे वापस लाएँ");
  expect(hindi).not.toContain("इसे चालू करें");
});

it("withdraws restore when review access changes or a new save displaces the preview", () => {
  expect(preview()).toContain("Bring this one back");
  env.owner = false;
  expect(preview()).not.toContain("Bring this one back");
  env.owner = true;
  env.latest = 51;
  const expired = preview();
  expect(expired).toContain("no longer among the latest 50");
  expect(expired).not.toContain("Bring this one back");
  expect(env.read).toHaveBeenLastCalledWith("workflows.get", { id, version: 1 }, { enabled: false });
  prefs.set({ ...initial, language: "hi" });
  expect(preview()).toContain("यह संस्करण अब सबसे नए 50 संस्करणों में नहीं है।");
  expect(editing.restore).not.toHaveBeenCalled();
});

it.each(["listedHash", "graphHash"] as const)("requires a fresh preview when %s changes", (arrival) => {
  expect(preview()).toContain("This version has no steps.");
  env[arrival] = "revised";
  const changed = preview();
  expect(changed).toContain("The workflow changed during review.");
  expect(changed).toContain(' disabled=""');
  expect(changed).not.toContain("This version has no steps.");

  env.listedHash = env.graphHash = "revised";
  expect(preview()).toContain("The workflow changed during review.");
  const reopened = preview("revised");
  expect(reopened).toContain("Bring this one back");
  expect(reopened).not.toContain(' disabled=""');
});

it("hides cached rows and the open graph if the workspace refuses a refresh", () => {
  env.revoked = true;
  expect(panel()).toContain("Access revoked");
  expect(panel()).not.toContain("Preview version");
  expect(preview()).toContain("Access revoked");
  expect(preview()).not.toContain("Bring this one back");
  expect(preview()).not.toContain("This version has no steps.");
});
