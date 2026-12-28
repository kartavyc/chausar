import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Spend } from "@/features/content/spend";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const costs = { actual: [], estimates: [], limit: 0, outstanding: 0, unpriced: 0 };
const fixture = {
  owner: true,
  data: { ...costs, always_ask: false, revision: "one" } as typeof costs & {
    always_ask?: boolean;
    revision?: string;
  },
  write: vi.fn(),
};
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner }));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/engine", () => ({
  useOp: () => ({ data: fixture.data, refetch: vi.fn() }),
  useAction: (op: string, opts: { onSuccess: () => void }) => ({
    mutate: (input: unknown) => {
      fixture.write(op, input);
      opts.onSuccess();
    },
  }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
}));

let root: ReturnType<typeof createRoot>;
let container: Element;
const language = prefs.get().language;

beforeEach(() => {
  const doc = new Document();
  const create = doc.createElement.bind(doc);
  // Radix checks whether the checkbox is inside a form.
  doc.createElement = (name) => Object.assign(create(name), { closest: () => null });
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("HTMLFormElement", class {});
  vi.stubGlobal("getComputedStyle", () => ({ animationName: "none" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  container = doc.createElement("div");
  doc.body.appendChild(container);
  root = createRoot(container as unknown as HTMLElement);
  prefs.set((p) => ({ ...p, language: "en" }));
  fixture.data = { ...costs, always_ask: false, revision: "one" };
  fixture.owner = true;
  fixture.write.mockClear();
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language }));
  vi.unstubAllGlobals();
});

const render = () => act(async () => root.render(<Spend />));
const button = (name: string) => container.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0];
const checkbox = () => container.find((e) => e.getAttribute("role") === "checkbox")[0];
const click = (e: Element | undefined) =>
  act(async () => {
    expect(e).toBeDefined();
    dispatch(container, e!, "click", { button: 0 });
  });

it("saves explicit approval separately from a zero cap and shows the provider billing source", async () => {
  await render();
  expect(container.textContent).toContain("Each provider charges its connected account directly.");
  await click(button("Edit limit"));
  expect(container.textContent).toContain("Approval cannot raise this limit.");
  expect(checkbox()?.getAttribute("aria-checked")).toBe("false");
  await click(checkbox());
  expect(fixture.write).not.toHaveBeenCalled();
  await click(button("Save limit"));
  expect(fixture.write).toHaveBeenCalledWith("content.paid_limit", {
    units: 0,
    always_ask: true,
    revision: "one",
  });
  fixture.data = { ...costs, always_ask: true, revision: "two" };
  await render();
  expect(container.textContent).toContain("The owner must approve each paid media request");
  await click(button("Edit limit"));
  expect(checkbox()?.getAttribute("aria-checked")).toBe("true");
  await click(checkbox());
  await click(button("Save limit"));
  expect(fixture.write).toHaveBeenLastCalledWith("content.paid_limit", {
    units: 0,
    always_ask: false,
    revision: "two",
  });
});

it("blocks stale saves and removes the editor when ownership is revoked", async () => {
  await render();
  await click(button("Edit limit"));
  fixture.data = { ...costs, always_ask: true, revision: "new" };
  await render();
  expect(button("Save limit")?.attributes.has("disabled")).toBe(true);
  expect(container.textContent).toContain("Close and reopen");
  fixture.owner = false;
  await render();
  expect(button("Edit limit")).toBeUndefined();
  expect(checkbox()).toBeUndefined();
  expect(fixture.write).not.toHaveBeenCalled();
});

it("explains the rule in Hindi and detects a change of engine capabilities", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  await render();
  await click(button("सीमा बदलें"));
  expect(container.textContent).toContain("हर बार पूछें");
  expect(container.textContent).toContain("सीधे उससे जुड़े खाते से");
  fixture.data = costs;
  await render();
  expect(button("सीमा सहेजें")?.attributes.has("disabled")).toBe(true);
});

it("keeps the cap usable without offering approval controls on a legacy engine", async () => {
  fixture.data = costs;
  await render();
  await click(button("Edit limit"));
  expect(checkbox()).toBeUndefined();
  await click(button("Save limit"));
  expect(fixture.write).toHaveBeenCalledWith("content.paid_limit", { units: 0 });
});
