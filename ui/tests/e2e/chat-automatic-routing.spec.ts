import type { Agent, Conversation, Run, Task } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const copies = {
  en: {
    discussions: "Discussions",
    settings: "Team chat settings",
    automatic: "Let the lead choose recipients automatically",
    on: "Automatic routing on",
    save: "Save",
    send: "Send",
    assignment: "Leela chose these recipients.",
    request: "Review the sign and the workshop audience.",
    design: "Align the heading to the left.",
    research: "Include one example for first-time visitors.",
  },
  hi: {
    discussions: "चर्चाएँ",
    settings: "टीम की बातचीत की सेटिंग",
    automatic: "मुख्य एजेंट को जवाब देने वाले एजेंट अपने आप चुनने दें",
    on: "जवाब देने वाले एजेंट अपने आप चुने जाते हैं",
    save: "सहेजें",
    send: "भेजें",
    assignment: "Leela ने जवाब देने के लिए इन्हें चुना।",
    request: "साइन और कार्यशाला के दर्शकों की समीक्षा करें।",
    design: "शीर्षक बाईं ओर रखें।",
    research: "पहली बार आने वालों के लिए एक उदाहरण दें।",
  },
};

for (const [locale, copy] of Object.entries(copies)) {
  test(`a channel owner can enable automatic routing and see each task result (${locale})`, async ({
    fresh: app,
    page,
  }) => {
    await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
    const workspace = await app.workspace("Paper workshop");
    const agent = async (name: string, role: string) =>
      (await app.call(
        "agents.create",
        { name, role, provider_id: "openai", wait_for_ai: true, plan_first: false, skills: ["@none"] },
        workspace,
      )) as Agent;
    const lead = await agent("Leela", "Workshop lead");
    const design = await agent("Asha", "Poster design");
    const research = await agent("Ravi", "Audience research");
    const { id } = (await app.call(
      "conversations.create",
      { title: "Workshop planning", agent_ids: [lead.id, design.id, research.id] },
      workspace,
    )) as Conversation;
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language, theme: "dark" }));
    }, locale);
    await page.route("**/*", (route) =>
      new URL(route.request().url()).origin === app.url ? route.continue() : route.abort(),
    );
    app.ai.asked = [];
    const picks = [
      { agent_id: design.id, reason: "Poster design" },
      { agent_id: research.id, reason: "Audience research" },
    ];
    app.ai.turns.push({
      when: copy.request,
      steps: [
        () => {
          const input = JSON.stringify(app.ai.asked?.at(-1)?.input);
          if (input.includes("Choose which team members should answer"))
            return { text: JSON.stringify({ picks }) };
          if (input.includes("You are Asha")) return { text: copy.design };
          if (input.includes("You are Ravi")) return { text: copy.research };
          return { text: "Unexpected recipient." };
        },
      ],
    });
    await app.open(page, "/chat/" + id, workspace);
    await page.getByRole("button", { name: copy.discussions, exact: true }).click();
    await page.getByRole("button", { name: copy.settings, exact: true }).click();
    const settings = page.getByRole("dialog", { name: copy.settings });
    const automatic = settings.getByRole("checkbox", { name: copy.automatic });
    await expect(automatic).not.toBeChecked();
    await automatic.check();
    await settings.getByRole("button", { name: copy.save, exact: true }).click();
    await expect(page.getByText(copy.on, { exact: true })).toBeVisible();
    expect(app.ai.asked).toEqual([]);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: copy.discussions, exact: true })).toBeHidden();

    await page.locator("textarea[data-message]").fill(copy.request);
    await page.getByRole("button", { name: copy.send, exact: true }).click();
    const articles = page.getByRole("article");
    const assignment = articles.filter({ has: page.getByText(copy.assignment, { exact: true }) });
    await expect(assignment).toBeVisible();
    await expect(assignment.getByText("Asha: Poster design", { exact: true })).toBeVisible();
    await expect(assignment.getByText("Ravi: Audience research", { exact: true })).toBeVisible();
    for (const [name, result] of [
      ["Asha", copy.design],
      ["Ravi", copy.research],
    ] as const) {
      const article = page.getByRole("article", {
        name: locale === "hi" ? name + " ने कहा" : name + " said",
        exact: true,
      });
      await expect(article.getByText(result, { exact: true })).toBeVisible();
    }

    const runs = async () => (await app.call("runs.list", { conversation_id: id }, workspace)) as Run[];
    await expect.poll(async () => (await runs()).filter((run) => run.state === "done").length).toBe(2);
    const replies = await runs();
    expect(replies).toHaveLength(2);
    expect(new Set(replies.map(({ task_id }) => task_id)).size).toBe(2);
    for (const run of replies) {
      expect(run.parent_run_id).toBeNull();
      expect(run.root_run_id).toBe(run.id);
      const task = (await app.call("tasks.get", { id: run.task_id }, workspace)) as Task;
      const result = run.agent_id === design.id ? copy.design : copy.research;
      expect(task).toMatchObject({
        agent_id: run.agent_id,
        result,
        state: "done",
      });
      const card = assignment
        .getByRole("region", { name: task.title, exact: true })
        .filter({ has: page.getByText(result, { exact: true }) });
      await card.getByRole("button", { name: locale === "hi" ? "खोलें" : "Open", exact: true }).click();
      await expect(page.locator("[data-panel-body]").getByText(result, { exact: true })).toBeVisible();
    }
    expect(app.ai.asked).toHaveLength(3);
  });
}
