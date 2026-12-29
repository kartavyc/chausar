import type { Page } from "@playwright/test";
import type { Workspace, Conversation, Dashboard, ChatJobs, Message } from "../../src/contracts";
import { expect, test, KEYS, type Stage } from "./fixtures";
import { caller } from "./seed";

async function start(app: Stage, page: Page) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const original = await app.workspace("Do not share");
  await app.open(page, "/settings/devices", original);
  await page.getByRole("button", { name: "Set up two people" }).click();
  const dialog = page.getByRole("dialog", { name: "Set up two people" });
  const create = dialog.getByRole("button", { name: "Create spaces and codes" });
  await dialog.getByRole("textbox", { name: "First person" }).fill("Mina");
  await dialog.getByRole("textbox", { name: "Second person" }).fill("  MINA  ");
  await expect(create).toBeDisabled();
  await dialog.getByRole("textbox", { name: "Second person" }).fill("Hari");
  await dialog.getByLabel("Shared workspace").fill("Workshop");
  await create.click();
  return { dialog, original };
}
async function redeem(app: Stage, code: string) {
  const result = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  return (await result.json()) as { ok?: { token: string; role: string; name: string }; error?: unknown };
}

test("two one-use codes allow only the shared room and each person's own work, even on the same browser", async ({
  fresh,
  page,
  browser,
}) => {
  const { dialog, original } = await start(fresh, page);
  const codes = dialog.locator("code");
  await expect(codes).toHaveCount(2);
  const [a, b] = (await codes.allTextContents()) as [string, string];
  expect(a !== b).toBe(true);
  expect(
    await page.evaluate(
      (vals) =>
        vals.some(
          (s) => JSON.stringify(localStorage).includes(s) || JSON.stringify(sessionStorage).includes(s),
        ),
      [a, b],
    ),
  ).toBe(false);
  expect((await dialog.textContent())?.includes(fresh.token)).toBe(false);
  const one = (await redeem(fresh, a)).ok!;
  const two = (await redeem(fresh, b)).ok!;
  expect(one.role).toBe("member");
  expect(two.role).toBe("member");
  expect((await redeem(fresh, a)).ok).toBeUndefined();
  expect((await redeem(fresh, b)).ok).toBeUndefined();
  await expect(dialog.getByText("Connected", { exact: true })).toHaveCount(2);
  await expect(codes).toHaveCount(0);
  const left = caller(fresh.url, one.token),
    right = caller(fresh.url, two.token);
  const first = (await left("workspaces.list")) as Workspace[];
  const second = (await right("workspaces.list")) as Workspace[];
  expect(first.map((w) => w.name).sort()).toEqual(["Mina · Personal", "Workshop"]);
  expect(second.map((w) => w.name).sort()).toEqual(["Hari · Personal", "Workshop"]);
  const common = first.find((w) => w.kind === "business")!.id;
  expect(second.find((w) => w.kind === "business")?.id).toBe(common);
  const mine = first.find((w) => w.kind === "personal")!.id;
  const theirs = second.find((w) => w.kind === "personal")!.id;
  for (const [person, own, forbidden] of [
    [left, mine, theirs],
    [right, theirs, mine],
  ] as const) {
    await expect(person("conversations.list", {}, common)).resolves.toMatchObject([
      { kind: "group", title: "Team chat" },
    ]);
    await expect(person("conversations.list", {}, own)).resolves.toMatchObject([{ kind: "direct" }]);
    await expect(person("conversations.list", {}, forbidden)).rejects.toThrow();
    await expect(person("conversations.list", {}, original)).rejects.toThrow();
    await expect(person("devices.list", {})).rejects.toThrow();
  }
  const [chat] = (await fresh.call("conversations.list", {}, mine)) as Conversation[];
  const board = (await fresh.call(
    "dashboards.save",
    {
      title: "Mina private dashboard",
      pages: [
        { title: "Today", widgets: [{ kind: "stat", title: "Personal leads", query: { type: "lead" } }] },
      ],
    },
    mine,
  )) as Dashboard;
  await expect(right("dashboards.get", { id: board.id }, mine)).rejects.toThrow();
  await expect(right("conversations.get", { id: chat!.id }, common)).rejects.toThrow();

  const profile = await browser.newContext();
  try {
    const tab = await profile.newPage();
    await tab.goto(fresh.url + "/#token=" + one.token);
    // Switching through the menu sets both this window's selection and the
    // default for a new window. Writing just the latter races the first open.
    const picker = tab.getByRole("button", { name: /^Workspace: / });
    for (const name of ["Workshop", "Mina · Personal"]) {
      await picker.click();
      await tab.getByRole("menuitemcheckbox", { name, exact: true }).click();
      await expect(picker).toHaveAccessibleName("Workspace: " + name);
    }
    await tab.reload();
    await expect(picker).toHaveAccessibleName("Workspace: Mina · Personal");
    await expect(tab.getByRole("link", { name: "Settings", exact: true })).toBeVisible();
    await expect(tab.getByRole("button", { name: "Use computer" })).toHaveCount(0);
    await tab.goto(fresh.url + "/settings/computer");
    await expect(tab.getByRole("heading", { name: "Settings", exact: true })).toBeVisible();
    await expect(tab.getByText("Computer control", { exact: true })).toHaveCount(0);
    await tab.goto(fresh.url + "/chat/" + chat!.id);
    await expect(tab.getByRole("main")).toContainText("Mina’s notes");
    const dash = await profile.newPage();
    await dash.goto(fresh.url + "/dashboards/" + board.id);
    await expect(dash.getByRole("main")).toContainText("Mina private dashboard");
    const next = await profile.newPage();
    await next.goto(fresh.url + "/#token=" + two.token);
    for (const previous of [tab, dash]) {
      await expect(previous).toHaveURL(fresh.url + "/");
      await expect(previous.getByRole("main")).toBeVisible();
      await expect(previous.locator("body")).not.toContainText(
        /Mina’s notes|Mina private dashboard|Mina · Personal/,
      );
    }
  } finally {
    await profile.close();
  }
});

