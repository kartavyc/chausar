import { readFileSync } from "node:fs";
import type { Locator, Page } from "@playwright/test";
import type { ContentProject, FrameImage, Render } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";
import { picture } from "./pictures";

const button = (root: Page | Locator, name: string) => root.getByRole("button", { name, exact: true });
const path = (id: string) => "/content/projects/" + id;
async function project(app: Stage, page: Page) {
  const ws = await app.workspace("Pottery studio");
  const bowl = await picture(app.call, ws, "bowl.png", 55);
  const mug = await picture(app.call, ws, "mug.png", 10);
  const body = {
    width: 320,
    height: 180,
    fps: 25,
    tracks: [
      {
        id: "main",
        kind: "video",
        clips: [
          { id: "bowl", asset_id: bowl, start_ms: 0, duration_ms: 1000 },
          { id: "mug", asset_id: mug, start_ms: 1000, duration_ms: 1200 },
        ],
      },
    ],
    captions: {
      language: "hi-IN",
      burn_in: false,
      cues: [
        { text: "कटोरी", start_ms: 0, end_ms: 1000 },
        { text: "कप", start_ms: 1000, end_ms: 2100 },
      ],
    },
  };
  const original = (await app.call(
    "content.project_save",
    { kind: "video", title: "Pottery", body },
    ws,
  )) as ContentProject;
  const read = async (id: string) => (await app.call("content.project_get", { id }, ws)) as ContentProject;
  const copies = async () =>
    (await app.call("content.projects", { parent_id: original.id }, ws)) as ContentProject[];
  await app.open(page, path(original.id), ws);
  return { ws, original, read, copies, body, bowl, mug };
}

async function render(app: Stage, ws: string, p: ContentProject) {
  let job = (await app.call(
    "content.render",
    { project_id: p.id, version: p.version, format: "mp4" },
    ws,
  )) as Render;
  await expect
    .poll(
      async () => {
        job = (await app.call("content.render_get", { id: job.id }, ws)) as Render;
        return ["done", "failed"].includes(job.state);
      },
      { timeout: 60000 },
    )
    .toBe(true);
  expect(job.state, job.error ?? "Render").toBe("done");
  return job.asset_id;
}

