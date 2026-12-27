import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, File, Message, Run, RunCall } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const prompt = "Ask Ira to check the opening schedule.";
const requestText = "Check the opening schedule and share the supporting files.";
const replyText = "I checked the opening schedule.";
const filename = "schedule.txt";
const imageName = "entrance.png";
const schedule = "The side entrance opens at nine sharp.";
const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jR1sAAAAASUVORK5CYII=";
const imageUrl = "data:image/png;base64," + png;
const unavailable = "The teammate attachments are no longer available";
const reactionName = "👍 1 · Ira (agent)";
const revision = ({ id, version, sha256 }: File) => ({ id, version, sha256 });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const row = (page: Page, name: string) => page.getByRole("article", { name: name + " said", exact: true });

async function desk(app: Stage, page: Page, revoke = false) {
  const ws = await app.workspace("Opening desk");
  const { id: ira } = (await app.call("agents.create", { name: "Ira", role: "Planner" }, ws)) as Agent;
  const { id: chat } = (await app.call(
    "conversations.create",
    { title: "Opening hours" },
    ws,
  )) as Conversation;
  const file = (await app.call("files.write", { path: filename, text: schedule }, ws)) as File;
  const image = (await app.call("files.write", { path: imageName, base64: png }, ws)) as File;

  const original = Promise.withResolvers<string>();
  const addReactions = Promise.withResolvers<void>();
  const sendReply = Promise.withResolvers<void>();
  const finishFirstTurn = Promise.withResolvers<void>();
  const asked: NonNullable<Stage["ai"]["asked"]> = [];
  app.ai.asked = asked;
  const tool = (input: Record<string, unknown>) => ({ tool: { name: "agents.message", input } });
  const react = async () => {
    await addReactions.promise;
    return tool({ to: "Chausar", reply_to: await original.promise, reaction: "👍", wait: true });
  };
  const reply = async () => {
    await sendReply.promise;
    return tool({
      to: "Chausar",
      reply_to: await original.promise,
      text: replyText,
      files: [revision(file)],
      images: [revision(image)],
    });
  };
  app.ai.turns.push(
    {
      when: prompt,
      steps: [
        () => tool({ to: ira, text: requestText, wait: true }),
        async () => {
          await finishFirstTurn.promise;
          return { text: "I asked Ira." };
        },
      ],
    },
    {
      when: requestText,
      steps: [...(revoke ? [reply] : [react, react, reply, reply]), () => ({ text: "I sent the schedule." })],
    },
    {
      when: replyText,
      steps: [
        () => {
          const input = JSON.stringify(asked.at(-1)?.input);
          const text = input.includes(unavailable)
            ? "Ira replied. Please ask for the attachments again."
            : input.includes(schedule) && input.includes(imageUrl)
              ? "I checked the schedule and entrance image. The entrance opens at nine."
              : "I could not find the attachments.";
          return { text };
        },
      ],
    },
  );

  const runs = () => app.call("runs.list", {}, ws) as Promise<Run[]>;
  const messages = (id: string) =>
    app.call("messages.list", { conversation_id: id }, ws) as Promise<Message[]>;
  const getRun = (id: string) => app.call("runs.get", { id }, ws) as Promise<Run>;
  const calls = (id: string) => app.call("runs.calls", { id }, ws) as Promise<RunCall[]>;

  if (!revoke) finishFirstTurn.resolve();
  await app.open(page, "/chat/" + chat, ws);
  const composer = page.getByRole("textbox", { name: /Message/ }).last();
  await composer.fill(prompt);
  await button(page, "Send").click();
  await expect.poll(async () => (await runs()).length).toBe(2);
  const all = await runs();
  const lead = all.find((run) => run.conversation_id === chat)!;
  const helper = all.find((run) => run.parent_run_id === lead.id)!;
  const thread = helper.conversation_id;
  const request = (await messages(thread)).find((message) => message.sender.kind === "agent")!;
  // Verify that the real worker got the id it needs to quote before scripting the reply.
  await expect
    .poll(() => asked.some((turn) => JSON.stringify(turn.input).includes("reply_to " + request.id)))
    .toBe(true);
  original.resolve(request.id);

  return {
    ws,
    ira,
    file,
    image,
    lead,
    helper,
    request,
    thread,
    messages,
    getRun,
    calls,
    runs,
    addReactions,
    sendReply,
    finishFirstTurn,
    deliveries: () =>
      asked
        .map((turn) => turn.input as { role?: string }[])
        .filter((input) =>
          input.some((item) => item.role === "user" && JSON.stringify(item).includes(replyText)),
        )
        .map((input) => JSON.stringify(input)),
  };
}

