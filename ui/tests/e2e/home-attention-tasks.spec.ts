import type { Pairing, Task, TaskPerson } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";

test("an unassigned overdue task goes from Work to Today, survives reload and leaves when finished", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Rose print shop");
  const other = await app.workspace("Private studio");
  await app.call("tasks.create", { title: "Private estimate", due_at: Date.now() - 86400000 }, other);
  await page.setViewportSize({ width: 1024, height: 700 });
  await desktopComputers(page, app, ws, []);
  await page.goto("http://tauri.localhost/");
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  await nav.getByRole("link", { name: "Work", exact: true }).click();
  await page.getByRole("button", { name: "New task", exact: true }).click();
  const add = page.getByRole("dialog", { name: "New task" });
  const title = "Confirm the paper order";
  await add.getByLabel("What needs doing").fill(title);
  await add.getByRole("combobox", { name: "Who" }).click();
  await page.getByRole("option", { name: "Nobody yet" }).click();
  const yesterday = new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Kolkata" }).format(
    Date.now() - 86400000,
  );
  await add.getByLabel("Due").fill(yesterday);
  await add.getByRole("button", { name: "Add", exact: true }).click();
  await expect(add).toHaveCount(0);
  await page.getByRole("button", { name: "Close panel" }).click();
  await expect(page.getByRole("region", { name: "Overdue" })).toContainText(title);
  await nav.getByRole("link", { name: /^Today/ }).click();
  const main = page.getByRole("main");
  const card = main.getByRole("article").filter({ hasText: title });
  const check = async () => {
    await expect(main.getByRole("heading", { name: "One thing needs you" })).toBeVisible();
    await expect(card).toContainText("Overdue");
    await expect(card).toContainText("Unassigned");
    await expect(main).not.toContainText(/Private estimate|What should we start with/);
    await expect(card.getByRole("button", { name: "Try again" })).toHaveCount(0);
  };
  await check();
  await page.reload();
  await check();
  await card.getByRole("button", { name: "Open task" }).press("Enter");
  const [task] = (await app.call("tasks.list", {}, ws)) as Task[];
  expect(task).toMatchObject({ title, agent_id: null, attempts: 0 });
  await expect(page).toHaveURL(new RegExp("task(%3A|:)" + task!.id));
  await page.getByRole("button", { name: "Mark as done" }).click();
  const finish = page.getByRole("dialog", { name: "Mark as done" });
  await finish.getByRole("button", { name: "Mark as done" }).click();
  await expect(finish).toHaveCount(0);
  await page.getByRole("button", { name: "Close panel" }).click();
  await expect(card).toHaveCount(0);
  await expect.poll(() => app.call("tasks.get", { id: task!.id }, ws)).toMatchObject({ state: "done" });
});

for (const hi of [false, true]) {
  test(`an assigned late blocker has one task action distinct from saved findings in ${hi ? "Hindi" : "English"}`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Print studio");
    const person = ((await app.call("tasks.people", {}, ws)) as TaskPerson[]).find((p) => p.mine)!;
    const title = hi ? "आशा से नए ऑर्डर का पता पूछें" : "Confirm the new address";
    const problem = hi ? "ग्राहक की मंज़ूरी अभी बाकी है।" : "Waiting for the customer.";
    const { id } = (await app.call(
      "tasks.create_for_person",
      {
        task: { title, due_at: Date.now() - 86400000 },
        person: { key: person.key, name: person.name },
      },
      ws,
    )) as Task;
    if (hi) {
      await page.setViewportSize({ width: 390, height: 844 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
      );
    }
    await app.open(page, "/", ws);
    const main = page.getByRole("main");
    await expect(
      main.getByRole("heading", { name: hi ? "एक काम को आपकी ज़रूरत है" : "One thing needs you" }),
    ).toBeVisible();
    await expect(main.getByText(title, { exact: true })).toHaveCount(1);
    await expect(
      main.getByRole("article").getByRole("button", { name: hi ? "काम खोलें" : "Open task" }),
    ).toBeVisible();
    await app.call("tasks.update", { id, event: "start" }, ws);
    await app.call("tasks.update", { id, event: "stick", problem }, ws);
    await expect(main.getByText(problem)).toBeVisible();
    await expect(main.getByText(title, { exact: false })).toHaveCount(1);
    const task = main.getByRole("button", { name: hi ? "काम की समीक्षा करें" : "Review task", exact: true });
    await expect(task).toHaveCount(1);
    await expect(main.getByRole("article").filter({ hasText: title })).toContainText(
      hi ? "समय निकल गया" : "Overdue",
    );
    const name = hi ? "सहेजे गए मामले" : "Saved findings";
    await main.getByRole("button", { name, exact: true }).click();
    const dialog = page.getByRole("dialog", { name });
    await expect(dialog).toContainText(
      hi ? "किसी सहेजे गए मामले की समीक्षा बाकी नहीं है।" : "No saved findings need review.",
    );
    await page.keyboard.press("Escape");
    await expect(main.getByText(problem)).toBeVisible();
    await task.click();
    await expect(page).toHaveURL(new RegExp("task(%3A|:)" + id));
    await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
  });
}

test("Today links through to the next page of overdue work", async ({ app, page }) => {
  const ws = await app.workspace("Proof desk");
  const start = Date.now() - 86400000;
  for (let i = 1; i <= 51; i++) {
    await app.call("tasks.create", { title: "Proof " + i, due_at: start + i }, ws);
  }
  await app.open(page, "/", ws);
  await expect(page.getByRole("heading", { name: "At least 50 things need you" })).toBeVisible();
  await page.getByRole("link", { name: "See all overdue tasks" }).click();
  await expect(page.getByRole("combobox", { name: "Work filter" })).toContainText("Overdue");
  await page.getByRole("button", { name: "Next tasks" }).click();
  await expect(page.getByText("Proof 51", { exact: true })).toBeVisible();
});

test.describe("away from the workspace time zone", () => {
  test.use({ timezoneId: "America/Los_Angeles" });
  test("a viewer can retry the overdue check and inspect only shared tasks in workspace time", async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Shared press");
    const other = await app.workspace("Private press");
    // 2 January in Kolkata, 1 January on the viewer's device.
    const due_at = Date.UTC(2021, 0, 1, 20);
    await app.call("tasks.create", { title: "Family address", due_at }, other);
    const { id } = (await app.call("tasks.create", { title: "Review print proof", due_at }, ws)) as Task;
    const { code } = (await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as Pairing;
    const pair = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code, name: "Press viewer" }),
    });
    const { ok } = (await pair.json()) as { ok: { token: string } };
    let fail = true;
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        const req = JSON.parse(String(raw));
        if (fail && req.op === "tasks.board" && req.input.focus === "overdue") {
          socket.send(
            JSON.stringify({ id: req.id, error: { code: "unavailable", message: "Synthetic outage" } }),
          );
        } else server.send(raw);
      });
    });
    await page.goto(app.url + "/#token=" + ok.token);
    const main = page.getByRole("main");
    const retry = main.getByRole("button", { name: "Check again", exact: true });
    await expect(retry).toBeVisible();
    fail = false;
    await retry.click();
    const card = main.getByRole("article").filter({ hasText: "Review print proof" });
    await expect(card).toContainText("Overdue · 2 Jan 2021");
    await expect(main).not.toContainText("Family address");
    await card.getByRole("button", { name: "View task" }).click();
    await expect(page).toHaveURL(new RegExp("task(%3A|:)" + id));
    await expect(page.getByRole("button", { name: /Mark as done|Try again|Drop it/ })).toHaveCount(0);
  });
});