test("closing setup cancels unused codes and repeating it never adopts existing work", async ({
  fresh,
  page,
}) => {
  const { dialog } = await start(fresh, page);
  const codes = dialog.locator("code");
  await expect(codes).toHaveCount(2);
  const issued = await codes.allTextContents();
  await dialog.getByRole("button", { name: "Cancel unused codes" }).click();
  await expect(dialog).toHaveCount(0);
  for (const code of issued) expect((await redeem(fresh, code)).ok).toBeUndefined();
  const before = await fresh.call("workspaces.list");
  await page.getByRole("button", { name: "Set up two people" }).click();
  await dialog.getByRole("textbox", { name: "First person" }).fill("Mina");
  await dialog.getByRole("textbox", { name: "Second person" }).fill("Hari");
  await dialog.getByLabel("Shared workspace").fill("Workshop");
  await dialog.getByRole("button", { name: "Create spaces and codes" }).click();
  await expect(dialog.getByRole("alert")).toContainText("already exists");
  await expect(dialog.locator("code")).toHaveCount(0);
  expect(await fresh.call("workspaces.list")).toEqual(before);
});

test("setup resumes after workspace and chat replies are lost without creating duplicates", async ({
  fresh,
  page,
}) => {
  // Real writes go to the engine. Drop the connection only after each write has completed.
  const drop = ["devices.team_create", "conversations.create"];
  let connected = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let id: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (drop.length && frame.op === drop[0]) id = frame.id;
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.hello) connected = true;
      if (id !== undefined && frame.id === id && frame.ok) {
        connected = false;
        drop.shift();
        void socket.close();
        return;
      }
      socket.send(message);
    });
  });
  const { dialog } = await start(fresh, page);
  for (const remaining of [1, 0]) {
    await expect.poll(() => drop.length).toBe(remaining);
    await expect(dialog.getByRole("button", { name: "Resume setup" })).toBeVisible();
    await expect.poll(() => connected).toBe(true);
    await dialog.getByRole("button", { name: "Resume setup" }).click();
  }
  await expect(dialog.locator("code")).toHaveCount(2);
  const rooms = (await fresh.call("workspaces.list")) as Workspace[];
  const made = rooms.filter((w) => !["Personal", "Do not share"].includes(w.name));
  expect(made.map((w) => w.name).sort()).toEqual(["Hari · Personal", "Mina · Personal", "Workshop"]);
  for (const room of made) expect(await fresh.call("conversations.list", {}, room.id)).toHaveLength(1);
  await dialog.getByRole("button", { name: "Cancel unused codes" }).click();
});

