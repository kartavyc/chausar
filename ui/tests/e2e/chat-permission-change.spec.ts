import type { Agent, Approval, Autonomy, Conversation, Policy, PolicyInput } from "../../src/contracts";
import { expect, test } from "./fixtures";

const levels: Autonomy[] = ["suggest", "prepare", "within_limits", "autonomous"];
for (const autonomy of levels) {
  test(`chat reviews a standing permission change at ${autonomy}`, async ({ app, page }) => {
    const ws = await app.workspace("Sample print shop");
    const agent = (await app.call("agents.create", { name: "Mira", autonomy }, ws)) as Agent;
    const chat = (await app.call(
      "conversations.create",
      { title: "Permission review", agent_ids: [agent.id] },
      ws,
    )) as Conversation;
    const initial: PolicyInput = {
      title: "Ask about drafts",
      rule: "ask",
      scope: { tools: ["files.write"], effects: ["write"] },
    };
    const { id } = (await app.call("permissions.save", { policy: initial }, ws)) as Policy;
    const saved = () => app.call("permissions.list", {}, ws) as Promise<Policy[]>;
    const site = "browser:sample.example:button:Publish";
    const proposed: PolicyInput = {
      title: "Block publishing at the sample site",
      rule: "deny",
      scope: { tools: ["browser.publish"], object_ids: [site] },
    };
    const prompt = "Propose a change to my sample permission";
    app.ai.turns.push({
      when: prompt,
      steps: [
        () => ({ tool: { name: "permissions.save", input: { id, policy: proposed } } }),
        () => ({ text: "I proposed the sample change." }),
      ],
    });

    await app.open(page, `/chat/${chat.id}`, ws);
    const composer = page.getByRole("textbox", { name: /Message Mira/ });
    await composer.fill(prompt);
    await composer.press("Enter");
    const card = page.getByRole("article", { name: /^Never allow: browser\.publish/ });
    const save = card.getByRole("button", { name: "Save permission change" });
    const rule = card
      .getByRole("row")
      .filter({ has: page.getByRole("rowheader", { name: "Rule", exact: true }) });
    await expect(card.getByRole("table", { name: "Standing permission in this workspace" })).toBeVisible();
    await expect(card.getByRole("columnheader", { name: "Existing permission" })).toBeVisible();
    await expect(card.getByRole("columnheader", { name: "Proposed permission" })).toBeVisible();
    await expect(rule.getByRole("cell")).toHaveText(["Always ask first", "Never allow"]);
    await expect(card.getByText(site, { exact: true })).toBeVisible();
    await expect(card.getByText("Changing records in Chausar", { exact: true })).toBeVisible();
    expect(await saved()).toMatchObject([{ id, rule: "ask" }]);

    const [request] = (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
    expect(request).toMatchObject({ tool: "permissions.save", facts: { object_id: id } });
    const approval = () => app.call("approvals.get", { id: request!.id }, ws) as Promise<Approval>;
    await card.getByRole("button", { name: "More", exact: true }).click();
    await expect(page.getByRole("menuitem", { name: /Always|Edit first/ })).toHaveCount(0);

    if (autonomy === "suggest") {
      await page.getByRole("menuitem", { name: "Decline with a reason" }).click();
      await card.getByRole("textbox", { name: "Reason for saying no" }).fill("Keep the draft rule.");
      await card.getByRole("button", { name: "Say no" }).click();
      await expect.poll(approval).toMatchObject({ state: "declined", answer_note: "Keep the draft rule." });
      expect(await saved()).toMatchObject([{ id, rule: "ask" }]);
      return;
    }

    await page.keyboard.press("Escape");
    await app.call("permissions.save", { id, policy: { ...initial, rule: "allow" } }, ws);
    await expect(rule.getByRole("cell")).toHaveText(["Always ask first", "Never allow"]);
    await save.click();
    await expect(
      card.getByText("This has changed since you opened it. Read it again before you answer."),
    ).toBeVisible();
    await expect(rule.getByRole("cell")).toHaveText(["Allow without asking", "Never allow"]);
    expect(await saved()).toMatchObject([{ id, rule: "allow" }]);
    const refreshed = await approval();
    expect(refreshed.state).toBe("pending");
    expect(refreshed.facts.bound).not.toBe(request!.facts.bound);

    await save.click();
    await expect.poll(approval).toMatchObject({ state: "done" });
    expect(await saved()).toMatchObject([{ id, rule: "deny", scope: proposed.scope }]);
  });
}
