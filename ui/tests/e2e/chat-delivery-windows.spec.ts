import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import type { ArtifactPage, Conversation, File, Me, Message } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

const name = "Studio tour.srt";
const path = "Captions/" + name;
const prompt = "Finish the subtitles for our studio tour and attach them here.";
const done = "The studio tour captions are ready.";
const line = "Welcome to the café. नमस्ते।";
const subtitles = "1\r\n00:00:00,500 --> 00:00:03,000\r\n" + line + "\r\n\r\n";
const revision = {
  version: 2,
  size: Buffer.byteLength(subtitles),
  sha256: createHash("sha256").update(subtitles).digest("hex"),
};

// The tool activity button also names the file, prefixed by the action and folder.
const attachment = (page: Page) =>
  page.getByRole("article").getByRole("button", { name: /^Studio tour\.srt/ });
const files = (messages: Message[]) => messages.flatMap((m) => m.parts.filter((p) => p.type === "file"));

async function stageReply(app: Stage, owner: Page, reader: Page, stop: boolean) {
  const ws = await app.workspace("Caption studio");
  const member = await pairMember(app, ws);
  const chat = (await app.call("conversations.create", { title: "Studio tour" }, ws)) as Conversation;
  const file = (await app.call("files.write", { path, text: "Rough cut" }, ws)) as File;
  const messages = (call = app.call) =>
    call("messages.list", { conversation_id: chat.id }, ws) as Promise<Message[]>;
  const results = async (call = app.call) =>
    ((await call("files.agent_results", {}, ws)) as ArtifactPage).items;

  const route = "/chat/" + chat.id;
  await app.open(owner, route, ws);
  await reader.addInitScript(([host, id]) => sessionStorage.setItem("chausar.window-workspace." + host, id), [
    new URL(app.url).host,
    ws,
  ] as const);
  await reader.goto(app.url + "/#token=" + member.token);
  await expect(reader.getByRole("main").first()).toBeVisible();
  await reader.goto(app.url + route);
  await expect(reader.getByRole("textbox", { name: /Message/ }).last()).toBeVisible();

  // The next provider request proves the tool returned. Hold the final words until both
  // readers have seen the live turn and checked the engine's view of the same write.
  const written = Promise.withResolvers<void>();
  const finish = Promise.withResolvers<void>();
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({
        tool: {
          name: "files.write",
          input: { path, text: subtitles, expect_version: 1, attach_to_reply: true },
        },
      }),
      async () => {
        written.resolve();
        await finish.promise;
        return { text: done };
      },
    ],
  });
  try {
    const box = owner.getByRole("textbox", { name: /Message/ }).last();
    await box.fill(prompt);
    await box.press("Enter");
    await written.promise;
    await expect(app.call("files.get", { path }, ws)).resolves.toMatchObject({ id: file.id, ...revision });
    for (const window of [owner, reader]) {
      await expect(window.getByRole("article").filter({ hasText: prompt })).toBeVisible();
      await expect(window.getByRole("list", { name: "Tool activity" })).toContainText("Write " + path);
      await expect(attachment(window)).toHaveCount(0);
    }
    for (const call of [app.call, member.call]) {
      const pending = await messages(call);
      expect(pending.some((m) => m.sender.kind === "agent" && m.state === "writing")).toBe(true);
      expect(files(pending)).toEqual([]);
      expect(await results(call)).toEqual([]);
    }
    await reader.getByRole("button", { name: "Files and results" }).click();
    const picker = reader.getByRole("dialog", { name: "Files and results" });
    // Files and results also lists ordinary workspace saves. Wait for its query to finish
    // before checking that it does not describe any revision as sent or attached.
    await expect(picker).toContainText(
      /Saved version 2|Files, charts and tables from this chat will appear here/,
    );
    await expect(picker).not.toContainText(/Saved and attached|Sent version/);
    await reader.keyboard.press("Escape");
    await expect(picker).toBeHidden();
    if (stop) {
      await owner.getByRole("button", { name: "Stop", exact: true }).click();
      await expect.poll(async () => (await messages()).some((m) => m.state === "stopped")).toBe(true);
    }
  } finally {
    finish.resolve();
  }
  return { ws, member, chat, file, messages, results };
}

