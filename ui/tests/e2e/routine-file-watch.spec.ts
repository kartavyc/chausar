import { unlink } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Agent, RoutineRow } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function agentWithFiles(app: Stage, workspace: string) {
  const agent = (await app.call(
    "agents.create",
    { name: "Stock desk", autonomy: "prepare" },
    workspace,
  )) as Agent;
  await app.call("files.mkdir", { path: `${agent.dir}/Incoming` }, workspace);
  await app.call(
    "files.write",
    { path: `${agent.dir}/Reports/stock.md`, text: "Sample stock sheet" },
    workspace,
  );
  return agent;
}

function bringNextCheckDue(app: Stage, id: string) {
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    const at = Date.now() - 500;
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    db.prepare("UPDATE routines SET anchor=?, next_at=? WHERE id=?").run(at - 3_600_000, at, id);
    const updated = db
      .prepare(
        "UPDATE jobs SET run_at=?, dedupe=?, payload=json_set(payload,'$.at',CAST(? AS INTEGER)) WHERE kind='routines.tick' AND state='queued' AND json_extract(payload,'$.id')=?",
      )
      .run(at, `routine:${id}:${at}`, at, id);
    db.exec("COMMIT");
    expect(updated.changes).toBeGreaterThanOrEqual(1);
  } finally {
    db.close();
  }
}

test("save and reopen a file check with an explicit agent and both scheduled times", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Sample stock sheets");
  const agent = await agentWithFiles(app, ws);
  await app.open(page, "/routines", ws);
  await page.getByRole("button", { name: "New routine", exact: true }).first().click();
  const editor = page.getByRole("dialog", { name: "New routine" });
  await editor.getByLabel("What to do").fill("Review the stock sheets.");
  await editor.getByRole("button", { name: "Add schedule" }).click();
  await editor.getByRole("group", { name: "Schedule 2" }).getByLabel("At", { exact: true }).fill("16:45");
  await editor.getByRole("switch", { name: "Look first, and only go on if there is something" }).click();
  await editor.getByRole("combobox", { name: "Look at" }).click();
  await page.getByRole("option", { name: "Files or folders" }).click();
  await expect(editor.getByText(/The first scheduled check records what is there/)).toBeVisible();
  const replacements = "Also detect file replacements and empty folder changes";
  await expect(editor.getByRole("switch", { name: replacements })).toBeChecked();
  const paths = editor.getByLabel("Paths to watch");
  const save = editor.getByRole("button", { name: "Save", exact: true });
  await paths.fill("Reports/stock.md\nIncoming");
  await expect(save).toBeDisabled();
  await editor.getByRole("combobox", { name: "Who" }).click();
  await expect(page.getByRole("option", { name: "Your lead agent" })).toHaveCount(0);
  await page.getByRole("option", { name: agent.name, exact: true }).click();
  await paths.fill("../stock.md");
  await expect(paths).toHaveAttribute("aria-invalid", "true");
  await expect(save).toBeDisabled();
  await paths.fill("Reports/stock.md\nIncoming");
  await expect(editor.getByRole("combobox", { name: "Go on if" })).toHaveCount(0);
  await save.click();
  await expect(editor).toBeHidden();

  const [saved] = (await app.call("routines.list", {}, ws)) as RoutineRow[];
  expect(saved).toMatchObject({
    schedule: { crons: ["0 9 * * *", "45 16 * * *"] },
    do: { agent_id: agent.id, prompt: "Review the stock sheets." },
    check: {
      op: "files.watch_paths",
      input: { agent_id: agent.id, paths: ["Reports/stock.md", "Incoming"], include_replacements: true },
      only_if: "changed",
    },
  });
  await page.getByRole("button", { name: "Change", exact: true }).click();
  const reopened = page.getByRole("dialog", { name: "Change the routine" });
  await expect(reopened.getByRole("combobox", { name: "Who" })).toHaveText(agent.name);
  await expect(reopened.getByRole("switch", { name: replacements })).toBeChecked();
  await expect(reopened.getByLabel("Paths to watch")).toHaveValue("Reports/stock.md\nIncoming");
  await expect(
    reopened.getByRole("group", { name: "Schedule 2" }).getByLabel("At", { exact: true }),
  ).toHaveValue("16:45");
});

test("show a quiet first check and identify a missing file in Hindi", async ({ app, page }) => {
  const ws = await app.workspace("Sample shipping desk");
  const agent = await agentWithFiles(app, ws);
  const path = "Reports/stock.md";
  const routine = (await app.call(
    "routines.save",
    {
      title: "भंडार की फ़ाइलें देखें",
      schedule: { every: "1h" },
      do: { agent_id: agent.id, prompt: "भंडार की फ़ाइलें देखें।" },
      check: {
        op: "files.watch_paths",
        input: { agent_id: agent.id, paths: [path, "Incoming"] },
        only_if: "changed",
      },
    },
    ws,
  )) as RoutineRow;
  const read = () => app.call("routines.get", { id: routine.id }, ws) as Promise<RoutineRow>;
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, `/routines?open=${routine.id}`, ws);
  bringNextCheckDue(app, routine.id);
  await expect.poll(async () => (await read()).last?.outcome).toBe("quiet");
  await expect(page.getByText("पिछली बार जाँच के बाद नियमित काम शुरू नहीं हुआ।", { exact: true })).toBeVisible();
  expect((await read()).last?.run_id).toBeFalsy();

  await unlink(join(app.home, "files", ws, agent.dir!, path));
  bringNextCheckDue(app, routine.id);
  await expect.poll(async () => (await read()).state).toBe("paused");
  expect((await read()).last).toMatchObject({ outcome: "failed", source: "schedule" });
  await expect(
    page.getByText(`शुरुआती जाँच में समस्या आई। ये फ़ाइलें या फ़ोल्डर नहीं मिले। ${path}`).first(),
  ).toBeVisible();
  await expect(page.getByText(/गुम फ़ाइलें या फ़ोल्डर वापस लाएँ/).first()).toBeVisible();
  await page.getByRole("button", { name: "बदलें", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "नियमित काम बदलें" });
  await expect(editor.getByRole("combobox", { name: "क्या देखना है" })).toHaveText("फ़ाइलें या फ़ोल्डर");
  await expect(editor.getByLabel("नज़र रखने के लिए पथ")).toHaveValue(`${path}\nIncoming`);
});
