import { desktopComputers, linkComputer } from "./computers";
import { expect, test } from "./fixtures";

const layouts = [
  { language: "en", sidebar: "open", nav: "Main", labels: ["AI usage", "Plans and credits", "Servers"] },
  { language: "hi", sidebar: "rail", nav: "मुख्य", labels: ["एआई का उपयोग", "प्लान और क्रेडिट", "सर्वर"] },
];

for (const { language, sidebar, nav, labels } of layouts) {
  test(`keyboard navigation opens the existing settings pages in the ${sidebar} sidebar`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Paper studio");
    await desktopComputers(page, app, ws, []);
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language,
      sidebar,
    });
    await page.goto("http://tauri.localhost/agents");
    const main = page.getByRole("navigation", { name: nav, exact: true });
    const pages = ["usage", "billing", "servers"];
    const first = main.getByRole("link", { name: labels[0], exact: true });
    await first.focus();
    for (const [index, label] of labels.entries()) {
      const link = main.getByRole("link", { name: label, exact: true });
      await expect(link).toHaveAttribute("href", `/settings/${pages[index]}`);
      await expect(link).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(`http://tauri.localhost/settings/${pages[index]}`);
      await expect(page.getByRole("main").getByRole("heading", { name: label, exact: true })).toBeVisible();
      await expect(main.locator('[aria-current="page"]')).toHaveCount(1);
      await expect(link).toHaveAttribute("aria-current", "page");
      if (index < labels.length - 1) await page.keyboard.press("Tab");
    }
    await page.goBack();
    await expect(main.getByRole("link", { name: labels[1], exact: true })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });
}

test("switching to a saved teammate login drops owner shortcuts and Back restores the owning engine", async ({
  app,
  second,
  page,
}) => {
  const local = await app.workspace("Paper studio");
  const shared = await second.workspace("Print studio");
  const remote = await linkComputer(second, shared, "member");
  await desktopComputers(page, app, local, [remote]);
  await page.goto("http://tauri.localhost/agents");
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const usage = nav.getByRole("link", { name: "AI usage", exact: true });
  await usage.click();
  await expect(page.getByRole("main").getByText("Paper studio ·", { exact: false })).toBeVisible();

  const computers = page.getByRole("navigation", { name: "Computers", exact: true });
  // An inbox refresh can add the unread badge before or after switching.
  const computer = (name: string) =>
    computers
      .getByRole("button", { name, exact: true })
      .or(computers.getByRole("button", { name: name + ", unread messages", exact: true }));
  const teammate = computer(remote.id);
  await teammate.click();
  await expect(teammate).toHaveAttribute("aria-pressed", "true");
  await expect(nav.getByRole("button", { name: "Workspace: Print studio" })).toBeVisible();
  for (const name of ["AI usage", "Plans and credits", "Servers"])
    await expect(nav.getByRole("link", { name, exact: true })).toHaveCount(0);
  await expect(nav.getByRole("link", { name: "Settings", exact: true })).toBeVisible();

  await page.goBack();
  await expect(computer("This computer")).toHaveAttribute("aria-pressed", "true");
  await expect(usage).toHaveAttribute("aria-current", "page");
  await expect(page.getByRole("main").getByText("Paper studio ·", { exact: false })).toBeVisible();
});