test("a device with blanket access must be narrowed before creating personal spaces", async ({
  fresh,
  page,
}) => {
  const broad = (await fresh.call("devices.pair_start", { role: "viewer", name: "Lobby", every: true })) as {
    code: string;
  };
  expect((await redeem(fresh, broad.code)).ok?.role).toBe("viewer");
  const { dialog } = await start(fresh, page);
  await expect(dialog.getByRole("alert")).toContainText("can see every workspace");
  await expect(dialog.locator("code")).toHaveCount(0);
  const list = (await fresh.call("workspaces.list")) as Workspace[];
  expect(list.map((w) => w.name)).not.toContain("Workshop");
});

test("both members can ask Chausar in the team room and get separate answers in personal chats", async ({
  fresh,
  page,
  browser,
}, info) => {
  const { dialog } = await start(fresh, page);
  const codes = dialog.locator("code");
  await expect(codes).toHaveCount(2);
  const members = await Promise.all(
    (await codes.allTextContents()).map(async (code) => {
      const { token, name } = (await redeem(fresh, code)).ok!;
      const call = caller(fresh.url, token);
      const work = (await call("workspaces.list")) as Workspace[];
      async function room(kind: Workspace["kind"]) {
        const id = work.find((w) => w.kind === kind)!.id;
        const [chat] = (await call("conversations.list", {}, id)) as Conversation[];
        return chat!.id;
      }
      const tab = await browser.newPage();
      await tab.goto(fresh.url + "/#token=" + token);
      const team = await room("business");
      const personal = await room("personal");
      await tab.goto(fresh.url + "/chat/" + team);
      const ask = async (message: string) => {
        const box = tab.getByRole("textbox", { name: /Message/ }).last();
        await box.fill(message);
        await box.press("Enter");
      };
      return { tab, ask, name, personal, team, call, shared: work.find((w) => w.kind === "business")!.id };
    }),
  );
  try {
    const [first, second] = members;
    expect(first!.team).toBe(second!.team);
    expect(first!.personal).not.toBe(second!.personal);
    const answers = (tab: Page) => tab.getByRole("article").filter({ hasText: "Here is a short answer." });
    const questions = ["Check our outline", "What should we review next?"];
    for (const [i, member] of members.entries()) {
      const question = questions[i]!;
      await member.ask(question);
      for (const reader of members) {
        const { tab } = reader;
        const author = reader === member ? "You said" : `${member.name} said`;
        const original = tab
          .getByRole("article", { name: author, exact: true })
          .filter({ has: tab.getByText(question, { exact: true }) });
        await expect(original).toHaveCount(1);
        await expect(answers(tab)).toHaveCount(i + 1, { timeout: 15000 });
        await expect(answers(tab).getByRole("button", { name: question, exact: true })).toHaveCount(1);
      }
    }
    await first!.tab.screenshot({ path: info.outputPath("two-members.png") });
    await Promise.all(
      members.map(async ({ tab, ask, personal }, i) => {
        await tab.getByRole("button", { name: "Who can read this chat?" }).click();
        await tab
          .getByRole("region", { name: "Switch workspace" })
          .getByRole("button", { name: /Personal/ })
          .click();
        await expect(tab).toHaveURL(fresh.url + "/chat/new");
        const notes = tab.locator(`[data-chat-link][href="/chat/${personal}"]`);
        if (!(await tab.getByRole("complementary", { name: "Conversations" }).isVisible()))
          await tab.getByRole("button", { name: "Conversations", exact: true }).click();
        await notes.getByText(i === 0 ? "Mina’s notes" : "Hari’s notes", { exact: true }).click();
        await expect(tab).toHaveURL(fresh.url + "/chat/" + personal);
        await ask("Personal question number " + i);
        await expect(answers(tab)).toHaveCount(1, { timeout: 15000 });
        await expect(tab.getByRole("main")).not.toContainText("Personal question number " + (1 - i));
        await expect(tab.getByRole("main")).not.toContainText("Check our outline");
      }),
    );
    // Once both personal answers exist, check again from each member’s shared workspace.
    for (const [i, { tab, call, shared, team }] of members.entries()) {
      const outside = members[1 - i]!.personal;
      await expect(call("messages.list", { conversation_id: outside }, shared)).rejects.toThrow();
      const room = (await call("messages.list", { conversation_id: team }, shared)) as Message[];
      expect(room.filter((m) => m.sender.kind === "person").map((m) => m.parts)).toMatchObject(
        questions.toReversed().map((text) => [{ type: "text", text }]),
      );
      expect(JSON.stringify(room)).not.toContain("Personal question number");
      await tab.reload();
      await expect(answers(tab)).toHaveCount(1);
      await expect(tab.getByRole("main")).toContainText("Personal question number " + i);
      await expect(tab.getByRole("main")).not.toContainText("Personal question number " + (1 - i));
    }
  } finally {
    await Promise.all(members.map(({ tab }) => tab.close()));
  }
});

