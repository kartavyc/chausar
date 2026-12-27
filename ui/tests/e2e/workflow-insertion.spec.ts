import type { WorkflowView } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage, spare = false) {
  const ws = await app.workspace("Cut review");
  const w = (await app.call(
    "workflows.save",
    {
      title: "Prepare a brief",
      definition: {
        nodes: [
          {
            id: "start",
            title: "Brief ready",
            kind: "trigger",
            config: { on: "manual" },
            position: { x: 0, y: 0 },
          },
          {
            id: "proof",
            title: "Show proof",
            kind: "end",
            config: { result: "Present" },
            position: { x: 360, y: 0 },
          },
          ...(spare
            ? [
                {
                  id: "pause",
                  title: "Check tomorrow",
                  kind: "wait",
                  config: { for: "1d" },
                  position: { x: 0, y: 160 },
                },
              ]
            : []),
        ],
        edges: [{ from: "start", to: "proof" }],
      },
    },
    ws,
  )) as WorkflowView;
  const get = () => app.call("workflows.get", { id: w.id }, ws) as Promise<WorkflowView>;
  const edges = async () => (await get()).definition.edges?.map((e) => [e.from, e.port ?? "out", e.to]);
  return { ws, w, get, edges };
}
const original = [["start", "out", "proof"]];
test("dragging a palette step onto a line connects it in one undo and survives reopening", async ({
  app,
  page,
}, info) => {
  const { ws, w, edges } = await setup(app);
  await page.setViewportSize({ width: 1550, height: 900 });
  await app.open(page, "/workflows/" + w.id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Add a step").click();
  const source = page.getByRole("option", { name: /^Wait / });
  const target = button("Add a step here");
  await expect(target).toHaveCount(1);
  const box = await source.boundingBox();
  const line = await target.boundingBox();
  if (!box || !line) throw Error("Missing drag handles");
  await page.mouse.move(box.x + 20, box.y + 10);
  await page.mouse.down();
  await page.mouse.move(line.x + 14, line.y + 10, { steps: 20 });
  // Chromium may coalesce dragover events during a long drag.
  await expect(async () => {
    await page.mouse.move(line.x + 15, line.y + 10);
    await expect(page.getByText("Insert here")).toBeVisible({ timeout: 450 });
  }).toPass({ timeout: 5000 });
  await page.screenshot({ path: info.outputPath("drop.png") });
  await page.mouse.up();
  const added = [
    ["start", "out", "wait"],
    ["wait", "out", "proof"],
  ];
  await expect.poll(edges).toEqual(added);
  await button("Undo").click();
  await expect.poll(edges).toEqual(original);
  await button("Redo").click();
  await expect.poll(edges).toEqual(added);
  await page.reload();
  await expect(target).toHaveCount(2);
});
test("selecting the exact continuation or dismissing it never guesses the branch", async ({
  app,
  page,
}, info) => {
  const { ws, w, edges, get } = await setup(app);
  await app.open(page, "/workflows/" + w.id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const open = async () => {
    await button("Add a step here").press("Enter");
    await expect(page.getByRole("option", { name: /^Finish / })).toHaveCount(0);
    await page.getByRole("option", { name: /^Yes or no / }).click();
  };
  await open();
  const dialog = page.getByRole("dialog", { name: /Which path continues/ });
  await expect(dialog).toContainText("Brief ready");
  await page.screenshot({ path: info.outputPath("choose.png") });
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(button("Undo")).toBeDisabled();
  expect((await get()).revision).toBe(w.revision);
  await open();
  await dialog.getByRole("button", { name: "No", exact: true }).click();
  await expect.poll(edges).toEqual([
    ["start", "out", "yes_or_no"],
    ["yes_or_no", "no", "proof"],
  ]);
  await button("Undo").click();
  await expect.poll(edges).toEqual(original);
  await button("More").last().click();
  await page.getByRole("menuitem", { name: "Editing shortcuts" }).click();
  await expect(page.getByRole("dialog", { name: "Editing shortcuts" })).toContainText("clipboard");
});
test("on a narrow screen reusing a configured loose step preserves its original ID", async ({
  page,
  app,
}, info) => {
  const { ws, w, edges, get } = await setup(app, true);
  await page.setViewportSize({ width: 375, height: 812 });
  await app.open(page, "/workflows/" + w.id, ws);
  const insert = page.getByRole("button", { name: "Add a step after Brief ready" });
  await insert.click();
  const option = page.getByRole("option", { name: /Check tomorrow/ });
  await expect(option).toBeInViewport();
  await page.screenshot({ path: info.outputPath("loose.png") });
  await option.click();
  await expect.poll(edges).toEqual([
    ["start", "out", "pause"],
    ["pause", "out", "proof"],
  ]);
  const saved = (await get()).definition.nodes!;
  expect(saved).toHaveLength(3);
  expect(saved.find((n) => n.id === "pause")?.config).toMatchObject({ for: "1d" });
});

test("undo while the first save is in flight persists the original plan after reload", async ({
  app,
  page,
}) => {
  const { ws, w, get, edges } = await setup(app);
  let release: (() => void) | undefined;
  let saves = 0;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { op?: string };
      if (frame.op === "workflows.save" && ++saves === 1) {
        release = () => server.send(message);
      } else server.send(message);
    });
  });
  await app.open(page, "/workflows/" + w.id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Add a step here").press("Enter");
  await page.getByRole("option", { name: /^Wait / }).click();
  await expect.poll(() => !!release).toBe(true);
  await button("Undo").click();
  await expect(button("Redo")).toBeEnabled();
  release!();
  await expect.poll(() => saves).toBe(2);
  await expect.poll(async () => (await get()).revision).toBe(w.revision + 2);
  await expect.poll(edges).toEqual(original);
  await page.reload();
  await expect(button("Add a step here")).toHaveCount(1);
});
