import { expect, test } from "./fixtures";
import { joinReader, readerTeam } from "./paired-readers";

test("one confirmed mobile view gets shared access history and loses the open view when delegation ends", async ({
  app,
  browser,
  page,
}, info) => {
  const team = await readerTeam(app);
  const route = "/settings/team-admin";
  const context = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const phone = await context.newPage();
  try {
    await joinReader(app, team, phone, "member");
    await app.open(page, route, team.shared_id);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await expect(page.getByText("No team admin assigned", { exact: true })).toBeVisible();
    await button("Review admin access").click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText(team.first_name);
    await expect(dialog).toContainText(team.second_name);
    await dialog.getByRole("button", { name: "Give admin access" }).click();
    await expect(page.getByText("Current team admin · Indira", { exact: true })).toBeVisible();

    await phone.evaluate(
      ([host, ws]) => {
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
        sessionStorage.setItem("chausar.window-workspace." + host, ws);
      },
      [new URL(app.url).host, team.shared_id] as const,
    );
    await phone.goto(app.url + route);
    const history = phone.getByRole("searchbox", { name: "ऐक्सेस का इतिहास खोजें" });
    await expect(history).toBeVisible();
    await expect(phone.getByRole("heading", { name: "टीम एडमिन", exact: true })).toHaveCount(1);
    await expect(phone.getByRole("listitem").filter({ hasText: "टीम एडमिन की पहुँच दी गई" })).toBeVisible();
    await expect(phone.getByRole("button", { name: "साथी की पहुँच जाँचें" })).toBeVisible();
    await expect(phone.getByRole("button", { name: "एडमिन की पहुँच हटाएँ" })).toHaveCount(0);
    await expect(phone.locator("body")).not.toContainText("Omi’s desk");
    await expect
      .poll(() => phone.evaluate(() => document.documentElement.scrollWidth))
      .toBeLessThanOrEqual(390);

    await phone.screenshot({ path: info.outputPath("team-history-hi.png") });
    await button("End admin access").click();
    await dialog.getByRole("button", { name: "End admin access", exact: true }).click();
    await expect(page.getByText("No team admin assigned", { exact: true })).toBeVisible();
    await expect(history).toHaveCount(0);
    await expect(phone.getByRole("listitem").filter({ hasText: "टीम एडमिन की पहुँच दी गई" })).toHaveCount(0);
    await phone.reload();
    await expect(phone.getByRole("navigation").first()).toBeVisible();
    await expect(history).toHaveCount(0);
  } finally {
    await context.close();
  }
});
