import { chromium } from "@playwright/test";
import { expect, test } from "./fixtures";

/** A phone paired as a member, with a key of its own. */
async function member(url: string, call: (op: string, input: object) => Promise<unknown>) {
  const p = (await call("devices.pair_start", { name: "Shop phone", role: "member" })) as { code: string };
  const r = await fetch(`${url}/api/pair`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: p.code, name: "Shop phone" }),
  });
  return ((await r.json()) as { ok: { token: string } }).ok.token;
}

test("a member on a new engine is never held at 'Which AI should do the work?'", async ({
  browser,
  fresh,
}) => {
  const all = (await fresh.call("workspaces.list")) as { id: string }[];
  const ws = all[0]?.id ?? "";
  const token = await member(fresh.url, (op, input) => fresh.call(op, input));
  const page = await browser.newPage();
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(fresh.url).host, ws] as const,
  );
  await page.goto(`${fresh.url}/#token=${token}`);
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Which AI should do the work?" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^(Sign in|Use it|Add key)/ })).toHaveCount(0);

  // Where work needs an AI, a teammate is told whose job it is, and is not given a button that fails.
  const agent = (await fresh.call("agents.create", { name: "Asha Rao" }, ws)) as { id: string };
  const chat = (await fresh.call("conversations.create", { agent_ids: [agent.id] }, ws)) as { id: string };
  await page.goto(`${fresh.url}/chat/${chat.id}`);
  await page.getByRole("textbox", { name: "Message Asha Rao" }).fill("Hello");
  await page.keyboard.press("Enter");
  await expect(page.getByText("The owner still has to connect an AI.").first()).toBeVisible();
  await expect(page.getByRole("button", { name: "Fix it" })).toHaveCount(0);
  await page.close();
});

test("on a phone, the owner is told it is the engine's computer, and how a sign-in ends", async ({
  fresh,
}) => {
  // A name that is not this computer's, as a phone on the same network would use.
  const browser = await chromium.launch({ args: ["--host-resolver-rules=MAP 192.168.1.20 127.0.0.1"] });
  try {
    const page = await (await browser.newContext({ viewport: { width: 390, height: 844 } })).newPage();
    const url = fresh.url.replace("127.0.0.1", "192.168.1.20");
    await page.goto(`${url}/#token=${fresh.token}`);
    await expect(page.getByRole("heading", { name: "Which AI should do the work?" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Check local addresses" })).toHaveCount(0);
    await page.getByRole("button", { name: "Check other AI options" }).click();
    await expect(page.getByText("On this computer")).toHaveCount(0);
    await expect(
      page
        .getByText(/None was found on the computer Chausar runs on|On the computer Chausar runs on/)
        .first(),
    ).toBeVisible();
    const sign = page.getByRole("button", { name: /^Sign in/ }).first();
    if (await sign.count())
      await expect(
        page.getByText("Chausar finishes signing in on the computer it runs on.").first(),
      ).toBeVisible();
  } finally {
    await browser.close();
  }
});
