import type { Agent, Message, Skill, SkillChat } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";
import type { Page } from "@playwright/test";

// Radix also announces a toast in a transient live region outside the viewport.
const notices = (page: Page) => page.getByRole("region", { name: /Notifications/ });
const ids = ["role-fit", "resume-evidence", "interview-practice"];
async function setup(app: Stage, page: Page, lang = "en") {
  const ws = await app.workspace("Local career coaching");
  const lead = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.lead)!;
  const sent: SkillChat[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "messages.start_with_skills" || frame.op === "messages.send") sent.push(frame.input);
    }),
  );
  const hi = lang === "hi";
  await app.open(page, "/market?kind=skill", ws);
  if (hi) {
    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await page.reload();
  }
  const show = page.getByRole("button", { name: hi ? /नौकरी के आवेदन/ : /Job applications/ });
  await show.press("Enter");
  const dialog = page.getByRole("dialog", { name: hi ? "नौकरी के आवेदन" : "Job applications" });
  await dialog
    .getByRole("button", { name: hi ? "चुने हुए इंस्टॉल करें (3)" : "Install selected (3)" })
    .press("Enter");
  const group = dialog.getByRole("region", { name: hi ? "साथ इस्तेमाल करें" : "Use together" });
  const use = group.getByRole("button", { name: hi ? "समूह के साथ चैट करें" : "Use set in chat" });
  await expect(use).toBeVisible();
  const edit = page.getByRole("dialog", { name: hi ? /के साथ नई चैट/ : /New chat with/ });
  const list = (await app.call("skills.list", {}, ws)) as Skill[];
  const skills = ids.map((id) => list.find((s) => s.name === id)!);
  return { ws, lead, sent, show, dialog, group, use, edit, skills };
}

test("first chat requests the whole reviewed set with the right agent and exact versions only after sending", async ({
  app,
  page,
}, info) => {
  await page.setViewportSize({ width: 1280, height: 840 });
  const { ws, sent, skills, use, show, edit, group } = await setup(app, page);
  const agent = (await app.call(
    "agents.create",
    { name: "Aditi", skills: skills.map((s) => s.id) },
    ws,
  )) as Agent;
  const pick = group.getByRole("combobox", { name: "Ask an agent with access" });
  await pick.click();
  await page.getByRole("option", { name: "Aditi" }).click();
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("ready.png") });
  await use.press("Enter");
  await expect(edit).toContainText("Aditi");
  const text = edit.locator("textarea");
  await expect(text).toHaveValue(/Compare my CV/);
  const versions = edit.getByText("Skill versions", { exact: true });
  await versions.press("Enter");
  await expect(edit.getByText(/Revision 1/)).toHaveCount(3);
  await expect(edit.getByText(/Revision 1/).first()).toBeVisible();
  await versions.press("Enter");
  await text.fill("Compare the role and my CV, then ask one practice question.");
  await page.screenshot({ path: info.outputPath("draft.png") });
  await page.keyboard.press("Escape");
  await page.goto(app.url + "/market?view=installed");
  await show.click();
  await group.getByRole("button", { name: "Resume task draft" }).press("Enter");
  await expect(text).toHaveValue(/Compare the role/);
  await expect(edit).toContainText("Aditi");
  expect(sent).toEqual([]);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  await edit.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page).toHaveURL(/\/chat\/[^/?]+$/);
  expect(sent).toMatchObject([
    {
      text: "Compare the role and my CV, then ask one practice question.",
      agent_id: agent.id,
      skills: skills.map((s) => s.id),
      expect_skills: skills.map((s) => s.current!.id),
    },
  ]);
});

test("a changed revision blocks the whole request before chat creation and offers the real skill for review", async ({
  app,
  page,
}) => {
  const { ws, sent, skills, use, edit, show, group } = await setup(app, page);
  await use.click();
  const text = edit.locator("textarea");
  await text.fill("Interview prep for my project.");
  const old = skills[1]!;
  await app.call(
    "skills.save",
    {
      id: old.id,
      name: old.name,
      description: old.description,
      body: "Use my custom application checklist.",
    },
    ws,
  );
  await edit.getByRole("button", { name: "Send", exact: true }).click();
  await expect(notices(page).getByText(/The set or agent changed/)).toBeVisible();
  await expect(text).toHaveValue("Interview prep for my project.");
  expect(sent).toEqual([]);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  await page.reload();
  await show.click();
  await expect(group.getByText(/instructions differ/)).toBeVisible();
  await expect(use).toHaveCount(0);
  await group.getByRole("button", { name: "View skill" }).click();
  await expect(page.getByRole("dialog", { name: old.name })).toContainText(
    "Use my custom application checklist.",
  );
});

