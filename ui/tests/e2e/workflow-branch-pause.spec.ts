import type { Ops, WorkflowDefinition } from "../../src/contracts";
import { expect, test } from "./fixtures";

const definition: WorkflowDefinition = {
  nodes: [
    { id: "start", kind: "trigger", config: { on: "manual" }, position: { x: 0, y: 0 } },
    {
      id: "gate",
      kind: "transform",
      title: "Prepare sample",
      config: { value: "prepared" },
      position: { x: 300, y: 0 },
    },
    {
      id: "child",
      kind: "transform",
      title: "Review sample",
      config: { value: "reviewed" },
      position: { x: 600, y: 0 },
    },
    {
      id: "sibling",
      kind: "transform",
      title: "Check sample",
      config: { value: "checked" },
      position: { x: 300, y: 160 },
    },
    {
      id: "join",
      kind: "end",
      title: "Finish sample",
      config: { result: "{{ nodes.sibling.output }}" },
      position: { x: 900, y: 0 },
    },
  ],
  edges: [
    { from: "start", to: "gate" },
    { from: "gate", to: "child" },
    { from: "start", to: "sibling" },
    { from: "child", to: "join" },
    { from: "sibling", to: "join" },
  ],
};

for (const hi of [false, true]) {
  test(`pause and resume a published branch from the step editor (${hi ? "Hindi" : "English"})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace(hi ? "Hindi branch fixture" : "Branch fixture");
    const call = <Op extends keyof Ops>(op: Op, input: Ops[Op]["input"]) =>
      app.call(op, input, ws) as Promise<Ops[Op]["output"]>;
    const { id, version, hash } = await call("workflows.save", { title: "Review a sample", definition });
    await call("workflows.publish", { id, version, hash });
    const permissions = await call("permissions.list", {});
    const get = () => call("workflows.get", { id });
    const gate = async () => (await get()).definition.nodes?.find((n) => n.id === "gate");
    const runs = () => call("workflows.runs", { workflow_id: id, trials: true });
    const run = (id: string) => call("workflows.run_get", { id });
    await page.setViewportSize({ width: 1440, height: 900 });
    if (hi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    const editorPath = `/workflows/${id}`;
    const openEditor = async (status = "prepared") => {
      await app.open(page, editorPath, ws);
      const list = page.getByRole("button", { name: hi ? "सूची में दिखाएँ" : "Show as a list", exact: true });
      await list.click();
      await page.getByRole("button", { name: `Prepare sample ${status}`, exact: true }).click();
    };
    const pause = page.getByRole("switch", { name: hi ? "इस शाखा को रोकें" : "Pause this branch" });
    const publish = page.getByRole("button", { name: hi ? "चालू करें" : "Make it live", exact: true });
    const runName = hi ? "चलाएँ" : "Run it";
    const start = async () => {
      await page.getByRole("main").getByRole("button", { name: runName, exact: true }).click();
      await page
        .getByRole("dialog", { name: hi ? "अभी चलाएँ" : "Run it now" })
        .getByRole("button", { name: runName, exact: true })
        .click();
    };
    await openEditor();
    await expect(pause).not.toBeChecked();
    await pause.click();
    const pausedName = hi ? "शाखा रुकी हुई है" : "Branch paused";
    await expect(page.getByRole("button", { name: `Prepare sample ${pausedName}` })).toBeVisible();
    await expect.poll(async () => (await gate())?.paused).toBe(true);
    expect((await get()).live_version).toBe(version);
    expect((await runs()).runs).toHaveLength(0);

    await openEditor(pausedName);
    await expect(pause).toBeChecked();
    await publish.click();
    await expect.poll(async () => (await get()).live_version).toBe(version + 1);
    await start();
    await expect.poll(async () => (await runs()).runs.map((r) => r.state)).toEqual(["done"]);
    const paused = await run((await runs()).runs[0]!.id);
    expect(paused).toMatchObject({ version: version + 1, output: "checked" });
    expect(paused.steps).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ node_id: "gate", state: "skipped", attempt: 0, ports: [] }),
        expect.objectContaining({ node_id: "child", state: "skipped", attempt: 0 }),
        expect.objectContaining({ node_id: "sibling", state: "done" }),
        expect.objectContaining({ node_id: "join", state: "done" }),
      ]),
    );
    await app.open(page, `/workflows/runs/${paused.id}`, ws);
    await page.getByRole("button", { name: /^Prepare sample/ }).click();
    await expect(
      page.getByText(
        hi ? "यह शाखा रुकी हुई है, इसलिए यह कदम छोड़ दिया गया" : "Skipped because this branch is paused",
        { exact: true },
      ),
    ).toBeVisible();

    await openEditor(pausedName);
    await pause.click();
    await expect.poll(async () => (await gate())?.paused).toBeUndefined();
    await expect.poll(async () => (await get()).hash).toBe(hash);
    await publish.click();
    await expect.poll(async () => (await get()).live_version).toBe(version + 2);
    await start();
    await expect.poll(async () => (await runs()).runs.map((r) => r.state)).toEqual(["done", "done"]);
    const latest = (await runs()).runs.find((r) => r.id !== paused.id)!;
    expect((await run(latest.id)).steps).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ node_id: "gate", state: "done", output: "prepared" }),
        expect.objectContaining({ node_id: "child", state: "done", output: "reviewed" }),
      ]),
    );
    expect((await run(paused.id)).steps).toEqual(paused.steps);
    expect(await call("permissions.list", {})).toEqual(permissions);
  });
}
