import type { Locator, Page } from "@playwright/test";
import type { Agent, ServerGuidance } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { inWords } from "./earning-story";
import { expect, KEYS, test } from "./fixtures";

type Language = "en" | "hi";
type Panel = {
  query: [string, string];
  path: string;
  exercise: () => Promise<void>;
};

// Start every visit at the settings index. Test what Enter actually opens,
// including the route back, rather than navigating directly to a known URL.
async function visit(page: Page, language: Language, panel: Panel) {
  const query = panel.query[language === "hi" ? 1 : 0];
  const search = page.getByRole("searchbox", { name: language === "hi" ? "सेटिंग्स खोजें" : "Search settings" });
  await test.step(query, async () => {
    await search.fill(query);
    const first = page.getByRole("search").getByRole("list").getByRole("button").first();
    await expect(first).toBeVisible();
    await search.press("ArrowDown");
    await expect(first).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL((url) => url.pathname + url.search === panel.path);
    if (panel.path.startsWith("/settings/")) {
      const row = new URL(page.url()).searchParams.get("show");
      const target = page.locator(row ? "#setting-" + row : "#settings-section");
      await expect(target).toBeFocused();
      await expect(target).toBeInViewport();
    }
    await panel.exercise();
    await page.goBack();
    await expect(page).toHaveURL((url) => url.pathname === "/settings" && !url.search);
    await expect(search).toHaveValue("");
  });
}

