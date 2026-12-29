import { desktopComputers } from "./computers";
import { expect, KEYS, test } from "./fixtures";

const settings = "/settings/this-device";
const options = "[data-reading-options]";

test("code and chat spacing apply to conversations while menu motion stays independent", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Book shop");
  const { id } = (await app.call("conversations.create", { title: "Orders" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "Collect order `BK-2048` tomorrow." }, ws);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await app.open(page, settings, ws);
  const panel = page.locator(options);
  const open = panel.locator("summary");
  const sample = panel.locator("figure p");
  const code = sample.locator("code");
  const animate = panel.getByRole("switch");
  const reset = panel.getByRole("button", { name: "Reset these three choices" });
  const dialog = page.getByRole("dialog", { name: "Accent colour and theme" });
  const checkDialog = async (duration: string) => {
    await page.getByRole("button", { name: "Chausar green" }).click();
    await expect(dialog).toHaveCSS("animation-duration", duration);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
  };

  await expect(open).toBeVisible();
  await expect(sample).toBeHidden();
  await open.click();
  await expect(reset).toBeDisabled();
  await expect(sample).toHaveCSS("line-height", "24px");
  await expect(code).toHaveCSS("font-family", /^"Geist Mono",/);
  await panel.getByRole("radio", { name: "Compact" }).click();
  await expect(sample).toHaveCSS("line-height", "21px");
  await panel.getByRole("radio", { name: "Roomy" }).click();
  await expect(sample).toHaveCSS("line-height", "28.5px");
  await panel.getByRole("radio", { name: "Computer" }).click();
  await expect(code).toHaveCSS("font-family", /^ui-monospace,/);
  await expect(sample).toHaveCSS("font-family", /^"?Geist"?,/);
  await page.getByRole("radio", { name: "Computer font" }).click();
  await panel.getByRole("radio", { name: "Geist Mono" }).click();
  await expect(code).toHaveCSS("font-family", /^"Geist Mono",/);
  await expect(sample).toHaveCSS("font-family", /^system-ui,/);
  await checkDialog("0.18s");
  await animate.click();
  await expect(animate).not.toBeChecked();
  await expect(page.locator("#setting-startup-animation [role=switch]")).toBeChecked();
  await expect(animate).not.toHaveCSS("transition-duration", "0s");
  await checkDialog("0s");
  await panel.screenshot({ path: info.outputPath("reading-options.png") });

  await page.goto(app.url + "/chat/" + id);
  const message = page.getByRole("article", { name: "You said" }).locator(".chat-prose");
  await expect(message.locator("p")).toHaveCSS("line-height", "28.5px");
  await expect(message.locator("code")).toHaveCSS("font-family", /^"Geist Mono",/);
  await expect(message).toHaveCSS("font-family", /^system-ui,/);
  await page.goto(app.url + settings);
  await open.click();
  await expect(animate).not.toBeChecked();
  await checkDialog("0s");
  await reset.click();
  await expect(reset).toBeDisabled();
  await expect(sample).toHaveCSS("line-height", "24px");
  await expect(code).toHaveCSS("font-family", /^ui-monospace,/);
  await expect(sample).toHaveCSS("font-family", /^system-ui,/);
  await expect(animate).toBeChecked();
  await checkDialog("0.18s");

  await page.reload();
  await open.click();
  await expect(reset).toBeDisabled();
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(panel.getByText("Paused while reduced motion is on.")).toBeVisible();
  await expect(animate).toBeChecked();
  await page.getByRole("button", { name: "Chausar green" }).click();
  await expect
    .poll(() => dialog.evaluate((el) => parseFloat(getComputedStyle(el).animationDuration)))
    .toBeLessThan(0.001);
});

