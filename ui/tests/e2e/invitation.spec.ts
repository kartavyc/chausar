import { join } from "node:path";
import { readFileSync } from "node:fs";
import { expect, test } from "./fixtures";
import type { Pairing } from "../../src/contracts";

test("invitation page checks role and exact workspaces before joining, blocks reuse and preserves a different login", async ({
  fresh,
  page,
  browser,
}, info) => {
  const mine = await fresh.workspace("Ari personal");
  const other = await fresh.workspace("Dev personal");
  const shared = await fresh.workspace("Studio shared");
  const invite = (name: string, id: string) =>
    fresh.call("devices.pair_start", {
      origin: fresh.url,
      name,
      role: "member",
      workspaces: [shared, id],
    }) as Promise<Pairing>;
  const a = await invite("Ari", mine),
    b = await invite("Dev", other);
  expect(a.url).toBe(fresh.url + "/pair#code=" + a.code);
  await page.goto(a.url!);
  await expect(page).toHaveURL(fresh.url + "/pair");
  const join = page.getByRole("button", { name: "Join server" });
  await expect(join).toBeVisible();
  await expect(page.getByText("Ari personal")).toBeVisible();
  await expect(page.getByText("Studio shared")).toBeVisible();
  await expect(page.locator("body")).not.toContainText("Dev personal");
  expect(await fresh.call("devices.list", {})).toEqual([]);
  await page.screenshot({ path: info.outputPath("invite.png") });
  await join.click();
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  await page.goto(b.url!);
  await expect(page.getByText(/already has a login/)).toBeVisible();
  await expect(join).not.toBeVisible();
  await page.goto(fresh.url + "/settings/this-device");
  await expect(page.getByText("Ari · Member")).toBeVisible();
  const second = await browser.newPage();
  try {
    await second.goto(a.url!);
    await expect(second.getByRole("alert")).toContainText("already been used");
    await second.goto(b.url!);
    const confirm = second.getByRole("button", { name: "Join server" });
    await expect(confirm).toBeVisible();
    await fresh.call("devices.pair_cancel", { id: b.id });
    await confirm.click();
    await expect(second.getByRole("alert")).toContainText("Ask for a new one");
    await expect(second.locator("body")).not.toContainText("Dev personal");
    expect(await fresh.call("devices.list", {})).toHaveLength(1);
  } finally {
    await second.close();
  }
});

test("a fresh desktop joins another engine explicitly without changing its own login", async ({
  fresh,
  app,
  page,
}, info) => {
  const ws = await app.workspace("Joined studio");
  const p = (await app.call("devices.pair_start", {
    name: "Viewer",
    role: "viewer",
    workspaces: [ws],
  })) as Pairing;
  const root = new URL("../../../", import.meta.url).pathname;
  const ui = process.env.CHAUSAR_UI ?? join(root, "ui/dist");
  const conf = JSON.parse(readFileSync(join(root, "apps/desktop/src-tauri/tauri.conf.json"), "utf8"));
  const csp = conf.app.security.csp;
  await page.route("http://tauri.localhost/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    await route.fulfill({
      path: join(ui, /\.\w+$/.test(path) ? path : "index.html"),
      headers: { "content-security-policy": csp },
    });
  });
  await page.addInitScript((link) => Object.assign(window, { __CHAUSAR__: link }), {
    url: fresh.url,
    token: fresh.token,
    platform: "desktop",
  });
  await page.context().grantPermissions(["local-network-access"], { origin: "http://tauri.localhost" });
  const calls: string[] = [];
  page.on("request", (r) => {
    if (r.url().startsWith(app.url)) calls.push(r.url());
  });
  await page.goto("http://tauri.localhost/");
  const computers = page.getByRole("button", { name: "Join a team or switch computers" });
  await computers.click();
  await page.getByRole("button", { name: "Join by invitation" }).click();
  const field = page.getByLabel("One-time invitation link");
  const review = page.getByRole("button", { name: "Review invitation" });
  for (const malformed of [
    "http://example.invalid/pair#code=1234-5678",
    "https://name@example.invalid/pair#code=2345-6789",
    p.url + "&token=123",
  ]) {
    await field.fill(malformed);
    await expect(review).toBeDisabled();
  }
  await field.fill(p.url!);
  await expect(review).toBeEnabled();
  expect(calls).toEqual([]);
  await review.click();
  await expect(page.getByText("Joined studio")).toBeVisible();
  await expect(page.getByText("Viewer · You can read work.")).toBeVisible();
  expect(calls).toEqual([app.url + "/api/pair/preview"]);
  await page.screenshot({ path: info.outputPath("desktop.png") });
  await page.getByRole("button", { name: "Join server" }).click();
  const workspace = page.getByRole("button", { name: "Workspace: Joined studio" });
  await expect(workspace).toBeVisible();
  await workspace.click();
  await page.getByRole("menuitem", { name: "Join by invitation" }).click();
  await field.fill(p.url!);
  await expect(page.getByRole("alert")).toContainText("already have a login");
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(calls.filter((c) => c.endsWith("/api/pair"))).toHaveLength(1);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Connect AI" })).toBeVisible();
  await computers.click();
  await page.getByRole("button", { name: "Open " + new URL(app.url).host }).click();
  await expect(workspace).toBeVisible();
  expect(await page.evaluate((code) => JSON.stringify(localStorage).includes(code), p.code)).toBe(false);
  await workspace.click();
  await page.getByRole("menuitem", { name: "Server access and sign out" }).click();
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Sign out of this device?" })
    .getByRole("button", { name: "Sign out" })
    .click();
  // A disconnected login must not silently pick a different identity.
  await expect(page.getByRole("heading", { name: "Connect this device" })).toBeVisible();
  await page.getByRole("button", { name: "This computer", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Connect AI" })).toBeVisible();
  await computers.click();
  await expect(page.getByRole("button", { name: "Open " + new URL(app.url).host })).toHaveCount(0);
});

