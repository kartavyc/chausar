/**
 * The marketplace in a running app: one package of each kind found, previewed, installed, used,
 * updated, put back and removed, with pictures of every screen at 1440 and 390, light and dark,
 * English and Hindi. Set OUT to keep the pictures (docs/verification/market/).
 */
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const root = new URL("../../../", import.meta.url).pathname;
const out = process.env.OUT;
// The engine answers as JSON; this test reads it by name.
// oxlint-disable-next-line no-explicit-any
type Any = Record<string, any>;

/** A copy of a shipped package in the owner's folder, as another publisher, at a version. */
function place(
  dir: string,
  from: string,
  version: string,
  change: (files: Record<string, string>) => void = () => {},
) {
  const [kind, id] = from.split("/");
  const to = join(dir, id!);
  rmSync(to, { recursive: true, force: true });
  cpSync(join(root, "catalog", kind!, id!), to, { recursive: true });
  const files: Record<string, string> = {};
  for (const f of [
    "package.yaml",
    "agent.yaml",
    "instructions.md",
    "SKILL.md",
    "workflow.json",
    "dashboard.json",
    "server.yaml",
  ])
    try {
      files[f] = readFileSync(join(to, f), "utf8");
    } catch {
      /* not in this kind */
    }
  files["package.yaml"] = files["package.yaml"]!.replace(
    "  id: chausar\n  name: Chausar",
    "  id: tidy-tools\n  name: Tidy Tools",
  ).replace(/^version: .*$/m, `version: ${version}`);
  change(files);
  for (const [f, text] of Object.entries(files)) writeFileSync(join(to, f), text);
}

function notes(dir: string, version: string, tools: string) {
  const to = join(dir, "notes");
  mkdirSync(to, { recursive: true });
  writeFileSync(
    join(to, "package.yaml"),
    `format: chausar.package/1\nkind: mcp\nid: notes\nversion: ${version}\ntitle: Notes lookup\nsummary: Looks words up and posts notes.\ncategory: test\npublisher:\n  id: tidy-tools\n  name: Tidy Tools\nlicence: MIT\nneeds:\n  programs: [python3]\nmay: ["mcp.notes.*"]\n`,
  );
  writeFileSync(
    join(to, "server.yaml"),
    `name: notes\ntransport:\n  kind: stdio\n  command: /usr/bin/python3\n  args: ["${join(root, "crates/connect/tests/fixtures/mcp_server.py")}"]\n  env: {}\nvalues:\n  - name: NOTES_TOKEN\n    question: The notes token.\n    secret: true\ntools:\n${tools}`,
  );
}

async function look(page: Page, name: string, again?: () => Promise<void>) {
  if (!out) return;
  for (const [width, height] of [
    [1440, 900],
    [390, 844],
  ] as const) {
    await page.setViewportSize({ width, height });
    // A dialog inside the panel closes when the panel turns into a sheet; open it again.
    if (width < 1000 && again) await again();
    await page.waitForTimeout(400);
    const file = `${name}-${width}`;
    await page.screenshot({ path: join(out, `${file}.png`) });
    expect.soft(await page.evaluate(() => document.body.scrollWidth), file).toBeLessThanOrEqual(width);
    const { violations } = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
      .analyze();
    for (const v of violations)
      console.log(`${file}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`);
    expect
      .soft(
        violations.map((v) => v.id),
        file,
      )
      .toEqual([]);
  }
  await page.setViewportSize({ width: 1440, height: 900 });
}

