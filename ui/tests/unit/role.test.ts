import { describe, expect, it } from "vitest";
import { may } from "@/shell/role";

describe("who may do what", () => {
  it("follows what the engine says this device may call", () => {
    expect(may({ role: "owner" }, "agents.remove")).toBe(true);
    expect(may({ role: "member", may: ["messages.send"] }, "messages.send")).toBe(true);
    expect(may({ role: "member", may: ["messages.send"] }, "agents.remove")).toBe(false);
    expect(may({ role: "viewer", may: [] }, "messages.send")).toBe(false);
    expect(may(undefined, "messages.list")).toBe(false);
  });
});
