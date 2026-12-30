import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { PrimaryPool } from "@/features/ai/primary-pool";
import { prefs } from "@/kit/prefs";
import { Document, type Element, dispatch } from "./fake-dom";

const save = vi.hoisted(() => vi.fn());
const snapshot = () => ({
  revision: "review",
  enabled: false,
  available: true,
  logins: ["Shop", "Studio"].map((name, i) => ({
    name,
    account: name + "@example.test",
    choice: { provider_id: name, model: "model-a" },
    remaining: i ? 8050 : null,
    revision: "approved-" + name,
    approved: false,
  })),
});
let pool = snapshot();
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHasAll: () => true,
  useOp: () => ({ data: pool }),
  useAction: (op: string) => ({ mutate: (input: unknown) => save(op, input), reset: vi.fn() }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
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
    <button role="checkbox" disabled={disabled} aria-checked={checked} onClick={() => onChange(!checked)}>
      {label}
    </button>
  ),
}));

const before = prefs.get();
let container: Element;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  save.mockClear();
  pool = snapshot();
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
const render = () => act(() => root.render(<PrimaryPool id="agent-a" />));
const button = (text: string) =>
  container.find((el) => el.tagName === "BUTTON" && el.textContent === text)[0];
const click = async (text: string) => {
  const control = button(text);
  expect(control, text).toBeDefined();
  await act(() => void dispatch(container, control!, "click", { button: 0 }));
};
const disabled = () => button("Use selected accounts")!.getAttribute("disabled") !== null;

it("requires each exact login and shows cost, unavailable quota and model before consent", async () => {
  await render();
  expect(container.textContent).toContain("model-a");
  expect(container.textContent).toContain("Studio@example.test");
  expect(container.textContent).toContain("No current reading");
  expect(container.textContent).toContain("80.5% left at last check");
  await click("Review accounts");
  expect(container.textContent).toContain("Charges may apply");
  await click("Allow Studio to receive new chats");
  expect(disabled()).toBe(true);
  await click("Allow Shop to receive new chats");
  expect(disabled()).toBe(false);
  expect(save).not.toHaveBeenCalled();
  await click("Use selected accounts");
  expect(save).toHaveBeenCalledExactlyOnceWith("agents.set_ai_pool", {
    id: "agent-a",
    revision: "review",
    reviewed: ["approved-Shop", "approved-Studio"],
  });
});

it("invalidates a changed review and lets the owner switch off after revocation in Hindi", async () => {
  await render();
  await click("Review accounts");
  await click("Allow Shop to receive new chats");
  await click("Allow Studio to receive new chats");
  pool = { ...pool, revision: "replaced" };
  await render();
  expect(disabled()).toBe(true);
  expect(container.textContent).toContain("Accounts changed");
  await click("Cancel");
  prefs.set({ ...before, language: "hi" });
  pool = { ...pool, enabled: true, available: false, logins: [] };
  await render();
  expect(container.textContent).toContain("अपने आप खाता चुनना रुका हुआ है");
  await click("नई चैट के लिए बंद करें");
  expect(save).toHaveBeenCalledExactlyOnceWith("agents.set_ai_pool", {
    id: "agent-a",
    revision: "replaced",
    reviewed: [],
  });
});

it("reopens a review with only previously approved accounts selected", async () => {
  pool = { ...pool, enabled: true, logins: pool.logins.map((login, i) => ({ ...login, approved: i === 0 })) };
  await render();
  await click("Review accounts");
  expect(button("Allow Shop to receive new chats")!.getAttribute("aria-checked")).toBe("true");
  expect(button("Allow Studio to receive new chats")!.getAttribute("aria-checked")).toBe("false");
  expect(disabled()).toBe(true);
  expect(save).not.toHaveBeenCalled();
});
