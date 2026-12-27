import { DatabaseSync } from "node:sqlite";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "./fixtures";

/** Background work as the engine leaves it: one stopped for good, one waiting for something else. */
function jobs(home: string, ws: string) {
  const db = new DatabaseSync(`${home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  const now = Date.now();
  const add = db.prepare(
    `INSERT INTO jobs(id,workspace_id,kind,payload,state,priority,run_at,attempts,max_attempts,wait_for,error,created_at,updated_at)
     VALUES(?,?,?,'{}',?,0,?,?,5,?,?,?,?)`,
  );
  add.run(
    `job_failed_${ws}`,
    ws,
    "inbox.send",
    "failed",
    now,
    5,
    null,
    JSON.stringify({ code: "unavailable", message: "Could not reach mail.example.com." }),
    now,
    now,
  );
  // Held by a worker for the next hour, so nothing here picks it up meanwhile.
  db.prepare(
    `INSERT INTO jobs(id,workspace_id,kind,payload,state,priority,run_at,attempts,max_attempts,lease_owner,lease_until,created_at,updated_at)
     VALUES(?,?,'content.render_video','{}','running',0,?,1,3,'elsewhere',?,?,?)`,
  ).run(`job_going_${ws}`, ws, now, now + 3_600_000, now, now);
  db.close();
}

for (const s of [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const)
  test(`background work that stopped is with what needs you, in words, and can be dropped (${s.language} ${s.width})`, async ({
    page,
    app,
  }) => {
    const hi = s.language === "hi";
    const w = (en: string, hindi: string) => (hi ? hindi : en);
    const ws = await app.workspace(`Ravi Tailors ${s.language}`);
    jobs(app.home, ws);
    await page.addInitScript((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, s.language);
    await page.setViewportSize({ width: s.width, height: s.height });
    await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
    await app.open(page, "/", ws);
    const main = page.getByRole("main");
    await expect(main.getByRole("heading", { level: 2 }).first()).toHaveText(
      w("One thing needs you", "एक काम को आपकी ज़रूरत है"),
    );
    const stopped = main.getByRole("region", {
      name: w("Background work that stopped", "बैकग्राउंड का रुका हुआ काम"),
    });
    await expect(stopped).toContainText(w("Sending a message stopped", "एक संदेश भेजना रुक गया"));
    // Nothing technical until it is opened.
    await expect(stopped).not.toContainText("inbox.send");
    await stopped.getByRole("button", { name: w("What went wrong", "क्या गड़बड़ हुई") }).click();
    await expect(stopped).toContainText("inbox.send");
    await expect(main).toContainText(
      w("One thing is going on in the background.", "बैकग्राउंड में एक काम चल रहा है।"),
    );
    if (process.env.OUT)
      await page.screenshot({ path: `${process.env.OUT}/background-${s.width}-${s.language}.png` });
    const found = await new AxeBuilder({ page }).analyze();
    expect
      .soft(
        found.violations
          .filter((v) => v.impact === "serious" || v.impact === "critical")
          .map((v) => [v.id, v.nodes.map((node) => [node.target, node.html])]),
      )
      .toEqual([]);

    // The one going, by keyboard: opened, read, stopped.
    // One thing going on is "See it"; several are "See them".
    const see = main.getByRole("button", { name: w("See it", "इसे देखें") });
    await see.focus();
    await page.keyboard.press("Enter");
    const win = page.getByRole("dialog");
    await expect(win).toContainText(w("Making a video", "एक वीडियो बनाना"));
    await win.getByRole("button", { name: hi ? /रोक/ : "Stop it" }).click();
    await expect(win).toBeHidden();
    await expect(see).toBeHidden();

    await stopped.getByRole("button", { name: hi ? /छोड़/ : "Drop it" }).click();
    await expect(stopped).toBeHidden();
    await expect(main.getByRole("heading", { level: 2 }).first()).not.toHaveText(/need|ज़रूरत है/);
  });
