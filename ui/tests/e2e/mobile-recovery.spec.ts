import { expect, test, KEYS } from "./fixtures";

test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

test("a phone can install from Settings, check the real connection and recover after an offline launch", async ({
  page,
  fresh,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Confidential studio");
  await page.goto(fresh.url + "/health");
  await page.evaluate(async () => {
    localStorage.setItem("chausar.cache.approvals", "private answer");
    for (const name of ["chausar-data-v1", "chausar-shell-v1", "other-app"]) await caches.open(name);
  });
  await fresh.open(page, "/settings/this-device", ws);
  await page.waitForFunction(() => Boolean(navigator.serviceWorker.controller));
  // An authenticated read that used to get persisted with no account boundary.
  const privateRead = () =>
    page.evaluate(async (token) => {
      try {
        const response = await fetch("/api/op/workspaces.list", {
          method: "POST",
          headers: { authorization: "Bearer " + token, "content-type": "application/json" },
          body: "{}",
        });
        return (await response.text()).includes("Confidential studio");
      } catch {
        return false;
      }
    }, fresh.token);
  expect(await privateRead()).toBe(true);
  expect(await page.evaluate(() => caches.keys())).toEqual(["other-app"]);
  expect(await page.evaluate(() => localStorage.getItem("chausar.cache.approvals"))).toBeNull();
  const check = page.getByRole("button", { name: "Check connection" });
  await check.click();
  await expect(page.getByText(/Chausar answered in \d+ ms/)).toBeVisible();
  // Headless Chrome does not provide an OS installer. Exercise the one-use browser event.
  await page.evaluate(() => {
    const prompt = new Event("beforeinstallprompt", { cancelable: true });
    Object.assign(prompt, {
      prompt: async () => (document.body.dataset.install = "requested"),
      userChoice: Promise.resolve({ outcome: "accepted" }),
    });
    window.dispatchEvent(prompt);
  });
  await page.getByRole("button", { name: "Install Chausar", exact: true }).click();
  await expect(page.locator("body")).toHaveAttribute("data-install", "requested");
  await expect(page.getByText("Installation requested. Check your device to finish.")).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event("appinstalled")));
  await expect(page.getByText("Chausar is installed on this device.")).toBeVisible();
  fresh.kill();
  await expect(page.getByText("Chausar is not responding")).toBeVisible();
  await expect(page.getByRole("heading", { name: "This device", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Details", exact: true }).click();
  await expect(page.getByText(/still read the open page/)).toBeVisible();
  expect(await privateRead()).toBe(false);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Waiting for a connection" })).toBeVisible();
  await expect(page.locator("body")).not.toContainText("Confidential studio");
  await fresh.restart();
  await page.getByRole("button", { name: "Try now" }).click();
  await expect(check).toBeVisible();
  await expect(page).toHaveURL(/\/settings\/this-device$/);
});

test("a disconnected action never runs on reconnect, and private views refresh in place", async ({
  page,
  fresh,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Flight lab");
  const save = (title: string) =>
    fresh.call(
      "workflows.save",
      {
        title,
        definition: {
          nodes: [
            { id: "start", kind: "trigger", config: { on: "manual" } },
            { id: "done", kind: "end", config: { result: "ok" } },
          ],
          edges: [{ from: "start", to: "done" }],
        },
      },
      ws,
    );
  await save("First run");
  await fresh.open(page, "/workflows", ws);
  const more = page.getByRole("button", { name: "More for First run" });
  await expect(more).toBeVisible();
  fresh.kill();
  await expect(page.getByText("Chausar is not responding")).toBeVisible();
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Work", exact: true })
    .click();
  await expect(page.getByText("This page will open when Chausar reconnects")).toBeVisible();
  await page.getByRole("button", { name: "Return to the open page" }).click();
  await more.click();
  await page.getByRole("menuitem", { name: "Make a copy" }).click();
  await expect(page.getByText("No connection. This action was not sent.")).toBeVisible();
  await fresh.restart();
  await save("After restart");
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect(page.getByRole("link", { name: "After restart" })).toBeVisible();
  await expect(page.getByText("Chausar is not responding")).toHaveCount(0);
  await expect(page.getByRole("list", { name: "Workflows" }).getByRole("link")).toHaveCount(2);
});
