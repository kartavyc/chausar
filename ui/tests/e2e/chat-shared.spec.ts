import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";
import type { Page } from "@playwright/test";
import type { Conversation, RoutineRow } from "../../src/contracts";

async function member(app: Stage, name: string, workspaces: string[]) {
  const { code } = (await app.call("devices.pair_start", { name, role: "member", workspaces })) as {
    code: string;
  };
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await r.json()) as { ok: { token: string; device_id: string } };
  return { id: ok.device_id, token: ok.token, call: caller(app.url, ok.token) };
}

async function enter(page: Page, app: Stage, token: string, id: string) {
  await page.goto(app.url + "/#token=" + token);
  await page.goto(app.url + "/chat/" + id);
}

test("a shared chat shows the other people by name and never offers to edit their words", async ({
  app,
  page,
  browser,
}, info) => {
  const shared = await app.workspace("Design partners");
  const privateWs = await app.workspace("Personal projects");
  const a = await member(app, "Asha", [shared]);
  const b = await member(app, "Bina", [shared]);
  await member(app, "Personal computer", [privateWs]);
  const c = (await app.call("conversations.create", { title: "Review a design" }, shared)) as Conversation;
  const original = (await app.call(
    "messages.send",
    { conversation_id: c.id, text: "Please check the dates" },
    shared,
  )) as { message_id: string };
  await app.open(page, "/chat/" + c.id, shared);
  const other = await browser.newPage();
  try {
    await enter(other, app, a.token, c.id);
    const owner = other.getByRole("article", { name: "Workspace owner said" });
    await expect(owner).toContainText("Please check the dates");
    await owner.hover();
    await owner.getByRole("button", { name: "More for this message" }).click();
    await expect(other.getByRole("menuitem", { name: "Edit", exact: true })).toHaveCount(0);
    await other.keyboard.press("Escape");
    await other.getByRole("button", { name: "Who can read this chat?" }).click();
    const audience = other.getByRole("dialog", { name: "Who can read this chat?" });
    await expect(audience).toContainText("The workspace owner can read this chat.");
    await expect(audience).toContainText("Asha");
    await expect(audience).toContainText("Bina");
    await other.screenshot({ path: info.outputPath("people.png") });
    await expect(audience).not.toContainText("Personal computer");
    await expect(audience).not.toContainText("Personal projects");
    await other.keyboard.press("Escape");
    const box = other.getByRole("textbox", { name: /Message/ }).last();
    await box.fill("Asha checked Tuesday");
    await box.press("Enter");
    const fromA = page.getByRole("article", { name: "Asha said" });
    await expect(fromA).toContainText("Asha checked Tuesday", { timeout: 15000 });
    const own = other.getByRole("article", { name: "You said" });
    await expect(own).toContainText("Asha checked Tuesday");
    await own.hover();
    await own.getByRole("button", { name: "More for this message" }).click();
    await other.getByRole("menuitem", { name: "Edit", exact: true }).click();
    await own.getByLabel("Edit message").fill("Asha checked Wednesday");
    await own.getByRole("button", { name: "Save", exact: true }).click();
    await expect(fromA).toContainText("Asha checked Wednesday");
    await b.call("messages.send", { conversation_id: c.id, text: "Bina checked Thursday" }, shared);
    await expect(page.getByRole("article", { name: "Bina said" })).toContainText("Bina checked Thursday", {
      timeout: 15000,
    });
    await expect(other.getByRole("article", { name: "Bina said" })).toContainText("Bina checked Thursday");
    await b.call("messages.react", { id: original.message_id, emoji: "👍" }, shared);
    const reaction = owner.getByRole("button", { name: /👍/ });
    await expect(reaction).toHaveAttribute("aria-pressed", "false");
    await reaction.click();
    await expect(reaction).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("button", { name: "👍 2" })).toHaveAttribute("aria-pressed", "false");
    await expect(app.call("messages.get", { id: original.message_id }, shared)).resolves.toMatchObject({
      reactions: [{ emoji: "👍", by: expect.arrayContaining([a.id, b.id]) }],
    });
    await reaction.click();
    await expect(reaction).toHaveAttribute("aria-pressed", "false");
    await expect(app.call("messages.get", { id: original.message_id }, shared)).resolves.toMatchObject({
      reactions: [{ emoji: "👍", by: [b.id] }],
    });
    await page.screenshot({ path: info.outputPath("shared.png") });
    await expect(a.call("conversations.list", {}, privateWs)).rejects.toThrow();
  } finally {
    await other.close();
  }
});