test("Hindi choices fit at 390px and largest size with keyboard and high contrast", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("किताब घर");
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, settings, ws);
  await page.getByRole("radio", { name: "हिन्दी" }).click();
  await page.getByRole("radio", { name: "सबसे बड़ा" }).click();
  const panel = page.locator(options);
  const open = panel.locator("summary");
  await expect(open).toHaveText("चैट की पंक्तियाँ, कोड और हलचल");
  await open.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await expect(panel.getByRole("radio", { name: "सामान्य" })).toBeFocused();
  await page.keyboard.press("ArrowRight");
  const roomy = panel.getByRole("radio", { name: "ज़्यादा" });
  await expect(roomy).toBeChecked();
  await page.keyboard.press("Tab");
  await expect(panel.getByRole("radio", { name: "ऐप जैसा" })).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  const computer = panel.getByRole("radio", { name: "कंप्यूटर" });
  await expect(computer).toBeChecked();
  await page.keyboard.press("Tab");
  const motion = panel.getByRole("switch", { name: /^मेन्यू/ });
  await expect(motion).toBeFocused();
  await page.keyboard.press("Space");
  await expect(motion).not.toBeChecked();
  await page.reload();
  await open.press("Space");
  await expect(roomy).toBeChecked();
  await expect(computer).toBeChecked();
  await expect(motion).not.toBeChecked();
  await expect(panel.locator("figure code")).toHaveCSS("font-family", /^ui-monospace,/);
  await expect(panel.locator("figure p")).toHaveCSS("line-height", "35.625px");
  await panel.screenshot({ path: info.outputPath("reading-hindi.png") });
  // The switch's invisible hit area extends past its track. Measure the whole panel
  // and the text-bearing controls, not the track or its immediate wrapper.
  expect(
    await panel.evaluate((el) =>
      [el, ...el.querySelectorAll("summary,figure,label,[role=radio],button:not([role])")]
        .filter((node) => node.scrollWidth > node.clientWidth + 1)
        .map((node) => node.textContent),
    ),
  ).toEqual([]);
  await page.emulateMedia({ forcedColors: "active" });
  await expect(roomy).toHaveCSS("text-decoration-line", "underline");
  await expect(motion.locator("span")).toHaveCSS("border-top-width", "2px");
  await motion.press("Tab");
  const reset = panel.getByRole("button", { name: "ये तीनों विकल्प पहले जैसे करें" });
  await expect(reset).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(reset).toBeDisabled();
  await expect(motion).toBeChecked();
  await expect(panel.locator("figure p")).toHaveCSS("line-height", "30px");
  await open.press("Enter");
  await expect(motion).toBeHidden();
});

test("damaged old choices fall back to usable defaults and can be replaced", async ({ app, page }) => {
  const ws = await app.workspace("Paper samples");
  await app.open(page, settings, ws);
  await page.evaluate(() =>
    localStorage.setItem(
      "chausar.prefs",
      JSON.stringify({
        theme: "dark",
        language: "unknown",
        textScale: -50,
        chatSpacing: {},
        font: false,
        codeFont: "Times",
        bubbleStyle: "broken",
        menuAnimation: "false",
        startupAnimation: 0,
      }),
    ),
  );
  await page.reload();
  await expect(page.getByRole("radio", { name: "English" })).toBeChecked();
  await expect(page.getByRole("radio", { name: "Normal", exact: true })).toBeChecked();
  await expect(page.getByRole("radio", { name: "Dark", exact: true })).toBeChecked();
  await expect(page.getByRole("radio", { name: "Filled" })).toBeChecked();
  await expect(page.locator("html")).toHaveCSS("font-size", "16px");
  const panel = page.locator(options);
  await panel.locator("summary").click();
  await expect(panel.getByRole("radio", { name: "Match app" })).toBeChecked();
  await expect(panel.getByRole("radio", { name: "Standard" })).toBeChecked();
  await expect(panel.getByRole("switch")).toBeChecked();
  await expect(panel.locator("figure code")).toHaveCSS("font-family", /^"Geist Mono",/);
  await panel.getByRole("radio", { name: "Compact" }).click();
  await page.reload();
  await panel.locator("summary").click();
  await expect(panel.locator("figure p")).toHaveCSS("line-height", "21px");
});

