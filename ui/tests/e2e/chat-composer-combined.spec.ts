import type { Page } from "@playwright/test";
import type {
  Agent,
  Conversation,
  File,
  McpServer,
  Message,
  MessageSend,
  Pairing,
  QueuedMessage,
  RequestedTool,
  Skill,
} from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { namedAccounts } from "./named-accounts";
import { caller } from "./seed";

test.use({ trace: "off", screenshot: "off", video: "off" });

const fileName = "proof.txt";
const skillName = "review-proof";
const agentName = "Studio reviewer";

async function studio(app: Stage, url: string) {
  const ws = await app.workspace("Synthetic print studio");
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const agent = (await app.call("agents.create", { name: agentName, plan_first: false }, ws)) as Agent;
  const saveSkill = (body: string) =>
    app.call(
      "skills.save",
      { name: skillName, description: "Check a print proof", body },
      ws,
    ) as Promise<Skill>;
  const writeFile = (text: string, expect_version?: number) =>
    app.call("files.write", { path: fileName, text, expect_version }, ws) as Promise<File>;
  const skill = await saveSkill("Check the trim and size.");
  const file = await writeFile("Fictional proof, revision one.");
  const parent = (await app.call(
    "mcp.add",
    { name: "Studio notes", transport: { kind: "http", url } },
    ws,
  )) as McpServer;
  async function account(label: string, token: string) {
    const server = (await app.call("mcp.add_account", { id: parent.id, label, token }, ws)) as McpServer;
    await app.call("mcp.test", { id: server.id }, ws);
    await app.call("mcp.classify", { id: server.id, tool: "lookup", effect: "fetch" }, ws);
    return server.id;
  }
  const team = await account("Team", "local-first");
  const spare = await account("Spare", "local-second");
  const choices = (await app.call("messages.tool_choices", { agent_id: agent.id }, ws)) as RequestedTool[];
  const request = choices.find((x) => x.server_id === team)!;
  const replacement = choices.find((x) => x.server_id === spare)!;
  expect(request).toMatchObject({ agent_id: agent.id, server_id: team, effect: "fetch" });
  expect(replacement).toMatchObject({ agent_id: agent.id, server_id: spare, effect: "fetch" });
  const chat = (await app.call(
    "conversations.create",
    { title: "Review the proof", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  await app.call("conversations.pause", { id: chat.id }, ws);
  const queue = () =>
    app.call("messages.queue", { conversation_id: chat.id }, ws) as Promise<QueuedMessage[]>;
  return { agent, chat, file, queue, replacement, request, saveSkill, skill, writeFile, ws };
}

async function desktop(app: Stage, page: Page, ws: string, chat: string, token = app.token, hindi = false) {
  const path = `/chat/${chat}`;
  await page.addInitScript(
    ({ url, token, ws, hindi }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      const host = new URL(url).host;
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
      sessionStorage.setItem("chausar.window-workspace." + host, ws);
      if (hindi) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" }));
    },
    { url: app.url, token, ws, hindi },
  );
  const sent: MessageSend[] = [];
  const operations: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op) operations.push(frame.op);
      if (frame.op === "messages.send") sent.push(frame.input);
    }),
  );
  await page.goto(app.url + path);
  const composer = page.locator("[data-screen-composer]");
  const box = composer.locator("textarea[data-message]");
  const button = (name: string) => composer.getByRole("button", { name, exact: true });
  async function append(token: string) {
    await box.press("End");
    await box.pressSequentially(` ${token}`);
  }
  const choose = (name: RegExp) => page.getByRole("option", { name }).click();
  return { append, box, button, choose, operations, sent };
}