test("two members see shared work with independent read marks and cannot open personal results", async ({
  fresh,
  page,
  browser,
}, info) => {
  const { dialog } = await start(fresh, page);
  const codes = dialog.locator("code");
  await expect(codes).toHaveCount(2);
  const [one, two] = await Promise.all(
    (await codes.allTextContents()).map(async (code) => {
      const { token } = (await redeem(fresh, code)).ok!;
      const call = caller(fresh.url, token);
      const spaces = (await call("workspaces.list")) as Workspace[];
      const shared = spaces.find((s) => s.kind === "business")!.id;
      const personal = spaces.find((s) => s.kind === "personal")!.id;
      const [team] = (await call("conversations.list", {}, shared)) as Conversation[];
      const [mine] = (await call("conversations.list", {}, personal)) as Conversation[];
      const tab = await browser.newPage();
      await tab.goto(fresh.url + "/#token=" + token);
      await tab.goto(fresh.url + "/chat/" + team!.id);
      await expect(tab.getByRole("button", { name: "Who can read this chat?" })).toBeVisible();
      return { call, shared, personal, tab, team: team!, mine: mine! };
    }),
  );
  const begin = (c: Conversation, title: string) => ({
    title,
    agent_id: c.agent_ids[0],
    about: { type: "conversation", id: c.id },
  });
  const jobs = (tab: Page) => tab.getByRole("region", { name: "Background tasks" });
  const chip = (tab: Page) => jobs(tab).getByRole("button", { name: /Review our shared outline/ });
  try {
    await one!.call("tasks.create", begin(one!.team, "Review our shared outline"), one!.shared);
    for (const tab of [one!.tab, two!.tab])
      await expect(chip(tab)).toHaveAccessibleName(/New result/, { timeout: 15000 });
    await chip(one!.tab).click();
    await expect(jobs(one!.tab).getByText("Here is a short answer.")).toBeVisible();
    await expect(chip(one!.tab)).not.toHaveAccessibleName(/New result/);
    await two!.tab.reload();
    await expect(chip(two!.tab)).toHaveAccessibleName(/New result/);
    for (const [member, other] of [
      [one!, two!],
      [two!, one!],
    ] as const) {
      const id = member.mine.id;
      await member.call("tasks.create", begin(member.mine, "Private supplier list"), member.personal);
      await expect
        .poll(
          async () => ((await member.call("tasks.chat_jobs", { id }, member.personal)) as ChatJobs).completed,
          { timeout: 15000 },
        )
        .toBe(1);
      const {
        jobs: [job],
      } = (await member.call("tasks.chat_jobs", { id }, member.personal)) as ChatJobs;
      expect(job!.conversation_id).toBeTruthy();
      await expect(other.call("tasks.chat_jobs", { id }, member.personal)).rejects.toThrow();
      await expect(other.call("tasks.chat_jobs", { id }, other.shared)).rejects.toThrow();
      await expect(other.call("tasks.get", { id: job!.id }, other.shared)).rejects.toThrow();
      await expect(
        other.call("messages.list", { conversation_id: job!.conversation_id }, other.shared),
      ).rejects.toThrow();
    }
    for (const member of [one!, two!]) {
      await member.tab.reload();
      await expect(chip(member.tab)).toBeVisible();
      await member.tab.getByRole("button", { name: "Conversations", exact: true }).click();
      await expect(jobs(member.tab)).not.toContainText("Private supplier");
      await expect(
        member.call("tasks.chat_jobs", { id: member.team.id }, member.shared),
      ).resolves.toMatchObject({ completed: 1, jobs: [{ title: "Review our shared outline" }] });
    }
    await expect(chip(one!.tab)).not.toHaveAccessibleName(/New result/);
    await expect(chip(two!.tab)).toHaveAccessibleName(/New result/);
    const link = (tab: Page) => tab.getByRole("link", { name: /Tasks in Team chat · / });
    await expect(link(one!.tab)).toHaveText("1 finished task");
    await expect(link(two!.tab)).toHaveText("New result");
    await two!.tab.screenshot({ path: info.outputPath("shared-task.png") });

    // A job created from the second member's chat reaches both lists, without
    // revealing either personal chat or clearing a previously unread result.
    const box = two!.tab.getByRole("textbox", { name: /Message/ }).last();
    await box.fill("Draft stays here");
    await jobs(two!.tab).getByRole("button", { name: "New task" }).click();
    const create = two!.tab.getByRole("dialog", { name: "New task" });
    await create.getByLabel("What needs doing").fill("Check the headings");
    await create.getByRole("button", { name: /Add and start/ }).click();
    await two!.tab.getByRole("button", { name: "Close panel" }).click();
    await expect(link(one!.tab)).toHaveText("New result");
    await expect(jobs(two!.tab).getByRole("button", { name: /Check the headings/ })).toHaveAccessibleName(
      /New result/,
    );
    const activity = await two!.call(
      "tasks.chat_activity",
      { ids: [one!.team.id, one!.mine.id] },
      two!.shared,
    );
    expect(activity).toMatchObject([{ id: two!.team.id, completed: 2 }]);
    expect(JSON.stringify(activity)).not.toMatch(/Private supplier|shared outline|short answer|headings/);
    await expect(two!.call("tasks.chat_activity", { ids: [one!.mine.id] }, one!.personal)).rejects.toThrow();
    await two!.tab.getByRole("button", { name: "Conversations", exact: true }).click();
    await link(two!.tab).focus();
    await two!.tab.keyboard.press("Enter");
    const all = two!.tab.getByRole("dialog", { name: "Tasks in this chat" });
    await expect(all.getByRole("button", { name: /Finished 2/ })).toHaveAttribute("aria-pressed", "true");
    await expect(all.getByText("New result")).toHaveCount(2);
    await all.getByRole("button", { name: /Check the headings/ }).click();
    await expect(all.getByText("Here is a short answer.")).toBeVisible();
    await all.getByRole("button", { name: "Close task preview" }).click();
    await expect(all.getByText("New result")).toHaveCount(1);
    await two!.tab.screenshot({ path: info.outputPath("one-left.png") });
    await two!.tab.keyboard.press("Escape");
    await expect(link(two!.tab)).toHaveText("New result");
    await expect(box).toHaveValue("Draft stays here");
    await two!.tab.getByRole("button", { name: "Filter conversations" }).click();
    await two!.tab.getByText("Unread", { exact: true }).last().click();
    await expect(link(two!.tab)).toHaveText("New result");
    await chip(two!.tab).click();
    await expect(link(two!.tab)).toHaveCount(0);
    await two!.tab.getByRole("button", { name: "Clear conversation filter" }).click();
    await expect(link(two!.tab)).toHaveText("2 finished tasks");
    await expect(link(one!.tab)).toHaveText("New result");
  } finally {
    await Promise.all([one!.tab.close(), two!.tab.close()]);
  }
});

