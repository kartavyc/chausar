import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

/** Every computer operation is answered here and never reaches the engine, so
 * no window is listed, no permission is read and nothing on this machine moves. */
async function desktop(page: Page, reason: string) {
  const state = {
    control: "person",
    revision: 7,
    shared: false,
    returns: [] as unknown[],
    other: [] as string[],
  };
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((raw) => {
      const f = JSON.parse(String(raw));
      if (!String(f.op).startsWith("computer.")) return host.send(raw);
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: f.id, ok }));
      if (f.op === "computer.status")
        return reply({
          state: state.control,
          revision: state.revision,
          shared: state.shared,
          agent_id: "agt_fictional",
          reason,
          last_active_at: 0,
          permissions: { control: true, screen: false, verified: false, platform: "macos", guidance: [] },
          allowed_apps: {},
        });
      if (f.op === "computer.sessions")
        return reply({
          active: [],
          handoff: { available: false, can_request: false },
          view_role: "host",
          view_starts: 0,
          team_view_available: false,
          live_view_available: false,
          starts: 0,
        });
      if (f.op === "computer.apps" || f.op === "computer.history") return reply([]);
      if (f.op === "computer.client_activity") return reply({ clients: [], checked_at: Date.now() });
      if (f.op === "computer.activity") return reply({ items: [], more: false });
      if (f.op === "computer.machine_list")
        return reply({ configured: false, machines: [], assignments: [] });
      if (f.op === "computer.hand_back") {
        state.returns.push(f.input);
        state.control = "agent";
        state.revision++;
        return reply({ ok: true, state: "agent" });
      }
      state.other.push(f.op);
    });
  });
  return state;
}

for (const hindi of [false, true]) {
  test(`a computer handover reaction needs a confirmed, current review (${hindi ? "hi" : "en"})`, async ({
    app,
    page,
  }) => {
    const note = hindi ? "बैंक पेज पर खुद साइन इन करें" : "Sign in to the sample supplier page yourself";
    const env = await desktop(page, note);
    if (hindi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    await page.setViewportSize({ width: hindi ? 390 : 1440, height: 900 });
    const ws = await app.workspace(hindi ? "नमूना दुकान" : "Sample studio");
    await app.open(page, "/settings/computer", ws);
    const reaction = page.getByRole("button", {
      name: hindi ? "वापस देने की समीक्षा करें" : "Review hand back with a reaction",
    });
    const review = page.getByRole("dialog", {
      name: hindi ? "नियंत्रण वापस देने की समीक्षा करें" : "Review handing back control",
    });
    const confirm = review.getByRole("button", { name: hindi ? "वापस सौंपें" : "Hand back", exact: true });
    // The app looks again when its window comes back to the front.
    const refresh = () => page.evaluate(() => window.dispatchEvent(new Event("focus")));

    await reaction.click();
    await expect(review).toContainText(note);
    await review.getByRole("button", { name: hindi ? "रद्द करें" : "Cancel", exact: true }).click();
    await expect(review).toHaveCount(0);
    expect(env.returns).toEqual([]);

    // A newer handover closes the old review instead of carrying its yes forward.
    await reaction.click();
    await expect(review).toBeVisible();
    env.revision = 8;
    await refresh();
    await expect(review).toHaveCount(0);
    expect(env.returns).toEqual([]);

    // Losing private access removes the choice altogether.
    await reaction.click();
    env.shared = true;
    await refresh();
    await expect(review).toHaveCount(0);
    await expect(reaction).toHaveCount(0);
    expect(env.returns).toEqual([]);

    env.shared = false;
    await refresh();
    await reaction.click();
    expect(env.returns).toEqual([]);
    await confirm.click();
    await expect.poll(() => env.returns).toEqual([{ expected_revision: 8 }]);
    await refresh();
    await expect(reaction).toHaveCount(0);
    expect(env.other).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });
}
