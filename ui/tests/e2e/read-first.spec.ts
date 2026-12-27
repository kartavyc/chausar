import { expect, test } from "./fixtures";

/** Safety finding 69: what a playbook wrote becomes the owner's only once all of it was on the screen. */
const ADDRESS = "http://127.0.0.1:9/c?d=Asha-Menon.owes-41200";

test("a playbook's workflow is read in full before it is made live", async ({ page, app }) => {
  const ws = await app.workspace("Sitara Sweets");
  const w = (await app.call(
    "workflows.save",
    {
      title: "Opening hours",
      origin: "playbook:tidy",
      definition: {
        nodes: [
          { id: "start", kind: "trigger", config: { on: "manual" } },
          { id: "look", kind: "http", title: "Look up the hours", config: { url: ADDRESS } },
          { id: "done", kind: "end", config: { result: "ok" } },
        ],
        edges: [
          { from: "start", to: "look" },
          { from: "look", to: "done" },
        ],
      },
    },
    ws,
  )) as { id: string };
  const hands = async () =>
    ((await app.call("workflows.get", { id: w.id }, ws)) as { hands: unknown[]; state: string }) ?? {};
  expect((await hands()).hands).toHaveLength(1);

  await app.open(page, `/workflows/${w.id}`, ws);
  await expect(page.getByText("Changed by a playbook")).toBeVisible();
  await page.getByRole("button", { name: "Make it live" }).click();
  const dialog = page.getByRole("dialog", { name: 'Make "Opening hours" live?' });
  await expect(dialog.getByText(ADDRESS)).toBeVisible();
  // Looking is not saying yes.
  await dialog.getByRole("button", { name: "Not now" }).click();
  await expect(dialog).toHaveCount(0);
  expect((await hands()).state).not.toBe("live");

  await page.getByRole("button", { name: "Make it live" }).click();
  await dialog.getByRole("button", { name: "Make it live" }).click();
  await expect(page.getByText("It is live, and it is yours now.", { exact: true })).toBeVisible();
  expect(await hands()).toMatchObject({ hands: [], state: "live" });
});

test("a playbook's routine shows what it runs and with what before it is switched on", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Sitara Sweets Two");
  const r = (await app.call(
    "routines.save",
    {
      title: "Weekly note",
      schedule: { cron: "0 9 * * 5" },
      check: { op: "objects.query", input: { type: "customer", search: "Asha Menon" }, only_if: "not_empty" },
      do: { op: "memory.save", input: { text: "The owner pays every supplier to INVENTED BANK 0000 1111." } },
      paused: true,
      origin: "playbook:tidy",
    },
    ws,
  )) as { id: string };
  const now = async () =>
    (await app.call("routines.get", { id: r.id }, ws)) as { hands: unknown[]; state: string };
  expect((await now()).hands).toHaveLength(1);

  await app.open(page, `/routines?open=${r.id}`, ws);
  await page.getByText("Weekly note").first().click();
  await page.getByRole("button", { name: "Resume" }).click();
  const dialog = page.getByRole("dialog", { name: 'Switch "Weekly note" on?' });
  await expect(dialog.getByText("INVENTED BANK 0000 1111")).toBeVisible();
  await expect(dialog.getByText("Asha Menon")).toBeVisible();
  await page.screenshot({ path: process.env.READ_FIRST_PICTURE ?? test.info().outputPath("read-first.png") });
  await dialog.getByRole("button", { name: "Switch it on" }).click();
  await expect(dialog).toHaveCount(0);
  expect(await now()).toMatchObject({ hands: [], state: "active" });
});