test("only the author can edit a queued teammate message", async ({ app, page, browser }) => {
  const shared = await app.workspace("Waiting room");
  const a = await member(app, "Aria", [shared]);
  const b = await member(app, "Ben", [shared]);
  const c = (await app.call("conversations.create", { title: "Review" }, shared)) as Conversation;
  await app.call("conversations.pause", { id: c.id }, shared);
  const message = (await a.call("messages.send", { conversation_id: c.id, text: "Batch count" }, shared)) as {
    message_id: string;
  };
  await app.open(page, "/chat/" + c.id, shared);
  const other = await browser.newPage();
  try {
    await enter(other, app, a.token, c.id);
    const waiting = page.getByRole("region", { name: "Waiting in line" });
    await expect(waiting).toContainText("Aria");
    await expect(waiting.getByRole("button", { name: "Change" })).toHaveCount(0);
    await expect(waiting.getByRole("button", { name: "Remove from queue" })).toBeVisible();
    await other
      .getByRole("region", { name: "Waiting in line" })
      .getByRole("button", { name: "Change" })
      .click();
    const change = other.getByLabel("Change this message");
    await change.fill("New batch count");
    await expect(
      b.call("messages.queue_edit", { id: message.message_id, text: "Ben changed it" }, shared),
    ).rejects.toThrow();
    await other.getByRole("button", { name: "Save", exact: true }).click();
    await expect(waiting).toContainText("New batch count");
    await waiting.getByRole("button", { name: "Remove from queue" }).click();
    await expect(waiting).toHaveCount(0);
  } finally {
    await other.close();
  }
});

test("two members can chat together and ask Chausar separately without seeing each other's personal workspaces", async ({
  app,
  browser,
}) => {
  const shared = await app.workspace("Agency desk");
  const first = await app.workspace("Asha notebook");
  const second = await app.workspace("Bina notebook");
  const a = await member(app, "Asha", [shared, first]);
  const b = await member(app, "Bina", [shared, second]);
  const c = (await app.call("conversations.create", { title: "Agency group" }, shared)) as Conversation;
  const left = await browser.newPage();
  const right = await browser.newPage();
  const open = async (p: Page, token: string) => {
    await p.goto(app.url + "/#token=" + token);
    await p.evaluate(
      ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
      [new URL(app.url).host, shared] as const,
    );
    await p.goto(app.url + "/chat/" + c.id);
  };
  const say = async (p: Page, words: string) => {
    const box = p.getByRole("textbox", { name: /Message/ }).last();
    await box.fill(words);
    await box.press("Enter");
    await expect(p.getByRole("article", { name: "You said" }).filter({ hasText: words })).toBeVisible({
      timeout: 12000,
    });
  };
  const personal = async (p: Page, ws: string, other: string) => {
    await p.getByRole("button", { name: "Who can read this chat?" }).click();
    const choices = p.getByRole("region", { name: "Switch workspace" });
    await expect(choices).not.toContainText(other);
    await choices.getByRole("button", { name: ws }).click();
    await expect(p.getByRole("button", { name: "Who can read this chat?" })).toContainText(
      "You and the owner",
    );
    await say(p, "Check my draft for " + ws);
    await expect(p.getByRole("article", { name: /Chausar said/ }).first()).toBeVisible({ timeout: 12000 });
    return new URL(p.url()).pathname.split("/").pop();
  };
  try {
    await Promise.all([open(left, a.token), open(right, b.token)]);
    await say(left, "Check the morning brief");
    await expect(right.getByRole("article", { name: "Asha said" })).toContainText("Check the morning brief");
    await say(right, "I can check the afternoon brief");
    await expect(left.getByRole("article", { name: "Bina said" })).toContainText(
      "I can check the afternoon brief",
    );
    const idA = await personal(left, "Asha notebook", "Bina notebook");
    const idB = await personal(right, "Bina notebook", "Asha notebook");
    expect(idA).not.toEqual(idB);
    await expect(a.call("messages.list", { conversation_id: idB }, first)).rejects.toThrow();
    await expect(b.call("messages.list", { conversation_id: idA }, second)).rejects.toThrow();
    await expect(a.call("messages.list", { conversation_id: idB }, second)).rejects.toThrow();
    await expect(b.call("messages.list", { conversation_id: idA }, first)).rejects.toThrow();
  } finally {
    await left.close();
    await right.close();
  }
});

