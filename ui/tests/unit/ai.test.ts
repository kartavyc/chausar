import { describe, expect, it } from "vitest";
import type { Provider } from "@/engine";
import { hasAnswered, works } from "@/features/ai/ask";
import { nextFor } from "@/features/ai/next";

const p = (more: Partial<Provider> = {}): Provider => ({
  id: "x",
  name: "X",
  kind: "api",
  state: "ready",
  connected: true,
  default: false,
  custom: false,
  models: [],
  limits: [],
  ...more,
});

describe("what may be said about an AI", () => {
  it("is not working until it was chosen and has replied", () => {
    expect(works(p({ answered_at: null }))).toBe(false);
    expect(works(p({ answered_at: 1, connected: false }))).toBe(false);
    expect(works(p({ answered_at: 1 }))).toBe(true);
    expect(works(p({ answered_at: 1, state: "unhealthy" }))).toBe(false);
  });
  it("keeps the first start away once one has ever replied, also when it stops later", () => {
    expect(hasAnswered(p({ answered_at: 1, state: "unhealthy" }))).toBe(true);
    expect(hasAnswered(p({ answered_at: null, state: "unhealthy" }))).toBe(false);
  });
});

describe("the one thing to do about an AI", () => {
  it("chooses what was found and leaves a working one alone", () => {
    expect(nextFor(p({ connected: false }))).toBe("use");
    const found = { connected: false, state: "off" } as const;
    expect(nextFor(p({ ...found, kind: "program" }))).toBe("use");
    expect(nextFor(p({ ...found, kind: "api" }))).toBe("key");
    expect(nextFor(p({ answered_at: 1 }))).toBeNull();
  });
  it("follows what the engine says is missing", () => {
    const missing = (kind: string) =>
      nextFor(p({ state: "unhealthy", fix: { kind, label: "Do it" } as NonNullable<Provider["fix"]> }));
    expect(
      ["enter_key", "sign_in", "install", "start", "test", "choose_model", "check_again"].map(missing),
    ).toEqual(["key", "sign_in", "set_up", "set_up", "test", "model", "check"]);
  });
});

describe("what the engine says about a program", () => {
  it("is recognised to be read in another language, and anything else is kept as it was", async () => {
    const { said } = await import("@/features/ai/said");
    const note =
      "Hermes does the work in a background service of its own, with its own tools, memory and permissions. Chausar cannot limit or see all of what it does there, and it may not ask you first. It does no work for a business until you allow that.";
    expect(said("Hermes", note)).toBe(note); // English is the key
    expect(said("Hermes", "Something new.")).toBe("Something new.");
    const reason = "Claude Code is installed but not signed in.";
    expect(said("Claude Code", reason)).toBe(reason); // a fixed reason is one of them too
  });
  it("asks for a step when a shut-in program wanted addresses", () => {
    expect(
      nextFor(p({ state: "unhealthy", fix: { kind: "allow_hosts", label: "Allow", hosts: ["a.example"] } })),
    ).toBe("hosts");
  });
});