test("an outstanding blanket code blocks new rooms and can be cancelled without revealing the code", async ({
  fresh,
  page,
}) => {
  const invitation = (await fresh.call("devices.pair_start", {
    role: "viewer",
    every: true,
    name: "Lobby display",
  })) as { code: string };
  const { dialog } = await start(fresh, page);
  await expect(dialog.getByRole("alert")).toContainText("An unused code grants access");
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  const outstanding = page.getByRole("list", { name: "Unused codes" });
  await expect(outstanding).toContainText("Lobby display");
  await expect(outstanding).toContainText("Every workspace");
  expect((await outstanding.textContent())?.includes(invitation.code)).toBe(false);
  await outstanding.getByRole("button", { name: "Cancel code" }).click();
  await expect(outstanding).toHaveCount(0);
  expect((await redeem(fresh, invitation.code)).ok).toBeUndefined();
  const spaces = (await fresh.call("workspaces.list")) as Workspace[];
  expect(spaces.map((s) => s.name)).not.toContain("Workshop");
});

test("after reload and engine restart, only the member who still needs access gets a fresh code", async ({
  fresh,
  page,
}) => {
  const { dialog } = await start(fresh, page);
  await expect(dialog.locator("code")).toHaveCount(2);
  const [used, left] = (await dialog.locator("code").allTextContents()) as [string, string];
  const first = (await redeem(fresh, used)).ok!;
  await expect(dialog.getByText("Connected", { exact: true })).toHaveCount(1);
  const original = (await fresh.call("workspaces.list")) as Workspace[];
  await page.goto("about:blank");
  fresh.kill();
  await fresh.restart();
  await page.goto(fresh.url + "/settings/devices");
  const active = page.getByRole("list", { name: "Unused codes" });
  await expect(active).toContainText("Hari");
  await expect(active).toContainText("Workshop");
  expect((await page.locator("body").innerText()).includes(left)).toBe(false);
  await active.getByRole("button", { name: "Cancel code" }).click();
  await page.getByRole("button", { name: "Resume setup" }).click();
  await expect(dialog).toContainText("Mina · Personal");
  await dialog.getByRole("button", { name: "Continue setup" }).click();
  await expect(dialog.locator("code")).toHaveCount(1);
  expect((await redeem(fresh, left)).ok).toBeUndefined();
  const second = (await redeem(fresh, await dialog.locator("code").innerText())).ok!;
  expect(second.name).toBe("Hari");
  expect(
    ((await caller(fresh.url, first.token)("workspaces.list")) as Workspace[]).map((w) => w.name).sort(),
  ).toEqual(["Mina · Personal", "Workshop"]);
  expect(((await fresh.call("workspaces.list")) as Workspace[]).map((w) => w.id)).toEqual(
    original.map((w) => w.id),
  );
  await expect(dialog.getByText("Connected", { exact: true })).toHaveCount(2);
});

