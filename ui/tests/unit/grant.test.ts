import { describe, expect, it } from "vitest";
import type { PolicyInput } from "@/contracts";
import { alwaysFor } from "@/features/approvals/who";
import { partsOf } from "@/features/approvals/payload";
import { type Names, grantOf } from "@/features/permissions/lines";

const names: Names = {
  agent: (id) => ({ agt_1: "Meera" })[id],
  workflow: (id) => ({ wf_1: "Follow up invoices" })[id],
  tool: (name) =>
    ({
      "whatsapp.send": { title: "Send a WhatsApp message", effect: "send" as const },
      "objects.query": { title: "Look up records", effect: "read" as const },
    })[name],
};
const said = (p: Partial<PolicyInput>) =>
  Object.fromEntries(
    grantOf({ rule: "allow", ...p }, names).map((x) => [x.label, x.wide ? `! ${x.words}` : x.words]),
  );

describe("a permission in plain words", () => {
  it("says everyone, anything and no limit out loud when nothing narrows it", () => {
    const all = {
      Who: "! Every agent and workflow",
      "May use": "! Anything",
      To: "! Anyone",
      "How often": "! No limit",
    };
    expect(said({})).toMatchObject(all);
    expect(said({ scope: { tools: ["*"] } })).toMatchObject(all);
    expect(said({ scope: { tools: ["objects.query", "*"] } })["May use"]).toBe("! Anything");
    expect(said({}).For).toBe("! Any kind of action, also sending and publishing");
    // What the engine asks about whatever an allow says, as crates/kernel/src/policy.rs decides it.
    expect(said({})["Paying, deleting, changing permissions"]).toBe("Still asks you");
    expect(said({}).Paying).toBeUndefined();
  });
  it("says what still asks only where the permission would otherwise seem to cover it", () => {
    const asks = (p: Partial<PolicyInput>) =>
      grantOf({ rule: "allow", ...p }, names).find((x) => x.words === "Still asks you")?.label;
    const money = { minor: 50_000, currency: "INR" };
    expect(asks({ limits: { max_each: money } })).toBe("Deleting, changing permissions");
    // Named kinds without deleting: deleting is not covered at all, so it is not an exception.
    expect(asks({ scope: { effects: ["send", "spend"] } })).toBe("Paying");
    expect(asks({ scope: { effects: ["send", "spend"] }, limits: { max_each: money } })).toBeUndefined();
    expect(asks({ scope: { effects: ["delete"] } })).toBeUndefined();
    // A tool named exactly may delete, and one that only reads or sends reaches nothing that asks.
    expect(asks({ scope: { tools: ["whatsapp.send"] } })).toBeUndefined();
    expect(asks({ scope: { tools: ["objects.query"] } })).toBeUndefined();
    expect(asks({ scope: { tools: ["strange.tool"] } })).toBe("Paying, changing permissions");
    expect(asks({ scope: { tools: ["gmail.*"] } })).toBe("Paying, deleting, changing permissions");
    expect(asks({ rule: "ask" })).toBeUndefined();
  });
  it("names who, what, to whom, how much and how long", () => {
    expect(
      said({
        scope: {
          tools: ["whatsapp.send", "gmail.*"],
          agent_ids: ["agt_1"],
          workflow_ids: ["wf_1"],
          effects: ["send", "spend"],
          recipients: ["+919800000142", "@example.com"],
        },
        limits: {
          max_each: { minor: 50_000, currency: "INR" },
          max_per_month: { minor: 500_000, currency: "INR" },
          count_per_day: 20,
        },
      }),
    ).toEqual({
      Who: "Meera",
      "Only in": "Follow up invoices",
      "May use": "Send a WhatsApp message, Everything in Gmail",
      For: "Sending messages, Paying",
      To: "+919800000142, Anyone at example.com",
      Paying: "Up to ₹500 each time, ₹5,000 a month",
      "How often": "Up to 20 a day",
      Until: "You take it away",
    });
  });
  it("shows an agent or a tool it does not know by its own name", () => {
    expect(said({ scope: { agent_ids: ["agt_9"], tools: ["strange.tool"] } })).toMatchObject({
      Who: "agt_9",
      "May use": "strange.tool",
      To: "! Anyone",
    });
  });
  it("leaves out who it reaches for a tool that only reads, and warns about changing permissions", () => {
    expect(said({ scope: { tools: ["objects.query"] } }).To).toBeUndefined();
    expect(said({ scope: { effects: ["admin"], tools: ["permissions.save"] } }).For).toMatch(/^! /);
  });
  it("warns about what is given, not about what is refused", () => {
    expect(Object.values(said({ rule: "deny" })).some((x) => x.startsWith("!"))).toBe(false);
  });
});

describe("a request on the card", () => {
  it("is never allowed from now on when it deletes or changes permissions", () => {
    for (const effect of ["admin", "delete"] as const)
      for (const person of [null, "Asha Traders"])
        expect(alwaysFor({ tool: "permissions.save", effect }, {}, person)).toEqual({ tool: false });
  });
  it("shows every part of the call, or counts it among the details", () => {
    const { subject, words, rest } = partsOf({
      subject: "Hi",
      text: "One",
      html: "<b>Two</b>",
      to: "a",
      bcc: "b",
    });
    expect(subject).toBe("Hi");
    expect(words.map(([k]) => k)).toEqual(["text", "html"]);
    expect(rest.map(([k]) => k)).toEqual(["to", "bcc"]);
  });
  it("does not lose a subject without words, an empty field, or a call that is not a set of fields", () => {
    expect(partsOf({ subject: "Hi", body: " " }).rest.map(([k]) => k)).toEqual(["subject", "body"]);
    expect(partsOf(["permissions.save", { rule: "allow" }]).rest).toEqual([
      ["input", ["permissions.save", { rule: "allow" }]],
    ]);
    expect(partsOf(null).rest).toEqual([]);
  });
});
