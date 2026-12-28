import { readFile } from "node:fs/promises";
import type { BrowserContext, Locator, Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const COPY = {
  en: {
    section: "Calendar subscription",
    summary: (workspace: string) =>
      `Anyone with this link on this computer can see routine names and times in ${workspace} for the next 30 days. Keep Chausar running for updates.`,
    create: "Create private link",
    show: "Show private link",
    dialog: "Private calendar link",
    about:
      "Paste this link into a calendar app on this computer. Cloud calendars cannot fetch it. Keep the link private.",
    copy: "Copy link",
    close: "Close",
    replace: "Replace link",
    replaceTitle: "Replace the calendar link?",
    replaceBody: "The old link will stop working. Subscribe again with the new link.",
    revoke: "Turn off subscription",
    revokeTitle: "Turn off this subscription?",
    revokeBody: "Calendars will stop receiving updates. Previously saved events may stay in your calendar.",
    cancel: "Cancel",
  },
  hi: {
    section: "कैलेंडर की सदस्यता",
    summary: (workspace: string) =>
      `इस कंप्यूटर पर जिसके पास भी यह लिंक है, वह ${workspace} में अगले 30 दिनों के नियमित कामों के नाम और समय देख सकता है। बदलाव पाने के लिए Chausar चालू रखें।`,
    create: "निजी लिंक बनाएँ",
    show: "निजी लिंक दिखाएँ",
    dialog: "कैलेंडर का निजी लिंक",
    about: "इस कंप्यूटर के कैलेंडर ऐप में यह लिंक पेस्ट करें। क्लाउड कैलेंडर इसे नहीं खोल सकते। लिंक निजी रखें।",
    copy: "लिंक कॉपी करें",
    close: "बंद करें",
    replace: "लिंक बदलें",
    replaceTitle: "कैलेंडर का लिंक बदलें?",
    replaceBody: "पुराना लिंक काम करना बंद कर देगा। नए लिंक से फिर सदस्यता लें।",
    revoke: "सदस्यता बंद करें",
    revokeTitle: "यह सदस्यता बंद करें?",
    revokeBody: "कैलेंडर में आगे के बदलाव नहीं दिखेंगे। पहले से सहेजे गए कार्यक्रम आपके कैलेंडर में रह सकते हैं।",
    cancel: "रद्द करें",
  },
} as const;

type Copy = (typeof COPY)[keyof typeof COPY];

function expectLoopbackCalendarUrl(raw: string, baseUrl: string): string {
  const parsed = new URL(raw);
  const base = new URL(baseUrl);
  expect(parsed.origin).toBe(base.origin);
  expect(parsed.hostname).toBe("127.0.0.1");
  expect(parsed.pathname).toMatch(/^\/api\/routine-calendar\/[0-9a-f]+\/[0-9a-f]{64}\.ics$/);
  expect(parsed.search).toBe("");
  return parsed.toString();
}

async function revealCalendarUrl(page: Page, section: Locator, copy: Copy, baseUrl: string): Promise<string> {
  await section.getByRole("button", { name: copy.show, exact: true }).click();
  const dialog = page.getByRole("dialog", { name: copy.dialog });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText(copy.about, { exact: true })).toBeVisible();
  const field = dialog.getByRole("textbox", { name: copy.dialog });
  await expect(field).toHaveAttribute("readonly", "");
  await expect(dialog.getByRole("button", { name: copy.copy, exact: true })).toBeVisible();
  const url = expectLoopbackCalendarUrl(await field.inputValue(), baseUrl);
  await dialog.getByRole("button", { name: copy.close, exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(section).not.toContainText(url);
  return url;
}

async function fetchCalendar(context: BrowserContext, url: string, baseUrl: string): Promise<string> {
  const safeUrl = expectLoopbackCalendarUrl(url, baseUrl);
  const response = await context.request.get(safeUrl);
  expect(response.status()).toBe(200);
  expect(response.headers()["content-type"]).toBe("text/calendar; charset=utf-8");
  expect(response.headers()["cache-control"]).toBe("no-store");
  return (await response.text()).replace(/\r\n /g, "");
}

async function confirmReplace(page: Page, section: Locator, copy: Copy): Promise<void> {
  const beforeReplace = await section.elementHandle();
  if (!beforeReplace) throw new Error("Expected calendar subscription section to be attached");
  try {
    await section.getByRole("button", { name: copy.replace, exact: true }).click();
    const dialog = page.getByRole("dialog", { name: copy.replaceTitle });
    await expect(dialog.getByText(copy.replaceBody, { exact: true })).toBeVisible();
    await dialog.getByRole("button", { name: copy.replace, exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await expect.poll(() => beforeReplace.evaluate((el) => el.isConnected)).toBe(false);
    await expect(section.getByRole("button", { name: copy.show, exact: true })).toBeVisible();
  } finally {
    await beforeReplace.dispose();
  }
}

test("weekly calendar download includes future times but no private task instructions", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Weekly calendar");
  await app.call(
    "routines.save",
    {
      title: "Daily review",
      schedule: { cron: "0 9 * * *" },
      do: { op: "objects.query", input: { type: "customer", search: "Private phrase" } },
    },
    ws,
  );
  await app.open(page, "/routines?show=next", ws);
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download calendar" }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("chausar-week.ics");
  const text = await readFile(await file.path(), "utf8");
  expect(text).toContain("SUMMARY:Daily review");
  expect(text).not.toContain("Private phrase");
  expect(text).not.toContain("objects.query");
  expect(text).toMatch(/DTSTART:\d{8}T\d{6}Z/);
});

test("private calendar subscription creates, reveals, replaces, and revokes a loopback feed without leaking prompts", async ({
  app,
  page,
  context,
}) => {
  const copy = COPY.en;
  const workspaceName = "Calendar subscription";
  const ws = await app.workspace(workspaceName);
  const otherWs = await app.workspace("Other calendar");
  await app.call(
    "routines.save",
    {
      title: "Morning check-in",
      schedule: { cron: "0 9 * * *" },
      do: { prompt: "Private prompt instructions never for calendar" },
    },
    ws,
  );
  await app.call(
    "routines.save",
    {
      title: "Customer follow-up",
      schedule: { cron: "30 10 * * *" },
      do: { op: "objects.query", input: { type: "customer", search: "Confidential filter term" } },
    },
    ws,
  );
  await app.call(
    "routines.save",
    {
      title: "Other workspace routine",
      schedule: { cron: "0 11 * * *" },
      do: { prompt: "Other workspace secret prompt" },
    },
    otherWs,
  );

  await app.open(page, "/routines?show=week", ws);
  const section = page.getByRole("region", { name: copy.section });
  await expect(section.getByRole("heading", { name: copy.section, exact: true })).toBeVisible();
  await expect(section.getByText(copy.summary(workspaceName), { exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.create, exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.show, exact: true })).toHaveCount(0);

  await section.getByRole("button", { name: copy.create, exact: true }).click();
  await expect(section.getByRole("button", { name: copy.show, exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.replace, exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.revoke, exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.create, exact: true })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(section).not.toContainText("/api/routine-calendar/");

  const firstUrl = await revealCalendarUrl(page, section, copy, app.url);
  const initialFeed = await fetchCalendar(context, firstUrl, app.url);
  expect(initialFeed).toContain("BEGIN:VCALENDAR");
  expect(initialFeed).toContain("REFRESH-INTERVAL;VALUE=DURATION:PT15M");
  expect(initialFeed).toContain("SUMMARY:Morning check-in");
  expect(initialFeed).toContain("SUMMARY:Customer follow-up");
  expect(initialFeed).toMatch(/DTSTART:\d{8}T\d{6}Z/);
  expect(initialFeed).toContain("DURATION:PT15M");
  expect(initialFeed).toContain("END:VCALENDAR");
  expect(initialFeed).not.toContain("Private prompt instructions");
  expect(initialFeed).not.toContain("Confidential filter term");
  expect(initialFeed).not.toContain("objects.query");
  expect(initialFeed).not.toContain("Other workspace routine");
  expect(initialFeed).not.toContain("Other workspace secret prompt");

  // Browser cross-origin headers and wrong tokens are rejected on the loopback endpoint.
  expect((await context.request.get(firstUrl, { headers: { origin: "null" } })).status()).toBe(403);
  const tamperedUrl = firstUrl.replace(
    /\/([0-9a-f])([0-9a-f]{63})\.ics$/,
    (_, first: string, rest: string) => `/${first === "0" ? "1" : "0"}${rest}.ics`,
  );
  expect(tamperedUrl).not.toBe(firstUrl);
  expect((await context.request.get(tamperedUrl)).status()).toBe(404);

  // Cancelling replacement keeps the current subscription link active.
  await section.getByRole("button", { name: copy.replace, exact: true }).click();
  const cancelledReplace = page.getByRole("dialog", { name: copy.replaceTitle });
  await expect(cancelledReplace.getByText(copy.replaceBody, { exact: true })).toBeVisible();
  await cancelledReplace.getByRole("button", { name: copy.cancel, exact: true }).click();
  await expect(cancelledReplace).toHaveCount(0);
  expect((await context.request.get(firstUrl)).status()).toBe(200);

  // Confirming replacement invalidates the stale link and issues a new loopback link.
  await confirmReplace(page, section, copy);
  expect((await context.request.get(firstUrl)).status()).toBe(404);

  const secondUrl = await revealCalendarUrl(page, section, copy, app.url);
  expect(secondUrl).not.toBe(firstUrl);
  const replacedFeed = await fetchCalendar(context, secondUrl, app.url);
  expect(replacedFeed).toContain("SUMMARY:Morning check-in");
  expect(replacedFeed).not.toContain("Private prompt instructions");

  // Turning off the subscription revokes the active link and restores the create control.
  await section.getByRole("button", { name: copy.revoke, exact: true }).click();
  const revokeDialog = page.getByRole("dialog", { name: copy.revokeTitle });
  await expect(revokeDialog.getByText(copy.revokeBody, { exact: true })).toBeVisible();
  await revokeDialog.getByRole("button", { name: copy.revoke, exact: true }).click();
  await expect(revokeDialog).toHaveCount(0);
  await expect(section.getByRole("button", { name: copy.create, exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.show, exact: true })).toHaveCount(0);
  await expect(section.getByRole("button", { name: copy.replace, exact: true })).toHaveCount(0);
  await expect(section.getByRole("button", { name: copy.revoke, exact: true })).toHaveCount(0);
  expect((await context.request.get(secondUrl)).status()).toBe(404);
  expect((await context.request.get(firstUrl)).status()).toBe(404);
});

test("private calendar subscription controls and dialogs work in Hindi", async ({ app, page, context }) => {
  const copy = COPY.hi;
  const workspaceName = "नियमित कैलेंडर";
  const ws = await app.workspace(workspaceName);
  await app.call(
    "routines.save",
    {
      title: "सुबह की समीक्षा",
      schedule: { cron: "0 9 * * *" },
      do: { prompt: "गोपनीय निर्देश कैलेंडर में न जाएँ" },
    },
    ws,
  );
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));

  await app.open(page, "/routines?show=week", ws);
  const section = page.getByRole("region", { name: copy.section });
  await expect(section.getByRole("heading", { name: copy.section, exact: true })).toBeVisible();
  await expect(section.getByText(copy.summary(workspaceName), { exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.create, exact: true })).toBeVisible();

  await section.getByRole("button", { name: copy.create, exact: true }).click();
  await expect(section.getByRole("button", { name: copy.show, exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.replace, exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: copy.revoke, exact: true })).toBeVisible();

  const firstUrl = await revealCalendarUrl(page, section, copy, app.url);
  const feed = await fetchCalendar(context, firstUrl, app.url);
  expect(feed).toContain("SUMMARY:सुबह की समीक्षा");
  expect(feed).toMatch(/DTSTART:\d{8}T\d{6}Z/);
  expect(feed).not.toContain("गोपनीय निर्देश");

  await confirmReplace(page, section, copy);
  expect((await context.request.get(firstUrl)).status()).toBe(404);

  const secondUrl = await revealCalendarUrl(page, section, copy, app.url);
  expect(secondUrl).not.toBe(firstUrl);
  expect(await fetchCalendar(context, secondUrl, app.url)).toContain("SUMMARY:सुबह की समीक्षा");

  await section.getByRole("button", { name: copy.revoke, exact: true }).click();
  const revokeDialog = page.getByRole("dialog", { name: copy.revokeTitle });
  await expect(revokeDialog.getByText(copy.revokeBody, { exact: true })).toBeVisible();
  await revokeDialog.getByRole("button", { name: copy.revoke, exact: true }).click();
  await expect(revokeDialog).toHaveCount(0);
  await expect(section.getByRole("button", { name: copy.create, exact: true })).toBeVisible();
  expect((await context.request.get(secondUrl)).status()).toBe(404);
});
