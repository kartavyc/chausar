import { spawn } from "node:child_process";
import type { Agent, Approval, Routine, WorkflowRun } from "../../src/contracts";
import { engineBinary } from "./engine";
import { expect, test, type Stage } from "./fixtures";

/** Exercise the shipped binary. The engine uses a disposable home and the AI is a stand-in. */
function commands(app: Stage, workspace: string) {
  async function run(args: string[], input = "", expected = 0) {
    const p = spawn(engineBinary(), [...args, "--workspace", workspace], {
      env: {
        ...process.env,
        CHAUSAR_HOME: app.home,
        // The shortcuts must only discover this home's engine.
        CHAUSAR_URL: args[0] === "call" ? app.url : "http://127.0.0.1:1",
      },
    });
    let out = "";
    let err = "";
    p.stdout.on("data", (chunk) => (out += chunk));
    p.stderr.on("data", (chunk) => (err += chunk));
    // A result lookup reads no stdin and can exit before a zero-byte write.
    // End the pipe without a write and report actual input failures alongside stderr.
    let writeError: Error | undefined;
    p.stdin.on("error", (e) => {
      writeError = e;
    });
    const closed = new Promise((resolve, reject) => p.on("close", resolve).on("error", reject));
    if (input) p.stdin.end(input);
    else p.stdin.end();
    const code = await closed;
    expect(out + err).not.toContain(app.token);
    expect(code, out + err).toBe(expected);
    expect(writeError, out + err).toBeUndefined();
    return { out, err };
  }
  async function op<T>(name: string, input: unknown) {
    return JSON.parse((await run(["call", name, "-"], JSON.stringify(input))).out) as T;
  }
  return { run, op };
}

test("an owner script creates and edits an agent, waits for an answer once and checks a routine", async ({
  app,
}) => {
  const ws = await app.workspace("Script desk");
  const { run, op } = commands(app, ws);
  const agent = await op<Agent>("agents.create", { name: "Bela", provider_id: "openai" });
  await op("agents.update", { id: agent.id, role: "Read inventory" });
  expect(await op<Agent>("agents.get", { id: agent.id })).toMatchObject({ role: "Read inventory" });
  await op("settings.set", { key: "test.script.language", value: "hi" });
  expect(await op("settings.get", { key: "test.script.language" })).toBe("hi");
  const question = "Read stock on shelf one बैठिए";
  app.ai.turns.push({
    when: question,
    steps: [() => ({ text: "Three packets. Bearer inventedsecret1234" })],
  });
  const ask = ["ask", "bEla", "--id", "shelf-one", "--wait", "--timeout", "8"];
  const answer = JSON.parse((await run(ask, question)).out);
  expect(answer).toMatchObject({
    agent_id: agent.id,
    state: "done",
    text: "Three packets. Bearer [redacted]",
  });
  expect(JSON.parse((await run(["ask", agent.id, "-", "--id", "shelf-one"], question)).out)).toEqual({
    run_id: answer.run_id,
  });
  expect((await run(ask, "A different question", 1)).err).toContain("already belongs");
  expect(JSON.parse((await run(["result", answer.run_id])).out)).toEqual(answer);
  const other = await app.workspace("Second script desk");
  const missing = await commands(app, other).run(["result", answer.run_id], "", 1);
  expect(missing.out + missing.err).not.toContain("Three packets");
  const routine = await op<Routine>("routines.save", {
    title: "Read stock",
    schedule: { cron: "5 16 * * *" },
    do: { agent_id: agent.id, prompt: "Read inventory" },
  });
  const started = await op<WorkflowRun>("routines.run_now", { id: routine.id });
  await expect
    .poll(() => op("routines.history", { id: routine.id }))
    .toContainEqual(expect.objectContaining({ run_id: started.id, source: "manual", outcome: "done" }));
});

