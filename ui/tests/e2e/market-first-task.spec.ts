import type { Ask, MarketDetail, MarketInstalled, Run, Skill } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const hi of [false, true]) {
  test(`a reviewed template starts one scoped task ${hi ? "in narrow Hindi" : "on desktop"}`, async ({
    app,
    page,
  }, info) => {
    const ws = await app.workspace("Local weekly report");
    const other = await app.workspace("Separate weekly report");
    const path = "/market?panel=package:agent%2Fweekly-reporter%40chausar";
    const requests: Ask[] = [];
    const sends: string[] = [];
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        const frame = JSON.parse(String(payload));
        if (frame.op === "agents.ask") requests.push(frame.input);
        if (frame.op === "messages.send" || frame.op === "messages.start_with_skills") sends.push(frame.op);
      }),
    );
    await page.setViewportSize(hi ? { width: 390, height: 844 } : { width: 1280, height: 860 });
    await app.open(page, path, ws);
    if (hi) {
      await page.evaluate(() => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
      });
      await page.reload();
    }
    const install = hi ? "इंस्टॉल करें" : "Install";
    await page.getByRole("button", { name: install, exact: true }).click();
    await page.getByRole("dialog").getByRole("button", { name: install, exact: true }).click();
    const start = hi ? "पहला काम शुरू करें" : "Start first task";
    const done = page.getByRole("dialog").filter({ has: page.getByRole("button", { name: start }) });
    await done.getByRole("button", { name: start }).click();
    const dialog = page.getByRole("dialog", { name: hi ? /के साथ पहला काम/ : /First task with/ });
    const tools = dialog.getByRole("group", { name: hi ? "इस काम के टूल" : "Tools for this task" });
    const d = (await app.call("market.get", { kind: "agent", id: "weekly-reporter" }, ws)) as MarketDetail;
    const installed = (await app.call(
      "market.installation",
      {
        installation: d.installed!.installation,
      },
      ws,
    )) as MarketInstalled;
    const agent = installed.items.find((item) => item.kind === "agent")!.id;
    const skill = ((await app.call("skills.list", {}, ws)) as Skill[]).find(
      (s) => s.name === "weekly-summary",
    )!;
    await expect(dialog.getByText(hi ? "ज़रूरी कौशल" : "Required skills")).toBeVisible();
    await expect(tools.getByRole("checkbox")).toHaveCount(5);
    const names = d.powers.flatMap(({ tools }) => tools ?? []);
    for (const full of names.filter((tool) => !tool.endsWith("(money.summary)"))) {
      const title = full.replace(/ \([^()]+\)$/, "");
      // Localized labels can differ from the operation title.
      if (hi) continue;
      await tools.getByRole("checkbox", { name: title, exact: true }).uncheck();
    }
    if (hi) {
      // Both languages show the same reviewed tool order. Leave one tool allowed.
      const boxes = await tools.getByRole("checkbox").all();
      for (const box of boxes.slice(1)) await box.uncheck();
    }
    await expect(tools.getByRole("checkbox", { checked: true })).toHaveCount(1);
    const task = hi ? "इस हफ़्ते के स्थानीय रिकॉर्ड का सार दें।" : "Summarise the local weekly records.";
    const editor = dialog.locator("textarea");
    const run = dialog.getByRole("button", { name: hi ? "काम चलाएँ" : "Run task" });
    await expect(editor).not.toHaveValue("");
    await editor.fill(task);
    expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThan(2);
    await page.screenshot({
      path: info.outputPath(hi ? "template-first-task-hi.png" : "template-first-task.png"),
    });
    await page.keyboard.press("Escape");
    await page.goto(app.url + path);
    const resume = page.getByRole("button", { name: hi ? "काम का मसौदा खोलें" : "Resume task draft" });
    if (!hi) {
      const changeWorkspace = async (name: string) => {
        await page.getByRole("button", { name: /^Workspace: / }).click();
        await page.getByRole("menuitemcheckbox", { name, exact: true }).click();
        await expect(page.getByRole("button", { name: "Workspace: " + name })).toBeVisible();
      };
      await changeWorkspace("Separate weekly report");
      await page.getByRole("link", { name: "Marketplace", exact: true }).click();
      await page.getByRole("button", { name: "Weekly reporter", exact: true }).click();
      await expect(resume).toHaveCount(0);
      await expect(page.getByRole("button", { name: start })).toHaveCount(0);
      await changeWorkspace("Local weekly report");
      await page.goto(app.url + path);
    }
    await resume.click();
    await expect(editor).toHaveValue(task);
    await expect(tools.getByRole("checkbox", { checked: true })).toHaveCount(1);
    expect(requests).toEqual([]);
    expect(await app.call("runs.list", {}, ws)).toEqual([]);

    const savedSkill = skill.current!;
    await app.call("skills.switch", { id: skill.id, on: false }, ws);
    await run.click();
    await expect(dialog.getByRole("alert")).toContainText(hi ? "सेटअप बदल गया" : "setup changed");
    await expect(editor).toHaveValue(task);
    expect(requests).toEqual([]);
    expect(await app.call("runs.list", {}, other)).toEqual([]);
    await app.call("skills.switch", { id: skill.id, on: true }, ws);
    await expect
      .poll(() => app.call("skills.get", { id: skill.id }, ws))
      .toMatchObject({
        current: { id: savedSkill.id },
      });
    await page.keyboard.press("Escape");
    await resume.click();
    await expect(editor).toHaveValue(task);
    const reply = hi ? "स्थानीय साप्ताहिक सार तैयार है।" : "The local weekly summary is ready.";
    app.ai.turns.push({
      when: task,
      steps: [
        () => ({ tool: { name: "skills.read", input: { name: "weekly-summary" } } }),
        ...(!hi ? [() => ({ tool: { name: "money.summary", input: {} } })] : []),
        () => ({ text: reply }),
      ],
    });
    await run.click();
    await expect(page.getByText(reply, { exact: true })).toBeVisible();
    expect(requests).toHaveLength(1);
    expect(requests[0]).toMatchObject({ agent_id: agent, prompt: task, background: true });
    expect(requests[0]!.tools).toHaveLength(2);
    expect(requests[0]!.tools).toContain("skills.read");
    if (!hi) expect(requests[0]!.tools).toContain("money.summary");
    const runs = (await app.call("runs.list", {}, ws)) as Run[];
    expect(runs).toMatchObject([{ agent_id: agent, tools: [...requests[0]!.tools!].sort(), state: "done" }]);
    const calls = await app.call("runs.calls", { id: runs[0]!.id }, ws);
    expect(calls).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ name: "skills.read", state: "done" }),
        ...(!hi ? [expect.objectContaining({ name: "money.summary", state: "done" })] : []),
      ]),
    );
    expect(sends).toEqual([]);
  });
}
