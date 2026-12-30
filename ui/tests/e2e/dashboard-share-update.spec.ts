import type { Dashboard, Published, PublishPreview } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function save(app: Stage, ws: string, day: string, prior?: Dashboard) {
  return (await app.call(
    "dashboards.save",
    {
      id: prior?.id,
      version: prior?.version,
      title: "Workshop schedule",
      pages: [
        {
          id: "agenda",
          title: "Agenda",
          widgets: [{ kind: "text", title: "Welcome", options: { text: "Paper crafts" } }],
        },
        {
          id: "delivery",
          title: "Supplies",
          widgets: [{ kind: "text", title: "Delivery", options: { text: day } }],
        },
      ],
    },
    ws,
  )) as Dashboard;
}

test("the owner reviews all pages and replaces only the protected copy at the existing URL", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Shared workshop");
  const first = await save(app, ws, "Monday");
  const input = { id: first.id, protection: "day" };
  const { content } = (await app.call("dashboards.publish_preview", input, ws)) as PublishPreview;
  const link = (await app.call("dashboards.publish", { ...input, content }, ws)) as Published;
  const url = app.url + link.path;
  const read = () => page.request.post(url, { form: { passcode: link.passcode! } });
  const second = await save(app, ws, "Tuesday", first);
  expect(await (await read()).text()).toContain("Monday");
  await app.open(page, "/dashboards/" + first.id, ws);
  const more = page.getByRole("main").getByRole("button", { name: "More", exact: true });
  await more.click();
  await page.getByRole("menuitem", { name: "Update shared copy" }).click();
  const dialog = page.getByRole("dialog", { name: "Replace the copy at the same link?" });
  await expect(dialog.getByText(/Readers need the same link and passcode/)).toBeVisible();
  const copy = dialog.frameLocator("iframe");
  await expect(copy.getByText("Paper crafts")).toBeVisible();
  await expect(copy.getByText("Tuesday")).toBeVisible();
  const confirm = dialog.getByRole("checkbox", { name: "I reviewed every page for these readers" });
  const update = dialog.getByRole("button", { name: "Update shared copy" });
  await expect(update).toBeDisabled();
  await confirm.click();
  const third = await save(app, ws, "Wednesday", second);
  await expect(dialog.getByRole("alert")).toContainText("The dashboard or link changed");
  expect(await (await read()).text()).toContain("Monday");
  await dialog.getByRole("button", { name: "Look again" }).click();
  await expect(copy.getByText("Wednesday")).toBeVisible();
  await expect(update).toBeDisabled();
  await confirm.click();
  await update.click();
  await expect(dialog).toHaveCount(0);
  await save(app, ws, "Thursday", third);
  const shared = await (await read()).text();
  expect(shared).toContain("Wednesday");
  expect(shared).not.toMatch(/Monday|Tuesday|Thursday/);
  expect(await (await page.request.get(url)).text()).not.toContain("Wednesday");
  expect((await page.request.post(url, { form: { passcode: "wrong" } })).status()).toBe(403);
  expect(((await app.call("dashboards.get", { id: first.id }, ws)) as Dashboard).protected_until).toBe(
    link.expires_at,
  );
  await more.click();
  await page.getByRole("menuitem", { name: "Stop sharing by link" }).click();
  await expect.poll(async () => (await read()).status()).toBe(404);
});

test("protected link follows reviewed layout saves, pauses on new text and rolls back independently", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Layout workshop");
  const first = await save(app, ws, "Monday");
  const input = { id: first.id, protection: "week" };
  const { content } = (await app.call("dashboards.publish_preview", input, ws)) as PublishPreview;
  const issued = (await app.call("dashboards.publish", { ...input, content }, ws)) as Published;
  const url = app.url + issued.path;
  const read = async () => {
    const response = await page.request.post(url, { form: { passcode: issued.passcode! } });
    expect(response.status()).toBe(200);
    return response.text();
  };
  await app.open(page, "/dashboards/" + first.id, ws);
  const bar = page.getByRole("region", { name: "Protected link" });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const reviewed = page.getByRole("checkbox", { name: "I reviewed every page for these readers" });
  const follow = async () => {
    await button("Review sharing").click();
    await expect(page.getByRole("radio", { name: /Keep a fixed copy/ })).toBeChecked();
    await reviewed.check();
    await page.getByRole("radio", { name: /Follow my layout changes/ }).check();
    await expect(reviewed).not.toBeChecked();
    await expect(button("Update and follow layout")).toBeDisabled();
    await reviewed.check();
    await button("Update and follow layout").click();
    await expect(bar).toContainText("Following your layout changes");
  };
  await expect(bar).toContainText("Fixed copy");
  await follow();
  await button("Arrange").click();
  await button("Move page later").press("Enter");
  await button("Save changes").click();
  await expect(bar).toContainText("Shared version 2");
  expect(await read()).toMatch(/Monday[\s\S]*Paper crafts/);
  const current = (await app.call("dashboards.get", { id: first.id }, ws)) as Dashboard;
  await save(app, ws, "Private booking", current);
  await expect(bar).toContainText("Updates paused");
  await expect(bar).toContainText("Shared version 2");
  expect(await read()).not.toContain("Private booking");
  await button("Review rollback to version 1").click();
  await expect(page.frameLocator("iframe").getByText("Monday")).toBeVisible();
  await reviewed.check();
  await button("Roll back and pin").click();
  await expect(bar).toContainText("Shared version 1");
  await expect(bar).toContainText("Fixed copy");
  expect(await read()).toMatch(/Paper crafts[\s\S]*Monday/);
  expect(((await app.call("dashboards.get", { id: first.id }, ws)) as Dashboard).version).toBe(3);
  await follow();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => {
    if (window.top === window) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
  });
  await page.reload();
  await button("अपडेट रोकें और यही कॉपी रखें").click();
  await expect(page.getByRole("region", { name: "पासकोड वाला लिंक" })).toContainText("तय कॉपी");
  await button("साझा करने के विकल्प देखें").click();
  await expect(page.getByRole("radio", { name: /एक तय कॉपी रखें/ })).toBeChecked();
  await expect(page.getByRole("radio", { name: /मेरे लेआउट के बदलाव/ })).not.toBeChecked();
  await page.keyboard.press("Escape");
  await app.call("dashboards.unpublish", { id: first.id }, ws);
  await expect.poll(async () => (await page.request.get(url)).status()).toBe(404);
});
