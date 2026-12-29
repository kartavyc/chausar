import type { Page } from "@playwright/test";
import type { DeviceTeam, Pairing, PairStart } from "../../src/contracts";
import { expect, type Stage } from "./fixtures";

export async function readerTeam(app: Stage) {
  const original = await app.workspace("Reader fixtures");
  return (await app.call(
    "devices.team_create",
    {
      id: "reader-team",
      shared: { name: "Shared handover" },
      first: { name: "Indira’s desk" },
      second: { name: "Omi’s desk" },
      first_name: "Indira",
      second_name: "Omi",
    },
    original,
  )) as DeviceTeam;
}

// Redeem a different one-time invitation in each isolated browser, including the
// linked one. Reusing a login would hide failures in the server's reader mapping.
export async function joinReader(
  app: Stage,
  team: DeviceTeam,
  page: Page,
  reader: "member" | "peer" | "viewer" | { linkedTo: string },
) {
  const ws = team.shared_id;
  const access: PairStart =
    reader === "member" || typeof reader === "object"
      ? {
          name: team.first_name,
          team_id: team.id,
          role: "member",
          workspaces: [ws, team.first_id],
          additional_device_for: reader === "member" ? undefined : reader.linkedTo,
        }
      : { name: team.first_name, role: reader === "viewer" ? "viewer" : "member", workspaces: [ws] };
  const invite = (await app.call("devices.pair_start", { ...access, origin: app.url }, ws)) as Pairing;
  await page.goto(invite.url!);
  await expect(page.getByText("Shared handover", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Join server" }).click();
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  const token = await page.evaluate(
    () => JSON.parse(localStorage.getItem("chausar.servers")!).servers[0].token as string,
  );
  const post = (op: string, data: object) =>
    page.request.post(app.url + "/api/op/" + op, {
      headers: { authorization: "Bearer " + token, "x-chausar-workspace": ws },
      data,
    });
  const { ok } = await (await post("people.me", {})).json();
  expect(ok).toMatchObject({ role: access.role, device_id: expect.any(String) });
  return { id: ok.device_id as string, post };
}
