import AxeBuilder from "@axe-core/playwright";
import { desktopComputers } from "./computers";
import { KEYS, expect, test } from "./fixtures";

test("nothing is called connected before an AI has answered", async ({ page, fresh }) => {
  await fresh.open(page);
  const start = page.getByRole("heading", { name: "Which AI should do the work?" });
  await expect(start).toBeVisible();
  await expect(page.getByRole("button", { name: "Check other AI options" })).toBeVisible();

  // A wrong key is explained beside the field, and nothing is kept.
  await page.getByRole("button", { name: "Add key OpenAI" }).click();
  const key = page.getByLabel("Key", { exact: true });
  const connect = page.getByRole("dialog").getByRole("button", { name: "Connect", exact: true });
  await expect(connect).toBeDisabled();
  await key.fill(KEYS.wrong);
  await connect.click();
  await expect(page.getByText("OpenAI did not accept this key.")).toBeVisible();
  expect((await openai(fresh.call)).connected).toBe(false);
  await expect(key).toHaveValue("");
  await expect(connect).toBeDisabled();

  // A key that is accepted but has no credit has not answered, so this is still the first start.
  await key.fill(KEYS.noCredit);
  await connect.click();
  await expect(page.getByText("out of credit")).toBeVisible();
  await expect(start).toBeVisible();
  await expect(page.getByText("Ready", { exact: true })).toBeHidden();
  await page.reload();
  await expect(start).toBeVisible();

  await page.getByRole("button", { name: "More for OpenAI" }).click();
  await page.getByRole("menuitem", { name: "Change the key" }).click();
  await key.fill(KEYS.good);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "What should we start with?" })).toBeVisible();
  expect((await openai(fresh.call)).answered_at).toBeTruthy();
  expect(new Set(fresh.ai.seen)).toEqual(new Set(Object.values(KEYS)));

  // One that breaks later is fixed where the work is. It never takes the window away again.
  await fresh.ai.stop();
  await fresh.call("providers.detect", { id: "openai" });
  await page.reload();
  await expect(page.getByRole("heading", { name: "What should we start with?" })).toBeVisible();
});

