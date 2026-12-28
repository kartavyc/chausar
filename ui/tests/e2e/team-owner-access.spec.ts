import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import type { DeviceTeam, Me, OwnerAccessReview, Pairing, PendingPairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";
import { caller } from "./seed";

// Avoid recording synthetic bearer tokens or pairing codes in Playwright traces.
test.use({ trace: "off" });

const path = "/settings/devices";
const hostOnlyError = "Only the owner on this computer can end owner access.";
const revokedError = "This device is not connected to Chausar.";

async function openDesktop(app: Stage, page: Page, workspace: string, token = app.token) {
  await page.addInitScript(
    ({ url, token, workspace }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      const host = new URL(url).host;
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
      sessionStorage.setItem(`chausar.window-workspace.${host}`, workspace);
    },
    { url: app.url, token, workspace },
  );
  if (token === app.token) await app.open(page, path, workspace);
  else await page.goto(`${app.url}${path}#token=${token}`);
}

async function pairOwner(app: Stage, name: string, platform?: string) {
  const invite = (await app.call("devices.pair_start", {
    name,
    role: "owner",
    every: true,
  })) as Pairing;
  const response = await fetch(`${app.url}/api/pair`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: invite.code, ...(platform ? { platform } : {}) }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { device_id: string; token: string } };
  return { ...ok, call: caller(app.url, ok.token) };
}

async function expectPairedOwnerActive(call: ReturnType<typeof caller>, workspace: string) {
  const identity = (await call("people.me", {}, workspace)) as Me;
  expect(identity.role).toBe("owner");
  expect(identity.host_owner ?? false).toBe(false);
}

