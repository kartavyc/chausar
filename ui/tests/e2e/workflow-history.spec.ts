import { expect, test } from "./fixtures";

test("follow a live run, filter history and recover the last put-away workflow", async ({ page, app }) => {
  const ws = await app.workspace("Print workshop");
  const title = "Check a print proof";
  const w = (await app.call(
    "workflows.save",
    {
      title,
      definition: {
        nodes: [
          { id: "start", kind: "trigger", config: { on: "manual" } },
          {
            id: "proof",
            kind: "human",
            config: { question: "Is the colour right?", choices: [{ id: "yes", label: "Looks right" }] },
          },
          { id: "done", kind: "end", config: { result: "ok" } },
        ],
        edges: [
          { from: "start", to: "proof" },
          { from: "proof", port: "yes", to: "done" },
        ],
      },
    },
    ws,
  )) as { id: string };
  await app.call("workflows.publish", { id: w.id }, ws);
  const run = (await app.call("workflows.run", { id: w.id, input: {} }, ws)) as { id: string };
  await app.open(page, "/workflows", ws);
  const main = page.getByRole("main");
  const button = (name: string) => main.getByRole("button", { name, exact: true });
  const choose = async (name: string, value: string) => {
    await main.getByRole("combobox", { name, exact: true }).click();
    await page.getByRole("option", { name: value, exact: true }).click();
  };
  await button("Run history").click();
  await expect(main.getByRole("heading", { name: "Run history" })).toBeVisible();
  await expect(
    main
      .getByRole("list", { name: "Runs" })
      .getByText("Needs you", { exact: true })
      .filter({ visible: true }),
  ).toBeVisible();
  await choose("Workflow", title);
  await choose("Run status", "Waiting");
  await expect(
    main
      .getByRole("list", { name: "Runs" })
      .getByText("Needs you", { exact: true })
      .filter({ visible: true }),
  ).toBeVisible();
  await app.call("workflows.run_cancel", { id: run.id }, ws);
  await expect(main.getByText("No matching runs")).toBeVisible();
  await choose("Run status", "Stopped");
  await page.setViewportSize({ width: 390, height: 844 });
  await main.getByRole("link", { name: title }).click();
  await expect(page).toHaveURL(new RegExp("/runs/" + run.id));
  await button("Run history").click();
  await expect(main.getByRole("combobox", { name: "Run status" })).toHaveText("Stopped");
  await button("Workflows").click();
  await main.getByRole("list", { name: "Workflows" }).getByRole("link", { name: title }).hover();
  await button("More for " + title).click();
  await page.getByRole("menuitem", { name: "Put away" }).click();
  await expect(main.getByText("No workflows yet")).toBeVisible();
  await choose("Show", "Put away");
  await main.getByRole("list", { name: "Workflows" }).getByRole("link", { name: title }).hover();
  await button("More for " + title).click();
  await page.getByRole("menuitem", { name: "Bring back" }).click();
  await expect(main.getByText("None like that")).toBeVisible();
  await choose("Show", "In use");
  await expect(
    main.getByRole("list", { name: "Workflows" }).getByRole("link", { name: title }),
  ).toBeVisible();
});
