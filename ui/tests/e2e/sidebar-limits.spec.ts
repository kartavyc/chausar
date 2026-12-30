import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Provider } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, KEYS, test } from "./fixtures";

for (const width of [1280, 390]) {
  test(`the desktop owner can check limits and open the right account's usage at ${width}px`, async ({
    app,
    page,
  }) => {
    const narrow = width === 390;
    const ws = await app.workspace("Paper studio");
    const other = await app.workspace("Private studio");
    await app.call("workspaces.update", { id: ws, timezone: "America/New_York" }, ws);
    const add = (name: string, workspace: string) =>
      app.call(
        "providers.add",
        {
          name,
          base_url: app.ai.url,
          protocol: "responses",
          key: KEYS.good,
          manual_model: app.ai.models[0],
        },
        workspace,
      ) as Promise<Provider>;
    const desk = await add("Studio desk", ws);
    const second = await add("Studio orders", ws);
    const hidden = await add("Private desk", other);
    const now = Date.now();
    const reset = now + 3_600_000;
    const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
    try {
      db.exec("PRAGMA busy_timeout=5000");
      // The loopback service has no subscription. Seed its account and usage readings locally.
      const plan = db.prepare("UPDATE providers SET account=?, checked_at=?, limits=? WHERE id=?");
      plan.run(
        "Ira",
        now,
        JSON.stringify([
          { name: "5 hours", used_percent: 24, window_minutes: 300, resets_at: reset },
          { name: "Weekly", used_percent: 88, window_minutes: 10080, resets_at: now + 3 * 86_400_000 },
          { name: "Previous plan", used_percent: 11, resets_at: now - 1 },
        ]),
        desk.id,
      );
      plan.run("Meera", now, "[]", second.id);
      plan.run("Private owner", now, JSON.stringify([{ name: "Private plan", used_percent: 3 }]), hidden.id);
      const record = db.prepare(
        "INSERT INTO usage_records(run_id,turn,workspace_id,provider_id,model,cost_micros,at) VALUES(?,1,?,?,?,?,?)",
      );
      record.run("design", ws, desk.id, "Proofs", 1200000, now);
      record.run("orders", ws, second.id, "Invoices", 3500000, now);
      record.run("elsewhere", other, desk.id, "Private work", 7800000, now);
    } finally {
      db.close();
    }

    await desktopComputers(page, app, ws, []);
    await page.setViewportSize({ width, height: 820 });
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language: narrow ? "hi" : "en",
      sidebar: "open",
      lookedAround: [ws],
    });
    await page.goto("http://tauri.localhost/");
    if (narrow) await page.getByRole("button", { name: "साइडबार दिखाएँ", exact: true }).click();
    const nav = narrow
      ? page.getByRole("dialog", { name: "मुख्य", exact: true })
      : page.getByRole("navigation", { name: "Main", exact: true });
    const title = narrow ? "प्लान की सीमाएँ" : "Plan limits";
    const trigger = nav.getByRole("button", { name: title, exact: true });
    const tools = nav.getByRole("button", { name: narrow ? "टूल" : "Tools", exact: true });
    await expect(tools).toHaveAttribute("aria-expanded", "false");
    await expect(trigger).toHaveCount(0);
    await tools.press("Enter");
    await expect(trigger).toHaveAttribute("aria-expanded", "false");
    await expect(nav).not.toContainText("76%");
    const requests = app.ai.seen.length;
    await trigger.press("Enter");
    const dialog = page.getByRole("dialog", { name: title, exact: true });
    const deskRow = dialog.getByRole("listitem").filter({ hasText: "Studio desk · Ira" });
    const otherRow = dialog.getByRole("listitem").filter({ hasText: "Studio orders · Meera" });
    await expect(deskRow).toContainText(narrow ? "76% बाकी" : "76% left");
    await expect(deskRow).toContainText(narrow ? "12% बाकी" : "12% left");
    await expect(deskRow.getByRole("meter")).toHaveCount(2);
    await expect(deskRow).not.toContainText("89%");
    const firstReset = await page.evaluate(
      ({ narrow, reset }) =>
        new Intl.DateTimeFormat(narrow ? "hi-IN-u-nu-latn" : "en-IN", {
          timeZone: "America/New_York",
          year: "numeric",
          second: "2-digit",
          day: "numeric",
          month: "short",
          hour: "numeric",
          minute: "2-digit",
          timeZoneName: "short",
        }).format(reset),
      { narrow, reset },
    );
    await expect(deskRow).toContainText(firstReset);
    await expect(otherRow).toContainText(narrow ? "इस्तेमाल की जानकारी उपलब्ध नहीं है" : "Usage not reported");
    await expect(otherRow).not.toContainText("%");
    await expect(dialog).not.toContainText("Private");
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.keyboard.press("Escape");
    await expect(trigger).toBeFocused();
    await trigger.press("Enter");
    await deskRow.getByRole("link").press("Enter");
    await expect(page).toHaveURL("http://tauri.localhost/settings/usage?provider=" + desk.id);
    const main = page.getByRole("main");
    await expect(main.getByRole("heading", { name: "Studio desk · Ira", exact: true })).toBeVisible();
    await expect(main.getByText("$1.20", { exact: true }).first()).toBeVisible();
    await expect(main).not.toContainText("Invoices");
    await expect(main).not.toContainText("Private work");
    expect(app.ai.seen).toHaveLength(requests);
    if (!narrow) {
      await expect(nav.getByRole("meter")).toHaveCount(2);
      await expect(nav).toContainText("76% left");
      await trigger.click();
      await otherRow.getByRole("link").click();
      await expect(main.getByRole("heading", { name: "Studio orders · Meera", exact: true })).toBeVisible();
      await expect(main.getByText("$3.50", { exact: true }).first()).toBeVisible();
      await expect(main).not.toContainText("Proofs");
      await expect(nav.getByRole("meter")).toHaveCount(0);
      await app.call("providers.allow_work", { id: second.id, allowed: false }, ws);
      await expect(main.getByRole("alert")).toContainText(
        "This AI account is unavailable in this workspace.",
      );
      await expect(main).not.toContainText("Meera");
      await expect(main).not.toContainText("$3.50");
      await main.getByRole("button", { name: "Show all AI usage" }).click();
      await expect(page).toHaveURL("http://tauri.localhost/settings/usage");
    }
  });
}
