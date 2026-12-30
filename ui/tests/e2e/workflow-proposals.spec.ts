import type { Page } from "@playwright/test";
import type { Input, OpName, Output, WorkflowDefinition } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

function watch(page: Page) {
  const calls: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const { op } = JSON.parse(String(payload)) as { op?: string };
      if (op) calls.push(op);
    }),
  );
  return calls;
}
const external = [
  "workflows.run",
  "workflows.publish",
  "workflows.test_run",
  "content.generate",
  "content.transcribe",
  "approvals.answer",
  "inbox.send",
  "inbox.draft",
  "tools.call",
];

for (const hi of [false, true]) {
  test(`preview and keep an editable starter without AI, mail or activation (${hi ? "Hindi phone" : "English"})`, async ({
    fresh: app,
    page,
  }) => {
    const ws = await app.workspace("Sample starter desk");
    const call = <N extends OpName>(op: N, input: Input<N>) => app.call(op, input, ws) as Promise<Output<N>>;
    await page.setViewportSize(hi ? { width: 390, height: 844 } : { width: 1440, height: 900 });
    await page.addInitScript((value) => localStorage.setItem("chausar.prefs", JSON.stringify(value)), {
      language: hi ? "hi" : "en",
      lookedAround: [ws],
    });
    const calls = watch(page);
    await app.open(page, "/workflows/new", ws);
    const mail = hi ? "नए ईमेल का जवाब ड्राफ़्ट करें" : "Draft a reply to new email";
    const daily = hi ? "कामकाजी दिन की प्राथमिकता तय करें" : "Set a weekday priority";
    const dialog = page.getByRole("dialog");
    await page.getByRole("button", { name: hi ? mail : daily }).click();
    await expect(dialog).toContainText(hi ? "धन्यवाद" : "most important thing");
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    expect((await call("workflows.list", {})).workflows).toEqual([]);
    await page.getByRole("button", { name: hi ? daily : mail }).click();
    await expect(dialog).toContainText(hi ? "सबसे ज़रूरी" : "Thanks for your email");
    expect(calls).not.toContain("workflows.save");
    await dialog.getByRole("button", { name: hi ? "ड्राफ़्ट बनाएँ" : "Create draft", exact: true }).click();
    await expect(page).toHaveURL(/\/workflows\/[^/?]+$/);
    await expect(
      page.getByRole("button", { name: hi ? "चालू करें" : "Make it live", exact: true }),
    ).toBeVisible();
    const id = new URL(page.url()).pathname.split("/").at(-1)!;
    const saved = await call("workflows.get", { id });
    expect(saved.state).toBe("draft");
    expect(saved.problems.filter((p) => p.severity === "error")).toEqual([]);
    expect(saved.definition.nodes).toMatchObject(
      hi
        ? [
            { kind: "trigger", config: { on: "schedule", schedule: { cron: "0 9 * * 1-5" } } },
            { kind: "human", config: { fields: [{ id: "goal", required: true }] } },
            { kind: "end", config: { result: "{{ nodes.priority.output.values.goal }}" } },
          ]
        : [
            { kind: "trigger", config: { on: "message", channel: "any_email" } },
            {
              kind: "tool",
              config: {
                tool: "inbox.draft",
                input: {
                  reply_to_message_id: "{{ trigger.message_id }}",
                  route: "{{ trigger.event.reply_route }}",
                  text: expect.stringContaining("Thanks"),
                },
              },
            },
          ],
    );
    expect(calls.filter((op) => op === "workflows.save")).toHaveLength(1);
    expect(calls.filter((op) => external.includes(op) || op === "workflows.draft")).toEqual([]);
    expect((await call("workflows.runs", { workflow_id: id })).runs).toEqual([]);
  });
}

const original: WorkflowDefinition = {
  nodes: [
    { id: "start", kind: "trigger", title: "Sample arrives", config: { on: "manual" } },
    {
      id: "finish",
      kind: "end",
      title: "Old proof",
      position: { x: 300, y: 0 },
      config: { result: "Sample" },
    },
  ],
  edges: [{ from: "start", to: "finish" }],
};
const picture = (id: string, model?: string) => ({
  id,
  title: id === "cover" ? "Cover proof" : "Extra proof",
  kind: "media" as const,
  config: {
    tool: "content.generate",
    input: { kind: "image", provider: "fal", model, prompt: "Fictional tea packet", confirm_cost: true },
  },
});
function suggestion(fixed: boolean) {
  return {
    text: JSON.stringify({
      title: "Proofs",
      questions: [],
      explanation: fixed ? "Review both pictures." : "Checking the question.",
      definition: JSON.stringify({
        nodes: [
          original.nodes![0],
          picture("cover"),
          picture("extra", "fictional/unlisted-model"),
          {
            id: "finish",
            kind: "human",
            title: fixed ? "Review proofs" : "Check example",
            config: { question: fixed ? "Keep these proofs?" : "", choices: [{ id: "keep", label: "Keep" }] },
          },
        ],
        edges: [
          { from: "start", to: "cover" },
          { from: "cover", to: "extra" },
          { from: "extra", to: "finish" },
        ],
      }),
    }),
  };
}

