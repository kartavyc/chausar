import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Choice, Provider } from "@/contracts";
import { Backups, backupRoute } from "@/features/ai/backups";
import { prefs } from "@/kit/prefs";
import { Document, type Element, dispatch } from "./fake-dom";

const save = vi.hoisted(() => vi.fn());
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: (op: string) => ({ mutate: (input: unknown) => save(op, input), reset: vi.fn() }),
}));

// Replace the portal and picker controls, keeping the editor and its operation payload real.
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  IconButton: ({ label, onClick, disabled }: { label: string; onClick: () => void; disabled: boolean }) => (
    <button disabled={disabled} onClick={onClick}>
      {label}
    </button>
  ),
  Checkbox: ({
    label,
    checked,
    onChange,
    disabled,
  }: {
    label: string;
    checked: boolean;
    onChange: (v: boolean) => void;
    disabled: boolean;
  }) => (
    <button role="checkbox" aria-checked={checked} disabled={disabled} onClick={() => onChange(!checked)}>
      {label}
    </button>
  ),
}));
vi.mock("@/features/ai/model-pick", () => ({
  ModelPick: ({ list, onChange }: { list: Provider[]; onChange: (choice: Choice) => void }) =>
    list.map(({ id }) => (
      <button key={id} onClick={() => onChange({ provider_id: id, model: "sample" })}>
        {id}
      </button>
    )),
}));

const account = (id: string): Provider => ({
  id,
  name: id,
  connected: true,
  answered_at: 5,
  state: "ready",
  custom: true,
  default: false,
  kind: "local",
  limits: [],
  backup_revision: id + "-revision",
  account: id + "@example.test",
  base_url: "https://gateway.example.test/private/path?user=hidden",
  models: [
    {
      id: "sample",
      name: "Chat",
      capabilities: { tools: false, images: false, steer: false, reasoning: false },
    },
  ],
});
const north = account("North");
const south = account("South");
const blocked = { ...account("West"), works_here: false };
const before = prefs.get();
let container: Element;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  save.mockClear();
  const doc = new Document();
  doc.defaultView = { document: doc, HTMLIFrameElement: class {} };
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  container = doc.createElement("div");
  doc.body.appendChild(container);
  root = createRoot(container as unknown as HTMLElement);
});
afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
  prefs.set(before);
});

const render = (list: Provider[] = [north, south, blocked], saved: Choice[] = [], primary = "Main") =>
  act(() => root.render(<Backups list={list} saved={saved} primary={primary} />));
const button = (text: string) =>
  container.find((el) => el.tagName === "BUTTON" && el.textContent === text)[0];
const click = async (text: string) => {
  const control = button(text);
  expect(control, text).toBeDefined();
  await act(() => void dispatch(container, control!, "click", { button: 0 }));
};
const consent = (name: string) => `Allow ${name} to receive future conversation content automatically`;
const disabled = () => button("Save backups")!.getAttribute("disabled") !== null;
const add = async (id: string) => {
  await click(id);
  await click("Add backup");
};

it("requires a separate decision for each new recipient, pins the reviewed order and never sends the endpoint", async () => {
  await render();
  await click("Edit backups");
  expect(button("West")).toBeUndefined();
  await add("North");
  expect(container.textContent).toContain("North@example.test · https://gateway.example.test · sample");
  expect(container.textContent).not.toContain("private/path");
  expect(container.textContent).not.toContain("hidden");
  expect(disabled()).toBe(true);
  await click(consent("North"));
  await add("South");
  expect(disabled()).toBe(true);
  await click(consent("South"));
  await click("Move South · Chat up");
  await click(consent("North"));
  expect(disabled()).toBe(true);
  await click(consent("North"));
  expect(save).not.toHaveBeenCalled();
  await click("Save backups");
  expect(save).toHaveBeenCalledExactlyOnceWith("providers.set_fallback", {
    previous: [],
    providers: [
      { id: "South", model: "sample" },
      { id: "North", model: "sample" },
    ],
    reviewed: ["South-revision", "North-revision"],
  });
});

it("invalidates a checked recipient after replacement, lost access, a new default, or an edit elsewhere", async () => {
  await render();
  await click("Edit backups");
  await add("North");
  await click(consent("North"));
  expect(disabled()).toBe(false);
  await render([{ ...north, backup_revision: "replaced" }]);
  expect(button(consent("North"))!.getAttribute("aria-checked")).toBe("false");
  expect(container.textContent).toContain("Review this backup again.");
  expect(disabled()).toBe(true);
  await click(consent("North"));
  await render([{ ...north, backup_revision: "replaced", works_here: false }]);
  expect(disabled()).toBe(true);
  expect(container.textContent).toContain("Skipped here");
  await render([{ ...north, backup_revision: "replaced" }], [], "North");
  expect(disabled()).toBe(true);
  await render([{ ...north, backup_revision: "replaced" }], [{ provider_id: "West" }]);
  expect(disabled()).toBe(true);
  await click("Cancel");
  await render();
  await click("Edit backups");
  await add("North");
  expect(disabled()).toBe(true);
  expect(save).not.toHaveBeenCalled();
});

it("allows removal even when every account is blocked and shows the decision in Hindi", async () => {
  prefs.set({ ...before, language: "hi" });
  const saved = [{ provider_id: "West" }];
  await render([blocked], saved);
  expect(container.textContent).toContain("यहाँ इस्तेमाल नहीं होगा");
  await click("वैकल्पिक खाते बदलें");
  expect(container.textContent).toContain("वैकल्पिक खाते जोड़ना ज़रूरी नहीं है");
  await render([blocked, north], saved);
  await click("North");
  await click("विकल्प जोड़ें");
  expect(button("North को आगे की बातचीत अपने आप भेजने की अनुमति दें")).toBeDefined();
  expect(save).not.toHaveBeenCalled();
  prefs.set({ ...before, language: "en" });
  await render([blocked, north], saved);
  await click("Cancel");
  await render([blocked], saved);
  await click("Edit backups");
  await click("Remove West");
  await click("Save backups");
  expect(save).toHaveBeenCalledExactlyOnceWith("providers.set_fallback", {
    previous: saved,
    providers: [],
    reviewed: [],
  });
});

it("excludes blocked, retired and duplicate routes without hiding a later usable model", () => {
  expect(
    backupRoute([north, south, blocked], "South", [
      { provider_id: "South" },
      { provider_id: "West" },
      { provider_id: "North", model: "retired" },
      { provider_id: "North", model: "sample" },
      { provider_id: "North" },
    ]),
  ).toBe("North · Chat");
});
