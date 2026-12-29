import type { Page } from "@playwright/test";
import type { Conversation, Pairing, Task } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";

const openTeam = async (page: Page) => {
  await page.getByRole("button", { name: "Team and tasks" }).click();
  return page.getByRole("dialog", { name: "Team and tasks" });
};

async function join(app: Stage, page: Page, ws: string, id: string, role: "viewer" | "member", name: string) {
  const { code } = (await app.call("devices.pair_start", { role, workspaces: [ws] })) as Pairing;
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/chat/" + id);
  if ((page.viewportSize()?.width ?? 0) < 768)
    await page.getByRole("button", { name: "Chat tools", exact: true }).click();
  return openTeam(page);
}

test("a shared checklist has no automatic assignment and a handoff requires an exact agent and current task", async ({
  page,
  app,
  browser,
}, info) => {
  const ws = await app.workspace("Interview team");
  const { id: a } = (await app.call("agents.create", { name: "Asha" }, ws)) as { id: string };
  const { id: b } = (await app.call("agents.lead", {}, ws)) as { id: string };
  const { id } = (await app.call(
    "conversations.create",
    { title: "Interview slots", agent_ids: [a, b] },
    ws,
  )) as Conversation;
  const other = (await app.call("conversations.create", { title: "Separate room" }, ws)) as Conversation;
  await app.call(
    "tasks.create",
    { origin: "checklist:another", title: "Other room only", about: { type: "conversation", id: other.id } },
    ws,
  );
  const tasks = async () =>
    (await app.call("tasks.list", { about: { type: "conversation", id } }, ws)) as Task[];
  const runs = async () => await app.call("runs.list", {}, ws);
  await app.open(page, "/chat/" + id, ws);
  const team = await openTeam(page);
  const form = team.getByRole("form", { name: "Shared checklist" });
  const input = form.getByRole("textbox", { name: "Add a checklist item" });
  await expect(form).toContainText("Work in Interview team");
  await expect(team).not.toContainText("Other room only");
  const title = "Check interview times";
  await input.fill(title);
  await input.press("Enter");
  const done = team.getByRole("checkbox", { name: "Mark done · " + title });
  await expect(done).toBeVisible();
  await expect(input).toHaveValue("");
  const [task] = await tasks();
  expect(task).toMatchObject({ agent_id: null, attempts: 0, state: "todo" });
  expect(await runs()).toHaveLength(0);
  await page.screenshot({ path: info.outputPath("checklist.png"), animations: "disabled" });
  await team.getByRole("button", { name: "Search and filter tasks" }).click();
  const search = team.getByRole("searchbox", { name: "Search tasks, results or agents" });
  await search.fill("unlisted");
  await expect(team.getByText("No matching tasks")).toBeVisible();
  await search.fill("");
  await expect(done).toBeVisible();
  await team.getByRole("button", { name: "Search and filter tasks" }).click();
  const member = await browser.newPage({ viewport: { width: 375, height: 820 } });
  const reader = await browser.newPage();
  try {
    const peer = await join(app, member, ws, id, "member", "Second teammate");
    await peer.getByRole("checkbox", { name: "Mark done · " + title }).click();
    await expect(team.getByRole("checkbox", { name: "Reopen " + title })).toBeChecked();
    await team.getByRole("checkbox", { name: "Reopen " + title }).click();
    await expect(peer.getByRole("checkbox", { name: "Mark done · " + title })).not.toBeChecked();
    await peer.getByRole("textbox", { name: "Add a checklist item" }).fill("Confirm the meeting link");
    await peer.getByRole("button", { name: "Add to shared checklist" }).click();
    await expect(team.getByRole("checkbox", { name: /Mark done · Confirm/ })).toBeVisible();
    await member.screenshot({ path: info.outputPath("mobile.png"), animations: "disabled" });
    expect(await peer.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
    const viewer = await join(app, reader, ws, id, "viewer", "Read only");
    await expect(viewer.getByRole("checkbox", { name: "Mark done · " + title })).toBeDisabled();
    await expect(viewer.getByRole("button", { name: /Review handoff|Add to shared checklist/ })).toHaveCount(
      0,
    );
    await expect(viewer.getByRole("textbox", { name: "Add a checklist item" })).toHaveCount(0);
    expect(await runs()).toHaveLength(0);
    await team.getByRole("button", { name: "Review handoff · " + title }).click();
    const assign = async () => {
      await page.getByRole("combobox", { name: "Who", exact: true }).click();
      await page.getByRole("option", { name: "Asha" }).click();
      return page.getByRole("dialog", { name: "Review handoff" });
    };
    const review = await assign();
    await expect(review).toContainText(title);
    await expect(review).toContainText("Asha");
    await page.screenshot({ path: info.outputPath("handoff.png"), animations: "disabled" });
    await review.getByRole("button", { name: "Cancel" }).click();
    expect(await runs()).toHaveLength(0);
    await assign();
    await app.call("tasks.update", { id: task!.id, title: "Check revised interview times" }, ws);
    await expect(review.getByRole("button", { name: "Start task" })).toBeDisabled();
    await review.getByRole("button", { name: "Cancel" }).click();
    await assign();
    await expect(review).toContainText("Check revised interview times");
    await review.getByRole("button", { name: "Start task" }).click();
    await expect.poll(async () => (await tasks()).find((t) => t.id === task!.id)?.agent_id).toBe(a);
    expect(await runs()).toHaveLength(1);
  } finally {
    await member.close();
    await reader.close();
  }
});

test("an uncertain Add checks the saved origin without duplicating another item of the same title", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Review work");
  const { id } = (await app.call("conversations.create", { title: "Receipts" }, ws)) as Conversation;
  const title = "Review sales";
  await app.call("tasks.create", { title, about: { type: "conversation", id } }, ws);
  let sends = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let pending: number | undefined;
    socket.onMessage((msg) => {
      const frame = JSON.parse(String(msg));
      if (frame.op === "tasks.create") {
        sends++;
        pending = frame.id;
      }
      server.send(msg);
    });
    server.onMessage((msg) => {
      const frame = JSON.parse(String(msg));
      if (pending !== undefined && frame.id === pending && frame.ok)
        socket.send(JSON.stringify({ id: pending, error: { code: "uncertain", message: "Lost reply" } }));
      else socket.send(msg);
    });
  });
  await app.open(page, "/chat/" + id, ws);
  const team = await openTeam(page);
  const field = team.getByRole("textbox", { name: "Add a checklist item" });
  await field.fill(title);
  await field.press("Enter");
  const verify = team.getByRole("button", { name: "Check for saved item" });
  await expect(verify).toBeVisible();
  await expect(team.getByRole("button", { name: "Add to shared checklist" })).toBeDisabled();
  await field.press("Enter");
  expect(sends).toBe(1);
  await verify.click();
  await expect(field).toHaveValue("");
  await expect(team.getByText(/Added to Work/)).toBeVisible();
  await expect(team.getByText("Lost reply")).toHaveCount(0);
  expect(await app.call("tasks.list", {}, ws)).toHaveLength(2);
  expect(sends).toBe(1);
});
