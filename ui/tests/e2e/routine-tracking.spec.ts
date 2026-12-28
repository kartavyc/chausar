import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { RoutineLog, RoutineRow } from "../../src/contracts";
import { viewer } from "./dashboard-viewer";
import { KEYS, expect, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

const copy = {
  en: {
    title: "Check parcels for dispatch",
    change: "Change",
    editor: "Change the routine",
    mode: "Go on if",
    track: "An item is new or updated",
    id: "Item ID field",
    addField: "Add a field to compare",
    compareField: "Field to compare 1",
    conditions: "Item conditions",
    addCondition: "Add a check",
    field: "Field",
    compareWith: "Compare with",
    invalidField: "Enter a field name of up to 100 characters for each item check.",
    when: "When",
    once: "Once",
    interval: "Every so often",
    repeat: "Choose a repeating schedule to track items.",
    save: "Save",
    cancel: "Cancel",
    resume: "Resume",
    quiet: "Last time, the check did not start the routine.",
  },
  hi: {
    title: "भेजे जाने वाले पार्सल देखें",
    change: "बदलें",
    editor: "नियमित काम बदलें",
    mode: "आगे बढ़े अगर",
    track: "कोई चीज़ नई हो या उसमें बदलाव हुआ हो",
    id: "पहचान के लिए ID वाला फ़ील्ड",
    addField: "तुलना के लिए फ़ील्ड जोड़ें",
    compareField: "तुलना के लिए फ़ील्ड 1",
    conditions: "हर चीज़ की शर्तें",
    addCondition: "जाँच जोड़ें",
    field: "खाना",
    compareWith: "किससे मिलाना है",
    invalidField: "हर जाँच के लिए फ़ील्ड का नाम 100 अक्षरों के अंदर लिखें।",
    when: "कब",
    once: "एक बार",
    interval: "थोड़े-थोड़े समय पर",
    repeat: "चीज़ों में बदलाव देखने के लिए दोहराने वाली समय-सारणी चुनें।",
    save: "सहेजें",
    cancel: "रद्द करें",
    resume: "फिर शुरू करें",
    quiet: "पिछली बार जाँच के बाद नियमित काम शुरू नहीं हुआ।",
  },
};

const parcelQuery = { type: "dispatch_parcel" };
const itemId = "fields.code";
const statusPath = "fields.status";
const trackedCheck = {
  query: parcelQuery,
  track: [itemId, statusPath],
  only_if: "matches",
  where: [{ field: statusPath, op: "eq", value: "ready" }],
};

async function parcelRoutine(app: Stage, title: string) {
  const ws = await app.workspace("Sample parcel desk");
  await app.call(
    "objects.type_save",
    {
      name: parcelQuery.type,
      title: "Parcel",
      plural: "Parcels",
      title_field: "code",
      fields: [
        { key: "code", title: "Code", kind: "text", required: true },
        { key: "status", title: "Status", kind: "text" },
        { key: "note", title: "Note", kind: "text" },
      ],
    },
    ws,
  );
  const draft = {
    title,
    paused: true,
    schedule: { every: "1h" },
    check: { query: parcelQuery, only_if: "changed" },
    do: { op: "objects.types" },
  };
  const { id } = (await app.call("routines.save", draft, ws)) as RoutineRow;
  const read = () => app.call("routines.get", { id }, ws) as Promise<RoutineRow>;
  const history = () => app.call("routines.history", { id }, ws) as Promise<RoutineLog[]>;
  return { ws, id, draft, read, history };
}

function bringNextCheckDue(app: Stage, id: string) {
  // Advance the queued check on the disposable engine. The scheduler still reads the records and decides.
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    const at = Date.now() - 500;
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    db.prepare("UPDATE routines SET anchor=?, next_at=? WHERE id=?").run(at - 3_600_000, at, id);
    const job = db
      .prepare(
        `UPDATE jobs SET run_at=?, dedupe=?, payload=json_set(payload,'$.at',CAST(? AS INTEGER))
         WHERE kind='routines.tick' AND state='queued' AND json_extract(payload,'$.id')=?`,
      )
      .run(at, `routine:${id}:${at}`, at, id);
    expect(job.changes).toBe(1);
    db.exec("COMMIT");
    return at;
  } finally {
    db.close();
  }
}

