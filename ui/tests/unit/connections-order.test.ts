import { describe, expect, it } from "vitest";
import { familiarFirst } from "@/features/connections/words";

describe("the services to connect", () => {
  it("put mail, calendar and WhatsApp before the ones few people know, keeping the rest in order", () => {
    const ids = ["discord", "elevenlabs", "google_calendar", "whatsapp", "exa", "gmail", "fal"];
    expect(familiarFirst(ids.map((id) => ({ id }))).map((c) => c.id)).toEqual([
      "gmail",
      "google_calendar",
      "whatsapp",
      "discord",
      "elevenlabs",
      "exa",
      "fal",
    ]);
  });
});