test("exploring keeps requests as drafts through cancellation, a failed test and connection", async ({
  page,
  fresh,
}, info) => {
  const ws = await fresh.workspace("Gulmohar Studio");
  fresh.ai.asked = [];
  await page.setViewportSize({ width: 1440, height: 900 });
  await fresh.open(page, "/", ws);
  await expect(page.getByRole("button", { name: "Check other AI options" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("start.png") });
  const more = page.getByRole("button", { name: /Show .* more to install/ });
  await more.press("Enter");
  const less = page.getByRole("button", { name: "Show less" });
  await expect(less).toHaveAttribute("aria-expanded", "true");
  await less.press("Tab");
  await expect(page.locator("li button:focus")).toHaveCount(1);
  await less.press("Enter");
  await page.getByRole("button", { name: "Look around first" }).press("Enter");
  const main = page.getByRole("main");
  const nav = page.getByRole("navigation", { name: "Main" });
  await expect(nav).toBeVisible();
  for (const name of ["Workflows", "Dashboards", "Files", "Content", "Connections"]) {
    await expect(nav.getByRole("link", { name, exact: true })).toBeVisible();
    await expect(main.locator(`a[href="/${name.toLowerCase()}"]`)).toHaveCount(0);
  }
  await expect(main.getByRole("heading", { name: "Quick actions" })).toHaveCount(0);
  await expect(main.getByRole("link", { name: "View calendar" })).toBeVisible();
  const draft = main.getByRole("textbox", { name: "Draft a request" });
  await expect(draft).toHaveAccessibleDescription(/Connect an AI before sending/);
  await expect(main.getByText("Ways to start")).toBeVisible();
  await page.screenshot({ path: info.outputPath("explore.png") });
  const axe = await new AxeBuilder({ page })
    .include("main")
    .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
    .analyze();
  expect(axe.violations.map((v) => v.id)).toEqual([]);
  await main.getByRole("button", { name: /Describe my business/ }).press("Enter");
  await expect(draft).toBeFocused();
  await expect(draft).toHaveValue(/seven-day test/);
  await draft.fill("Plan a workshop for Gulmohar Studio.");
  await draft.press("Enter");
  await draft.press("Control+Enter");
  await draft.press("Meta+Enter");
  await page.keyboard.insertText("Suggest three dates.");
  const text = await draft.inputValue();
  expect(text).toMatch(/^Plan a workshop for Gulmohar Studio\.\n+Suggest three dates\.$/);
  const send = main.getByRole("button", { name: "Send", exact: true });
  await expect(send).toHaveCount(0);
  await expect(main.getByRole("button", { name: "Voice mode" })).toHaveCount(0);
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.reload();
  await expect(draft).toHaveValue(text);
  await expect(main.getByText("Ways to start")).toBeVisible();
  await page.screenshot({ path: info.outputPath("draft-tablet.png") });
  await page.setViewportSize({ width: 1440, height: 900 });
  const choose = main.getByRole("button", { name: "Choose an AI" });
  const picker = page.getByRole("dialog", { name: "Choose an AI" });
  await choose.press("Enter");
  await expect(picker).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(choose).toBeFocused();
  await expect(draft).toHaveValue(text);
  await choose.press("Enter");
  await picker.getByRole("button", { name: "Add key OpenAI" }).press("Enter");
  const key = page.getByLabel("Key", { exact: true });
  await key.fill(KEYS.noCredit);
  await key.press("Enter");
  await expect(picker.getByText(/out of credit/)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(draft).toHaveValue(text);
  await expect(send).toHaveCount(0);
  await choose.press("Enter");
  await expect(picker.getByText(/None was found on this computer/)).toBeVisible();
  await picker.getByRole("button", { name: "More for OpenAI" }).press("Enter");
  await page.getByRole("menuitem", { name: "Change the key" }).press("Enter");
  await key.fill(KEYS.good);
  await key.press("Enter");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const editor = main.locator("textarea[data-message]");
  await expect(editor).toHaveValue(text);
  await expect(editor).toBeFocused();
  await expect(send).toBeEnabled();
  await expect(page).toHaveURL(fresh.url + "/");
  await page.screenshot({ path: info.outputPath("resumed.png") });
  expect(JSON.stringify(fresh.ai.asked)).not.toContain("Gulmohar Studio");
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
  expect(await fresh.call("runs.list", {}, ws)).toEqual([]);
});

test("a file and its selected agent stay with the draft when AI availability changes", async ({
  page,
  fresh,
}) => {
  const ws = await fresh.workspace("Green Finch");
  const agent = (await fresh.call("agents.create", { name: "Leela" }, ws)) as { id: string };
  await fresh.call("briefings.primary_save", { agent_id: agent.id, expected: 0, daily: 0 }, ws);
  await fresh.open(page, "/", ws);
  await page.getByRole("button", { name: "Look around first" }).click();
  const main = page.getByRole("main");
  const primary = main.getByRole("button", { name: /Primary agent and daily updates/ });
  await expect(primary).toContainText("Leela");
  const box = main.locator("textarea[data-message]");
  await box.fill("Keep this thought.");
  await box.press("Control+s");
  await expect(box).toHaveValue("");
  const picker = page.waitForEvent("filechooser");
  await main.getByRole("button", { name: /Start from my CV/ }).click();
  await (
    await picker
  ).setFiles({ name: "sample.txt", mimeType: "text/plain", buffer: Buffer.from("Illustration and design") });
  const file = main.getByRole("button", { name: "Remove sample.txt" });
  await expect(file).toBeVisible();
  await expect(box).toHaveValue(/Here is my CV/);
  const send = main.getByRole("button", { name: "Send", exact: true });
  await expect(send).toHaveCount(0);
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  await expect(send).toBeEnabled();
  await expect(primary).toContainText("Leela");
  await expect(file).toBeVisible();
  await fresh.call("providers.disconnect", { id: "openai" });
  await expect(send).toHaveCount(0);
  await expect(file).toBeVisible();
  await expect(box).toHaveValue(/Here is my CV/);
  await main.getByRole("button", { name: "Saved drafts (1)" }).click();
  await expect(page.getByRole("dialog")).toContainText("Keep this thought.");
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
});

test.describe("Hindi phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });
  test("connect from Home and review an example alongside an existing draft", async ({
    page,
    fresh,
  }, info) => {
    const ws = await fresh.workspace("गुलमोहर स्टूडियो");
    await page.addInitScript(() =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
    );
    await fresh.open(page, "/", ws);
    await page.getByRole("button", { name: "AI के दूसरे विकल्प जाँचें" }).tap();
    await expect(page.getByText(/इस कंप्यूटर पर कोई AI नहीं मिला/)).toBeVisible();
    const shot = async (name: string, surface = page.getByRole("main")) => {
      expect(await surface.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
      await page.screenshot({ path: info.outputPath(name + ".png") });
    };
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await shot("start-hi");
    await page.getByRole("button", { name: "पहले देख लें" }).tap();
    const draft = page.getByRole("textbox", { name: "अनुरोध का मसौदा लिखें" });
    const text = "अगली कार्यशाला के लिए तीन तारीखें सुझाएँ।";
    await draft.fill(text);
    await expect(page.getByRole("button", { name: "भेजें", exact: true })).toHaveCount(0);
    await expect(page.getByText("शुरू करने के तरीके")).toBeVisible();
    await shot("explore-hi");
    await page.getByRole("button", { name: "एक उदाहरण आज़माएँ" }).tap();
    await page.getByRole("dialog").getByRole("button", { name: "AI चुनें" }).tap();
    const picker = page.getByRole("dialog", { name: "AI चुनें" });
    await expect(picker.getByText(/इस कंप्यूटर पर कोई AI नहीं मिला/)).toBeVisible();
    await shot("choose-hi", picker);
    await picker.getByRole("button", { name: "कुंजी जोड़ें OpenAI" }).tap();
    const key = page.getByLabel("कुंजी", { exact: true });
    await key.fill(KEYS.good);
    await key.press("Enter");
    const editor = page.locator("textarea[data-message]");
    await expect(editor).toHaveValue(text);
    await expect(page.getByRole("button", { name: "भेजें", exact: true })).toBeEnabled();
    await expect(editor).toBeFocused();
    await shot("review-hi");
    await page.getByRole("button", { name: "अपने मसौदे में जोड़ें" }).tap();
    await expect(editor).toHaveValue(/^अगली कार्यशाला.*\n\nमेरी नौकरी की तलाश/);
    expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
  });
});

type Openai = { id: string; connected: boolean; answered_at?: number | null };
async function openai(call: (op: string) => Promise<unknown>): Promise<Openai> {
  const p = ((await call("providers.list")) as Openai[]).find((x) => x.id === "openai");
  if (!p) throw new Error("OpenAI is not in the list");
  return p;
}

test("first launch offers the current computer, an invitation and guided setup before connecting", async ({
  page,
  fresh,
}) => {
  fresh.ai.asked = [];
  await page.setViewportSize({ width: 360, height: 720 });
  await fresh.open(page);
  await expect(page.getByRole("heading", { name: "Where should Chausar run?" })).toBeVisible();
  await page.getByRole("button", { name: "This computer", exact: true }).press("Enter");
  await expect(page.getByRole("heading", { name: "Which AI should do the work?" })).toBeFocused();
  await page.getByText("हिन्दी", { exact: true }).click();
  await expect(page.getByRole("heading", { name: "Chausar कहाँ चलाएँ?" })).toBeVisible();
  const setup = page.getByRole("button", { name: "Linux सर्वर सेट अप करें" });
  await setup.press("Enter");
  const guide = page.getByRole("dialog", { name: "Linux सर्वर सेट अप करें" });
  await expect(guide).toContainText("127.0.0.1:4690");
  await guide.getByRole("button", { name: "निमंत्रण से जुड़ें" }).press("Enter");
  const join = page.getByRole("dialog", { name: "निमंत्रण से जुड़ें" });
  await expect(join.getByLabel("एक बार इस्तेमाल होने वाला निमंत्रण लिंक")).toHaveValue("");
  await page.keyboard.press("Escape");
  await expect(setup).toBeFocused();
  await expect(page.getByRole("button", { name: "निमंत्रण से जुड़ें" })).toBeVisible();
  await page.getByRole("button", { name: "यह कंप्यूटर", exact: true }).press("Enter");
  await expect(page.getByRole("heading", { name: "काम कौन सा AI करे?" })).toBeFocused();
  expect(await page.locator("main").evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(fresh.ai.asked).toEqual([]);
  expect(await fresh.call("devices.list", {})).toEqual([]);
});

test("exploring a saved server leaves this computer's welcome in place", async ({ page, fresh, second }) => {
  const local = await fresh.workspace("Print shop");
  await second.workspace("Book shop");
  const host = new URL(second.url).host;
  await desktopComputers(page, fresh, local, [
    { id: host, name: "This computer", url: second.url, token: second.token },
  ]);
  await page.goto("http://tauri.localhost/");
  const there = page.getByRole("button", { name: "Open " + host });
  const here = page.getByRole("main").getByRole("button", { name: "This computer", exact: true });
  const remote = page.getByRole("button", { name: "Continue on " + host });
  const computers = page.getByRole("button", { name: "Join a team or switch computers" });
  const heading = page.getByRole("heading", { name: "Connect AI" });
  await expect(heading).toBeVisible();
  await expect(there).toBeHidden();
  await computers.press("Enter");
  await there.click();
  await expect(page.getByText("Server · " + host, { exact: true })).toBeVisible();
  await computers.click();
  await expect(remote).toBeVisible();
  await here.click();
  await expect(heading).toBeVisible();
  await computers.click();
  await expect(there).toBeVisible();
  await there.click();
  await computers.click();
  await expect(remote).toBeVisible();
  await remote.press("Enter");
  await expect(heading).toBeFocused();
  await page.getByRole("button", { name: "Look around first" }).click();
  const nav = page.getByRole("navigation", { name: "Main" });
  await expect(nav).toBeVisible();
  await page.reload();
  await computers.click();
  await expect(here).toBeVisible();
  await there.click();
  await expect(nav).toBeVisible();
  await expect(remote).toHaveCount(0);
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("chausar.prefs")!).lookedAround)).toEqual([
    second.url,
  ]);
});

