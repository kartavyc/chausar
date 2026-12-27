import { createHash, randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { readOutput } from "../../src/features/chat/outside";
import type { Output, Conversation, Job, Message, ReadOut, Run, RunCall, Task } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const prompt = "Research the venue, analyse capacity and draft a checked invitation for the pottery class.";
const research = "Find the confirmed venue";
const writing = "Create a headline";
const analysis = "Calculate open places";
const path = "Invitation.txt";
const missing = "Please supply bookings.txt";
const resume = "The confirmed bookings are available now.";
const headline = "Clay on a Sunday";
const draft = headline + " (draft)";
const tool = (name: string, input: Record<string, unknown>) => () => ({ tool: { name, input } });
const read = (path: string) => tool("files.read", { path });
const delegate = (agent: string, title: string) => tool("tasks.delegate", { agent, title });

test("parallel assignments survive a restart and only the blocked specialist resumes", async ({
  page,
  fresh: app,
}, info) => {
  test.setTimeout(60_000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Pottery studio");
  const other = await app.workspace("Other studio");
  const otherBookings = randomUUID();
  const venue = "Hall " + randomUUID().slice(0, 8);
  await app.call("files.write", { path: "bookings.txt", text: otherBookings }, other);
  await app.call("files.write", { path: "venue.txt", text: venue }, ws);
  for (const [name, role] of [
    ["Asha", "Researcher"],
    ["Ravi", "Analyst"],
    ["Nila", "Writer"],
    ["Tara", "Reviewer"],
  ]) {
    await app.call("agents.create", { name, role }, ws);
  }
  const { id } = (await app.call("conversations.create", { title: "Pottery workshop" }, ws)) as Conversation;
  const chat = () => app.call("conversations.get", { id }, ws) as Promise<Conversation>;
  const tasks = () => app.call("tasks.list", {}, ws) as Promise<Task[]>;
  const run = (id: string) => app.call("runs.get", { id }, ws) as Promise<Run>;
  const calls = (id: string) => app.call("runs.calls", { id }, ws) as Promise<RunCall[]>;
  const jobs = async () =>
    ((await app.call("jobs.list", {}, ws)) as Job[]).filter(
      (j) => j.workspace_id === ws && j.kind === "agents.run",
    );
  // Hold all three requests open until both the engine and the screen show the overlap.
  const siblings = Promise.withResolvers<void>();
  const blocked = Promise.withResolvers<void>();
  const started: string[] = [];
  const places = "7 places left";
  const invitation = [headline, venue, places].join("\n");
  const sha256 = createHash("sha256").update(invitation).digest("hex");
  const review = "Check the venue and remaining seats in the delivered revision of Invitation.txt.";
  app.ai.asked = [];
  app.ai.turns.push(
    {
      when: prompt,
      steps: [
        delegate("Asha", research),
        delegate("Ravi", analysis),
        delegate("Nila", writing),
        () => ({ text: "I have asked the team." }),
      ],
    },
    {
      when: research,
      steps: [
        read("venue.txt"),
        async ([out]) => {
          started.push("Asha");
          await siblings.promise;
          return { text: String(out).includes(venue) ? venue : "Unknown venue" };
        },
      ],
    },
    {
      when: writing,
      steps: [
        tool("files.write", { path, text: draft }),
        async () => {
          started.push("Nila");
          await siblings.promise;
          return { text: headline };
        },
      ],
    },
    {
      when: analysis,
      steps: [
        read("bookings.txt"),
        async () => {
          started.push("Ravi");
          await blocked.promise;
          return tool("runs.report", { blocked: missing })();
        },
        () => ({ text: missing }),
      ],
    },
    { when: "is stuck:", steps: [() => ({ text: "I need the bookings to finish." })] },
    {
      when: resume,
      steps: [
        read("bookings.txt"),
        ([out]) => ({ text: String(out).includes("20 seats, 13 booked") ? places : "Missing counts" }),
      ],
    },
    {
      when: places,
      steps: [
        () => {
          // The lead cannot use a value from the test setup that it never actually received.
          const request = JSON.stringify(app.ai.asked!.at(-1)!.input);
          if (![headline, venue, places].every((value) => request.includes(value)))
            return { text: "Missing results." };
          return tool("files.write", { path, text: invitation, expect_version: 1, attach_to_reply: true })();
        },
        tool("files.read", { path, version: 2 }),
        (out) => ({
          text: String(out[1]).includes(sha256) ? "Invitation ready for review." : "Check failed.",
        }),
      ],
    },
  );
  await page.addInitScript(
    ({ url, token }) => Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } }),
    { url: app.url, token: app.token },
  );
  await app.open(page, "/chat/" + id, ws);
  const box = page.getByRole("textbox", { name: "Message Chausar", exact: true }).first();
  const line = page
    .getByRole("status")
    .filter({ has: page.getByRole("button", { name: "See progress and steps" }) });
  try {
    await box.fill(prompt);
    await box.press("Enter");
    await expect.poll(() => started.toSorted()).toEqual(["Asha", "Nila", "Ravi"]);
    await expect(line).toContainText("Waiting for Asha (" + research + ")");
    await expect(line).toContainText("Ravi (" + analysis + ")");
    await expect(line).toContainText("Nila (" + writing + ")");
    const lead = (await chat()).active[0]!;
    expect(lead.waiting_for.toSorted()).toEqual([research, analysis, writing].sort());
    const initial = await tasks();
    expect(initial).toHaveLength(3);
    for (const t of initial) {
      expect(await run(t.run_id!)).toMatchObject({
        parent_run_id: lead.id,
        state: "working",
        task_id: t.id,
      });
    }
    await expect(app.call("runs.helpers", { scope: "run", id: lead.id }, other)).rejects.toThrow();
    await expect(app.call("runs.helpers", { scope: "chat", id }, other)).rejects.toThrow();
    await page.screenshot({ path: info.outputPath("together.png") });
    // Report a real failed read while the other specialists are still working.
    blocked.resolve();
    const analyst = initial.find((t) => t.title === analysis)!.run_id!;
    await expect.poll(async () => (await run(analyst)).state).toBe("blocked");
    await expect.poll(() => run(lead.id)).toMatchObject({ state: "waiting", turn: lead.turn + 1 });
    expect(await calls(analyst)).toMatchObject([
      { name: "files.read", input: { path: "bookings.txt" }, state: "failed" },
      { name: "runs.report", state: "done" },
    ]);
    const inputs = () => app.ai.asked!.map((b) => JSON.stringify(b.input));
    expect(inputs().some((input) => input.includes("not_found") && input.includes("bookings.txt"))).toBe(
      true,
    );
    expect(inputs().at(-1)).toContain(missing);
    siblings.resolve();
    await expect.poll(async () => (await chat()).active[0]?.waiting_for).toEqual([analysis]);
    await expect(line).not.toContainText(/Asha|Nila/);
    await expect(line).toContainText("Waiting for Ravi");
    const saved = await run(lead.id);
    expect(saved.waiting).toMatchObject([{ kind: "task", title: analysis }]);
    const before = await tasks();
    expect(before.map((t) => t.state).sort()).toEqual(["done", "done", "stuck"]);
    const completed = before.filter((t) => t.state === "done");
    const existing = await jobs();
    for (const t of initial)
      expect(existing).toContainEqual(expect.objectContaining({ payload: { id: t.run_id }, state: "done" }));
    const requestsBefore = app.ai.asked.length;
    await page.goto("about:blank");
    await app.kill();
    await app.restart();
    await page.goto(app.url + "/chat/" + id);
    await expect(line).toContainText("Waiting for Ravi (" + analysis + ")");
    await expect(line).not.toContainText(/Asha|Nila/);
    expect((await run(lead.id)).waiting).toEqual(saved.waiting);
    await page.getByRole("button", { name: /Working together/ }).click();
    const dialog = page.getByRole("dialog", { name: "Working together" });
    await dialog.getByRole("button", { name: /Ravi.*Calculate open places/ }).click();
    await expect(dialog).toContainText(missing);
    expect(app.ai.asked).toHaveLength(requestsBefore);
    await page.screenshot({ path: info.outputPath("blocked.png") });
    await dialog.getByRole("button", { name: "View progress" }).click();
    await app.call("files.write", { path: "bookings.txt", text: "20 seats, 13 booked" }, ws);
    await page.getByLabel("Anything it should know before it goes on").fill(resume);
    await page.getByRole("button", { name: "Carry on", exact: true }).click();
    await expect.poll(async () => (await run(lead.id)).state).toBe("done");
    const finished = await run(lead.id);
    expect(finished).toMatchObject({ result: "Invitation ready for review.", waiting: [] });
    await expect(line).toHaveCount(0);
    const after = await tasks();
    expect(after).toHaveLength(3);
    expect(after).toEqual(expect.arrayContaining(completed));
    expect(after.find((t) => t.run_id === analyst)).toMatchObject({
      state: "done",
      attempts: 1,
      result: places,
    });
    expect(started.toSorted()).toEqual(["Asha", "Nila", "Ravi"]);
    const resumed = inputs().slice(requestsBefore);
    expect(resumed[0]).toContain(resume);
    expect(resumed[1]).toContain("20 seats, 13 booked");
    for (const value of [headline, venue, places]) expect(resumed[2]).toContain(value);
    expect(resumed).toHaveLength(5);
    const newJobs = (await jobs()).filter((j) => !existing.some((old) => old.id === j.id));
    expect(newJobs.map((j) => (j.payload as { id: string }).id).sort()).toEqual([lead.id, analyst].sort());
    expect((await calls(lead.id)).map((c) => c.name)).toEqual([
      "tasks.delegate",
      "tasks.delegate",
      "tasks.delegate",
      "files.write",
      "files.read",
    ]);
    const messages = (await app.call("messages.list", { conversation_id: id }, ws)) as Message[];
    const files = messages.flatMap((m) => m.parts.filter((p) => p.type === "file"));
    expect(files).toMatchObject([{ version: 2, sha256, name: path }]);
    const reply = messages.find(
      (m) => m.run_id === lead.id && m.parts.some((p) => p.type === "text" && p.text === finished.result),
    );
    expect(reply?.parts).toContainEqual(files[0]);
    const file_id = files[0]!.file_id;
    await app.call("files.write", { path, text: "Later changes", expect_version: 2 }, ws);
    // What describes version 2, however the file has moved on since.
    const kept = {
      id: file_id,
      version: 2,
      sha256,
      size: Buffer.byteLength(invitation),
      by: "agent:" + lead.agent_id,
      path,
      name: path,
      mime: "text/plain",
    };
    // A separate, read-only specialist gets the revision and the raw sources, never the lead's answer.
    const revision = { id: file_id, version: 2 };
    app.ai.turns.push({
      when: review,
      steps: [
        tool("files.read", revision),
        read("venue.txt"),
        read("bookings.txt"),
        (outputs) => {
          const [copy, room, booking] = outputs.map((o) => (readOutput(o).pieces[0]?.value as ReadOut)?.text);
          const counts = /(\d+) seats, (\d+) booked/.exec(booking ?? "");
          const ok =
            room &&
            counts &&
            copy?.split("\n").slice(1).join("\n") ===
              room + "\n" + (Number(counts[1]) - Number(counts[2])) + " places left";
          return { text: ok ? "Venue and seat count match." : "Different from source." };
        },
      ],
    });
    const checked = (await app.call(
      "agents.ask",
      { agent_id: "Tara", prompt: review, tools: ["files.read"] },
      ws,
    )) as Output<"agents.ask">;
    expect(checked.text).toBe("Venue and seat count match.");
    // Check the immutable history and the bytes separately from what the read says about them.
    expect(await app.call("files.versions", { id: file_id }, ws)).toMatchObject([
      { version: 3 },
      { version: 2, sha256, by: "agent:" + lead.agent_id },
      { version: 1 },
    ]);
    expect(await calls(checked.run_id)).toMatchObject([
      { name: "files.read", input: revision, output: { file: kept, text: invitation } },
      { name: "files.read", input: { path: "venue.txt" } },
      { name: "files.read", input: { path: "bookings.txt" } },
    ]);
    expect(JSON.stringify(app.ai.asked)).not.toContain(otherBookings);
    await expect(app.call("files.read", revision, other)).rejects.toThrow();
    const original = (await app.call("files.read", { ...revision, encoding: "base64" }, ws)) as ReadOut;
    expect(original.file).toMatchObject(kept);
    expect(Buffer.from(original.base64!, "base64").toString()).toBe(invitation);
    await page.reload();
    await expect(page.getByText("Invitation ready for review.", { exact: true }).first()).toBeVisible();
    await page.getByRole("button", { name: /Invitation\.txt.*Version 2/ }).click();
    const preview = page.getByRole("dialog", { name: path });
    await expect(preview).toContainText(venue);
    await expect(preview).not.toContainText("Later changes");
    await page.screenshot({ path: info.outputPath("delivery.png") });
    const download = page.waitForEvent("download");
    await preview.getByRole("button", { name: "Download this version" }).click();
    const bytes = readFileSync(await (await download).path());
    expect(bytes.toString()).toBe(invitation);
    expect(createHash("sha256").update(bytes).digest("hex")).toBe(files[0]!.sha256);
  } finally {
    siblings.resolve();
    blocked.resolve();
  }
});

