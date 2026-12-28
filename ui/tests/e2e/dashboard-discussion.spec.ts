import type { Comment, Dashboard } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Bakery discussion");
  const d = (await app.call(
    "dashboards.save",
    {
      title: "Bakery week",
      pages: [
        {
          title: "Plan",
          widgets: [
            { kind: "text", title: "Oven", options: { text: "Heat at six" } },
            { kind: "text", title: "Shop", options: { text: "Open at nine" } },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  const read = async () => (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  const comments = async () => (await app.call("dashboards.comments", { id: d.id }, ws)) as Comment[];
  const answer = (value: string) =>
    app.ai.turns.push({
      when: "Suggest dashboard edits for review",
      steps: [() => ({ text: JSON.stringify({ changes: [{ card: 1, field: "title", value }] }) })],
    });
  return { d, ws, read, comments, answer };
}

test("comment on a card, draft from the comment, then publish the draft separately", async ({
  app,
  page,
}, info) => {
  const { d, ws, read, comments, answer } = await setup(app);
  answer("Ovens");
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("button", { name: "About Oven", exact: true }).click();
  await page.getByRole("menuitem", { name: "Comments" }).click();
  const dialog = page.getByRole("dialog");
  const click = (name: string) => dialog.getByRole("button", { name, exact: true }).click();
  await dialog.getByLabel("Add a comment").fill("We have two");
  await click("Comment");
  await expect(dialog).toContainText("Oven · Version 1");
  expect((await comments())[0]).toMatchObject({ version: 1, section: "Oven", state: "open", current: true });

  await click("Draft a revision");
  await expect(dialog).toContainText("We have two");
  await click("Review request");
  await click("Ask AI");
  await dialog.getByRole("checkbox", { name: "Title · Oven" }).click({ timeout: 12000 });
  await click("Save draft (1)");
  await expect(dialog.getByRole("button", { name: "Review draft" })).toBeVisible();
  expect((await read()).version).toBe(1);

  await click("Review draft");
  await expect(dialog).toContainText("Ovens");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => dialog.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("draft-mobile.png") });
  await click("Publish to dashboard");
  await expect(dialog).toContainText("No open comments");
  const after = await read();
  expect([after.version, after.pages[0]!.widgets![0]!.title]).toEqual([2, "Ovens"]);
  expect((await comments())[0]).toMatchObject({ state: "resolved", published_version: 2 });

  await click("Show resolved comments (1)");
  await click("Reopen");
  await expect(dialog.getByRole("button", { name: "Resolve", exact: true })).toBeVisible();
  await expect(dialog).toContainText("Changed since this comment");
  await expect(dialog.getByRole("button", { name: "Draft a revision" })).toHaveCount(0);
});

test("a newer version stops an old draft and an unposted comment, and loses neither", async ({
  app,
  page,
}) => {
  const { d, ws, read, comments } = await setup(app);
  const widget = d.pages[0]!.widgets![0]!.id;
  const said = (await app.call(
    "dashboards.comment",
    { id: d.id, widget, text: "We have two", version: 1 },
    ws,
  )) as Comment;
  const renamed = (title: string, at: number) =>
    d.pages.map((p) => ({ ...p, widgets: p.widgets!.map((w, i) => (i === at ? { ...w, title } : w)) }));
  await app.call(
    "dashboards.revision_draft",
    { id: d.id, comment: said.id, stamp: said.stamp, version: 1, pages: renamed("Ovens", 0) },
    ws,
  );
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Comments" }).click();
  const dialog = page.getByRole("dialog");
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  const input = dialog.getByLabel("Add a comment");
  await input.fill("Print this");
  await app.call(
    "dashboards.save",
    { id: d.id, version: 1, title: d.title, pages: renamed("Counter", 1) },
    ws,
  );
  await button("Comment on version 2").click();
  await expect(input).toHaveValue("Print this");
  await button("Comment").click();
  await expect.poll(async () => (await comments()).at(-1)).toMatchObject({ text: "Print this", version: 2 });

  await button("Review draft").click();
  await expect(dialog).toContainText("it cannot be published");
  await expect(button("Publish to dashboard")).toBeDisabled();
  await button("Discard draft").click();
  await expect(button("Draft a revision").first()).toBeVisible();
  expect((await read()).pages[0]!.widgets![0]!.title).toBe("Oven");
});