test("older workspaces require an explicit choice and confirmation before recovery", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const other = await fresh.workspace("Unrelated work");
  const shared = await fresh.workspace("Old team");
  await fresh.call(
    "conversations.create",
    { kind: "group", title: "Team chat", origin: "team-setup:previous" },
    shared,
  );
  const old = (await fresh.call("workspaces.create", {
    kind: "personal",
    name: "Earlier notes",
  })) as Workspace;
  await fresh.open(page, "/settings/devices", other);
  await page.getByRole("button", { name: "Recover an earlier setup" }).click();
  const dialog = page.getByRole("dialog", { name: "Set up two people" });
  await dialog.getByRole("textbox", { name: "First person" }).fill("Anne");
  await dialog.getByRole("textbox", { name: "Second person" }).fill("Leo");
  const choose = async (label: string, value: string) => {
    const field = dialog.getByRole("combobox", { name: label });
    await expect(field).toContainText("Create new");
    await field.click();
    await page.getByRole("option", { name: value, exact: true }).click();
  };
  await choose("Shared with both people", "Old team");
  await choose("Personal space for Anne", "Earlier notes");
  const submit = dialog.getByRole("button", { name: "Confirm access and continue" });
  await expect(submit).toBeDisabled();
  await dialog.getByRole("checkbox").click();
  await submit.click();
  await expect(dialog.locator("code")).toHaveCount(2);
  const [one, two] = (await dialog.locator("code").allTextContents()) as [string, string];
  const first = (await redeem(fresh, one)).ok!,
    second = (await redeem(fresh, two)).ok!;
  const ids = async (token: string) =>
    ((await caller(fresh.url, token)("workspaces.list")) as Workspace[]).map((w) => w.id).sort();
  expect(await ids(first.token)).toEqual([old.id, shared].sort());
  expect(await ids(second.token)).not.toContain(old.id);
  expect(await ids(second.token)).not.toContain(other);
  expect(await fresh.call("conversations.list", {}, shared)).toHaveLength(1);
});

