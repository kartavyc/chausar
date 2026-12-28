import { randomUUID } from "node:crypto";
import type { Conversation, DeviceTeam, Pairing, Workspace } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("removes a confirmed teammate from the shared workspace after a fresh review", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const path = "/settings/devices";
  const other = await fresh.workspace("Independent workshop");
  const team = (await fresh.call(
    "devices.team_create",
    {
      id: randomUUID(),
      shared: { name: "Shared workshop" },
      first_name: "Lee",
      first: { name: "Lee personal" },
      second_name: "Nila",
      second: { name: "Nila personal" },
    },
    other,
  )) as DeviceTeam;
  const pair = async (invite: Pairing) => {
    const reply = await page.request.post(`${fresh.url}/api/pair`, { data: { code: invite.code } });
    expect(reply.ok()).toBe(true);
    const { ok } = (await reply.json()) as { ok: { device_id: string; token: string } };
    return ok;
  };
  const teamInvite = async (sponsor?: string) =>
    (await fresh.call(
      "devices.pair_start",
      {
        name: team.first_name,
        role: "member",
        team_id: team.id,
        workspaces: [team.shared_id, team.first_id],
        additional_device_for: sponsor,
      },
      team.shared_id,
    )) as Pairing;
  const laptop = await pair(await teamInvite());
  const tablet = await pair(await teamInvite(laptop.device_id));
  await fresh.call("devices.rename", { id: tablet.device_id, name: "Workshop tablet" });
  await fresh.call("devices.set_workspaces", {
    id: laptop.device_id,
    workspaces: [team.shared_id, team.first_id, other],
  });
  const pending = await teamInvite(laptop.device_id);
  const namesake = await pair(
    (await fresh.call(
      "devices.pair_start",
      {
        name: team.first_name,
        role: "member",
        workspaces: [team.shared_id],
      },
      team.shared_id,
    )) as Pairing,
  );
  const personalChat = (await fresh.call(
    "conversations.create",
    { title: "Private notes" },
    team.first_id,
  )) as Conversation;
  const sharedChat = (await fresh.call(
    "conversations.create",
    { title: "Workshop notes" },
    team.shared_id,
  )) as Conversation;

  const calls = (token: string, op: string, input: object, ws: string) =>
    page.request.post(`${fresh.url}/api/op/${op}`, {
      headers: { authorization: `Bearer ${token}`, "x-chausar-workspace": ws },
      data: input,
    });
  await fresh.open(page, path, team.shared_id);
  const changeLanguage = async (language: string) => {
    await page.evaluate((choice) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: choice }));
    }, language);
    await page.reload();
  };
  await changeLanguage("hi");
  await page.getByRole("button", { name: "Lee को इस कार्यक्षेत्र से हटाने की समीक्षा करें" }).click();
  const translated = page.getByRole("dialog", { name: "Lee को इस कार्यक्षेत्र से हटाएँ?" });
  await expect(translated.getByRole("list", { name: "पुष्टि किए गए डिवाइस जिनकी पहुँच हटेगी" })).toContainText(
    "Workshop tablet",
  );
  await expect(translated.getByRole("button", { name: "टीम सदस्य को कार्यक्षेत्र से हटाएँ" })).toBeVisible();
  await translated.press("Escape");
  await expect(translated).toHaveCount(0);

  await changeLanguage("en");
  const review = page.getByRole("button", { name: "Review removal of Lee from this workspace" });
  const dialog = page.getByRole("dialog", { name: "Remove Lee from this workspace?" });
  const remove = dialog.getByRole("button", { name: "Remove teammate from workspace" });
  await review.click();
  const devices = dialog.getByRole("list", { name: "Confirmed devices losing access" });
  await expect(devices.getByRole("listitem")).toHaveCount(2);
  await expect(devices).toContainText("Workshop tablet");
  await expect(dialog.getByRole("list", { name: "Unused invitations to cancel" })).toContainText("Lee");
  await expect(dialog).not.toContainText(pending.code);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(review).toBeFocused();
  expect((await calls(laptop.token, "conversations.get", { id: sharedChat.id }, team.shared_id)).ok()).toBe(
    true,
  );

  await review.click();
  await expect(remove).toBeVisible();
  await fresh.call("devices.rename", { id: tablet.device_id, name: "Renamed tablet" });
  await remove.click();
  await expect(dialog.getByRole("alert")).toContainText("Team access changed");
  expect((await calls(tablet.token, "conversations.get", { id: sharedChat.id }, team.shared_id)).ok()).toBe(
    true,
  );

  await dialog.getByRole("button", { name: "Review again" }).click();
  await expect(devices).toContainText("Renamed tablet");
  await remove.click();
  await expect(dialog.getByRole("status")).toHaveText("Lee was removed from Shared workshop.");
  for (const { token } of [laptop, tablet]) {
    expect((await calls(token, "conversations.get", { id: sharedChat.id }, team.shared_id)).ok()).toBe(false);
    expect((await calls(token, "conversations.get", { id: personalChat.id }, team.first_id)).ok()).toBe(true);
  }
  const available = await calls(laptop.token, "workspaces.list", {}, team.first_id);
  const { ok } = (await available.json()) as { ok: Workspace[] };
  expect(ok.map((workspace) => workspace.id).sort()).toEqual([other, team.first_id].sort());
  expect((await calls(namesake.token, "conversations.get", { id: sharedChat.id }, team.shared_id)).ok()).toBe(
    true,
  );
  expect((await page.request.post(`${fresh.url}/api/pair`, { data: { code: pending.code } })).ok()).toBe(
    false,
  );
});
