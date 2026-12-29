import type { Workspace } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, KEYS, test } from "./fixtures";

test("desktop settings follow the selected computer through switches and a reconnect", async ({
  fresh: home,
  second: linked,
  page,
}) => {
  const localWorkspace = await home.workspace("Paper studio");
  const linkedWorkspace = await linked.workspace("Print studio");
  const host = new URL(linked.url).host;
  const key = "browser.language";
  await home.call("providers.connect", { id: "openai", key: KEYS.good });
  await linked.call("providers.connect", { id: "openai", key: KEYS.good });
  await home.call("settings.set", { key, value: "hi" });
  await linked.call("settings.set", { key, value: "en" });
  await desktopComputers(page, home, localWorkspace, [
    { id: host, url: linked.url, token: linked.token, name: "Print studio server" },
  ]);
  await page.addInitScript(
    ([host, workspace]) => sessionStorage.setItem("chausar.window-workspace." + host, workspace),
    [host, linkedWorkspace] as const,
  );
  const writes: { host: string; op: string; workspace?: string }[] = [];
  page.on("websocket", (socket) => {
    socket.on("framesent", ({ payload }) => {
      if (typeof payload !== "string") return;
      const { op, workspace } = JSON.parse(payload);
      if (op === "settings.set" || op === "workspaces.update")
        writes.push({ host: new URL(socket.url()).host, op, workspace });
    });
  });

  await page.goto("http://tauri.localhost/settings/workspace");
  const rail = page.getByRole("navigation", { name: "Computers", exact: true });
  const local = rail.getByRole("button", { name: "This computer", exact: true });
  const remote = rail.getByRole("button", { name: host, exact: true });
  const settings = page.getByRole("link", { name: "Settings", exact: true });
  const sections = page.getByRole("navigation", { name: "Settings", exact: true });
  const section = async (name: string) => {
    const group = sections.getByRole("button", {
      name: name === "Browser profiles" ? "Advanced" : "General",
      exact: true,
    });
    if ((await group.getAttribute("aria-expanded")) === "false") await group.click();
    await sections.getByRole("link", { name, exact: true }).click();
  };
  const workspaceName = page.getByRole("textbox", { name: "Name", exact: true });
  const browserLanguage = page.getByRole("combobox", { name: "Chausar browser language" });
  const dark = page.getByRole("radio", { name: "Dark", exact: true });

  await expect(workspaceName).toHaveValue("Paper studio");
  await section("This device");
  await dark.click();
  await expect(dark).toBeChecked();
  await section("Browser profiles");
  await expect(browserLanguage).toHaveText("हिन्दी");

  await remote.click();
  await settings.click();
  await expect(remote).toHaveAttribute("aria-pressed", "true");
  await section("This device");
  await expect(page.getByRole("radio", { name: "Same as computer", exact: true })).toBeChecked();
  await expect(page.getByText("Connected to Print studio server", { exact: true })).toBeVisible();
  await section("Workspace");
  await expect(workspaceName).toHaveValue("Print studio");
  await workspaceName.fill("Print and design studio");
  await workspaceName.press("Tab");
  await expect(page.getByRole("button", { name: "Workspace: Print and design studio" })).toBeVisible();

  await section("Browser profiles");
  await expect(browserLanguage).toHaveText("English");
  await linked.kill();
  await expect(page.getByText("Chausar is not responding", { exact: true })).toBeVisible();
  await expect(remote).toHaveAttribute("aria-pressed", "true");
  await linked.restart();
  await expect(browserLanguage).toBeEnabled({ timeout: 15_000 });
  await browserLanguage.click();
  await page.getByRole("option", { name: "Same as computer", exact: true }).click();
  await expect(browserLanguage).toHaveText("Same as computer");

  await local.click();
  await expect(local).toHaveAttribute("aria-pressed", "true");
  await page.goBack();
  await expect(remote).toHaveAttribute("aria-pressed", "true");
  await expect(browserLanguage).toHaveText("Same as computer");
  await local.click();
  await settings.click();
  await expect(local).toHaveAttribute("aria-pressed", "true");
  await section("Workspace");
  await expect(workspaceName).toHaveValue("Paper studio");
  await section("This device");
  await expect(dark).toBeChecked();
  await section("Browser profiles");
  await expect(browserLanguage).toHaveText("हिन्दी");
  await page.reload();
  await expect(browserLanguage).toHaveText("हिन्दी");
  await expect(home.call("settings.get", { key })).resolves.toBe("hi");
  await expect(linked.call("settings.get", { key })).resolves.toBe("system");
  const workspaces = (await linked.call("workspaces.list")) as Workspace[];
  expect(workspaces.find((w) => w.id === linkedWorkspace)?.name).toBe("Print and design studio");
  expect(writes).toEqual([
    { host, op: "workspaces.update", workspace: linkedWorkspace },
    { host, op: "settings.set", workspace: linkedWorkspace },
  ]);

  await remote.click();
  await settings.click();
  await section("Browser profiles");
  await expect(browserLanguage).toHaveText("Same as computer");
  await page.reload();
  await expect(page.getByRole("alert")).toHaveText("Choose a computer, then reopen Settings.");
  await expect(browserLanguage).toHaveCount(0);
  await expect(local).toHaveAttribute("aria-pressed", "true");
  await remote.click();
  await settings.click();
  await section("Browser profiles");
  await expect(browserLanguage).toHaveText("Same as computer");
});