test("workspace switching keeps an unsent draft with its original workspace", async ({ app, page }) => {
  const a = await app.workspace("Shared office");
  const other = await app.workspace("Shared office");
  // Switching by human-readable name alone can disclose a draft to a different team.
  const b = await app.workspace("Personal notes");
  await member(app, "Asha's computer", [a]);
  await app.open(page, "/chat/new", a);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Finish in the shared office");
  const switchTo = async (name: string) => {
    await page.getByRole("button", { name: "Who can read this chat?" }).click();
    await page.getByRole("region", { name: "Switch workspace" }).getByRole("button", { name }).click();
  };
  await switchTo("Personal notes");
  await expect(box).toHaveValue("");
  await box.fill("A private draft");
  const target = a.slice(-4).toUpperCase() + " · Shared office";
  await page.getByRole("button", { name: "Who can read this chat?" }).click();
  const pick = page.getByRole("region", { name: "Switch workspace" });
  await expect(
    pick.getByRole("button", { name: other.slice(-4).toUpperCase() + " · Shared office" }),
  ).toBeVisible();
  await pick.getByRole("button", { name: target }).click();
  await expect(box).toHaveValue("Finish in the shared office");
  await expect(app.call("conversations.list", {}, b)).resolves.toEqual([]);
});

test("follow-ups can be scheduled from a group chat and stay in that chat", async ({ app, page }) => {
  const ws = await app.workspace("Schedule");
  const agent = (await app.call("agents.create", { name: "Analyst" }, ws)) as { id: string };
  const lead = (await app.call("agents.lead", {}, ws)) as { id: string };
  const agents = [agent.id, lead.id];
  const create = async (title: string) =>
    (await app.call("conversations.create", { title, agent_ids: agents, kind: "group" }, ws)) as Conversation;
  const first = await create("Daily review");
  const second = await create("Team meeting");
  const open = async (id: string) => {
    await app.open(page, "/chat/" + id, ws);
    await page.getByRole("button", { name: "More for this conversation" }).click();
    await page.getByRole("menuitem", { name: "Follow-ups in this chat" }).click();
  };
  await open(first.id);
  await page.getByRole("button", { name: "New follow-up" }).click();
  await page.getByLabel("What to do").fill("Inspect new reports");
  await page.getByRole("button", { name: "Schedule", exact: true }).click();
  const list = async () => (await app.call("routines.list", {}, ws)) as RoutineRow[];
  await expect.poll(list).toHaveLength(1);
  expect((await list())[0]?.do).toMatchObject({
    agent_id: agent.id,
    conversation_id: first.id,
    prompt: "Inspect new reports",
  });
  await open(second.id);
  await expect(page.getByText("No follow-ups in this chat yet")).toBeVisible();
  await open(first.id);
  await page
    .getByRole("dialog", { name: "Follow-ups in this chat" })
    .getByRole("button", { name: /Inspect new reports/ })
    .click();
  await page.getByRole("button", { name: "Pause", exact: true }).click();
  await expect.poll(async () => (await list())[0]?.state).toBe("paused");
});

test("switching accounts in one tab keeps the shared chat draft and queue edit with their author", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Screen printing");
  const chat = (await app.call("conversations.create", { title: "Proofs" }, ws)) as Conversation;
  await app.call("conversations.pause", { id: chat.id }, ws);
  await app.call("messages.send", { conversation_id: chat.id, text: "Check the proof" }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  const draft = page.locator("textarea[data-message]");
  const queue = page.getByRole("region", { name: "Waiting in line" });
  await expect(page.getByRole("button", { name: "Who can read this chat?" })).toContainText(
    "Owner devices only",
  );
  await draft.fill("Owner notes");
  await page.locator('input[type="file"][multiple]').setInputFiles({
    name: "specimen.txt",
    mimeType: "text/plain",
    buffer: Buffer.from("Fictional specimen"),
  });
  await expect(page.getByText(/Saved attachments stay/)).toBeVisible();
  await queue.getByRole("button", { name: "Change" }).click();
  await queue.getByRole("textbox").fill("Owner revision");
  const guest = await member(app, "Nila", [ws]);
  await enter(page, app, guest.token, chat.id);
  await expect(draft).toHaveValue("");
  await expect(page.getByText("specimen.txt")).toHaveCount(0);
  await expect(queue.getByRole("button", { name: "Continue editing" })).toHaveCount(0);
  await draft.fill("Nila notes");
  await page.reload();
  await expect(draft).toHaveValue("Nila notes");
  await enter(page, app, app.token, chat.id);
  await expect(draft).toHaveValue("Owner notes");
  await expect(page.getByRole("button", { name: "Remove specimen.txt" })).toBeVisible();
  await queue.getByRole("button", { name: "Continue editing" }).click();
  await expect(queue.getByRole("textbox")).toHaveValue("Owner revision");
});