test("a shop owner forks an approved reel, reviews actual edits and exports, then hands off the exact revision", async ({
  page,
  app,
}, info) => {
  test.setTimeout(110000);
  const { ws, original, read, copies, body, bowl, mug } = await project(app, page);
  await app.call("content.review", { id: original.id, action: "approve" }, ws);
  const approved = await read(original.id);
  expect(approved.state).toBe("approved");
  await page.reload();
  const moment = page.getByRole("slider", { name: "Moment", exact: true });
  await moment.press("End");
  await moment.press("Home");
  await moment.press("PageUp");
  const mark = Number(await moment.inputValue());
  expect(mark).toBeGreaterThan(0);
  await button(page, "Edit brief").click();
  const dialog = page.getByRole("dialog", { name: "Edit brief" });
  await dialog.getByLabel("Working copy name").fill("Mug first");
  const note = "Open on the mug. Keep the captions in Hindi.";
  await dialog.getByLabel("What should change next?").fill(note);
  await page.reload();
  await button(page, "Edit brief").click();
  await expect(dialog.getByLabel("What should change next?")).toHaveValue(note);
  await button(dialog, "Save working copy").click();
  await button(dialog, "Open working copy").click();
  const [copy] = await copies();
  const first = await read(copy!.id);
  expect(first).toMatchObject({
    title: "Mug first",
    state: "draft",
    version: 1,
    parent_id: original.id,
    body: {
      ...body,
      edit_brief: { schema: 1, locale: "en", at_ms: mark, source_version: 1, instruction: note },
    },
  });
  await expect(page).toHaveURL(new RegExp(first.id + "$"));
  await app.call(
    "content.timeline_edit",
    {
      project_id: first.id,
      version: 1,
      edits: [
        { edit: "move", clip_id: "bowl", start_ms: 1200 },
        { edit: "move", clip_id: "mug", start_ms: 0 },
      ],
    },
    ws,
  );
  const revised = (await app.call(
    "content.captions_import",
    {
      project_id: first.id,
      expected_version: 2,
      burn_in: false,
      language: "hi-IN",
      text: "1\n00:00:00,000 --> 00:00:01,200\nनीला कप\n\n2\n00:00:01,200 --> 00:00:02,200\nकटोरी\n",
    },
    ws,
  )) as ContentProject;
  expect(revised.version).toBe(3);
  await page.reload();
  await button(page, "Edit brief").click();
  await expect(dialog.getByText(note)).toBeVisible();
  await expect(dialog.getByText(/Clips changed: 2/)).toBeVisible();
  for (const [p, label] of [
    [approved, "Original cut"],
    [revised, "Working copy"],
  ] as const) {
    const frame = (await app.call(
      "content.frame",
      { project_id: p.id, version: p.version, at_ms: mark },
      ws,
    )) as FrameImage;
    const img = dialog.getByRole("img", { name: new RegExp(label) });
    await expect(img).toBeVisible({ timeout: 15000 });
    expect((await img.getAttribute("src")) === "data:image/png;base64," + frame.png_base64).toBe(true);
  }
  await expect(button(dialog, "Download edit brief")).toHaveCount(0);
  await button(dialog, "Review file to share").click();
  const reviewed = await dialog.getByLabel("File to share").inputValue();
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    button(dialog, "Download edit brief").click(),
  ]);
  const text = readFileSync(await download.path(), "utf8");
  expect(text).toBe(reviewed);
  const data = JSON.parse(text).untrusted_content;
  expect(data.source).toMatchObject({ project_id: original.id, version: 1, cues: body.captions.cues });
  expect(data.working_copy).toMatchObject({ project_id: first.id, version: 3, language: "hi-IN" });
  expect(data.working_copy.cues[0]).toEqual({ text: "नीला कप", start_ms: 0, end_ms: 1200 });
  expect(data.sources.map((s: { asset_id: string }) => s.asset_id)).toEqual([bowl, mug]);
  expect(text).not.toMatch(/bowl.png|mug.png|approved|api\/|file_id/);
  expect(await render(app, ws, approved)).not.toEqual(await render(app, ws, revised));
  await button(dialog, "Compare latest exports").click();
  const comparison = page.getByRole("dialog", { name: "Compare cuts" });
  await expect(comparison.locator("video")).toHaveCount(2);
  await button(comparison, "Play both").click();
  await expect(button(comparison, "Pause")).toBeVisible();
  await button(comparison, "Pause").click();
  await page.keyboard.press("Escape");
  await expect(comparison).toBeHidden();
  const clock = dialog.getByRole("slider", { name: "Comparison time" });
  await clock.press("PageUp");
  const newMark = Number(await clock.inputValue());
  expect(newMark).toBeGreaterThan(mark);
  await button(dialog, "Use this brief for another cut").click();
  await expect(dialog.getByLabel("What should change next?")).toHaveValue(note);
  await dialog.getByLabel("What should change next?").fill("Hold the last frame longer.");
  await button(dialog, "Save working copy").click();
  await button(dialog, "Open working copy").click();
  const [next] = (await app.call("content.projects", { parent_id: revised.id }, ws)) as ContentProject[];
  expect(await read(next!.id)).toMatchObject({
    body: { edit_brief: { source_version: 3, at_ms: newMark }, ...(revised.body as object) },
  });
  expect(await read(original.id)).toEqual(approved);
  expect(await read(revised.id)).toEqual(revised);
  expect(app.ai.seen).toHaveLength(0);
  await expect(page).toHaveURL(new RegExp(next!.id + "$"));
  await button(page, "Edit brief").click();
  await expect(dialog.getByText("Hold the last frame longer.")).toBeVisible();
  await expect(dialog.getByRole("img")).toHaveCount(2);
  await page.screenshot({ path: info.outputPath("next-cut.png") });
  await button(dialog, "Review file to share").click();
  await expect(button(dialog, "Download edit brief")).toBeVisible();
  await app.call(
    "content.timeline_edit",
    { project_id: next!.id, version: 1, edits: [{ edit: "trim", clip_id: "bowl", duration_ms: 1550 }] },
    ws,
  );
  await expect(dialog.getByRole("alert")).toContainText("Reopen the brief");
  await expect(button(dialog, "Download edit brief")).toHaveCount(0);
});

