import type { Page } from "@playwright/test";
import type { Conversation, Message, Pairing, Run, RunCall } from "../../src/contracts";
import { KEYS, expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const tool = (name: string, input: Record<string, unknown>) => () => ({ tool: { name, input } });

async function openDesktop(page: Page, app: Stage, token: string, workspace: string, path: string) {
  await page.addInitScript(
    ({ url, token, workspace }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      sessionStorage.setItem("chausar.window-workspace." + new URL(url).host, workspace);
    },
    { url: app.url, token, workspace },
  );
  await page.goto(app.url + path);
}

async function viewer(app: Stage, workspace: string) {
  const { code } = (await app.call("devices.pair_start", {
    role: "viewer",
    name: "Review desk",
    workspaces: [workspace],
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(response.ok).toBe(true);
  return ((await response.json()) as { ok: { token: string } }).ok.token;
}

test("desktop run details recover the delegation, tool outcomes, delivery and review after restart", async ({
  fresh: app,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Sample events desk");
  const other = await app.workspace("Separate events desk");
  const { id, agent_ids } = (await app.call(
    "conversations.create",
    { title: "Envelope review" },
    ws,
  )) as Conversation;
  await app.call("agents.update", { id: agent_ids[0], finish_check: true }, ws);
  await app.call("agents.create", { name: "Asha" }, ws);
  await app.call("agents.create", { name: "Ravi" }, ws);

  const request = "Prepare the envelope checklist PROMPT_MARKER";
  const firstTask = "Check the address list";
  const secondTask = "Count envelopes";
  const ready = "Address count confirmed.";
  const checked = "Envelope count verified.";
  const delivered = "The envelope checklist is ready.";
  const path = "Envelope checklist.txt";
  const original = "Six envelopes are ready for the sample event.";
  const privateRead = "TOOL_ARGUMENT_MARKER.txt";
  await app.call("files.write", { path: privateRead, text: "TOOL_OUTPUT_MARKER" }, ws);
  const first = Promise.withResolvers<void>();
  const second = Promise.withResolvers<void>();
  app.ai.asked = [];
  app.ai.turns.push(
    {
      when: request,
      steps: [
        tool("tasks.delegate", { agent: "Asha", title: firstTask }),
        tool("tasks.delegate", { agent: "Ravi", title: secondTask }),
        () => ({ text: "The checks are assigned." }),
      ],
    },
    {
      when: firstTask,
      steps: [
        tool("files.read", { path: privateRead }),
        async () => {
          await first.promise;
          return { text: ready };
        },
      ],
    },
    {
      when: secondTask,
      steps: [
        tool("files.read", { path: "MISSING_ARGUMENT_MARKER.txt" }),
        tool("files.list", {}),
        async () => {
          await second.promise;
          return { text: checked };
        },
      ],
    },
    { when: ready, steps: [() => ({ text: "The address check is in." })] },
    {
      when: checked,
      steps: [
        tool("files.write", { path, text: original, attach_to_reply: true }),
        tool("runs.plan", { steps: [{ text: "PLAN_INPUT_MARKER", state: "active" }] }),
        () => ({ text: delivered }),
      ],
    },
  );

  const { run_id } = (await app.call("messages.send", { conversation_id: id, text: request }, ws)) as {
    run_id: string;
  };
  const root = () => app.call("runs.get", { id: run_id }, ws) as Promise<Run>;
  const chat = "/chat/" + id;
  const detail = chat + "?panel=run:" + run_id;
  const panel = page.locator("[data-panel]");
  try {
    await expect
      .poll(root)
      .toMatchObject({ state: "waiting", waiting: [{ kind: "task" }, { kind: "task" }] });
    await openDesktop(page, app, app.token, ws, detail);
    const delegation = panel.getByRole("region", { name: "Delegation" });
    await expect(delegation.getByRole("button")).toHaveText([/Asha/, /Ravi/]);
    await expect(
      panel.getByRole("region", { name: "What is holding this up" }).getByRole("listitem"),
    ).toHaveCount(2);
    first.resolve();
    await expect
      .poll(async () => (await root()).waiting)
      .toMatchObject([{ kind: "task", title: secondTask }]);
    second.resolve();
    await expect.poll(root).toMatchObject({
      state: "done",
      result: delivered,
      plan: [{ state: "active" }],
    });
  } finally {
    first.resolve();
    second.resolve();
  }

  const messages = (await app.call("messages.list", { conversation_id: id }, ws)) as Message[];
  const reply = messages.find(
    (m) => m.run_id === run_id && m.parts.some((p) => p.type === "text" && p.text === delivered),
  )!;
  const files = reply.parts.filter((p) => p.type === "file");
  expect(files).toMatchObject([{ name: path, version: 1 }]);
  await app.call("files.write", { path, text: "Newer draft", expect_version: 1 }, ws);
  const children = (await app.call("runs.list", { parent_run_id: run_id }, ws)) as Run[];
  const ravi = children.find((r) => r.title === secondTask)!;
  const calls = () => app.call("runs.calls", { id: ravi.id }, ws) as Promise<RunCall[]>;
  const recorded = await calls();
  expect(recorded.map(({ name, state }) => [name, state])).toEqual([
    ["files.read", "failed"],
    ["files.list", "done"],
  ]);
  const requests = app.ai.asked.length;
  await page.goto("about:blank");
  await app.kill();
  await app.restart();
  await page.goto(app.url + detail);

  const delegation = panel.getByRole("region", { name: "Delegation" });
  await expect(delegation.getByRole("button")).toHaveText([/Asha/, /Ravi/]);
  await expect(panel.getByText("A plan step is still marked open.")).toBeVisible();
  await panel.getByText("Run status history", { exact: true }).click();
  await expect(panel.getByRole("list", { name: "Run status history" })).toContainText(
    /Working.*Waiting.*Working.*Done/s,
  );
  const delivery = panel.getByRole("region", { name: "Delivered" });
  await expect(delivery).toContainText(delivered);
  await expect(panel).not.toContainText(/PROMPT_MARKER|PLAN_INPUT_MARKER/);
  await expect(delivery.getByRole("link", { name: "Open reply" })).toHaveAttribute(
    "href",
    chat + "?message=" + reply.id,
  );
  await delivery.getByRole("button", { name: /Envelope checklist\.txt.*Version 1/ }).click();
  const preview = page.getByRole("dialog", { name: path });
  await expect(preview).toContainText(original);
  await expect(preview).not.toContainText("Newer draft");
  await page.keyboard.press("Escape");
  await expect(preview).toBeHidden();

  await delegation.getByRole("button", { name: /Ravi/ }).click();
  await expect(page).toHaveURL(new RegExp("panel=run(?:%3A|:)" + ravi.id));
  const list = panel.getByRole("list", { name: "Recorded calls" });
  await panel.getByRole("switch", { name: "Show exact tool names" }).click();
  const rows = list.getByRole("listitem");
  await expect(rows).toHaveText([/files\.read.*Did not work/s, /files\.list.*Done/s]);
  await expect(list.getByRole("button")).toHaveCount(0);
  await expect(panel).not.toContainText("MISSING_ARGUMENT_MARKER");
  await delegation.getByRole("button", { name: /Asha/ }).click();
  await expect(list.getByRole("listitem")).toHaveText([/files\.read.*Done/s]);
  await expect(list.getByRole("button")).toHaveCount(0);
  await expect(panel).not.toContainText(/TOOL_ARGUMENT_MARKER|TOOL_OUTPUT_MARKER/);

  const token = await viewer(app, ws);
  const outsider = await viewer(app, other);
  const reader = await browser.newPage();
  try {
    await reader.addInitScript(() =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
    );
    await openDesktop(reader, app, token, ws, detail);
    const allowed = reader.locator("[data-panel]");
    await expect(allowed.getByRole("region", { name: "काम किसे सौंपा गया" })).toContainText("Ravi");
    await allowed.getByRole("link", { name: "जवाब खोलें" }).click();
    await expect(reader).toHaveURL(app.url + chat + "?message=" + reply.id);
    await expect(reader.getByRole("article").getByText(delivered, { exact: true })).toBeVisible();
  } finally {
    await reader.close();
  }
  const outside = await browser.newPage();
  try {
    await openDesktop(outside, app, outsider, other, detail);
    const restricted = outside.locator("[data-panel]");
    await expect(restricted.getByRole("alert")).toBeVisible();
    await expect(restricted).not.toContainText(/Asha|Ravi|checklist/);
    const read = caller(app.url, outsider);
    await expect(read("runs.helpers", { scope: "run", id: run_id }, ws)).rejects.toThrow();
    await expect(read("runs.calls", { id: ravi.id }, other)).rejects.toThrow();
  } finally {
    await outside.close();
  }

  expect(app.ai.asked).toHaveLength(requests);
  expect(await calls()).toEqual(recorded);
});
