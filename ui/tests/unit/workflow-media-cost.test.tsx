import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { GenerationProvider, Quote } from "@/contracts";
import { MediaCost, MediaPrices } from "@/features/workflow-media/cost";
import { mediaRequest } from "@/features/workflow-media/request";
import { prefs } from "@/kit/prefs";

const env = vi.hoisted(() => ({ read: vi.fn(), has: true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: env.read,
  useHas: () => env.has,
  useWorkspace: () => ({ id: "tea" }),
  useHasAll: () => false,
}));

vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useOwner: () => true,
}));

const made = (id: string, over: Partial<GenerationProvider> = {}): GenerationProvider => ({
  id,
  title: id,
  kinds: ["image"],
  connector: id,
  enables: "",
  paid: true,
  default_base: "",
  cost_note: "",
  connected: true,
  options: [],
  ...over,
});
const mac = made("system_speech", {
  kinds: ["voice"],
  connector: null,
  paid: false,
  title: "This Mac's voice",
});
const higgsfield = made("higgsfield", {
  title: "Higgsfield",
  kinds: ["image", "video"],
  cost_note: "Paid from your Higgsfield balance; per-model prices are not published.",
});
const fal = made("fal", { title: "fal", kinds: ["image", "video"] });
const speech = made("elevenlabs", { title: "ElevenLabs", kinds: ["voice"] });
const providers = [mac, higgsfield, fal, speech];

const priced: Quote = {
  provider: "fal",
  model: "fal-ai/flux/schnell",
  amount: { minor: 7, currency: "USD" },
  basis: "Made-up basis for this test.",
  estimate: true,
  paid: true,
};

const prefsBefore = prefs.get();
let quote: Quote;
beforeEach(() => {
  env.has = true;
  quote = priced;
  env.read.mockReset();
  env.read.mockImplementation((op: string) => ({
    data:
      op === "content.providers"
        ? providers
        : op === "content.spend"
          ? { limit: 3, open_units: 2, open_limit: 6 }
          : quote,
  }));
});
afterEach(() => prefs.set(prefsBefore));

const html = (input: unknown, tool = "content.generate") =>
  renderToStaticMarkup(<MediaCost tool={tool} input={input} />).replaceAll("&#x27;", "'");
const asked = () => env.read.mock.calls.filter(([op]) => op === "content.generate_quote");

it("shows the engine's estimate, its basis and what happens before spending", () => {
  const words = html({ kind: "image", provider: "fal", prompt: "A tea packet", confirm_cost: true });
  for (const part of [
    "Cost",
    "Paid pictures and videos per run · 3",
    "Open paid pictures and videos in this workspace · 2 of 6",
    "About $0.07, from the published price list",
    "fal-ai/flux/schnell",
    "Made-up basis for this test.",
    "This is an estimate.",
    "You are asked to approve before it is sent.",
  ])
    expect(words).toContain(part);
  expect(asked()).toHaveLength(1);
  // Only reads: nothing that makes or sends media is called.
  expect(env.read.mock.calls.map(([op]) => op)).toEqual([
    "content.providers",
    "content.spend",
    "content.generate_quote",
  ]);
  expect(html({ kind: "image", provider: "fal" })).toContain("Confirm cost is off");
});

it("gives no figure when the engine has none", () => {
  quote = { provider: "higgsfield", model: "soul", basis: "x", estimate: true, paid: true };
  const words = html({ kind: "image" });
  expect(words).toContain("Price not known");
  expect(words).toContain("per-model prices are not published.");
  expect(words).toContain("Right now that is Higgsfield.");
  expect(words).not.toContain("$");
  expect(words).not.toMatch(/About/);
});

it("does not price a setting an earlier step fills in", () => {
  const filled = "{{ nodes.a.output.text }}";
  for (const input of [
    filled,
    {},
    { kind: filled },
    { kind: "image", provider: filled },
    { kind: "image", provider: "fal", model: filled },
    { kind: "image", provider: "fal", count: filled },
    { kind: "video", provider: "fal", seconds: filled },
    { kind: "voice", provider: "elevenlabs", prompt: `Hello ${filled}` },
    { kind: "voice", provider: "elevenlabs" },
    { kind: "image", provider: "nobody" },
    { kind: "3d" },
  ]) {
    env.read.mockClear();
    const words = html(input);
    expect(words, JSON.stringify(input)).toContain("Price not known");
    expect(words).not.toContain("$");
    expect(asked()).toEqual([]);
  }
});

it("prices a picture whose words and references come from earlier steps", () => {
  const request = mediaRequest(
    {
      kind: "image",
      provider: "fal",
      prompt: "{{ a }}",
      refs: "{{ b }}",
      aspect: "{{ c }}",
      voice: "{{ d }}",
    },
    providers,
  );
  expect(request.ask).toMatchObject({ prompt: "", aspect: null, provider: "fal", count: null });
  expect(request.ask?.refs).toHaveLength(1);
  // Speech is priced by its words, so they are sent to the local price check.
  expect(
    mediaRequest({ kind: "voice", provider: "elevenlabs", prompt: "Hello" }, providers).ask?.prompt,
  ).toBe("Hello");
});

