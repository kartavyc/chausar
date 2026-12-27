import { expect, test } from "./fixtures";

test("leaving untouched instructions, personality and group keeps a change made elsewhere", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Rice mill");
  const { id } = (await app.call(
    "agents.create",
    { name: "Ravi", instructions: "First note", personality: "Brief", folder: "Packing" },
    ws,
  )) as { id: string };
  const writes: string[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", ({ payload }) => {
      if (String(payload).includes('"agents.update"')) writes.push(String(payload));
    }),
  );
  const box = (name: string) => page.getByRole("textbox", { name, exact: true });
  await app.open(page, "/agents/" + id, ws);
  const instructions = box("How it should work");
  await instructions.focus();
  await app.call("agents.update", { id, instructions: "Revised instructions", name: "Ravi Verma" }, ws);
  await expect(box("Name")).toHaveValue("Ravi Verma");
  await instructions.blur();
  await expect(instructions).toHaveValue("Revised instructions");
  await page.goto(app.url + "/agents/" + id + "?tab=details");
  const manner = box("How it talks");
  const folder = page.getByRole("textbox", { name: /^Group/ });
  await manner.focus();
  await app.call(
    "agents.update",
    { id, personality: "Plain language", folder: "Orders", name: "Ravinder" },
    ws,
  );
  await expect(page.getByRole("heading", { name: "Ravinder", exact: true })).toBeVisible();
  await manner.blur();
  await expect(manner).toHaveValue("Plain language");
  await folder.focus();
  await folder.blur();
  await expect(folder).toHaveValue("Orders");
  expect(writes).toEqual([]);
  expect(await app.call("agents.get", { id }, ws)).toMatchObject({
    instructions: "Revised instructions",
    personality: "Plain language",
    folder: "Orders",
  });
});

test("profile edits compare against the exact version reviewed, even during a second change", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("School team");
  const { id } = (await app.call("agents.create", { name: "Leela" }, ws)) as { id: string };
  const path = "/agents/" + id;
  const other = await page.context().newPage();
  const label = "How it should work";
  const first = page.getByRole("textbox", { name: label });
  const second = other.getByRole("textbox", { name: label });
  const save = page.getByRole("button", { name: "Save my text" });
  const conflict = page.getByText("This field changed elsewhere. Your edit is still above.");
  const check = (instructions: string) =>
    expect.poll(() => app.call("agents.get", { id }, ws)).toMatchObject({ instructions });
  try {
    await app.open(page, path, ws);
    await app.open(other, path, ws);
    await first.fill("My unsaved work");
    await second.fill("Updated in the other window");
    await second.blur();
    await check("Updated in the other window");
    await first.blur();
    await expect(conflict).toBeVisible();
    await expect(first).toHaveValue("My unsaved work");
    await expect(page.getByText("Updated in the other window", { exact: true })).toBeVisible();
    await page.screenshot({ path: info.outputPath("compare.png") });
    await second.fill("Newer still");
    await second.blur();
    await check("Newer still");
    await save.click();
    await expect(page.getByText("Newer still", { exact: true })).toBeVisible();
    await check("Newer still");
    await expect(first).toHaveValue("My unsaved work");
    await save.click();
    await check("My unsaved work");
    await expect(conflict).toHaveCount(0);
    await first.fill("Another edit");
    await app.call("agents.update", { id, instructions: "The final note" }, ws);
    await first.blur();
    await expect(conflict).toBeVisible();
    await page.getByRole("button", { name: "Use saved text" }).click();
    await expect(first).toHaveValue("The final note");
    await check("The final note");
  } finally {
    await other.close();
  }
});
test("a server without guarded profile edits cannot receive a blind overwrite", async ({ app, page }) => {
  const ws = await app.workspace("Older office");
  const { id } = (await app.call("agents.create", { name: "Noor", instructions: "Keep this" }, ws)) as {
    id: string;
  };
  const changes: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    const operations = new Set<string>();
    socket.onMessage((raw) => {
      const m = JSON.parse(String(raw));
      if (m.op === "system.operations") operations.add(m.id);
      if (m.op === "agents.update") changes.push(m.op);
      host.send(raw);
    });
    host.onMessage((raw) => {
      const m = JSON.parse(String(raw));
      if (operations.delete(m.id) && Array.isArray(m.ok)) {
        for (const op of m.ok)
          if (op.name === "agents.update") delete op.input_schema.properties.expected_instructions;
        socket.send(JSON.stringify(m));
      } else socket.send(raw);
    });
  });
  await app.open(page, "/agents/" + id, ws);
  const field = page.getByRole("textbox", { name: "How it should work" });
  await field.fill("Do this instead");
  await field.blur();
  await expect(page.getByText(/Update Chausar on the computer hosting this workspace/)).toBeVisible();
  await expect(field).toHaveValue("Do this instead");
  expect(changes).toEqual([]);
  await page.getByRole("button", { name: "Discard edit" }).click();
  await expect(field).toHaveValue("Keep this");
});
