import { readFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Agent, Provider } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

for (const language of ["en", "hi"]) {
  test(
    "Usage keeps account limits separate from the selected work and the CSV in " + language,
    async ({ fresh: app, page }, info) => {
      const hi = language === "hi";
      const width = hi ? 390 : 1280;
      const zone = "America/New_York";
      const ws = await app.workspace("Paper studio");
      const other = await app.workspace("Private studio");
      await app.call("workspaces.update", { id: ws, timezone: zone }, ws);
      const agent = ((await app.call("agents.list", {}, ws)) as Agent[])[0]!;
      const add = (name: string, workspace: string) =>
        app.call(
          "providers.add",
          {
            name,
            base_url: app.ai.url,
            protocol: "responses",
            key: KEYS.good,
            manual_model: app.ai.models[0],
          },
          workspace,
        ) as Promise<Provider>;
      const art = await add("Design", ws);
      const sales = await add("Orders", ws);
      const hidden = await add("Private desk", other);
      const now = Date.now();
      const reset = now + 3600000;
      const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
      try {
        db.exec("PRAGMA busy_timeout=5000");
        const plan = db.prepare("UPDATE providers SET account=?, checked_at=?, limits=? WHERE id=?");
        plan.run(
          "Ira",
          now,
          JSON.stringify([
            { name: "5 hours", window_minutes: 300, used_percent: 21, resets_at: reset },
            {
              name: "Studio Plus, weekly",
              window_minutes: 10080,
              used_percent: 90,
              resets_at: now + 86400000,
            },
            { name: "Past", used_percent: 38, resets_at: now - 1 },
          ]),
          art.id,
        );
        plan.run("Meera", now, "[]", sales.id);
        plan.run(
          "Private owner",
          now,
          JSON.stringify([{ name: "Private plan", used_percent: 33 }]),
          hidden.id,
        );
        const record = db.prepare(
          "INSERT INTO usage_records(run_id,turn,workspace_id,agent_id,provider_id,model,tokens_in,tokens_cached,tokens_out,cost_micros,at) VALUES(?,1,?,?,?,?,?,?,?,?,?)",
        );
        record.run("proof", ws, agent.id, art.id, "Paper", 100, 17, 12, 1500000, now);
        record.run("sales", ws, agent.id, sales.id, "Paper", 3, 1, 4, 9000000, now);
        // The first and last instants of New York's short spring day, and the midnight just after.
        record.run("early", ws, agent.id, art.id, "Paper", 9, 3, 1, null, Date.parse("2026-03-08T05:00Z"));
        record.run(
          "late",
          ws,
          agent.id,
          art.id,
          "Paper",
          null,
          null,
          null,
          7,
          Date.parse("2026-03-09T03:59:59.999Z"),
        );
        record.run(
          "after",
          ws,
          agent.id,
          art.id,
          "Paper",
          1,
          0,
          1,
          51000000,
          Date.parse("2026-03-09T04:00Z"),
        );
      } finally {
        db.close();
      }
      const requests = app.ai.seen.length;
      await page.setViewportSize({ width, height: 920 });
      await page.addInitScript(
        (language) => localStorage.setItem("chausar.prefs", JSON.stringify({ language })),
        language,
      );
      await app.open(page, "/settings/usage", ws);
      const main = page.getByRole("main");
      const plans = main.getByRole("region", { name: hi ? "प्लान की सीमाएँ" : "Plan limits" });
      const first = plans.getByRole("listitem").filter({ hasText: "Design" });
      await expect(first.getByRole("meter")).toHaveCount(2);
      await expect(first).toContainText(hi ? "79% बाकी" : "79% left");
      await expect(first).toContainText(hi ? "Studio Plus, हफ़्ते भर" : "Studio Plus, weekly");
      await expect(first).not.toContainText("62%");
      const localReset = await page.evaluate(
        ({ hi, zone, reset }) =>
          new Intl.DateTimeFormat(hi ? "hi-IN-u-nu-latn" : "en-IN", {
            timeZone: zone,
            day: "numeric",
            month: "short",
            year: "numeric",
            hour: "numeric",
            minute: "2-digit",
            second: "2-digit",
            timeZoneName: "short",
          }).format(reset),
        { hi, zone, reset },
      );
      await expect(first).toContainText(localReset);
      await expect(plans.getByRole("listitem").filter({ hasText: "Meera" })).toContainText(
        hi ? "इस्तेमाल की जानकारी उपलब्ध नहीं है" : "Usage not reported",
      );
      await expect(main).not.toContainText("Private");
      await expect(main).toContainText(hi ? "सेवा का बिल" : "invoice");
      await expect(main).toContainText("10.50");
      await page.screenshot({ path: info.outputPath("plans.png"), animations: "disabled" });
      expect(await main.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
      await first.getByRole("button").click();
      await expect(main).toContainText("1.50");
      await expect(main).not.toContainText("Meera");
      await expect(first).toContainText(localReset);
      if (!hi) {
        const radio = (name: string) => main.getByRole("radio", { name, exact: true });
        await main.getByRole("button", { name: "Filter by Paper" }).click();
        await radio("Tokens").click();
        await expect(main.getByRole("table", { name: "Tokens by day" })).toContainText("112");
        await expect(main.getByRole("button", { name: "Filter by " + agent.name })).toBeVisible();
        await main.getByRole("button", { name: "Filter by " + agent.name }).click();
        await main.getByRole("combobox", { name: "Reporting period" }).click();
        await page.getByRole("option", { name: "Choose dates" }).click();
        await main.getByLabel("From date").fill("2026-03-08");
        await main.getByLabel("Through date").fill("2026-03-08");
        await expect(main).toContainText("$0.000007");
        await expect(main).toContainText("1 turn without a price");
        await expect(main).toContainText("1 turn without a token count");
        await expect(first).toContainText(localReset);
        await radio("Day").click();
        const download = page.waitForEvent("download");
        await main.getByRole("button", { name: "Download CSV" }).click();
        const csv = readFileSync(await (await download).path(), "utf8");
        expect(csv).toContain(
          `"2026-03-08","2026-03-08","America/New_York","day","2026-03-08","Design","Paper","${agent.name}"`,
        );
        expect(csv).toContain(",2,2,9,3,1,0.000007,1,1");
        expect(csv).not.toMatch(/Ira|Meera|Studio Plus|Private|79%/);
        for (const id of [agent.id, art.id, sales.id]) expect(csv).not.toContain(id);
        await main.getByLabel("From date").fill("2026-03-07");
        await main.getByLabel("Through date").fill("2026-03-07");
        await expect(main).toContainText("No recorded AI use in this period");
        await expect(first).toContainText(localReset);
        await expect(main.getByRole("button", { name: "Download CSV" })).toHaveCount(0);
        await app.call("providers.allow_work", { id: art.id, allowed: false }, ws);
        await expect(main.getByRole("alert")).toContainText("unavailable in this workspace");
        await expect(main).not.toContainText("Ira");
        await expect(main.getByRole("meter")).toHaveCount(0);
      }
      expect(app.ai.seen).toHaveLength(requests);
    },
  );
}

test("Usage picks up saved readings without a provider event and retires a passed reset", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("Bookshop");
  await app.call("providers.connect", { id: "openai", key: KEYS.good }, ws);
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=5000");
    const now = Date.now();
    const save = (used: number) =>
      db
        .prepare("UPDATE providers SET checked_at=?, limits=? WHERE id='openai'")
        .run(
          now,
          JSON.stringify([
            { name: "Weekly", window_minutes: 10080, used_percent: used, resets_at: now + 600_000 },
          ]),
        );
    save(10);
    const requests = app.ai.seen.length;
    await page.clock.install({ time: now });
    await app.open(page, "/settings/usage", ws);
    const plans = page.getByRole("region", { name: "Plan limits" });
    await expect(plans).toContainText("90% left");
    save(60);
    await page.clock.fastForward(301_000);
    await expect(plans).toContainText("40% left");
    await page.clock.fastForward(301_000);
    await expect(plans).toContainText("Weekly reset time has passed");
    await expect(plans.getByRole("meter")).toHaveCount(0);
    expect(app.ai.seen).toHaveLength(requests);
  } finally {
    db.close();
  }
});
