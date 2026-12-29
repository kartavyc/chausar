import type { Agent, Approval, Conversation, Message } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const narrow of [false, true]) {
  test(`private reply file is one exact decision, ${narrow ? "narrow Hindi decline" : "desktop approval"}`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Caption desk");
    const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.name === "Chausar")!;
    await app.call("agents.update", { id: agent.id, autonomy: "suggest" }, ws);
    const chat = (await app.call("conversations.create", { title: "Caption review" }, ws)) as Conversation;
    const when = "Prepare the sample captions";
    const path = "Captions/scene-with-a-long-unbroken-filename-for-small-windows.z93q";
    const input = {
      path,
      text: "Fictional private caption",
      note: "Unpublished draft note",
      attach_to_reply: true,
    };
    app.ai.turns.push({
      when,
      steps: [() => ({ tool: { name: "files.write", input } }), () => ({ text: "Waiting for review." })],
    });
    await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
    const pending = () => app.call("approvals.list", { state: "pending" }, ws) as Promise<Approval[]>;
    await expect.poll(pending).toMatchObject([{ tool: "files.write", input, actor: { kind: "agent" } }]);
    const [asked] = await pending();
    expect(asked!.facts.shown).toContainEqual(expect.objectContaining({ label: "Text", text: input.text }));
    expect(asked!.facts.bound).toBeTruthy();
    // An existing file can be changed immediately and must remain a separate decision.
    const other = (await app.call("conversations.create", { title: "Other draft" }, ws)) as Conversation;
    const ordinary = { path: "agenda.txt", text: "Revised agenda", attach_to_reply: true, expect_version: 1 };
    await app.call("files.write", { path: ordinary.path, text: "Agenda" }, ws);
    const revise = "Revise the sample agenda";
    app.ai.turns.push({
      when: revise,
      steps: [
        () => ({ tool: { name: "files.write", input: ordinary } }),
        () => ({ text: "Review the change." }),
      ],
    });
    await app.call("messages.send", { conversation_id: other.id, text: revise }, ws);
    await expect.poll(pending).toHaveLength(2);
    const remaining = (await pending()).find((a) => a.id !== asked!.id)!;
    expect(remaining.input).toMatchObject(ordinary);
    // Reviewing the other card renews its expiry. Its decision and version must stay put.
    const unchanged = [
      { id: remaining.id, state: "pending", input: ordinary, facts: { bound: remaining.facts.bound } },
    ];
    const answers: unknown[] = [];
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        const frame = JSON.parse(payload.toString());
        if (frame.op === "approvals.answer" || frame.op === "approvals.preview") answers.push(frame.input);
      }),
    );
    if (narrow) {
      await page.setViewportSize({ width: 360, height: 720 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
      );
    }
    await app.open(page, "/approvals", ws);
    const card = page.getByRole("article", {
      name: narrow ? "चैट के एक जवाब के लिए फ़ाइल तैयार करें" : "Prepare a file for one chat reply",
    });
    const allow = card.getByRole("button", { name: narrow ? "एक बार अनुमति दें" : "Allow once", exact: true });
    const review = async () => {
      await expect(allow).toBeEnabled();
      await expect(allow).toHaveAccessibleDescription(/scene-with-a-long-unbroken-filename/);
      await expect(card).toContainText(path);
      await expect(card).toContainText(narrow ? "फ़ाइल निजी रहेगी" : "stays private until the reply succeeds");
      await expect(card.getByRole("button")).toHaveCount(3);
      await expect(card.getByRole("button", { name: narrow ? "नहीं" : "No", exact: true })).toBeVisible();
      await expect(page.getByRole("main").first()).not.toContainText(input.text);
      await expect(card).not.toContainText(input.note);
      expect(await card.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    };
    await review();
    if (!narrow) {
      const edit = page.getByRole("article", { name: remaining.summary });
      await expect(edit.getByRole("button", { name: "Edit first" })).toBeEnabled();
      await edit.getByRole("button", { name: "More", exact: true }).click();
      await expect(page.getByRole("menuitem", { name: /Allow for one hour/ })).toBeVisible();
      await expect(page.getByRole("menuitem", { name: /^Always/ })).toBeVisible();
      await page.keyboard.press("Escape");
    }
    await card.getByRole("link").click();
    await expect(page).toHaveURL(app.url + "/chat/" + chat.id);
    await review();
    const reason = card.getByRole("button", { name: narrow ? "कारण देकर मना करें" : "Decline with a reason" });
    await reason.press("Enter");
    const note = card.getByRole("textbox");
    await expect(note).toBeFocused();
    if (narrow) {
      await note.fill("समय ठीक करें");
      await note.press("Enter");
      await expect.poll(pending).toMatchObject(unchanged);
      expect(answers).toEqual([{ id: asked!.id, approve: false, note: "समय ठीक करें" }]);
      await expect(app.call("files.read", { path }, ws)).rejects.toThrow();
    } else {
      await card.getByRole("button", { name: "Back" }).click();
      await expect(reason).toBeFocused();
      await allow.press("Enter");
      await expect.poll(pending).toMatchObject(unchanged);
      expect(answers).toEqual([{ id: asked!.id, approve: true, seen: asked!.facts.bound, remember: "no" }]);
      const files = async () =>
        ((await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[]).flatMap((m) =>
          m.parts.filter((part) => part.type === "file"),
        );
      await expect.poll(files).toHaveLength(1);
      expect(await app.call("files.read", { path }, ws)).toMatchObject({ text: input.text });
    }
    expect(await app.call("permissions.list", {}, ws)).toEqual([]);
    await expect(page.getByRole("main").first()).not.toContainText(input.note);
  });
}