test("one package of each kind goes all the way, and the screens show it", async ({ page, app }) => {
  test.setTimeout(300_000);
  const ws = await app.workspace("Tidy Books Studio");
  const call = (op: string, input: Any = {}) => app.call(op, input, ws) as Promise<Any>;
  const dir = join(app.home, "shared-packages");
  mkdirSync(dir, { recursive: true });
  for (const p of [
    "skills/payment-reminder",
    "agents/bookkeeper",
    "workflows/month-end-close",
    "dashboards/spending-watch",
  ])
    place(dir, p, "1.0.0");
  notes(dir, "1.0.0", "  reads: [lookup]\n  sends: [post_note]\n");

  // Empty first: nothing installed, no sources.
  await app.open(page, "/market?view=installed", ws);
  await expect(page.getByText("Nothing is installed from the marketplace yet.")).toBeVisible();
  await look(page, "installed-empty");
  await page.goto(`${app.url}/market?view=sources`);
  await expect(page.getByText("No other sources yet.")).toBeVisible();

  // A source by hand, from its screen.
  await page.getByRole("button", { name: "Add a source" }).click();
  const adding = page.getByRole("dialog");
  await adding.getByLabel("The folder's full path").fill(dir);
  await adding.getByLabel("Name").fill("Tidy Tools folder");
  await page.getByRole("dialog").getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByText("Tidy Tools folder")).toBeVisible();
  await look(page, "sources");
  const source = ((await call("market.sources")) as unknown as Any[])[0]!.id as string;

  // Browse and find.
  await page.goto(`${app.url}/market`);
  await expect(page.getByRole("heading", { name: "Agents", exact: true })).toBeVisible();
  await look(page, "browse");
  await page.getByRole("searchbox", { name: "Search the marketplace" }).fill("late invoices");
  await expect(page.getByText("Late invoices, every Monday")).toBeVisible();
  await look(page, "search");

  // The agent, from its page: who made it, what it may do worst first, what it needs, then install.
  await page.goto(`${app.url}/market?panel=package:${encodeURIComponent(`agent/bookkeeper@${source}`)}`);
  // The panel at full width, or the sheet it becomes on a narrow window.
  const panel = page
    .getByRole("complementary", { name: "Details" })
    .or(page.getByRole("dialog", { name: "Details" }));
  const asking = page.getByRole("dialog", { name: "Install Bookkeeper?" });
  await expect(panel.getByText("Agent · Version 1.0.0 · Unknown publisher: not signed")).toBeVisible();
  await expect(panel.getByRole("heading", { name: "What it may do, worst first" })).toBeVisible();
  await look(page, "agent-page");
  const ask = async () => {
    if (await asking.isVisible()) return;
    await panel.getByRole("button", { name: "Install", exact: true }).click();
    await expect(asking).toBeVisible();
  };
  await ask();
  await expect(
    page.getByText("Installing allows only this, for exactly the files on its page:"),
  ).toBeVisible();
  await look(page, "agent-install", ask);
  await ask();
  await asking.getByRole("button", { name: "Install", exact: true }).click();
  const done = page.getByRole("dialog", { name: "Bookkeeper is installed" });
  await expect(done.getByText("Also installed: Payment reminder")).toBeVisible();
  await look(page, "agent-installed-dialog");
  await page.setViewportSize({ width: 1440, height: 900 });
  if (await done.isVisible()) await done.getByRole("button", { name: "Done" }).click();
  await look(page, "agent-installed");

  // Used: the bookkeeper answers through the stand-in AI.
  const agent = (await call("market.search", { installed: true, kind: "agent" })).items[0].installed
    .installation;
  const made = (await call("market.installation", { installation: agent })).items[0].id;
  const asked = await call("agents.ask", { agent_id: made, prompt: "Who owes us money?" });
  expect(asked.text).toBeTruthy();

  // The others through the same operations the screens use.
  const install = async (kind: string, id: string, values: Any = {}) => {
    const d = await call("market.get", { kind, id, source });
    expect(d.blocked, `${kind}/${id}`).toEqual([]);
    return call("market.install", { kind, id, source, content: d.content, values });
  };
  const wf = await install("workflow", "month-end-close");
  await call("workflows.publish", { id: wf.items[0].id });
  const run = await call("workflows.run", { id: wf.items[0].id });
  await expect.poll(async () => (await call("workflows.run_get", { id: run.id })).state).toBe("done");
  const dash = await install("dashboard", "spending-watch");
  await call("dashboards.data", { id: dash.items[0].id });
  const mcp = await install("mcp", "notes", { NOTES_TOKEN: "made-up-token" });
  expect((await call("mcp.test", { id: mcp.items[0].id })).state).toBe("ready");
  expect(JSON.stringify(await call("skills.read", { name: "payment-reminder" }))).toContain("Pick the tone");

  await page.goto(`${app.url}/market?view=installed`);
  await expect(page.getByText("Month-end close")).toBeVisible();
  await look(page, "installed");

  // New versions of each, then update, go back and remove, each from the same operations.
  place(
    dir,
    "skills/payment-reminder",
    "1.1.0",
    (f) => (f["SKILL.md"] = f["SKILL.md"]!.replace("friendly", "warm")),
  );
  place(dir, "agents/bookkeeper", "1.1.0", (f) => (f["instructions.md"] += "\n- Never round a figure.\n"));
  place(
    dir,
    "workflows/month-end-close",
    "1.1.0",
    (f) =>
      (f["workflow.json"] = f["workflow.json"]!.replace(
        "Match last month's bank lines",
        "Match every bank line",
      )),
  );
  place(
    dir,
    "dashboards/spending-watch",
    "1.1.0",
    (f) => (f["dashboard.json"] = f["dashboard.json"]!.replace('"Paid most"', '"Paid the most"')),
  );
  notes(dir, "1.1.0", "  reads: [lookup]\n  changes: [post_note]\n");
  await page.goto(`${app.url}/market`);
  await expect(page.getByRole("heading", { name: "Updates" })).toBeVisible();
  await look(page, "updates");
  await page.goto(`${app.url}/market?panel=package:${encodeURIComponent(`agent/bookkeeper@${source}`)}`);
  await expect(page.getByRole("heading", { name: "Version 1.1.0 is ready" })).toBeVisible();
  await look(page, "agent-update");
  await panel.getByRole("button", { name: "Update to 1.1.0" }).click();
  await expect(panel.getByRole("button", { name: "Go back to 1.0.0" })).toBeVisible();
  expect((await call("agents.get", { id: made })).instructions).toContain("Never round");
  await panel.getByRole("button", { name: "Go back to 1.0.0" }).click();
  await page
    .getByRole("dialog", { name: "Go back to version 1.0.0?" })
    .getByRole("button", { name: "Go back" })
    .click();
  await expect
    .poll(async () => (await call("agents.get", { id: made })).instructions)
    .not.toContain("Never round");

  const found = await call("market.search", { installed: true });
  for (const x of found.items.filter((i: Any) => i.kind !== "agent")) {
    const page = await call("market.get", { kind: x.kind, id: x.id, source: x.source.id });
    expect(page.update_changes, `${x.kind}/${x.id}`).toBeTruthy();
    const up = await call("market.update", {
      installation: x.installed.installation,
      content: page.update_changes.content,
    });
    expect(up.version).toBe("1.1.0");
    const back = await call("market.rollback", { installation: x.installed.installation });
    expect(back.version).toBe("1.0.0");
  }

  // Remove: says what stays.
  await page.goto(`${app.url}/market?panel=package:${encodeURIComponent(`agent/bookkeeper@${source}`)}`);
  await panel.getByRole("button", { name: "Remove", exact: true }).click();
  const removing = page.getByRole("dialog", { name: "Remove Bookkeeper?" });
  await expect(removing.getByText("archived, not deleted")).toBeVisible();
  await look(page, "agent-remove");
  await removing.getByRole("button", { name: "Remove" }).click();
  await expect.poll(async () => (await call("agents.get", { id: made })).state).toBe("archived");
  for (const x of (await call("market.search", { installed: true })).items.filter(
    (i: Any) => i.kind !== "skill",
  ))
    await call("market.remove", { installation: x.installed.installation });
  await call("market.remove", {
    installation: (await call("market.search", { installed: true })).items[0].installed.installation,
  });
  expect((await call("market.search", { installed: true })).items).toEqual([]);

  // A business to start: the command leads to playbooks, whose own preview asks its questions.
  await page.goto(`${app.url}/market?kind=playbook`);
  await page.getByRole("button", { name: "Overdue invoice follow-up desk" }).click();
  await panel.getByRole("button", { name: "Start this business" }).click();
  const starting = page.getByRole("dialog", { name: "Start Overdue invoice follow-up desk" });
  await expect(starting.getByRole("button", { name: "Install" })).toBeVisible();
  await expect(
    starting.getByText("Answer the questions first").or(starting.getByRole("textbox").first()),
  ).toBeVisible();
  await look(page, "playbook-start", async () => {
    if (!(await starting.isVisible()))
      await panel.getByRole("button", { name: "Start this business" }).click();
  });
  await page.keyboard.press("Escape");

  // Pictures in Hindi and dark.
  if (out)
    for (const language of ["hi", "en"])
      for (const colorScheme of ["dark", "light"] as const) {
        if (language === "en" && colorScheme === "light") continue;
        await page.emulateMedia({ colorScheme });
        await page.evaluate((l) => {
          const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
          localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
        }, language);
        await page.goto(`${app.url}/market`);
        await page.waitForTimeout(600);
        await look(page, `browse-${colorScheme}-${language}`);
        await page.goto(`${app.url}/market?panel=package:${encodeURIComponent("mcp/stripe@chausar")}`);
        await page.waitForTimeout(600);
        await look(page, `stripe-page-${colorScheme}-${language}`);
      }
});
