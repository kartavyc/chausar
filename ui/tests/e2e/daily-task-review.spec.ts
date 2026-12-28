import type { Agent, RoutineRow } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const copy = {
  en: {
    card: "Check-ins",
    add: "Add check-in",
    dialog: "Schedule a check-in with Mira",
    review: "Review stale open tasks daily",
    scope:
      "Review open Work tasks assigned to this agent after 12 hours without changes. Private notes stay out. The check skips a run if the agent is busy and uses AI only when there is work to review. The agent has no tools for this review.",
    brief: "What should Mira check?",
    cancel: "Cancel",
    schedule: "Schedule check-in",
    title: "Mira’s daily task review",
    details: "Details and history",
    panel: "Details",
    change: "Change",
    edit: "Change the routine",
    what: "What to do",
    who: "Who",
    every: "Every day",
    quiet: "Only tell me when there is something to say",
    missed: "If Chausar was off at that time",
    save: "Save",
    pause: "Pause check-in",
    paused: "Paused",
  },
  hi: {
    card: "नियमित जाँच",
    add: "जाँच जोड़ें",
    dialog: "Mira की जाँच का समय तय करें",
    review: "काफ़ी समय से खुले कामों की रोज़ समीक्षा करें",
    scope:
      "इस एजेंट को सौंपे गए खुले कामों में 12 घंटे तक कोई बदलाव न होने पर उनकी समीक्षा करें। निजी नोट शामिल नहीं होते। एजेंट के व्यस्त होने पर उस बार की जाँच छोड़ दी जाती है। समीक्षा के लिए काम मिलने पर ही AI का इस्तेमाल होता है। इस समीक्षा के लिए एजेंट के पास कोई टूल नहीं होता।",
    brief: "Mira क्या जाँचे?",
    cancel: "रद्द करें",
    schedule: "जाँच का समय तय करें",
    title: "Mira की रोज़ की कार्य समीक्षा",
    details: "जानकारी और पुरानी जाँच",
    panel: "विवरण",
    change: "बदलें",
    edit: "नियमित काम बदलें",
    what: "क्या करना है",
    who: "कौन",
    every: "हर दिन",
    quiet: "मुझे तभी बताए जब बताने लायक कुछ हो",
    missed: "अगर उस समय Chausar बंद था",
    save: "सहेजें",
    pause: "जाँच रोकें",
    paused: "रुका है",
  },
} as const;

