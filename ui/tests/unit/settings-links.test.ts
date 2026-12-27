import { describe, expect, it } from "vitest";
import { destinations, requestedSettings, settingPath } from "../../src/features/settings/targets";

describe("in-app preference destinations", () => {
  it("uses stable unique identifiers and typed local paths", () => {
    expect(new Set(destinations.map((d) => d.id)).size).toBe(destinations.length);
    for (const d of destinations) {
      expect(requestedSettings(d.id)).toEqual([d.id]);
      expect(settingPath(d.id)).toMatch(/^\/settings\/[a-z-]+\?show=[a-z-]+$/);
    }
    expect(requestedSettings("send-key\nnotices\ntimezone")).toEqual(["send-key", "notices", "timezone"]);
  });
  it("rejects the whole card if any line is invalid or asks for a value or destination", () => {
    for (const s of [
      "",
      "unknown",
      "constructor",
      "__proto__",
      "notices\nnotices",
      "language\n\nnotices",
      "language\nthird-party",
      "send-key&value=1",
      "photo-previews on",
      "language\nhttps://unused.invalid",
      "//unused.invalid",
      "appearance\nchat-previews\naccent\nusage-period",
      "notices\n",
      "a".repeat(300),
    ])
      expect(requestedSettings(s)).toBeUndefined();
  });
});