test("first chat survives a restart without another test or an automatic send", async ({ page, fresh }) => {
  const ws = await fresh.workspace("Red Kite");
  fresh.ai.asked = [];
  await fresh.open(page, "/", ws);
  await expect(page.getByText("No account or AI charges")).toBeVisible();
  await page.getByText("More ways to connect", { exact: true }).press("Enter");
  const account = page.getByRole("button", { name: "Add account", exact: true });
  await account.press("Enter");
  const named = page.getByRole("dialog", { name: "Add account" });
  await expect(named).toContainText("Only Red Kite can use this connection at first.");
  await page.keyboard.press("Escape");
  await expect(account).toBeFocused();
  await page.getByRole("button", { name: "Add key OpenAI" }).click();
  const connection = page.getByRole("dialog", { name: "Connect OpenAI" });
  await expect(connection).toContainText("This key can be used across workspaces.");
  expect(fresh.ai.asked).toHaveLength(0);
  await connection.getByLabel("Key", { exact: true }).fill(KEYS.good);
  await connection.getByRole("button", { name: "Connect", exact: true }).click();
  const editor = page.locator("textarea[data-message]").first();
  await expect(editor).toBeVisible();
  expect(fresh.ai.asked).toHaveLength(1);
  await fresh.kill();
  await fresh.restart();
  await page.reload();
  await expect(editor).toBeVisible();
  expect(fresh.ai.asked).toHaveLength(1);
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
  await editor.fill("Suggest a name for the art fair");
  await page.getByRole("main").getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByText("Here is a short answer.", { exact: true }).first()).toBeVisible();
  expect(await fresh.call("conversations.list", {}, ws)).toHaveLength(1);
});