async function panels(page: Page, language: Language, shop: string): Promise<Panel[]> {
  const t = await inWords(language);
  const button = (name: string, within: Page | Locator = page) =>
    within.getByRole("button", { name: t(name), exact: true });
  const dialog = async (opener: Locator, title: string, check: (box: Locator) => Promise<void>) => {
    await opener.click();
    const box = page.getByRole("dialog", { name: t(title), exact: true });
    await expect(box).toBeVisible();
    await check(box);
    await page.keyboard.press("Escape");
    await expect(box).toBeHidden();
  };
  const edit = async (field: Locator, value = "Paper and ink") => {
    await field.fill(value);
    await expect(field).toHaveValue(value);
  };
  const chooseFile = async (opener: Locator) => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), opener.click()]);
    expect(chooser.isMultiple()).toBe(false);
    await chooser.setFiles([]);
  };
  const connections = () => page.getByRole("searchbox", { name: t("What do you want to do?") });
  return [
    {
      query: ["general", "सामान्य"],
      path: "/settings/workspace",
      exercise: async () => {
        const name = page.getByRole("textbox", { name: t("Name"), exact: true });
        await expect(name).toHaveValue(shop);
        await expect(name).toBeEditable();
        await name.focus();
        await expect(name).toBeFocused();
      },
    },
    {
      query: ["providers", "एआई प्रदाता"],
      path: "/settings/ai",
      exercise: () =>
        dialog(button("Add your own"), "Add your own AI", (box) =>
          edit(box.getByRole("textbox", { name: t("Name"), exact: true })),
        ),
    },
    {
      query: ["default personality", "डिफ़ॉल्ट व्यक्तित्व"],
      path: "/settings/servers?show=server-guidance",
      exercise: () =>
        dialog(button("Edit server instructions and style"), "Server instructions and style", (box) =>
          edit(box.getByRole("textbox", { name: t("Server reply style"), exact: true })),
        ),
    },
    {
      query: ["agents", "एजेंट"],
      path: "/agents",
      exercise: () =>
        dialog(
          page.getByRole("button", { name: t("Defaults for new agents") }),
          "Defaults for new agents",
          async (box) => {
            const review = box.getByRole("switch", { name: t("Review the plan") });
            const before = await review.isChecked();
            await review.click();
            await expect(review).toBeChecked({ checked: !before });
          },
        ),
    },
    {
      query: ["memory", "मेमोरी"],
      path: "/agents/known",
      exercise: () => edit(page.getByRole("searchbox", { name: t("Search what they know") })),
    },
    {
      query: ["vault", "तिजोरी"],
      path: "/connections",
      exercise: async () => {
        await edit(connections(), "Gmail");
        await expect(page.getByText("Gmail", { exact: true }).first()).toBeVisible();
      },
    },
    {
      query: ["browser profiles", "ब्राउज़र प्रोफ़ाइल"],
      path: "/settings/browser",
      exercise: () =>
        dialog(button("New profile"), "New profile", (box) =>
          edit(box.getByRole("textbox", { name: t("Name"), exact: true })),
        ),
    },
    {
      query: ["routines", "नियमित काम"],
      path: "/settings/routines",
      exercise: async () => {
        const all = page.getByRole("radio", { name: t("All workspaces"), exact: true });
        await all.click();
        await expect(all).toBeChecked();
        await edit(page.getByRole("searchbox", { name: t("Find routines") }), shop);
      },
    },
    {
      query: ["reminders", "रिमाइंडर"],
      path: "/settings/calendar-reminders",
      exercise: async () => {
        await page.getByRole("link", { name: t("Connect Google Calendar or Outlook") }).click();
        await expect(connections()).toBeEditable();
        await page.goBack();
        await expect(page).toHaveURL(/\/settings\/calendar-reminders$/);
      },
    },
    {
      query: ["sites", "साइटें"],
      path: "/websites",
      exercise: () =>
        dialog(button("New website").first(), "New website", (box) =>
          edit(box.getByRole("textbox", { name: t("Business name") })),
        ),
    },
    {
      query: ["users", "उपयोगकर्ता"],
      path: "/settings/devices?show=paired-devices",
      exercise: () =>
        dialog(button("Add a device"), "Add a device", async (box) => {
          await expect(button("Make a code", box)).toBeVisible();
        }),
    },
    {
      query: ["roles", "भूमिकाएँ"],
      path: "/settings/devices?show=custom-roles",
      exercise: () =>
        dialog(button("Create custom role"), "Create custom role", (box) =>
          edit(box.getByRole("textbox", { name: t("Role name") })),
        ),
    },
    {
      query: ["audit", "ऑडिट"],
      path: "/settings/devices?show=access-history",
      exercise: () =>
        dialog(button("Access history"), "Access history", async (box) => {
          await edit(box.getByRole("searchbox", { name: t("Search access history") }), shop);
        }),
    },
    {
      query: ["storage", "स्टोरेज"],
      path: "/settings/servers?show=server-storage",
      exercise: async () => {
        const storage = page.locator("#setting-server-storage");
        await expect(storage.getByText(shop, { exact: true })).toBeVisible();
        await storage.getByRole("combobox", { name: t("Agent files") }).click();
        await page.getByRole("option", { name: "Paper assistant", exact: true }).click();
        await expect(storage.getByText("price.txt", { exact: true })).toBeVisible();
      },
    },
    {
      query: ["Google apps", "गूगल ऐप्स"],
      path: "/settings/google-apps",
      exercise: async () => {
        await button("Gmail", page.getByRole("list", { name: t("Google apps") })).click();
        await expect(page.getByRole("heading", { name: "Gmail", exact: true })).toBeVisible();
        await page.goBack();
        await expect(page).toHaveURL(/\/settings\/google-apps$/);
      },
    },
    {
      query: ["desktop", "डेस्कटॉप"],
      path: "/settings/this-device",
      exercise: async () => {
        const dark = page.getByRole("radio", { name: t("Dark"), exact: true });
        await dark.click();
        await expect(dark).toBeChecked();
      },
    },
    {
      query: ["updates", "अपडेट"],
      path: "/settings/this-device?show=app-updates",
      exercise: async () => {
        const updates = page.locator("#setting-app-updates");
        await button("Check for updates", updates).click();
        await expect(updates.getByText(t("Chausar is up to date."))).toBeVisible();
      },
    },
    {
      query: ["import", "आयात"],
      path: "/settings/data?show=import-workspace",
      exercise: () => chooseFile(button("Choose the file", page.locator("#setting-import-workspace"))),
    },
    {
      query: ["OpenBot", "एजेंट आयात"],
      path: "/agents",
      exercise: () =>
        dialog(button("Import or export agents"), "Import or export agents", (box) =>
          chooseFile(button("Choose agent file", box)),
        ),
    },
    {
      query: ["transfer", "ट्रांसफर"],
      path: "/settings/data?show=instance-transfer",
      exercise: async () => {
        const language = page.getByRole("checkbox", { name: t("Include the server’s browser language") });
        await language.check();
        await expect(language).toBeChecked();
        await chooseFile(button("Choose ZIP"));
      },
    },
    {
      query: ["experimental", "प्रयोगात्मक"],
      path: "/settings/servers?show=experiments",
      exercise: () => edit(page.getByLabel(t("Daily spending cap in US dollars")), "1.25"),
    },
  ];
}

for (const [language, width] of [
  ["en", 1280],
  ["hi", 390],
] as const) {
  test(`server panels open from search and return to Settings · ${language} · ${width}`, async ({
    app,
    page,
  }) => {
    test.setTimeout(120_000);
    const shop = "Paper studio";
    const ws = await app.workspace(shop);
    const agent = (await app.call("agents.create", { name: "Paper assistant" }, ws)) as Agent;
    await app.call("files.write", { path: agent.dir + "/price.txt", text: "Sample" }, ws);
    await page.setViewportSize({ width, height: 844 });
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
      // Only the update bridge is simulated. No installation or release network.
      Object.assign(window, {
        __TAURI__: {
          core: {
            invoke: async (name: string, input?: { action: string }) => {
              if (name !== "desktop_update" || !["status", "check"].includes(input?.action ?? ""))
                throw new Error("unsupported");
              return {
                current: "1.0.0",
                enabled: true,
                available: null,
                prepared: null,
                restart_later: false,
              };
            },
          },
        },
      });
    }, language);
    await app.open(page, "/settings", ws);
    await expect(page.locator("html")).toHaveAttribute("lang", language);
    for (const panel of await panels(page, language, shop)) await visit(page, language, panel);
  });
}