test("timing out does not stop work or cause a second answer", async ({ app }) => {
  const ws = await app.workspace("Slow scripts");
  const { run, op } = commands(app, ws);
  const agent = await op<Agent>("agents.create", { name: "Asha", provider_id: "openai" });
  const args = ["ask", "Asha", "--id", "inventory"];
  const question = "Count the blue boxes";
  const tally = "12 blue boxes. ".repeat(24) + "Count complete.";
  app.ai.turns.push({ when: question, steps: [() => ({ text: tally, slow: true })] });
  const early = JSON.parse((await run([...args, "--wait", "--timeout", "1"], question, 3)).out);
  expect(early).toMatchObject({ timed_out: true });
  expect(JSON.parse((await run(args, question)).out)).toEqual({ run_id: early.run_id });
  const result = JSON.parse((await run(["result", early.run_id, "--wait", "--timeout", "20"])).out);
  expect(result).toMatchObject({ state: "done", agent_id: agent.id });
  expect(result.text).toEqual(tally);
  expect(await op("runs.list", { agent_id: agent.id })).toEqual([
    expect.objectContaining({ id: early.run_id, tools: [] }),
  ]);
});

test("a script can inspect a scheduled wait and time out without asking for help", async ({ app }) => {
  const ws = await app.workspace("Script timer");
  const { run, op } = commands(app, ws);
  const agent = await op<Agent>("agents.create", { name: "Nita", provider_id: "openai" });
  const prompt = "Wait to check the shelves";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name: "runs.wait", input: { what: "Check the shelves", minutes: 5 } } }),
      () => ({ text: "I will check later." }),
    ],
  });
  const { run_id } = JSON.parse((await run(["ask", agent.id, "--tool", "runs.wait"], prompt)).out);
  const check = ["result", run_id];
  await expect
    .poll(async () => JSON.parse((await run(check)).out))
    .toMatchObject({
      run_id,
      state: "waiting",
      waiting: [{ kind: "time", title: "Check the shelves" }],
    });
  expect(JSON.parse((await run([...check, "--wait", "--timeout", "1"], "", 3)).out)).toEqual({
    run_id,
    timed_out: true,
  });
  expect(JSON.parse((await run(check)).out)).toMatchObject({ run_id, state: "waiting" });
});

test("an invalid tool, agent or input cannot create work", async ({ app }) => {
  const ws = await app.workspace("Guard scripts");
  const { run, op } = commands(app, ws);
  const agent = await op<Agent>("agents.create", { name: "Sahil", provider_id: "openai" });
  expect((await run(["ask", "Missing"], "Hello", 1)).err).toContain("No matching agent");
  expect((await run(["ask", agent.id, "--tool", "*"], "Hello", 1)).err).toContain("Name each tool");
  expect((await run(["ask", agent.id], "  ", 1)).err).toContain("stdin");
  expect(await op("runs.list", { agent_id: agent.id })).toEqual([]);
});

test("an owner script answers a question and declines a separate simulated approval", async ({ app }) => {
  const ws = await app.workspace("Box script", { gemini: true });
  const { run, op } = commands(app, ws);
  const agent = await op<Agent>("agents.create", { name: "Tara", provider_id: "openai" });
  const ask = ["ask", agent.id, "--wait", "--timeout", "8", "--tool"];
  const question = JSON.parse((await run([...ask, "messages.ask"], "Ask me which colour", 4)).out);
  expect(question.waiting).toContainEqual(
    expect.objectContaining({ kind: "owner", title: expect.stringContaining("colour") }),
  );
  const check = ["result", question.run_id];
  expect(JSON.parse((await run(check, "", 4)).out)).toEqual(question);
  await op("messages.answer", { id: question.waiting[0].id, answer: "Gold" });
  // Check immediately. The owner has answered, but the next turn might not have started yet.
  expect(JSON.parse((await run([...check, "--wait", "--timeout", "8"])).out).state).toBe("done");
  const review = JSON.parse((await run([...ask, "content.generate"], "Make an advert", 4)).out);
  const [first] = await op<Approval[]>("approvals.list", { state: "pending" });
  if (!first) throw new Error("Missing the approval");
  expect(review.waiting).toContainEqual(expect.objectContaining({ kind: "approval", id: first.id }));
  await op("approvals.answer", { id: first.id, approve: false });
  expect(await op("approvals.get", { id: first.id })).toMatchObject({ state: "declined" });
});
