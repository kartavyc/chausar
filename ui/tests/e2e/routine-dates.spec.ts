import type { RoutineRow } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const hi of [false, true]) {
  test(`choose, preview and fix a date in a routine check (${hi ? "Hindi" : "English"})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Paper deliveries");
    await app.call(
      "objects.type_save",
      {
        name: "parcel",
        title: "Parcel",
        plural: "Parcels",
        title_field: "name",
        fields: [
          { key: "name", title: "Name", kind: "text", required: true },
          { key: "due", title: hi ? "तारीख" : "Due", kind: "date" },
        ],
      },
      ws,
    );
    const check = {
      query: { type: "parcel", where: [{ field: "name", op: "eq", value: "{{today}}" }] },
      only_if: "not_empty",
    };
    const routine = (await app.call(
      "routines.save",
      {
        title: "Parcel check",
        paused: true,
        schedule: { at: "2032-02-28T04:30:00Z", timezone: "America/New_York" },
        check,
        do: { prompt: "Report deliveries" },
      },
      ws,
    )) as RoutineRow;
    const read = async () => (await app.call("routines.get", { id: routine.id }, ws)) as RoutineRow;
    if (hi) {
      await page.setViewportSize({ width: 390, height: 844 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
      );
    }
    await app.open(page, "/routines?open=" + routine.id, ws);
    const change = page.getByRole("button", { name: hi ? "बदलें" : "Change", exact: true });
    await change.click();
    const editor = page.getByRole("dialog", { name: hi ? "नियमित काम बदलें" : "Change the routine" });
    await editor
      .getByRole("combobox", { name: hi ? "हर बार बदलने वाली तारीख चुनें" : "Use a date that changes each run" })
      .click();
    await page.getByRole("option", { name: hi ? "तारीख से छाँटें" : "Filter by Due" }).click();
    await expect(editor).toContainText("2032-02-27 · America/New_York");
    await editor.getByRole("combobox", { name: hi ? /तारीख है/ : /Due is/ }).click();
    await page.getByRole("option", { name: hi ? "दिन बाद" : "Days after" }).click();
    await editor.getByRole("spinbutton", { name: hi ? "दिनों की संख्या" : "Number of days" }).fill("2");
    const shown = (hi ? "अगली जाँच" : "Next check") + " · 2032-02-29 · America/New_York";
    await expect(editor).toContainText(shown);
    expect((await read()).check).toMatchObject(check);
    const save = editor.getByRole("button", { name: hi ? "सहेजें" : "Save", exact: true });
    await save.click();
    await expect(editor).toBeHidden();
    expect((await read()).check).toMatchObject({
      relative_dates: ["/where/1/value"],
      query: { where: [...check.query.where, { field: "due", op: "eq", value: "{{today+2d}}" }] },
    });
    await page.reload();
    await change.click();
    await expect(editor).toContainText(shown);
    expect(await editor.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await editor.getByRole("button", { name: hi ? "यही तारीख रखें" : "Keep this date fixed" }).click();
    await save.click();
    await expect(editor).toBeHidden();
    const row = await read();
    expect(row.check).not.toHaveProperty("relative_dates");
    expect(row.check?.query).toMatchObject({
      where: [...check.query.where, { field: "due", op: "eq", value: "2032-02-29" }],
    });
    expect(row.last).toBeNull();
    expect(app.ai.turns).toHaveLength(0);
  });
}

test("replace just one nested tool argument and leave its literal siblings alone", async ({ app, page }) => {
  const ws = await app.workspace("Local date labels");
  await app.call(
    "objects.type_save",
    {
      name: "label",
      title: "Label",
      plural: "Labels",
      title_field: "name",
      fields: [{ key: "name", title: "Name", kind: "text", required: true }],
    },
    ws,
  );
  const values = ["{{today}}", "2032-06-18", "due {{today}}"];
  const input = { type: "label", where: [{ field: "name", op: "in", value: values }] };
  const routine = (await app.call(
    "routines.save",
    {
      title: "Review labels",
      paused: true,
      schedule: { at: "2032-01-01T00:15", timezone: "Asia/Kolkata" },
      check: { op: "objects.query", input },
      do: { prompt: "Report labels" },
    },
    ws,
  )) as RoutineRow;
  await app.open(page, "/routines?open=" + routine.id, ws);
  await page.getByRole("button", { name: "Change", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Change the routine" });
  await edit.getByRole("combobox", { name: "Use a date that changes each run" }).click();
  await page.getByRole("option", { name: /[Ww]here › 0 › value › 1/ }).click();
  await edit.getByRole("combobox", { name: /[Ww]here › 0 › value › 1/ }).click();
  await page.getByRole("option", { name: "Days before" }).click();
  await expect(edit).toContainText("Next check · 2031-12-31 · Asia/Kolkata");
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit).toBeHidden();
  expect(await app.call("routines.get", { id: routine.id }, ws)).toMatchObject({
    check: {
      op: "objects.query",
      relative_dates: ["/where/0/value/1"],
      input: { type: "label", where: [{ field: "name", op: "in", value: values.with(1, "{{today-1d}}") }] },
    },
  });
});
