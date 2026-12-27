import { randomInt } from "node:crypto";
import { writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import type {
  Agent,
  Approval,
  File,
  Memory,
  Message,
  Provider,
  ReadOut,
  RoutineLog,
  RoutineRow,
  Run,
  RunCall,
  Skill,
  SkillChat,
  Sources,
} from "../../src/contracts";
import { outside, research, schedule, startReader } from "./research-models";
import { expect, KEYS, test } from "./fixtures";
import { listenLocal } from "./loopback";

const path = "Reports/Print comparison.md";
const names = ["evidence-brief", "competitor-comparison", "decision-check"];

test("scheduled research keeps the cited report when the engine restarts and the researcher changes AI", async ({
  fresh,
  page,
}, info) => {
  test.setTimeout(90000);
  page.setDefaultTimeout(15000);
  await page.setViewportSize({ width: 1440, height: 940 });
  const ws = await fresh.workspace("Kite stationery");
  const call = <T>(name: string, input: object = {}) => fresh.call(name, input, ws) as Promise<T>;
  await call("providers.connect", { id: "openai", key: KEYS.good });
  const days = [randomInt(2, 6), randomInt(7, 11)];
  if (randomInt(2)) days.reverse();
  const pages = new Map([
    ["/fern", "Fern Press"],
    ["/lark", "Lark Press"],
  ]);
  const visits: string[] = [];
  const server = createServer((req, res) => {
    const shop = pages.get(req.url ?? "");
    if (!shop) return res.writeHead(404).end();
    visits.push(req.url!);
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end(
      `<!doctype html><title>${shop}</title><main><h1>${shop}</h1><p>100 invitations ship in ${days[req.url === "/fern" ? 0 : 1]} days.</p></main>`,
    );
  });
  const port = await listenLocal(server, 0);
  const urls = [...pages.keys()].map((route) => "http://127.0.0.1:" + port + route);
  const reader = await startReader();
  try {
    const sent: SkillChat[] = [];
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        const frame = JSON.parse(String(payload));
        if (frame.op === "messages.start_with_skills") sent.push(frame.input);
      }),
    );
    await fresh.open(page, "/agents", ws);
    await page.getByRole("button", { name: "New agent", exact: true }).click();
    await page.getByRole("dialog").getByText("Researcher", { exact: true }).click();
    await page.getByRole("button", { name: "Add Researcher" }).click();
    await page.waitForURL(/\/agents\/agt_/);
    const id = new URL(page.url()).pathname.split("/").pop()!;
    await page.goto(fresh.url + "/market?kind=skill");
    await page.getByRole("button", { name: /Show all .* sets/ }).click();
    await page.getByRole("button", { name: /Research and decisions/ }).click();
    const dialog = page.getByRole("dialog", { name: "Research and decisions" });
    await dialog.getByRole("button", { name: "Install selected (3)" }).click();
    await expect(dialog.getByText("3 of 3 installed")).toBeVisible();
    const list = await call<Skill[]>("skills.list");
    const skills = names.map((n) => list.find((s) => s.name === n)!);
    const agent = await call<Agent>("agents.update", {
      id,
      provider_id: "openai",
      model: "small-test-1",
      skills: skills.map((s) => s.id),
      tools: [
        "skills.read",
        "routines.save",
        "agents.ask",
        "runs.get",
        "browser.open",
        "browser.read",
        "files.write",
        "files.read",
        "memory.save",
        "memory.search",
      ],
    });

    // Losing one dependency must block this set before it can send or schedule anything.
    const set = dialog.getByRole("region", { name: "Use together" });
    await dialog.getByRole("button", { name: "Done" }).click();
    const decision = skills[2]!;
    await call("skills.switch", { id: decision.id, on: false });
    await page.getByRole("button", { name: /Research and decisions/ }).click();
    await expect(set).toContainText("Decision check");
    await expect(set).toContainText(/unavailable|finish setup/);
    await expect(set.getByRole("button", { name: "Use set in chat" })).toHaveCount(0);
    expect(await call("routines.list")).toEqual([]);
    await page.screenshot({ path: info.outputPath("missing-skill.png") });
    await call("skills.switch", { id: decision.id, on: true });
    await set.getByRole("button", { name: "Check again" }).click();
    await dialog.getByRole("combobox", { name: "Ask an agent with access" }).click();
    await page.getByRole("option", { name: "Researcher", exact: true }).click();
    await dialog.getByRole("button", { name: "Use set in chat" }).click();
    const edit = page.getByRole("dialog", { name: /New chat with/ });
    await expect(edit).toContainText("Researcher");
    // The first turn of an installed set is deliberately read-only. Ask for
    // the scheduled action separately, once the reviewed skills are loaded.
    const review = "Check these skills for a printer comparison.";
    fresh.ai.asked = [];
    fresh.ai.turns.push({
      when: review,
      steps: [
        ...skills.map(({ name }) => () => ({ tool: { name: "skills.read", input: { name } } })),
        () => ({ text: "The printer comparison skills are ready." }),
      ],
    });
    await edit.locator("textarea").fill(review);
    await edit.getByRole("button", { name: "Send", exact: true }).click();
    await expect(
      page.getByText("The printer comparison skills are ready.", { exact: true }).first(),
    ).toBeVisible();
    expect(fresh.ai.asked).toHaveLength(skills.length + 1);
    for (const turn of fresh.ai.asked) expect(turn.tools?.map((tool) => tool.name)).toEqual(["skills__read"]);
    expect(await call("routines.list")).toEqual([]);
    const at = new Date(Date.now() + 8000).toISOString();
    const prompt = `Compare dispatch times for 100 invitations using ${names.join(", ")}. Read ${urls.join(" and ")}. Save a cited comparison in ${path} and remember which version you saved.`;
    const request = `Schedule this once at ${at} for yourself. ${prompt}`;
    const task = { title: "Compare printers", schedule: { at }, do: { agent_id: agent.id, prompt } };
    fresh.ai.turns.push(schedule(skills, task));
    const followUp = page.getByRole("textbox", { name: "Message Researcher" });
    await followUp.fill(request);
    await followUp.press("Enter");
    const pending = () => call<Approval[]>("approvals.list", { state: "pending" });
    await expect.poll(pending).toMatchObject([{ tool: "routines.save", input: task }]);
    expect(sent).toMatchObject([
      {
        agent_id: id,
        text: review,
        skills: skills.map((s) => s.id),
        expect_skills: skills.map((s) => s.current!.id),
      },
    ]);
    const initial = JSON.stringify(fresh.ai.asked[0]?.input);
    expect(initial).toContain(review);
    for (const name of names) expect(initial).toContain("wants you to use the skill " + name);
    fresh.ai.turns = [research(skills, urls, path)];
    await page.getByRole("button", { name: "Allow this", exact: true }).first().click();
    const routines = () => call<RoutineRow[]>("routines.list");
    await expect.poll(routines).toMatchObject([task]);
    const routine = (await routines())[0]!;
    expect(routine.next_at).toBe(Date.parse(at));
    expect(visits).toEqual([]);
    const history = () => call<RoutineLog[]>("routines.history", { id: routine.id });
    await page.goto(fresh.url + "/routines?open=" + routine.id);
    const panel = page.getByRole("list", { name: "History", exact: true });
    await expect
      .poll(history, { timeout: 35000 })
      .toMatchObject([{ source: "schedule", due_at: Date.parse(at), outcome: "done" }]);
    const log = (await history())[0]!;
    expect(log).toMatchObject({
      provenance: { by: "system:routines", schedule: { at } },
      thread_id: expect.stringMatching(/^cnv_/),
      run_id: expect.stringMatching(/^wfr_/),
    });
    expect(visits).toEqual([...pages.keys()]);
    await call("browser.stop");

    const original = await call<ReadOut>("files.read", { path });
    const [faster, slower] =
      days[0]! < days[1]! ? ["Fern Press", "Lark Press"] : ["Lark Press", "Fern Press"];
    expect(original.text).toContain(faster + " lists the shorter dispatch time.");
    const revised = "Revised prices. Both printers ship tomorrow.";
    expect(original.file).toMatchObject({ version: 1, by: "agent:" + id, path, workspace_id: ws });
    await call("files.write", { path, text: revised, expect_version: original.file.version });
    // Same basename and matching memory, plus an edit at the original path. Neither is evidence.
    const decoy = await call<File>("files.write", {
      path: "Archive/Print comparison.md",
      text: "Obsolete brochure comparison.",
    });
    await call("memory.save", {
      kind: "outcome",
      text: `The invitation comparison is in ${decoy.path} version 1.`,
      about: { type: "file", id: decoy.id },
    });
    await page.goto("about:blank");
    await fresh.kill();
    await fresh.restart();
    await page.goto(fresh.url + "/routines?open=" + routine.id);

    const messages = () => call<Message[]>("messages.list", { conversation_id: log.thread_id });
    const runs = await call<Run[]>("runs.list", { conversation_id: log.thread_id });
    expect(runs).toMatchObject([
      {
        kind: "ask",
        agent_id: id,
        state: "done",
        actor: { kind: "workflow", run_id: log.run_id, workflow_id: routine.id },
      },
    ]);
    expect(runs[0]!.result!.replace(/\s+/g, " ")).toBe(log.note);
    const calls = await call<RunCall[]>("runs.calls", { id: runs[0]!.id });
    expect(calls).toMatchObject([
      ...skills.map((s) => ({
        name: "skills.read",
        input: { name: s.name },
        state: "done",
        output: { text: s.current!.body },
      })),
      ...urls.flatMap((url, i) => [
        { name: "browser.open", state: "done", input: { url } },
        {
          name: "browser.read",
          state: "done",
          output: { untrusted: true, source: url, text: expect.stringContaining(`ship in ${days[i]} days`) },
        },
      ]),
      { name: "files.write", state: "done", output: { id: original.file.id, version: 1 } },
      { name: "memory.save", state: "done" },
    ]);
    const scheduledInputs = fresh.ai.asked.filter((r) =>
      JSON.stringify(r.input).includes("This runs by itself on a schedule"),
    );
    expect(scheduledInputs).toHaveLength(calls.length + 1);
    expect(scheduledInputs.every((r) => r.model === "small-test-1")).toBe(true);
    expect(JSON.stringify(scheduledInputs[0]?.input)).toContain(prompt);
    const delivered = JSON.stringify(scheduledInputs.at(-1)?.input);
    for (const n of days) expect(delivered).toContain(`ship in ${n} days`);
    const report = await call<ReadOut>("files.read", { path });
    expect(report.file.version).toBe(2);
    const memory = await call<Memory[]>("memory.list", { agent_id: id });
    expect(memory).toMatchObject([
      {
        source: "agent",
        kind: "outcome",
        about: { type: "file", id: original.file.id },
        origin: { conversation_id: log.thread_id, run_id: runs[0]!.id },
        text: expect.stringContaining("version 1"),
      },
    ]);
    expect(await call("files.read", { id: original.file.id, version: 1 })).toMatchObject({
      text: original.text,
    });
    await expect(panel).toContainText("Done");
    await page.screenshot({ path: info.outputPath("scheduled.png") });
    await panel.getByRole("link", { name: "See the conversation" }).click();
    await expect(page).toHaveURL(fresh.url + "/chat/" + log.thread_id);
    const [result] = await messages();
    expect(result).toMatchObject({
      run_id: runs[0]!.id,
      provenance: { provider: "openai", model: "small-test-1" },
    });
    const reply = page.getByRole("article", { name: "Researcher said" }).first();
    await reply.getByRole("button", { name: "2 sources", exact: true }).click();
    const sources = await call<Sources>("runs.sources", { id: runs[0]!.id });
    expect(await call("messages.sources", { id: result!.id })).toEqual(sources);
    expect(sources.links).toMatchObject(urls.map((url, i) => ({ url, checked: true, source: i + 1 })));
    expect(sources.marks).toEqual([
      { mark: "1", source: 1 },
      { mark: "2", source: 2 },
    ]);
    for (const [i, title] of [...pages.values()].entries()) {
      // The saved source has the exact URL. Loopback destinations are never clickable in chat.
      const citation = reply.getByRole("listitem").filter({ hasText: title });
      await expect(citation).toContainText("Link blocked");
      await expect(citation.getByRole("link")).toHaveCount(0);
      expect(original.text).toContain(
        `${title}\n\n100 invitations ship in ${days[i]} days. [${i + 1}](${urls[i]})`,
      );
    }
    await page.getByRole("button", { name: "Files and results" }).click();
    const picker = page.getByRole("dialog", { name: "Files and results" });
    await picker.getByRole("button", { name: "Preview" }).click();
    const preview = page.getByRole("dialog", { name: "Print comparison.md" });
    await expect(preview).toContainText("Saved version 1");
    await preview.getByRole("button", { name: "Show source" }).click();
    for (const url of urls) await expect(preview).toContainText(url);
    await expect(preview).not.toContainText(revised);
    await page.screenshot({ path: info.outputPath("report.png") });

    const provider = await call<Provider>("providers.add", {
      name: "Reader desk",
      manual_model: "reader-2",
      key: KEYS.good,
      base_url: reader.base_url,
    });
    await call("providers.allow_work", { id: provider.id, allowed: true });
    await page.goto(fresh.url + "/agents/" + id);
    await page.getByRole("combobox", { name: "AI", exact: true }).click();
    await page.getByRole("option", { name: "Reader desk", exact: true }).click();
    await expect.poll(() => call<Agent>("agents.get", { id })).toMatchObject({ provider_id: provider.id });
    await page.getByRole("combobox", { name: "Model", exact: true }).click();
    await page.getByRole("option", { name: "reader-2", exact: true }).click();
    await expect
      .poll(() => call<Agent>("agents.get", { id }))
      .toMatchObject({ provider_id: provider.id, model: "reader-2" });
    reader.requests.length = 0;
    await page.goto(fresh.url + "/chat/" + log.thread_id);
    const box = page.getByRole("textbox", { name: "Message Researcher" });
    const question =
      "In the original invitation comparison, which printer promised faster dispatch and what were both times?";
    const previousRequests = fresh.ai.asked.length;
    await box.fill(question);
    await box.press("Enter");
    await expect.poll(() => reader.requests.length).toBe(3);
    expect(reader.requests.map((r) => r.model)).toEqual(["reader-2", "reader-2", "reader-2"]);
    const context = reader.requests[0]!.messages;
    const historyText = context.find((m) => m.role === "assistant")!.content;
    expect(historyText).toContain("Routine run " + log.run_id);
    expect(historyText).toContain(runs[0]!.result!);
    expect(context.at(-1)!.content).toContain(question);
    expect(context.at(-1)!.content).toContain(memory[0]!.text);
    expect(JSON.stringify(context)).not.toContain("invitations ship in");
    const recalled = outside<Memory[]>(reader.requests[1]!.messages.at(-1)?.content, "memory.search");
    expect(recalled?.map((note) => note.about?.id)).toEqual(
      expect.arrayContaining([decoy.id, original.file.id]),
    );
    const read = outside<ReadOut>(reader.requests[2]!.messages.at(-1)?.content, "files.read");
    expect(read?.text).toEqual(original.text);
    expect(JSON.stringify(reader.requests)).not.toMatch(/Obsolete brochure|Revised prices/);
    const answer = page.getByRole("article", { name: "Researcher said" }).last();
    await expect(answer).toContainText(
      `${faster} ships in ${Math.min(...days)} days, ahead of ${slower} at ${Math.max(...days)} days`,
    );
    await answer.getByRole("button", { name: "1 source" }).click();
    const [follow] = await messages();
    expect(follow).toMatchObject({
      state: "complete",
      provenance: { provider: provider.id, model: "reader-2" },
    });
    expect(await call("runs.calls", { id: follow!.run_id })).toMatchObject([
      { name: "memory.search", state: "done" },
      { name: "files.read", state: "done", input: { id: original.file.id, version: 1 } },
    ]);
    expect(await call("messages.sources", { id: follow!.id })).toMatchObject({
      sources: [{ kind: "file", id: original.file.id, path }],
      marks: [{ mark: "1", source: 1 }],
    });
    expect(await history()).toEqual([log]);
    expect(fresh.ai.asked).toHaveLength(previousRequests);
    // Keep only the fictional inputs, never HTTP headers or credentials.
    const evidence = info.outputPath("provider-inputs.json");
    await writeFile(
      evidence,
      JSON.stringify(
        {
          scheduling: fresh.ai.asked[0]?.input,
          research: { model: scheduledInputs.at(-1)?.model, input: scheduledInputs.at(-1)?.input },
          followUp: reader.requests.map(({ model, messages }) => ({ model, messages })),
        },
        null,
        2,
      ),
    );
    await info.attach("provider-inputs", { contentType: "application/json", path: evidence });
    await page.screenshot({ path: info.outputPath("answer.png") });
    await answer.getByRole("button", { name: /Print comparison.md/ }).click();
    await expect(preview).toContainText("Saved version 1");
    for (const n of days) await expect(preview).toContainText(`ship in ${n} days`);
    await expect(preview).not.toContainText(revised);
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Recent AI replies" }).click();
    const replies = page.getByRole("list", { name: "Recent AI replies" });
    await expect(replies).toContainText("small-test-1");
    await expect(replies).toContainText("Reader desk · reader-2");
    await page.screenshot({ path: info.outputPath("provenance.png") });
  } finally {
    reader.stop();
    server.close();
    server.closeAllConnections();
    await call("browser.stop");
  }
});