test("a signed-out team member can rejoin from the same setup without showing used or cancelled codes", async ({
  fresh,
  page,
}) => {
  const { dialog } = await start(fresh, page);
  const codes = dialog.locator("code");
  await expect(codes).toHaveCount(2);
  const [a, b] = (await codes.allTextContents()) as [string, string];
  const first = (await redeem(fresh, a)).ok!;
  await expect(codes).toHaveCount(1);
  const [pending] = (await fresh.call("devices.pairings")) as { id: string }[];
  await fresh.call("devices.pair_cancel", { id: pending!.id });
  await expect(codes).toHaveCount(0);
  await caller(fresh.url, first.token)("devices.sign_out");
  await expect(dialog.getByText("This code is no longer active.")).toHaveCount(2);
  await expect(codes).toHaveCount(0);
  await dialog.getByRole("button", { name: "Renew expired codes" }).click();
  await expect(codes).toHaveCount(2);
  expect((await redeem(fresh, a)).ok).toBeUndefined();
  expect((await redeem(fresh, b)).ok).toBeUndefined();
  const [next] = (await codes.allTextContents()) as [string, string];
  expect((await redeem(fresh, next)).ok?.name).toBe("Mina");
  await expect(dialog.getByText("Connected", { exact: true })).toHaveCount(1);
});

