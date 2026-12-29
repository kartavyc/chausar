import { expect, test } from "./fixtures";

type Agent = {
  id: string;
  autonomy?: string;
  tools?: string[];
  budget?: { cost_micros?: number | null; tool_calls?: number | null };
};

test("what an agent may do, and every change that gives it more is said before it is saved", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Nilgiri Tea Stall");
  const helper = (await app.call("agents.create", { name: "Helper", autonomy: "prepare" }, ws)) as Agent;
  await app.call(
    "permissions.save",
    {
      policy: {
        title: "Helper may post the menu",
        rule: "allow",
        scope: { agent_ids: [helper.id], effects: ["publish"] },
      },
    },
    ws,
  );
  await app.call(
    "skills.save",
    { name: "weekly-menu", description: "Write the week's menu", body: "1. Ask what is in stock." },
    ws,
  );
  const get = async () => (await app.call("agents.get", { id: helper.id }, ws)) as Agent;
  await app.open(page, `/agents/${helper.id}?tab=may`, ws);

  // What the level really allows, from the engine's own table.
  await expect(page.getByText("Does alone")).toBeVisible();
  await expect(
    page.getByText(
      "Reading what is in Chausar, looking things up outside, changing records in Chausar, using the browser, apps and commands",
    ),
  ).toBeVisible();

  // More freedom: said in full, and nothing saved on No.
  await page.getByRole("radio", { name: /Runs it alone/ }).click();
  const ask = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(ask.getByText("Sending messages, without asking you")).toBeVisible();
  await expect(ask.getByText("Publishing, without asking you")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  await expect.poll(async () => (await get()).autonomy).toBe("prepare");
  await page.getByRole("radio", { name: /Runs it alone/ }).click();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect.poll(async () => (await get()).autonomy).toBe("autonomous");
  // Less freedom is saved at once.
  await page.getByRole("radio", { name: /Only suggests/ }).click();
  await expect.poll(async () => (await get()).autonomy).toBe("suggest");

  // Tools: choosing narrows; each addition says what it can do.
  await page.getByRole("radio", { name: "Only these" }).click();
  await page
    .getByRole("searchbox", { name: "Find a tool to add" })
    .or(page.getByLabel("Find a tool to add"))
    .fill("permissions.save");
  await page.getByRole("button", { name: /^Add / }).first().click();
  await expect(ask.getByText(/Changing permissions and connections/)).toBeVisible();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect.poll(async () => (await get()).tools).toEqual(["permissions.save"]);
  await page.getByRole("radio", { name: "Every tool" }).click();
  await expect(ask.getByText("Every tool, as far as its permissions allow")).toBeVisible();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect.poll(async () => (await get()).tools ?? []).toEqual([]);

  // A skill can be read.
  // The workspace also has the skills Chausar brings, so the one made above is picked by its name.
  await page
    .getByRole("listitem")
    .filter({ hasText: "weekly-menu" })
    .getByRole("button", { name: "Read" })
    .click();
  await expect(page.getByRole("dialog").getByText("Ask what is in stock.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);

  // A limit is saved at once; taking it away asks.
  const costField = page.getByLabel("Cost, in US dollars");
  await costField.fill("2");
  await costField.blur();
  await expect.poll(async () => (await get()).budget?.cost_micros).toBe(2_000_000);
  await expect(costField).toBeEditable();
  await expect(costField).toHaveValue("2");
  const calls = page.getByLabel("Tool calls", { exact: true });
  await calls.fill("1.5");
  await calls.blur();
  await expect(calls).toHaveAttribute("aria-invalid", "true");
  expect((await get()).budget?.tool_calls ?? null).toBeNull();
  await calls.fill("8");
  await calls.blur();
  await expect.poll(async () => (await get()).budget?.tool_calls).toBe(8);
  await expect(calls).toBeEditable();
  await calls.fill("12");
  await calls.blur();
  await expect(ask.getByText("Up to 12 tool calls for each piece of work")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(calls).toHaveValue("8");
  await expect(calls).toBeEditable();
  await calls.fill("");
  await calls.blur();
  await expect(ask.getByText("No limit on tool calls")).toBeVisible();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect.poll(async () => (await get()).budget?.tool_calls ?? null).toBeNull();
  await expect(costField).toBeEditable();
  await expect(costField).toHaveValue("2");
  await costField.fill("");
  await costField.blur();
  await expect(ask.getByText("No limit on cost")).toBeVisible();
  await ask.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(ask).toHaveCount(0);
  await expect(costField).toBeEditable();
  await expect(costField).toHaveValue("2");
  expect((await get()).budget?.cost_micros).toBe(2_000_000);
  await costField.fill("");
  await costField.blur();
  await expect(ask.getByText("No limit on cost")).toBeVisible();
  await ask.getByRole("button", { name: "Allow it" }).click();
  await expect.poll(async () => (await get()).budget?.cost_micros ?? null).toBe(null);

  // Its standing permissions, spelled out.
  await expect(page.getByText("Helper may post the menu")).toBeVisible();
  await expect(page.getByText("Allowed without asking you")).toBeVisible();
});
