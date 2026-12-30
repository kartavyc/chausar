import { describe, expect, it } from "vitest";
import { fixedApprovalTools, type Facts } from "@/contracts";
import { READ_MS, answerOf, firstOnScreen, onScreen, readYet } from "@/features/approvals/answer";
import {
  addresses,
  alwaysFor,
  isOrdinaryFileWrite,
  privateReply,
  changedAddress,
  covers,
  everyone,
  pageOf,
} from "@/features/approvals/who";

const asha: Facts = { recipient: "+919800000142", recipient_name: "Asha Traders" };
const words = { to: "+919800000142", text: "Hello" };

describe("who an approval reaches", () => {
  it("names the person in the records, and the address when there is no name", () => {
    expect(covers(asha, words)).toBe("Asha Traders");
    expect(covers({ recipient: "+919800000142" }, words)).toBe("+919800000142");
  });
  it("offers no always when it cannot tell who it goes to", () => {
    expect(covers({}, { text: "Hello" })).toBeNull();
    expect(covers({ recipient: " ", recipients: [] }, {})).toBeNull();
  });
  it("follows the address the owner typed instead of the old name", () => {
    const now = { ...words, to: "+919811111111" };
    expect(changedAddress(asha, words, now)).toBe("+919811111111");
    expect(covers(asha, words, now)).toBe("+919811111111");
    expect(covers(asha, words, { ...words, text: "Good morning" })).toBe("Asha Traders");
    expect(covers(asha, words, { ...words, to: " " })).toBeNull();
  });
  it("counts copies and other guests, and lists them while they are few", () => {
    const many = { ...asha, recipients: ["b@example.com", "c@example.com"] };
    expect(covers(many, words)).toBe("Asha Traders and 2 others");
    expect(covers({ ...asha, recipients: ["b@example.com"] }, words)).toBe("Asha Traders and 1 other");
    expect(addresses(many)).toBe("+919800000142, b@example.com, c@example.com");
    expect(addresses({ ...many, recipients: ["b@example.com", "c@example.com", "d@example.com"] })).toBe(
      "+919800000142, b@example.com and 2 more",
    );
    expect(everyone({ recipients: ["b@example.com"] })).toEqual(["b@example.com"]);
  });
});

describe("what a press on the card sends", () => {
  const spend = { id: "a1", effect: "spend" } as const;
  const was = { to: "Pixel House", note: "12 photos" };
  const now = { to: "Pixel House", note: "6 photos" };
  const limits = { max_each: { minor: 50_000, currency: "INR" } };

  it("carries the edited call with every kind of yes", () => {
    for (const remember of ["no", "same", "tool"] as const)
      expect(answerOf(spend, was, now, { approve: true, remember, limits }).input).toEqual(now);
  });
  it("leaves the call out when nothing changed, and on a no", () => {
    expect(
      answerOf(spend, was, { ...was }, { approve: true, remember: "same", limits }).input,
    ).toBeUndefined();
    expect(answerOf(spend, was, now, { approve: false }).input).toBeUndefined();
  });
  it("sends limits only with a spending permission, and remembers nothing on a no", () => {
    expect(answerOf(spend, was, was, { approve: true, remember: "same", limits }).limits).toEqual(limits);
    expect(answerOf(spend, was, was, { approve: true, limits }).limits).toBeUndefined();
    const send = { id: "a2", effect: "send" } as const;
    expect(answerOf(send, was, was, { approve: true, remember: "same", limits }).limits).toBeUndefined();
    expect(answerOf(spend, was, was, { approve: false, remember: "same", limits }).remember).toBeUndefined();
  });
});

