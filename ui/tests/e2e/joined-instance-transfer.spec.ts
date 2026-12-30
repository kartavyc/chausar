import { openSidebarTools } from "./sidebar-tools";
import { readFile } from "node:fs/promises";
import type { Agent, InstanceExported, InstancePreview, Pairing, Skill } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test, type Stage } from "./fixtures";

const desktop = "http://tauri.localhost";
const title = "Transfer agents between servers";
const instructions = "Compare the print proof with the trim guide.";
const memory = "Private fixture memory for the print studio.";
const file = "Private fixture file for the print studio.";
const routine = "Private fixture routine for the print studio.";
const personalSetting = "Fixture personal preference for the print studio.";
const blockedText = "fixture-password-value";
const exportInput = { include_settings: false };
type Joined = { device_id: string; token: string; role: Pairing["role"] };

async function sourceTemplates(engine: Stage, workspace: string) {
  const skill = (await engine.call(
    "skills.save",
    { name: "check-trim", description: "Check the trim", body: "Check the crop marks." },
    workspace,
  )) as Skill;
  const agent = (await engine.call(
    "agents.create",
    {
      name: "Proof checker",
      instructions,
      skills: [skill.id],
      wait_for_ai: true,
      network: true,
      autonomy: "autonomous",
      tools: ["*"],
    },
    workspace,
  )) as Agent;
  await engine.call("agents.create", { name: "Binding guide", wait_for_ai: true }, workspace);
  await engine.call(
    "agents.create",
    { name: "Private template", instructions: `password=${blockedText}`, wait_for_ai: true },
    workspace,
  );
  await engine.call("memory.save", { text: memory, subject: "fixture.print-brief" }, workspace);
  await engine.call("files.write", { path: "private-proof.txt", text: file }, workspace);
  await engine.call("settings.set", { key: "fixture.private-preference", value: personalSetting });
  await engine.call(
    "routines.save",
    {
      title: routine,
      schedule: { cron: "0 9 * * 1", timezone: "UTC" },
      do: { agent_id: agent.id, prompt: "Check the next print proof." },
      paused: true,
    },
    workspace,
  );
  return agent;
}

function invite(engine: Stage, role: Pairing["role"], workspace: string) {
  return engine.call("devices.pair_start", {
    name: `Fixture ${role} desktop`,
    role,
    origin: engine.url,
    ...(role === "owner" ? { every: true } : { workspaces: [workspace] }),
  }) as Promise<Pairing>;
}

function operation(engine: Stage, token: string, workspace: string, op: string, input: object) {
  return fetch(`${engine.url}/api/op/${op}`, {
    method: "POST",
    headers: {
      origin: desktop,
      "content-type": "application/json",
      authorization: `Bearer ${token}`,
      "x-chausar-workspace": workspace,
    },
    body: JSON.stringify(input),
  });
}

async function ok<T>(response: Response | Promise<Response>): Promise<T> {
  const reply = await response;
  expect(reply.ok).toBe(true);
  return ((await reply.json()) as { ok: T }).ok;
}

function upload(engine: Stage, token: string, workspace: string, zip: ArrayBuffer) {
  return fetch(engine.url + "/transfer/in", {
    method: "POST",
    headers: {
      origin: desktop,
      authorization: `Bearer ${token}`,
      "x-chausar-workspace": workspace,
      "x-chausar-size": String(zip.byteLength),
    },
    body: zip,
  });
}

async function redeem(engine: Stage, { code }: Pairing) {
  const post = (suffix: string, body: object) =>
    fetch(engine.url + "/api/pair" + suffix, {
      method: "POST",
      headers: { origin: desktop, "content-type": "application/json" },
      body: JSON.stringify(body),
    });
  const { revision } = await ok<{ revision: string }>(post("/preview", { code }));
  return ok<Joined>(post("", { code, revision, platform: "desktop" }));
}

async function assertImported(engine: Stage, workspace: string, original: Agent) {
  const agents = ((await engine.call("agents.list", {}, workspace)) as Agent[]).filter(
    (agent) => !agent.lead,
  );
  expect(agents).toHaveLength(1);
  const [copy] = agents;
  expect(copy).toMatchObject({
    name: original.name,
    instructions: original.instructions,
    state: "paused",
    autonomy: "suggest",
    network: false,
    tools: ["view.show"],
  });
  expect(copy!.id).not.toBe(original.id);
  const skills = (await engine.call("skills.list", {}, workspace)) as Skill[];
  expect(skills.filter((skill) => skill.origin === "import")).toMatchObject([
    { id: copy!.skills![0], name: "check-trim", state: "draft", proposed: { body: "Check the crop marks." } },
  ]);
  expect(copy!.skills).not.toEqual(original.skills);
  for (const op of ["runs.list", "routines.list", "memory.list", "files.list"])
    expect(await engine.call(op, {}, workspace)).toEqual([]);
}

