/**
 * Pictures of the agent screens with invented people: the team in groups, an agent's Details, a
 * plan waiting for the owner's yes, the stop-everything dialog, and a run with its helpers.
 *
 *   OUT=/tmp/shots npx playwright test -c tests/look/playwright.config.ts agents
 */
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "../e2e/fixtures";

const out = process.env.OUT ?? new URL("../../test-results/agents", import.meta.url).pathname;
const sizes = [
  [1440, 900],
  [390, 844],
] as const;
type Id = { id: string };

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`agents ${language} ${colorScheme}`, async ({ page, fresh }) => {
      test.setTimeout(150_000);
      await fresh.call("providers.connect", { id: "openai", key: "good-test-key" });
      const ws = await fresh.workspace("Kaveri Dental Studio");
      const make = (a: object) => fresh.call("agents.create", a, ws) as Promise<Id>;
      const asha = await make({
        name: "Asha Rao",
        role: "Bookkeeper",
        description: "Keeps the books and chases unpaid invoices.",
        folder: "Accounts",
        plan_first: true,
        avatar: { color: "#0b7a45" },
      });
      const ravi = await make({
        name: "Ravi Menon",
        role: "Scheduler",
        folder: "Front desk",
        avatar: { color: "#2f5bd3" },
      });
      await make({
        name: "Meera Iyer",
        role: "Reception",
        folder: "Front desk",
        avatar: { color: "#7c3aed" },
      });
      await fresh.call("agents.update", { id: ravi.id, pinned: true }, ws);

      // Work that cannot finish, so there is something to stop; and a plan waiting for a yes.
      const chat = (await fresh.call("conversations.create", { agent_ids: [asha.id] }, ws)) as Id;
      await fresh.call("messages.send", { conversation_id: chat.id, text: "Please plan the shelf move" }, ws);
      await expect
        .poll(
          async () =>
            ((await fresh.call("runs.list", { agent_id: asha.id }, ws)) as { plan_gate?: string }[])[0]
              ?.plan_gate,
        )
        .toBe("asked");

      // A run with helpers, written as the kernel writes them.
      const db = new DatabaseSync(`${fresh.home}/chausar.sqlite`);
      db.exec("PRAGMA busy_timeout = 4000");
      const now = Date.now();
      const cid = (await fresh.call("conversations.create", { agent_ids: [ravi.id] }, ws)) as Id;
      const run = (
        id: string,
        parent: string | null,
        agent: string,
        title: string,
        state: string,
        result: string | null,
        depth: number,
      ) =>
        db
          .prepare(
            `INSERT INTO runs(id,workspace_id,conversation_id,agent_id,parent_run_id,root_run_id,depth,kind,title,state,result,budget,choice,autonomy,actor,created_at,started_at,ended_at,updated_at)
             VALUES(?,?,?,?,?,?,?,'chat',?,?,?,'{}','{}','prepare','{"kind":"owner"}',?,?,?,?)`,
          )
          .run(
            id,
            ws,
            cid.id,
            agent,
            parent,
            "run_top",
            depth,
            title,
            state,
            result,
            now - 60_000,
            now - 59_000,
            state === "done" ? now - 20_000 : null,
            now - 20_000,
          );
      void randomUUID;
      run(
        "run_top",
        null,
        ravi.id,
        "Book the Friday cleanings",
        "done",
        "Booked three cleanings and sent the reminders.",
        0,
      );
      run(
        "run_h1",
        "run_top",
        asha.id,
        "Check which patients have unpaid bills",
        "done",
        "Two patients owe from March: Dr. Faisal and Mr. Joshi.",
        1,
      );
      run(
        "run_h2",
        "run_top",
        asha.id,
        "Draft the reminder note",
        "done",
        "A short, polite note, ready to send.",
        1,
      );
      run("run_h3", "run_h1", asha.id, "Add up the amounts", "done", "Rs 4,200 in all.", 2);
      db.close();

      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await fresh.open(page, "/agents", ws);
      await page.evaluate((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      const shots: [string, string][] = [
        ["team", "/agents"],
        ["details", `/agents/${asha.id}?tab=details`],
        ["about", `/agents/${asha.id}`],
        ["plan", `/chat/${chat.id}`],
        ["helpers", `/chat/${cid.id}?panel=run:run_top`],
      ];
      for (const [name, path] of shots) {
        await page.goto(fresh.url + path);
        for (const [width, height] of sizes) {
          await page.setViewportSize({ width, height });
          await page.waitForTimeout(800);
          const file = `${name}-${width}-${colorScheme}-${language}`;
          await page.screenshot({ path: join(out, `${file}.png`) });
          expect.soft(await page.evaluate(() => document.body.scrollWidth), file).toBeLessThanOrEqual(width);
          const { violations } = await new AxeBuilder({ page })
            .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
            .analyze();
          for (const v of violations)
            console.log(
              `${file}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`,
            );
        }
      }
      // The dialog that stops everything.
      await fresh.ai.stop();
      await fresh.call(
        "messages.send",
        { conversation_id: cid.id, text: "Make me a long list of ideas" },
        ws,
      );
      await page.setViewportSize({ width: 1440, height: 900 });
      await page.goto(fresh.url + "/agents");
      await page.getByRole("button", { name: /Stop everything|सब कुछ रोकें/ }).click();
      await page.waitForTimeout(500);
      await page.screenshot({ path: join(out, `stop-1440-${colorScheme}-${language}.png`) });
    });
