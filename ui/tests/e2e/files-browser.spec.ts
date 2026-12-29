/**
 * The screens for what the engine could already do: earlier states of a folder, what changed in a
 * project folder, zips, linked folders, dropped files; and in the browser: profiles, history,
 * downloads and recordings. Real engine, real browser, invented shop. Nothing reaches a website.
 */
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

/** The engine itself answers a straight visit to /files, so go there from inside the app. */
async function go(page: Page, path: string) {
  await page.evaluate((to) => {
    history.pushState(null, "", to);
    dispatchEvent(new PopStateEvent("popstate"));
  }, path);
}
const shots = process.env.PICS;
async function look(page: Page, name: string) {
  const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
  expect(
    violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`),
    name,
  ).toEqual([]);
  if (shots) {
    mkdirSync(shots, { recursive: true });
    await page.screenshot({ path: join(shots, `${name}.png`) });
  }
}
const read = (
  app: { call: (op: string, i: object, ws?: string) => Promise<unknown> },
  ws: string,
  path: string,
) => app.call("files.read", { path }, ws).then((r) => (r as { text: string }).text);

test("a folder is kept, compared with now and put back", async ({ page, app }) => {
  const ws = await app.workspace("Mehta Tea Traders");
  await app.call("files.write", { path: "Quotes/tea.txt", text: "Assam 20" }, ws);
  await app.call("files.write", { path: "Quotes/old.txt", text: "Old price list" }, ws);
  await app.open(page, "/", ws);
  await go(page, "/files?path=Quotes&view=history");
  await expect(page.getByText("Nothing kept yet")).toBeVisible();
  await page.getByRole("button", { name: "Keep Quotes as it is now" }).click();
  await page.getByLabel("A name to find it by").fill("Before Diwali sale");
  await page.getByRole("button", { name: "Keep it" }).click();
  await expect(page.getByRole("button", { name: /Before Diwali sale/ })).toBeVisible();

  await app.call("files.write", { path: "Quotes/tea.txt", text: "Assam 35" }, ws);
  await app.call("files.remove", { path: "Quotes/old.txt" }, ws);
  await app.call("files.write", { path: "Quotes/new.txt", text: "New list" }, ws);
  await page.getByRole("button", { name: /Before Diwali sale/ }).click();
  await expect(page.getByText("3 files differ from now")).toBeVisible();
  await expect(page.getByText("Quotes/old.txt")).toBeVisible();
  await expect(page.getByText(/Removed since: Comes back/)).toBeVisible();
  await expect(page.getByText(/Added since: Goes to the trash/)).toBeVisible();
  await look(page, "files-earlier-state-1440");

  // Looking changed nothing.
  expect(await read(app, ws, "Quotes/tea.txt")).toBe("Assam 35");
  await page.getByRole("button", { name: "Put the folder back" }).click();
  await page.getByRole("button", { name: "Put it back" }).click();
  await expect.poll(() => read(app, ws, "Quotes/tea.txt")).toBe("Assam 20");
  expect(await read(app, ws, "Quotes/old.txt")).toBe("Old price list");
  await expect(page.getByText("Nothing differs from now.")).toBeVisible();
});

test("two versions of a file are compared in lines", async ({ page, app }) => {
  const ws = await app.workspace("Mehta Tea Traders 2");
  const f = (await app.call(
    "files.write",
    { path: "Notes/hours.txt", text: "Open Monday\nClosed Sunday\n" },
    ws,
  )) as { id: string };
  await app.call("files.write", { path: "Notes/hours.txt", text: "Open Monday\nOpen Sunday\n" }, ws);
  await app.open(page, "/", ws);
  await go(page, `/files?path=Notes&file=${f.id}`);
  await page.getByRole("button", { name: "Versions" }).click();
  await page.getByRole("button", { name: "Compare with now" }).click();
  await expect(page.getByText("Added: Open Sunday")).toBeAttached();
  await expect(page.getByText("Removed: Closed Sunday")).toBeAttached();
  await look(page, "files-compare-versions-1440");
});

test("what changed in a project folder is read and saved in a sentence, never sent", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Mehta Tea Traders 3");
  await app.call("files.write", { path: "Site/index.html", text: "<h1>Shop</h1>\n" }, ws);
  const dir = join(app.home, "files", ws, "Site");
  const git = (...a: string[]) =>
    execFileSync("git", ["-c", "user.name=Meera", "-c", "user.email=meera@example.in", ...a], { cwd: dir });
  git("init", "-q");
  git("add", "-A");
  git("commit", "-q", "-m", "First page");
  writeFileSync(join(dir, "index.html"), "<h1>Shop</h1>\n<p>Open Monday</p>\n");
  await app.open(page, "/", ws);
  await go(page, "/files?path=Site&view=changes");
  await expect(page.getByRole("button", { name: /index.html/ })).toBeVisible();
  await page.getByRole("button", { name: /index.html/ }).click();
  await expect(page.getByText("Added: <p>Open Monday</p>")).toBeAttached();
  await look(page, "files-changes-1440");
  const save = page.getByRole("button", { name: "Save these changes" });
  await expect(save).toBeDisabled();
  await page.getByLabel("What changed, in a sentence").fill("Added opening hours");
  await save.click();
  await expect(page.getByText("Nothing has changed since the last save")).toBeVisible();
  await page.getByRole("button", { name: /Added opening hours/ }).click();
  await expect(page.getByText("Added: <p>Open Monday</p>")).toBeAttached();
  const log = execFileSync("git", ["log", "--format=%s"], { cwd: dir }).toString();
  expect(log).toBe("Added opening hours\nFirst page\n");
  // A folder that is not a project has no Changes.
  await app.open(page, "/", ws);
  await go(page, "/files?path=Quotes");
  await expect(page.getByRole("radio", { name: "Changes" })).toHaveCount(0);
});

test("a folder is saved as a zip and a zip is unpacked, and a folder from elsewhere is linked and unlinked", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Mehta Tea Traders 4");
  await app.call("files.write", { path: "Shop/menu.txt", text: "tea" }, ws);
  await app.open(page, "/", ws);
  await go(page, "/files?path=Shop");
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "More for this folder" }).click();
  await page.getByRole("menuitem", { name: "Save as a zip" }).click();
  const got = await download;
  expect(got.suggestedFilename()).toMatch(/^Shop .*\.zip$/);
  const path = join(mkdtempSync(join(tmpdir(), "zip-")), "shop.zip");
  await got.saveAs(path);
  expect(readFileSync(path).subarray(0, 2).toString()).toBe("PK");
  await expect(page.getByRole("menuitem", { name: "Save as a zip" })).toBeHidden();

  await page.getByRole("button", { name: "More for this folder" }).click();
  await page.getByRole("menuitem", { name: "Unpack a zip here" }).click();
  await page.locator("input[type=file]").last().setInputFiles(path);
  await page.getByLabel("Unpack into this folder").fill("Copy of shop");
  await page.getByRole("button", { name: "Unpack", exact: true }).click();
  await expect
    .poll(async () =>
      ((await app.call("files.search", { query: "menu" }, ws)) as { file: { path: string } }[])
        .map((h) => h.file.path)
        .sort(),
    )
    .toEqual(["Copy of shop/menu.txt", "Shop/menu.txt"]);

  const elsewhere = mkdtempSync(join(tmpdir(), "price-lists-"));
  writeFileSync(join(elsewhere, "rates.txt"), "Tea 20");
  await page.getByRole("button", { name: "More for this folder" }).click();
  await page.getByRole("menuitem", { name: "Linked folders" }).click();
  await expect(page.getByText("No folders are linked.")).toBeVisible();
  await page.getByLabel("Folder on this computer").fill(elsewhere);
  await page.getByLabel("Name to show it under").fill("Rates");
  await page.getByRole("button", { name: "Link this folder" }).click();
  await expect(page.getByText(elsewhere)).toBeVisible();
  await look(page, "files-linked-1440");
  expect(await read(app, ws, "Linked/Rates/rates.txt")).toBe("Tea 20");
  await page.getByRole("button", { name: "Unlink" }).click();
  await page.getByRole("button", { name: "Unlink" }).last().click();
  await expect(page.getByText("No folders are linked.")).toBeVisible();
  expect(existsSync(join(elsewhere, "rates.txt"))).toBe(true);
});

test("a file dropped on the desktop window is copied in and a folder is offered as a link", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Mehta Tea Traders 5");
  await app.call("files.mkdir", { path: "Inbox" }, ws);
  const dir = mkdtempSync(join(tmpdir(), "dropped-"));
  writeFileSync(join(dir, "invoice.txt"), "Invoice 114");
  mkdirSync(join(dir, "Rates"));
  await page.addInitScript(() => {
    const handlers: ((e: { payload: unknown }) => void)[] = [];
    (window as unknown as Record<string, unknown>).__TAURI__ = {
      event: {
        listen: async (n: string, f: (e: { payload: unknown }) => void) => (
          n === "files-dropped" && handlers.push(f),
          () => {}
        ),
      },
    };
    (window as unknown as Record<string, unknown>).__drop = (p: string[]) =>
      handlers.forEach((h) => h({ payload: p }));
  });
  await app.open(page, "/", ws);
  await go(page, "/files?path=Inbox");
  await expect(page.getByRole("heading", { name: "Files", level: 1 })).toBeVisible();
  await expect(page.getByRole("main").locator("[data-drop-zone]")).toBeVisible();
  await page.evaluate(
    (p) => (window as unknown as { __drop: (p: string[]) => void }).__drop(p),
    [join(dir, "invoice.txt"), join(dir, "Rates")],
  );
  // The drop callback returns before the copy completes. An early read throws.
  await expect(async () => {
    expect(await read(app, ws, "Inbox/invoice.txt")).toBe("Invoice 114");
  }).toPass({ timeout: 7000 });
  await expect(page.getByRole("dialog", { name: "Link this folder?" })).toBeVisible();
  await page.getByRole("button", { name: "Link", exact: true }).click();
  await expect.poll(async () => ((await app.call("files.linked", {}, ws)) as unknown[]).length).toBe(1);
  expect(existsSync(join(dir, "invoice.txt"))).toBe(true);
});

// ---- the browser ----

function seedBrowser(home: string, ws: string, fileId: string) {
  const db = new DatabaseSync(`${home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  db.prepare(
    "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at) VALUES('tab_shop',?,'bprof_x','https://shop.example/cart','Your cart','closed',1,2)",
  ).run(ws);
  db.prepare(
    "INSERT INTO browser_history(tab_id,workspace_id,url,title,at) VALUES('tab_shop',?,'https://shop.example/cart','Your cart',1700000000000)",
  ).run(ws);
  db.prepare(
    "INSERT INTO browser_downloads(id,tab_id,workspace_id,url,name,file_id,path,state,created_at,updated_at) VALUES('dl_1','tab_shop',?,'https://shop.example/i.pdf','invoice-114.txt',?,'Downloads/invoice-114.txt','saved',1700000000000,1700000000000)",
  ).run(ws, fileId);
  const step = (op: string, input: object, at: number) =>
    db
      .prepare(
        "INSERT INTO browser_steps(tab_id,workspace_id,action,url,actor,at) VALUES('tab_shop',?,?,'https://shop.example/cart','agent:agt_1',?)",
      )
      .run(ws, JSON.stringify({ op, input }), at);
  step("browser.open", { url: "https://shop.example/cart" }, 1700000001000);
  step("browser.type", { target: { role: "textbox", name: "Coupon" }, text: "DIWALI" }, 1700000002000);
  step("browser.click", { target: { role: "button", name: "Apply" } }, 1700000003000);
  db.close();
}

test("browser history, downloads and recordings, and a recording becomes a draft workflow", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Mehta Tea Traders 6");
  const f = (await app.call(
    "files.write",
    { path: "Downloads/invoice-114.txt", text: "Invoice 114" },
    ws,
  )) as { id: string };
  seedBrowser(app.home, ws, f.id);

  await app.open(page, "/browser?view=history", ws);
  await expect(page.getByText("Your cart")).toBeVisible();
  await look(page, "browser-history-1440");

  await page.getByRole("radio", { name: "Downloads" }).click();
  await expect(page.getByText("Saved in Files, in Downloads")).toBeVisible();
  await page.getByRole("button", { name: "Open in Files" }).click();
  await expect(page).toHaveURL(/\/files\?path=Downloads&file=/);
  await page.goBack();

  await page.getByRole("radio", { name: "Recordings" }).click();
  await page.getByRole("button", { name: /Your cart/ }).click();
  await expect(page.getByText("Opened shop.example")).toBeVisible();
  const coupon = page.getByRole("listitem").filter({ hasText: "Filled Coupon" });
  const reveal = coupon.getByText("Review saved inputs", { exact: true });
  const value = page.getByText("DIWALI", { exact: true });
  await expect(value).toHaveCount(0);
  await reveal.click();
  await expect(value).toBeVisible();
  await reveal.click();
  await expect(value).toHaveCount(0);
  await expect(page.getByText("Clicked Apply")).toBeVisible();
  await look(page, "browser-recordings-1440");

  await page.getByRole("button", { name: "Make a workflow" }).click();
  await expect(
    page.getByText(/Saved as a draft: .*Nothing runs until you check it and publish it/),
  ).toBeVisible();
  const list = (await app.call("workflows.list", {}, ws)) as { workflows: { id: string; state: string }[] };
  expect(list.workflows).toHaveLength(1);
  expect(list.workflows[0]!.state).not.toBe("live");
  await page.getByRole("button", { name: "Open the draft" }).click();
  await expect(page).toHaveURL(new RegExp(`/workflows/${list.workflows[0]!.id}`));
  await page.goBack();

  await page.getByRole("button", { name: "Remove this recording" }).click();
  await page.getByRole("button", { name: "Remove it" }).click();
  await expect(page.getByText("Nothing recorded yet")).toBeVisible();
  expect(await app.call("browser.steps", { tab: "tab_shop" }, ws)).toEqual([]);
});

test("a browser profile is made, renamed, given to one agent and forgotten", async ({ page, app }) => {
  const ws = await app.workspace("Mehta Tea Traders 7");
  const meera = (await app.call("agents.create", { name: "Meera" }, ws)) as { id: string };
  await app.call("agents.create", { name: "Rohan" }, ws);
  await app.open(page, "/browser?view=profiles", ws);
  await page.getByRole("button", { name: "New profile" }).click();
  await page.getByLabel("Name", { exact: true }).fill("Bank");
  await page.getByRole("button", { name: "Make profile" }).click();
  await page.getByRole("button", { name: /^Bank/ }).click();
  await page.getByLabel("Name", { exact: true }).fill("Accounts bank");
  await page.getByRole("button", { name: "Rename" }).click();
  await page.getByRole("checkbox", { name: "Meera" }).click();
  await expect
    .poll(
      async () =>
        ((await app.call("browser.profiles", {}, ws)) as { name: string; agents: string[] }[]).find(
          (p) => p.name === "Accounts bank",
        )?.agents,
    )
    .toEqual([meera.id]);
  await look(page, "browser-profile-1440");
  await page.getByRole("button", { name: "Forget this profile" }).click();
  await page.getByRole("button", { name: "Forget it" }).click();
  await expect.poll(async () => ((await app.call("browser.profiles", {}, ws)) as unknown[]).length).toBe(0);
});

test("a company network is opt-in and fixed to a new browser profile", async ({ page, app }, info) => {
  const ws = await app.workspace("Workspace network");
  await app.open(page, "/browser?view=profiles", ws);
  await page.getByRole("button", { name: "New profile" }).click();
  await page.getByLabel("Name", { exact: true }).fill("Research team");
  await page.getByRole("switch", { name: /Use a company network/ }).click();
  const make = page.getByRole("button", { name: "Make profile" });
  await expect(make).toBeDisabled();
  const address = page.getByLabel("Proxy address");
  await address.fill("https://proxy.example/path");
  await make.click();
  await expect(page.getByText(/Enter one HTTPS proxy address/)).toBeVisible();
  await address.fill("https://proxy.example:8443");
  await page.screenshot({ path: info.outputPath("company-network.png") });
  await make.click();
  const profile = page.getByRole("button", { name: /^Research team/ });
  await expect(page.getByText("Company network", { exact: true })).toBeVisible();
  await profile.click();
  await expect(page.getByText("https://proxy.example:8443", { exact: true })).toBeVisible();
  await expect(address).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.reload();
  await expect(page.getByText("Company network", { exact: true })).toBeVisible();
});
