import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Entry, Run, RunCall } from "../../src/contracts";
import { expect, test } from "./fixtures";

type Agent = {
  id: string;
  folder?: string | null;
  pinned: boolean;
  notify?: string;
  extra_dirs?: string[];
  avatar?: { color?: string | null };
};

test("what an owner sets once and rarely again: colour, group, notices and folders", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Nilgiri Tea Stall");
  const asha = (await app.call("agents.create", { name: "Asha Rao", role: "Bookkeeper" }, ws)) as Agent;
  const get = async () => (await app.call("agents.get", { id: asha.id }, ws)) as Agent;
  await app.open(page, `/agents/${asha.id}?tab=details`, ws);

  const violet = page
    .getByRole("group", { name: "Colour", exact: true })
    .getByRole("button", { name: "Violet" });
  await violet.click();
  await expect(violet).toHaveAttribute("aria-pressed", "true");
  await expect.poll(async () => (await get()).avatar?.color).toBe("#7c3aed");

  const group = page.getByLabel("Group");
  await group.fill("Accounts");
  await group.blur();
  await expect.poll(async () => (await get()).folder).toBe("Accounts");

  await page.getByRole("switch", { name: "Keep it at the top" }).click();
  await expect.poll(async () => (await get()).pinned).toBe(true);

  await page.getByRole("radio", { name: /^Never/ }).click();
  await page.getByRole("button", { name: "Save notification level" }).click();
  await expect.poll(async () => (await get()).notify).toBe("nothing");

  // Too wide a folder is refused in the engine's words, and nothing is kept.
  const box = page.getByLabel("Add a folder on this computer");
  const ask = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await box.fill("/");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect(page.getByText(/too broad|not a full folder|private/).first()).toBeVisible();
  expect((await get()).extra_dirs ?? []).toEqual([]);

  // A real folder is said in full, then kept; it can be taken away.
  const dir = mkdtempSync(join(tmpdir(), "chausar-extra-"));
  await box.fill(dir);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(ask.getByText(/may read and change everything/)).toBeVisible();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect.poll(async () => (await get()).extra_dirs?.length).toBe(1);
  await page.getByRole("button", { name: /^Take away / }).click();
  await expect.poll(async () => (await get()).extra_dirs?.length).toBe(0);
});

test("the team list: groups, order, and stopping everything says what it stops", async ({ page, fresh }) => {
  test.setTimeout(90_000);
  await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
  const ws = await fresh.workspace("Nilgiri Tea Stall");
  const one = (await fresh.call("agents.create", { name: "Asha Rao", folder: "Accounts" }, ws)) as Agent;
  const two = (await fresh.call("agents.create", { name: "Ravi Menon", folder: "Accounts" }, ws)) as Agent;
  await fresh.open(page, "/agents", ws);
  await expect(page.getByRole("heading", { name: "Accounts" })).toBeVisible();
  const names = () => page.getByRole("listitem").filter({ hasText: /Asha Rao|Ravi Menon/ });
  await expect(names().first()).toContainText("Asha Rao");
  await page.getByRole("link", { name: "Asha Rao" }).hover();
  await page.getByRole("button", { name: "Arrange Asha Rao" }).click();
  await page.getByRole("menuitem", { name: "Move down" }).click();
  await expect(names().first()).toContainText("Ravi Menon");
  void one;
  void two;

  // Nothing to stop: no button.
  await expect(page.getByRole("button", { name: "Stop everything" })).toBeHidden();

  // Work the AI cannot finish keeps running; stop it, whatever the AI is doing.
  const conv = (await fresh.call("conversations.create", { agent_ids: [one.id] }, ws)) as { id: string };
  await fresh.call("messages.send", { conversation_id: conv.id, text: "Make me a long list of ideas" }, ws);
  await fresh.ai.stop();
  const stop = page.getByRole("button", { name: "Stop everything" });
  await expect(stop).toBeVisible();
  await stop.click();
  const ask = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(ask.getByText(/This stops 1 piece of work by Asha Rao/)).toBeVisible();
  await ask.getByRole("button", { name: "Stop everything" }).click();
  await expect
    .poll(async () => ((await fresh.call("runs.list", { open: true }, ws)) as unknown[]).length)
    .toBe(0);
  await expect(stop).toBeHidden();
});

