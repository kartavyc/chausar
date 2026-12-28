import type { Device, Pairing } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";

test("two paired members of one desktop server keep separate workspaces and drafts through revocation", async ({
  app,
  fresh,
  page,
}) => {
  const desk = await app.workspace("Local desk");
  const shared = await fresh.workspace("Shared studio");
  const a = await fresh.workspace("Ari desk");
  const b = await fresh.workspace("Dev desk");
  const invite = (name: string, workspace: string) =>
    fresh.call("devices.pair_start", {
      name,
      role: "member",
      origin: fresh.url,
      workspaces: [shared, workspace],
    }) as Promise<Pairing>;
  const ari = await invite("Ari", a);
  const dev = await invite("Dev", b);
  await desktopComputers(page, app, desk, []);
  const desktop = "http://tauri.localhost";
  const host = new URL(fresh.url).host;
  const workspace = page.getByRole("button", { name: /^Workspace: / });
  const menu = (name: string) => page.getByRole("menuitem", { name, exact: true });
  const choice = (name: string) => page.getByRole("menuitemcheckbox", { name, exact: true });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const openInvite = async (pair: Pairing) => {
    await workspace.click();
    await menu("Join by invitation").click();
    await page.getByLabel("One-time invitation link").fill(pair.url!);
  };
  const selectWorkspace = async (name: string, missing: string) => {
    await workspace.click();
    await expect(choice(missing)).toHaveCount(0);
    await choice(name).click();
    await expect(button("Workspace: " + name)).toBeVisible();
  };
  const switchTo = async (n: number) => {
    await workspace.click();
    await menu("Server").press("ArrowRight");
    await choice("Login " + n + " · " + host).click();
    await expect(page.getByText("Login " + n + " · " + host, { exact: true })).toBeVisible();
  };
  await page.goto(desktop + "/");
  await openInvite(ari);
  await button("Review invitation").click();
  await expect(page.getByText("Ari desk", { exact: true })).toBeVisible();
  await button("Join server").click();
  await expect(page.getByRole("button", { name: /^Workspace: (Ari desk|Shared studio)$/ })).toBeVisible();
  await selectWorkspace("Shared studio", "Dev desk");
  await page.getByRole("link", { name: "Chat", exact: true }).click();
  const draft = page.locator("#main textarea[data-message]").last();
  await draft.fill("Only Ari can resume this draft");
  const calls: string[] = [];
  page.on("request", (request) => {
    if (request.url().startsWith(fresh.url + "/api/pair")) calls.push(new URL(request.url()).pathname);
  });
  await openInvite(dev);
  await expect(page.getByRole("alert")).toContainText("already have a login");
  await button("Add a separate login").click();
  expect(calls).toEqual([]);
  await button("Review invitation").click();
  await expect(page.getByText("Dev desk", { exact: true })).toBeVisible();
  await button("Join with a separate login").click();
  await expect(page.getByText("Login 2 · " + host, { exact: true })).toBeVisible();
  expect(calls).toEqual(["/api/pair/preview", "/api/pair"]);
  await selectWorkspace("Shared studio", "Ari desk");
  await page.goto(desktop + "/chat/new");
  await expect(draft).toHaveValue("");
  await draft.fill("Only Dev can resume this draft");
  await selectWorkspace("Dev desk", "Ari desk");
  await switchTo(1);
  await expect(button("Workspace: Shared studio")).toBeVisible();
  await page.goto(desktop + "/chat/new");
  await expect(draft).toHaveValue("Only Ari can resume this draft");
  await switchTo(2);
  await expect(button("Workspace: Dev desk")).toBeVisible();
  await selectWorkspace("Shared studio", "Ari desk");
  await page.goto(desktop + "/chat/new");
  await expect(draft).toHaveValue("Only Dev can resume this draft");

  const device = ((await fresh.call("devices.list", {})) as Device[]).find((d) => d.name === "Dev");
  await fresh.call("devices.revoke", { id: device!.id });
  await expect(page.getByRole("heading", { name: /Login 2 .*does not know this device/ })).toBeVisible();
  await button("Forget login").click();
  await expect(button("Login 2 · " + host)).toHaveCount(0);
  await button("Login 1 · " + host).click();
  await expect(button("Workspace: Shared studio")).toBeVisible();
  await page.goto(desktop + "/chat/new");
  await expect(draft).toHaveValue("Only Ari can resume this draft");
  expect(
    await page.evaluate(
      (codes) => {
        const logins = JSON.parse(localStorage.getItem("chausar.servers")!).servers;
        return (
          logins.length === 2 &&
          logins.some((s: { token: string }) => s.token === window.__CHAUSAR__?.token) &&
          codes.every((code) => !JSON.stringify(localStorage).includes(code))
        );
      },
      [ari.code, dev.code],
    ),
  ).toBe(true);
});
