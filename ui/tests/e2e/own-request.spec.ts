import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

/** What Codex sends through ACP when it wants to run a command and write a file, as the engine keeps it. */
const act = {
  program: "Codex",
  kind: "command",
  what: "npm run build -- --out dist",
  paths: ["/work/shop/package.json"],
  confined: false,
  request: {
    title: "npm run build -- --out dist",
    kind: "execute",
    rawInput: {
      command: ["npm", "run", "build", "--", "--out", "dist"],
      cwd: "/work/shop",
      timeout_ms: 120000,
    },
    locations: [{ path: "/work/shop/package.json", line: 4 }],
    content: [{ type: "diff", path: "/work/shop/dist/note.txt", oldText: "old words", newText: "new words" }],
  },
};

/** Turns a waiting request into one from a program, as `runs.own_tool` asks it. */
function fromProgram(home: string, id: string) {
  const db = new DatabaseSync(`${home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  db.prepare("UPDATE approvals SET tool=?, input=?, summary=?, effect='act' WHERE id=?").run(
    "runs.own_tool",
    JSON.stringify({ run_id: "run_codex_1", act }),
    "Codex wants to run this command: npm run build -- --out dist. Nothing holds Codex: this could reach anything you can reach on this computer.",
    id,
  );
  db.close();
}

for (const [language, width] of [
  ["en", 1440],
  ["hi", 390],
] as const)
  test(`a program's own request is said in words, all of it (${language}, ${width})`, async ({
    page,
    app,
  }) => {
    const ws = await app.workspace(`Tara Tailors ${language}`, { gemini: true });
    await app.open(page, "/", ws);
    await page.getByRole("textbox").first().fill("Make an advert for the shirts");
    await page.keyboard.press("Enter");
    let a: { id: string } | undefined;
    await expect
      .poll(async () => ([a] = (await app.call("approvals.list", {}, ws)) as { id: string }[]) && a?.id)
      .toBeTruthy();
    fromProgram(app.home, a?.id ?? "");
    await page.setViewportSize({ width, height: 900 });
    if (language === "hi")
      await page.evaluate(() => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
      });
    await page.goto(`${app.url}/approvals`);
    const card = page.getByRole("article").first();
    await expect(card.getByText("npm run build -- --out dist", { exact: true }).last()).toBeVisible();
    await expect(card.getByText("/work/shop", { exact: true })).toBeVisible();
    await expect(card.getByText("/work/shop/package.json")).toBeVisible();
    await expect(card.getByText("/work/shop/dist/note.txt")).toBeVisible();
    await expect(card.getByText("new words")).toBeVisible();
    await expect(card.getByText(/run_codex_1|rawInput|\{"/)).toHaveCount(0);
    await card.getByRole("button", { name: language === "en" ? "More details" : "और जानकारी" }).click();
    // What the card did not name is still there, in words: the time limit and the line.
    await expect(card.getByText("1,20,000").or(card.getByText("120,000"))).toBeVisible();
    await expect(card.getByText(/Raw input › Timeout ms|Timeout ms/)).toBeVisible();
    if (process.env.OUT)
      await card.screenshot({ path: `${process.env.OUT}/own-request-${width}-${language}.png` });
  });
