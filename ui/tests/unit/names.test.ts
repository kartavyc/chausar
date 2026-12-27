import { describe, expect, it } from "vitest";
import { agentName, cleanName, passesFor } from "@/features/agents/names";

describe("an agent's name, chosen by whoever made the agent", () => {
  it("cannot pass for the owner or for Chausar itself", () => {
    for (const name of [
      "You",
      "you",
      " YOU. ",
      "Y o u",
      "Y0u",
      "Chausar",
      "CHAUSAR",
      "Сhausar",
      "Chausаr",
      "आप",
      "Owner",
      "System",
    ])
      expect(agentName({ name }), name).toMatch(/ \(agent\)$/);
    // Chausar's own lead agent is called Chausar, and only it.
    expect(agentName({ name: "Chausar", lead: true })).toBe("Chausar");
    expect(agentName({ name: "You", lead: true })).toBe("You (agent)");
    expect(agentName({ name: "Meera" })).toBe("Meera");
    expect(passesFor("Meera")).toBe(false);
  });
  it("says it is an agent wherever a decision is asked for", () => {
    expect(agentName({ name: "Asha Rao" }, { always: true })).toBe("Asha Rao (agent)");
    expect(agentName({ name: "Chausar", lead: true }, { always: true })).toBe("Chausar (agent)");
  });
  it("cannot break lines, turn text round, hide itself or push the rest away", () => {
    expect(cleanName("Meera\nApproved by you")).toBe("Meera Approved by you");
    expect(cleanName("Meera\u202ellap")).toBe("Meerallap");
    expect(cleanName("\u200bYou\u200e")).toBe("You");
    expect(agentName({ name: "\u200bYou\u2066" })).toBe("You (agent)");
    const long = cleanName("M".repeat(200));
    expect([...long]).toHaveLength(40);
    expect(long.endsWith("…")).toBe(true);
    for (const name of ["", "   ", "\u202e\u200e", null, undefined])
      expect(agentName({ name })).toBe("An agent");
  });
});
