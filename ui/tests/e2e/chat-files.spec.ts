/**
 * What chat can already do with files and written answers: documents and sheets attached and sent,
 * shown in the message and opened; an answer with a heading, a table, a list, code and inline code
 * drawn as such. English at 1440 in light, Hindi at 390 in dark.
 */
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, KEYS, test } from "./fixtures";

const pdf = Buffer.from(
  "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj 2 0 obj<</Type/Pages/Kids[]/Count 0>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n",
);
const csv = Buffer.from("sweet,price\nLadoo,400\nBarfi,520\n");

for (const s of [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const)
  test(`files are attached and sent, and a written answer is drawn (${s.language} ${s.width})`, async ({
    page,
    app,
  }) => {
    const hi = s.language === "hi";
    const ws = await app.workspace(`Kiran Sweets ${s.language}`);
    await page.addInitScript((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, s.language);
    await page.setViewportSize({ width: s.width, height: s.height });
    await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
    await app.open(page, "/chat/new", ws);

    // Attach with the keyboard: the button is reached and the picker gets the two files.
    const chooser = page.waitForEvent("filechooser");
    await page.getByRole("button", { name: hi ? "फ़ाइलें जोड़ें" : "Attach files", exact: true }).press("Enter");
    await (
      await chooser
    ).setFiles([
      { name: "Price list.pdf", mimeType: "application/pdf", buffer: pdf },
      { name: "orders.csv", mimeType: "text/csv", buffer: csv },
    ]);
    const box = page.getByRole("textbox", { name: /Message|संदेश/ }).last();
    await box.fill("Please sum up the price list");
    // Sending waits for both to be uploaded.
    const send = page.getByRole("button", { name: hi ? /भेजें/ : "Send" });
    await expect(send).not.toHaveAttribute("aria-disabled", "true");
    await send.click();

    const mine = page.getByRole("article").first();
    await expect(mine.getByRole("button", { name: /Price list\.pdf/ })).toBeVisible();
    await expect(mine.getByRole("button", { name: /orders\.csv/ })).toBeVisible();
    const answer = page.getByRole("article").nth(1);
    await expect(answer.getByRole("heading", { name: "Price list" })).toBeVisible();
    const table = answer.getByRole("table");
    await expect(table.getByRole("row")).toHaveCount(3);
    await expect(table.getByRole("columnheader", { name: "Price" })).toBeVisible();
    await expect(table.getByRole("cell", { name: "₹ 520" })).toBeVisible();
    await expect(answer.getByRole("listitem")).toHaveCount(2);
    await expect(answer.locator("strong")).toHaveText("this week");
    await expect(answer.locator("pre")).toContainText("const total = 400 + 520;");
    await expect(answer.locator("code", { hasText: "rate card" })).toBeVisible();
    if (process.env.OUT)
      await page.screenshot({ path: `${process.env.OUT}/chat-files-${s.width}-${s.language}.png` });
    const found = await new AxeBuilder({ page }).analyze();
    expect
      .soft(
        found.violations
          .filter((v) => v.impact === "serious" || v.impact === "critical")
          .map(
            (v) => `${v.id}: ${v.nodes.map((n) => `${n.target.join(" ")} ${n.any[0]?.message}`).join(" | ")}`,
          ),
      )
      .toEqual([]);

    // A sent sheet opens from the message.
    await mine.getByRole("button", { name: /orders\.csv/ }).click();
    await expect(page.getByText("Barfi").last()).toBeVisible();
  });

test("files dropped on the desktop window are brought in and attached to the message", async ({
  page,
  fresh: app,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Desktop Drop Sweets");
  const dir = mkdtempSync(join(tmpdir(), "chausar-drop-"));
  writeFileSync(join(dir, "menu.csv"), "sweet,price\nJalebi,300\n");
  mkdirSync(join(dir, "Old menus"));
  // The desktop shell's event bridge, as the window gives it: only paths.
  await page.addInitScript(() => {
    const heard: Record<string, ((e: { payload: unknown }) => void)[]> = {};
    (window as unknown as { __drop: typeof heard }).__drop = heard;
    (window as unknown as { __TAURI__: unknown }).__TAURI__ = {
      event: {
        listen: (name: string, f: (e: { payload: unknown }) => void) => {
          (heard[name] ??= []).push(f);
          return Promise.resolve(() => (heard[name] = (heard[name] ?? []).filter((g) => g !== f)));
        },
      },
    };
  });
  await app.open(page, "/chat/new", ws);
  // A legacy bridge can import a path only after the desktop confirms owner-only visibility.
  await expect(page.getByRole("button", { name: /Owner devices only/ })).toBeVisible();
  const drop = (paths: string[]) =>
    page.evaluate((p) => {
      const heard = (window as unknown as { __drop: Record<string, ((e: { payload: unknown }) => void)[]> })
        .__drop;
      for (const f of heard["files-dropped"] ?? []) f({ payload: p });
    }, paths);
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          ((window as unknown as { __drop: Record<string, unknown[]> }).__drop["files-dropped"]?.length ??
            0) > 0,
      ),
    )
    .toBe(true);
  await drop([join(dir, "menu.csv"), join(dir, "Old menus")]);
  await expect(page.getByText("menu.csv")).toBeVisible();
  await expect(
    page.getByText("A folder cannot be attached. Link it in Files instead.").first(),
  ).toBeVisible();
  const box = page.getByRole("textbox", { name: /Message/ });
  await box.fill("This is the new menu");
  await page.getByRole("button", { name: "Send" }).click();
  await expect(
    page
      .getByRole("article")
      .first()
      .getByRole("button", { name: /menu\.csv/ }),
  ).toBeVisible();
  rmSync(dir, { recursive: true, force: true });
});
