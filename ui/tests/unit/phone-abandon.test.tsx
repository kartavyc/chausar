import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { AbandonOffer } from "@/contracts";
import { PhoneAbandon, usePhoneAbandonAvailable } from "@/features/inbox/phone-abandon";
import { prefs } from "@/kit/prefs";

const engine = vi.hoisted(() => ({
  call: vi.fn(),
  host: true,
  online: true,
  query: vi.fn(),
  mutation: vi.fn(),
}));
vi.mock("@/engine", () => ({
  useCall: () => engine.call,
  useOp: () => ({ data: { host_owner: engine.host } }),
  useOperations: () => ({ data: new Set(["phone.recovery", "phone.abandon_review", "phone.abandon"]) }),
  useStatus: () => ({ state: engine.online ? "online" : "connecting" }),
  useWorkspace: () => ({ id: "fictional" }),
}));
vi.mock("@tanstack/react-query", () => ({
  useQuery: engine.query,
  useMutation: engine.mutation,
  useQueryClient: () => ({ invalidateQueries: vi.fn() }),
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  engine.host = true;
  engine.online = true;
  vi.resetAllMocks();
});

const waiting: AbandonOffer = {
  id: "rct_waiting",
  created_at: 1000,
  proof: "waiting",
  verification_failed: false,
  original_line_connected: true,
  review_after: 101_000,
  can_review: false,
  abandoned_at: null,
};
const offline = { ...waiting, id: "rct_disconnected", original_line_connected: false, can_review: true };
const saved: AbandonOffer = { ...waiting, id: "rct_abandoned", proof: "ready", abandoned_at: 102_000 };

it("only offers private recovery on this owner’s active host connection", () => {
  function Host() {
    return usePhoneAbandonAvailable() ? "available" : null;
  }
  expect(renderToStaticMarkup(<Host />)).toBe("available");
  engine.host = false;
  expect(renderToStaticMarkup(<Host />)).toBe("");
  engine.host = true;
  engine.online = false;
  expect(renderToStaticMarkup(<Host />)).toBe("");
});

it("allows a disconnected attempt to be reviewed and keeps late proof visible after abandonment", () => {
  engine.query.mockReturnValue({ data: [waiting, offline, saved] });
  engine.mutation.mockReturnValue({});
  const html = renderToStaticMarkup(<PhoneAbandon />);
  expect(html).toContain("Wait for the call window to end before reviewing this attempt.");
  expect(html).toContain("The original phone line is disconnected.");
  expect(html.match(/<button\b/g)).toHaveLength(1);
  expect(html).toContain("Review abandonment");
  expect(html).toContain("Attempt abandoned. The outcome remains uncertain.");
  expect(html).toContain("Twilio reported a call reference for this receipt.");
  expect(engine.call).not.toHaveBeenCalled();
});

it("shows a failed verification and waits for the call window before offering abandonment", () => {
  const ready: AbandonOffer = { ...waiting, proof: "ready" };
  engine.mutation.mockReturnValue({});
  engine.query.mockReturnValue({ data: [ready] });
  expect(renderToStaticMarkup(<PhoneAbandon />)).toBe("");

  const failed = { ...ready, verification_failed: true };
  engine.query.mockReturnValue({ data: [failed] });
  const before = renderToStaticMarkup(<PhoneAbandon />);
  expect(before).toContain("Chausar could not verify this call reference.");
  expect(before).toContain("Wait for the call window to end before reviewing this attempt.");
  expect(before).not.toContain("Review abandonment");

  engine.query.mockReturnValue({ data: [{ ...failed, can_review: true }] });
  const after = renderToStaticMarkup(<PhoneAbandon />);
  expect(after).toContain("Chausar could not verify this call reference.");
  expect(after).toContain("Review abandonment");
  expect(after).not.toContain("Abandon this attempt");
  prefs.set({ ...original, language: "hi" });
  expect(renderToStaticMarkup(<PhoneAbandon />)).toContain("चौसर इस कॉल संदर्भ की पुष्टि नहीं कर सका।");
  expect(engine.call).not.toHaveBeenCalled();
});

it("shows the parties and the one-use consent consequence before confirming in English and Hindi", () => {
  engine.query.mockReturnValue({ data: [offline] });
  for (const [language, button, consequence] of [
    ["en", "Abandon this attempt", "uses up the permission for this call"],
    ["hi", "इस कोशिश को बंद करें", "इस कॉल की एक बार की अनुमति इस्तेमाल हो जाएगी"],
  ] as const) {
    prefs.set({ ...original, language });
    engine.mutation
      .mockReturnValueOnce({
        data: { ...offline, from: "+12025550101", to: "+12025550102", version: "fictional" },
      })
      .mockReturnValueOnce({});
    const html = renderToStaticMarkup(<PhoneAbandon />);
    expect(html).toContain("+12025550101");
    expect(html).toContain("+12025550102");
    expect(html).toContain(consequence);
    expect(html).toContain(button);
    expect(html).not.toContain("fictional");
  }
  expect(engine.call).not.toHaveBeenCalled();
});
