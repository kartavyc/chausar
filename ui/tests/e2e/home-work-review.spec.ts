import type { Pairing, Task } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const hindi of [false, true]) {
  test(
    "Home reads saved work on demand and opens the evidence " + (hindi ? "Hindi phone" : "desktop"),
    async ({ page, app }, info) => {
      const ws = await app.workspace("Studio Orbit");
      const other = await app.workspace("Other shop");
      await app.call(
        "briefings.settings_save",
        {
          morning: true,
          morning_at: "08:20",
          evening: true,
          evening_at: "17:45",
          quiet_from: "22:30",
          quiet_to: "07:30",
        },
        ws,
      );
      const task = (await app.call("tasks.create", { title: "Prepare the print sample" }, ws)) as Task;
      const add = (w: string, title: string, body: string, kind: string, currency?: string) =>
        app.call(
          "insights.raise",
          {
            title,
            body,
            key: title,
            fingerprint: "first",
            kind,
            severity: currency ? "high" : "medium",
            evidence: w === ws ? [task.id] : [],
            worth: currency ? { currency, minor: 231500 } : null,
            suggestion: {
              op: "tasks.update",
              title: "Close this job",
              input: { id: task.id, event: "finish" },
            },
          },
          w,
        );
      await add(other, "Private meeting", "Other shop notes", "watch_change");
      await add(
        ws,
        "Orchid collection",
        "Review the price for a repeat order of twenty photo books.",
        "watch_change",
        "INR",
      );
      await add(
        ws,
        "Spring catalogue",
        "The printer quoted a new price for delivery to Toronto.",
        "watch_change",
        "CAD",
      );
      await add(ws, "Cover design", "The client has asked for two more linen samples.", "watch_change");
      await add(ws, "Paper selection", "The available stock changed this morning.", "watch_change");
      if (hindi) {
        await page.setViewportSize({ width: 375, height: 740 });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
        );
      }
      const seen: string[] = [];
      let hold = true;
      const delayed: (() => void)[] = [];
      await page.routeWebSocket("**/rpc", (socket) => {
        const server = socket.connectToServer();
        socket.onMessage((raw) => {
          const req = JSON.parse(raw.toString());
          seen.push(req.op);
          if (hold && req.op === "insights.list" && req.input.limit === 500)
            delayed.push(() => server.send(raw));
          else server.send(raw);
        });
      });
      await app.open(page, "/", ws);
      const name = hindi ? "काम की समीक्षा करें" : "Review work";
      const review = page.getByRole("button", { name, exact: true });
      await expect(review).toBeVisible();
      expect(delayed).toHaveLength(0);
      if (hindi) await review.click();
      else {
        await review.focus();
        await expect(review).toBeFocused();
        await page.keyboard.press("Enter");
      }
      const dialog = page.getByRole("dialog", { name });
      await expect.poll(() => delayed.length).toBeGreaterThan(0);
      const refreshed = dialog.getByText(hindi ? /सूची .* अपडेट हुई/ : /List refreshed at/);
      await expect(refreshed).toHaveCount(0);
      hold = false;
      for (const resume of delayed) resume();
      await expect(refreshed).toBeVisible();
      await expect(dialog).toContainText("08:20");
      await expect(dialog).toContainText("17:45");
      await expect(dialog).toContainText("22:30");
      await expect(dialog).toContainText("07:30");
      await expect(dialog).not.toContainText("Other shop notes");
      await expect(dialog).not.toContainText("Close this job");
      await expect(dialog).toContainText("Paper selection");
      await expect(dialog).toContainText("INR");
      await expect(dialog).toContainText("CAD");
      await page.screenshot({
        path: info.outputPath(hindi ? "phone.png" : "desktop.png"),
        animations: "disabled",
      });
      expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
      await dialog.getByRole("button", { name: hindi ? /आगे की कार्रवाई/ : /Follow-ups/ }).click();
      await expect(dialog).toContainText(
        hindi ? "इन फ़िल्टर से कोई मामला नहीं मिला।" : "No findings match these filters.",
      );
      await dialog.getByRole("button", { name: hindi ? /पैसा/ : /Money/ }).click();
      await expect(dialog).not.toContainText("Paper selection");
      const input = dialog.getByRole("searchbox");
      await input.fill("Toronto");
      await expect(dialog).not.toContainText("Orchid collection");
      await expect(dialog).toContainText("Spring catalogue");
      await dialog.getByRole("button", { name: hindi ? "काम की सूची अपडेट करें" : "Refresh work list" }).click();
      await expect(input).toHaveValue("Toronto");
      await page.keyboard.press("Escape");
      await expect(review).toBeFocused();
      await review.click();
      await expect(dialog.getByRole("searchbox")).toHaveValue("");
      await dialog
        .getByRole("button", { name: hindi ? "काम खोलें" : "Open task" })
        .first()
        .click();
      await expect(dialog).toBeHidden();
      await expect(page).toHaveURL(new RegExp("task(%3A|:)" + task.id));
      expect(
        seen.filter((op) =>
          [
            "insights.act",
            "insights.scan",
            "insights.dismiss",
            "insights.resolve",
            "tasks.update",
            "briefings.settings_save",
            "agents.ask",
          ].includes(op),
        ),
      ).toEqual([]);
      if (hindi) return;
      await page.goto(app.url);
      await review.click();
      await dialog.getByRole("link", { name: "Briefing settings" }).click();
      await expect(page).toHaveURL(app.url + "/settings/this-device?show=briefing");
      const { code } = (await app.call("devices.pair_start", {
        name: "Studio phone",
        role: "member",
        workspaces: [ws],
      })) as Pairing;
      const pair = await fetch(app.url + "/api/pair", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ code, name: "Studio phone" }),
      });
      const { ok } = (await pair.json()) as { ok: { token: string } };
      await page.goto(app.url + "/#token=" + ok.token);
      await expect(page.getByRole("main").getByRole("link", { name: "View calendar" })).toBeVisible();
      await expect(review).toHaveCount(0);
    },
  );
}
