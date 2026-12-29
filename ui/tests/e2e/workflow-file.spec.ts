import { readFile } from "node:fs/promises";
import type { Connection, Ops, WorkflowDefinition, WorkflowFile, WorkflowView } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { type StandInMail, standInMail } from "./mail-stand-in";

const COPY = {
  en: {
    others: "Others",
    findWorkflow: "Find a workflow",
    more: "More",
    moreFor: (name: string) => `More for ${name}`,
    saveFile: "Save as a file",
    openFile: "Open from a file",
    fileMadeTitle: "Workflow file made",
    fileMadeAbout: "Account and mailbox choices are left out of the file. Your workflow here is unchanged.",
    chooseAccountsTitle: "Choose accounts before publishing",
    chooseAccountsAbout:
      "Account choices do not come with an imported workflow. Choose your own in each step listed as a problem.",
    dismiss: "Dismiss",
    importedHands: "Changed by an imported file",
    makeLive: "Make it live",
    isLive: "It is live.",
    oneProblem: "1 thing to put right",
    needsAccount: "This step needs an account.",
    chooseAccountFix: "Choose an account in this workspace.",
    receivingAccount: "Receiving account",
    accountUnavailable: "Account unavailable",
    mailboxUnavailableAlert:
      "This account cannot receive matching messages. Reconnect it or choose a matching account.",
    allMatchingAccounts: "All matching accounts",
    whereItComesIn: "Where it comes in",
    anyEmail: "Any email account",
    exactSender: "Exact sender or domain",
    subjectContains: "Subject contains",
    incomingFiles: "Incoming files",
    onlyWithoutFiles: "Only without files",
  },
  hi: {
    others: "अन्य",
    findWorkflow: "वर्कफ़्लो खोजें",
    more: "और",
    moreFor: (name: string) => `${name} के लिए और`,
    saveFile: "फ़ाइल में सहेजें",
    openFile: "फ़ाइल से खोलें",
    fileMadeTitle: "वर्कफ़्लो की फ़ाइल बन गई",
    fileMadeAbout: "खाते और मेलबॉक्स के चुनाव फ़ाइल में शामिल नहीं हैं। यहाँ आपका वर्कफ़्लो वैसा ही है।",
    chooseAccountsTitle: "प्रकाशित करने से पहले खाते चुनें",
    chooseAccountsAbout: "इंपोर्ट किए गए वर्कफ़्लो के साथ खातों के चुनाव नहीं आते। समस्या वाले हर चरण में अपने चुनाव करें।",
    dismiss: "हटाएँ",
    importedHands: "बदला: बाहर से लाई गई फ़ाइल",
    makeLive: "चालू करें",
    isLive: "यह चालू है।",
    oneProblem: "1 चीज़ ठीक करनी है",
    needsAccount: "इस चरण के लिए एक खाता चाहिए।",
    chooseAccountFix: "इस वर्कस्पेस में कोई खाता चुनें।",
    receivingAccount: "जिस खाते में संदेश आया",
    accountUnavailable: "खाता उपलब्ध नहीं है",
    mailboxUnavailableAlert: "इस खाते पर इन शर्तों वाले संदेश नहीं मिल सकते। इसे फिर जोड़ें या सही खाता चुनें।",
    allMatchingAccounts: "शर्तों वाले सभी खाते",
    whereItComesIn: "कहाँ आता है",
    anyEmail: "किसी भी ईमेल खाते से",
    exactSender: "भेजने वाले का पूरा पता या डोमेन",
    subjectContains: "विषय में ये शब्द हों",
    incomingFiles: "साथ आई फ़ाइलें",
    onlyWithoutFiles: "केवल बिना फ़ाइलों के",
  },
} as const;

const callOp = <Op extends keyof Ops>(app: Stage, workspace: string, op: Op, input: Ops[Op]["input"]) =>
  app.call(op, input, workspace) as Promise<Ops[Op]["output"]>;

async function connectLocalMailbox(
  app: Stage,
  workspace: string,
  box: StandInMail,
  address: string,
): Promise<{ connectionId: string; accountId: string }> {
  const started = (await callOp(app, workspace, "connections.start", {
    connector: "mail",
    config: { plain: true, poll_seconds: 5 },
    values: box.values(address),
  })) as { connection_id: string; step: string };
  expect(started.step).toBe("done");
  const connection = (await callOp(app, workspace, "connections.get", {
    id: started.connection_id,
  })) as Connection;
  const accountId = connection.account?.id;
  if (!accountId) throw new Error(`Missing account ID for connected local mailbox ${address}`);
  return { connectionId: started.connection_id, accountId };
}

