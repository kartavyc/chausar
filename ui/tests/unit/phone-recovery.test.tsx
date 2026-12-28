import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { PhoneRecovery, type PhoneReceiptHistory } from "@/features/inbox/phone-recovery";
import { prefs } from "@/kit/prefs";

vi.mock("@/engine", () => ({ useAction: () => ({ isPending: false }) }));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));

const original = prefs.get();
afterEach(() => prefs.set(original));

it("offers verification only for a receipt with exact proof, in English and Hindi", () => {
  const offers: NonNullable<PhoneReceiptHistory["recovery"]> = [
    { id: "rct_waiting", created_at: 1000, proof: "waiting" },
    { id: "rct_ambiguous", created_at: 1000, proof: "ambiguous" },
    { id: "rct_ready", created_at: 1000, proof: "ready" },
    { id: "rct_unavailable", created_at: 1000, proof: "unavailable" },
  ];
  for (const [language, button, ambiguity] of [
    ["en", "Verify this call", "This receipt is still open."],
    ["hi", "इस कॉल की पुष्टि करें", "इस रसीद की पुष्टि अभी बाकी है।"],
  ] as const) {
    prefs.set({ ...original, language });
    const html = renderToStaticMarkup(
      <PhoneRecovery line="fictional-line" offers={offers} recovered={vi.fn()} refresh={vi.fn()} />,
    );
    expect(html.match(/<button\b/g)).toHaveLength(1);
    expect(html).toContain(button);
    expect(html).toContain(ambiguity);
    const ready = html.match(/rct_ready[^]*?<\/li>/)?.[0];
    expect(ready).toContain(button);
  }
});