test("approving a private draft does not also approve a versioned rewrite", async ({ app, page }) => {
  const ws = await app.workspace("Two revisions");
  const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.name === "Chausar")!;
  await app.call("agents.update", { id: agent.id, autonomy: "suggest" }, ws);
  const chat = (await app.call("conversations.create", { title: "Two captions" }, ws)) as Conversation;
  const when = "Prepare captions and correct them";
  const path = "Captions/scene.z93q";
  const original = { path, text: "Private first version", attach_to_reply: true };
  const revised = { ...original, text: "Final private version", note: "Private context", expect_version: 1 };
  let resumed = false;
  app.ai.turns.push(
    {
      when,
      steps: [() => ({ tool: { name: "files.write", input: original } }), () => ({ text: "Please review." })],
    },
    {
      when: "The owner said yes",
      steps: [
        () => {
          if (resumed) return { text: "Ready." };
          resumed = true;
          return { tool: { name: "files.write", input: revised } };
        },
        () => ({ text: "Please check the change." }),
      ],
    },
  );
  const pending = () => app.call("approvals.list", { state: "pending" }, ws) as Promise<Approval[]>;
  await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
  await expect.poll(pending).toMatchObject([{ private_reply: true, input: original }]);
  const [first] = await pending();
  await app.call("approvals.answer", { id: first!.id, approve: true, seen: first!.facts.bound }, ws);
  await expect.poll(pending).toMatchObject([{ private_reply: true, input: revised }]);
  const [second] = await pending();
  expect(second!.facts.bound).not.toBe(first!.facts.bound);
  await expect(app.call("files.read", { path }, ws)).rejects.toThrow();
  await app.open(page, "/approvals", ws);
  const card = page.getByRole("article", { name: "Prepare a file for one chat reply" });
  await expect(card).toContainText(path);
  await expect(card).not.toContainText(revised.text);
  await expect(card).not.toContainText(revised.note);
  await expect(card.getByRole("button", { name: /More|Always|Edit first|hour/ })).toHaveCount(0);
  await card.getByRole("button", { name: "Allow once", exact: true }).click();
  await expect
    .poll(async () => app.call("files.read", { path }, ws).catch(() => null))
    .toMatchObject({ text: revised.text });
  const messages = (await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
  const parts = messages.flatMap((m) => m.parts.filter((part) => part.type === "file"));
  expect(parts).toMatchObject([{ version: 2 }]);
  expect(await app.call("permissions.list", {}, ws)).toEqual([]);
});