test("a real correction updates the open preview, prices only the known order and waits for the owner", async ({
  fresh: app,
  page,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Sample proof desk", { fal: true });
  const call = <N extends OpName>(op: N, input: Input<N>) => app.call(op, input, ws) as Promise<Output<N>>;
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const { id } = await call("workflows.save", { title: "Sample order", definition: original });
  const get = () => call("workflows.get", { id });
  const before = await get();
  const prompt = "Propose two sample proofs and a question.";
  const gate = Promise.withResolvers<void>();
  let replies = 0;
  app.ai.turns = [
    {
      when: prompt,
      steps: [
        async () => {
          if (++replies === 1) return suggestion(false);
          await gate.promise;
          return suggestion(true);
        },
      ],
    },
  ];
  await page.setViewportSize({ width: 1520, height: 940 });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const calls = watch(page);
  await app.open(page, "/workflows/" + id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Change it in words").click();
  const panel = page.getByRole("complementary", { name: "Details" });
  await panel.getByRole("textbox", { name: "What should be different?" }).fill(prompt);
  const preview = page.getByRole("dialog", { name: "Preview steps" });
  try {
    await Promise.all([
      page.waitForFunction(
        () => document.querySelector("[data-workflow-cursor]")?.getAnimations().length,
        undefined,
        { timeout: 20_000 },
      ),
      button("Suggest a change").click(),
    ]);
    await expect(panel.getByText("Changes the agent is considering")).toBeVisible({ timeout: 20_000 });
    await expect(button("Use this")).toHaveCount(0);
    await expect(page.locator('[data-workflow-step="finish"]')).toContainText("Agent suggests a change");
    await button("Preview steps").click();
    await expect(preview.locator('[data-workflow-step="finish"]')).toContainText("Check example");
    await expect(preview.locator('[data-workflow-step="cover"]')).toContainText("Agent suggests a change");
    await preview.getByRole("radio", { name: "Before" }).click();
    await expect(preview.locator('[data-workflow-step="finish"]')).toContainText("Old proof");
    await expect(preview.locator('[data-workflow-step="cover"]')).toHaveCount(0);
    await preview.getByRole("radio", { name: "After" }).click();
    await expect(preview.locator('[data-workflow-step="cover"]')).toBeAttached();
    await page.emulateMedia({ reducedMotion: "reduce" });
    expect(await get()).toEqual(before);
  } finally {
    gate.resolve();
  }
  await expect(preview.locator('[data-workflow-step="finish"]')).toContainText("Review proofs", {
    timeout: 20_000,
  });
  await expect(preview.locator("[data-workflow-cursor]")).toBeHidden();
  await preview.getByRole("button", { name: "Close", exact: true }).click();
  await expect(button("Use this")).toBeEnabled();
  const costs = panel.getByRole("region", { name: "Media costs" });
  await expect(costs).toContainText("Known estimates only · $0.01");
  await expect(costs).toContainText("1 step has no fixed cost yet.");
  await expect(costs).toContainText("fictional/unlisted-model");
  await expect(costs).toContainText("1 step needs owner approval");
  await expect(costs).toContainText("1 step may need cost approval");
  await expect(costs).toContainText("A saved permission cannot cover an unknown price.");
  await button("Review Cover proof").click();
  await expect(preview.getByRole("combobox", { name: "Show the step" })).toContainText("Cover proof");
  await preview.getByRole("button", { name: "Close", exact: true }).click();
  await panel.getByRole("button", { name: "Close", exact: true }).click();
  await button("Change it in words").click();
  await expect(button("Use this")).toBeEnabled();
  expect(calls.filter((op) => op === "workflows.draft")).toHaveLength(1);
  expect(calls).not.toContain("workflows.save");
  expect(await get()).toEqual(before);
  await button("Use this").click();
  await expect.poll(async () => (await get()).definition.nodes?.length).toBe(4);
  await button("Undo").click();
  await expect.poll(async () => (await get()).definition).toEqual(before.definition);
  expect(calls.filter((op) => external.includes(op))).toEqual([]);
  expect((await call("workflows.runs", { workflow_id: id })).runs).toEqual([]);
  expect(await call("content.generations", {})).toEqual([]);
  expect(await call("approvals.list", {})).toEqual([]);
});

test("Hindi phone reload keeps a generated proposal and its unpriced order without saving or ordering", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("नमूना स्टूडियो", { fal: true });
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const prompt = "दो तस्वीरों का नमूना";
  app.ai.turns = [{ when: prompt, steps: [() => suggestion(true)] }];
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(
    (id) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", lookedAround: [id] })),
    ws,
  );
  const calls = watch(page);
  await app.open(page, "/workflows/new", ws);
  await page.getByLabel("क्या होना चाहिए, और कब?").fill(prompt);
  await page.getByRole("button", { name: "तैयार करें", exact: true }).click();
  const keep = page.getByRole("button", { name: "इसे रखें", exact: true });
  await expect(keep).toBeVisible({ timeout: 20_000 });
  await page.reload();
  await expect(keep).toBeVisible();
  const prices = page.getByRole("region", { name: "मीडिया का खर्च" });
  await expect(prices).toContainText("सिर्फ़ उपलब्ध अनुमानों का जोड़ · $0.01");
  await expect(prices).toContainText("1 कदम का खर्च अभी तय नहीं है।");
  await expect(prices).toContainText("भेजने से पहले आपसे मंज़ूरी ली जाती है।");
  await expect(page.getByLabel("क्या होना चाहिए, और कब?")).toHaveValue(prompt);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  expect(calls.filter((op) => op === "workflows.draft")).toHaveLength(1);
  expect(calls.filter((op) => op === "workflows.save" || external.includes(op))).toEqual([]);
  expect(await app.call("workflows.list", {}, ws)).toMatchObject({ workflows: [] });
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});
