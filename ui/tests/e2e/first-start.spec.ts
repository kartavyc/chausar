import { KEYS, expect, test } from "./fixtures";

test("nothing is called connected before an AI has answered", async ({ page, fresh }) => {
  await fresh.open(page);
  const start = page.getByRole("heading", { name: "Which AI should do the work?" });
  await expect(start).toBeVisible();
  await expect(page.getByText("None was found on this computer.")).toBeVisible();

  // A wrong key is explained beside the field, and nothing is kept.
  await page.getByRole("button", { name: "Add key OpenAI" }).click();
  const key = page.getByLabel("Key", { exact: true });
  const connect = page.getByRole("dialog").getByRole("button", { name: "Connect", exact: true });
  await expect(connect).toBeDisabled();
  await key.fill(KEYS.wrong);
  await connect.click();
  await expect(page.getByText("OpenAI did not accept this key.")).toBeVisible();
  expect((await openai(fresh.call)).connected).toBe(false);
  await expect(key).toHaveValue("");
  await expect(connect).toBeDisabled();

  // A key that is accepted but has no credit has not answered, so this is still the first start.
  await key.fill(KEYS.noCredit);
  await connect.click();
  await expect(page.getByText("out of credit")).toBeVisible();
  await expect(start).toBeVisible();
  await expect(page.getByText("Ready", { exact: true })).toBeHidden();
  await page.reload();
  await expect(start).toBeVisible();

  await page.getByRole("button", { name: "More for OpenAI" }).click();
  await page.getByRole("menuitem", { name: "Change the key" }).click();
  await key.fill(KEYS.good);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "What should we start with?" })).toBeVisible();
  expect((await openai(fresh.call)).answered_at).toBeTruthy();
  expect(new Set(fresh.ai.seen)).toEqual(new Set(Object.values(KEYS)));

  // One that breaks later is fixed where the work is. It never takes the window away again.
  await fresh.ai.stop();
  await fresh.call("providers.detect", { id: "openai" });
  await page.reload();
  await expect(page.getByRole("heading", { name: "What should we start with?" })).toBeVisible();
});

test("looking around first is possible, and the AI can be added later", async ({ page, fresh }) => {
  await fresh.open(page);
  await page.getByRole("button", { name: "Look around first" }).click();
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  // Before anything is sent, the box says an AI is needed, and the way there.
  await expect(page.getByText("Choose which AI does the work first.")).toBeVisible();
  await page.getByRole("button", { name: "Choose an AI" }).click();
  await expect(page).toHaveURL(/\/settings\/ai$/);
  await page.goto(`${fresh.url}/settings/ai`);
  await expect(page.getByRole("button", { name: "Add key OpenAI" })).toBeVisible();
  await expect(page.getByText("Ready", { exact: true })).toBeHidden();
});

type Openai = { id: string; connected: boolean; answered_at?: number | null };
async function openai(call: (op: string) => Promise<unknown>): Promise<Openai> {
  const p = ((await call("providers.list")) as Openai[]).find((x) => x.id === "openai");
  if (!p) throw new Error("OpenAI is not in the list");
  return p;
}
