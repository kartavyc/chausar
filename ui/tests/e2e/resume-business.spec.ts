import type { Input, OpName, Output } from "../../src/contracts";
import { plan, research, turns, words } from "./earning";
import { KEYS, expect, test, type Stage } from "./fixtures";
import { testPort } from "./loopback";

const w = words.en;
const name = "Meera-CV.txt";
const experience = "Screened machinists for toolmakers in Kothrud";
const cv = "Meera Patil\nRecruitment and marketing, Pune\n" + experience + "\nManaged shop social accounts";
const interest = "I like helping small factories hire";
const question = "You screened machinists in Kothrud. What work interests you now?";
const goal = "I want to earn an additional ₹1 lakh per month";
const hours = "I can spend two hours a day";
const answer = `${interest}. ${goal}. ${hours}.`;
const workflow = "Check a new job brief";
const title = "A first offer to review";
const brief = `Use my experience (${experience}) to draft a hiring offer. Save it in Offer.txt. Do not send it.`;
const edit = brief + " Ask about the night shift.";
const outcome = "A saved offer for one toolmaker";
const offer =
  "I have screened machinists in Kothrud. May I shortlist three people for your open role? Which machines would they use on the night shift?";
const result = "Offer.txt is ready for review. It asks about the machines used on the night shift.";

function hiringPlan() {
  const draft = plan("en");
  const nextWeek = new Date(Date.now() + 7 * 86_400_000).toISOString().slice(0, 10);
  return {
    ...draft,
    milestones: [{ what: "Review the first offer", by: nextWeek, sign: "A draft you can read" }],
    first_task: { title, brief, outcome, agent: w.agent },
    week: [{ what: "Owners written to", target: 3 }],
    parts: {
      agents: [
        {
          name: w.agent,
          role: "Prepares hiring offers",
          instructions: "Draft offers for Meera to review. Never contact a customer.",
        },
      ],
      tasks: [{ title: "Review the offer", brief: "Check the wording before using it.", who: "you" }],
      connections: [{ connector: "gmail", why: "Track replies from owners after you write to them." }],
      workflows: [
        {
          title: workflow,
          does: "Find missing requirements before screening applicants.",
          definition: {
            nodes: [
              { id: "start", kind: "trigger", title: "Start", config: { on: "manual" } },
              {
                id: "ask",
                kind: "agent",
                title: "Review the brief",
                config: {
                  agent_id: "agent:" + w.agent,
                  prompt: "List any missing job requirements in the brief.",
                },
              },
            ],
            edges: [{ from: "start", to: "ask" }],
          },
        },
      ],
    },
  };
}