async function download(page: Page, id: string) {
  const preview = page.getByRole("dialog", { name, exact: true });
  await expect(preview).toContainText(line);
  const transfer = page.waitForRequest((request) => new URL(request.url()).pathname === "/files/" + id);
  const saved = page.waitForEvent("download");
  await preview.getByRole("button", { name: "Download this version" }).click();
  const url = new URL((await transfer).url());
  expect(url.searchParams.get("v")).toBe("2");
  const copy = await saved;
  expect(copy.suggestedFilename()).toBe(name);
  expect(await readFile(await copy.path())).toEqual(Buffer.from(subtitles));
  return url;
}

test("one completed reply delivers the exact subtitle revision in both windows and after restart", async ({
  app,
  page,
  browser,
  request,
}) => {
  const reader = await browser.newPage();
  try {
    const { ws, member, chat, file, messages, results } = await stageReply(app, page, reader, false);
    for (const window of [page, reader]) {
      await expect(attachment(window)).toHaveCount(1);
      await expect(attachment(window)).toHaveAccessibleName(/Studio tour\.srt.*Version 2/);
      await expect(window.getByRole("article").filter({ hasText: done })).toContainText(name);
    }
    await page.getByRole("button", { name: "Files and results" }).click();
    const picker = page.getByRole("dialog", { name: "Files and results" });
    await expect(picker.getByRole("listitem")).toHaveCount(1);
    await expect(picker).toContainText("Saved and attached · Version 2");
    await page.keyboard.press("Escape");
    await expect(picker).toBeHidden();
    const all = await messages();
    const reply = all.find((m) => m.parts.some((p) => p.type === "text" && p.text === done))!;
    expect(reply).toMatchObject({ state: "complete", sender: { kind: "agent" } });
    expect(files(all)).toMatchObject([{ file_id: file.id, name, ...revision }]);
    expect(files([reply])).toEqual(files(all));
    const items = await results(member.call);
    expect(items).toMatchObject([
      {
        name,
        message_id: reply.id,
        conversation_id: chat.id,
        target: { kind: "file", id: file.id, ...revision },
      },
    ]);
    await expect(
      app.call("files.write", { path, text: "Different edit", expect_id: file.id, expect_version: 2 }, ws),
    ).resolves.toMatchObject({ id: file.id, version: 3 });
    await attachment(reader).click();
    await download(reader, file.id);

    await app.kill();
    await app.restart();
    await reader.goto(app.url + "/files");
    await reader.getByRole("link", { name: "Agent results", exact: true }).click();
    const rows = reader.getByRole("list", { name: "Agent results", exact: true }).getByRole("listitem");
    await expect(rows).toHaveCount(1);
    await rows.getByRole("button", { name: "Open result " + name }).click();
    const link = await download(reader, file.id);
    expect(link.searchParams.has("link")).toBe(true);
    expect(await results(member.call)).toEqual(items);
    expect(files(await messages(member.call))).toEqual(files(all));
    const me = (await member.call("people.me", {}, ws)) as Me;
    const other = await app.workspace("Other studio");
    const readLink = () =>
      request.get(link.href, {
        headers: { authorization: "Bearer " + member.token, "x-chausar-workspace": ws },
      });
    const allowed = await readLink();
    expect(allowed.status()).toBe(200);
    expect(await allowed.body()).toEqual(Buffer.from(subtitles));
    await app.call("devices.set_workspaces", { id: me.device_id, workspaces: [other] });
    expect((await readLink()).status()).toBe(404);
    await expect(results(member.call)).rejects.toThrow("That is not in this workspace.");
    await expect(reader.getByRole("dialog", { name, exact: true })).toHaveCount(0);
    expect(await results()).toEqual(items);
    await page.reload();
    await attachment(page).click();
    await download(page, file.id);
  } finally {
    await reader.close();
  }
});

test("stopping after the write leaves no attachment or posted result in either window", async ({
  app,
  page,
  browser,
}) => {
  const reader = await browser.newPage();
  try {
    const { ws, member, messages, results } = await stageReply(app, page, reader, true);
    await expect.poll(() => app.call("runs.list", { open: true }, ws)).toEqual([]);
    for (const window of [page, reader]) {
      await expect(window.getByRole("article").filter({ hasText: "Stopped here" })).toBeVisible();
      await expect(attachment(window)).toHaveCount(0);
      await expect(window.getByText(done)).toHaveCount(0);
    }
    for (const call of [app.call, member.call]) {
      expect(files(await messages(call))).toEqual([]);
      expect(await results(call)).toEqual([]);
    }
  } finally {
    await reader.close();
  }
});