function assertPortable(zip: Buffer, source: Agent) {
  // Server transfer ZIPs contain a single stored manifest. Positive checks
  // make the absence assertions meaningful without unpacking to disk.
  expect(zip.subarray(0, 4)).toEqual(Buffer.from([0x50, 0x4b, 3, 4]));
  const text = zip.toString("utf8");
  expect(text).toContain('"format":"chausar-instance-transfer"');
  expect(text).toContain(instructions);
  for (const value of [
    source.id,
    memory,
    file,
    "private-proof.txt",
    routine,
    personalSetting,
    blockedText,
    "Private template",
    "autonomous",
  ])
    expect(text).not.toContain(value);
}

test("a joined desktop owner reviews a server ZIP in the selected workspace and can export from the joined server", async ({
  page,
  fresh,
  second,
}) => {
  test.setTimeout(60_000);
  const here = await fresh.workspace("Print studio");
  const target = await second.workspace("Proofing room");
  const other = await second.workspace("Binding room");
  const original = await sourceTemplates(fresh, here);
  const pairing = await invite(second, "owner", target);
  await desktopComputers(page, fresh, here, []);

  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const workspace = page.getByRole("button", { name: /^Workspace: / });
  const section = page.getByRole("region", { name: title });
  const openTransfer = async () => {
    await openSidebarTools(page);
    await page
      .getByRole("navigation", { name: "Main" })
      .getByRole("link", { name: "Agents", exact: true })
      .click();
    await button("Import or export agents").click();
    await button(title).click();
    await expect(page.getByRole("group", { name: title })).toBeFocused();
  };
  const chooseWorkspace = async (name: string) => {
    await workspace.click();
    await page.getByRole("menuitemcheckbox", { name, exact: true }).click();
    await expect(button("Workspace: " + name)).toBeVisible();
  };
  const save = async () => {
    const [download] = await Promise.all([
      page.waitForEvent("download"),
      section.getByRole("button", { name: "Download ZIP" }).click(),
    ]);
    expect(download.suggestedFilename()).toBe("chausar-transfer.zip");
    return {
      name: download.suggestedFilename(),
      mimeType: "application/zip",
      buffer: await readFile(await download.path()),
    };
  };

  await page.goto(desktop + "/");
  await button("Look around first").click();
  await openTransfer();
  await section.getByRole("button", { name: "Prepare ZIP" }).click();
  const archive = await save();
  assertPortable(archive.buffer, original);

  await workspace.click();
  await page.getByRole("menuitem", { name: "Join by invitation" }).click();
  await page.getByLabel("One-time invitation link").fill(pairing.url!);
  await button("Review invitation").click();
  await expect(page.getByText("Owner · You will have full administrative access.")).toBeVisible();
  const [joined] = await Promise.all([
    page.waitForResponse((response) => response.url() === second.url + "/api/pair"),
    button("Join server").click(),
  ]);
  expect(joined.ok()).toBe(true);
  const { ok: device } = (await joined.json()) as { ok: Joined };
  await button("Look around first").click();
  await chooseWorkspace("Proofing room");
  await openTransfer();
  const host = new URL(second.url).host;
  await expect(section.getByText(`Server · ${host}`, { exact: true })).toBeVisible();
  await expect(section.getByRole("heading", { name: "Import into Proofing room" })).toBeVisible();
  const pick = section.getByLabel("Agent transfer ZIP");
  const proof = section.getByRole("checkbox", { name: "Proof checker", exact: true });
  const apply = section.getByRole("button", { name: "Import selection" });
  await pick.setInputFiles(archive);
  await expect(proof).not.toBeChecked();
  await expect(apply).toBeDisabled();
  await proof.check();
  await chooseWorkspace("Binding room");
  await openTransfer();
  await expect(section.getByRole("heading", { name: "Import into Binding room" })).toBeVisible();
  await expect(apply).toHaveCount(0);
  expect((await second.call("agents.list", {}, other)) as Agent[]).not.toContainEqual(
    expect.objectContaining({ name: original.name }),
  );

  await chooseWorkspace("Proofing room");
  await openTransfer();
  await expect(apply).toHaveCount(0);
  await pick.setInputFiles(archive);
  await expect(proof).not.toBeChecked();
  await expect(section.getByRole("checkbox", { name: "Binding guide" })).toBeVisible();
  await proof.check();
  await apply.click();
  await expect(section.getByText("Agents added · Proof checker")).toBeVisible();
  await assertImported(second, target, original);

  await section.getByRole("button", { name: "Prepare ZIP" }).click();
  const roundTrip = await save();
  assertPortable(roundTrip.buffer, original);
  expect(roundTrip.buffer.toString("utf8")).not.toContain("Binding guide");
  await pick.setInputFiles(archive);
  await proof.check();
  await workspace.click();
  await page.getByRole("menuitem", { name: "Server", exact: true }).press("ArrowRight");
  await page.getByRole("menuitemcheckbox", { name: "This computer", exact: true }).click();
  await expect(button("Workspace: Print studio")).toBeVisible();
  await openTransfer();
  await expect(apply).toHaveCount(0);
  await workspace.click();
  await page.getByRole("menuitem", { name: "Server", exact: true }).press("ArrowRight");
  await page.getByRole("menuitemcheckbox", { name: host, exact: true }).click();
  await expect(button("Workspace: Proofing room")).toBeVisible();
  await openTransfer();
  await expect(apply).toHaveCount(0);
  await pick.setInputFiles(archive);
  await proof.check();
  await second.call("devices.revoke", { id: device.device_id });
  await expect(page.getByRole("heading", { name: /does not know this device/ })).toBeVisible();
  await expect(section).toHaveCount(0);
  await assertImported(second, target, original);
});

