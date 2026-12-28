import type { Agent } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("creating an autonomous agent needs consent and leaves peers' permissions in place", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Map workshop");
  const defaults = { plan_first: true, steer: false, notify: "nothing" };
  await app.call(
    "agents.set_defaults",
    { previous: await app.call("agents.defaults", {}, ws), defaults },
    ws,
  );
  const peerPermissions = { autonomy: "suggest", network: false, tools: ["agents.list"] };
  const peer = (await app.call("agents.create", { name: "Mira", ...peerPermissions }, ws)) as Agent;
  const list = () => app.call("agents.list", {}, ws) as Promise<Agent[]>;
  const get = (id: string) => app.call("agents.get", { id }, ws) as Promise<Agent>;

  await app.open(page, "/agents", ws);
  await page.getByRole("button", { name: "New agent", exact: true }).click();
  await page.getByRole("dialog").getByText("Researcher", { exact: true }).click();
  const review = page.getByRole("dialog", { name: "Check and add" });
  const nativeTools = /use their own tools to read or change files and run commands/;
  await expect(review.getByText(nativeTools)).toBeVisible();
  await expect(review.getByRole("radio", { name: /^Prepares, then asks/ })).toBeChecked();
  await expect(review.getByRole("switch", { name: /Review the plan/ })).toBeChecked();
  await review.getByRole("radio", { name: /^Runs it alone/ }).click();
  const add = review.getByRole("button", { name: "Add Researcher" });
  const consent = page.getByRole("dialog", { name: "Add Researcher with these permissions?" });
  await add.press("Enter");
  await expect(consent.getByText(/Sends and publishes by itself/)).toBeVisible();
  await expect(consent.getByText(nativeTools)).toBeVisible();
  await consent.getByRole("button", { name: "Cancel" }).click();
  await expect(consent).toHaveCount(0);
  expect((await list()).find((a) => a.name === "Researcher")).toBeUndefined();

  await add.click();
  await consent.getByRole("button", { name: "Allow and add" }).click();
  await expect(page).toHaveURL(/\/agents\/agt_/);
  const id = new URL(page.url()).pathname.split("/").pop()!;
  expect(await get(id)).toMatchObject({ ...defaults, autonomy: "autonomous", network: false });
  expect(await app.call("agents.defaults", {}, ws)).toEqual(defaults);
  expect(await get(peer.id)).toMatchObject(peerPermissions);

  await page.goto(app.url + `/agents/${peer.id}?tab=may`);
  await page.getByRole("radio", { name: /^Runs it alone/ }).click();
  const expand = page.getByRole("dialog", { name: "Let Mira do more?" });
  await expect(expand.getByText("Sending messages, without asking you")).toBeVisible();
  await expect(
    expand.getByText(/can also let programs such as Codex or Claude Code use their own tools/),
  ).toBeVisible();
  await expand.getByRole("button", { name: "Cancel" }).click();
  await expect(expand).toHaveCount(0);

  await page.goto(app.url + "/agents");
  await page.getByRole("link", { name: "Mira", exact: true }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Move to group" }).click();
  const group = page.getByRole("dialog", { name: "Move to group" });
  await group.getByLabel("Group", { exact: true }).fill("Review team");
  await group.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("heading", { name: "Review team" })).toBeVisible();
  expect(await get(peer.id)).toMatchObject({ ...peerPermissions, folder: "Review team" });
});
