import type { Page } from "@playwright/test";
import { desktop, button, editor, openChat, loadAgent, agent, chat } from "./agent-windows";
import { expect, test } from "./fixtures";

async function nativeClose(window: Page) {
  const prevented = await window.evaluate(
    () => !dispatchEvent(new Event("fixture.close-request", { cancelable: true })),
  );
  expect(prevented).toBe(true);
}

test("closing a dedicated writer returns its draft to the desk and a stale label cannot reopen it", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Studio");
  const ira = await agent(app, ws, "Ira");
  const id = await chat(app, ws, ira, "Estimates");
  await desktop(page, app, ws);
  await page.goto(app.url + "/chat/" + id);
  await editor(page).fill("First estimate");
  const key = await openChat(page);
  const dock = await page.context().newPage();
  await loadAgent(page, dock);
  await button(dock, "Continue writing here").click();
  await expect(editor(dock)).toHaveValue("First estimate");
  await editor(dock).fill("नई कीमत");
  await expect(editor(page)).toHaveCount(0);

  // The shell destroys the specific webview that requested closure. The desk
  // stays mounted, so regaining the writer requires the actual lock release.
  const close = async (window: Page) => {
    await expect
      .poll(() => window.evaluate(() => sessionStorage.getItem("fixture.closed")))
      .toBe("compact-" + key);
    await window.close();
  };
  await dock.keyboard.press("Escape");
  await close(dock);
  await expect(editor(page)).toHaveValue("नई कीमत");
  await editor(page).fill("नई कीमत ₹4500");

  // A fresh webview has no prior session. Even with the old label and the
  // shared last thread, it must wait for a new scoped handoff.
  const stale = await page.context().newPage();
  await loadAgent(page, stale);
  await expect(stale.getByText(/This chat is unavailable here/)).toBeVisible();
  await expect(stale.getByText("Ira", { exact: true })).toHaveCount(0);
  await expect(editor(stale)).toHaveCount(0);
  await expect(editor(page)).toHaveValue("नई कीमत ₹4500");
  expect(await openChat(page)).toBe(key);
  await button(stale, "Continue writing here").click();
  await expect(editor(stale)).toHaveValue("नई कीमत ₹4500");
  await expect(editor(page)).toHaveCount(0);
  await button(stale, "Close agent window").click();
  await close(stale);
  await expect(editor(page)).toHaveValue("नई कीमत ₹4500");
  expect(await app.call("messages.list", { conversation_id: id }, ws)).toEqual([]);
});

test("an unsaved draft blocks closing and handing the chat back until storage recovers", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Quote studio");
  const id = await chat(app, ws, await agent(app, ws, "Ira"), "Quotation");
  await desktop(page, app, ws);
  await page.goto(app.url + "/chat/" + id);
  await editor(page).fill("First estimate");
  await openChat(page);
  const dock = await page.context().newPage();
  await loadAgent(page, dock);
  await button(dock, "Continue writing here").click();
  await expect(editor(dock)).toHaveValue("First estimate");
  // Fail just this webview's draft write. Keep the lock and all transport real.
  await dock.evaluate(() => {
    const write = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key, value) {
      if (key.startsWith("chausar.chat-draft.v1.") && sessionStorage.getItem("fixture.full"))
        throw new DOMException("Full", "QuotaExceededError");
      write.call(this, key, value);
    };
    sessionStorage.setItem("fixture.full", "1");
  });
  await editor(dock).fill("Revised estimate");
  await nativeClose(dock);
  const warning = dock.getByText(/resolve unsaved drafts/);
  await expect(warning).toBeVisible();
  await dock.getByRole("listitem").filter({ has: warning }).getByRole("button", { name: "Dismiss" }).click();
  await expect(warning).toHaveCount(0);
  expect(await dock.evaluate(() => sessionStorage.getItem("fixture.closed"))).toBeNull();
  await expect(editor(dock)).toHaveValue("Revised estimate");
  await button(dock, "Close agent window").click();
  await expect(
    dock.getByText("Finish the upload or resolve unsaved drafts before closing this window.", {
      exact: true,
    }),
  ).toBeVisible();
  expect(await dock.evaluate(() => sessionStorage.getItem("fixture.closed"))).toBeNull();
  await button(page, "Continue writing here").click();
  await expect(page.getByText(/^Finish the send, recording or other action/)).toBeVisible();
  await expect(editor(dock)).toHaveValue("Revised estimate");
  await dock.evaluate(() => sessionStorage.removeItem("fixture.full"));
  await editor(dock).fill("Revised estimate ₹4500");
  await button(page, "Continue writing here").click();
  await expect(editor(page)).toHaveValue("Revised estimate ₹4500");
  await expect(editor(dock)).toHaveCount(0);
  await nativeClose(dock);
  await expect.poll(() => dock.evaluate(() => sessionStorage.getItem("fixture.closed"))).toMatch(/^compact-/);
  await dock.close();
  await expect(editor(page)).toHaveValue("Revised estimate ₹4500");
  expect(await app.call("messages.list", { conversation_id: id }, ws)).toEqual([]);
});