for (const lang of ["en", "hi"] as const) {
  const words = copy[lang];
  test(`configure, repair and run a tracked record check in ${lang === "hi" ? "Hindi" : "English"}`, async ({
    fresh: app,
    page,
  }) => {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const { ws, id, draft, read, history } = await parcelRoutine(app, words.title);
    const { id: parcel } = (await app.call(
      "objects.create",
      { type: parcelQuery.type, fields: { code: "Parcel A", status: "ready", note: "Original note" } },
      ws,
    )) as { id: string };
    const update = (fields: Record<string, string>) => app.call("objects.update", { id: parcel, fields }, ws);
    const original = await read();
    if (lang === "hi") {
      await page.setViewportSize({ width: 390, height: 844 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }
    await app.open(page, `/routines?open=${id}`, ws);
    const change = page.getByRole("button", { name: words.change, exact: true });
    const editor = page.getByRole("dialog", { name: words.editor, exact: true });
    const button = (name: string) => editor.getByRole("button", { name, exact: true });
    const textbox = (name: string) => editor.getByRole("textbox", { name, exact: true });
    const choose = async (name: string, option: string) => {
      await editor.getByRole("combobox", { name, exact: true }).click();
      await page.getByRole("option", { name: option, exact: true }).click();
    };
    const save = button(words.save);
    const blocked = async (reason: string) => {
      await expect(save).toBeDisabled();
      await save.focus();
      await expect(page.getByRole("tooltip")).toHaveText(reason);
      await save.press("Enter");
      await expect(editor).toBeVisible();
      expect((await read()).revision).toBe(original.revision);
    };

    await change.click();
    await choose(words.mode, words.track);
    await expect(textbox(words.id)).toHaveValue("id");
    await textbox(words.id).fill(itemId);
    await button(words.addField).click();
    const badPath = "fields..status";
    await textbox(words.compareField).fill(badPath);
    await blocked(words.invalidField);
    await expect(
      app.call("routines.save", { ...draft, id, check: { ...trackedCheck, track: [itemId, badPath] } }, ws),
    ).rejects.toThrow("Check the item field names.");
    await textbox(words.compareField).fill(statusPath);

    const conditions = editor.getByRole("group", { name: words.conditions, exact: true });
    await conditions.getByRole("button", { name: words.addCondition, exact: true }).click();
    const field = conditions.getByRole("textbox", { name: words.field, exact: true });
    const value = conditions.getByRole("textbox", { name: words.compareWith, exact: true });
    await field.fill(statusPath);
    await value.fill("ready");
    await choose(words.when, words.once);
    await blocked(words.repeat);
    const tomorrow = new Date(Date.now() + 86_400_000).toISOString();
    await expect(
      app.call("routines.save", { ...draft, id, schedule: { at: tomorrow }, check: trackedCheck }, ws),
    ).rejects.toThrow("Track items in a repeating check");
    await choose(words.when, words.interval);
    await expect(save).toBeEnabled();
    await save.click();
    await expect(editor).toBeHidden();

    const saved = await read();
    expect(saved).toMatchObject({ state: "paused", schedule: draft.schedule, check: trackedCheck });
    expect(saved.next_at).toBeNull();
    expect(await history()).toEqual([]);
    await page.reload();
    await change.click();
    await expect(editor.getByRole("combobox", { name: words.mode, exact: true })).toHaveText(words.track);
    await expect(textbox(words.id)).toHaveValue(itemId);
    await expect(textbox(words.compareField)).toHaveValue(statusPath);
    await expect(field).toHaveText(statusPath);
    await expect(value).toHaveText("ready");
    await button(words.cancel).click();

    const resume = page.getByRole("button", { name: words.resume, exact: true });
    await resume.click();
    await expect.poll(async () => (await read()).state).toBe("active");
    expect((await read()).next_at).toBeGreaterThan(Date.now());

    const tick = async (outcome: "quiet" | "done") => {
      const due_at = bringNextCheckDue(app, id);
      await expect
        .poll(async () => (await read()).last)
        .toMatchObject({ due_at, source: "schedule", outcome });
      expect(Boolean((await read()).last?.run_id)).toBe(outcome === "done");
    };
    await tick("quiet"); // Learn the first matching item.
    await expect(page.getByText(words.quiet, { exact: true })).toBeVisible();
    await page.reload();
    await expect(page.getByText(words.quiet, { exact: true })).toBeVisible();
    await update({ note: "Edited note" });
    await tick("quiet");
    await update({ status: "held" });
    await tick("quiet"); // Remember this change even though the item does not qualify.
    await update({ status: "ready" });
    await tick("done");
    await tick("quiet");
    expect((await history()).map(({ outcome }) => outcome)).toEqual([
      "quiet",
      "done",
      "quiet",
      "quiet",
      "quiet",
    ]);
    expect((await read()).check).toMatchObject(trackedCheck);
    expect(app.ai.turns).toHaveLength(0);
  });
}

test("a viewer can read tracking settings and only the owner can activate a member's edit", async ({
  app,
  page,
}) => {
  const { ws, id, draft, read, history } = await parcelRoutine(app, "Shared parcel check");
  const member = await pairMember(app, ws);
  const asViewer = await viewer(app, page, [ws], "Fictional parcel viewer");
  const input = { ...draft, id, expected: (await read()).revision, check: trackedCheck };

  await expect(asViewer("routines.save", input, ws)).rejects.toThrow(/Your role .* does not allow/);
  await member.call("routines.save", input, ws);
  const saved = await read();
  expect(saved).toMatchObject({ state: "paused", check: trackedCheck });
  expect(await asViewer("routines.get", { id }, ws)).toMatchObject({ check: trackedCheck });

  const resume = { id, hash: saved.hash, expected: saved.revision, read: true };
  await expect(member.call("routines.resume", resume, ws)).rejects.toThrow(/Your role .* does not allow/);
  await expect(
    member.call("routines.save", { ...input, expected: saved.revision, paused: false }, ws),
  ).rejects.toThrow(/Your role .* does not allow/);
  expect(await read()).toEqual(saved);
  expect(await history()).toEqual([]);

  await app.call("routines.resume", resume, ws);
  expect(await read()).toMatchObject({ state: "active", check: trackedCheck });
});
