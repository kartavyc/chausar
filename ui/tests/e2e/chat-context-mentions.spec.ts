import type {
  Conversation,
  MessageSend,
  RoutineRow,
  WorkflowRunsPage,
  WorkflowView,
} from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

function workflow(app: Stage, ws: string, title: string) {
  return app.call(
    "workflows.save",
    {
      title,
      definition: {
        nodes: [
          { id: "start", kind: "trigger", config: { on: "manual" } },
          { id: "done", kind: "end", config: { result: "Synthetic proof" } },
        ],
        edges: [{ from: "start", to: "done" }],
      },
    },
    ws,
  ) as Promise<WorkflowView>;
}

test("desktop mentions resolve workspace groups, workflows, routines and connected apps as chat context", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("Proof desk", { gemini: true });
  const elsewhere = await app.workspace("Second desk", { fal: true });
  await app.call("conversations.create", { title: "Hidden proof group", kind: "group" }, elsewhere);
  const group = (await app.call(
    "conversations.create",
    { title: "Print team", kind: "group" },
    ws,
  )) as Conversation;
  const flow = await workflow(app, ws, "Proof workflow");
  const routine = (await app.call(
    "routines.save",
    {
      title: "Morning proofs",
      paused: true,
      schedule: { cron: "30 8 * * *" },
      do: { op: "objects.query", input: { type: "customer" } },
    },
    ws,
  )) as RoutineRow;
  const chat = (await app.call("conversations.create", { title: "Proof conversation" }, ws)) as Conversation;
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  await app.call("conversations.pause", { id: chat.id }, ws);
  await page.addInitScript(
    ({ url, token }) => Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } }),
    { url: app.url, token: app.token },
  );
  const operations: string[] = [];
  const sends: MessageSend[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const { op, input } = JSON.parse(String(payload));
      operations.push(op);
      if (op === "messages.send") sends.push(input);
    }),
  );
  await app.open(page, `/chat/${chat.id}`, ws);
  const box = page.locator("textarea[data-message]");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const lines = "Explain how these fit together.";
  await box.fill(lines + " @group:");
  const list = page.getByRole("listbox", { name: "Mention a reference" });
  await expect(list).toContainText("Print team");
  await expect(list).not.toContainText("Hidden proof group");
  await box.press("Enter");
  await expect(button("Remove mention of Print team")).toBeVisible();

  for (const [query, title] of [
    ["@workflow:proof", "Proof workflow"],
    ["@routine:morning", "Morning proofs"],
    ["@app:gemini", "Google Gemini"],
  ] as const) {
    await box.fill(lines + " " + query);
    await list.getByRole("option", { name: new RegExp(title) }).click();
    await expect(button(`Remove mention of ${title}`)).toBeVisible();
  }
  await expect(box).toHaveValue(lines + " ");
  expect(sends).toEqual([]);
  await button("More actions").click();
  await page.getByRole("menuitem", { name: "Set aside" }).click();
  await page.reload();
  await button("More actions").click();
  await page.getByRole("menuitem", { name: "Saved drafts (1)" }).click();
  await button("Open draft").click();
  await expect(page.getByRole("list", { name: "Mentioned references" })).toContainText("Google Gemini");
  await button("Send").click();
  await expect.poll(() => sends.length).toBe(1);
  expect(sends[0]).toMatchObject({ conversation_id: chat.id, to: [] });
  expect(sends[0]?.requested_tool).toBeUndefined();
  expect(sends[0]?.text).toContain(lines);
  for (const id of [group.id, flow.id, routine.id, `con_gemini_${ws}`]) expect(sends[0]?.text).toContain(id);
  expect(sends[0]?.text).not.toMatch(/Hidden proof group|Synthetic proof|Google Gemini/);
  expect(
    operations.filter((op) =>
      /^(workflows\.run|routines\.run_now|connections\.(start|test)|mcp\.test|tools\.call)$/.test(op),
    ),
  ).toEqual([]);
  expect(((await app.call("workflows.runs", { workflow_id: flow.id }, ws)) as WorkflowRunsPage).runs).toEqual(
    [],
  );
  expect(await app.call("messages.list", { conversation_id: group.id }, ws)).toEqual([]);
});

test("Hindi desktop keeps the draft and blocks a withdrawn reference until removal", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("प्रूफ़ स्टूडियो");
  const flow = await workflow(app, ws, "प्रूफ़ की सूची");
  const chat = (await app.call("conversations.create", { title: "पोस्टर की तैयारी" }, ws)) as Conversation;
  await page.addInitScript(
    ({ url, token }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" }));
    },
    { url: app.url, token: app.token },
  );
  let sends = 0;
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      if (JSON.parse(String(payload)).op === "messages.send") sends++;
    }),
  );
  await app.open(page, `/chat/${chat.id}`, ws);
  const box = page.locator("textarea[data-message]");
  const words = "इसकी जानकारी दें ";
  await box.fill(words + "@प्रूफ़");
  await page.getByRole("option", { name: /प्रूफ़ की सूची/ }).click();
  const chip = page.getByRole("list", { name: "उल्लेख किए गए संदर्भ" });
  await expect(chip).toContainText(flow.title);
  await app.call("workflows.archive", { id: flow.id }, ws);
  const remove = chip.getByRole("button", { name: "वर्कफ़्लो का उल्लेख हटाएँ" });
  await expect(remove).toHaveAccessibleDescription("यह संदर्भ यहाँ उपलब्ध नहीं है। आगे बढ़ने के लिए इसे हटाएँ।");
  const send = page.locator("[data-screen-composer]").getByRole("button", { name: "भेजें", exact: true });
  await expect(send).toBeDisabled();
  await box.press("Enter");
  expect(sends).toBe(0);
  await remove.click();
  await expect(box).toBeFocused();
  await expect(box).toHaveValue(words);
  await expect(send).toBeEnabled();
});