test("a disconnected desktop asks for an invitation link and forgets cancelled input", async ({
  page,
  fresh,
}) => {
  await page.addInitScript((url) => {
    Object.assign(window, {
      __CHAUSAR__: { url, token: "fictional-revoked-token", name: "Test host", platform: "desktop" },
    });
  }, fresh.url);
  await page.goto(fresh.url);
  await expect(page.getByText(/To reconnect to Test host/)).toBeVisible();
  await expect(page.getByLabel("Code or link")).toHaveCount(0);
  const join = page.getByRole("button", { name: "Join by invitation" });
  await join.click();
  const field = page.getByLabel("One-time invitation link");
  await field.fill("ABCD-1234");
  await expect(page.getByRole("button", { name: "Review invitation" })).toBeDisabled();
  await field.fill("https://team.example.invalid/pair#code=ABCD-1234");
  await expect(page.getByRole("button", { name: "Review invitation" })).toBeEnabled();
  await page.getByRole("button", { name: "Cancel" }).click();
  await join.click();
  await expect(field).toHaveValue("");
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain("ABCD-1234");
});

test("the host's own web page still accepts a short code for review", async ({ page, fresh }) => {
  const ws = await fresh.workspace("Sample invitation");
  const p = (await fresh.call("devices.pair_start", {
    name: "Visitor",
    role: "viewer",
    workspaces: [ws],
  })) as Pairing;
  await page.goto(fresh.url);
  const code = page.getByLabel("Code or link");
  await code.fill("invalid");
  const connect = page.getByRole("button", { name: "Connect", exact: true });
  await connect.click();
  const problem = page.getByText(/That is not a code or a link/);
  await expect(problem).toBeVisible();
  await code.fill(p.code);
  await expect(problem).toHaveCount(0);
  await connect.click();
  await expect(page.getByRole("button", { name: "Join server" })).toBeVisible();
  await expect(page.getByText("Sample invitation")).toBeVisible();
  expect(await fresh.call("devices.list", {})).toEqual([]);
});

test("a desktop invitation opens once and stays private until reviewed", async ({ page, app, fresh }) => {
  const ws = await app.workspace("Invited studio");
  const invite = (await app.call("devices.pair_start", {
    name: "Owner review",
    role: "viewer",
    workspaces: [ws],
  })) as Pairing;
  await page.addInitScript(
    ({ link, ticket }) => {
      let pending: string | null = ticket;
      Object.assign(window, {
        __CHAUSAR__: link,
        __TAURI__: {
          webview: { getCurrentWebview: () => ({ label: "main" }) },
          event: { listen: async () => () => {} },
          core: {
            invoke: async (name: string) => {
              if (name !== "take_invitation") throw Error("unsupported");
              const next = pending;
              pending = null;
              return next;
            },
          },
        },
      });
    },
    { link: { url: fresh.url, token: fresh.token, platform: "desktop" }, ticket: invite.url! },
  );
  const calls: string[] = [];
  page.on("request", (r) => {
    if (r.url().startsWith(app.url)) calls.push(r.url());
  });
  await page.goto(fresh.url);
  await expect(page.getByLabel("One-time invitation link")).toHaveValue(invite.url!);
  expect(calls).toEqual([]);
  expect(page.url()).not.toContain(invite.code);
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(
    await page.evaluate((code) => JSON.stringify([sessionStorage, localStorage]).includes(code), invite.code),
  ).toBe(false);
  expect(await app.call("devices.list", {})).toEqual([]);
});