test("a teammate reaction leaves the request open and one reply delivers the exact file and image", async ({
  app,
  page,
}) => {
  const d = await desk(app, page);
  const progress = button(page, "See progress and steps");
  await expect(page.getByRole("status").filter({ has: progress })).toContainText("Waiting for Ira");
  await progress.click();
  await page.getByRole("button", { name: "Ira · Delegated reply", exact: true }).click();
  await page.getByRole("link", { name: "Open chat", exact: true }).last().click();
  await expect(page).toHaveURL(new RegExp("/chat/" + d.thread));
  const original = row(page, "Chausar").filter({ hasText: requestText });
  const reaction = original.getByRole("button", { name: reactionName, exact: true });
  await expect(original).toBeVisible();
  await expect(reaction).toHaveCount(0);
  d.addReactions.resolve();
  await expect(reaction).toBeVisible();
  await expect
    .poll(async () => (await d.calls(d.helper.id)).filter((c) => c.state === "done").length)
    .toBe(2);
  await expect
    .poll(async () => (await d.getRun(d.lead.id)).waiting.map((w) => w.key))
    .toEqual(["run:" + d.helper.id]);
  expect(d.deliveries()).toEqual([]);
  await expect(row(page, "Ira").filter({ hasText: replyText })).toHaveCount(0);

  d.sendReply.resolve();
  const reply = row(page, "Ira").filter({ hasText: replyText });
  await expect(reply.getByRole("button", { name: requestText, exact: true })).toBeVisible();
  await expect(reply.getByRole("img", { name: imageName, exact: true })).toBeVisible();
  await expect
    .poll(() =>
      reply
        .getByRole("img", { name: imageName, exact: true })
        .evaluate((img: HTMLImageElement) => img.naturalWidth),
    )
    .toBe(1);
  await expect.poll(async () => (await d.getRun(d.helper.id)).state).toBe("done");
  await expect.poll(async () => (await d.getRun(d.lead.id)).state).toBe("done");
  // The saved reply still opens the sent version after the workspace file changes.
  const revised = "The side entrance opens at ten.";
  await app.call("files.write", { path: filename, text: revised, expect_version: d.file.version }, d.ws);
  await reply.getByRole("button", { name: /schedule\.txt/ }).click();
  const preview = page.getByRole("dialog", { name: filename, exact: true });
  await expect(preview).toContainText("Sent version 1");
  await expect(preview).toContainText(schedule);
  await expect(preview).not.toContainText(revised);
  const download = page.waitForEvent("download");
  await preview.getByRole("button", { name: "Download this version" }).click();
  expect(await readFile(await (await download).path(), "utf8")).toEqual(schedule);
  await page.keyboard.press("Escape");
  await expect(preview).toBeHidden();

  const messages = await d.messages(d.thread);
  expect(messages.find((m) => m.id === d.request.id)?.reactions).toEqual([{ emoji: "👍", by: [d.ira] }]);
  const replies = messages.filter((m) => m.reply_to === d.request.id);
  expect(replies).toHaveLength(1);
  expect(replies[0]?.parts).toMatchObject([
    { type: "text", text: replyText },
    ...[d.file, d.image].map((f) => ({
      type: "file",
      file_id: f.id,
      version: f.version,
      sha256: f.sha256,
      mime: f.mime,
    })),
  ]);
  expect((await d.calls(d.helper.id)).filter((c) => c.name === "agents.message").map((c) => c.state)).toEqual(
    ["done", "done", "done", "failed"],
  );
  expect(await d.runs()).toHaveLength(2);
  const delivered = d.deliveries();
  expect(delivered).toHaveLength(1);
  expect(delivered[0]).toContain(schedule);
  expect(delivered[0]).toContain(imageUrl);

  await page.getByRole("button", { name: "Back", exact: true }).click();
  await expect(page).toHaveURL(new RegExp("/chat/" + d.lead.conversation_id));
  await expect(page.getByRole("heading", { name: "Opening hours", exact: true })).toBeVisible();
  const result = row(page, "Chausar").filter({ hasText: "The entrance opens at nine." });
  await expect(result).toContainText("A teammate shared files for this reply.");
  await expect(result).toContainText(
    "I checked the schedule and entrance image. The entrance opens at nine.",
  );
});

test("revoking the requester's read access after the reply prevents either attachment reaching the model", async ({
  app,
  page,
}) => {
  const d = await desk(app, page, true);
  d.sendReply.resolve();
  try {
    await expect
      .poll(
        async () =>
          (await d.messages(d.thread)).filter((message) => message.reply_to === d.request.id).length,
      )
      .toBe(1);
    expect(d.deliveries()).toEqual([]);
    expect((await d.getRun(d.lead.id)).state).toBe("working");
    await app.call(
      "permissions.save",
      {
        policy: {
          title: "Keep the opening files with Ira",
          rule: "deny",
          scope: { tools: ["files.read"], agent_ids: [d.lead.agent_id] },
        },
      },
      d.ws,
    );
  } finally {
    d.finishFirstTurn.resolve();
  }

  const result = row(page, "Chausar").filter({
    hasText: "Ira replied. Please ask for the attachments again.",
  });
  await expect(result).toBeVisible();
  await expect.poll(async () => (await d.getRun(d.lead.id)).state).toBe("done");
  expect(d.deliveries()).toHaveLength(1);
  const [delivered] = d.deliveries();
  expect(delivered).toContain(unavailable);
  expect(delivered).not.toMatch(/input_image|input_file/);
  for (const material of [
    schedule,
    png,
    filename,
    imageName,
    d.file.id,
    d.image.id,
    d.file.sha256,
    d.image.sha256,
  ]) {
    expect(delivered).not.toContain(material);
  }
  await expect(page.getByText("A teammate shared files for this reply.")).toHaveCount(0);
  expect(await d.runs()).toHaveLength(2);
});
