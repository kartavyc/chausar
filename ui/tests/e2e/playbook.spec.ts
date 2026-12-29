/**
 * A business from the marketplace to its first delivery, on the screens (scenario I): the owner of a
 * small follow-up desk answers the playbook's questions, finds a mailbox missing and connects one,
 * switches it on, takes their first client through it, and sees the first reminder wait for their
 * yes, go out from the client's own mailbox, and count on the dashboard. Then pausing, carrying on,
 * and removing it with what stays said first. Mailboxes are stand-ins on this computer; the AI is the
 * stand-in that every test here uses. Invented people only.
 */
import { readFile } from "node:fs/promises";
import type {
  Agent,
  Approval,
  Conversation,
  MarketExportLook,
  MarketExported,
  Policy,
  Skill,
  Ops,
  WorkflowView,
} from "../../src/contracts";
import { basename, dirname, join } from "node:path";
import { engineBinary } from "./engine";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import { type StandInMail, standInMail } from "./mail-stand-in";

const out = process.env.OUT;
const TITLE = "Overdue invoice follow-up desk";
const CSV = [
  "Invoice,Customer,Contact,Email,Business,Date,Due,Amount,Paid,PO,Proof",
  "MT-1041,Sharada Auto Components,Rohan Patil,rohan@sharada-auto.example,yes,2026-10-10,2026-11-09,48000,0,PO-771,yes",
  "MT-1043,Vardhan Packaging,Ajay Shah,ajay@vardhanpack.example,yes,2026-10-06,2026-11-05,35000,0,PO-765,yes",
  "MT-1046,Shree Logistics,Manoj Pawar,manoj@shreelogistics.example,yes,2026-11-01,2026-12-01,27000,0,PO-790,no",
].join("\n");

async function look(page: Page, name: string) {
  if (!out) return;
  for (const [width, height] of [
    [1440, 900],
    [390, 844],
  ] as const) {
    await page.setViewportSize({ width, height });
    await page.waitForTimeout(400);
    const file = `${name}-${width}`;
    await page.screenshot({ path: join(out, `${file}.png`) });
    expect.soft(await page.evaluate(() => document.body.scrollWidth), file).toBeLessThanOrEqual(width);
    const { violations } = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
      .analyze();
    for (const v of violations)
      console.log(`${file}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`);
    expect
      .soft(
        violations.map((v) => v.id),
        file,
      )
      .toEqual([]);
  }
  await page.setViewportSize({ width: 1440, height: 900 });
}

/** A mailbox on this computer, connected as the owner would with its server details. */
async function connectMailbox(
  call: (op: string, input: object) => Promise<unknown>,
  box: StandInMail,
  address: string,
) {
  // The connect form has no way to say "plain, on this computer", which a stand-in needs; the
  // operation behind it does. Everything after this is on the screens.
  const r = (await call("connections.start", {
    connector: "mail",
    config: { plain: true, poll_seconds: 5 },
    values: box.values(address),
  })) as { connection_id: string; step: string };
  expect(r.step).toBe("done");
  return r.connection_id;
}