describe("what may be allowed from now on", () => {
  const press = { tool: "browser.send", effect: "send" } as const;
  const place = { place: '"Send" on chat.example', object_id: "browser:chat.example:send" };
  it("offers one control in one place when nobody can be named, and nothing wider", () => {
    expect(alwaysFor(press, place, null)).toEqual({ same: { place: place.place }, tool: false });
    expect(alwaysFor({ tool: "browser.publish", effect: "publish" }, place, null).same).toBeTruthy();
    // The engine knows the control by its key. Without one it would refuse.
    expect(alwaysFor(press, { place: place.place }, null)).toEqual({ tool: false });
    expect(alwaysFor(press, {}, null)).toEqual({ tool: false });
  });
  it("offers nothing for a message when it cannot tell who it goes to", () => {
    expect(alwaysFor({ tool: "inbox.send", effect: "send" }, {}, null)).toEqual({ tool: false });
    expect(alwaysFor({ tool: "inbox.send", effect: "send" }, asha, "Asha Traders")).toEqual({
      same: { person: "Asha Traders" },
      tool: true,
    });
  });
  it("shows the page a press is on, and only for a press", () => {
    const at = (url: unknown, tool = "browser.send") => pageOf({ tool, input: { url } });
    expect(at("https://chat.example/t/asha?key=1#x")).toBe("chat.example/t/asha");
    expect(at("http://chat.example/")).toBe("http://chat.example");
    expect(at("not a page")).toBeUndefined();
    expect(at("https://chat.example/", "workflows.call")).toBeUndefined();
  });
  it("never offers a place, or an amount nobody can see, for paying", () => {
    const amount = { minor: 900, currency: "INR" };
    expect(alwaysFor({ tool: "browser.pay", effect: "spend" }, place, null)).toEqual({ tool: false });
    expect(alwaysFor({ tool: "browser.pay", effect: "spend" }, { ...place, amount }, null)).toEqual({
      tool: false,
    });
    expect(alwaysFor({ tool: "content.generate", effect: "spend" }, {}, null)).toEqual({ tool: false });
    expect(alwaysFor({ tool: "content.generate", effect: "spend" }, { amount }, null)).toEqual({
      tool: true,
    });
  });
  it("offers only a single decision for background side work with a known cost", () => {
    const request = { tool: "messages.request_side_work", effect: "spend" } as const;
    expect(alwaysFor(request, { amount: { minor: 1, currency: "USD" } }, null)).toEqual({ tool: false });
  });
});

describe("a new version is read before it is answered", () => {
  it("keeps the buttons off until the new version has been on the screen for a moment", () => {
    // Opened at version v1: answering it names v1.
    let s = firstOnScreen("v1");
    expect(readYet(s)).toBe(true);
    // "This has changed": v2 arrives with the refusal at 10 s. The second press of a double click
    // a few milliseconds later finds the buttons off, and v1 is still what was read.
    s = onScreen(s, "v2", 10_000);
    expect(readYet(s)).toBe(false);
    expect(onScreen(s, "v2", 10_000 + 40)).toEqual(s);
    expect(s.read).toBe("v1");
    // Once it has been there a moment, the person may answer it, and the answer names v2.
    s = onScreen(s, "v2", 10_000 + READ_MS);
    expect(readYet(s)).toBe(true);
    expect(answerOf({ id: "a1", effect: "act" }, {}, {}, { approve: true }, s.read).seen).toBe("v2");
  });
  it("starts the moment again when yet another version arrives", () => {
    let s = onScreen(firstOnScreen("v1"), "v2", 0);
    s = onScreen(s, "v3", READ_MS - 1);
    expect(onScreen(s, "v3", READ_MS + 1)).toEqual(s);
    expect(readYet(onScreen(s, "v3", 2 * READ_MS))).toBe(true);
  });
});

