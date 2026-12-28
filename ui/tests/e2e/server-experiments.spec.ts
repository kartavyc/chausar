import { createHash } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import type { Agent, Me, Pairing, ReviewStatus } from "../../src/contracts";
import { expect, KEYS, reviewModel, reviewProvider, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const experimentsPath = "/settings/servers?show=experiments";

async function pairDevice(stage: Stage, name: string, role: "member" | "viewer", ws: string) {
  const { code } = (await stage.call("devices.pair_start", {
    name,
    role,
    workspaces: [ws],
  })) as Pairing;
  const response = await fetch(stage.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  return ok.token;
}

async function expectNonOwnerBlocked(url: string, token: string, ws: string) {
  const api = caller(url, token);
  const me = (await api("people.me", {}, ws)) as Me;
  for (const op of [
    "agents.background_reviews",
    "agents.set_background_reviews",
    "agents.background_review_notice",
    "servers.experiments",
    "servers.set_experiments",
  ]) {
    expect(me.may ?? []).not.toContain(op);
  }
  const consentKey = `experiments.reviews.consent.${createHash("sha256").update(ws).digest("hex")}`;
  await expect(api("agents.background_reviews", {}, ws)).rejects.toThrow();
  await expect(api("agents.set_background_reviews", { previous: "" }, ws)).rejects.toThrow();
  await expect(api("agents.background_review_notice", { conversation_id: "c" }, ws)).rejects.toThrow();
  await expect(api("servers.experiments", {}, ws)).rejects.toThrow();
  await expect(
    api("servers.set_experiments", { previous: "", background_summaries: false, allow_ai_costs: false }, ws),
  ).rejects.toThrow();
  await expect(api("settings.get", { key: "experiments.background_summaries" }, ws)).rejects.toThrow();
  await expect(api("settings.get", { key: consentKey }, ws)).rejects.toThrow();
  await expect(api("settings.set", { key: consentKey, value: null }, ws)).rejects.toThrow();
}

test("background reviews are off and require a supported account and owner consent", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const ws = await fresh.workspace("Garden shop");
  await fresh.open(page, "/settings", ws);
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await search.fill("background reviews");
  await search.press("Enter");
  const group = page.getByRole("group", { name: "Background reviews" });
  await expect(group).toBeFocused();
  await expect(group.getByText("Background reviews are off.")).toBeVisible();
  await expect(group.getByLabel("Daily spending cap in US dollars")).toBeEmpty();
  await expect(group.getByRole("button", { name: "Allow background reviews" })).toBeDisabled();
  await expect(
    group.getByRole("checkbox", { name: "Send me an in-app notice when a follow-up suggestion is ready." }),
  ).not.toBeChecked();
});

test("a teammate cannot open or find background review settings", async ({ app, page }) => {
  const ws = await app.workspace("Members");
  const token = await pairDevice(app, "Assistant", "member", ws);
  await page.goto(app.url + experimentsPath + "#token=" + token);
  await expect(page.getByRole("alert")).toContainText("unavailable here");
  await expect(page.getByRole("group", { name: "Background reviews" })).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Search settings" }).fill("background reviews");
  await expect(page.getByText("No matching settings")).toBeVisible();
});

test("owner opt-in and opt-out persist across restarts while members keep no access or visibility", async ({
  reviewApp,
  page,
  browser,
}) => {
  const ws = await reviewApp.workspace("Garden shop");
  const other = await reviewApp.workspace("Book shop");
  const agents = (await reviewApp.call("agents.list", {}, ws)) as Agent[];
  const lead = agents.find((agent) => agent.lead)!;
  await reviewApp.call("agents.update", { id: lead.id, provider_id: reviewProvider, model: reviewModel }, ws);

  const memberToken = await pairDevice(reviewApp, "Shop member", "member", ws);
  const viewerToken = await pairDevice(reviewApp, "Shop viewer", "viewer", ws);
  await expectNonOwnerBlocked(reviewApp.url, memberToken, ws);
  await expectNonOwnerBlocked(reviewApp.url, viewerToken, ws);

  await reviewApp.open(page, "/settings", ws);
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await search.fill("background reviews");
  await search.press("Enter");
  const group = page.getByRole("group", { name: "Background reviews" });
  await expect(group).toBeFocused();
  await expect(group.getByText("Background reviews are off.")).toBeVisible();

  await group.getByRole("combobox", { name: "Primary agent for background reviews" }).click();
  await page.getByRole("option", { name: lead.name, exact: true }).click();
  await expect(group.getByText(`Account and model · Review fixture · ${reviewModel}`)).toBeVisible();

  const dailyCap = group.getByLabel("Daily spending cap in US dollars");
  const reserve = group.getByLabel("Plan capacity to keep free (%)");
  const consent = group.getByRole("checkbox", {
    name: "I allow background reviews with this account, model and budget.",
  });
  const notice = group.getByRole("checkbox", {
    name: "Send me an in-app notice when a follow-up suggestion is ready.",
  });
  const inChat = group.getByRole("checkbox", {
    name: "Post review suggestions as agent messages in chats where automatic suggestions are on.",
  });
  const allow = group.getByRole("button", { name: "Allow background reviews" });

  await dailyCap.fill("0.50");
  await reserve.fill("20");
  await expect(allow).toBeDisabled();
  await consent.check();
  await notice.check();
  await inChat.check();
  await expect(allow).toBeEnabled();
  await allow.click();

  await expect(group.getByText("Background reviews are on.")).toBeVisible();
  await expect(group.getByRole("button", { name: "Turn off background reviews" })).toBeVisible();

  // Opt-in stays workspace-scoped and emits no global settings event for experiments.*.
  const otherStatus = (await reviewApp.call("agents.background_reviews", {}, other)) as ReviewStatus;
  expect(otherStatus.agent_id).toBeNull();
  const db = new DatabaseSync(reviewApp.home + "/chausar.sqlite", { readOnly: true });
  try {
    const leaked = db
      .prepare("SELECT count(*) AS n FROM events WHERE topic='settings' AND entity_id LIKE 'experiments.%'")
      .get() as { n: number };
    expect(leaked.n).toBe(0);
  } finally {
    db.close();
  }

  // While opted in, paired members and viewers have neither API nor UI visibility.
  await expectNonOwnerBlocked(reviewApp.url, memberToken, ws);
  await expectNonOwnerBlocked(reviewApp.url, viewerToken, ws);
  const memberContext = await browser.newContext();
  try {
    const memberPage = await memberContext.newPage();
    await memberPage.goto(reviewApp.url + experimentsPath + "#token=" + memberToken);
    await expect(memberPage.getByRole("alert")).toContainText("unavailable here");
    await expect(memberPage.getByRole("group", { name: "Background reviews" })).toHaveCount(0);
    await expect(memberPage.getByText("Review fixture")).toHaveCount(0);
    await expect(memberPage.getByText("0.50")).toHaveCount(0);
    await memberPage.getByRole("searchbox", { name: "Search settings" }).fill("background reviews");
    await expect(memberPage.getByText("No matching settings")).toBeVisible();

    await memberPage.goto(reviewApp.url + "/#token=" + memberToken);
    await expect(memberPage.locator("main").first()).toBeVisible();
    await expect(memberPage.locator("[data-home-primary]")).toHaveCount(0);
  } finally {
    await memberContext.close();
  }

  // Restart #1: persisted opt-in survives engine restart and remains owner-only.
  await reviewApp.kill();
  await reviewApp.restart();
  await reviewApp.open(page, experimentsPath, ws);
  const afterOnRestart = page.getByRole("group", { name: "Background reviews" });
  await expect(afterOnRestart.getByText("Background reviews are on.")).toBeVisible();
  await expect(
    afterOnRestart.getByRole("combobox", { name: "Primary agent for background reviews" }),
  ).toContainText(lead.name);
  await expect(afterOnRestart.getByLabel("Daily spending cap in US dollars")).toHaveValue("0.50");
  await expect(afterOnRestart.getByLabel("Plan capacity to keep free (%)")).toHaveValue("20");
  await expect(
    afterOnRestart.getByRole("checkbox", {
      name: "Send me an in-app notice when a follow-up suggestion is ready.",
    }),
  ).toBeChecked();
  await expect(
    afterOnRestart.getByRole("checkbox", {
      name: "Post review suggestions as agent messages in chats where automatic suggestions are on.",
    }),
  ).toBeChecked();
  await expectNonOwnerBlocked(reviewApp.url, memberToken, ws);

  // Owner opts out and restarts again to verify persisted opt-out.
  await afterOnRestart.getByRole("button", { name: "Turn off background reviews" }).click();
  await expect(afterOnRestart.getByText("Background reviews are off.")).toBeVisible();
  await expect(afterOnRestart.getByLabel("Daily spending cap in US dollars")).toBeEmpty();
  await expect(afterOnRestart.getByLabel("Plan capacity to keep free (%)")).toHaveValue("0");
  await expect(afterOnRestart.getByRole("button", { name: "Turn off background reviews" })).toHaveCount(0);
  await expect(afterOnRestart.getByRole("button", { name: "Allow background reviews" })).toBeDisabled();
  await expect(
    afterOnRestart.getByRole("checkbox", {
      name: "Send me an in-app notice when a follow-up suggestion is ready.",
    }),
  ).not.toBeChecked();
  await expect(
    afterOnRestart.getByRole("checkbox", {
      name: "Post review suggestions as agent messages in chats where automatic suggestions are on.",
    }),
  ).not.toBeChecked();

  await reviewApp.kill();
  await reviewApp.restart();
  await reviewApp.open(page, experimentsPath, ws);
  const afterOffRestart = page.getByRole("group", { name: "Background reviews" });
  await expect(afterOffRestart.getByText("Background reviews are off.")).toBeVisible();
  await expect(afterOffRestart.getByLabel("Daily spending cap in US dollars")).toBeEmpty();
  await expect(afterOffRestart.getByRole("button", { name: "Turn off background reviews" })).toHaveCount(0);
  await expect(afterOffRestart.getByRole("button", { name: "Allow background reviews" })).toBeDisabled();
  const persistedOff = (await reviewApp.call("agents.background_reviews", {}, ws)) as ReviewStatus;
  expect(persistedOff.agent_id).toBeNull();
  expect(persistedOff.proactive_messages).toBe(false);
  expect(persistedOff.suggest_in_chat).toBe(false);
  await expectNonOwnerBlocked(reviewApp.url, memberToken, ws);
});

test("Hindi settings show background reviews only to the owner", async ({ app, page, browser }) => {
  const ws = await app.workspace("बगीचे की दुकान");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, experimentsPath, ws);
  const group = page.getByRole("group", { name: "बैकग्राउंड में समीक्षा" });
  await expect(group.getByText("बैकग्राउंड में समीक्षा बंद है।")).toBeVisible();
  await expect(group.getByLabel("अमेरिकी डॉलर में रोज़ के खर्च की सीमा")).toBeEmpty();
  await expect(group.getByRole("button", { name: "बैकग्राउंड में समीक्षा की अनुमति दें" })).toBeDisabled();

  const memberToken = await pairDevice(app, "सहायक", "member", ws);
  const memberContext = await browser.newContext();
  try {
    const memberPage = await memberContext.newPage();
    await memberPage.addInitScript(() =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
    );
    await memberPage.goto(app.url + experimentsPath + "#token=" + memberToken);
    await expect(memberPage.getByRole("alert")).toContainText("यह सेटिंग यहाँ उपलब्ध नहीं है।");
    await expect(memberPage.getByRole("group", { name: "बैकग्राउंड में समीक्षा" })).toHaveCount(0);
    await memberPage.getByRole("searchbox", { name: "सेटिंग्स खोजें" }).fill("समीक्षा");
    await expect(memberPage.getByText("कोई मिलती-जुलती सेटिंग नहीं मिली")).toBeVisible();
  } finally {
    await memberContext.close();
  }
});