for (const language of ["en", "hi"] as const) {
  test(`daily task review is explicit, scoped and stays paused after restart (${language})`, async ({
    fresh,
    page,
  }) => {
    const w = copy[language];
    const ws = await fresh.workspace(`Review studio ${language}`);
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
    // Model listings are allowed. Scheduling a review must not start a model turn.
    fresh.ai.asked = [];
    const agent = (await fresh.call("agents.create", { name: "Mira", provider_id: "openai" }, ws)) as Agent;
    const other = (await fresh.call("agents.create", { name: "Adi" }, ws)) as Agent;
    await fresh.call(
      "routines.save",
      {
        title: "Other agent work",
        schedule: { cron: "5 16 * * *" },
        do: { agent_id: other.id, prompt: "Review inventory" },
      },
      ws,
    );
    const read = async () => (await fresh.call("routines.list", {}, ws)) as RoutineRow[];
    await page.addInitScript(
      (lang) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: lang })),
      language,
    );
    const path = `/agents/${agent.id}`;
    await fresh.open(page, path, ws);
    const card = page.getByRole("region", { name: w.card });
    await expect(card.getByText("Other agent work")).toHaveCount(0);
    await card.getByRole("button", { name: w.add }).click();
    let dialog = page.getByRole("dialog", { name: w.dialog });
    const toggle = dialog.getByRole("switch", { name: w.review });
    await expect(toggle).not.toBeChecked();
    await expect(dialog.getByRole("textbox", { name: w.brief })).toBeVisible();
    await toggle.click();
    await expect(dialog.getByText(w.scope, { exact: true })).toBeVisible();
    await expect(dialog.getByRole("textbox", { name: w.brief })).toHaveCount(0);
    await dialog.getByRole("button", { name: w.cancel }).click();
    await expect(dialog).toBeHidden();
    expect(await read()).toHaveLength(1);

    await card.getByRole("button", { name: w.add }).click();
    dialog = page.getByRole("dialog", { name: w.dialog });
    await expect(dialog.getByRole("switch", { name: w.review })).not.toBeChecked();
    await dialog.getByRole("switch", { name: w.review }).click();
    await dialog.locator('input[type="time"]').fill("10:17");
    await dialog.getByRole("button", { name: w.schedule }).click();
    await expect(dialog).toBeHidden();
    await expect(card.getByText(w.title, { exact: true })).toBeVisible();
    let rows = await read();
    expect(rows).toHaveLength(2);
    const saved = rows.find((row) => row.title === w.title)!;
    expect(saved).toMatchObject({
      state: "active",
      schedule: { cron: "17 10 * * *" },
      quiet: true,
      catch_up: "skip",
      do: {
        agent_id: agent.id,
        prompt: language === "en" ? "Review stale open tasks" : "काफ़ी समय से खुले कामों की समीक्षा करें",
      },
      check: { op: "tasks.check_in_ready", input: { agent_id: agent.id }, only_if: "not_empty" },
    });
    expect(saved.check?.input).toEqual({ agent_id: agent.id });
    await card.getByRole("button", { name: w.add }).click();
    dialog = page.getByRole("dialog", { name: w.dialog });
    await expect(dialog.getByRole("switch", { name: w.review })).toHaveCount(0);
    await dialog.getByRole("button", { name: w.cancel }).click();

    await page.reload();
    await expect(card.getByText(w.title, { exact: true })).toBeVisible();
    await card.getByRole("button", { name: w.details }).click();
    const panel = page.getByRole("complementary", { name: w.panel });
    await panel.getByRole("button", { name: w.change, exact: true }).click();
    const edit = page.getByRole("dialog", { name: w.edit });
    await expect(edit.getByText(w.scope, { exact: true })).toBeVisible();
    await expect(edit.getByText(w.every, { exact: true })).toBeVisible();
    await expect(edit.getByRole("textbox", { name: w.what })).toHaveCount(0);
    await expect(edit.getByRole("combobox", { name: w.who })).toHaveCount(0);
    await expect(edit.getByRole("switch", { name: w.quiet })).toHaveCount(0);
    await expect(edit.getByRole("combobox", { name: w.missed })).toHaveCount(0);
    await edit.locator('input[type="time"]').fill("11:23");
    await edit.getByRole("button", { name: w.save, exact: true }).click();
    await expect(edit).toBeHidden();
    await expect
      .poll(async () => (await read()).find((row) => row.id === saved.id)?.schedule.cron)
      .toBe("23 11 * * *");
    rows = await read();
    expect(rows.find((row) => row.id === saved.id)).toMatchObject({
      do: saved.do,
      check: saved.check,
      quiet: true,
      catch_up: "skip",
    });
    await page.keyboard.press("Escape");
    await card.getByRole("button", { name: w.pause }).click();
    await expect(card.getByText(w.paused, { exact: true })).toBeVisible();
    await expect.poll(async () => (await read()).find((row) => row.id === saved.id)?.state).toBe("paused");
    await fresh.kill();
    await fresh.restart();
    await page.goto(fresh.url + path);
    await expect(card.getByText(w.title, { exact: true })).toBeVisible();
    await expect(card.getByText(w.paused, { exact: true })).toBeVisible();
    rows = await read();
    expect(rows).toHaveLength(2);
    expect(rows.find((row) => row.id === saved.id)).toMatchObject({
      state: "paused",
      schedule: { cron: "23 11 * * *" },
      do: saved.do,
      check: saved.check,
    });
    expect(rows.find((row) => row.title === "Other agent work")).toMatchObject({
      state: "active",
      do: { agent_id: other.id },
    });
    expect(fresh.ai.asked).toHaveLength(0);
  });
}