describe("limited permission for ordinary workspace drafts", () => {
  const action = {
    effect: "write" as const,
    tool: "files.write",
    agents: ["agent"],
    actor: { kind: "agent" as const, agent_id: "agent", run_id: "run" },
    because: "No standing permission covers this yet.",
  };
  it("reserves one-time review for private agent reply files and their revisions", () => {
    const input = { path: "sample.weird", base64: "QUJD", attach_to_reply: true };
    const file = { ...action, input, state: "pending" as const };
    for (const fields of [{}, { expect_version: 0 }, { expect_id: null, expect_version: null }]) {
      const a = { ...file, input: { ...input, ...fields } };
      expect(privateReply(a)).toBe(true);
      expect(alwaysFor(a, {}, "Someone")).toEqual({ tool: false });
      expect(isOrdinaryFileWrite(a)).toBe(false);
    }
    const revision = {
      ...file,
      private_reply: true,
      input: { ...input, expect_id: "draft", expect_version: 1 },
    };
    expect(privateReply(revision)).toBe(true);
    expect(alwaysFor(revision, {}, "Someone")).toEqual({ tool: false });
    expect(isOrdinaryFileWrite(revision)).toBe(false);
    for (const fields of [{ expect_id: "existing" }, { expect_version: 1 }, { attach_to_reply: false }]) {
      const a = { ...file, input: { ...input, ...fields } };
      expect(privateReply(a)).toBe(false);
      expect(alwaysFor(a, {}, null)).toEqual({ tool: true });
      expect(isOrdinaryFileWrite(a)).toBe(true);
    }
    expect(privateReply({ ...file, tool: "files.copy" })).toBe(false);
    expect(privateReply({ ...file, actor: { kind: "owner" } })).toBe(false);
  });
  it("excludes a different tool, team, higher effect and explicit rule", () => {
    expect(isOrdinaryFileWrite(action)).toBe(true);
    expect(isOrdinaryFileWrite({ ...action, tool: "files.remove" })).toBe(false);
    expect(isOrdinaryFileWrite({ ...action, agents: ["agent", "other"] })).toBe(false);
    expect(isOrdinaryFileWrite({ ...action, agents: ["other"] })).toBe(false);
    expect(isOrdinaryFileWrite({ ...action, effect: "send" })).toBe(false);
    expect(isOrdinaryFileWrite({ ...action, because: "A rule asks first." })).toBe(false);
    expect(() =>
      answerOf(
        { id: "request", tool: "files.remove", effect: "write" },
        {},
        {},
        { approve: true, remember: "file_hour" },
      ),
    ).toThrow();
  });
  it("leaves the clock to the computer doing the work and refuses edited requests", () => {
    const draft = { id: "request", ...action };
    const allow = { approve: true, remember: "file_hour" } as const;
    const answer = answerOf(draft, {}, {}, allow);
    expect(answer.remember).toBe("file_hour");
    expect(answer.limits).toBeUndefined();
    expect(() => answerOf(draft, {}, { path: "elsewhere" }, allow)).toThrow();
  });
  it("does not suggest saving an exception for owner-only choices", () => {
    for (const tool of [
      "sites.publish",
      "privacy.export",
      "objects.merge",
      "objects.unmerge",
      "social.approve",
      "social.publish_now",
      "mcp.hand_over",
    ]) {
      expect(alwaysFor({ tool, effect: "write" }, asha, "Client")).toEqual({ tool: false });
    }
  });
});

describe("one-time approval choices", () => {
  it("offers no standing permission for a command, even if a place is named", () => {
    expect(
      alwaysFor({ tool: "terminals.run", effect: "act" }, { place: "sales", object_id: "one" }, null),
    ).toEqual({ tool: false });
  });

  it("uses the engine's exact-review operations even when a recipient is known", () => {
    for (const tool of [
      "objects.customer_edit",
      "money.recurring_save",
      "money.recurring_step",
      "agents.propose_profile",
      "computer.sandbox_create",
      "messages.request_side_work",
      "playbooks.erase_departing_client",
    ]) {
      expect(fixedApprovalTools.has(tool), tool).toBe(true);
      expect(alwaysFor({ tool, effect: "write" }, asha, "Asha Traders")).toEqual({ tool: false });
    }
    expect(fixedApprovalTools.has("files.write")).toBe(false);
  });
});
