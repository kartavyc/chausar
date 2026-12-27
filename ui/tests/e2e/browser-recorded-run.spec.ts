import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Tab, WorkflowRunView, WorkflowView } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("recorded navigation becomes a manual workflow and opens the second page on run", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const visits: string[] = [];
  const site = createServer((req, res) => {
    visits.push(req.url!);
    res.setHeader("content-type", "text/html");
    res.end("<!doctype html><title>Class calendar</title><body style='height:5000px'>Class dates</body>");
  });
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
  const url = "http://127.0.0.1:" + (site.address() as AddressInfo).port;
  try {
    const ws = await app.workspace("Class schedule");
    const call = (op: string, input: unknown) => app.call(op, input, ws);
    const { id: tab } = (await call("browser.open", { url: url + "/schedule" })) as Tab;
    await call("browser.navigate", { tab, url: url + "/march" });
    const before = (await call("browser.steps", { tab })) as { id: number }[];
    await call("browser.scroll", { tab, dy: 480 });
    const last = before.at(-1)!.id;
    await expect(call("browser.to_workflow", { tab, expected_last: last })).rejects.toThrow(
      /recording changed/,
    );
    await expect(call("browser.replay", { from: tab, expected_last: last })).rejects.toThrow(
      /recording changed/,
    );
    await app.open(page, "/browser?view=recordings&recording=" + tab, ws);
    await expect(page.getByText(url + "/march", { exact: true })).toHaveCount(0);
    await page.getByText("Review saved inputs", { exact: true }).nth(1).click();
    await expect(page.getByText(url + "/march", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Make a workflow", exact: true }).click();
    await page.getByRole("button", { name: "Open the draft", exact: true }).click();
    await expect(page).toHaveURL(/workflows\/wfl_/);
    const id = new URL(page.url()).pathname.split("/").at(-1)!;
    const saved = (await call("workflows.get", { id })) as WorkflowView;
    expect(saved.problems).toEqual([]);
    expect(saved.state).toBe("draft");
    expect(saved.definition.nodes?.[0]?.config).toEqual({ on: "manual" });
    expect(saved.definition.nodes?.[2]?.config).toMatchObject({
      tool: "browser.navigate",
      input: { url: url + "/march", tab: "{{ nodes.step_1.output.id }}" },
    });
    expect(visits.filter((x) => x === "/march")).toHaveLength(1);
    await expect(page.getByRole("main")).toContainText("Class calendar");
    const cards = page.locator(".react-flow__node");
    await expect(cards).toHaveCount(5);
    for (const step of await cards.all()) await expect(step).toBeInViewport({ ratio: 0.9999 });
    await expect(page.locator(".react-flow__handle-bottom")).toHaveCount(4);
    await page.screenshot({ path: info.outputPath("recording.png"), animations: "disabled" });
    await page.getByRole("button", { name: "Find a step" }).click();
    const search = page.getByRole("searchbox", { name: "Step name, number or status" });
    await search.fill("No step called this");
    await expect(page.getByText("No matching steps")).toBeVisible();
    await search.fill("scroll");
    await search.press("Enter");
    await expect(page.getByRole("dialog", { name: "Find a step" })).toHaveCount(0);
    await expect(page.locator(".react-flow__node.selected")).toContainText("Scroll down");
    await expect(page.locator(".react-flow__node.selected")).toBeInViewport({ ratio: 0.9999 });
    await call("workflows.publish", { id, hash: saved.hash });
    const run = (await call("workflows.run", { id })) as WorkflowRunView;
    await expect
      .poll(
        async () => {
          const r = (await call("workflows.run_get", { id: run.id })) as WorkflowRunView;
          return r.state === "done" ? r.state : r;
        },
        { timeout: 20000 },
      )
      .toBe("done");
    expect(visits.filter((x) => x === "/march")).toHaveLength(2);
  } finally {
    site.closeAllConnections();
    site.close();
  }
});