test("one switch opens each member’s own saved chat, keeps drafts in place and refuses an archived destination", async ({
  fresh,
  page,
  browser,
}, info) => {
  const { dialog } = await start(fresh, page);
  const codes = dialog.locator("code");
  await expect(codes).toHaveCount(2);
  const tokens = await Promise.all(
    (await codes.allTextContents()).map(async (code) => (await redeem(fresh, code)).ok!),
  );
  const tabs = await Promise.all(tokens.map(() => browser.newPage()));
  try {
    for (const [i, tab] of tabs.entries()) {
      const person = tokens[i]!;
      const run = caller(fresh.url, person.token);
      const rooms = (await run("workspaces.list")) as Workspace[];
      const shared = rooms.find((w) => w.kind === "business")!,
        own = rooms.find((w) => w.kind === "personal")!;
      const team = ((await run("conversations.list", {}, shared.id)) as Conversation[])[0]!;
      const personal = ((await run("conversations.list", {}, own.id)) as Conversation[])[0]!;
      await tab.goto(fresh.url + "/#token=" + person.token);
      await tab.goto(fresh.url + "/chat/" + team.id);
      const bar = tab.getByRole("group", { name: "Team and personal chats" });
      const teamButton = bar.getByRole("button", { name: "Team chat" });
      const ownButton = bar.getByRole("button", { name: "My chat" });
      await expect(teamButton).toHaveAttribute("aria-pressed", "true");
      const box = tab.getByRole("textbox", { name: /Message/ }).last();
      await box.fill("Team draft");
      const pick = tab.waitForEvent("filechooser");
      await tab.getByRole("button", { name: "Attach files", exact: true }).click();
      await (
        await pick
      ).setFiles({ name: "plan.txt", mimeType: "text/plain", buffer: Buffer.from("invented") });
      const remove = tab.getByRole("button", { name: "Remove plan.txt" });
      await expect(remove).toBeVisible();
      await ownButton.click();
      await expect(tab).toHaveURL(fresh.url + "/chat/" + personal.id);
      await expect(ownButton).toHaveAttribute("aria-pressed", "true");
      await expect(box).toHaveValue("");
      await expect(remove).toHaveCount(0);
      await box.fill(person.name + " only");
      await tab.screenshot({ path: info.outputPath("separate-" + i + ".png") });
      await teamButton.click();
      await expect(tab).toHaveURL(fresh.url + "/chat/" + team.id);
      await expect(box).toHaveValue("Team draft");
      await expect(remove).toBeVisible();
      await ownButton.click();
      await expect(box).toHaveValue(person.name + " only");
      await teamButton.click();
      await expect(box).toHaveValue("Team draft");
      await fresh.call("conversations.archive", { id: personal.id }, own.id);
      await ownButton.click();
      await expect(bar.locator("..").getByRole("alert")).toContainText("archived");
      await expect(box).toHaveValue("Team draft");
      await expect(tab).toHaveURL(fresh.url + "/chat/" + team.id);
    }
  } finally {
    await Promise.all(tabs.map((tab) => tab.close()));
  }
});

test("a prior team login keeps access but needs owner review before a second personal device can join", async ({
  fresh,
  page,
}, info) => {
  const { dialog } = await start(fresh, page);
  const codes = dialog.locator("code");
  await expect(codes).toHaveCount(2);
  for (const code of await codes.allTextContents()) expect((await redeem(fresh, code)).ok).toBeDefined();
  await expect(dialog.getByText("Connected", { exact: true })).toHaveCount(2);
  await dialog.getByRole("button", { name: "Done" }).click();
  const { DatabaseSync } = await import("node:sqlite");
  const db = new DatabaseSync(fresh.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=4000");
    db.prepare("UPDATE devices SET team_room=NULL WHERE name=?").run("Mina");
  } finally {
    db.close();
  }
  await page.reload();
  const member = page.getByRole("region", { name: "Access for Mina" });
  await expect(member.getByRole("alert")).toContainText("Access has not changed");
  const add = page.getByRole("button", { name: "Add another device for Mina" });
  await expect(add).toHaveCount(0);
  await member.getByRole("button", { name: "Confirm device" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Confirm device" }).click();
  await expect(add).toBeVisible();
  await add.click();
  const extra = page.getByRole("dialog", { name: "Add another device for Mina" });
  await expect(extra).not.toContainText("Hari");
  await extra.getByRole("button", { name: "Make a code" }).click();
  const key = await extra.getByText(/^[A-Z0-9]{4}-[A-Z0-9]{4}$/).innerText();
  const joined = (await redeem(fresh, key.trim())).ok!;
  const rooms = (await caller(fresh.url, joined.token)("workspaces.list")) as Workspace[];
  expect(rooms.map((w) => w.name).sort()).toEqual(["Mina · Personal", "Workshop"]);
  await page.getByRole("button", { name: "Done" }).click();
  await expect(member.getByText(/Confirmed/)).toHaveCount(2);
  await page.screenshot({ path: info.outputPath("access.png") });
});