test("a search, a related screen and Back keep the selected server and its workspace", async ({
  app: local,
  second: remote,
  page,
}) => {
  const here = await local.workspace("Home shop");
  const there = await remote.workspace("Print shop");
  await remote.call("providers.connect", { id: "openai", key: KEYS.good });
  const id = new URL(remote.url).host;
  const name = "Print shop server";
  const guidance = async () => (await remote.call("agents.server_guidance", {}, there)) as ServerGuidance;
  const initial = await guidance();
  await remote.call(
    "agents.set_server_guidance",
    {
      revision: initial.revision,
      shared: { instructions: "", personality: "Use short sentences." },
    },
    there,
  );
  await desktopComputers(page, local, here, [{ id, name, url: remote.url, token: remote.token }]);
  await page.addInitScript(
    ([host, workspace]) => {
      sessionStorage.setItem("chausar.window-workspace." + host, workspace);
    },
    [id, there] as const,
  );
  await page.goto("http://tauri.localhost/settings");
  const rail = page.getByRole("navigation", { name: "Computers", exact: true });
  const selected = rail.getByRole("button", { name: id, exact: true });
  await selected.click();
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  const nav = page.getByRole("navigation", { name: "Settings", exact: true });
  await expect(nav).toContainText(name);
  await visit(page, "en", {
    query: ["default personality", "डिफ़ॉल्ट व्यक्तित्व"],
    path: "/settings/servers?show=server-guidance",
    exercise: async () => {
      await page.getByRole("button", { name: "Edit server instructions and style" }).click();
      const dialog = page.getByRole("dialog", { name: "Server instructions and style" });
      await expect(dialog.getByRole("textbox", { name: "Server reply style" })).toHaveValue(
        "Use short sentences.",
      );
      await dialog.getByRole("button", { name: "Cancel" }).click();
    },
  });
  await nav.getByRole("button", { name: "AI and plans" }).press("Enter");
  await nav.getByRole("link", { name: "What your agents know" }).press("Enter");
  await expect(page.getByRole("searchbox", { name: "Search what they know" })).toBeVisible();
  await page.goBack();
  await expect(selected).toHaveAttribute("aria-pressed", "true");
  await expect(nav).toContainText(name);
  await nav.getByRole("link", { name: "Workspace", exact: true }).click();
  await expect(page.getByRole("textbox", { name: "Name", exact: true })).toHaveValue("Print shop");
});

test("the local owner's vault waits for a browser profile and stays locked", async ({ app, page }) => {
  const ws = await app.workspace("Workshop");
  await app.call("browser.profile_create", { name: "Paper orders" }, ws);
  await app.call("browser.profile_create", { name: "Stock checks" }, ws);
  await desktopComputers(page, app, ws, []);
  await page.addInitScript(() => {
    Object.assign(window, {
      __TAURI__: {
        webview: { getCurrentWebview: () => ({ label: "main" }) },
        window: { getCurrentWindow: () => ({ label: "main" }) },
        event: { listen: async () => () => {} },
        core: {
          invoke: async (name: string) => {
            if (name === "saved_signins") sessionStorage.setItem("unexpected-vault-call", "yes");
            throw new Error("unsupported");
          },
        },
      },
    });
  });
  await page.goto("http://tauri.localhost/settings");
  const nav = page.getByRole("navigation", { name: "Settings", exact: true });
  await nav.getByRole("button", { name: "Privacy and access" }).click();
  await expect(nav.getByRole("link", { name: "Saved sign-ins and contacts" })).toBeVisible();
  await visit(page, "en", {
    query: ["vault", "तिजोरी"],
    path: "/settings/vault",
    exercise: async () => {
      const select = page.getByRole("combobox", { name: "Browser profile" });
      const button = (name: string) => page.getByRole("button", { name, exact: true });
      await expect(button("Saved sign-ins")).toHaveCount(0);
      await select.click();
      await page.getByRole("option", { name: "Paper orders" }).click();
      await button("Saved sign-ins").click();
      await expect(button("Unlock saved sign-ins")).toBeEnabled();
      await select.click();
      await page.getByRole("option", { name: "Stock checks" }).click();
      await expect(button("Unlock saved sign-ins")).toHaveCount(0);
      await button("Contact profiles").click();
      await expect(button("Unlock contact profiles")).toBeEnabled();
    },
  });
  expect(await page.evaluate(() => sessionStorage.getItem("unexpected-vault-call"))).toBeNull();
});
