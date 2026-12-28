import { DatabaseSync } from "node:sqlite";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

async function say(page: Page, text: string) {
  const box = page.getByRole("textbox", { name: /Message|संदेश/ }).last();
  await box.fill(text);
  // Ctrl+Enter sends at every width; on a phone Enter is a new line.
  await box.press("Control+Enter");
}

for (const s of [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const)
  test(`the owner reads where a memory came from, settles a disputed one and searches (${s.language} ${s.width})`, async ({
    page,
    app,
  }) => {
    const hi = s.language === "hi";
    const w = (en: string, hindi: string) => (hi ? hindi : en);
    const ws = await app.workspace(`Mala Sweets ${s.language}`);
    // Something the owner says by hand, then a newer answer that replaces it.
    const prior = (await app.call(
      "memory.save",
      { text: "Deliveries go out at noon.", subject: "delivery.time" },
      ws,
    )) as { id: string };
    await app.call("memory.save", { text: "Deliveries go out at two.", subject: "delivery.time" }, ws);
    await page.addInitScript((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, s.language);
    await app.open(page, "/", ws);
    await page.setViewportSize({ width: s.width, height: s.height });
    await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
    // In a conversation the owner says something to keep, and an agent later guesses otherwise.
    await page.goto(`${app.url}/chat/new`);
    await say(page, "Please remember we close on Mondays");
    await expect(page.getByRole("article")).toHaveCount(2);

    // An agent's own guess that goes against what the owner said is set aside, as the engine does
    // when an agent saves it (written here directly, the stand-in AI cannot be made to guess).
    {
      const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
      db.exec("PRAGMA busy_timeout = 4000");
      const lead = db.prepare("SELECT id FROM agents WHERE workspace_id=? AND lead=1").get(ws) as {
        id: string;
      };
      db.prepare(
        `INSERT INTO memories(id,seq,workspace_id,agent_id,kind,text,subject,about,source,origin,confidence,state,expires_at,uses,created_at,updated_at)
         VALUES('mem_guess',(SELECT coalesce(max(seq),0)+1 FROM memories),?,NULL,'fact','The shop is closed on Tuesdays.','shop.closed_day',NULL,'agent',?,60,'disputed',NULL,0,?,?)`,
      ).run(ws, JSON.stringify({ by: `agent:${lead.id}` }), Date.now(), Date.now());
      db.close();
    }
    await page.goto(`${app.url}/agents`);
    await page.getByRole("button", { name: w("What they know", "उन्हें क्या पता है") }).click();
    const main = page.getByRole("main");
    // Set aside, beside what it goes against, and settled in one step.
    const aside = main.getByRole("listitem").filter({ hasText: "Tuesdays" });
    await expect(aside).toContainText("The shop is closed on Mondays.");
    if (process.env.OUT)
      await page.screenshot({ path: `${process.env.OUT}/memory-${s.width}-${s.language}.png` });
    const found = await new AxeBuilder({ page }).analyze();
    expect
      .soft(
        found.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id),
      )
      .toEqual([]);
    await aside
      .getByRole("button", { name: w("Keep what is used now", "जो अभी इस्तेमाल हो रहा है वही रखें") })
      .click();
    await expect(main.getByText("The shop is closed on Tuesdays.")).toHaveCount(0);

    // Opening one with the keyboard: where it came from, how sure, what it replaced.
    const row = main.getByRole("button", { name: /Deliveries go out at two/ });
    await row.focus();
    await page.keyboard.press("Enter");
    const win = page.getByRole("dialog");
    await expect(win).toContainText(w("You said it", "आपने कहा"));
    await expect(win).toContainText("Deliveries go out at noon.");
    await expect(win).toContainText(w("Every agent here uses it", "यहाँ हर एजेंट इसे इस्तेमाल करता है"));
    await page.keyboard.press("Escape");
    await expect(win).toBeHidden();

    const monday = main.getByRole("button", { name: /closed on Mondays/ });
    await monday.click();
    await expect(win).toContainText("we close on Mondays");
    await win.getByRole("button", { name: w("Open the message", "संदेश खोलें") }).click();
    await expect(page).toHaveURL(/\/chat\/.+message=/);

    // Search.
    await page.goto(`${app.url}/agents/known`);
    await main.getByRole("searchbox").or(main.getByRole("textbox")).first().fill("deliveries");
    await expect(main.getByText("Deliveries go out at two.")).toBeVisible();
    await expect(main.getByText("The shop is closed on Mondays.")).toHaveCount(0);
    await expect(main.getByText("Deliveries go out at noon.")).toHaveCount(0);

    const history = w("Search replaced shared notes", "बदले गए साझा नोट खोजें");
    await main.getByRole("button", { name: history }).click();
    const archive = page.getByRole("dialog", { name: history });
    const keywords = archive.getByRole("searchbox");
    await keywords.fill("deliveries");
    await expect(archive).not.toContainText("Deliveries go out at noon.");
    await keywords.press("Enter");
    await expect(archive).toContainText("Deliveries go out at noon.");
    await expect(archive).toContainText(w("Ended", "को समाप्त हुआ"));
    await expect(archive).not.toContainText("Deliveries go out at two.");
    await app.call("memory.forget", { id: prior.id }, ws);
    await expect(archive).toContainText(
      w("No replaced notes match those words.", "इन शब्दों से मेल खाने वाला कोई पुराना नोट नहीं मिला।"),
    );
    await expect(archive).not.toContainText("Deliveries go out at noon.");
    await page.keyboard.press("Escape");
    await expect(main.getByText("Deliveries go out at two.")).toBeVisible();
  });