// Only the model's replies and the two market pages are scripted. Follow the same
// tool results a model sees, including the uploaded file and the revised option.
function script(fresh: Stage, url: string) {
  fresh.ai.asked = [];
  let file: string | undefined;
  fresh.ai.turns = [
    ...turns("en", url).filter((t) => t.when === w.answers || t.when === w.doubt),
    {
      // Discover the verified ID in the actual request, without listing the workspace.
      when: "Here is my CV.",
      steps: [
        () => {
          const request = fresh.ai.asked?.at(-1)?.input as { role?: string; content?: { text?: string }[] }[];
          const text = request
            .filter((i) => i.role === "user")
            .flatMap((i) => i.content?.map((p) => p.text) ?? [])
            .join("\n");
          const reads = [...text.matchAll(/\bdocuments__text \{"file_id":"(file_[a-f0-9]{32})"\}/gi)];
          file = reads.length === 1 ? reads[0]?.[1] : undefined;
          if (!file || text.includes(experience)) return { text: "Missing or ambiguous file reference." };
          return { tool: { name: "documents.text", input: { file_id: file } } };
        },
        (out) => {
          if (!file || !String(out[0]).includes(experience))
            return { text: "I could not read the attachment." };
          return {
            tool: {
              name: "profile.learn",
              input: { facts: [{ kind: "experience", text: experience, quote: experience, file }] },
            },
          };
        },
        () => ({ text: question }),
      ],
    },
    {
      when: answer,
      steps: [
        () => ({
          tool: {
            name: "profile.learn",
            input: {
              facts: [
                { kind: "interest", text: interest, quote: interest },
                { kind: "income_goal", text: goal, quote: goal, value: { amount: 100000, every: "month" } },
                { kind: "time", text: hours, quote: hours, value: { hours_a_week: 14 } },
              ],
            },
          },
        }),
        () => ({ text: w.asks }),
      ],
    },
    {
      when: `Let us write the plan for “${w.ways[0]}” together.`,
      steps: [
        () => ({ tool: { name: "plans.get", input: {} } }),
        (out) =>
          String(out[0]).includes(experience)
            ? {
                tool: {
                  name: "plans.save",
                  input: { changes: hiringPlan(), why: "Start with the three owners you know." },
                },
              }
            : { text: "The chosen plan is missing the CV experience." },
        () => ({ text: w.written }),
      ],
    },
    {
      when: edit,
      steps: [
        () => ({
          tool: { name: "files.write", input: { path: "Offer.txt", text: offer } },
        }),
        (out) => ({ text: String(out[0]).includes("Offer.txt") ? result : "Nothing saved." }),
      ],
    },
    {
      // Only pass review when the recording of the tool call includes the offer itself.
      when: offer,
      steps: [() => ({ text: JSON.stringify({ findings: [{ number: 1, met: true, evidence: result }] }) })],
    },
  ];
}

test.use({ actionTimeout: 10_000 });