test("a business from the marketplace to its first reminder, on the screens", async ({ page, app }) => {
  test.setTimeout(420_000);
  page.setDefaultTimeout(20_000);
  const desk = await standInMail();
  const theirs = await standInMail();
  const ws = await app.workspace("Ledger Desk");
  const call = (op: string, input: object) => app.call(op, input, ws);
  // The owner's own choice in Outreach, Sending: an approved message leaves at once, not ten minutes later.
  await call("outreach.limits_save", { undo_minutes: 0 });
  try {
    // Choose the business.
    await app.open(page, "/market?kind=playbook", ws);
    await page.getByRole("button", { name: TITLE }).click();
    const panel = page.getByRole("complementary", { name: "Details" });
    await panel.getByRole("button", { name: "Start this business" }).click();
    let start = page.getByRole("dialog", { name: `Start ${TITLE}` });
    await start.getByLabel(/What is your follow-up business called/).fill("Ledger Desk");
    await start.getByLabel(/What name do you sign/).fill("Asha Verma");

    // A mailbox is missing: the question says so and offers to connect one.
    await expect(start.getByText("Nothing connected yet")).toBeVisible();
    await look(page, "business-start");
    await start.getByRole("button", { name: "Connect a mailbox" }).click();
    await expect(panel.getByText("Email (IMAP and SMTP)")).toBeVisible();
    await connectMailbox(call, desk, "desk@ledgerdesk.example");
    // Back is where the person was: the questions, open again.
    await page.goBack();
    start = page.getByRole("dialog", { name: `Start ${TITLE}` });
    await expect(start).toBeVisible();
    // What was typed before leaving is still there.
    await expect(start.getByLabel(/What is your follow-up business called/)).toHaveValue("Ledger Desk");
    await start.getByRole("combobox", { name: /connected mailboxes/ }).click();
    await page.getByRole("option", { name: /desk@ledgerdesk.example/ }).click();
    await start.getByLabel(/Which city or industrial area/).fill("Pune");
    await start.getByLabel("charge a client each month", { exact: false }).fill("4000");
    await start.getByLabel("years do you keep", { exact: false }).fill("8");
    await start.getByRole("combobox", { name: /partway through a month/ }).click();
    await page.getByRole("option", { name: "By days" }).click();
    await start.getByLabel(/What share do you charge/).fill("5");
    await start
      .getByLabel("How should clients pay you", { exact: false })
      .fill("Ledger Desk, UPI ledgerdesk@okaxis");
    // The settings that come filled in can be changed before anything is made.
    await start.getByText(/Settings you can change/).click();
    await expect(start.getByLabel(/After how many reminders without payment/)).toHaveValue("4");
    await expect(start.getByText("Check before relying on it")).toBeVisible();
    await start.getByRole("button", { name: "Install" }).click();
    const done = page.getByRole("dialog", { name: `${TITLE} is installed` });
    await done.getByRole("button", { name: "Turn it on" }).click();
    await expect(done.getByText("Running.")).toBeVisible();
    await done.getByRole("button", { name: "Open it" }).click();

    // The business's own page: running, its mailbox connected, the first delivery step by step.
    await expect(page.getByRole("heading", { name: TITLE })).toBeVisible();
    await expect(page.getByText("Running.")).toBeVisible();
    const business = page.url();
    const needs = page.getByRole("region", { name: "What it needs" });
    await expect(needs.locator(":text-is('Connected'):visible").first()).toBeVisible();
    await expect(page.getByRole("region", { name: "Your first delivery" }).getByRole("listitem")).toHaveCount(
      5,
    );
    await look(page, "business-page");
    // Export the working configuration and check the actual download before returning to delivery.
    await page.getByRole("link", { name: "Playbooks", exact: true }).click();
    await page.getByRole("button", { name: "Download playbook" }).click();
    const review = page.getByRole("dialog", { name: "Check your download" });
    // Unoptimised builds scan every line twice, once before review and again before writing.
    // Keep the normal seven-second review limit on the packaged application.
    const debug = basename(dirname(engineBinary())) === "debug";
    await expect(review.getByText(/Included files/)).toBeVisible({ timeout: debug ? 35_000 : 7_000 });
    const [pkg] = await Promise.all([
      page.waitForEvent("download"),
      review.getByRole("button", { name: "Save as a file" }).click(),
    ]);
    const contents = await readFile(await pkg.path(), "utf8");
    expect(JSON.parse(contents)).toBeTruthy();
    expect(contents).not.toContain("desk@ledgerdesk.example");
    expect(contents).not.toContain("ledgerdesk@okaxis");
    await page.getByRole("button", { name: "Open your business" }).click();
    await expect(page).toHaveURL(business);

    // The first client, someone the owner already works with: added part way, in onboarding.
    const clients = page.getByRole("region", { name: "Clients" });
    await clients.getByRole("button", { name: "Add client" }).click();
    const add = page.getByRole("dialog", { name: "Add client" });
    await add.getByRole("combobox", { name: "Where they are now" }).click();
    await page.getByRole("option", { name: "Onboarding" }).click();
    await add.getByLabel("Business name").fill("Meera Textiles");
    await add.getByLabel("Contact person").fill("Meera Joshi");
    await add.getByLabel("Email").fill("meera@meeratextiles.example");
    await add.getByRole("combobox", { name: "Tone" }).click();
    await page.getByRole("option", { name: "Neutral" }).click();
    await add
      .getByLabel("Who at their customers we may write to")
      .fill("Only the accounts people at each customer.");
    await add.getByLabel("Name that signs their reminders").fill("Meera Joshi, Accounts");
    await look(page, "business-add-client");
    await add.getByRole("button", { name: "Add" }).click();
    await expect(clients.getByRole("button", { name: "Meera Textiles" })).toBeVisible();

    // Their invoice list, imported by the playbook's own workflow, picked by name.
    const run = async (title: string, fill?: () => Promise<void>) => {
      await page
        .getByRole("region", { name: "Start by hand" })
        .getByRole("listitem")
        .filter({ hasText: title })
        .getByRole("button", { name: "Run" })
        .click();
      const d = page.getByRole("dialog", { name: title });
      await fill?.();
      await d.getByRole("button", { name: "Run it" }).click();
      await expect(page).toHaveURL(/\/workflows\/runs\//);
      await expect(page.getByText(/^(Done|Finished|Waiting)/).first()).toBeVisible({ timeout: 30_000 });
      await page.goBack();
    };
    const pickClient = async () => {
      await page.getByRole("dialog").getByRole("combobox", { name: "Client" }).click();
      await page.getByRole("option", { name: "Meera Textiles" }).click();
    };
    await run("Import a client's invoice list", async () => {
      await pickClient();
      await page.getByRole("dialog").getByLabel("The invoice list, as CSV").fill(CSV);
    });

    // The list goes back to the client for them to confirm, after the owner's yes.
    const waiting = page.getByRole("region", { name: "Waiting for you" });
    await expect(waiting.getByText("1 message waits for your approval")).toBeVisible({ timeout: 30_000 });
    await waiting.getByRole("button", { name: "Read and approve" }).click();
    // The row opens the message; the small "Read it" button beside it is covered by the row.
    await page.getByRole("button", { name: "Meera Joshi" }).click();
    await page.getByRole("button", { name: "Approve", exact: true }).first().click();
    await expect.poll(() => desk.sent.length, { timeout: 30_000 }).toBe(1);
    expect(desk.sent[0]?.to).toEqual(["meera@meeratextiles.example"]);
    const mid = /Message-ID:\s*(<[^>]+>)/i.exec(desk.sent[0]?.data ?? "")?.[1];

    // She answers from her own mailbox; the playbook reads it and asks the owner to mark the contacts.
    desk.receive(
      [
        "From: Meera Joshi <meera@meeratextiles.example>",
        "To: desk@ledgerdesk.example",
        "Subject: Re: Your invoice list as we have it",
        "Message-ID: <reply-1@meeratextiles.example>",
        `In-Reply-To: ${mid}`,
        `References: ${mid}`,
        "Date: Wed, 16 Dec 2026 05:00:00 +0000",
        "",
        "Thank you. You may write to the contacts for MT-1041 and MT-1043. Please leave Shree Logistics until I find the delivery note.",
        "",
      ].join("\n"),
    );
    await page.goBack();
    await expect(waiting.getByText(/confirmed the contacts for invoices MT-1041, MT-1043/)).toBeVisible({
      timeout: 90_000,
    });
    await waiting.getByRole("button", { name: "Yes, mark them" }).click();
    await expect(waiting.getByText(/confirmed the contacts/)).toHaveCount(0);

    // Starting her needs her own mailbox: the playbook says so, and Connections is where it is said.
    await run("Start a client", pickClient);
    await expect(waiting.getByText(/has no mailbox of its own connected yet/)).toBeVisible({
      timeout: 30_000,
    });
    await waiting.getByRole("button", { name: "I will connect it" }).click();
    await connectMailbox(call, theirs, "accounts@meeratextiles.example");
    // Whose the new mailbox is, said on the business page itself.
    const whose = page.getByRole("combobox", { name: "Whose is accounts@meeratextiles.example?" });
    await whose.click();
    await page.getByRole("option", { name: "Meera Textiles" }).click();
    await expect(whose).toHaveText(/Meera Textiles/);
    await run("Start a client", pickClient);
    await expect(
      clients.getByRole("listitem").filter({ hasText: "Meera Textiles" }).getByText("Active"),
    ).toBeVisible({ timeout: 30_000 });

    // Today's reminders: written, checked in code, and waiting for the owner's yes.
    await run("Today's reminders");
    await expect(waiting.getByText("2 messages wait for your approval")).toBeVisible({ timeout: 30_000 });
    await look(page, "business-waiting");
    await waiting.getByRole("button", { name: "Read and approve" }).click();
    await page.locator("[data-row]").first().click();
    await look(page, "business-first-reminder");
    await page.getByRole("button", { name: "Approve", exact: true }).first().click();
    // It leaves from the client's own mailbox, to one confirmed contact.
    await expect.poll(() => theirs.sent.length, { timeout: 30_000 }).toBe(1);
    expect(["rohan@sharada-auto.example", "ajay@vardhanpack.example"]).toContain(theirs.sent[0]?.to[0]);
    expect(theirs.sent[0]?.from).toBe("accounts@meeratextiles.example");
    expect(desk.sent).toHaveLength(1);

    // The dashboard it made counts her.
    await page.goto(`${app.url}/dashboards`);
    await page.getByRole("link", { name: "Follow-up desk" }).click();
    const active = page
      .getByRole("region", { name: "Active clients" })
      .or(page.locator("section", { hasText: "Active clients" }).first());
    await expect(active.getByText("1", { exact: true })).toBeVisible({ timeout: 30_000 });
    await look(page, "business-dashboard");

    // Pause, carry on, and remove with what stays said first.
    await page.goto(business);
    await expect(page.getByRole("heading", { name: TITLE })).toBeVisible();
    await page.getByRole("button", { name: "Pause" }).click();
    await expect(page.getByRole("button", { name: "Resume playbook" })).toBeVisible();
    const resume = page.getByRole("button", { name: "Resume playbook" });
    await resume.click();
    // Reactivating restores the workflows, routines and permissions. Wait for
    // it to complete before pausing again, with the same limit as page actions.
    await expect(page.getByText("Running.")).toBeVisible({ timeout: 20_000 });
    await page.getByRole("button", { name: "Pause" }).click();
    await expect(resume).toBeEnabled({ timeout: 20_000 });
    await page.getByRole("button", { name: "Remove" }).click();
    const remove = page.getByRole("dialog", { name: `Remove ${TITLE}?` });
    await expect(remove.getByText("These stay")).toBeVisible();
    await expect(remove.getByText(/Your records and their kinds/)).toBeVisible();
    await look(page, "business-remove");
    await remove.getByRole("button", { name: "Remove" }).click();
    await expect(page.getByText("Removed").first()).toBeVisible({ timeout: 60_000 });
    // Her record and her mailbox stay.
    await expect(clients.getByRole("button", { name: "Meera Textiles" })).toBeVisible();
    const left = (await call("connections.list", {})) as { account?: { email?: string } }[];
    expect(left.map((c) => c.account?.email)).toContain("accounts@meeratextiles.example");
  } finally {
    await desk.stop();
    await theirs.stop();
  }
});

// Scenario I, across two workspaces. Set up existing work through its operations, then use the
// reviewed download itself for installation. No catalogue copy or hand-built package in between.
test("a customised playbook starts clean in a second workspace and sends only with its owner's approval", async ({
  page: source,
  app,
}) => {
  test.setTimeout(240_000);
  const first = await app.workspace("Juniper Desk");
  const second = await app.workspace("Willow Desk");
  const here = (op: string, input: object = {}) => app.call(op, input, first);
  const there = (op: string, input: object = {}) => app.call(op, input, second);
  const oldBox = await standInMail();
  const newBox = await standInMail();
  const oldAddress = "desk@juniper.example";
  const newAddress = "desk@willow.example";
  const instruction = "Always end the daily summary with the oldest unpaid invoice.";
  const subject = "Please check this invoice list";
  const skillPath = "skills/reminder-ladder/SKILL.md";
  const extraStep = "Read the invoice history before summarising a reply.";
  // These desks sign with their email address, also the mail connector's account ID.
  const receiving = {
    connection_id: "{{ settings.params.desk_mailbox }}",
    account_id: "{{ settings.params.owner_name }}",
  };
  const part = (book: Ops["playbooks.installation"]["output"], key: string) => {
    const id = book.items.find((item) => item.key === key)?.id;
    if (!id) throw new Error("Missing playbook part " + key);
    return id;
  };
  try {
    const oldId = await connectMailbox(here, oldBox, oldAddress);
    const { about } = (await here("market.get", {
      kind: "playbook",
      id: "overdue-payment-follow-up",
      source: "chausar",
    })) as { about: { path: string } };
    const setup = {
      path: about.path,
      answers: {
        business_name: "Juniper Desk",
        owner_name: oldAddress,
        city: "Surat",
        desk_mailbox: oldId,
        monthly_fee: 4500,
        success_share: 5,
        payment_details: "juniper@localbank",
        accounts_kept_years: 8,
        part_months: "by_days",
        max_reminders: 3,
      },
    };
    const preview = (await here("playbooks.preview", setup)) as Ops["playbooks.preview"]["output"];
    const original = (await here("playbooks.install", {
      ...setup,
      fingerprint: preview.fingerprint,
    })) as Ops["playbooks.installation"]["output"];
    const skill = (await here("skills.get", { id: part(original, "skill:reminder-ladder") })) as Skill;
    const proposal = skill.proposed!;
    const removed = proposal.body.split("\n").find((line) => line.startsWith("After step 4 "))!;
    expect(removed).toBeTruthy();
    const shorter = proposal.body.replace(removed, "");
    await here("skills.accept", { id: skill.id, version: proposal.version, body: shorter });
    const book = { installation: original.installation };
    const deletion = (await here("market.export_look", book)) as MarketExportLook;
    expect(deletion.changed).toContainEqual(expect.objectContaining({ path: skillPath, lines: [] }));
    const earlier = (await here("market.export", { ...book, seen: deletion.fingerprint })) as MarketExported;
    expect(JSON.parse(earlier.text).files[skillPath]).not.toContain(removed);
    const edited = shorter + "\n\n" + extraStep;
    await here("skills.save", {
      id: skill.id,
      name: skill.name,
      description: proposal.description,
      body: edited,
      files: proposal.files,
    });

    const reports = (await here("workflows.get", {
      id: part(original, "workflow:weekly-report"),
    })) as WorkflowView;
    reports.definition.nodes!.push({
      id: "requested",
      title: "Weekly report requested",
      kind: "trigger",
      config: { on: "message", channel: "mail", subject: "Weekly report request", mailbox: receiving },
    });
    reports.definition.edges!.push({ from: "requested", to: "live" });
    await here("workflows.save", {
      id: reports.id,
      definition: reports.definition,
      revision: reports.revision,
    });
    const agent = part(original, "agent:desk-lead");
    const workflow = part(original, "workflow:invoice-intake");
    const lead = (await here("agents.get", { id: agent })) as Agent;
    await here("agents.update", { id: agent, instructions: lead.instructions + "\n" + instruction });
    const { definition, revision } = (await here("workflows.get", { id: workflow })) as WorkflowView;
    const send = definition.nodes!.find((node) => node.id === "send")!;
    const attachment = (await here("files.write", {
      path: "juniper-ledger.csv",
      text: "Customer,Amount\nAzalea Exports,7200",
    })) as { id: string };
    const input = send.config!.input as { steps: { subject: string; files?: string[] }[] };
    input.steps[0]!.subject = subject;
    input.steps[0]!.files = [attachment.id];
    send.position = { x: 2834.5, y: 24.25 };
    send.note = "Review totals before sending.";
    await here("workflows.save", { id: workflow, definition, revision });
    const client = (await here("objects.create", {
      type: "od_client",
      state: "onboarding",
      fields: {
        business_name: "Azalea Exports",
        contact_name: "Saira Bedi",
        email: "saira@azalea.example",
        tone: "warm",
      },
    })) as { id: string };
    const grant = (await here("permissions.save", {
      policy: {
        title: "Juniper archive access",
        rule: "allow",
        scope: { tools: ["files.write"], agent_ids: [agent] },
      },
    })) as Policy;
    const assistant = ((await here("agents.list")) as Agent[]).find((a) => a.name === "Chausar")!;
    await here("agents.update", { id: assistant.id, autonomy: "suggest" });
    const chat = (await here("conversations.create", { title: "Local filing" })) as Conversation;
    const request = "File the private Juniper note";
    app.ai.turns.push({
      when: request,
      steps: [
        () => ({
          tool: { name: "files.write", input: { path: "juniper-note.txt", text: "Private filing" } },
        }),
        () => ({ text: "Done." }),
      ],
    });
    await here("messages.send", { conversation_id: chat.id, text: request });
    const pending = async () => (await here("approvals.list", { state: "pending" })) as Approval[];
    await expect.poll(async () => (await pending())[0]?.tool).toBe("files.write");
    const approval = (await pending())[0]!;

    await app.open(source, "/playbooks", first);
    await source.getByRole("button", { name: "Download playbook" }).click();
    const review = source.getByRole("dialog", { name: "Check your download" });
    await expect(review.getByText("Your prices and settings")).toBeVisible({ timeout: 45_000 });
    await expect(review.getByText(instruction, { exact: false })).toBeVisible();
    await expect(review.getByText(extraStep, { exact: false })).toBeVisible();
    await expect(review.getByText(subject, { exact: false })).toBeVisible();
    const [download] = await Promise.all([
      source.waitForEvent("download", { timeout: 45_000 }),
      review.getByRole("button", { name: "Save as a file" }).click(),
    ]);
    const file = await readFile(await download.path());
    const text = file.toString();
    const { files } = JSON.parse(text) as { files: Record<string, string> };
    expect(files[skillPath]).toContain(extraStep);
    expect(files[skillPath]).not.toContain(removed);
    const report = JSON.parse(files["workflows/weekly-report.json"]!) as Pick<WorkflowView, "definition">;
    expect(report.definition.nodes?.find((node) => node.id === "requested")?.config?.mailbox).toEqual(
      receiving,
    );
    const privateValues = {
      workspace: first,
      skill: skill.id,
      installation: original.installation,
      agent,
      workflow,
      mailbox: oldId,
      address: oldAddress,
      password: oldBox.values(oldAddress).password!,
      business: "Juniper Desk",
      payment: "juniper@localbank",
      client: client.id,
      attachment: attachment.id,
      filename: "juniper-ledger.csv",
      customer: "Azalea Exports",
      contact: "Saira Bedi",
      email: "saira@azalea.example",
      permission: grant.title,
      policy: grant.id,
      approval: approval.id,
      request: "juniper-note.txt",
    };
    for (const [kind, value] of Object.entries(privateValues)) {
      expect(text.includes(value), "Download contains private " + kind).toBe(false);
    }

    const page = await source.context().newPage();
    page.setDefaultTimeout(20_000);
    await app.open(page, "/playbooks", second);
    await page.getByRole("button", { name: "Import", exact: true }).click();
    await page.getByLabel("Choose a package file").setInputFiles({
      name: download.suggestedFilename(),
      mimeType: "application/json",
      buffer: file,
    });
    const details = page.getByRole("complementary", { name: "Details" });
    await expect(details.getByText(/Unknown publisher: not signed/)).toBeVisible();
    await expect(there("playbooks.installed")).resolves.toEqual({ installations: [] });
    await details.getByRole("button", { name: "Start this business" }).click();
    const start = page.getByRole("dialog", { name: `Start ${TITLE}` });
    await expect(start.getByText("Nothing connected yet")).toBeVisible();
    await expect(there("connections.list")).resolves.toEqual([]);
    await start.getByText(/Settings you can change/).click();
    await expect(start.getByLabel(/After how many reminders without payment/)).toHaveValue("3");
    const business = start.getByLabel(/What is your follow-up business called/);
    await expect(business).toHaveValue("");
    await business.fill("Willow Desk");
    await start.getByLabel(/What name do you sign/).fill(newAddress);
    await start.getByLabel(/Which city or industrial area/).fill("Mumbai");
    await start.getByLabel(/charge a client each month/).fill("4100");
    await start.getByLabel(/years do you keep/).fill("7");
    await start.getByRole("combobox", { name: /partway through a month/ }).click();
    await page.getByRole("option", { name: "By days" }).click();
    await start.getByLabel(/What share do you charge/).fill("4");
    await start.getByLabel(/How should clients pay you/).fill("Willow Desk by bank transfer");
    const install = start.getByRole("button", { name: "Install", exact: true });
    await expect(install).toBeDisabled();
    const newId = await connectMailbox(there, newBox, newAddress);
    const mailbox = start.getByRole("combobox", { name: /connected mailboxes/ });
    await mailbox.click();
    await expect(page.getByRole("option", { name: /juniper/ })).toHaveCount(0);
    await page.getByRole("option", { name: /desk@willow.example/ }).click();
    await install.click();
    const done = page.getByRole("dialog", { name: `${TITLE} is installed` });
    await expect(done.getByRole("button", { name: "Turn it on" })).toBeVisible();
    const { installations } = (await there("playbooks.installed")) as {
      installations: { installation: string }[];
    };
    expect(installations).toHaveLength(1);
    const copy = (await there("playbooks.installation", {
      installation: installations[0]!.installation,
    })) as Ops["playbooks.installation"]["output"];
    expect(copy.state).toBe("installed");
    const newSkill = { id: part(copy, "skill:reminder-ladder") };
    await expect(there("skills.get", newSkill)).resolves.toMatchObject({ proposed: { body: edited } });
    const reportCopy = (await there("workflows.get", {
      id: part(copy, "workflow:weekly-report"),
    })) as WorkflowView;
    expect(reportCopy.definition.nodes?.find((node) => node.id === "requested")?.config?.mailbox).toEqual(
      receiving,
    );
    expect(reportCopy.definition.settings?.values).toMatchObject({
      params: { desk_mailbox: newId, owner_name: newAddress },
    });
    const newLead = (await there("agents.get", { id: part(copy, "agent:desk-lead") })) as Agent;
    expect(newLead.instructions).toContain(instruction);
    const copied = (await there("workflows.get", {
      id: part(copy, "workflow:invoice-intake"),
    })) as WorkflowView;
    expect(copied.definition.settings?.values).toMatchObject({
      playbook: copy.installation,
      params: { desk_mailbox: newId, max_reminders: 3, business_name: "Willow Desk" },
    });
    expect(copied.definition.nodes?.find((node) => node.id === "send")).toMatchObject({
      note: send.note,
      position: send.position,
      config: {
        input: { from: { connection_id: "{{ settings.params.desk_mailbox }}" }, steps: [{ subject }] },
      },
    });
    await expect(there("objects.query", { type: "od_client" })).resolves.toMatchObject({ rows: [] });
    await expect(there("approvals.list")).resolves.toEqual([]);
    expect(((await there("permissions.list")) as Policy[]).some((p) => p.title === grant.title)).toBe(false);
    await there("outreach.limits_save", { undo_minutes: 0 });
    await done.getByRole("button", { name: "Turn it on" }).click();
    await expect(done.getByText("Running.")).toBeVisible();
    await expect(there("skills.get", newSkill)).resolves.toMatchObject({ current: { body: edited } });
    await done.getByRole("button", { name: "Open it" }).click();
    await there("objects.create", {
      type: "od_client",
      state: "onboarding",
      fields: {
        business_name: "Lotus Print",
        contact_name: "Mira Seth",
        email: "mira@lotus.example",
        tone: "neutral",
        sender_name: "Mira Seth, Accounts",
      },
    });
    const title = "Import a client's invoice list";
    await page
      .getByRole("region", { name: "Start by hand" })
      .getByRole("listitem")
      .filter({ hasText: title })
      .getByRole("button", { name: "Run" })
      .click();
    const run = page.getByRole("dialog", { name: title });
    await run.getByRole("combobox", { name: "Client" }).click();
    await page.getByRole("option", { name: "Lotus Print" }).click();
    await run.getByLabel("The invoice list, as CSV").fill(CSV);
    await run.getByRole("button", { name: "Run it" }).click();
    await expect(page).toHaveURL(/\/workflows\/runs\//);
    await page.goBack();
    const waiting = page.getByRole("region", { name: "Waiting for you" });
    await expect(waiting.getByText("1 message waits for your approval")).toBeVisible({ timeout: 30_000 });
    await waiting.getByRole("button", { name: "Read and approve" }).click();
    await page.getByRole("button", { name: "Mira Seth" }).click();
    await expect(page.getByText(subject, { exact: false }).first()).toBeVisible();
    expect(newBox.sent).toHaveLength(0);
    await page.getByRole("button", { name: "Approve", exact: true }).first().click();
    await expect.poll(() => newBox.sent.length, { timeout: 30_000 }).toBe(1);
    expect(newBox.sent[0]).toMatchObject({ from: newAddress, to: ["mira@lotus.example"] });
    expect(newBox.sent[0]!.data).toContain(subject);
    expect(oldBox.sent).toHaveLength(0);
    expect((await pending()).map((a) => a.id)).toContain(approval.id);
    await expect(here("objects.get", { id: client.id })).resolves.toMatchObject({
      fields: { contact_name: "Saira Bedi" },
    });

    await here("skills.remove", { id: skill.id });
    await source.getByRole("button", { name: "Download playbook" }).click();
    await expect(review.getByText(/That skill no longer exists/)).toBeVisible();
    await expect(review.getByRole("button", { name: "Save as a file" })).toBeDisabled();
  } finally {
    await oldBox.stop();
    await newBox.stop();
  }
});