test("desktop restores four reviewed choices and sends them together to the same agent and account", async ({
  fresh: app,
  page,
}) => {
  const { server, calls, seen, url } = await namedAccounts();
  try {
    const { agent, chat, file, queue, request, skill, ws } = await studio(app, url);
    const checked = seen.length;
    const { append, box, button, choose, sent } = await desktop(app, page, ws, chat.id);
    const controls = page.locator("[data-composer-controls]");
    await expect(controls.getByRole("button")).toHaveCount(4);
    for (const label of ["Attach files", "More actions", "Dictate", "Send"])
      await expect(button(label)).toBeVisible();
    await expect(box).toBeFocused();
    await expect(page.locator("[data-screen-composer]")).toContainText("OpenAI");
    await button("More actions").press("Enter");
    const actions = page.getByRole("menu", { name: "More actions" });
    for (const label of [
      "Browse beside chat",
      "Use computer",
      "Voice mode",
      "AI for this chat",
      "Use a skill",
    ])
      await expect(actions.getByRole("menuitem", { name: label })).toBeVisible();
    await actions.getByRole("menuitem", { name: "AI for this chat" }).press("Enter");
    await expect(page.getByRole("dialog", { name: "AI for this chat" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(button("More actions")).toBeFocused();
    const words = "Compare the proof with the studio notes";
    await box.fill(words);
    await append("@studio");
    await choose(/^Studio reviewer/);
    await append("@skill:review");
    await choose(/^review-proof/);
    await append("@file:proof");
    await expect(page.getByRole("option", { name: /^proof\.txt/ })).toContainText("Version 1");
    await choose(/^proof\.txt/);

    await button("More actions").click();
    await page.getByRole("menuitem", { name: "Choose a connected tool", exact: true }).click();
    const picker = page.getByRole("dialog", { name: "Choose a connected tool" });
    await expect(picker.getByRole("button", { name: /Studio notes · Spare · lookup/ })).toBeVisible();
    await picker.getByLabel("Find a tool or account").fill("team");
    await expect(picker.getByRole("button", { name: /Spare/ })).toHaveCount(0);
    await picker.getByRole("button", { name: /Studio notes · Team · lookup/ }).click();
    await expect(box).toBeFocused();
    await expect(button("Send")).toBeEnabled();
    await button("More actions").click();
    await page.getByRole("menuitem", { name: "Set aside" }).click();
    await page.reload();
    await button("More actions").click();
    await page.getByRole("menuitem", { name: "Saved drafts (1)" }).click();
    const draft = page.getByRole("dialog", { name: "Saved drafts" });
    for (const label of [`@${agentName}`, skillName, fileName, "Studio notes · Team · lookup"])
      await expect(draft).toContainText(label);
    await draft.getByRole("button", { name: "Open draft", exact: true }).click();
    for (const name of [
      `Remove mention of ${agentName}`,
      "Remove requested skill",
      `Remove ${fileName}`,
      "Remove requested tool",
    ])
      await expect(button(name)).toBeVisible();
    await expect(button("Send")).toBeEnabled();
    expect(sent).toEqual([]);
    expect(seen).toHaveLength(checked);

    await button("Send").click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0]).toMatchObject({
      conversation_id: chat.id,
      expected_agents: [agent.id],
      text: words,
      to: [agent.id],
      skills: [skill.id],
      expect_skills: [skill.current!.id],
      files: [file.id],
      expect_files: [{ id: file.id, version: file.version, sha256: file.sha256 }],
      requested_tool: request,
    });
    await expect.poll(queue).toMatchObject([{ text: words, skills: [skill.id], requested_tool: request }]);
    expect(calls).toEqual([]);
    let toolOutputs: unknown[] = [];
    app.ai.turns.push({
      when: words,
      steps: [
        () => ({ tool: { name: "skills.read", input: { name: skillName } } }),
        () => ({ tool: { name: request.tool, input: {} } }),
        (outputs) => {
          toolOutputs = outputs;
          return { text: "The proof and studio notes agree." };
        },
      ],
    });
    await app.call("conversations.resume", { id: chat.id }, ws);
    await expect(page.getByText("The proof and studio notes agree.", { exact: true })).toBeVisible();
    expect(JSON.stringify(toolOutputs[0])).toContain("Check the trim and size.");
    expect(JSON.stringify(toolOutputs[1])).toContain("A match in your notes");
    expect(calls).toEqual(["Bearer local-first"]);
    const messages = (await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
    expect(messages.find((message) => message.sender.kind === "owner")?.parts).toMatchObject([
      { type: "text", text: words },
      { type: "file", file_id: file.id, version: file.version, sha256: file.sha256 },
    ]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});

test("Hindi desktop requires a fresh review when the mention, skill, file and account change", async ({
  fresh: app,
  page,
}) => {
  const { server, calls, url } = await namedAccounts();
  try {
    const { agent, chat, file, queue, replacement, request, saveSkill, writeFile, ws } = await studio(
      app,
      url,
    );
    const { append, box, button, choose, sent } = await desktop(app, page, ws, chat.id, app.token, true);
    const words = "प्रूफ़ और नोट्स की जाँच करें";
    const send = button("भेजें");
    await button("और विकल्प").press("Enter");
    const menu = page.getByRole("menu", { name: "और विकल्प" });
    await expect(menu.getByRole("menuitem", { name: "वॉइस मोड" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(button("और विकल्प")).toBeFocused();
    await box.fill(words);
    await append("@tool:team");
    await expect(page.getByRole("listbox", { name: "जुड़ा हुआ टूल चुनें" })).toBeVisible();
    await choose(/Studio notes · Team · lookup/);
    await append("@skill:review");
    await choose(/^review-proof/);
    await append("@studio");
    await choose(/^Studio reviewer/);
    await append("@file:proof");
    await choose(/^proof\.txt/);
    await expect(send).toBeEnabled();
    await page.reload();
    await expect(send).toBeEnabled();

    await app.call("agents.update", { id: agent.id, name: "Studio editor" }, ws);
    const updatedSkill = await saveSkill("Check the current print margin.");
    const updatedFile = await writeFile("Fictional proof, revision two.", file.version);
    await app.call("mcp.set_enabled", { id: request.server_id, enabled: false }, ws);
    await expect(
      page.getByRole("status").filter({ hasText: "इस एजेंट का नाम अब Studio editor है।" }),
    ).toBeVisible();
    await expect(page.getByText(/यह कौशल बदल गया है या यहाँ उपलब्ध नहीं है/)).toBeVisible();
    await expect(page.getByText(/यह टूल, खाता या एजेंट यहाँ उपलब्ध नहीं है/)).toBeVisible();
    await expect(send).toBeDisabled();
    await box.press("Enter");
    expect(sent).toEqual([]);

    await button("Studio editor इस्तेमाल करें").click();
    await button("चुना हुआ कौशल हटाएँ").click();
    await append("@skill:review");
    await choose(/^review-proof/);
    await button("चुना हुआ टूल हटाएँ").click();
    await append("@tool:spare");
    await expect(page.getByRole("option", { name: /Studio notes · Team/ })).toHaveCount(0);
    await choose(/Studio notes · Spare · lookup/);
    await expect(send).toBeEnabled();
    await send.click();
    await expect(page.getByText(/proof\.txt बदल गई या हटा दी गई/).first()).toBeVisible();
    expect(sent).toEqual([]);
    expect(await queue()).toEqual([]);
    expect(calls).toEqual([]);

    await button("proof.txt हटाएँ").click();
    await append("@file:proof");
    await expect(page.getByRole("option", { name: /^proof\.txt/ })).toContainText("संस्करण 2");
    await choose(/^proof\.txt/);
    await send.click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0]).toMatchObject({
      text: words,
      to: [agent.id],
      skills: [updatedSkill.id],
      expect_skills: [updatedSkill.current!.id],
      expect_files: [{ id: updatedFile.id, version: updatedFile.version, sha256: updatedFile.sha256 }],
      requested_tool: replacement,
    });
    await expect.poll(queue).toMatchObject([{ text: words, requested_tool: replacement }]);
    expect(calls).toEqual([]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});

test("an agent-scoped desktop caller can mention their recipient but cannot send the owner's selections", async ({
  fresh: app,
  page,
}) => {
  const { server, calls, url } = await namedAccounts();
  try {
    const { agent, chat, file, queue, request, skill, ws } = await studio(app, url);
    const { code } = (await app.call(
      "devices.pair_start",
      { name: "Synthetic proof reviewer", role: "member", workspaces: [ws] },
      ws,
    )) as Pairing;
    const paired = await fetch(`${app.url}/api/pair`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
    });
    expect(paired.ok).toBe(true);
    const { ok: member } = (await paired.json()) as { ok: { token: string; device_id: string } };
    await app.call(
      "devices.set_agents",
      { id: member.device_id, workspace_id: ws, agents: { [agent.id]: "chat" } },
      ws,
    );
    const call = caller(app.url, member.token);
    await expect(call("messages.tool_choices", { agent_id: agent.id }, ws)).rejects.toThrow();
    await expect(
      call(
        "messages.send",
        {
          conversation_id: chat.id,
          text: "Use the owner's selections",
          to: [agent.id],
          skills: [skill.id],
          expect_skills: [skill.current!.id],
          files: [file.id],
          expect_files: [{ id: file.id, version: file.version, sha256: file.sha256 }],
          requested_tool: request,
        },
        ws,
      ),
    ).rejects.toThrow();
    expect(await queue()).toEqual([]);

    const { append, box, button, choose, operations, sent } = await desktop(
      app,
      page,
      ws,
      chat.id,
      member.token,
    );
    await expect(button("Attach files")).toBeDisabled();
    await button("More actions").press("Enter");
    const actions = page.getByRole("menu", { name: "More actions" });
    await expect(actions).toBeVisible();
    await expect(
      actions.getByRole("menuitem", {
        name: /Browse beside chat|Use computer|Use a skill|Choose a connected tool/,
      }),
    ).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(button("More actions")).toBeFocused();
    await box.fill("Check the proof @studio");
    await choose(/^Studio reviewer/);
    await expect(button(`Remove mention of ${agentName}`)).toBeVisible();
    for (const [search, notice] of [
      ["@tool:lookup", "Choose a tool or remove the unfinished search."],
      ["@skill:review", "Choose a skill or remove the unfinished search."],
      ["@file:proof", "Attach a file or remove the unfinished search."],
    ] as const) {
      await append(search);
      await expect(page.getByText(notice, { exact: true })).toBeVisible();
      await expect(page.getByRole("option")).toHaveCount(0);
      await expect(button("Send")).toBeDisabled();
      await box.press("Enter");
      expect(sent).toEqual([]);
      await button("Remove unfinished search").click();
    }
    expect(operations).not.toContain("messages.tool_choices");
    expect(operations).not.toContain("mcp.list");
    expect(operations).not.toContain("files.search");
    await button("Send").click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0]).toMatchObject({ text: "Check the proof", to: [agent.id], files: [] });
    expect(sent[0]).not.toHaveProperty("requested_tool");
    expect(sent[0]).not.toHaveProperty("skills");
    await expect.poll(queue).toMatchObject([{ text: "Check the proof" }]);
    expect(calls).toEqual([]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});
