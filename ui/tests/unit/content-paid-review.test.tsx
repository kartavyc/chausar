import { Tooltip } from "radix-ui";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Form } from "@/features/content/generate";
import { Spend } from "@/features/content/spend";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const costs = { actual: [], estimates: [], limit: 0, outstanding: 0, unpriced: 0 };
const quote = { provider: "fal", model: "fixture", paid: true, basis: "Fixture", amount: null };
const placed = {
  id: "gen_one",
  prompt: "Woven cloth",
  kind: "image",
  provider: "fal",
  model: "fixture",
  state: "queued",
  quote,
  asset_ids: [],
  receipt_id: "receipt_one",
};
const fixture = {
  server: "local",
  workspace: "shop",
  device: "screen",
  supported: true,
  review: vi.fn(),
  submit: vi.fn(),
  get: vi.fn(),
  go: vi.fn(),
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
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner, useCan: () => () => true }));
vi.mock("@/shell/router", () => ({ go: (path: string) => fixture.go(path) }));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/features/content/common", () => ({ TOPICS: ["content"], Pick: () => null }));
vi.mock("@/features/chat/spoken-text", () => ({ SpokenText: () => null }));
vi.mock("@/engine", () => ({
  asError: (e: unknown) => e,
  useCurrentServer: () => ({ id: fixture.server }),
  useWorkspace: () => ({ id: fixture.workspace }),
  useHas: (op: string) => op !== "content.generation_review" || fixture.supported,
  useCall: () => async (op: string, input: unknown) => {
    if (op === "content.generate_quote") return quote;
    if (op === "content.generation_review") return fixture.review(input);
    if (op === "content.generate") return fixture.submit(input);
    if (op === "content.generation_get") return fixture.get(input);
    throw new Error(op);
  },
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
        : op === "people.me"
          ? { role: "owner", device_id: fixture.device }
          : fixture.data,
    refetch: vi.fn(),
  }),
  useAction: (op: string, opts: { onSuccess: (output?: unknown, input?: unknown) => void }) => ({
    mutate: (input: unknown) => {
      fixture.write(op, input);
      opts.onSuccess();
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
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    clearTimeout,
    setTimeout,
  });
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
  fixture.go.mockClear();
  fixture.server = "local";
  fixture.workspace = "shop";
  fixture.device = "screen";
  fixture.supported = true;
  fixture.review.mockReset().mockResolvedValue({ order_key: "direct:first" });
  fixture.get.mockReset().mockResolvedValue(placed);
  fixture.submit.mockReset().mockRejectedValue(new Error("Lost reply"));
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

const show = (key: number, close = vi.fn()) =>
  act(async () =>
    root.render(<Form key={key} fixedKind="image" initialPrompt="Woven cloth" onClose={close} />),
  );

it("checks a lost reply without paying and recovers the original receipt after remount", async () => {
  fixture.data = { ...fixture.data, open_units: 1, open_limit: 3, ask_kinds: ["image"] };
  await show(1);
  await click(button("See the price"));
  expect(container.textContent).toContain("1 of 3");
  expect(container.textContent).toContain("automated run limit does not apply");
  expect(container.textContent).toContain("The price is not known");
  expect(container.textContent).toContain("charge your account without an estimate");
  expect(container.textContent).toContain("Your confirmation here covers this order only");
  expect(fixture.submit).not.toHaveBeenCalled();
  const confirm = button("Agree and make it")!;
  await act(async () => {
    dispatch(container, confirm, "click", { button: 0 });
    dispatch(container, confirm, "click", { button: 0 });
  });
  expect(fixture.submit).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({
      order_key: "direct:first",
      confirm_cost: true,
      expected_quote: quote,
    }),
  );
  expect(button("Agree and make it")).toBeUndefined();
  expect(container.textContent).toContain("Checking won’t send");
  fixture.review.mockResolvedValue({ previous: placed });
  await click(button("Check this order"));
  expect(fixture.review).toHaveBeenLastCalledWith(expect.objectContaining({ order_key: "direct:first" }));
  expect(button("Receipt")).toBeDefined();
  fixture.data.open_units = 3;
  await show(2);
  await click(button("See the price"));
  expect(container.textContent).toContain("You already ordered this");
  expect(container.textContent).toContain("In line");
  expect(button("Review a separate order")).toBeUndefined();
  expect(button("Agree and make it")).toBeUndefined();
  expect(fixture.submit).toHaveBeenCalledTimes(1);
  fixture.get.mockResolvedValue({ ...placed, state: "done" });
  fixture.review.mockResolvedValue({ previous: { ...placed, state: "done" }, order_key: "direct:second" });
  await click(button("Check this order"));
  expect(fixture.get).toHaveBeenCalledExactlyOnceWith({ id: "gen_one" });
  expect(button("Agree and make it")).toBeUndefined();
  await click(button("Review a separate order"));
  expect(container.textContent).toContain("can charge you again");
  expect(container.textContent).toContain("no room for this new order");
  expect(fixture.submit).toHaveBeenCalledTimes(1);
  await click(button("Agree and make it"));
  expect(fixture.submit.mock.calls[1]?.[0].order_key).toBe("direct:second");
});

it("keeps an absent order safe if the first request is still in flight", async () => {
  await show(1);
  await click(button("See the price"));
  await click(button("Agree and make it"));
  fixture.review.mockResolvedValueOnce({});
  await click(button("Check this order"));
  expect(container.textContent).toContain("No order has appeared yet");
  expect(button("Agree and make it")).toBeUndefined();
  await show(2);
  await click(button("See the price"));
  expect(fixture.submit).toHaveBeenCalledTimes(1);
  await click(button("Agree and make it"));
  expect(fixture.submit.mock.calls[1]).toEqual(fixture.submit.mock.calls[0]);
});

it("requires new consent for a changed quote and discards quotes when the screen changes", async () => {
  const updated = { ...quote, model: "changed" };
  fixture.submit.mockResolvedValueOnce({ needs_confirmation: true, quote: updated });
  await show(1);
  await click(button("See the price"));
  fixture.review.mockResolvedValueOnce({ order_key: "direct:changed" });
  await click(button("Agree and make it"));
  expect(container.textContent).toContain("The quote changed");
  expect(fixture.review).toHaveBeenLastCalledWith(expect.objectContaining({ expected_quote: updated }));
  expect(fixture.submit).toHaveBeenCalledTimes(1);
  await click(button("Agree and make it"));
  expect(fixture.submit.mock.calls[1]?.[0]).toMatchObject({
    expected_quote: updated,
    order_key: "direct:changed",
  });
  for (const scope of ["workspace", "server", "device"] as const) {
    fixture[scope] += "-new";
    await show(1);
    expect(button("Agree and make it")).toBeUndefined();
    expect(button("Check this order")).toBeUndefined();
    await click(button("See the price"));
    expect(button("Agree and make it")).toBeDefined();
  }
});

it("finds orders from a blank editor and ignores a late response after navigation", async () => {
  const late = Promise.withResolvers<unknown>();
  fixture.submit.mockReturnValueOnce(late.promise);
  const close = vi.fn();
  await show(1, close);
  await click(button("See the price"));
  await click(button("Agree and make it"));
  await act(async () =>
    root.render(
      <Tooltip.Provider>
        <Form key={2} fixedKind="image" onClose={vi.fn()} />
      </Tooltip.Provider>,
    ),
  );
  await act(async () => late.resolve({ generation: placed }));
  expect(close).not.toHaveBeenCalled();
  await click(button("Check previous orders"));
  expect(fixture.go).toHaveBeenCalledWith("/content?view=generations");
  expect(fixture.submit).toHaveBeenCalledTimes(1);
});

it("shows an uncertain order in Hindi without another payment action", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  fixture.review.mockResolvedValue({ previous: { ...placed, state: "uncertain" } });
  await show(1);
  await click(button("कीमत देखें"));
  expect(container.textContent).toContain("आप यह ऑर्डर पहले ही दे चुके हैं");
  expect(button("यह ऑर्डर जाँचें")).toBeDefined();
  expect(button("सहमति देकर बनवाएँ")).toBeUndefined();
  expect(button("अलग ऑर्डर का दाम देखें")).toBeUndefined();
  expect(fixture.submit).not.toHaveBeenCalled();
});

it("allows a price preview but no unprotected purchase on an older server or a failed check", async () => {
  fixture.supported = false;
  await show(1);
  await click(button("See the price"));
  expect(container.textContent).toContain("Update the connected server");
  expect(button("Agree and make it")).toBeUndefined();
  fixture.supported = true;
  fixture.review.mockRejectedValue(new Error("Check unavailable"));
  await show(2);
  await click(button("See the price"));
  expect(container.textContent).toContain("Check unavailable");
  expect(button("Agree and make it")).toBeUndefined();
  expect(fixture.submit).not.toHaveBeenCalled();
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