test("search opens the exact reading choice again after closing it and restores the section on Back", async ({
  app,
  page,
}) => {
  await app.open(page, settings, await app.workspace("Paper shop"));
  const panel = page.locator(options);
  const search = page.getByRole("searchbox", { name: "Search settings" });
  const find = async (query: string, id: string, label: string) => {
    await search.fill(query);
    await search.press("Enter");
    await expect(page).toHaveURL(app.url + settings + "?show=" + id);
    const row = panel.getByRole("group", { name: label, exact: true });
    await expect(row).toBeFocused();
    await expect(row).toBeInViewport();
    await page.keyboard.press("Tab");
    await expect(row.locator('[aria-checked="true"]')).toBeFocused();
  };
  await find("line spacing", "chat-spacing", "Chat line spacing");
  await panel.locator("summary").click();
  await expect(panel.locator("figure")).toBeHidden();
  await find("Chat line spacing", "chat-spacing", "Chat line spacing");
  await find("Geist Mono", "code-font", "Code font");
  await find("menu animation", "menu-animation", "Animate menus and dialogs");
  await expect(panel.getByRole("button", { name: "Reset these three choices" })).toBeDisabled();
  await page.goBack();
  await expect(panel.getByRole("group", { name: "Code font" })).toBeFocused();
  await page.goBack();
  await expect(panel.getByRole("group", { name: "Chat line spacing" })).toBeFocused();
  await page.goBack();
  await expect(page).toHaveURL(app.url + settings);
  await expect(panel.locator("figure")).toBeHidden();
});

test("Hindi search on a narrow screen opens readable choices and restores a direct link", async ({
  app,
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 720 });
  await app.open(page, "/settings", await app.workspace("कागज़ की दुकान"));
  await page.getByRole("radio", { name: "हिन्दी" }).click();
  await page.getByRole("radio", { name: "सबसे बड़ा" }).click();
  for (const [title, id] of [
    ["चैट में पंक्तियों का अंतर", "chat-spacing"],
    ["कोड का फ़ॉन्ट", "code-font"],
    ["मेन्यू और डायलॉग का एनिमेशन", "menu-animation"],
  ] as const) {
    const search = page.getByRole("searchbox", { name: "सेटिंग्स खोजें" });
    await search.fill(title);
    await page
      .getByRole("search")
      .getByRole("button", { name: new RegExp(title) })
      .click();
    await expect(page).toHaveURL(app.url + settings + "?show=" + id);
    const row = page.getByRole("group", { name: title, exact: true });
    await expect(row).toBeFocused();
    await expect(row).toBeInViewport({ ratio: 1 });
    await page.reload();
    await expect(row).toBeFocused();
    await expect(row).toBeInViewport({ ratio: 1 });
    await page.goBack();
    await expect(search).toBeVisible();
  }
});

test("Back restores the reading choice on its original computer and retains device preferences", async ({
  app,
  second,
  page,
}) => {
  const ws = await app.workspace("Printing");
  await second.call("providers.connect", { id: "openai", key: KEYS.good });
  await second.workspace("Binding");
  const host = new URL(second.url).host;
  await desktopComputers(page, app, ws, [{ id: host, name: host, url: second.url, token: second.token }]);
  await page.goto("http://tauri.localhost" + settings + "?show=code-font");
  const rail = page.getByRole("navigation", { name: "Computers", exact: true });
  const local = rail.getByRole("button", { name: "This computer", exact: true });
  const remote = rail.getByRole("button", { name: host, exact: true });
  const font = page.getByRole("group", { name: "Code font", exact: true });
  await expect(font).toBeFocused();
  await font.getByRole("radio", { name: "Geist Mono" }).click();
  await remote.click();
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await search.fill("menu animation");
  await search.press("Enter");
  const motion = page.getByRole("group", { name: "Animate menus and dialogs", exact: true });
  await expect(motion).toBeFocused();
  await expect(page.getByRole("radio", { name: "Geist Mono" })).toBeChecked();
  await local.click();
  await expect(local).toHaveAttribute("aria-pressed", "true");
  await page.goBack();
  await expect(remote).toHaveAttribute("aria-pressed", "true");
  await expect(motion).toBeFocused();
  await expect(motion).toBeInViewport();
  await page.reload();
  await expect(page.getByRole("alert")).toHaveText("Choose a computer, then reopen Settings.");
  await expect(motion).toHaveCount(0);
});
