import { DatabaseSync } from "node:sqlite";
import { readFile } from "node:fs/promises";
import { expect, test } from "./fixtures";
test("review is annual, uses real activity and exports exactly the chosen anonymous card", async ({
  page,
  app,
}, info) => {
  const name = "Secret Studio";
  const ws = await app.workspace(name);
  const task = (await app.call("tasks.create", { title: "Private job" }, ws)) as { id: string };
  await app.call("tasks.update", { id: task.id, event: "finish" }, ws);
  const y = (await app.call("conversations.year", {}, ws)) as { year: number };
  const chat = (await app.call("conversations.create", {}, ws)) as { id: string };
  // Seed a complete past year to exercise the graph even on New Year's Day.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    // The engine can be finishing the previous task in its own connection.
    db.exec("PRAGMA busy_timeout=5000; BEGIN IMMEDIATE");
    const add = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES(?,?,?,'owner','complete','Private job',?,?)",
    );
    for (let month = 0; month < 12; month++) {
      const at = Date.UTC(y.year - 1, month, 15);
      for (let n = 0; n <= month; n++) add.run(ws + "_" + month + "_" + n, ws, chat.id, at, at);
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  await app.open(page, "/dashboards", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Year in review").click();
  await button("Rhythm").focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByText("Agents replying")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("heading", { name: "Tasks completed" })).toBeVisible();
  await page.screenshot({ animations: "disabled", path: info.outputPath("activity.png") });
  await button("Share card").click();
  const canvas = page.getByRole("dialog").locator("canvas");
  await expect(canvas).toHaveAccessibleName(/Tasks completed · 1/);
  await expect(canvas).not.toHaveAccessibleName(/Secret Studio|Private job/);
  const image = () => canvas.evaluate((e) => (e as HTMLCanvasElement).toDataURL());
  const anonymous = await image();
  const check = page.getByRole("checkbox", { name: "Include workspace name" });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ animations: "disabled", path: info.outputPath("phone.png") });
  await check.click();
  await expect(canvas).toHaveAccessibleName(/Secret Studio/);
  await expect.poll(image).not.toEqual(anonymous);
  await check.click();
  await expect.poll(image).toEqual(anonymous);
  const download = page.waitForEvent("download");
  await button("Download PNG").click();
  const bytes = await readFile(await (await download).path());
  expect(bytes.readUInt32BE(16)).toBe(1200);
  expect(bytes.readUInt32BE(20)).toBe(660);
  expect(bytes.toString("base64")).toBe(anonymous.split(",")[1]);
  await page.getByRole("combobox", { name: "Review year" }).click();
  await page.getByRole("option", { name: String(y.year - 1) }).click();
  await expect(page.getByText("78", { exact: true })).toBeVisible();
  await expect(page.getByText("December · 12", { exact: true })).toHaveCount(1);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.screenshot({ animations: "disabled", path: info.outputPath("year.png") });
  await page.getByRole("combobox", { name: "Review year" }).click();
  await page.getByRole("option", { name: String(y.year - 2) }).click();
  await expect(page.getByText("No saved activity for this year. Try another year.")).toBeVisible();
  await expect(canvas).toHaveCount(0);
});
