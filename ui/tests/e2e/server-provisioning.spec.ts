import type { Page } from "@playwright/test";
import type { Workspace } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, KEYS, test, type Stage } from "./fixtures";

const setting = { key: "server.provisioning" };
const path = "http://tauri.localhost/settings/provisioning";
const list = async (app: Stage) => (await app.call("workspaces.list")) as Workspace[];
const configured = { currency: "USD", timezone: "Europe/Paris", language: "hi" };
const builtIn = { currency: "INR", timezone: "Asia/Kolkata", language: "en" };

async function open(page: Page, app: Stage, language = "en") {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const id = await app.workspace("Paper studio");
  await desktopComputers(page, app, id, []);
  await page.addInitScript(
    (value) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: value })),
    language,
  );
  await page.goto(path);
  return id;
}

const copy = {
  en: {
    title: "New workspace defaults and limits",
    currency: "Default currency",
    timezone: "Default time zone",
    language: "Default language",
    accounts: "Maximum verified email accounts",
    workspaces: "Maximum workspaces",
    review: "Review settings",
    dialog: "Review server settings",
    save: "Save",
    edit: "Edit",
    menu: "Workspace: Paper studio",
    new: "New workspace",
    name: "Name",
    create: "Create",
    cancel: "Cancel",
    capped: "This server has reached its workspace limit.",
    recovery: "Ask the server owner to raise the workspace limit.",
  },
  hi: {
    title: "नए कार्यक्षेत्रों की डिफ़ॉल्ट सेटिंग और सीमाएँ",
    currency: "डिफ़ॉल्ट मुद्रा",
    timezone: "डिफ़ॉल्ट समय क्षेत्र",
    language: "डिफ़ॉल्ट भाषा",
    accounts: "सत्यापित ईमेल खातों की अधिकतम संख्या",
    workspaces: "कार्यक्षेत्रों की अधिकतम संख्या",
    review: "सेटिंग की समीक्षा करें",
    dialog: "सर्वर की सेटिंग की समीक्षा करें",
    save: "सहेजें",
    edit: "बदलें",
    menu: "कार्यक्षेत्र: Paper studio",
    new: "नया कार्यक्षेत्र",
    name: "नाम",
    create: "बनाएँ",
    cancel: "रद्द करें",
    capped: "इस सर्वर पर कार्यक्षेत्रों की सीमा पूरी हो गई है।",
    recovery: "सर्वर के मालिक से कार्यक्षेत्रों की सीमा बढ़ाने को कहें।",
  },
};

for (const locale of ["en", "hi"] as const) {
  test(`desktop owner reviews server defaults, recovers from a full server and creates a workspace in ${locale}`, async ({
    fresh: app,
    page,
  }) => {
    const words = copy[locale];
    const old = await open(page, app, locale);
    const count = (await list(app)).length;
    const settings = page.getByRole("region", { name: words.title });
    const currency = settings.getByRole("textbox", { name: words.currency });
    const timezone = settings.getByRole("textbox", { name: words.timezone });
    const language = settings.getByRole("combobox", { name: words.language });
    const accounts = settings.getByRole("textbox", { name: words.accounts });
    const workspaces = settings.getByRole("textbox", { name: words.workspaces });
    const review = settings.getByRole("button", { name: words.review });
    const dialog = page.getByRole("dialog", { name: words.dialog });
    const save = async () => {
      await review.click();
      await dialog.getByRole("button", { name: words.save, exact: true }).click();
      await expect(dialog).toBeHidden();
    };
    const submitNewWorkspace = async () => {
      await page.getByRole("button", { name: words.menu, exact: true }).click();
      await page.getByRole("menuitem", { name: words.new, exact: true }).click();
      const creation = page.getByRole("dialog", { name: words.new });
      await creation.getByRole("textbox", { name: words.name, exact: true }).fill("Print studio");
      await creation.getByRole("button", { name: words.create, exact: true }).click();
      return creation;
    };

    await expect(currency).toHaveValue(builtIn.currency);
    await expect(timezone).toHaveValue(builtIn.timezone);
    await expect(language).toHaveText("English");
    await expect(accounts).toHaveValue("");
    await expect(workspaces).toHaveValue("");
    await currency.fill(" usd ");
    await timezone.fill(configured.timezone);
    await language.click();
    await page.getByRole("option", { name: "हिन्दी", exact: true }).click();
    await accounts.fill("0");
    await workspaces.fill("0");
    await expect(review).toBeDisabled();
    await workspaces.fill(String(count));
    await review.click();
    await expect(dialog.getByText("USD", { exact: true })).toBeVisible();
    await expect(dialog.getByText(configured.timezone, { exact: true })).toBeVisible();
    await expect(dialog.getByText("हिन्दी", { exact: true })).toBeVisible();
    await expect(dialog.getByText("0", { exact: true })).toBeVisible();
    await dialog.getByRole("button", { name: words.edit, exact: true }).click();
    expect(await app.call("settings.get", setting)).toBeNull();
    await save();

    expect(await app.call("settings.get", setting)).toEqual({
      workspace_defaults: configured,
      max_email_accounts: 0,
      max_workspaces: count,
    });
    await page.reload();
    await expect(currency).toHaveValue("USD");
    await expect(workspaces).toHaveValue(String(count));
    const creation = await submitNewWorkspace();
    await expect(page.getByText(words.capped, { exact: true })).toBeVisible();
    await expect(page.getByText(words.recovery, { exact: true })).toBeVisible();
    expect(await list(app)).toHaveLength(count);
    await creation.getByRole("button", { name: words.cancel, exact: true }).click();

    await workspaces.clear();
    await save();
    expect(await app.call("settings.get", setting)).toEqual({
      workspace_defaults: configured,
      max_email_accounts: 0,
    });
    await expect(await submitNewWorkspace()).toBeHidden();
    const after = await list(app);
    expect(after.find((w) => w.name === "Print studio")).toMatchObject(configured);
    expect(after.find((w) => w.id === old)).toMatchObject(builtIn);

    await page.goto(path);
    await currency.clear();
    await timezone.clear();
    await language.click();
    await page.getByRole("option", { name: "English", exact: true }).click();
    await accounts.clear();
    await save();
    expect(await app.call("settings.get", setting)).toBeNull();
    await expect(currency).toHaveValue(builtIn.currency);
    expect(await app.call("workspaces.create", { name: "New desk", kind: "personal" })).toMatchObject(
      builtIn,
    );
  });
}

test("a changed setting blocks a pending review until the owner loads the current values", async ({
  fresh: app,
  page,
}) => {
  await open(page, app);
  const words = copy.en;
  const currency = page.getByRole("textbox", { name: words.currency });
  const review = page.getByRole("button", { name: words.review });
  const dialog = page.getByRole("dialog", { name: words.dialog });
  const save = dialog.getByRole("button", { name: words.save, exact: true });

  await currency.fill("EUR");
  await review.click();
  const other = { max_email_accounts: 0, workspace_defaults: { currency: "CAD" } };
  await app.call("settings.set", { ...setting, value: other });
  await expect(save).toBeDisabled();
  await dialog.getByRole("button", { name: "Load saved settings" }).click();
  await expect(currency).toHaveValue("CAD");
  expect(await app.call("settings.get", setting)).toEqual(other);

  await currency.fill("EUR");
  await review.click();
  await save.click();
  await expect(dialog).toBeHidden();
  expect(await app.call("settings.get", setting)).toEqual({
    ...other,
    workspace_defaults: { currency: "EUR" },
  });
});