it("chooses the provider as the run would, and says when it is not connected", () => {
  expect(mediaRequest({ kind: "voice", prompt: "Hi" }, providers).ask?.provider).toBe("system_speech");
  expect(mediaRequest({ kind: "video" }, providers)).toMatchObject({ picked: true });
  expect(mediaRequest({ kind: "image" }, [{ ...higgsfield, connected: false }])).toEqual({
    why: "no_provider",
  });
  env.read.mockImplementation((op: string) => ({
    data: op === "content.providers" ? [{ ...fal, connected: false }] : priced,
  }));
  expect(html({ kind: "image", provider: "fal" })).toContain("fal is not connected");
});

it("marks free work as free, and leaves paid captions unpriced", () => {
  quote = { provider: "system_speech", model: "system", basis: "Free.", estimate: false, paid: false };
  const words = html({ kind: "voice", prompt: "{{ a }}" });
  expect(words).toContain("Free. It is made on this computer.");
  expect(words).not.toContain("approve");
  expect(html({ asset_id: "a" }, "content.transcribe")).toContain("Free.");
  expect(html({ asset_id: "a", engine: "openai" }, "content.transcribe")).toContain("Price not known");
  expect(html({}, "content.image_edit")).toBe("");
});

it("waits, and says so when an older server cannot price", () => {
  env.read.mockImplementation((op: string) => ({
    data: op === "content.providers" ? providers : undefined,
  }));
  expect(html({ kind: "image", provider: "fal" })).toContain("Working out the price");
  env.has = false;
  expect(html({ kind: "image", provider: "fal" })).toContain("Update the connected Chausar server");
});

it("reads in Hindi", () => {
  prefs.set({ ...prefsBefore, language: "hi" });
  const words = html({ kind: "image", confirm_cost: true });
  for (const part of ["खर्च", "यह अनुमान है।", "भेजने से पहले", "Higgsfield"]) expect(words).toContain(part);
  expect(html({ kind: "image", provider: "fal", count: "{{ a }}" })).toContain("कितने पिछला चरण भरता है");
});

it("reviews each media order without quoting paused steps or adding different paths together", () => {
  const picture = {
    id: "cover",
    kind: "media",
    title: "Cover",
    config: { tool: "content.generate", input: { kind: "image", provider: "fal", confirm_cost: true } },
  } as const;
  const read = () =>
    renderToStaticMarkup(
      <MediaPrices
        steps={[
          picture,
          { ...picture, id: "held", title: "Next month's cover", paused: true },
          { ...picture, id: "other", kind: "transform", title: "Unrelated" },
          {
            id: "voice",
            kind: "tool",
            title: "Subtitles",
            config: { tool: "content.transcribe", input: { engine: "local" } },
          },
          {
            id: "later",
            kind: "media",
            title: "Alternative",
            config: {
              tool: "content.generate",
              input: { kind: "image", provider: "fal", count: "{{ nodes.n.output }}" },
            },
          },
        ]}
      />,
    );
  const html = read();
  expect(html).toContain("Media costs");
  expect(html).toContain("A run can skip or repeat steps.");
  expect(html.match(/\$0.07/g)).toHaveLength(1);
  expect(html).toContain("You are asked to approve");
  expect(html).toContain("Paused");
  expect(html).toContain("Free.");
  expect(html).toContain("Price not known");
  expect(html).not.toContain("Unrelated");
  expect(asked()).toHaveLength(1);
  expect(
    env.read.mock.calls.every(([op]) =>
      ["content.providers", "content.generate_quote", "content.spend"].includes(op),
    ),
  ).toBe(true);
  prefs.set({ ...prefsBefore, language: "hi" });
  expect(read()).toContain("मीडिया का खर्च");
  expect(renderToStaticMarkup(<MediaPrices steps={[]} />)).toBe("");
});

it("separates mandatory approval from possible approval, including fixed settings and unpriced models", () => {
  const rules = { always_ask: false, ask_kinds: ["video"], limit: 4 };
  env.read.mockImplementation((op: string) => ({
    data: op === "content.providers" ? providers : op === "content.spend" ? rules : quote,
  }));
  const order = { kind: "image", provider: "fal", confirm_cost: true };
  expect(html(order)).toContain("With no prior spending permission");
  rules.limit = 0;
  expect(html(order)).toContain("exceeds the limit for one run");
  expect(html({ ...order, confirm_cost: false })).not.toContain("exceeds the limit for one run");
  rules.limit = 4;
  expect(html({ ...order, kind: "video" })).toContain("requires owner approval even with a saved permission");
  expect(html({ ...order, kind: "video", confirm_cost: false })).not.toContain("requires owner approval");
  const read = () =>
    renderToStaticMarkup(
      <MediaPrices
        settings={{ values: { type: "image" } }}
        steps={[
          {
            id: "a",
            kind: "media",
            config: { tool: "content.generate", input: { ...order, kind: "{{ settings.type }}" } },
          },
          {
            id: "b",
            kind: "media",
            config: { tool: "content.generate", input: { ...order, confirm_cost: false } },
          },
          { id: "c", kind: "media", paused: true, config: { tool: "content.generate", input: order } },
        ]}
      />,
    );
  expect(read()).toContain("1 step may need cost approval");
  rules.always_ask = true;
  expect(read()).toContain("1 step needs owner approval");
  expect(read()).not.toContain("may need cost approval");
  rules.always_ask = false;
  quote = { ...priced, amount: null };
  expect(read()).toContain("A saved permission cannot cover an unknown price");
  expect(read()).toContain("1 step needs owner approval");
  prefs.set({ ...prefsBefore, language: "hi" });
  expect(read()).toContain("1 कदम के लिए मालिक की मंज़ूरी चाहिए");
  expect(read()).toContain("दाम पता न होने पर");
});
