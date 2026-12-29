import type { Pairing } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { joinReader, readerTeam } from "./paired-readers";

test.use({ serviceWorkers: "block" });

test("leaving after a fresh review ends all linked logins and preserves a namesake", async ({
  fresh,
  page,
  browser,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const team = await readerTeam(fresh);
  const first = await joinReader(fresh, team, page, "member");
  const tablet = await browser.newPage();
  const peer = await browser.newPage();
  try {
    const second = await joinReader(fresh, team, tablet, { linkedTo: first.id });
    const separate = await joinReader(fresh, team, peer, "peer");
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(fresh.url + "/settings/this-device");
    const language = async (language: string) => {
      await page.evaluate((chosen) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: chosen }));
      }, language);
      await page.reload();
    };
    await language("hi");
    await page.getByRole("button", { name: "सर्वर छोड़ें", exact: true }).click();
    const hindi = page.getByRole("dialog", { name: "यह सर्वर छोड़ें?" });
    await expect(hindi).toContainText("सभी 2 जुड़े हुए डिवाइस");
    await hindi.press("Escape");
    await expect(hindi).toHaveCount(0);
    expect((await second.post("people.me", {})).ok()).toBe(true);
    await language("en");
    const review = page.getByRole("button", { name: "Leave server", exact: true });
    const dialog = page.getByRole("dialog", { name: "Leave this server?" });
    const confirm = dialog.getByRole("button", { name: "Leave server", exact: true });
    await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
    await review.click();
    await expect(dialog).toContainText(fresh.url);
    await expect(dialog).toContainText("Indira");
    await expect(dialog).toContainText("all 2 linked devices");
    await expect(dialog).toContainText("Your work stays on the server.");
    await expect(dialog).not.toContainText("Omi");
    const ticket = (await fresh.call(
      "devices.pair_start",
      {
        role: "member",
        name: team.first_name,
        team_id: team.id,
        additional_device_for: first.id,
        workspaces: [team.first_id, team.shared_id],
      },
      team.shared_id,
    )) as Pairing;
    await confirm.click();
    await expect(page.getByText(/Your server access changed/)).toBeVisible();
    await review.click();
    await expect(dialog).toContainText("1 unused invitation");
    await expect(dialog).not.toContainText(ticket.code);
    await page.route("**/api/op/devices.leave_server", (route) => route.abort(), { times: 1 });
    await confirm.click();
    await expect(page.getByText(/Leaving was not confirmed/)).toBeVisible();
    expect((await first.post("people.me", {})).ok()).toBe(true);
    await page.reload();
    await review.click();
    await confirm.click();
    await expect(page.getByRole("heading", { name: "Connect this device" })).toBeVisible();
    await expect(tablet.getByRole("heading", { name: /does not know this device/ })).toBeVisible();
    for (const login of [first, second]) expect((await login.post("people.me", {})).status()).toBe(401);
    expect((await separate.post("people.me", {})).ok()).toBe(true);
    expect((await page.request.post(fresh.url + "/api/pair", { data: { code: ticket.code } })).status()).toBe(
      404,
    );
    const owner = await browser.newPage();
    try {
      await fresh.open(owner, "/settings/devices", team.shared_id);
      await owner.getByRole("button", { name: "Access history" }).click();
      const history = owner.getByRole("dialog", { name: "Access history" });
      await expect(history.getByRole("listitem").filter({ hasText: "Left server" })).toHaveCount(2);
      await expect(history.getByRole("listitem").filter({ hasText: "Signed out" })).toHaveCount(0);
    } finally {
      await owner.close();
    }
    await joinReader(fresh, team, page, "member");
  } finally {
    await tablet.close();
    await peer.close();
  }
});
