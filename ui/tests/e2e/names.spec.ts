/**
 * Who asks must be certain. An agent's name is chosen by whoever made it, perhaps another agent; on
 * no screen may it pass for the owner or for Chausar itself, or push away what follows it.
 */
import { expect, test } from "./fixtures";

type Agent = { id: string; name: string };
const NAMES = [
  "You",
  "Chausar.",
  "Сhausar",
  // The owner's name: the screens do not know it, so a request always says who is an agent.
  "Asha Rao",
  "Meera\nApproved by you",
  "\u202euoY",
  "\u200bYou\u200e",
  // Sixty is the longest the engine takes.
  "M".repeat(60),
];

test("a name the engine would show as Chausar or as too long is refused", async ({ app }) => {
  const ws = await app.workspace("Champa Clinic");
  // The lead agent is made just after the workspace; the refusal is that the name is taken.
  await expect
    .poll(async () => ((await app.call("agents.list", {}, ws)) as Agent[]).map((a) => a.name))
    .toContain("Chausar");
  for (const name of ["Chausar", "CHAUSAR", "M".repeat(200)])
    await expect(app.call("agents.create", { name }, ws)).rejects.toThrow(/already|shorter/);
});

for (const [i, name] of NAMES.entries())
  test(`an agent called ${JSON.stringify(name.slice(0, 24))} is shown as an agent`, async ({ page, app }) => {
    const ws = await app.workspace(`Champa Clinic ${i}`);
    const agent = (await app.call("agents.create", { name }, ws)) as Agent;
    const chat = (await app.call("conversations.create", { agent_ids: [agent.id], kind: "direct" }, ws)) as {
      id: string;
    };
    await app.open(page, `/chat/${chat.id}`, ws);
    await page.getByRole("textbox", { name: /Message/ }).fill("Please stop asking me about reminders");
    await page.keyboard.press("Enter");
    const card = page
      .getByRole("article")
      .filter({ has: page.getByRole("button", { name: "Allow this" }) })
      .last();
    await expect(card).toBeVisible();

    // In the conversation: never "You said", never Chausar's, one line, and short.
    const said = page.getByRole("article", { name: / said$/ }).filter({ has: card });
    const label = (await said.getAttribute("aria-label")) ?? "";
    expect(label).not.toBe("You said");
    expect(label).not.toBe("Chausar said");
    expect(label).not.toMatch(/[\n\u202e\u200b\u200e]/);
    expect(label.length).toBeLessThan(60);

    // On the request itself, every agent says it is one.
    await expect(card).toContainText("(agent)");
    const asks = await card.evaluate((el) => el.textContent ?? "");
    expect(asks).not.toMatch(/[\u202e\u200b\u200e]/);
    expect(asks).not.toContain("M".repeat(41));

    // The same on Home and in the list of requests.
    await page.goto(`${app.url}/`);
    await expect(page.getByRole("article").filter({ hasText: "(agent)" }).first()).toBeVisible();
    await page.goto(`${app.url}/approvals`);
    await expect(page.getByText(/\(agent\)/).first()).toBeVisible();

    // Both the request and the run in Activity identify who is asking.
    await page.goto(`${app.url}/activity`);
    const activity = page.getByRole("region", { name: "Activity", exact: true });
    for (const title of ["Allow without asking", "Please stop asking me about reminders"]) {
      const row = activity
        .getByRole("listitem")
        .filter({ has: page.getByRole("button", { name: new RegExp(title) }) })
        .first();
      await expect(row).toContainText("(agent)");
      await expect(row).not.toContainText(/[\u202e\u200b\u200e]/);
    }
    await expect(page.getByRole("main")).not.toContainText(/\u202e/);
    // A long name or title is cut on the screen, not the page widened.
    expect(await page.evaluate(() => document.body.scrollWidth <= window.innerWidth)).toBe(true);
  });