function manualDefinition(result: string): WorkflowDefinition {
  return {
    nodes: [
      {
        id: "start",
        kind: "trigger",
        title: "Run by hand",
        config: { on: "manual" },
        position: { x: 0, y: 0 },
      },
      { id: "done", kind: "end", title: "Finish", config: { result }, position: { x: 320, y: 0 } },
    ],
    edges: [{ from: "start", to: "done" }],
  };
}

for (const lang of ["en", "hi"] as const) {
  const copy = COPY[lang];

  test(`groups workflows by folder, strips mailbox on UI export, and requires a new mailbox on import (${lang})`, async ({
    app,
    page,
    context,
  }, info) => {
    test.setTimeout(60_000);
    const sourceWs = await app.workspace(`Billing studio (${lang})`);
    const targetWs = await app.workspace(`Receiving studio (${lang})`);
    const sourceMail = await standInMail();
    const targetMail = await standInMail();
    const sourceAddress = `billing-${lang}@paperworks.test`;
    const targetAddress = `intake-${lang}@northmill.test`;
    const receiver = await context.newPage();

    try {
      const [sourceBox, targetBox] = await Promise.all([
        connectLocalMailbox(app, sourceWs, sourceMail, sourceAddress),
        connectLocalMailbox(app, targetWs, targetMail, targetAddress),
      ]);

      const intakeDefinition: WorkflowDefinition = {
        nodes: [
          {
            id: "start",
            kind: "trigger",
            title: "Screen new receipts",
            config: {
              on: "message",
              channel: "any_email",
              mailbox: { connection_id: sourceBox.connectionId, account_id: sourceBox.accountId },
              sender: "@vendor.test",
              subject: "Receipt",
              has_files: false,
            },
            position: { x: 0, y: 0 },
          },
          {
            id: "done",
            kind: "end",
            title: "Finish",
            config: { result: "{{ trigger.text }}" },
            position: { x: 340, y: 0 },
          },
        ],
        edges: [{ from: "start", to: "done" }],
      };

      const sourceSaved = await callOp(app, sourceWs, "workflows.save", {
        title: "Receipt intake",
        description: "Capture incoming vendor receipts.",
        folder: "Billing",
        definition: intakeDefinition,
      });
      await callOp(app, sourceWs, "workflows.publish", {
        id: sourceSaved.id,
        version: sourceSaved.version,
        hash: sourceSaved.hash,
      });
      await callOp(app, sourceWs, "workflows.save", {
        title: "Invoice follow-up",
        folder: "Billing",
        definition: manualDefinition("Invoice checked"),
      });
      await callOp(app, sourceWs, "workflows.save", {
        title: "Dispatch check",
        folder: "Operations",
        definition: manualDefinition("Dispatch checked"),
      });
      await callOp(app, sourceWs, "workflows.save", {
        title: "Loose checklist",
        definition: manualDefinition("Checklist done"),
      });

      const sourceBefore = (await callOp(app, sourceWs, "workflows.get", {
        id: sourceSaved.id,
      })) as WorkflowView;
      const listedBilling = await callOp(app, sourceWs, "workflows.list", { folder: "Billing" });
      expect(listedBilling.folders).toEqual(["Billing", "Operations"]);
      expect(listedBilling.workflows.map((w) => w.title).toSorted()).toEqual([
        "Invoice follow-up",
        "Receipt intake",
      ]);

      await page.setViewportSize({ width: 1440, height: 900 });
      await receiver.setViewportSize({ width: 1440, height: 900 });
      if (lang === "hi") {
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
        );
        await receiver.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
        );
      }

      // 1. Verify folder grouping in the Workflow Library UI.
      await app.open(page, "/workflows", sourceWs);
      const billing = page.getByRole("region", { name: "Billing", exact: true });
      const operations = page.getByRole("region", { name: "Operations", exact: true });
      const others = page.getByRole("region", { name: copy.others, exact: true });

      await expect(billing.getByRole("heading", { name: "Billing", exact: true })).toBeVisible();
      await expect(billing.getByRole("link", { name: "Receipt intake", exact: true })).toBeVisible();
      await expect(billing.getByRole("link", { name: "Invoice follow-up", exact: true })).toBeVisible();
      await expect(billing.getByRole("link", { name: "Dispatch check", exact: true })).toHaveCount(0);
      await expect(billing.getByRole("link", { name: "Loose checklist", exact: true })).toHaveCount(0);

      await expect(operations.getByRole("heading", { name: "Operations", exact: true })).toBeVisible();
      await expect(operations.getByRole("link", { name: "Dispatch check", exact: true })).toBeVisible();
      await expect(operations.getByRole("link", { name: "Receipt intake", exact: true })).toHaveCount(0);

      await expect(others.getByRole("heading", { name: copy.others, exact: true })).toBeVisible();
      await expect(others.getByRole("link", { name: "Loose checklist", exact: true })).toBeVisible();
      await expect(others.getByRole("link", { name: "Receipt intake", exact: true })).toHaveCount(0);

      const search = page.getByRole("searchbox", { name: copy.findWorkflow, exact: true });
      await search.fill("Receipt");
      await expect(billing.getByRole("link", { name: "Receipt intake", exact: true })).toBeVisible();
      await expect(billing.getByRole("link", { name: "Invoice follow-up", exact: true })).toHaveCount(0);
      await expect(operations).toHaveCount(0);
      await expect(others).toHaveCount(0);
      await search.clear();
      await expect(operations.getByRole("link", { name: "Dispatch check", exact: true })).toBeVisible();

      // 2. Download the workflow file from the library row menu.
      const receiptRow = billing
        .getByRole("listitem")
        .filter({ has: page.getByRole("link", { name: "Receipt intake", exact: true }) });
      await receiptRow.hover();
      await receiptRow.getByRole("button", { name: copy.moreFor("Receipt intake"), exact: true }).click();
      const save = page.getByRole("menuitem", { name: copy.saveFile, exact: true });
      // Verify that the open menu has handed pointer focus to the requested
      // item before clicking. A click during initial placement can hit the menu.
      await save.hover();
      await expect(save).toBeFocused();
      const [download] = await Promise.all([page.waitForEvent("download"), save.click()]);

      expect(download.suggestedFilename()).toBe("Receipt intake.json");
      await expect(page.getByText(copy.fileMadeTitle, { exact: true })).toBeVisible();
      await expect(page.getByText(copy.fileMadeAbout, { exact: true })).toBeVisible();

      const exportedPath = info.outputPath(`receipt-intake-${lang}.json`);
      await download.saveAs(exportedPath);
      const exportedRaw = await readFile(exportedPath, "utf8");

      // 3. Ensure mailbox selection was cleared from the exported file and original stayed intact.
      expect(exportedRaw).not.toContain(sourceBox.connectionId);
      expect(exportedRaw).not.toContain(sourceBox.accountId);
      expect(exportedRaw).not.toContain(sourceAddress);

      const exported = JSON.parse(exportedRaw) as WorkflowFile;
      expect(exported.format).toBe("chausar.workflow");
      expect(exported.version).toBe(1);
      expect(exported.title).toBe("Receipt intake");
      expect(exported.definition.nodes?.[0]?.config).toMatchObject({
        on: "message",
        channel: "any_email",
        mailbox: { connection_id: "", account_id: "" },
        sender: "@vendor.test",
        subject: "Receipt",
        has_files: false,
      });

      const sourceAfter = (await callOp(app, sourceWs, "workflows.get", {
        id: sourceSaved.id,
      })) as WorkflowView;
      expect(sourceAfter.state).toBe("live");
      expect(sourceAfter.hash).toBe(sourceBefore.hash);
      expect(sourceAfter.definition.nodes?.[0]?.config).toMatchObject({
        mailbox: { connection_id: sourceBox.connectionId, account_id: sourceBox.accountId },
      });

      // 4. Import the downloaded file in the receiving workspace and require a new mailbox choice.
      await app.open(receiver, "/workflows", targetWs);
      await receiver.getByRole("main").getByRole("button", { name: copy.more, exact: true }).click();
      const [chooser] = await Promise.all([
        receiver.waitForEvent("filechooser"),
        receiver.getByRole("menuitem", { name: copy.openFile, exact: true }).click(),
      ]);
      await chooser.setFiles(exportedPath);

      await expect(receiver).toHaveURL(/\/workflows\/(?!new$|runs\b)[^/?#]+/);
      const importedId = new URL(receiver.url()).pathname.slice("/workflows/".length);
      expect(importedId).not.toBe(sourceSaved.id);

      await expect(receiver.getByText(copy.chooseAccountsTitle, { exact: true })).toBeVisible();
      await expect(receiver.getByText(copy.chooseAccountsAbout, { exact: true })).toBeVisible();
      const dismissToast = receiver.getByRole("button", { name: copy.dismiss, exact: true }).first();
      if (await dismissToast.isVisible()) await dismissToast.click();

      const getImported = () =>
        callOp(app, targetWs, "workflows.get", { id: importedId }) as Promise<WorkflowView>;
      const importedBefore = await getImported();
      expect(importedBefore.state).toBe("draft");
      expect(importedBefore.live_version).toBeFalsy();
      expect(importedBefore.definition.nodes?.[0]?.config).toMatchObject({
        mailbox: { connection_id: "", account_id: "" },
        sender: "@vendor.test",
        subject: "Receipt",
        has_files: false,
      });
      expect(importedBefore.problems).toEqual(
        expect.arrayContaining([
          expect.objectContaining({
            node: "start",
            field: "mailbox",
            severity: "error",
            message: "This step needs an account.",
          }),
        ]),
      );

      await expect(receiver.getByText(copy.importedHands)).toBeVisible();
      const publish = receiver.getByRole("main").getByRole("button", { name: copy.makeLive, exact: true });
      await expect(publish).toHaveAttribute("aria-disabled", "true");
      await expect(callOp(app, targetWs, "workflows.publish", { id: importedId })).rejects.toThrow(
        /This step needs an account/,
      );

      // Open the trigger step from the problem list and confirm the mailbox must be chosen again.
      await receiver.getByRole("button", { name: copy.oneProblem, exact: true }).click();
      const problemItem = receiver.getByRole("button").filter({ hasText: copy.needsAccount });
      await expect(problemItem).toContainText(copy.chooseAccountFix);
      await problemItem.click();

      const panel = receiver
        .locator("aside")
        .filter({ has: receiver.getByRole("combobox", { name: copy.receivingAccount, exact: true }) });
      await expect(panel).toBeVisible();
      await expect(panel.getByText(copy.needsAccount, { exact: true })).toBeVisible();

      const accountSelect = panel.getByRole("combobox", { name: copy.receivingAccount, exact: true });
      await expect(accountSelect).toContainText(copy.accountUnavailable);
      const unavailableAlert = panel.getByRole("alert").filter({ hasText: copy.mailboxUnavailableAlert });
      await expect(unavailableAlert).toBeVisible();
      await expect(panel.getByLabel(copy.exactSender)).toHaveValue("@vendor.test");
      await expect(panel.getByLabel(copy.subjectContains)).toHaveValue("Receipt");
      await expect(panel.getByRole("combobox", { name: copy.whereItComesIn, exact: true })).toContainText(
        copy.anyEmail,
      );
      await expect(panel.getByRole("combobox", { name: copy.incomingFiles, exact: true })).toContainText(
        copy.onlyWithoutFiles,
      );

      // Choose the receiving workspace's real local mailbox.
      await accountSelect.click();
      await expect(receiver.getByRole("option", { name: new RegExp(sourceAddress) })).toHaveCount(0);
      await receiver.getByRole("option", { name: new RegExp(targetAddress) }).click();

      await expect
        .poll(async () => (await getImported()).definition.nodes?.[0]?.config)
        .toMatchObject({
          mailbox: { connection_id: targetBox.connectionId, account_id: targetBox.accountId },
          channel: "any_email",
          sender: "@vendor.test",
          subject: "Receipt",
          has_files: false,
        });
      await expect.poll(async () => (await getImported()).problems).toEqual([]);
      await expect(unavailableAlert).toHaveCount(0);
      await expect(receiver.getByText(copy.importedHands)).toHaveCount(0);
      await expect(publish).not.toHaveAttribute("aria-disabled", "true");

      // Publish the rebound workflow and verify reload persistence.
      await publish.click();
      await expect(receiver.getByText(copy.isLive, { exact: true })).toBeVisible();
      await expect.poll(async () => (await getImported()).state).toBe("live");

      await receiver.reload();
      await receiver
        .locator('[data-workflow-step="start"]')
        .getByText("Screen new receipts", { exact: true })
        .click();
      await expect(
        receiver.getByRole("combobox", { name: copy.receivingAccount, exact: true }),
      ).toContainText(targetAddress);
      await expect(receiver.getByLabel(copy.subjectContains)).toHaveValue("Receipt");

      // Wait for the initial IMAP baseline poll before delivering a real synthetic email.
      await expect
        .poll(() => callOp(app, targetWs, "connections.get", { id: targetBox.connectionId }))
        .toMatchObject({ last_used_at: expect.any(Number) });

      targetMail.receive(
        [
          "From: Pat Rao <pat@vendor.test>",
          `To: ${targetAddress}`,
          "Subject: Receipt for May",
          `Message-ID: <receipt-may-${lang}@vendor.test>`,
          "Date: Mon, 28 Dec 2026 10:00:00 +0000",
          "",
          "Receipt #412 enclosed.",
          "",
        ].join("\n"),
      );

      const targetRuns = () => callOp(app, targetWs, "workflows.runs", { workflow_id: importedId });
      await expect
        .poll(async () => (await targetRuns()).runs.map((r) => r.state), { timeout: 25_000 })
        .toEqual(["done"]);
      const runId = (await targetRuns()).runs[0]!.id;
      const run = await callOp(app, targetWs, "workflows.run_get", { id: runId });
      expect(String(run.output)).toContain("Receipt #412 enclosed.");
      expect((await callOp(app, sourceWs, "workflows.runs", { workflow_id: sourceSaved.id })).runs).toEqual(
        [],
      );
      expect(sourceMail.sent).toEqual([]);
      expect(targetMail.sent).toEqual([]);
    } finally {
      await receiver.close();
      await Promise.all([sourceMail.stop(), targetMail.stop()]);
    }
  });
}