test("a CV leads to a revised hiring service and its first offer", async ({ fresh, page }, info) => {
  test.setTimeout(120_000);
  const pages = await research(testPort(70 + info.workerIndex));
  try {
    script(fresh, pages.url);
    await page.setViewportSize({ width: 1440, height: 900 });
    const ws = await fresh.workspace("Meera");
    const read = <N extends OpName>(op: N, input?: Input<N>) =>
      fresh.call(op, input, ws) as Promise<Output<N>>;
    await fresh.open(page, "/", ws);
    expect(await read("profile.get")).toMatchObject({ facts: [] });
    expect(await read("conversations.list")).toEqual([]);
    const main = page.getByRole("main");
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const box = main.locator("textarea[data-message]").last();
    const said = (text: string) => main.getByRole("article").getByText(text).last();
    const send = async (text: string) => {
      await box.fill(text);
      await button("Send").click();
    };
    await button("Add key OpenAI").click();
    const key = page.getByLabel("Key", { exact: true });
    await key.fill(KEYS.good);
    await key.press("Enter");
    const picker = page.waitForEvent("filechooser");
    await main.getByRole("button", { name: /Start from my CV/ }).click();
    await (await picker).setFiles({ name, mimeType: "text/plain", buffer: Buffer.from(cv) });
    await expect(button("Remove " + name)).toBeVisible();
    await expect(box).toHaveValue(/^Here is my CV/);
    expect(await box.inputValue()).not.toContain(experience);
    await button("Send").click();
    await expect(said(question)).toBeVisible({ timeout: 20_000 });
    const requests = () =>
      fresh.ai.asked!.flatMap(
        ({ input }) => input as { role?: string; content?: { text?: string }[]; output?: string }[],
      );
    const prompts = () =>
      requests()
        .filter((i) => i.role === "user")
        .flatMap((i) => i.content?.map((p) => p.text) ?? []);
    expect(prompts().join("\n")).not.toContain(experience);
    const chat = (await read("conversations.list"))[0]!.id;
    const file = await read("files.get", { path: "Attachments/" + name });
    expect(prompts()).toContainEqual(expect.stringContaining(`documents__text {"file_id":"${file.id}"}`));
    const reads = requests().filter((i) => i.output?.includes('source="documents.text"'));
    // Later prompts repeat prior tool outputs. Check dispatches in the run itself.
    const messages = await read("messages.list", { conversation_id: chat });
    const reply = messages.find((m) => m.sender.kind === "agent" && m.run_id);
    const calls = await read("runs.calls", { id: reply!.run_id! });
    expect(calls.filter((call) => call.name === "documents.text")).toMatchObject([
      { input: { file_id: file.id }, state: "done" },
    ]);
    expect(calls.some((call) => call.name === "files.list")).toBe(false);
    expect(reads[0]?.output).toContain(experience);
    const fact = (await read("profile.get")).facts[0]!;
    expect(fact).toMatchObject({
      kind: "experience",
      origin: { kind: "document", file_id: file.id, quote: experience },
    });
    // Before any message-sourced facts exist, the owner can already inspect the CV quote.
    await button("What we know about you").click();
    await expect(page.getByRole("link", { name: new RegExp(experience) })).toHaveAttribute(
      "href",
      "/files?panel=file:" + file.id,
    );
    await page.screenshot({ path: info.outputPath("cv-source.png") });
    await page.keyboard.press("Escape");
    await send(answer);
    await expect(said(w.asks)).toBeVisible();
    expect((await read("profile.get")).facts).toContainEqual(
      expect.objectContaining({
        kind: "interest",
        origin: expect.objectContaining({ kind: "message", quote: interest, conversation_id: chat }),
      }),
    );
    fresh.ai.asked = [];
    await send(w.answers);
    await expect(said(w.found)).toBeVisible({ timeout: 60_000 });
    await button("Ways to earn").click();
    for (const heading of w.ways) await expect(page.getByRole("heading", { name: heading })).toBeVisible();
    await button("Look at " + w.ways[0]).click();
    const rests = page.getByText(/^Rests on:/).filter({ hasText: experience });
    await expect(rests).toBeVisible();
    await expect(page.getByRole("link", { name: "What small firms pay recruiters" })).toHaveAttribute(
      "href",
      pages.url + "/recruiters",
    );
    const options = await read("options.list", { conversation_id: chat });
    const selected = options.find((o) => o.body.title === w.ways[0])!;
    // The advising turn had both the document fact and the actual market page before proposing.
    const observations = requests()
      .map((i) => i.output)
      .filter((s): s is string => !!s);
    expect(
      observations.some(
        (s) => s.includes('source="profile.get"') && s.includes(fact.id) && s.includes(experience),
      ),
    ).toBe(true);
    expect(
      observations.some(
        (s) => s.includes('source="browser.read"') && s.includes("Small firms pay a freelance recruiter"),
      ),
    ).toBe(true);
    expect(selected.body.facts).toContain(fact.id);
    expect(selected.body.claims).toMatchObject([{ checked: true, source: pages.url + "/recruiters" }]);
    expect(selected.sums.month.customers).toBe(7);

    await button("I doubt something").click();
    await page.getByRole("dialog").getByRole("textbox").fill(w.doubt);
    await button("Ask to look again").click();
    await expect(said(w.changed)).toBeVisible({ timeout: 20_000 });
    await expect(rests).toBeVisible();
    await button("See what changed").click();
    const changed = page.getByRole("dialog", { name: "What changed" });
    await expect(changed.locator("del").getByText(/^7;/)).toBeVisible();
    await page.keyboard.press("Escape");
    const revised = await read("options.get", { id: selected.id });
    expect(revised).toMatchObject({
      state: "revised",
      said: [{ kind: "doubt", text: w.doubt }],
      sums: { month: { customers: 3 } },
    });
    expect(revised.body.facts).toContain(fact.id);

    // Stay beside this conversation through the manual edit and owner approval.
    await button("Choose this one").click();
    await button("Make a plan of it").click();
    await expect(page.getByText("Ready to switch on").last()).toBeVisible({ timeout: 20_000 });
    await expect(rests).toBeVisible();
    await button("Change: The first piece of work").click();
    const dialog = page.getByRole("dialog");
    const field = dialog.getByLabel("Everything needed to do it");
    await expect(field).toHaveValue(brief);
    await field.fill(edit);
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByText(edit, { exact: true })).toBeVisible();
    await button("See what it would create").click();
    for (const heading of [w.agent, workflow, title])
      await expect(dialog.getByRole("heading", { name: heading, exact: true })).toBeVisible();
    await expect(dialog).toContainText("Gmail is not connected");
    await expect(dialog).toContainText(edit);
    await page.screenshot({ path: info.outputPath("review-plan.png") });
    expect((await read("agents.list")).some((a) => a.name === w.agent)).toBe(false);
    expect((await read("workflows.list")).workflows).toEqual([]);
    expect(new URL(page.url()).pathname).toBe("/chat/" + chat);
    fresh.ai.asked = [];
    await button("Switch it on").click();
    await expect(dialog).toBeHidden();
    await expect(page.getByText("Running", { exact: true }).last()).toBeVisible({ timeout: 20_000 });
    await page.getByRole("link", { name: "Home", exact: true }).click();
    await expect(main.getByText(result).first()).toBeVisible({ timeout: 20_000 });
    expect(prompts()).toContainEqual(expect.stringContaining(edit));
    expect(
      prompts().some((text) => text?.includes("The work should achieve: " + outcome) && text.includes(offer)),
    ).toBe(true);

    // Reopen the same workspace after a cold start. Check the work and its
    // evidence independently of the scripted model's claim that it was saved.
    await page.goto("about:blank");
    await fresh.kill();
    await fresh.restart();
    await fresh.open(page, "/", ws);
    await expect(main.getByText(result).first()).toBeVisible();
    const week = (await read("plans.week"))!;
    const active = await read("plans.get", { id: week.plan_id });
    expect(active).toMatchObject({
      conversation_id: chat,
      option_id: selected.id,
      state: "active",
      sums: { month: { customers: 3 } },
      body: { first_task: { brief: edit } },
    });
    expect(active.facts).toContainEqual(fact);
    expect((await read("options.get", { id: selected.id })).state).toBe("chosen");
    expect((await read("workflows.list")).workflows).toMatchObject([{ title: workflow, state: "draft" }]);
    const scout = (await read("agents.list")).find((a) => a.name === w.agent)!;
    const first = week.work.find((t) => t.title === title)!;
    const task = await read("tasks.get", { id: first.task_id });
    expect(task.run_id).toBeTruthy();
    expect(task).toMatchObject({
      state: "done",
      agent_id: scout.id,
      brief: edit,
      result,
      attempts: 1,
      evidence: [{ kind: "run", ref: task.run_id, text: expect.stringContaining(result) }],
    });
    expect(await read("files.read", { path: "Offer.txt" })).toMatchObject({
      file: { version: 1, by: "agent:" + scout.id },
      text: offer,
    });
    await main.getByText(title, { exact: true }).last().click();
    await expect(page.getByRole("heading", { name: "Proof", exact: true })).toBeVisible();
    await expect(page.getByText(task.evidence[0]!.text, { exact: true })).toBeVisible();
    await page.getByRole("link", { name: "See the conversation", exact: true }).click();
    await expect(said(result)).toBeVisible();
    await expect(button("What we know about you")).toHaveCount(0);
    await button("Files and results").click();
    const saved = dialog.getByRole("listitem").filter({ hasText: "Offer.txt" });
    await expect(saved).toContainText("Saved version 1");
    await saved.getByRole("button", { name: "Preview" }).click();
    await expect(page.getByRole("dialog", { name: "Offer.txt" })).toContainText(offer);
    await page.screenshot({ path: info.outputPath("first-offer.png") });
  } finally {
    await pages.stop();
  }
});