test("loopback server ZIP operations refuse stale, scoped and revoked access", async ({ fresh, second }) => {
  const here = await fresh.workspace("Archive studio");
  const target = await second.workspace("Review studio");
  const other = await second.workspace("Spare studio");
  const original = await sourceTemplates(fresh, here);
  const source = await redeem(fresh, await invite(fresh, "owner", here));
  const exported = await ok<InstanceExported>(
    operation(fresh, source.token, here, "transfer.instance_export", exportInput),
  );
  const download = await fetch(fresh.url + exported.url, { headers: { origin: desktop } });
  expect(download.ok).toBe(true);
  const zip = await download.arrayBuffer();
  assertPortable(Buffer.from(zip), original);
  expect((await fetch(fresh.url + exported.url)).status).toBe(404);

  const owner = await redeem(second, await invite(second, "owner", target));
  const { id, received } = await ok<{ id: string; received: number }>(
    upload(second, owner.token, target, zip),
  );
  expect(received).toBe(zip.byteLength);
  const preview = await ok<InstancePreview>(
    operation(second, owner.token, target, "transfer.instance_preview", { file_id: id }),
  );
  const key = preview.agents.find((agent) => agent.name === original.name)!.key;
  const apply = { file_id: id, seen: preview.seen, keys: [key], ...exportInput };
  expect((await operation(second, owner.token, other, "transfer.instance_apply", apply)).status).toBe(409);
  expect((await operation(fresh, source.token, here, "transfer.instance_apply", apply)).status).toBe(409);
  expect((await operation(second, second.token, target, "transfer.instance_apply", apply)).status).toBe(409);

  for (const role of ["member", "viewer"] as const) {
    const guest = await redeem(second, await invite(second, role, target));
    expect(guest.role).toBe(role);
    expect((await upload(second, guest.token, target, zip)).status).toBe(403);
    for (const [op, input] of [
      ["transfer.instance_export", exportInput],
      ["transfer.instance_preview", { file_id: id }],
      ["transfer.instance_apply", apply],
    ] as const) {
      const denied = await operation(second, guest.token, target, op, input);
      expect(denied.status).toBe(403);
      const body = await denied.json();
      expect(body).not.toHaveProperty("ok");
      expect(JSON.stringify(body)).not.toContain(original.name);
    }
  }

  const deniedOrigin = await fetch(second.url + "/api/op/transfer.instance_apply", {
    method: "POST",
    headers: {
      origin: "https://untrusted.invalid",
      authorization: `Bearer ${owner.token}`,
      "content-type": "application/json",
      "x-chausar-workspace": target,
    },
    body: JSON.stringify(apply),
  });
  expect(deniedOrigin.status).toBe(403);
  expect(((await second.call("agents.list", {}, target)) as Agent[]).filter((agent) => !agent.lead)).toEqual(
    [],
  );
  // Pairing the two readers changed who can see the arriving agents.
  expect((await operation(second, owner.token, target, "transfer.instance_apply", apply)).status).toBe(409);
  const current = await ok<InstancePreview>(
    operation(second, owner.token, target, "transfer.instance_preview", { file_id: id }),
  );
  expect(current.seen).not.toBe(preview.seen);
  apply.seen = current.seen;
  await ok(operation(second, owner.token, target, "transfer.instance_apply", apply));
  expect((await operation(second, owner.token, target, "transfer.instance_apply", apply)).status).toBe(409);
  await assertImported(second, target, original);

  const pending = await ok<InstanceExported>(
    operation(second, owner.token, target, "transfer.instance_export", exportInput),
  );
  const staged = await ok<{ id: string }>(upload(second, owner.token, target, zip));
  const review = await ok<InstancePreview>(
    operation(second, owner.token, target, "transfer.instance_preview", { file_id: staged.id }),
  );
  await second.call("devices.revoke", { id: owner.device_id });
  expect((await fetch(second.url + pending.url)).status).toBe(404);
  expect((await upload(second, owner.token, target, zip)).status).toBe(401);
  expect((await operation(second, owner.token, target, "transfer.instance_export", exportInput)).status).toBe(
    401,
  );
  expect(
    (await operation(second, owner.token, target, "transfer.instance_preview", { file_id: staged.id }))
      .status,
  ).toBe(401);
  const finalApply = { ...apply, file_id: staged.id, seen: review.seen };
  expect((await operation(second, owner.token, target, "transfer.instance_apply", finalApply)).status).toBe(
    401,
  );
  await assertImported(second, target, original);
});