test("desktop host reviews paired owners, cancels safely, recovers from stale state, and revokes selected owner access", async ({
  fresh,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const source = await fresh.workspace("Fictional studio office");
  const team = (await fresh.call(
    "devices.team_create",
    {
      id: randomUUID(),
      shared: { name: "Fictional shared workshop" },
      first_name: "Asha",
      first: { name: "Asha personal" },
      second_name: "Rohan",
      second: { name: "Rohan personal" },
    },
    source,
  )) as DeviceTeam;

  const desk = await pairOwner(fresh, "Fictional desk laptop", "desktop");
  const tablet = await pairOwner(fresh, "Fictional studio tablet");
  const member = await pairMember(fresh, team.shared_id);
  const unusedOwnerInvite = (await fresh.call("devices.pair_start", {
    name: "Fictional spare owner code",
    role: "owner",
    every: true,
  })) as Pairing;
  const unusedMemberInvite = (await fresh.call(
    "devices.pair_start",
    {
      name: "Fictional member invite",
      role: "member",
      workspaces: [team.shared_id],
    },
    team.shared_id,
  )) as Pairing;

  const peer = await browser.newPage();
  try {
    // A paired owner can open Settings > Phones and computers, but never sees or calls owner-access review.
    await openDesktop(fresh, peer, team.shared_id, desk.token);
    await expect(peer.getByRole("heading", { name: "Personal workspace access" })).toBeVisible();
    await expect(peer.getByRole("button", { name: "Review owner access" })).toHaveCount(0);
    await expectPairedOwnerActive(desk.call, team.shared_id);
    const initialReview = (await fresh.call("devices.review_owner_access", {})) as OwnerAccessReview;
    await expect(desk.call("devices.review_owner_access", {})).rejects.toThrow(hostOnlyError);
    await expect(
      desk.call("devices.end_owner_access", {
        revision: initialReview.revision,
        device_ids: [tablet.device_id],
      }),
    ).rejects.toThrow(hostOnlyError);
    await expectPairedOwnerActive(tablet.call, team.shared_id);

    await openDesktop(fresh, page, team.shared_id);
    const changeLanguage = async (language: string) => {
      await page.evaluate((choice) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: choice }));
      }, language);
      await page.reload();
    };

    // Hindi review dialog lists owner devices and unused owner codes and closes safely on Escape.
    await changeLanguage("hi");
    await page.getByRole("button", { name: "मालिक की पहुँच की समीक्षा करें" }).click();
    const translated = page.getByRole("dialog", { name: "मालिक की पहुँच किसके पास है" });
    await expect(translated.getByRole("list", { name: "मालिक की पहुँच वाले डिवाइस" })).toContainText(
      "Fictional desk laptop",
    );
    await expect(
      translated.getByRole("list", { name: "इस्तेमाल न किए गए मालिक के कोड जो रद्द होंगे" }),
    ).toContainText("Fictional spare owner code");
    await expect(translated.getByRole("button", { name: "मालिक की पहुँच समाप्त करें" })).toBeVisible();
    await translated.press("Escape");
    await expect(translated).toHaveCount(0);

    // English review shows all owner devices unchecked, hides secrets/revisions, and cancels without changes.
    await changeLanguage("en");
    const reviewButton = page.getByRole("button", { name: "Review owner access", exact: true });
    const dialog = page.getByRole("dialog", { name: "Who has owner access" });
    const deviceList = dialog.getByRole("list", { name: "Devices with owner access" });
    const codeList = dialog.getByRole("list", { name: "Unused owner codes to cancel" });
    const endButton = dialog.getByRole("button", { name: "End owner access", exact: true });

    await reviewButton.click();
    await expect(
      dialog.getByText(
        "Ownership of this team cannot move to a teammate yet. Owner access covers every workspace, saved sign-in and AI account on this server, not just this team.",
      ),
    ).toBeVisible();
    await expect(
      dialog.getByText("This computer always keeps owner access. You can end it on other devices."),
    ).toBeVisible();
    await expect(deviceList.getByRole("listitem")).toHaveCount(2);
    await expect(deviceList).toContainText("desktop");
    await expect(deviceList).not.toContainText("Fictional member's desktop");

    const deskCheckbox = dialog.getByRole("checkbox", { name: "Fictional desk laptop" });
    const tabletCheckbox = dialog.getByRole("checkbox", { name: "Fictional studio tablet" });
    await expect(deskCheckbox).not.toBeChecked();
    await expect(tabletCheckbox).not.toBeChecked();

    await expect(codeList.getByRole("listitem")).toHaveCount(1);
    await expect(codeList).toContainText("Fictional spare owner code");
    await expect(codeList).not.toContainText("Fictional member invite");
    await expect(dialog).not.toContainText(unusedOwnerInvite.code);
    await expect(dialog).not.toContainText(initialReview.revision);
    await expect(
      dialog.getByText("Codes for members and viewers stay active. Check them under Unused codes."),
    ).toBeVisible();

    await deskCheckbox.click();
    await expect(deskCheckbox).toBeChecked();
    await expect(endButton).toBeVisible();
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await expect(reviewButton).toBeFocused();

    // Safe cancel preserves all paired owner devices, live peer session, and pending invites.
    await expectPairedOwnerActive(desk.call, team.shared_id);
    await expectPairedOwnerActive(tablet.call, team.shared_id);
    await expect(peer.getByRole("heading", { name: "Personal workspace access" })).toBeVisible();
    const pairingsAfterCancel = (await fresh.call("devices.pairings", {})) as PendingPairing[];
    expect(pairingsAfterCancel.map((invite) => invite.id).sort()).toEqual(
      [unusedOwnerInvite.id, unusedMemberInvite.id].sort(),
    );

    // Concurrent changes invalidate the open review instead of applying a stale revocation.
    await reviewButton.click();
    await expect(deskCheckbox).not.toBeChecked();
    await deskCheckbox.click();
    await fresh.call("devices.rename", { id: desk.device_id, name: "Renamed desk laptop" });
    await endButton.click();
    await expect(dialog.getByRole("alert")).toHaveText(
      "Owner access changed. Review the current devices and codes.",
    );
    await expect(endButton).toHaveCount(0);
    await expect(deskCheckbox).toBeDisabled();
    await expectPairedOwnerActive(desk.call, team.shared_id);

    // Refreshing loads the new revision and revokes only the selected owner device plus unused owner codes.
    await dialog.getByRole("button", { name: "Review again", exact: true }).click();
    const renamedCheckbox = dialog.getByRole("checkbox", { name: "Renamed desk laptop" });
    await expect(renamedCheckbox).toBeVisible();
    await expect(renamedCheckbox).not.toBeChecked();
    await expect(dialog.getByRole("alert")).toHaveCount(0);
    await renamedCheckbox.click();
    await endButton.click();
    await expect(dialog.getByRole("status")).toHaveText("Owner access was ended.");
    await expect(endButton).toHaveCount(0);
    await dialog.getByRole("button", { name: "Done", exact: true }).click();
    await expect(dialog).toHaveCount(0);

    // The revoked paired owner loses its live desktop session and every API call with its token is denied.
    await expect(peer.getByRole("heading", { name: /does not know this device/ })).toBeVisible();
    await expect(desk.call("people.me", {}, team.shared_id)).rejects.toThrow(revokedError);
    await expect(desk.call("workspaces.list", {}, team.shared_id)).rejects.toThrow(revokedError);
    const deniedReply = await fetch(`${fresh.url}/api/op/people.me`, {
      method: "POST",
      headers: { authorization: `Bearer ${desk.token}`, "content-type": "application/json" },
      body: "{}",
    });
    expect(deniedReply.status).toBe(401);

    // The unused owner code can no longer be redeemed, while unselected owner, member, member code and host remain active.
    const redeemCancelled = await fetch(`${fresh.url}/api/pair`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: unusedOwnerInvite.code }),
    });
    expect(redeemCancelled.ok).toBe(false);
    await expectPairedOwnerActive(tablet.call, team.shared_id);
    await expect(member.call("people.me", {}, team.shared_id)).resolves.toMatchObject({ role: "member" });
    const pairingsAfterRevoke = (await fresh.call("devices.pairings", {})) as PendingPairing[];
    expect(pairingsAfterRevoke.map((invite) => invite.id)).toEqual([unusedMemberInvite.id]);
    expect((await fresh.call("people.me", {})) as Me).toMatchObject({ role: "owner", host_owner: true });

    // Reopening shows only the remaining paired owner, hides the action until selected, and ends cleanly when revoked.
    await reviewButton.click();
    await expect(deviceList.getByRole("listitem")).toHaveCount(1);
    await expect(tabletCheckbox).not.toBeChecked();
    await expect(codeList).toHaveCount(0);
    await expect(endButton).toHaveCount(0);
    await tabletCheckbox.click();
    await expect(endButton).toBeVisible();
    await tabletCheckbox.click();
    await expect(endButton).toHaveCount(0);

    await tabletCheckbox.click();
    await endButton.click();
    await expect(dialog.getByRole("status")).toHaveText("Owner access was ended.");
    await dialog.getByRole("button", { name: "Done", exact: true }).click();
    await expect(dialog).toHaveCount(0);

    await expect(tablet.call("people.me", {}, team.shared_id)).rejects.toThrow(revokedError);
    expect((await fresh.call("people.me", {})) as Me).toMatchObject({ role: "owner", host_owner: true });

    await reviewButton.click();
    await expect(dialog.getByText("No other device has owner access.")).toBeVisible();
    await expect(deviceList).toHaveCount(0);
    await expect(codeList).toHaveCount(0);
    await expect(endButton).toHaveCount(0);
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(dialog).toHaveCount(0);
  } finally {
    await peer.close();
  }
});