test("desktop offers a no-plan path without starting a test on open, language change or cancel", async ({
  page,
  fresh,
}, info) => {
  const ws = await fresh.workspace("Sparrow Studio");
  fresh.ai.asked = [];
  await desktopComputers(page, fresh, ws, []);
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.goto("http://tauri.localhost/");
  const main = page.getByRole("main");
  const add = main.getByRole("button", { name: "Add key OpenAI" });
  await expect(main.getByRole("heading", { name: "Do you have an AI plan?" })).toBeVisible();
  await expect(add).toBeHidden();
  const audit = await new AxeBuilder({ page })
    .include("main")
    .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
    .analyze();
  expect(audit.violations.map((v) => v.id)).toEqual([]);
  await main.getByRole("button", { name: "No AI plan" }).press("Enter");
  await page.screenshot({ path: info.outputPath("desktop-welcome.png"), animations: "disabled" });
  // Paid keys stay under other options when OpenCode can be set up.
  const other = main.getByRole("button", { name: "Other AI options", exact: true });
  await other.press("Enter");
  await expect(add).toBeVisible();
  await expect(main.getByRole("button", { name: "Choose a specialist" })).toBeHidden();
  await expect(main.getByRole("button", { name: "Join by invitation" })).toBeHidden();
  await expect(main.getByText(/Your key and the test go to/)).toContainText(new URL(fresh.ai.url).origin);
  await main.getByRole("button", { name: "Show fewer options" }).press("Enter");
  await page.setViewportSize({ width: 360, height: 720 });
  await main.getByRole("radio", { name: "हिन्दी" }).click();
  await expect(main.getByRole("heading", { name: "AI जोड़ें", exact: true })).toBeVisible();
  await main.getByRole("button", { name: "AI के दूसरे विकल्प", exact: true }).press("Enter");
  await expect(main.getByRole("button", { name: "AI के दूसरे विकल्प जाँचें" })).toBeVisible();
  expect(await main.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await main.getByRole("button", { name: "कम विकल्प दिखाएँ" }).press("Enter");
  await page.screenshot({ path: info.outputPath("desktop-welcome-hi.png"), animations: "disabled" });
  await main.getByRole("radio", { name: "English" }).click();
  await other.press("Enter");
  await add.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Connect OpenAI" });
  await expect(dialog).toContainText("This key can be used across workspaces.");
  await page.keyboard.press("Escape");
  await expect(add).toBeFocused();
  expect(fresh.ai.asked).toEqual([]);
  await add.press("Enter");
  const key = dialog.getByLabel("Key", { exact: true });
  await key.fill(KEYS.good);
  await key.press("Enter");
  await expect(main.locator("textarea[data-message]").first()).toBeVisible();
  expect(fresh.ai.asked).toHaveLength(1);
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
});

test("screen setup checks permission only on request and explains an occupied shortcut before connecting AI", async ({
  page,
  fresh,
}) => {
  const ws = await fresh.workspace("Paper shop");
  fresh.ai.asked = [];
  await desktopComputers(page, fresh, ws, []);
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, args?: { enabled?: boolean }) => {
            if (name === "screen_access") {
              sessionStorage.setItem("checked", "yes");
              return false;
            }
            if (name === "screen_shortcut") {
              if (args?.enabled) throw "conflict";
              return { enabled: false, combo: "alt+space" };
            }
            if (name === "select_screen") sessionStorage.setItem("captured", "yes");
            throw Error("unsupported");
          },
        },
      },
    });
  });
  await page.goto("http://tauri.localhost/");
  await page.getByText("Setup and privacy", { exact: true }).click();
  expect(await page.evaluate(() => sessionStorage.getItem("checked"))).toBeNull();
  await page.getByRole("button", { name: "Set up screen questions" }).click();
  const dialog = page.getByRole("dialog", { name: "Ask about screen" });
  await expect(dialog).toContainText("This Mac has not granted screen access.");
  await dialog.getByRole("switch", { name: "Ask about screen from any app" }).click();
  await expect(dialog.getByRole("alert")).toContainText("This shortcut is unavailable");
  await dialog.getByRole("button", { name: "Done" }).click();
  expect(await page.evaluate(() => sessionStorage.getItem("captured"))).toBeNull();
  expect(fresh.ai.asked).toHaveLength(0);
});
