import type { ChatJobs, Conversation, Task } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const hi of [false, true]) {
  test(`archive a chat task, find it and restore it in ${hi ? "Hindi" : "English"}`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Fictional design studio");
    const chat = (await app.call("conversations.create", { title: "Launch plan" }, ws)) as Conversation;
    const about = { type: "conversation", id: chat.id };
    const item = (await app.call(
      "tasks.create",
      { title: "Choose a paper sample", about, origin: "checklist:sample" },
      ws,
    )) as Task;
    const work = (await app.call(
      "tasks.create",
      { title: "Proofread the headline", about, agent_id: chat.agent_ids[0] },
      ws,
    )) as Task;
    const get = async (id: string) => (await app.call("tasks.get", { id }, ws)) as Task;
    await expect.poll(async () => (await get(work.id)).state).toBe("done");
    const finished = await get(work.id);
    if (hi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "light" })),
      );
    const archive = hi ? "संग्रह में रखें" : "Archive";
    const restore = hi ? "वापस लाएँ" : "Restore";
    await app.open(page, "/chat/" + chat.id, ws);

    // Finished agent work leaves the strip, and the strip still leads to it.
    const strip = page.getByRole("region", { name: hi ? "साथ चल रहे काम" : "Background tasks" });
    await strip.getByRole("button", { name: /Proofread the headline/ }).click();
    await strip.getByRole("button", { name: archive, exact: true }).click();
    await expect(strip.getByRole("button", { name: /Proofread the headline/ })).toHaveCount(0);
    await page.reload();
    await strip.getByRole("button", { name: hi ? "इस चैट के काम" : "Tasks in this chat" }).click();
    const all = page.getByRole("dialog", { name: hi ? "इस चैट के काम" : "Tasks in this chat" });
    await all.getByRole("button", { name: hi ? "संग्रह में 1" : "Archived 1" }).click();
    await all.getByRole("button", { name: /Proofread the headline/ }).click();
    await all.getByRole("button", { name: restore, exact: true }).click();
    await expect(all.getByRole("button", { name: hi ? "संग्रह में 0" : "Archived 0" })).toBeVisible();
    await page.keyboard.press("Escape");
    expect(await get(work.id)).toEqual(finished);

    // An item of the shared checklist, from its own panel.
    await app.call("tasks.archive", { id: item.id, expected_update: item.updated_at }, ws);
    await page.getByRole("button", { name: hi ? "टीम और काम" : "Team and tasks" }).click();
    const team = page.getByRole("dialog", { name: hi ? "टीम और काम" : "Team and tasks" });
    await expect(team.getByText("Proofread the headline")).toBeVisible();
    await expect(team.getByText("Choose a paper sample")).toHaveCount(0);
    await team.getByRole("button", { name: hi ? "काम खोजें और छाँटें" : "Search and filter tasks" }).click();
    await team.getByRole("combobox", { name: hi ? "काम और चैट छाँटें" : "Work filter" }).click();
    await page.getByRole("option", { name: hi ? "संग्रह में रखे काम" : "Archived tasks" }).click();
    await expect(team.getByRole("checkbox")).toHaveCount(0);
    await team.getByRole("button", { name: /Choose a paper sample/ }).click();
    const panel = page.getByRole("complementary", { name: hi ? "विवरण" : "Details" });
    await expect(panel.getByText(hi ? "काम संग्रह में है" : "Task archived")).toBeVisible();
    await expect(panel.getByRole("button", { name: hi ? "पूरा मानें" : "Mark as done" })).toHaveCount(0);
    await panel.getByRole("button", { name: restore, exact: true }).click();
    await expect(panel.getByRole("button", { name: archive, exact: true })).toBeVisible();
    expect((await get(item.id)).state).toBe("todo");
    const jobs = (await app.call("tasks.chat_jobs", { id: chat.id }, ws)) as ChatJobs;
    expect(jobs.archived).toBe(0);
  });
}
