import { picture } from "./pictures";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import { type Stage, expect, test } from "./fixtures";

type Money = { minor: number; currency: string };
type Approval = {
  id: string;
  state: string;
  effect: string;
  input: { prompt: string; seconds?: number; count?: number };
  facts: { summary?: string; amount?: Money };
};
type Policy = {
  title: string;
  scope: { tools: string[] };
  limits: { max_each?: Money; max_per_month?: Money };
};

/** The agent asks to spend, and the owner changes the words and duration before answering. */
async function askAndEdit(page: Page, app: Stage, ws: string) {
  // Gemini accepts just one image, and OpenAI has no price per image. Use a
  // duration priced by the second so an edit changes a real quoted amount.
  const ref = await picture(app.call, ws, "flowers.png");
  const request = "Make a video advert for the garlands";
  app.ai.turns.push({
    when: request,
    steps: [
      () => ({
        tool: {
          name: "content.generate",
          input: {
            kind: "video",
            provider: "fal",
            model: "fal-ai/kling-video/v2.6/pro/image-to-video",
            refs: [ref],
            prompt: "A bright photo of marigold garlands",
            seconds: 5,
            confirm_cost: true,
          },
        },
      }),
    ],
  });
  await app.open(page, "/", ws);
  await page.getByRole("textbox").first().fill(request);
  await page.keyboard.press("Enter");
  const card = page.getByRole("article", { name: /Generate a video/ });
  const pay = card.getByRole("button", { name: "Approve order", exact: true });
  await expect(card.getByText(/^Estimated .*0\.35/)).toBeVisible();
  await card.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Edit first" }).click();
  await card.getByLabel("Prompt").fill("A bright photo of rose garlands");
  await card.getByLabel("Seconds").fill("10");
  await expect(card.getByText(/^Estimated .*0\.70/)).toBeVisible();
  await expect(card.getByText(/^Estimated .*0\.35/)).toHaveCount(0);
  return { card, pay };
}
const list = (app: Stage, ws: string) => app.call("approvals.list", {}, ws) as Promise<Approval[]>;
async function answered(app: Stage, ws: string): Promise<Approval> {
  await expect.poll(async () => (await list(app, ws))[0]?.state).toMatch(/done|failed/);
  const all = await list(app, ws);
  expect(all).toHaveLength(1);
  return all[0] as Approval;
}

test("an edited spending request sends the edit", async ({ page, app }) => {
  const ws = await app.workspace("Rose Flowers", { fal: true });
  const { card, pay } = await askAndEdit(page, app, ws);
  const said = (await card.getByText(/^Estimated /).textContent()) ?? "";
  await pay.click();
  const a = await answered(app, ws);
  expect(a.effect).toBe("spend");
  expect(a.input).toMatchObject({ prompt: "A bright photo of rose garlands", seconds: 10 });
  expect(a.facts.summary).toContain("rose garlands");
  expect(said).toContain(((a.facts.amount?.minor ?? 0) / 100).toFixed(2));
  expect(await app.call("permissions.list", {}, ws)).toEqual([]);
});

test("allowed from now on, it still sends the edit, within the limits that were set", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Marigold Flowers", { fal: true });
  const { card, pay } = await askAndEdit(page, app, ws);
  await card.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Always/ }).click();
  await card.getByLabel("Each time").fill("5");
  await card.getByLabel("In a month").fill("40");
  await pay.click();
  const a = await answered(app, ws);
  expect(a.input).toMatchObject({ prompt: "A bright photo of rose garlands", seconds: 10 });
  const rules = (await app.call("permissions.list", {}, ws)) as Policy[];
  expect(rules).toHaveLength(1);
  expect(rules[0]?.scope.tools).toEqual(["content.generate"]);
  expect(rules[0]?.limits.max_each?.minor).toBe(500);
  expect(rules[0]?.limits.max_per_month?.minor).toBe(4000);

  // The permissions page says it, takes it away, and puts it back as it was.
  await page.goto(`${app.url}/permissions`);
  await expect(page.getByText(/a month/)).toBeVisible();
  await page.getByRole("button", { name: "Remove" }).click();
  await expect(page.getByText(/a month/)).toBeHidden();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText(/a month/)).toBeVisible();
  expect(((await app.call("permissions.list", {}, ws)) as Policy[])[0]?.limits).toEqual(rules[0]?.limits);
});

test("what changed after the yes is not done, and can be asked again", async ({ page, app }) => {
  const ws = await app.workspace("Champa Flowers", { gemini: true });
  await app.open(page, "/", ws);
  await page.getByRole("textbox").first().fill("Make an advert for the garlands");
  await page.keyboard.press("Enter");
  const cards = page.getByRole("article", { name: /Generate a picture/ });
  const pay = cards.getByRole("button", { name: "Approve order", exact: true });
  await expect(cards.getByText(/^Estimated .*0\.07/)).toBeVisible();
  // The price changes after the yes, before the doing. The engine now records what it read when the
  // yes is given, so the change is made at that moment: a trigger rewrites the price of the approved
  // request, as a shop changing its price would.
  const [asked] = await list(app, ws);
  if (!asked?.facts.amount) throw new Error("Missing the picture quote");
  // A worker serves several workspaces. Change only this quote and leave no
  // trigger behind for the next test, even if the check fails.
  const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.exec(
      `CREATE TRIGGER price_moves AFTER UPDATE OF state ON approvals
       WHEN NEW.state = 'approved' AND NEW.id = '${asked.id.replaceAll("'", "''")}'
       BEGIN UPDATE approvals SET facts = json_set(facts, '$.amount.minor', 1) WHERE id = NEW.id; END`,
    );
    await pay.click();
    await expect(cards.getByText("Not done, because it changed")).toBeVisible();
  } finally {
    db.exec("DROP TRIGGER IF EXISTS price_moves");
    db.close();
  }
  await expect(cards.getByText("After you said yes, the price changed, so nothing was done.")).toBeVisible();
  await expect(cards.getByText("This did not work")).toBeHidden();
  await cards.getByRole("button", { name: "Ask again" }).click();
  // The agent asks with today's price, as a new request that waits for a new answer.
  await expect(cards).toHaveCount(2);
  await expect(cards.getByText(/^Estimated .*0\.07/)).toBeVisible();
  const all = await list(app, ws);
  expect(all.map((a) => a.state).sort()).toEqual(["failed", "pending"]);
});

test("an invalid quantity blocks payment and explains how to fix it before the owner answers", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Mogra Studio", { gemini: true });
  await app.open(page, "/", ws);
  await page.getByRole("textbox").first().fill("Make an advert for the flowers");
  await page.keyboard.press("Enter");
  const card = page.getByRole("article", { name: /Generate a picture/ });
  const pay = card.getByRole("button", { name: "Approve order", exact: true });
  await expect(card.getByText(/^Estimated .*0\.07/)).toBeVisible();
  await card.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Edit first" }).click();
  await card.getByLabel("Prompt").fill("A photo of flowers in a vase");
  await card.getByLabel("Count").fill("6");
  await expect(card.getByRole("alert")).toContainText("Set the quantity to one.");
  await expect(pay).toBeDisabled();
  await expect(card.getByText(/^Estimated /)).toHaveCount(0);
  expect(await list(app, ws)).toMatchObject([{ state: "pending", input: { count: 1 } }]);
  await card.getByLabel("Count").fill("1");
  await expect(card.getByRole("alert")).toBeHidden();
  await expect(pay).toBeEnabled();
  await expect(card.getByText(/^Estimated .*0\.07/)).toBeVisible();
  await expect(card.getByLabel("Prompt")).toHaveValue("A photo of flowers in a vase");
});