test("a denied skill shows access review and never silently selects a different agent", async ({
  app,
  page,
}) => {
  const { ws, lead, sent, skills, use, edit, group } = await setup(app, page);
  await use.click();
  await edit.locator("textarea").fill("Private interview notes");
  await app.call("agents.update", { id: lead.id, skills: [skills[1]!.id] }, ws);
  await expect(group.getByText(/No active agent/)).toBeVisible();
  await expect(edit).toHaveCount(0);
  await group.getByRole("button", { name: "Role fit review" }).click();
  await expect(page.getByText("Who can use this skill?")).toBeVisible();
  await page.keyboard.press("Escape");
  await app.call("agents.create", { name: "Another agent" }, ws);
  await expect(group.getByText("This agent is no longer available.")).toBeVisible();
  await expect(use).toHaveCount(0);
  expect(sent).toEqual([]);
  expect(((await app.call("agents.get", { id: lead.id }, ws)) as Agent).skills).toEqual([skills[1]!.id]);
});

test("a Hindi set fits on a phone and cancellation preserves the ordinary draft", async ({
  app,
  page,
}, info) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { sent, use, edit } = await setup(app, page, "hi");
  await page.goto(app.url + "/chat/new");
  const other = page.locator("textarea").first();
  await other.fill("Continue my application work.");
  await page.goto(app.url + "/market?kind=skill");
  await page.getByRole("button", { name: /नौकरी के आवेदन/ }).click();
  await use.click();
  await expect(edit.locator("textarea")).toHaveValue(/मेरे सीवी/);
  expect(await edit.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThan(2);
  await page.screenshot({ path: info.outputPath("hi.png") });
  await page.keyboard.press("Escape");
  await page.goto(app.url + "/chat/new");
  await expect(other).toHaveValue("Continue my application work.");
  expect(sent).toEqual([]);
});

test("a subset is installable, resumable and usable without the remaining skill", async ({ app, page }) => {
  const ws = await app.workspace("Local application bundle");
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/market?kind=skill", ws);
  const open = page.getByRole("button", { name: /Job applications/ });
  const set = page.getByRole("dialog", { name: "Job applications" });
  const omitted = set.getByRole("checkbox", { name: "Interview practice" });
  const draft = page.getByRole("dialog", { name: /New chat with/ });
  await open.click();
  await omitted.uncheck();
  await set.getByRole("button", { name: "Install selected (2)" }).click();
  await set.getByRole("button", { name: "Use set in chat" }).click();
  const chosen = draft.getByRole("list", { name: "Skills for this task" }).getByRole("listitem");
  await expect(chosen).toHaveText(["Role fit review", "Evidence-backed CV edits"]);
  const task = "Use my local CV and the two selected checks.";
  const text = draft.locator("textarea");
  await text.fill(task);
  await page.reload();
  await open.click();
  await expect(omitted).not.toBeChecked();
  await set.getByRole("button", { name: "Resume task draft" }).click();
  await expect(text).toHaveValue(task);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  const reply = "I checked the role and CV.";
  app.ai.turns.push({
    when: task,
    steps: [
      () => ({ tool: { name: "skills.read", input: { name: "role-fit" } } }),
      () => ({ tool: { name: "skills.read", input: { name: "resume-evidence" } } }),
      () => ({ text: reply }),
    ],
  });
  await draft.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByRole("log", { name: "Conversation" }).getByText(reply)).toBeVisible();
  const skills = (await app.call("skills.list", {}, ws)) as Skill[];
  expect(skills.some((s) => s.name === "interview-practice")).toBe(false);
  expect(
    skills
      .filter((s) => s.uses > 0)
      .map((s) => [s.name, s.uses])
      .sort(),
  ).toEqual([
    ["resume-evidence", 1],
    ["role-fit", 1],
  ]);
});

