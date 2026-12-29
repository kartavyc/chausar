import type { Agent, Approval, Conversation, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const tool = "agents.propose_profile";
const review = "Review agent profile changes";

async function studio(app: Stage) {
  const workspace = await app.workspace("Sample bindery");
  const agent = (await app.call(
    "agents.create",
    { name: "Leena", role: "Intake assistant", instructions: "Record the binding request." },
    workspace,
  )) as Agent;
  const chat = (await app.call("conversations.create", { title: "Bindery desk" }, workspace)) as Conversation;
  const profile = () => app.call("agents.get", { id: agent.id }, workspace);
  const requests = async () =>
    ((await app.call("approvals.list", {}, workspace)) as Approval[]).filter(
      (approval) => approval.tool === tool,
    );
  const script = (prompt: string, changes: Record<string, unknown>) => {
    app.ai.turns.push({
      when: prompt,
      steps: [
        () => ({ tool: { name: "agents.list", input: {} } }),
        () => ({ tool: { name: tool, input: { id: agent.id, changes } } }),
        () => ({ text: "The profile proposal is ready to review." }),
      ],
    });
  };
  return { agent, chat, workspace, profile, requests, script };
}

test("the owner can review the exact teammate edits in chat before saving them", async ({
  app,
  page,
  browser,
}) => {
  const { agent, chat, workspace, profile, requests, script } = await studio(app);
  const instructions = [
    "Check the binding supplies and record the count before packing.",
    ...Array.from({ length: 8 }, (_, i) => `Record the condition of sample batch ${i + 1}.`),
    "Confirm the buckle count with the studio lead before sending the final list.",
  ].join("\n");
  const prompt = "Prepare a profile edit so Leena can coordinate our stock checks.";
  const changes = { role: "Stock coordinator", instructions, notify: "nothing" };
  script(prompt, changes);
  app.ai.asked = [];
  const path = "/chat/" + chat.id;
  await app.open(page, path, workspace);
  const composer = page.locator("textarea[data-message]").last();
  await composer.fill(prompt);
  await composer.press("Enter");

  const card = page.getByRole("article", { name: review });
  const save = card.getByRole("button", { name: "Save changes", exact: true });
  await expect(save).toBeVisible();
  expect(
    app.ai.asked?.some((body) => body.tools?.some((item) => item.name === "agents__propose_profile")),
  ).toBe(true);
  await expect(card.getByText(agent.name, { exact: true })).toBeVisible();
  await expect(card.getByText("Intake assistant", { exact: true })).toBeVisible();
  await expect(card.getByText("Stock coordinator", { exact: true })).toBeVisible();
  await expect(card.getByText("Record the binding request.", { exact: true })).toBeVisible();
  await expect(card.getByText(instructions, { exact: true })).toBeVisible();
  expect(await profile()).toMatchObject({ role: agent.role, instructions: agent.instructions });

  const pending = (await requests()).find((a) => a.state === "pending")!;
  expect(pending.input).toEqual({ id: agent.id, changes });
  await expect(app.call(tool, pending.input, workspace)).rejects.toThrow(/owner review/i);
  await expect(
    app.call(
      "approvals.answer",
      { id: pending.id, approve: true, seen: pending.facts.bound, remember: "tool" },
      workspace,
    ),
  ).rejects.toThrow(/just once/i);

  const reader = await browser.newPage();
  try {
    const { code } = (await app.call("devices.pair_start", {
      name: "Bindery viewer",
      role: "viewer",
      workspaces: [workspace],
    })) as Pairing;
    const pair = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
    });
    expect(pair.ok).toBe(true);
    const { ok } = (await pair.json()) as { ok: { token: string } };
    const read = caller(app.url, ok.token);
    await reader.addInitScript(
      ([host, id]) => sessionStorage.setItem("chausar.window-workspace." + host, id),
      [new URL(app.url).host, workspace] as const,
    );
    await reader.goto(app.url + "/#token=" + ok.token);
    await expect(reader.getByRole("navigation", { name: "Main" })).toBeVisible();
    await reader.goto(app.url + path);
    await expect(reader.getByText(prompt, { exact: true })).toBeVisible();
    await expect(reader.getByRole("button", { name: /Save changes|Reject/ })).toHaveCount(0);
    await expect(reader.getByText("Stock coordinator", { exact: true })).toHaveCount(0);
    const readApproval = (await read("approvals.get", { id: pending.id }, workspace)) as Approval;
    expect(readApproval.input).toEqual({});
    expect(readApproval.facts.shown ?? []).toEqual([]);
    if (pending.actor.kind !== "agent") throw new Error("The model must have requested approval");
    const calls = await read("runs.calls", { id: pending.actor.run_id }, workspace);
    expect(JSON.stringify(calls)).not.toContain("Stock coordinator");
    await expect(
      read("approvals.answer", { id: pending.id, approve: true, seen: pending.facts.bound }, workspace),
    ).rejects.toThrow(/does not allow/i);
  } finally {
    await reader.close();
  }

  await page.reload();
  await expect(save).toBeVisible();
  await save.click();
  await expect(card.getByText("Profile changes saved", { exact: true })).toBeVisible();
  expect(await profile()).toMatchObject({ name: agent.name, ...changes });
  await expect(save).toHaveCount(0);
  await page.goto(app.url + "/agents/" + agent.id);
  await expect(page.getByRole("textbox", { name: "How it should work" })).toHaveValue(instructions);
});

