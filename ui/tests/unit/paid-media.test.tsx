import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Generation, PaidMedia } from "@/contracts";
import { PaidMediaRow, cost, current, paidWords } from "@/features/chat/paid-media";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

const shop: PaidMedia = {
  generation_id: "gen_1",
  kind: "video",
  name: "A shop front at dusk",
  provider: "fal",
  stage: "pending",
  estimate: { minor: 35, currency: "USD" },
};
const now = (state: Generation["state"], charge?: number) =>
  ({
    id: "gen_1",
    state,
    charge: charge === undefined ? null : { source: "provider", amount: { minor: charge, currency: "USD" } },
  }) as unknown as Generation;

it("names a pending order with its estimate, or says the cost is not known", () => {
  const html = renderToStaticMarkup(<PaidMediaRow media={shop} />);
  for (const words of [
    "Video · fal",
    "A shop front at dusk",
    "Still pending",
    "0.35 USD",
    "Actual charge not known",
  ])
    expect(html).toContain(words);
  expect(html).not.toContain("button");
  expect(cost({ ...shop, estimate: undefined })).toBe("Cost not known");
});

it("follows the order after the stop, and keeps what was written when it cannot be read", () => {
  expect(current(shop)).toBe(shop);
  expect(current(shop, { ...now("done"), id: "gen_2" })).toBe(shop);
  const done = current(shop, now("done", 31));
  expect(done.stage).toBe("delivered");
  expect(cost(done)).toContain("0.31 USD");
  expect(current(shop, now("paused")).stage).toBe("unchecked");
  expect(cost(current(shop, now("cancelled")))).toBe("No charge recorded.");
  expect(cost(current(shop, now("cancelled", 22)))).toBe("Charged $0.22 USD");
  expect(
    cost(
      current(shop, { ...now("failed"), charge: { source: "owner", amount: { minor: 0, currency: "USD" } } }),
    ),
  ).toBe("Recorded $0.00 USD");
});

it("puts a failure and its reason in a downloaded chat, and in Hindi on the screen", () => {
  const failed: PaidMedia = {
    ...shop,
    stage: "failed",
    why: "The provider stopped this generation. Check the original account for details.",
  };
  expect(paidWords(failed)).toMatch(
    /^Video · A shop front at dusk · fal · Did not work · .*original account/,
  );
  prefs.set({ ...original, language: "hi" });
  const html = renderToStaticMarkup(<PaidMediaRow media={failed} open={() => {}} />);
  for (const words of ["काम नहीं हुआ", "असल शुल्क पता नहीं है", "कॉन्टेंट में खोलें"]) expect(html).toContain(words);
  expect(html).toContain("A shop front at dusk");
  expect(html).toContain("सेवा ने इसे बनाना रोक दिया");
  const empty = { ...failed, why: "The provider finished but sent nothing back." };
  expect(paidWords(empty)).toContain("कुछ वापस नहीं भेजा");
});