for (const change of ["revision", "access"] as const) {
  test(`a last-moment change to skill ${change} keeps the draft through reload and one reviewed retry`, async ({
    app,
    page,
  }, info) => {
    // Let the real preflight finish, then change one dependency before the
    // engine sees the original request. Never intercept its answer.
    let release: (() => void) | undefined;
    const attempts: SkillChat[] = [];
    const otherWrites: string[] = [];
    await page.routeWebSocket("**/rpc", (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.op === "messages.start_with_skills") {
          attempts.push(frame.input);
          if (!release) {
            release = () => host.send(raw);
            return;
          }
        }
        if (
          ["messages.send", "conversations.create", "conversations.remove", "conversations.archive"].includes(
            frame.op,
          )
        )
          otherWrites.push(frame.op);
        host.send(raw);
      });
    });
    const { ws, lead, skills, use, edit, group, show } = await setup(app, page);
    const chats = () => app.call("conversations.list", { include_archived: true, include_work: true }, ws);
    const box = edit.locator("textarea");
    const send = edit.getByRole("button", { name: "Send", exact: true });
    const task = "Check my application against the reviewed criteria.";
    const request = {
      text: task,
      agent_id: lead.id,
      skills: skills.map((s) => s.id),
      expect_skills: skills.map((s) => s.current!.id),
    };
    await use.click();
    await box.fill(task);
    await edit.locator('input[type="file"][multiple]').setInputFiles({
      name: "application.txt",
      mimeType: "text/plain",
      buffer: Buffer.from("I organised the school science fair."),
    });
    await expect(send).not.toHaveAttribute("aria-disabled", "true");
    await send.click();
    await expect.poll(() => attempts).toMatchObject([request]);
    const [file] = attempts[0]!.files!;
    expect(file).toMatchObject({ id: expect.any(String), version: 1, sha256: expect.any(String) });
    expect(await chats()).toEqual([]);
    const old = skills[1]!;
    if (change === "revision") {
      await app.call(
        "skills.save",
        {
          id: old.id,
          name: old.name,
          description: old.description,
          body: "A revised checklist for the hiring desk.",
        },
        ws,
      );
    } else {
      await app.call("agents.update", { id: lead.id, skills: [skills[0]!.id] }, ws);
      await expect(edit).toHaveCount(0);
    }
    release!();
    await expect(notices(page).getByText(/This skill or the agent’s access changed/)).toBeVisible();
    expect(await chats()).toEqual([]);
    expect(await app.call("runs.list", {}, ws)).toEqual([]);
    if (change === "revision") await expect(box).toHaveValue(task);

    await page.reload();
    await show.click();
    const resume = group.getByRole("button", { name: "Resume task draft" });
    await expect(
      group.getByText(change === "revision" ? /instructions differ/ : /No active agent/),
    ).toBeVisible();
    await expect(resume).toHaveCount(0);
    await expect(use).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("rejected-" + change + ".png") });
    // The owner restores the reviewed setup. Neither recovery nor opening the
    // draft retries anything, even though all three skills are available again.
    if (change === "revision") {
      await app.call("skills.rollback", { id: old.id, version: old.current!.version }, ws);
      await group.getByRole("button", { name: "Check again" }).click();
    } else {
      await app.call("agents.update", { id: lead.id, skills: lead.skills ?? [] }, ws);
    }
    await resume.click();
    await expect(box).toHaveValue(task);
    await expect(edit.getByRole("button", { name: "Remove application.txt" })).toBeVisible();
    await expect(edit).toContainText(lead.name);
    await edit.getByText("Skill versions", { exact: true }).click();
    await expect(edit.getByText(/Revision 1/)).toHaveCount(3);
    await expect(edit.getByText(/Revision 1/).first()).toBeVisible();
    expect(attempts).toHaveLength(1);
    expect(await chats()).toEqual([]);
    expect(await app.call("runs.list", {}, ws)).toEqual([]);

    const reply = "I checked the three application skills.";
    app.ai.turns.push({
      when: task,
      steps: [
        ...ids.map((name) => () => ({ tool: { name: "skills.read", input: { name } } })),
        () => ({ text: reply }),
      ],
    });
    await send.click();
    await expect(page).toHaveURL(/\/chat\/[^/?]+$/);
    await expect(page.getByRole("log", { name: "Conversation" }).getByText(reply)).toBeVisible();
    const id = new URL(page.url()).pathname.split("/").at(-1)!;
    await expect
      .poll(() => app.call("runs.list", {}, ws))
      .toMatchObject([{ conversation_id: id, agent_id: lead.id, state: "done" }]);
    const input = { conversation_id: id };
    expect(await chats()).toMatchObject([
      { id, agent_ids: [lead.id], kind: "direct", state: "open", queued: 0 },
    ]);
    expect(await app.call("messages.queue", input, ws)).toEqual([]);
    const history = (await app.call("messages.list", input, ws)) as Message[];
    expect(history.filter((m) => m.sender.kind === "owner")).toMatchObject([
      {
        state: "complete",
        parts: [
          { type: "text", text: task },
          { type: "file", file_id: file!.id, version: file!.version, sha256: file!.sha256 },
        ],
      },
    ]);
    for (const skill of skills)
      expect(await app.call("skills.get", { id: skill.id }, ws)).toMatchObject({
        uses: 1,
        current: { id: skill.current!.id },
      });
    await page.goto(app.url + "/market?kind=skill");
    await show.click();
    await expect(use).toBeVisible();
    await expect(resume).toHaveCount(0);
    expect(attempts).toMatchObject([request, request]);
    expect(attempts[1]!.files).toEqual([file]);
    expect(otherWrites).toEqual([]);
  });
}
