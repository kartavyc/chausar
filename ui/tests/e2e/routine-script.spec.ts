import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { RoutineRow, RoutineScriptReview, WorkflowRunView, WorkflowRunsPage } from "../../src/contracts";
import { expect, test } from "./fixtures";

const INITIAL_SCRIPT =
  "// <script>literal-text-only</script>\nreturn { wake: false, result: { stage: 'initial' } };\n";
const QUIET_SCRIPT =
  "// Quiet check after mid-review edit\nreturn { wake: false, result: { stage: 'quiet' } };\n";
const WAKE_SCRIPT = "return { wake: true, result: { stage: 'ready' } };\n";
const SWITCHED_SCRIPT = "return { wake: true, result: { stage: 'switched' } };\n";

const COPY = {
  en: {
    name: "English",
    workspace: "Scripted dispatch",
    title: "Watch packed orders",
    change: "Change",
    editTitle: "Change the routine",
    lookFirst: "Look first, and only go on if there is something",
    lookAt: "Look at",
    checkScript: "Check script",
    checkScriptFile: "Check script file",
    browseWorkspace: "Browse workspace",
    backFolder: (folder: string) => `Back · ${folder}`,
    save: "Save",
    savePaused: "Save paused",
    section: "Check script",
    statusUnreviewed: "Read and approve this check script before it can run.",
    statusChanged: "The check script changed. Read and approve it again.",
    statusApproved: "This version of the check script is approved.",
    statusChangedMidReview: "The routine or file changed. Review the latest version.",
    readScript: "Read check script",
    reviewAgain: "Review again",
    approveScript: "Approve this script",
    withdrawApproval: "Withdraw script approval",
    withdrawPausesNote: "Withdrawing approval pauses the routine.",
    receivesTimeOnly: "The script receives the scheduled time and time zone.",
    exactSource: "Exact check script source",
    resume: "Resume",
    switchOnTitle: (title: string) => `Switch "${title}" on?`,
    switchOnAbout: "Review what the routine does before you switch it on.",
    switchOnLine: (path: string) =>
      `The script ${path} decides whether to go on. It has no files, network or accounts.`,
    switchItOn: "Switch it on",
    doItNow: "Do it now",
    lastQuiet: "Last time, the check did not start the routine.",
    skippedByCheck: "Skipped by the check",
    checkFailedBeforeStart: "The check failed before the routine started.",
    changedSinceApproved: "The check script changed since it was approved.",
    changedRecovery: "Open the routine, read the script again and approve it.",
    history: "History",
  },
  hi: {
    name: "Hindi",
    workspace: "स्क्रिप्ट जाँच कार्यस्थल",
    title: "पैक ऑर्डर जाँचें",
    change: "बदलें",
    editTitle: "नियमित काम बदलें",
    lookFirst: "पहले देखे, और कुछ हो तभी आगे बढ़े",
    lookAt: "क्या देखना है",
    checkScript: "जाँच की स्क्रिप्ट",
    checkScriptFile: "जाँच की स्क्रिप्ट फ़ाइल",
    browseWorkspace: "वर्कस्पेस देखें",
    backFolder: (folder: string) => `पीछे · ${folder}`,
    save: "सहेजें",
    savePaused: "बंद रखकर सहेजें",
    section: "जाँच की स्क्रिप्ट",
    statusUnreviewed: "यह स्क्रिप्ट चलाने से पहले इसे पढ़ें और मंज़ूरी दें।",
    statusChanged: "जाँच की स्क्रिप्ट बदल गई है। इसे फिर पढ़ें और मंज़ूरी दें।",
    statusApproved: "जाँच की स्क्रिप्ट के इस संस्करण को मंज़ूरी मिली है।",
    statusChangedMidReview: "नियमित काम या फ़ाइल बदल गई है। नया संस्करण देखें।",
    readScript: "जाँच की स्क्रिप्ट पढ़ें",
    reviewAgain: "फिर से समीक्षा करें",
    approveScript: "इस स्क्रिप्ट को मंज़ूरी दें",
    withdrawApproval: "स्क्रिप्ट की मंज़ूरी वापस लें",
    withdrawPausesNote: "मंज़ूरी वापस लेने पर नियमित काम रुक जाता है।",
    receivesTimeOnly: "स्क्रिप्ट को तय समय और समय क्षेत्र मिलता है।",
    exactSource: "जाँच की स्क्रिप्ट का मूल कोड",
    resume: "फिर शुरू करें",
    switchOnTitle: (title: string) => `"${title}" को चालू करें?`,
    switchOnAbout: "नियमित काम चालू करने से पहले देखें कि यह क्या करता है।",
    switchOnLine: (path: string) =>
      `आगे बढ़ना है या नहीं, यह स्क्रिप्ट ${path} तय करती है। इसके पास फ़ाइलें, नेटवर्क या खाते नहीं हैं।`,
    switchItOn: "चालू करें",
    doItNow: "अभी करें",
    lastQuiet: "पिछली बार जाँच के बाद नियमित काम शुरू नहीं हुआ।",
    skippedByCheck: "जाँच के बाद छोड़ा गया",
    checkFailedBeforeStart: "नियमित काम शुरू होने से पहले जाँच विफल हो गई।",
    changedSinceApproved: "मंज़ूरी के बाद जाँच वाली स्क्रिप्ट बदल गई है।",
    changedRecovery: "नियमित काम खोलें, स्क्रिप्ट फिर से पढ़ें और उसे मंज़ूर करें।",
    history: "इतिहास",
  },
} as const;