test("a stale note needs review, an archived input blocks a copy, and viewers never recover owner notes", async ({
  page,
  app,
}) => {
  const { ws, original, body, copies, bowl } = await project(app, page);
  const dialog = page.getByRole("dialog", { name: "Edit brief" });
  await button(page, "Edit brief").click();
  await dialog.getByLabel("What should change next?").fill("Private note in this tab");
  await app.call("content.project_save", { id: original.id, version: 1, body: { ...body, width: 360 } }, ws);
  await expect(dialog.getByRole("alert")).toContainText("Reopen the brief");
  await expect(button(dialog, "Save working copy")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await button(page, "Edit brief").click();
  await expect(button(dialog, "Save working copy")).toBeDisabled();
  await expect(dialog.getByLabel("What should change next?")).toHaveValue("Private note in this tab");
  await dialog.getByRole("button", { name: /Use this cut at/ }).click();
  await expect(button(dialog, "Save working copy")).toBeEnabled();
  await app.call("content.asset_archive", { id: bowl }, ws);
  await expect(button(dialog, "Save working copy")).toBeDisabled();
  expect(await copies()).toEqual([]);
  const { code } = (await app.call("devices.pair_start", {
    name: "Reader",
    role: "viewer",
    workspaces: [ws],
  })) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Reader" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + path(original.id));
  await expect(page.getByRole("region", { name: "Timeline" })).toBeVisible();
  await expect(button(page, "Edit brief")).toHaveCount(0);
  await expect(page.getByText("Private note in this tab")).toHaveCount(0);
});

test("a compact Hindi editor resumes from the original, even when the original later changes", async ({
  page,
  app,
}) => {
  await page.setViewportSize({ width: 420, height: 810 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const { ws, original, read, body, copies } = await project(app, page);
  const dialog = page.getByRole("dialog", { name: "संपादन के निर्देश" });
  await button(page, "संपादन के निर्देश").click();
  const text = dialog.getByLabel("अगला बदलाव क्या हो?");
  await text.fill("पहले कप दिखाएँ");
  await button(dialog, "संपादन की कॉपी सहेजें").click();
  await expect(button(dialog, "संपादन की कॉपी खोलें")).toBeVisible();
  await app.call("content.project_save", { id: original.id, version: 1, body: { ...body, width: 600 } }, ws);
  await page.reload();
  await button(page, "संपादन के निर्देश").click();
  await dialog.getByRole("button", { name: /Pottery · संपादन/ }).click();
  await button(page, "संपादन के निर्देश").click();
  await expect(dialog.getByText("पहले कप दिखाएँ")).toBeVisible();
  await expect(dialog.getByText("320 × 180", { exact: false })).toHaveCount(2);
  expect(await dialog.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThan(2);
  await button(dialog, "साझा करने की फ़ाइल जाँचें").click();
  const file = JSON.parse(await dialog.getByLabel("साझा करने की फ़ाइल").inputValue());
  expect(file.untrusted_content.brief.locale).toBe("hi");
  await button(dialog, "00:00.000 से संपादन जारी रखें").click();
  await expect(dialog).toBeHidden();
  const [copy] = await copies();
  expect(await read(copy!.id)).toMatchObject({ version: 1, body: { width: 320 } });
});
