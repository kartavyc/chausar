/**
 * The first conversation, from one sentence to work that runs (the first example in section 1 of
 * docs/specification.md, and section 13): she writes what she wants, is asked one thing, sees three ways
 * to earn with what is known and what is assumed, doubts one and sees it worked out again, chooses it,
 * reads the plan, changes it by hand, reads what switching on would start, and finds the first piece of
 * work done. In English on a wide screen and in Hindi on a phone, with the mouse and with the keyboard
 * only. The AI's words are scripted (`earning.ts`) and its two pages are on this computer; everything
 * else is the real engine.
 */
import AxeBuilder from "@axe-core/playwright";
import { research, turns } from "./earning";
import { keyboard, mouse, pastTheEdge, story } from "./earning-story";
import { expect, test } from "./fixtures";

const sizes = [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const;
const PORT = Number(process.env.CHAUSAR_E2E_PORT ?? 4810) + 70;

test.use({ actionTimeout: 10_000 });
for (const s of sizes)
  for (const by of ["mouse", "keyboard"] as const)
    test(`from "I want to earn more" to the first work done (${s.language}, ${s.width}, ${by})`, async ({
      page,
      app,
    }, info) => {
      test.setTimeout(180_000);
      const pages = await research(PORT + info.workerIndex);
      const before = app.ai.turns;
      app.ai.turns = [...before, ...turns(s.language, pages.url)];
      try {
        await page.setViewportSize({ width: s.width, height: s.height });
        await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
        const ws = await app.workspace(`Meera ${s.language} ${by}`);
        // Before the app starts, since it writes its own choices while it does.
        await page.addInitScript((l) => {
          const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
          localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
        }, s.language);
        await app.open(page, "/", ws);
        const hands = by === "mouse" ? mouse : keyboard(page);
        await story(page, app, { ws, language: s.language, hands }, async (name) => {
          expect.soft(await pastTheEdge(page), `${name}: no words run past an edge`).toEqual([]);
          const { violations } = await new AxeBuilder({ page })
            .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
            .analyze();
          const found = violations.map(
            (v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`,
          );
          expect.soft(found, `${name}: axe`).toEqual([]);
        });
      } finally {
        app.ai.turns = before;
        await pages.stop();
      }
    });
