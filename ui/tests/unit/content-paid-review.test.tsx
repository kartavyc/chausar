import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Form } from "@/features/content/generate";
import { Spend } from "@/features/content/spend";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const costs = { actual: [], estimates: [], limit: 0, outstanding: 0, unpriced: 0 };
const fixture = {
  owner: true,
  data: { ...costs, always_ask: false, revision: "one" } as typeof costs & {
    open_limit?: number | null;
    open_units?: number;
    pending_estimates?: { currency: string; minor: number }[];
    pending_unpriced?: number;
    ask_kinds?: string[];
    always_ask?: boolean;
    revision?: string;
  },
  write: vi.fn(),
};
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner }));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/features/content/common", () => ({ TOPICS: ["content"], Pick: () => null }));
vi.mock("@/features/chat/spoken-text", () => ({ SpokenText: () => null }));
vi.mock("@/engine", () => ({
  useHas: () => true,
  useOp: (op: string) => ({
    data:
      op === "content.providers"
        ? [
            {
              id: "fal",
              title: "fal",
              kinds: ["image"],
              connected: true,
              paid: true,
              cost_note: "Fixture",
              options: [{ kind: "image", max_count: 1, aspects: [], seconds: [] }],
            },
          ]
        : fixture.data,
    refetch: vi.fn(),
  }),
  useAction: (op: string, opts: { onSuccess: (output?: unknown, input?: unknown) => void }) => ({
    mutate: (input: unknown) => {
      fixture.write(op, input);
      if (op === "content.generate_quote") {
        opts.onSuccess(
          { provider: "fal", model: "fixture", paid: true, basis: "Fixture", amount: null },
          input,
        );
      } else if (op !== "content.generate") opts.onSuccess();
      // Lose the generation reply. Another click must use the original key.
    },
  }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Select: () => null,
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
  doc.createElement = (name) => Object.assign(create(name), { closest: () => null, scrollIntoView: vi.fn() });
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

it("separates pending quotes and unknown prices, and requires explicit workspace opt-in", async () => {
  fixture.data = {
    ...fixture.data,
    open_units: 3,
    open_limit: null,
    pending_estimates: [
      { currency: "USD", minor: 13 },
      { currency: "INR", minor: 82 },
    ],
    pending_unpriced: 1,
    outstanding: 3,
  };
  await render();
  expect(container.textContent).toContain("3, no limit set");
  expect(container.textContent).toContain("Pending without an estimate · 1");
  expect(container.textContent).toContain("0.13 USD");
  expect(container.textContent).toContain("0.82 INR");
  expect(container.textContent).toContain("None recorded");
  await click(button("Edit limit"));
  await click(checkbox());
  expect(button("Save limit")?.attributes.has("disabled")).toBe(true);
  await click(checkbox());
  await click(button("Save limit"));
  expect(fixture.write).toHaveBeenCalledWith("content.paid_limit", {
    units: 0,
    open_limit: "off",
    always_ask: false,
    revision: "one",
  });
});

it("preserves a workspace zero and blocks a stale disable across screens", async () => {
  fixture.data = { ...fixture.data, limit: 8, open_units: 0, open_limit: 0 };
  await render();
  expect(container.textContent).toContain("0 of 0");
  await click(button("Edit limit"));
  expect(checkbox()?.getAttribute("aria-checked")).toBe("true");
  await click(button("Save limit"));
  expect(fixture.write).toHaveBeenCalledWith("content.paid_limit", {
    units: 8,
    open_limit: { units: 0 },
    always_ask: false,
    revision: "one",
  });
  await click(button("Edit limit"));
  await click(checkbox());
  fixture.data = { ...fixture.data, revision: "two", open_limit: 2 };
  await render();
  expect(button("Save limit")?.attributes.has("disabled")).toBe(true);
  expect(fixture.write).toHaveBeenCalledTimes(1);
});

it("retains a direct confirmation key when the reply is lost and starts fresh for a new order", async () => {
  fixture.data = { ...fixture.data, open_units: 1, open_limit: 3, ask_kinds: ["image"] };
  const show = (key: number) =>
    act(async () =>
      root.render(<Form key={key} fixedKind="image" initialPrompt="Woven cloth" onClose={vi.fn()} />),
    );
  await show(1);
  await click(button("See the price"));
  expect(container.textContent).toContain("1 of 3");
  expect(container.textContent).toContain("automated run limit does not apply");
  expect(container.textContent).toContain("The price is not known");
  expect(container.textContent).toContain("charge your account without an estimate");
  expect(container.textContent).toContain("Your confirmation here covers this order only");
  expect(fixture.write).toHaveBeenCalledTimes(1);
  await click(button("Agree and make it"));
  fixture.data.open_units = 3;
  await show(1);
  expect(container.textContent).toContain("no room for this new order");
  await click(button("Agree and make it"));
  const first = fixture.write.mock.calls[1]!;
  expect(first).toMatchObject([
    "content.generate",
    { order_key: expect.any(String), confirm_cost: true, expected_quote: { amount: null } },
  ]);
  expect(fixture.write.mock.calls[2]).toEqual(first);
  await show(2);
  await click(button("See the price"));
  await click(button("Agree and make it"));
  expect(fixture.write.mock.calls[4]![1].order_key).not.toEqual(first[1].order_key);
});

it("omits new order fields when connected to a per-run-only engine", async () => {
  await act(async () =>
    root.render(<Form fixedKind="image" initialPrompt="Woven cloth" onClose={vi.fn()} />),
  );
  await click(button("See the price"));
  await click(button("Agree and make it"));
  expect(fixture.write.mock.calls[1]![1]).not.toHaveProperty("order_key");
});

it("previews selected types, retains them under the global rule and clears them explicitly", async () => {
  fixture.data = { ...fixture.data, ask_kinds: ["image"] };
  const boxes = () => container.find((e) => e.getAttribute("role") === "checkbox");
  await render();
  await click(button("Edit limit"));
  expect(boxes()).toHaveLength(5);
  expect(boxes()[1]?.getAttribute("aria-checked")).toBe("true");
  await click(boxes()[2]);
  await click(boxes()[4]);
  expect(container.textContent).toContain("paid orders · Pictures, Videos, 3D models");
  await click(boxes()[0]);
  expect(boxes()).toHaveLength(1);
  expect(container.textContent).toContain("owner must approve each paid media request");
  await click(boxes()[0]);
  expect(boxes()[4]?.getAttribute("aria-checked")).toBe("true");
  expect(fixture.write).not.toHaveBeenCalled();
  await click(button("Save limit"));
  expect(fixture.write).toHaveBeenCalledWith("content.paid_limit", {
    units: 0,
    always_ask: false,
    ask_kinds: ["image", "video", "3d"],
    revision: "one",
  });
  prefs.set((p) => ({ ...p, language: "hi" }));
  await render();
  await click(button("सीमा बदलें"));
  expect(container.textContent).toContain("तस्वीरें");
  expect(container.textContent).toContain("आवाज़");
  await click(boxes()[1]);
  await click(button("सीमा सहेजें"));
  expect(fixture.write).toHaveBeenLastCalledWith("content.paid_limit", {
    units: 0,
    always_ask: false,
    ask_kinds: [],
    revision: "one",
  });
});