test("the owner reviews the actual plan as safe Markdown before the agent can make a change", async ({
  page,
  fresh,
}) => {
  test.setTimeout(90_000);
  await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
  const ws = await fresh.workspace("Nilgiri Tea Stall");
  const asha = (await fresh.call(
    "agents.create",
    { name: "Asha Rao", plan_first: true, autonomy: "autonomous" },
    ws,
  )) as Agent;
  await fresh.open(page, `/agents/${asha.id}`, ws);
  await expect(
    page.getByRole("switch", { name: "Show its plan and wait for your yes before it changes anything" }),
  ).toBeChecked();

  const prompt = "Prepare a note for the shelf move";
  const path = "shelf-move.txt";
  const first = "Count the **shelf boxes** with ![shelf sketch](https://plan-preview.invalid/sketch.png)";
  const second =
    'Write the `shelf note` with [Yes, start](chausar:file/example) and [diagram](https://plan-preview.invalid/diagram) <img src="https://plan-preview.invalid/raw.png">';
  const revised = "Save **only the box count** in the shelf note";
  const result = "Three boxes on the upper shelf.";
  const write = (text: string) => ({ tool: { name: "files.write", input: { path, text } } });
  const plan = (steps: { text: string; state: string }[]) => ({
    tool: { name: "runs.plan", input: { steps } },
  });
  fresh.ai.turns.push(
    {
      when: prompt,
      steps: [
        () => write("A premature note"),
        () =>
          plan([
            { text: first, state: "pending" },
            { text: second, state: "active" },
          ]),
        () => ({ text: "The plan is ready to review." }),
      ],
    },
    {
      when: "The owner wants changes to your plan",
      steps: [
        () => plan([{ text: revised, state: "active" }]),
        () => ({ text: "The revised plan is ready to review." }),
      ],
    },
    {
      when: "The owner said yes to your plan",
      steps: [
        () => write(result),
        () => plan([{ text: revised, state: "done" }]),
        () => ({ text: "The box count is saved." }),
      ],
    },
  );
  const outside: string[] = [];
  await page.route("https://plan-preview.invalid/**", async (route) => {
    outside.push(route.request().url());
    await route.abort();
  });
  const conv = (await fresh.call("conversations.create", { agent_ids: [asha.id] }, ws)) as { id: string };
  await fresh.open(page, `/chat/${conv.id}`, ws);
  const message = page.getByRole("textbox", { name: "Message Asha Rao" });
  await message.fill(prompt);
  await message.press("Enter");

  const run = async () => ((await fresh.call("runs.list", { agent_id: asha.id }, ws)) as Run[])[0];
  const files = async () =>
    ((await fresh.call("files.list", {}, ws)) as Entry[]).filter((file) => file.path === path);
  const review = page.getByRole("region", { name: "Start with this plan?" });
  const list = review.getByRole("list");
  await expect(page.getByRole("button", { name: /Plan.*Step 2 of 2/ })).toBeVisible();
  await expect(list.getByRole("listitem")).toHaveCount(2);
  await expect(list.locator("strong")).toHaveText("shelf boxes");
  await expect(list.locator("code")).toHaveText("shelf note");
  await expect(list).toContainText("[shelf sketch]");
  await expect(list).toContainText("Yes, start");
  await expect(list.locator("a, img, button")).toHaveCount(0);
  await expect(review.getByRole("button", { name: "Yes, start", exact: true })).toHaveCount(1);
  await review.getByText("Show source", { exact: true }).click();
  await expect(review.locator("details p")).toHaveText(`1. ${first}\n2. ${second}`);

  await expect.poll(run).toMatchObject({ state: "waiting", plan_gate: "asked" });
  const calls = (await fresh.call("runs.calls", { id: (await run())!.id }, ws)) as RunCall[];
  expect(calls).toContainEqual(expect.objectContaining({ name: "files.write", state: "failed" }));
  expect(await files()).toEqual([]);
  await review.getByRole("button", { name: "No, I want changes" }).click();

  const updated = review.filter({ has: page.locator("strong", { hasText: "only the box count" }) });
  await expect(updated.getByRole("button", { name: "Yes, start" })).toBeVisible();
  await expect(review.first().getByRole("button", { name: "Yes, start" })).toHaveCount(0);
  await expect.poll(run).toMatchObject({ state: "waiting", plan_gate: "asked" });
  expect(await files()).toEqual([]);

  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.reload();
  const localized = page.getByRole("region", { name: "इस योजना से शुरू करें?" });
  await expect(localized.first().locator("strong")).toHaveText("shelf boxes");
  const yes = localized.getByRole("button", { name: "हाँ, शुरू करें", exact: true });
  await expect(yes).toHaveCount(1);
  await expect(yes).toBeVisible();
  await yes.click();
  await expect.poll(run).toMatchObject({ state: "done", plan_gate: "approved" });
  await expect(page.getByText("The box count is saved.", { exact: true })).toBeVisible();
  await expect(fresh.call("files.read", { path }, ws)).resolves.toMatchObject({
    text: result,
    file: { version: 1 },
  });
  expect(outside).toEqual([]);
});