test("an obsolete profile proposal cannot overwrite the settings form, and the owner can reject it", async ({
  app,
  page,
}) => {
  const { agent, chat, workspace, profile, requests, script } = await studio(app);
  const prompt = "Propose making Leena the dispatch coordinator.";
  script(prompt, { role: "Dispatch coordinator", instructions: "Label today's dispatch bundles." });
  await app.open(page, "/chat/" + chat.id, workspace);
  const composer = page.locator("textarea[data-message]").last();
  await composer.fill(prompt);
  await composer.press("Enter");
  const card = page.getByRole("article", { name: review });
  const save = card.getByRole("button", { name: "Save changes", exact: true });
  const reject = card.getByRole("button", { name: "Reject", exact: true });
  await expect(save).toBeVisible();

  const settings = await page.context().newPage();
  try {
    await app.open(settings, "/agents/" + agent.id, workspace);
    const field = settings.getByRole("textbox", { name: "How it should work" });
    await field.fill("Check stock again before promising a pickup.");
    await field.blur();
    await expect
      .poll(profile)
      .toMatchObject({ instructions: "Check stock again before promising a pickup." });
    await save.click();
    await expect(card.getByText("This request changed. Ask the agent to make a new request.")).toBeVisible();
    expect(await profile()).toMatchObject({
      role: agent.role,
      instructions: "Check stock again before promising a pickup.",
    });

    await reject.click();
    await expect(card.getByText("Profile changes rejected", { exact: true })).toBeVisible();
    expect(await requests()).toEqual([expect.objectContaining({ state: "declined" })]);
    await expect(save).toHaveCount(0);
    expect(await profile()).toMatchObject({
      role: agent.role,
      instructions: "Check stock again before promising a pickup.",
    });
  } finally {
    await settings.close();
  }
});

test("a saved profile catches up after the completion event is lost without approving twice", async ({
  app,
  page,
}) => {
  const { agent, chat, workspace, profile, requests, script } = await studio(app);
  const prompt = "Give Leena the job of checking shipments.";
  const role = "Shipment reviewer";
  script(prompt, { role });
  await app.call("messages.send", { conversation_id: chat.id, text: prompt }, workspace);
  await expect.poll(requests).toMatchObject([{ state: "pending" }]);
  const [pending] = await requests();
  let answers = 0;
  let hold = true;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let approved: Approval | undefined;
    let answerId: number | undefined;
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "approvals.answer") {
        ++answers;
        answerId = frame.id;
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (answers && (frame.event || frame.signal)) return;
      if (frame.ok?.id === pending!.id) {
        if (frame.id === answerId) approved = frame.ok;
        // The initial read sees the acknowledgement, not the later result.
        if (hold && approved) return socket.send(JSON.stringify({ ...frame, ok: approved }));
      }
      socket.send(raw);
    });
  });
  await app.open(page, "/chat/" + chat.id, workspace);
  const card = page.getByRole("article", { name: review });
  await card.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(card.getByText("Approved, awaiting result", { exact: true })).toBeVisible();
  await expect.poll(profile).toMatchObject({ id: agent.id, role });
  hold = false;
  await expect(card.getByText("Profile changes saved", { exact: true })).toBeVisible();
  expect(answers).toBe(1);
});