test("two requested replies survive restart and exclude a third agent who was only informed", async ({
  fresh: app,
  page,
}, info) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Guest list");
  const { id } = (await app.call("conversations.create", { title: "Door times" }, ws)) as Conversation;
  const text = "Check both entrances.";
  const ask = "Confirm the opening time";
  const note = (to: string, wait: boolean) => tool("agents.message", { to, wait, text: ask });
  for (const name of ["Mira", "Anil", "Geeta"]) await app.call("agents.create", { name }, ws);
  app.ai.turns.push(
    {
      when: text,
      steps: [
        note("Mira", true),
        note("Geeta", false),
        note("Anil", true),
        () => ({ text: "I asked the stewards." }),
      ],
    },
    {
      when: ask,
      steps: [
        tool("messages.ask", { question: "When do the doors open?", person_only: true }),
        () => ({ text: "I need a time." }),
      ],
    },
  );
  const { run_id } = (await app.call("messages.send", { conversation_id: id, text }, ws)) as {
    run_id: string;
  };
  const lead = () => app.call("runs.get", { id: run_id }, ws) as Promise<Run>;
  const children = () => app.call("runs.list", { parent_run_id: run_id }, ws) as Promise<Run[]>;
  await expect
    .poll(async () => (await children()).map((c) => c.state))
    .toEqual(["waiting", "waiting", "waiting"]);
  await expect.poll(async () => (await lead()).state).toBe("waiting");
  const saved = (await lead()).waiting;
  expect(saved).toHaveLength(2);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/chat/" + id, ws);
  const line = page
    .getByRole("status")
    .filter({ has: page.getByRole("button", { name: "प्रगति और चरण देखें" }) });
  await expect(line).toContainText("Mira और Anil का इंतज़ार है");
  await page.goto("about:blank");
  await app.kill();
  await app.restart();
  await page.goto(app.url + "/chat/" + id);
  await expect(line).toContainText("Mira और Anil का इंतज़ार है");
  await expect(line).not.toContainText(/Geeta|to reply/);
  expect((await lead()).waiting).toEqual(saved);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
  await page.screenshot({ path: info.outputPath("replies-hi.png") });
});