test("importing a file with an embedded mailbox strips it and allows publishing only after a new choice", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Tampered file studio");
  const copy = COPY.en;
  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/workflows", ws);

  const tampered: WorkflowFile = {
    format: "chausar.workflow",
    version: 1,
    title: "Hand-edited intake",
    description: "Carries a stale foreign mailbox reference.",
    definition: {
      nodes: [
        {
          id: "start",
          kind: "trigger",
          title: "Screen incoming mail",
          config: {
            on: "message",
            channel: "any_email",
            mailbox: { connection_id: "con_foreign_source", account_id: "stale@foreign.test" },
            subject: "Order",
          },
          position: { x: 0, y: 0 },
        },
        {
          id: "done",
          kind: "end",
          title: "Finish",
          config: { result: "{{ trigger.text }}" },
          position: { x: 320, y: 0 },
        },
      ],
      edges: [{ from: "start", to: "done" }],
    },
  };

  await page.getByRole("main").getByRole("button", { name: copy.more, exact: true }).click();
  const [chooser] = await Promise.all([
    page.waitForEvent("filechooser"),
    page.getByRole("menuitem", { name: copy.openFile, exact: true }).click(),
  ]);
  await chooser.setFiles({
    name: "hand-edited-intake.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(tampered, null, 2)),
  });

  await expect(page).toHaveURL(/\/workflows\/(?!new$|runs\b)[^/?#]+/);
  const importedId = new URL(page.url()).pathname.slice("/workflows/".length);

  await expect(page.getByText(copy.chooseAccountsTitle, { exact: true })).toBeVisible();
  const dismissToast = page.getByRole("button", { name: copy.dismiss, exact: true }).first();
  if (await dismissToast.isVisible()) await dismissToast.click();

  const getImported = () => callOp(app, ws, "workflows.get", { id: importedId }) as Promise<WorkflowView>;
  const imported = await getImported();
  expect(JSON.stringify(imported.definition)).not.toContain("con_foreign_source");
  expect(JSON.stringify(imported.definition)).not.toContain("stale@foreign.test");
  expect(imported.definition.nodes?.[0]?.config).toMatchObject({
    mailbox: { connection_id: "", account_id: "" },
    subject: "Order",
  });

  const publish = page.getByRole("main").getByRole("button", { name: copy.makeLive, exact: true });
  await expect(publish).toHaveAttribute("aria-disabled", "true");
  await expect(callOp(app, ws, "workflows.publish", { id: importedId })).rejects.toThrow(
    /This step needs an account/,
  );

  // Deliberately choosing "All matching accounts" clears the empty mailbox placeholder and allows publishing.
  await page
    .locator('[data-workflow-step="start"]')
    .getByText("Screen incoming mail", { exact: true })
    .click();
  const accountSelect = page.getByRole("combobox", { name: copy.receivingAccount, exact: true });
  await expect(accountSelect).toContainText(copy.accountUnavailable);
  await accountSelect.click();
  await page.getByRole("option", { name: copy.allMatchingAccounts, exact: true }).click();

  await expect.poll(async () => (await getImported()).definition.nodes?.[0]?.config?.mailbox).toBeUndefined();
  await expect.poll(async () => (await getImported()).problems).toEqual([]);
  await expect(page.getByText(copy.importedHands)).toHaveCount(0);
  await expect(publish).not.toHaveAttribute("aria-disabled", "true");

  await publish.click();
  await expect(page.getByText(copy.isLive, { exact: true })).toBeVisible();
  await expect.poll(async () => (await getImported()).state).toBe("live");
});
