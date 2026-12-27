/**
 * Emails to employers on one person's page: the ones filed under their record and the older ones
 * under their candidate id, never anybody else's, and a new approach from preparing it to the
 * employer's answer. Invented people and stand-in mailboxes on this computer.
 */
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import type { File, Sequence } from "../../src/contracts";
import { waiting } from "./careers-story";
import { expect, test } from "./fixtures";
import { type StandInMail, standInMail } from "./mail-stand-in";

type Seq = { id: string; about?: { id: string }; steps: { fingerprint: string; state: string }[] };

const emails = (page: Page) => page.getByRole("region", { name: "Emails", exact: true });
const rows = (page: Page) => emails(page).getByRole("listitem");
const panel = (page: Page) => page.locator("[data-panel]");
const clean = async (page: Page) => {
  const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);
};

test("each person sees their own employer emails, and one goes only after their yes", async ({
  page,
  app,
}) => {
  test.setTimeout(180_000);
  const ws = await app.workspace("Switchkar employer emails");
  const other = await app.workspace("Switchkar somebody else");
  const call = (op: string, input: object = {}, at = ws) => app.call(op, input, at);
  const desks: StandInMail[] = [await standInMail(), await standInMail()];
  const [aaravDesk, nehaDesk] = desks as [StandInMail, StandInMail];
  try {
    const mailbox = async (desk: StandInMail, address: string) =>
      (
        (await call("connections.start", {
          connector: "mail",
          config: { plain: true, poll_seconds: 5 },
          values: desk.values(address),
        })) as { connection_id: string }
      ).connection_id;
    const aaravBox = await mailbox(aaravDesk, "aarav@mail.example");
    const nehaBox = await mailbox(nehaDesk, "neha@mail.example");
    await call("outreach.limits_save", {
      undo_minutes: 0,
      gap_days: 1,
      quiet_from: "00:00",
      quiet_to: "00:00",
      skip_days_off: false,
    });
    const aarav = await waiting(app.call, ws, "ready");
    const neha = await waiting(app.call, ws, "ready", { name: "Neha Bhatt", phone: "+91 98220 40517" });
    // The same name and number in another business of the same owner.
    const namesake = await waiting(app.call, other, "ready");

    // What job search prepares is filed under the person's record, not their candidate id.
    const filed = (await call("careers.approach_start", {
      opportunity_id: aarav.role,
      name: "Ravi Menon",
      email: "ravi.menon@orbitlabs.example",
      connection_id: aaravBox,
      emails: [{ subject: "Product Manager role", text: "Hello Ravi, may we talk about the role?" }],
    })) as Seq;
    const recordOf = async (person: string) => {
      const { candidate } = (await call("careers.candidate", { id: person })) as {
        candidate: { ref: string };
      };
      const found = (await call("objects.query", {
        type: "candidate",
        where: [{ field: "label", op: "eq", value: candidate.ref }],
      })) as { rows: { id: string }[] };
      return found.rows[0]!.id;
    };
    expect(filed.about?.id).toBe(await recordOf(aarav.person));
    expect(filed.about?.id).not.toBe(aarav.person);
    // An older one, filed under the candidate id as it was before people had records.
    await call("outreach.exclusions_save", {
      about: { type: "candidate", id: aarav.person },
      domains: ["zenith.example"],
    });
    const older = (await call("outreach.start", {
      recipient: { name: "Sunil Rao", address: "sunil.rao@orbitlabs.example", channel: "email" },
      from: { connection_id: aaravBox },
      about: { type: "candidate", id: aarav.person },
      purpose: "job_application",
      steps: [{ working_days: 0, subject: "An earlier note", text: "Hello Sunil, an earlier note." }],
    })) as Seq;

    await app.open(page, `/careers/people/${aarav.person}`, ws);
    await expect(rows(page)).toHaveCount(2);
    await expect(emails(page)).toContainText("2 not gone yet");

    // Nobody else's page shows them, a namesake's in another business included.
    await page.goto(`${app.url}/careers/people/${neha.person}`);
    await expect(page.getByRole("heading", { name: "Neha Bhatt" })).toBeVisible();
    await expect(emails(page)).toContainText("None yet");
    const elsewhere = await page.context().newPage();
    await app.open(elsewhere, `/careers/people/${namesake.person}`, other);
    await expect(emails(elsewhere)).toContainText("None yet");
    await elsewhere.close();
    // Nor can one person's emails be opened as another's.
    await page.goto(`${app.url}/careers/people/${neha.person}?panel=job-approach:${neha.person}/${filed.id}`);
    await expect(panel(page).getByText("This is not one of their emails to an employer")).toBeVisible();
    await expect(panel(page).getByText("Hello Ravi", { exact: false })).toHaveCount(0);

    // Neha's own mailbox is marked as hers, so it is offered to her and to nobody else.
    await call("connections.belongs", {
      id: nehaBox,
      to: { type: "candidate", id: await recordOf(neha.person) },
    });
    await page.goto(`${app.url}/careers/people/${aarav.person}`);
    await emails(page).getByRole("button", { name: "Write to an employer" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("combobox", { name: "Send from" }).click();
    await expect(page.getByRole("option")).toHaveCount(1);
    await expect(page.getByRole("option", { name: /aarav@mail\.example/ })).toBeVisible();
    await page.keyboard.press("Escape");
    await dialog.getByRole("button", { name: "Cancel" }).click();

    await page.goto(`${app.url}/careers/people/${neha.person}`);
    await emails(page).getByRole("button", { name: "Write to an employer" }).click();
    await expect(dialog.getByRole("combobox", { name: "Send from" })).toContainText(
      "neha@mail.example, marked as theirs",
    );
    await clean(page);
    const prepare = dialog.getByRole("button", { name: "Prepare emails" });
    await expect(prepare).toHaveAttribute("aria-disabled", "true");
    await dialog.getByLabel("Who you are writing to").fill("Meera Iyer");
    await dialog.getByLabel("Subject").fill("Product Manager role");
    const words = "Hello Meera, may we talk about the Product Manager role?";
    await dialog.getByLabel("Message").fill(words);
    // Their current employer is refused by the engine, and nothing is made.
    await dialog.getByLabel("Their email address").fill("priya@zenith.example");
    await prepare.click();
    await expect(dialog.getByRole("alert")).toContainText(/work/i);
    await dialog.getByLabel("Their email address").fill("meera.iyer@orbitlabs.example");
    await prepare.click();

    // The exact words, and nothing sent yet.
    await expect(panel(page).getByText(words)).toBeVisible();
    await expect(panel(page)).toContainText("meera.iyer@orbitlabs.example");
    await expect(rows(page)).toHaveCount(1);
    expect(nehaDesk.sent).toHaveLength(0);
    const record = panel(page).getByRole("button", { name: "Record their yes" });
    await expect(record).toHaveAttribute("aria-disabled", "true");
    await clean(page);
    await panel(page).getByLabel("Their words").fill("Yes");
    await record.click();
    await expect.poll(() => nehaDesk.sent.length, { timeout: 60_000 }).toBe(1);
    expect(nehaDesk.sent[0]!.to).toEqual(["meera.iyer@orbitlabs.example"]);
    expect(nehaDesk.sent[0]!.from).toBe("neha@mail.example");
    expect(nehaDesk.sent[0]!.data).toContain(words);
    expect(aaravDesk.sent).toHaveLength(0);

    // The employer answers that very message.
    const messageId = /^Message-ID:\s*(<[^>]+>)/im.exec(nehaDesk.sent[0]!.data)![1]!;
    nehaDesk.receive(
      [
        "From: Meera Iyer <meera.iyer@orbitlabs.example>",
        "To: neha@mail.example",
        "Subject: Re: Product Manager role",
        "Message-ID: <answer-1@orbitlabs.example>",
        `In-Reply-To: ${messageId}`,
        `References: ${messageId}`,
        `Date: ${new Date().toUTCString().replace("GMT", "+0000")}`,
        "",
        "Yes, Thursday works for us.",
        "",
      ].join("\n"),
    );
    await expect(emails(page)).toContainText("1 answered", { timeout: 60_000 });
    await expect(emails(page)).toContainText("1 sent");
    await page.reload();
    await expect(emails(page)).toContainText("1 answered");
    await expect(rows(page)).toHaveCount(1);

    // Aarav still has only his two, neither of them sent or answered.
    await page.goto(`${app.url}/careers/people/${aarav.person}`);
    await expect(rows(page)).toHaveCount(2);
    await expect(emails(page)).not.toContainText("answered");
    // The one prepared earlier takes their yes from the same page, and only that one goes.
    await rows(page).last().getByRole("button", { name: "Their yes" }).click();
    await expect(panel(page)).toContainText("Hello Ravi, may we talk about the role?");
    await panel(page).getByLabel("Their words").fill("Yes");
    await panel(page).getByRole("button", { name: "Record their yes" }).click();
    await expect.poll(() => aaravDesk.sent.length, { timeout: 60_000 }).toBe(1);
    expect(aaravDesk.sent[0]!.to).toEqual(["ravi.menon@orbitlabs.example"]);
    await expect(emails(page)).toContainText("1 sent");
    await expect(emails(page)).toContainText("1 not gone yet");
    expect(nehaDesk.sent).toHaveLength(1);
    const untouched = (await call("outreach.get", { id: older.id })) as Seq;
    expect(untouched.steps[0]!.state).toBe("draft");
  } finally {
    for (const d of desks) await d.stop();
  }
});

test("a changed employer email needs a fresh yes and an attachment blocks the whole sequence", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Employer email review");
  const call = (op: string, input: object) => app.call(op, input, ws);
  const desk = await standInMail();
  try {
    const { connection_id } = (await call("connections.start", {
      connector: "mail",
      config: { plain: true, poll_seconds: 5 },
      values: desk.values("aarav@mail.example"),
    })) as { connection_id: string };
    const { person, role } = await waiting(app.call, ws);
    await call("careers.candidate_approvals", { id: person, level: "sequence" });
    const seq = (await call("careers.approach_start", {
      opportunity_id: role,
      name: "Ravi Menon",
      email: "ravi.review@orbitlabs.example",
      connection_id,
      emails: [
        { subject: "Product Manager role", text: "Hello Ravi, may we talk about the role?" },
        { subject: "Following up", text: "Is the position still open?", working_days: 4 },
      ],
    })) as Sequence;
    const path = `/careers/people/${person}?panel=job-approach:${person}/${seq.id}`;
    await app.open(page, path, ws);
    const form = panel(page);
    const words = form.getByLabel("Their words");
    const record = form.getByRole("button", { name: "Record their yes" });
    await expect(form).toContainText("Is the position still open?");
    await expect(form.getByRole("button", { name: "Change, pause or stop these" })).toHaveCount(0);
    for (const reply of ["No", "Yes, do not send it", "Yes?"]) {
      await words.fill(reply);
      await expect(record).toBeDisabled();
    }
    await words.fill("Yes");
    await expect(record).toBeEnabled();
    const followUp = seq.steps[1]!;
    await call("outreach.revise", { id: seq.id, step: followUp.id, text: "May I share my CV?" });
    await expect(form).toContainText("May I share my CV?");
    await expect(words).toHaveValue("");
    await expect(record).toBeDisabled();

    await words.fill("Yes");
    await expect(record).toBeEnabled();
    await call("outreach.revise", { id: seq.id, step: followUp.id, working_days: 6 });
    await expect(words).toHaveValue("");
    await expect(record).toBeDisabled();

    // Even a direct visit to Outreach cannot approve a single step or the sequence.
    const outreach = `${app.url}/outreach/sequences?panel=sequence:${seq.id}`;
    await page.goto(outreach);
    await expect(form).toContainText("May I share my CV?");
    await expect(form).toContainText("Record the candidate’s approval in Job search");
    await expect(form.getByRole("button", { name: /^Approve/ })).toHaveCount(0);

    // Legacy data can contain files even when the engine refuses to add new ones.
    const file = (await call("files.write", { path: "Private/Extra.txt", text: "Fictional CV" })) as File;
    const { id, name, path: filePath, size, mime, sha256 } = file;
    const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
    try {
      db.exec("PRAGMA busy_timeout = 4000");
      db.prepare("UPDATE outreach_steps SET files=? WHERE id=?").run(
        JSON.stringify([{ id, name, path: filePath, size, mime, sha256 }]),
        followUp.id,
      );
    } finally {
      db.close();
    }
    for (const url of [app.url + path, outreach]) {
      await page.goto(url);
      await expect(form.getByRole("list", { name: "Attachments for email 2" })).toContainText(
        "Private/Extra.txt",
      );
      await expect(form).toContainText("Employer emails with attachments cannot be approved");
      await expect(words).toHaveCount(0);
      await expect(form.getByRole("button", { name: /^(Approve|Record their yes)/ })).toHaveCount(0);
    }
    expect(desk.sent).toHaveLength(0);
  } finally {
    await desk.stop();
  }
});
