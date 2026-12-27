import { describe, expect, it } from "vitest";
import { placeIn } from "@/shell/desktop";

describe("a place the desktop shell asks to open", () => {
  it("is followed when it is a path inside the app", () => {
    expect(placeIn("/")).toBe("/");
    expect(placeIn("/settings/devices?code=4Q7")).toBe("/settings/devices?code=4Q7");
    expect(placeIn("/files#token=abc")).toBe("/files");
  });
  it("is refused when it could lead to another site or is not a path", () => {
    for (const bad of [
      "//elsewhere.example/x",
      "/\\elsewhere.example",
      "/\t/elsewhere.example",
      "/\n/elsewhere.example",
      "https://elsewhere.example/",
      "javascript:alert(1)",
      "settings",
      "?x=1",
      "",
      null,
      42,
      ["/"],
    ])
      expect(placeIn(bad)).toBeNull();
  });
});