function bringNextTickDue(home: string, routineId: string) {
  // Bring the queued hourly tick forward on the disposable test engine without
  // waiting for the wall clock. The production scheduler still claims the job.
  const db = new DatabaseSync(join(home, "chausar.sqlite"));
  try {
    const at = Date.now() - 500;
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    db.prepare("UPDATE routines SET anchor=?, next_at=? WHERE id=?").run(at - 3_600_000, at, routineId);
    const updated = db
      .prepare(
        "UPDATE jobs SET run_at=?, dedupe=?, payload=json_set(payload,'$.at',CAST(? AS INTEGER)) WHERE kind='routines.tick' AND state='queued' AND json_extract(payload,'$.id')=?",
      )
      .run(at, `routine:${routineId}:${at}`, at, routineId);
    db.exec("COMMIT");
    expect(updated.changes).toBeGreaterThanOrEqual(1);
  } finally {
    db.close();
  }
}

for (const hi of [false, true]) {
  const copy = hi ? COPY.hi : COPY.en;

  test(`workspace check script review, edit, activation and withdrawal (${copy.name})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace(copy.workspace);
    await app.call("files.write", { path: "Scripts/check.js", text: INITIAL_SCRIPT }, ws);
    await app.call("files.write", { path: "Scripts/wake.js", text: SWITCHED_SCRIPT }, ws);
    await app.call("files.write", { path: "Scripts/readme.md", text: "Documentation only\n" }, ws);

    const draft = (await app.call(
      "routines.save",
      {
        title: copy.title,
        paused: true,
        schedule: { every: "1h" },
        do: { op: "objects.types" },
      },
      ws,
    )) as RoutineRow;

    const readRoutine = () => app.call("routines.get", { id: draft.id }, ws) as Promise<RoutineRow>;
    const readReview = () =>
      app.call("routines.script_review", { id: draft.id }, ws) as Promise<RoutineScriptReview>;
    const readRuns = () =>
      app.call("workflows.runs", { routine_id: draft.id }, ws) as Promise<WorkflowRunsPage>;

    if (hi) {
      await page.setViewportSize({ width: 390, height: 844 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }

    await app.open(page, `/routines?open=${draft.id}`, ws);

    // 1. Attach a workspace check script via the file picker; non-JS files are excluded and saving stays paused.
    await page.getByRole("button", { name: copy.change, exact: true }).click();
    const editor = page.getByRole("dialog", { name: copy.editTitle });
    await editor.getByRole("switch", { name: copy.lookFirst }).click();
    await editor.getByRole("combobox", { name: copy.lookAt }).click();
    await page.getByRole("option", { name: copy.checkScript, exact: true }).click();

    const savePaused = editor.getByRole("button", { name: copy.savePaused, exact: true });
    await expect(savePaused).toBeDisabled();

    const pathInput = editor.getByRole("textbox", { name: copy.checkScriptFile, exact: true });
    await pathInput.fill("Scripts/readme.md");
    await expect(savePaused).toBeDisabled();

    await editor.getByRole("button", { name: copy.browseWorkspace, exact: true }).click();
    await editor.getByRole("button", { name: "Scripts/", exact: true }).click();
    await expect(editor.getByRole("button", { name: copy.backFolder("Scripts"), exact: true })).toBeVisible();
    await expect(editor.getByRole("button", { name: "readme.md", exact: true })).toHaveCount(0);
    await editor.getByRole("button", { name: "check.js", exact: true }).click();

    await expect(pathInput).toHaveValue("Scripts/check.js");
    await expect(savePaused).toBeEnabled();
    await savePaused.click();
    await expect(editor).toBeHidden();

    expect(await readRoutine()).toMatchObject({
      state: "paused",
      check: { script: { path: "Scripts/check.js" } },
    });

    // 2. Unreviewed check script cannot be activated or approved until its exact source is opened.
    const section = page.getByRole("region", { name: copy.section, exact: true });
    const status = section.getByRole("status");
    const sourceRegion = section.getByRole("region", { name: copy.exactSource });
    const approveBtn = section.getByRole("button", { name: copy.approveScript, exact: true });
    const withdrawBtn = section.getByRole("button", { name: copy.withdrawApproval, exact: true });
    const resumeBtn = section.getByRole("button", { name: copy.resume, exact: true });

    await expect(section).toContainText("Scripts/check.js");
    await expect(status).toHaveText(copy.statusUnreviewed);
    await expect(approveBtn).toHaveCount(0);
    await expect(withdrawBtn).toHaveCount(0);
    await expect(page.getByRole("button", { name: copy.resume, exact: true })).toHaveCount(0);

    const initialReview = await readReview();
    expect(initialReview.state).toBe("unreviewed");

    await section.getByRole("button", { name: copy.readScript, exact: true }).click();
    await expect(sourceRegion).toBeVisible();
    await expect(sourceRegion.locator("code")).toHaveText(INITIAL_SCRIPT);
    await expect(section.locator("script")).toHaveCount(0);
    await expect(section).toContainText(copy.receivesTimeOnly);
    await expect(approveBtn).toBeEnabled();
    await expect(resumeBtn).toHaveCount(0);
    if (hi) {
      expect(await section.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    }

    // 3. Editing the file mid-review invalidates the displayed version and forces a fresh review.
    await app.call("files.write", { path: "Scripts/check.js", text: QUIET_SCRIPT }, ws);
    await expect(status).toHaveText(copy.statusChangedMidReview);
    await expect(sourceRegion).toHaveCount(0);
    await expect(approveBtn).toHaveCount(0);
    await expect(resumeBtn).toHaveCount(0);
    await expect(
      app.call(
        "routines.script_approve",
        { id: draft.id, expected: initialReview.revision, sha256: initialReview.sha256 },
        ws,
      ),
    ).rejects.toThrow(/The check script changed while you were reading it\./);

    await section.getByRole("button", { name: copy.reviewAgain, exact: true }).click();
    await expect(sourceRegion.locator("code")).toHaveText(QUIET_SCRIPT);
    await expect(approveBtn).toBeEnabled();

    // 4. Approving records consent for the exact bytes while keeping activation a separate step.
    await approveBtn.click();
    await expect(status).toHaveText(copy.statusApproved);
    await expect(approveBtn).toHaveCount(0);
    await expect(withdrawBtn).toBeEnabled();
    await expect(resumeBtn).toBeEnabled();
    expect((await readRoutine()).state).toBe("paused");
    expect((await readReview()).state).toBe("approved");

    await resumeBtn.click();
    const switchDialog = page.getByRole("dialog", { name: copy.switchOnTitle(copy.title), exact: true });
    await expect(switchDialog).toContainText(copy.switchOnAbout);
    await expect(switchDialog).toContainText(copy.switchOnLine("Scripts/check.js"));
    await switchDialog.getByRole("button", { name: copy.switchItOn, exact: true }).click();
    await expect(switchDialog).toHaveCount(0);

    await expect.poll(async () => (await readRoutine()).state).toBe("active");
    await expect(section).toContainText(copy.withdrawPausesNote);
    await expect(resumeBtn).toHaveCount(0);

    // 5. A scheduled quiet check skips starting the routine; a post-approval edit blocks runs until re-approved.
    bringNextTickDue(app.home, draft.id);
    await expect.poll(async () => (await readRoutine()).last?.outcome).toBe("quiet");
    await expect(page.getByText(copy.lastQuiet, { exact: true })).toBeVisible();
    await expect(page.getByRole("list", { name: copy.history })).toContainText(copy.skippedByCheck);
    expect((await readRuns()).runs).toHaveLength(0);

    await app.call("files.write", { path: "Scripts/check.js", text: WAKE_SCRIPT }, ws);
    await expect(status).toHaveText(copy.statusChanged);
    await expect(section.getByRole("button", { name: copy.readScript, exact: true })).toBeVisible();

    await page.getByRole("button", { name: copy.doItNow, exact: true }).click();
    await expect.poll(async () => (await readRoutine()).last?.outcome).toBe("failed");
    const failureCard = page.getByText(copy.checkFailedBeforeStart, { exact: true }).locator("..");
    await expect(failureCard).toBeVisible();
    await expect(failureCard).toContainText(copy.changedSinceApproved);
    await expect(failureCard).toContainText(copy.changedRecovery);
    expect((await readRuns()).runs).toHaveLength(0);

    await section.getByRole("button", { name: copy.readScript, exact: true }).click();
    await expect(sourceRegion.locator("code")).toHaveText(WAKE_SCRIPT);
    await approveBtn.click();
    await expect(status).toHaveText(copy.statusApproved);

    await page.getByRole("button", { name: copy.doItNow, exact: true }).click();
    await expect.poll(async () => (await readRoutine()).last?.outcome).toBe("done");
    await expect.poll(async () => (await readRoutine()).run_id).toBeNull();
    const afterWake = await readRoutine();
    expect(afterWake.last?.run_id).toBeTruthy();
    const run = (await app.call("workflows.run_get", { id: afterWake.last?.run_id }, ws)) as WorkflowRunView;
    expect(run.input).toMatchObject({ check: { stage: "ready" } });

    // 6. Changing the script file in the routine editor pauses the routine and clears the old approval.
    await page.getByRole("button", { name: copy.change, exact: true }).click();
    const editAgain = page.getByRole("dialog", { name: copy.editTitle });
    await expect(editAgain.getByRole("button", { name: copy.save, exact: true })).toBeVisible();
    await editAgain.getByRole("button", { name: copy.browseWorkspace, exact: true }).click();
    await editAgain.getByRole("button", { name: "Scripts/", exact: true }).click();
    await editAgain.getByRole("button", { name: "wake.js", exact: true }).click();
    await expect(editAgain.getByRole("textbox", { name: copy.checkScriptFile, exact: true })).toHaveValue(
      "Scripts/wake.js",
    );
    await editAgain.getByRole("button", { name: copy.savePaused, exact: true }).click();
    await expect(editAgain).toBeHidden();

    expect(await readRoutine()).toMatchObject({
      state: "paused",
      check: { script: { path: "Scripts/wake.js" } },
    });
    expect(await readReview()).toMatchObject({ path: "Scripts/wake.js", state: "unreviewed" });
    await expect(section).toContainText("Scripts/wake.js");
    await expect(status).toHaveText(copy.statusUnreviewed);
    await expect(withdrawBtn).toHaveCount(0);
    await expect(resumeBtn).toHaveCount(0);

    await section.getByRole("button", { name: copy.readScript, exact: true }).click();
    await expect(sourceRegion.locator("code")).toHaveText(SWITCHED_SCRIPT);
    await approveBtn.click();
    await expect(status).toHaveText(copy.statusApproved);

    await resumeBtn.click();
    const reactivateDialog = page.getByRole("dialog", { name: copy.switchOnTitle(copy.title), exact: true });
    await expect(reactivateDialog).toContainText(copy.switchOnLine("Scripts/wake.js"));
    await reactivateDialog.getByRole("button", { name: copy.switchItOn, exact: true }).click();
    await expect(reactivateDialog).toHaveCount(0);
    await expect.poll(async () => (await readRoutine()).state).toBe("active");

    // 7. Withdrawing approval pauses the active routine and blocks subsequent activation or manual runs.
    await expect(section).toContainText(copy.withdrawPausesNote);
    await withdrawBtn.click();
    await expect.poll(async () => (await readRoutine()).state).toBe("paused");

    const withdrawn = await readRoutine();
    expect(withdrawn.next_at).toBeNull();
    expect(await readReview()).toMatchObject({ path: "Scripts/wake.js", state: "unreviewed" });
    await expect(status).toHaveText(copy.statusUnreviewed);
    await expect(withdrawBtn).toHaveCount(0);
    await expect(resumeBtn).toHaveCount(0);
    await expect(section.getByRole("button", { name: copy.readScript, exact: true })).toBeVisible();

    await expect(
      app.call("routines.resume", { id: draft.id, hash: withdrawn.hash, read: true }, ws),
    ).rejects.toThrow(/The check script is not approved\./);
    await expect(app.call("routines.run_now", { id: draft.id }, ws)).rejects.toThrow(
      /The check script is not approved\./,
    );
  });
}
