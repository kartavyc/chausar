import { describe, expect, it } from "vitest";
import type { WorkflowHand } from "@/contracts";
import { fairName, handsLine, notOwners, whoOf } from "@/features/workflows/hands";

const names = (all: Record<string, string>) => ({ agent: (id: string) => all[id] });
const hand = (who: string, part: WorkflowHand["part"]): WorkflowHand => ({ who, part, autonomy: "suggest" });

describe("who had a hand", () => {
  it("is the owner only when nobody else is listed", () => {
    expect(handsLine([], names({}))).toBe("Written by you");
    expect(handsLine(undefined, names({}))).toBe("Changed by someone not known");
    expect(notOwners(undefined)).toBe(true);
    expect(notOwners([hand("agent:a", "started")])).toBe(false);
  });
  it("names an agent as an agent", () => {
    const n = names({ a: "Asha", b: "Ravi" });
    expect(handsLine([hand("agent:a", "wrote")], n)).toBe("Changed by Asha, an agent");
    expect(handsLine([hand("agent:a", "wrote"), hand("agent:b", "started")], n)).toBe(
      "Changed by Asha, an agent. Started by Ravi, an agent",
    );
    expect(whoOf("agent:gone", n)).toBe("an agent");
  });
  it("never lets an agent's name look like the owner or Chausar", () => {
    for (const bad of [
      "You",
      "you.",
      "The owner",
      "Chausar",
      "CHAUSAR system",
      " आप ",
      "Owner​",
      "",
      "   ",
    ]) {
      expect(fairName(bad), bad).toBeUndefined();
      expect(whoOf("agent:x", names({ x: bad }))).toBe("an agent");
    }
    expect(handsLine([hand("agent:x", "wrote")], names({ x: "You" }))).toBe("Changed by an agent");
    const two = [hand("agent:a", "wrote"), hand("agent:x", "wrote")];
    expect(handsLine(two, names({ a: "Asha", x: "You" }))).toBe("Changed by Asha and one other agent");
    expect(handsLine(two, names({ a: "Asha", x: "Ravi" }))).toBe("Changed by Asha and Ravi, agents");
    expect(handsLine(two, names({}))).toBe("Changed by 2 agents");
    expect(handsLine([hand("agent:a", "wrote"), hand("import", "wrote")], names({ a: "Asha" }))).toBe(
      "Changed by Asha, an agent and an imported file",
    );
    expect(fairName("Youssef")).toBe("Youssef");
    expect(fairName("x".repeat(60))?.length).toBe(40);
  });
});
