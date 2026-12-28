import { readFileSync } from "node:fs";
import type { Agent, MarketDetail, MarketInstalled, RoutineRow, Skill } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("install a template with a paused draft, reopen the same edited agent and keep one schedule", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Weekly desk");
  const ref = { kind: "agent", id: "weekly-reporter", source: "chausar" };
  const detail = (await app.call("market.get", ref, ws)) as MarketDetail;
  const path = "/market?panel=package:agent%2Fweekly-reporter%40chausar";
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Install", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Install Weekly reporter?" });
  await dialog.getByRole("checkbox", { name: "Include a paused routine" }).check();
  await expect(dialog.getByText(/Fridays at 5 pm/)).toBeVisible();
  await dialog.getByRole("button", { name: "Install", exact: true }).click();
  const done = page.getByRole("dialog", { name: "Weekly reporter is installed" });
  await expect(done.getByText(/Routine saved paused/)).toBeVisible();
  const routines = async () => (await app.call("routines.list", {}, ws)) as RoutineRow[];
  const [routine] = await routines();
  expect(routine).toMatchObject({
    state: "paused",
    schedule: { cron: "0 17 * * 5" },
    do: { prompt: "Summarise this week’s sales and unpaid invoices." },
  });
  const id = routine && "agent_id" in routine.do && routine.do.agent_id;
  expect(id).toBeTruthy();
  await app.call("agents.update", { id, instructions: "Review only weekly figures." }, ws);
  const replay = (await app.call(
    "market.install",
    { ...ref, content: detail.content },
    ws,
  )) as MarketInstalled;
  expect(replay.items).toMatchObject([{ kind: "agent", id }]);
  const agent = (await app.call("agents.get", { id }, ws)) as Agent;
  expect(agent.instructions).toBe("Review only weekly figures.");
  const skills = (await app.call("skills.list", {}, ws)) as Skill[];
  expect(skills.filter((s) => s.name === "weekly-summary").map((s) => s.id)).toEqual(agent.skills);
  expect(agent.skills).toHaveLength(1);
  await page.reload();
  await expect(page.getByRole("dialog", { name: "Weekly reporter is installed" })).toBeVisible();
  await expect(done.getByRole("button", { name: "Set a schedule" })).toHaveCount(0);
  await expect(done.getByRole("button", { name: routine!.title, exact: true })).toBeVisible();
  expect(await routines()).toMatchObject([{ id: routine!.id, state: "paused" }]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

for (const language of ["en", "hi"] as const) {
  test(`template apps can be reviewed and skipped without connecting (${language})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace(`Template apps ${language}`);
    await page.addInitScript((lang) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: lang }));
    }, language);
    const starts: unknown[] = [];
    const source = (name: string) =>
      readFileSync(new URL("../../../catalog/agents/front-desk/" + name, import.meta.url), "utf8");
    const files = {
      "package.yaml": source("package.yaml")
        .replace("id: front-desk", "id: sample-desk")
        .replace("  id: chausar\n  name: Chausar", "  id: tidy-tools\n  name: Tidy Tools")
        .replace("connectors: [mail]", "connectors: [gmail, sheets, sendblue]"),
      "agent.yaml": source("agent.yaml"),
      "instructions.md": source("instructions.md"),
    };
    const ref = { kind: "agent", id: "sample-desk", source: "imported" };
    expect(
      await app.call(
        "market.import",
        { text: JSON.stringify({ format: "chausar.package-file/1", files }) },
        ws,
      ),
    ).toMatchObject(ref);
    // Sendblue records a line locally. No provider request is needed to set it up.
    const { connection_id } = (await app.call("connections.start", { connector: "sendblue" }, ws)) as {
      connection_id: string;
    };
    await app.call(
      "connections.finish",
      {
        connection_id,
        values: {
          line: "+15550009999",
          api_key_id: "fixture-id",
          api_secret: "fixture-secret",
          signing_secret: "fixture-receive-only",
        },
      },
      ws,
    );
    const outside: string[] = [];
    const origin = new URL(app.url).origin;
    await page.route("**/*", (route) => {
      if (new URL(route.request().url()).origin === origin) return route.continue();
      outside.push(route.request().url());
      return route.abort();
    });
    await page.routeWebSocket(/.*/, (socket) => {
      const engine = socket.connectToServer();
      socket.onMessage((raw) => {
        const message = JSON.parse(String(raw));
        if (/^connections\.(start|finish)$/.test(message.op)) {
          starts.push(message);
          return socket.send(
            JSON.stringify({ id: message.id, error: { code: "unavailable", message: "Fixture blocked" } }),
          );
        }
        engine.send(raw);
      });
    });
    await app.open(page, "/market?panel=package:agent%2Fsample-desk%40imported", ws);
    await page.getByRole("button", { name: language === "en" ? "Install" : "इंस्टॉल करें", exact: true }).click();
    await page
      .getByRole("dialog")
      .getByRole("button", { name: language === "en" ? "Install" : "इंस्टॉल करें", exact: true })
      .click();
    const dialog = page.getByRole("dialog");
    const apps = dialog.getByRole("region", { name: language === "en" ? "Apps to set up" : "जोड़ने के लिए ऐप" });
    await expect(apps.getByRole("button")).toHaveCount(2);
    await expect(apps).toContainText(language === "en" ? "Connected" : "जुड़ गया");
    const installed = (await app.call("market.get", ref, ws)) as MarketDetail;
    const details = (await app.call(
      "market.installation",
      { installation: installed.installed!.installation },
      ws,
    )) as MarketInstalled;
    expect(details.steps.filter((step) => step.action === "connect")).toMatchObject([
      { target: "gmail", done: false },
      { target: "sheets", done: false },
      { target: "sendblue", done: true },
    ]);
    const agentId = details.items.find((item) => item.kind === "agent")?.id;
    expect(agentId).toBeTruthy();
    await apps.getByRole("button").first().click();
    const review = page.getByRole("dialog").last();
    await expect(
      review.getByRole("button", { name: language === "en" ? "Back to agent" : "एजेंट पर वापस जाएँ" }),
    ).toBeVisible();
    await review
      .getByRole("button", { name: language === "en" ? "Set up a direct account" : "खाता सीधे जोड़ें" })
      .click();
    const signIn = page.getByRole("dialog", { name: language === "en" ? /^Connect / : / जोड़ें$/ });
    await expect(signIn).toBeVisible();
    await signIn.getByRole("button", { name: language === "en" ? "Close" : "बंद करें", exact: true }).click();
    await review
      .getByRole("button", { name: language === "en" ? "Back to agent" : "एजेंट पर वापस जाएँ" })
      .click();
    await expect(apps.getByRole("button")).toHaveCount(2);
    await dialog.getByRole("button", { name: language === "en" ? "Done" : "हो गया", exact: true }).click();
    await page.reload();
    await expect(
      page
        .getByRole("region", { name: language === "en" ? "Apps to set up" : "जोड़ने के लिए ऐप" })
        .getByRole("button"),
    ).toHaveCount(2);
    const reopened = (await app.call("market.get", ref, ws)) as MarketDetail;
    expect(reopened.installed?.installation).toBe(installed.installed?.installation);
    const again = (await app.call(
      "market.installation",
      { installation: reopened.installed!.installation },
      ws,
    )) as MarketInstalled;
    expect(again.items.find((item) => item.kind === "agent")?.id).toBe(agentId);
    expect(starts).toEqual([]);
    expect(outside).toEqual([]);
  });
}
