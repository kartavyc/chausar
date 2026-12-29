import { createHash } from "node:crypto";
import type {
  Application,
  Candidate,
  Document,
  Evidence2,
  Flag,
  Interview,
  Pairing,
  Receipt,
  Opportunity,
  QueryResult,
  ReadOut,
  Report3,
} from "../../src/contracts";
import { caller } from "./seed";
import { KEYS, expect } from "./fixtures";
import { create, link, lodge, test } from "./careers-payment-provider";

// One candidate throughout, with a manual handoff and a loopback payment provider.
test("one job search from first consent through a reviewed handoff, interview and reversed payment", async ({
  fresh: app,
  page,
  provider,
}, info) => {
  test.setTimeout(90000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Cedar placement desk");
  const call = <T = unknown>(op: string, input: unknown = {}) => app.call(op, input, ws) as Promise<T>;
  const records = async (type: string) => (await call<QueryResult>("objects.query", { type })).rows;
  const name = "Mira Example";
  const phone = "+447700900081";
  const today = new Date().toLocaleDateString("sv-SE", { timeZone: "Asia/Kolkata" });
  const posting = {
    company: "Cedar Plain",
    company_domain: "cedarplain.example",
    title: "Product Manager",
    city: "Bengaluru",
    url: "https://cedarplain.example/jobs/41",
    posted_on: new Date(Date.now() - 86400000).toISOString().slice(0, 10),
    text: "You will own billing and payments for the product team. Three years of experience.",
  };
  const claim = "Managed the billing product and payments at Birch Works for 3 years";
  const panel = page.getByRole("complementary");
  const region = (name: string) => page.getByRole("region", { name, exact: true });
  const click = (name: string) => page.getByRole("button", { name, exact: true }).click();
  await app.open(page, "/careers/people", ws);
  await page.getByRole("button", { name: "Add a person" }).first().click();
  const form = page.getByRole("dialog", { name: "Add a person" });
  await form.getByLabel("Name").fill(name);
  await form.getByLabel("Phone").fill(phone);
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("heading", { name })).toBeVisible();
  const [candidate] = await call<Candidate[]>("careers.candidates");
  const id = candidate!.id;
  const who = { candidate_id: id };
  const person = page.url();
  const service = { about: { type: "candidate", id }, purpose: "service", channel: "whatsapp" };
  expect(await call("consent.check", service)).toMatchObject({ allowed: false });
  await expect(page.getByRole("button", { name: "Match open jobs" })).toHaveCount(0);
  await expect(call("careers.candidate_create", { name, phone: "+44 7700 900081" })).rejects.toThrow(
    /already a candidate/,
  );
  const { code } = (await app.call("devices.pair_start", {
    name: "Desk observer",
    role: "viewer",
    workspaces: [ws],
  })) as Pairing;
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Desk observer" }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string } };
  const viewer = caller(app.url, ok.token);
  expect(await viewer("careers.candidates", {}, ws)).toMatchObject([{ id }]);
  const notice = "We will look for jobs and send service updates by WhatsApp.";
  await expect(
    viewer(
      "careers.candidate_opt_in",
      { id, notice, notice_version: "v1", words: "Yes, I agree", channel: "WhatsApp" },
      ws,
    ),
  ).rejects.toThrow(/Your role/);
  expect(await call("consent.check", service)).toMatchObject({ allowed: false });
  await page.getByLabel("Exact notice they saw").fill(notice);
  await page.getByLabel("Notice version").fill("v1");
  await page.getByLabel("Where they agreed").fill("WhatsApp");
  await page.getByLabel("What they wrote or tapped").fill("Yes, I agree");
  await click("Record their agreement");
  await expect(region("What they agreed to")).toContainText(notice);
  expect(await call("consent.check", service)).toMatchObject({
    allowed: true,
    record: { about: service.about, evidence: { version: "v1", source: "WhatsApp" } },
  });

  const details = region("Add to their profile");
  async function detail(kind: string, quote: string, value?: string) {
    await click("Add a detail");
    if (kind !== "Achievement") {
      await details.getByRole("combobox", { name: "Profile detail" }).click();
      await page.getByRole("option", { name: kind, exact: true }).click();
    }
    await details.getByLabel("Their words").fill(quote);
    if (value) await details.getByLabel(kind === "Current employer" ? "Employer domain" : kind).fill(value);
    await click("Keep this detail");
    await expect(details.getByRole("button", { name: "Add a detail" })).toBeVisible();
  }
  await detail("Achievement", claim);
  await detail("Job titles", "Product Manager jobs", "Product Manager");
  await detail("Cities", "Bengaluru only", "Bengaluru");
  await detail("Current employer", "I work at Zenith now", "zenith.example");
  await expect(region("What they want")).toContainText("Bengaluru only");
  await expect(details).toContainText("zenith.example");
  await click("Show the card");
  const card = region("Their profile card");
  await expect(card.getByText(claim)).toBeVisible();
  await card.getByRole("button", { name: /They said: Looks right/i }).click();
  await expect(card).toContainText("Every line is confirmed");
  const evidence = await call<Evidence2[]>("careers.evidence", { id });
  expect(evidence).toMatchObject([{ state: "confirmed", quote: claim, candidate_id: id }]);
  const e = evidence[0]!.id;

  await page.goto(app.url + "/careers/jobs");
  await click("Add a job");
  const job = page.getByRole("dialog", { name: "Add a job" });
  for (const [label, value] of Object.entries({
    Employer: posting.company,
    "Employer domain": posting.company_domain,
    "Job title": posting.title,
    City: posting.city,
    "Posting link": posting.url,
    "Posting date": posting.posted_on,
    "Job description": posting.text,
  }))
    await job.getByLabel(label, { exact: true }).fill(value);
  await click("Save job");
  await expect(region("Open jobs")).toContainText("Product Manager, Cedar Plain");
  expect(
    await call("careers.role_add", { ...posting, url: "https://listing.example/jobs/42" }),
  ).toMatchObject({ added: false });
  await page.goto(person);
  const jobs = region("Jobs");
  await click("Match open jobs");
  await expect(jobs).toContainText("Checked 1 · New 1 · Graded 1");
  await click("Match open jobs");
  await expect(jobs).toContainText("Checked 1 · New 0 · Graded 0");
  await click("Make a shortlist");
  await click("Make the list");
  await expect(jobs).toContainText("1 jobs are on their list now");
  await jobs.getByRole("button", { name: "Done" }).click();
  await jobs.getByRole("button", { name: /Product Manager, Cedar Plain/ }).click();
  await expect(panel).toContainText(claim);
  await expect(panel).toContainText("You will own billing");
  await expect(panel.getByRole("button", { name: "Prepare CV for review" })).toHaveCount(0);
  await panel.getByLabel("Their words").fill("Yes, please prepare the Cedar Plain application.");
  await click("Keep their answer");
  const cv = panel.getByRole("button", { name: "Prepare CV for review" });
  await expect(cv).toHaveAttribute("aria-disabled", "true");
  await panel.getByRole("checkbox", { name: claim }).click();
  await cv.click();
  const approve = panel.getByRole("button", { name: "Record their yes" });
  await expect(approve).toHaveAttribute("aria-disabled", "true");
  await expect(panel).toContainText(claim);
  const roles = await call<Opportunity[]>("careers.shortlist", who);
  expect(roles).toMatchObject([
    { candidate_id: id, state: "accepted", url: posting.url, reasons: [{ evidence_ids: [e] }] },
  ]);
  const opportunity_id = roles[0]!.id;
  const applications = () => call<Application[]>("careers.applications", who);
  const [a] = await applications();
  expect(a).toMatchObject({ ...who, opportunity_id, state: "ready", route: "candidate_applies" });
  expect(a!.approved).toBeFalsy();
  const review = { id: a!.id, fingerprint: a!.fingerprint };
  await expect(viewer("careers.application_approve", review, ws)).rejects.toThrow(/Your role/);
  await expect(call("careers.application_approve", { ...review, fingerprint: "changed" })).rejects.toThrow(
    /changed/,
  );
  expect((await applications())[0]!.approved).toBeFalsy();
  await expect(call("careers.application_submit", review)).rejects.toThrow(/supported way/);
  await panel.getByLabel("Their words").fill("Yes");
  await approve.click();
  await expect(panel).toContainText("Mira has it and sends it to the employer themselves.");
  await expect(panel.getByRole("button", { name: "Send it", exact: true })).toHaveCount(0);
  await panel.getByLabel("Their words").fill("Done, I applied this morning.");
  await click("Record that they applied");
  await expect(panel).toContainText("Mira says they applied.");
  const reported = (await applications())[0]!;
  await page.keyboard.press("Escape");

  const startDay = new Date(Date.now() + 3 * 86400000).toISOString().slice(0, 10);
  const local = startDay + "T10:00";
  const start = Date.parse(local + ":00+05:30");
  const box = region("Interviews");
  for (const free of [true, false]) {
    await click(free ? "Times they can do" : "Times an employer offered");
    await box.getByLabel("Starts").fill(local);
    await click("Add this time");
    if (free)
      await box.getByLabel("Their words").fill("I am free on " + startDay + " at 10 IST for an hour.");
    await click(free ? "Keep their times" : "Match with their times");
    await expect(box.getByLabel("Starts")).toHaveCount(0);
  }
  await expect(box).toContainText("1 of these fits");
  await box.getByRole("button", { name: "Done" }).click();
  await box.getByRole("button", { name: /Cedar Plain, Product Manager/ }).click();
  await click("Book a time");
  const invite = "Cedar Plain interview invitation CP-41";
  await panel.getByLabel("Its link, subject or id").fill(invite);
  await panel.getByLabel("Written on").fill(today);
  await click("Book it");
  await expect(panel).toContainText("The calendar entry waits until they confirm");
  const events = () => call("calendar.events", { from: start - 1000, to: start + 3600001 });
  expect(await events()).toEqual([]);
  await click("They confirmed the time");
  await panel.getByLabel("Their words").fill("Yes, I will be there at 10 IST.");
  await click("Record their confirmation");
  await expect(panel).toContainText("They confirmed on");
  await click("Prepare them");
  await expect(region("Preparation")).toContainText("The posting says");
  const meetings = () => call<Interview[]>("careers.interviews", who);
  await expect.poll(meetings).toMatchObject([
    {
      opportunity_id,
      state: "confirmed",
      counts: true,
      starts_at: start,
      reference: { source: "email", id: invite },
      calendar_event: expect.any(String),
    },
  ]);
  const meeting = (await meetings())[0]!;
  await page.screenshot({ path: info.outputPath("confirmed.png") });
  await page.keyboard.press("Escape");

  // A book entry, not a provider callback. No price or other service term is configured.
  const reference = "manual-entry-41";
  const payment = await call<{ id: string }>("money.payment_record", {
    method: "payment_link",
    reference,
    amount_minor: 12345,
    currency: "INR",
  });
  const payments = region("Payment records");
  await payments.getByLabel("Payment reference").fill(reference);
  await click("Find payment");
  await expect(viewer("careers.payment_check", { ...who, payment_id: payment.id }, ws)).rejects.toThrow(
    /Your role/,
  );
  await expect(payments).toContainText("₹123.45");
  await click("Link this entry");
  await expect(payments).toContainText("Unverified by provider");
  await click("Check with provider");
  await expect(payments).toContainText("haven't verified");
  expect(await call("careers.payment_check", { ...who, payment_id: payment.id })).toMatchObject({
    confirmed: false,
  });

  await page.goto(app.url + "/careers/numbers");
  const weekly = region("Weekly reports").getByRole("button", { name });
  await weekly.click();
  await expect(panel).toContainText("No report has been made");
  await click("Save this week’s report");
  await expect(panel).toContainText("Applications you told us about: 1");
  await expect(panel).toContainText("Interviews: 1");
  const reports = () => call<Report3[]>("careers.reports", who);
  const report = (await reports())[0]!;
  const items = (title: string) => report.sections.find((s) => s.title === title)?.items;
  expect(items("Roles shown to you")).toMatchObject([{ id: opportunity_id, proof: posting.url }]);
  expect(items("Applications you told us about")).toMatchObject([{ id: a!.id }]);
  expect(items("Applications sent")).toEqual([]);
  expect(items("Interviews")).toMatchObject([{ id: meeting.id, proof: "email " + invite }]);
  await page.goto("about:blank");
  await app.kill();
  await app.restart();
  await page.goto(app.url + "/careers/numbers");
  const work = region("Work done");
  for (const [label, count] of [
    ["Applications sent, with proof", "0"],
    ["Applications on the person's word", "1"],
    ["One per job and round", "1"],
  ] as const)
    await expect(work.getByRole("listitem").filter({ hasText: label })).toContainText(count);
  await weekly.click();
  await expect(panel).toContainText(report.text);
  await page.screenshot({ path: info.outputPath("weekly-report.png") });
  await page.goto(person);
  await expect(payments).toContainText("Unverified by provider");
  await payments.getByRole("button", { name: reference }).click();
  await expect(panel).toContainText("₹123.45");
  await expect(panel).toContainText(reference);

  expect(await reports()).toEqual([report]);
  expect(await meetings()).toEqual([meeting]);
  expect(await events()).toMatchObject([
    { id: meeting.calendar_event, start_at: start, end_at: start + 3600000, attendees: [] },
  ]);
  await expect(call("careers.application_submit", review)).rejects.toThrow(/supported way/);
  expect(
    (await call<Receipt[]>("receipts.list")).filter((r) => r.tool === "careers.application_submit"),
  ).toEqual([]);
  expect(await call("careers.application_report", { id: review.id })).toMatchObject(reported);
  expect(await applications()).toMatchObject([
    { ...review, opportunity_id, state: "reported", approved: review.fingerprint, pack: a!.pack },
  ]);
  const cvFile = a!.pack.cv!;
  expect(await call<Document[]>("careers.documents", who)).toMatchObject([
    {
      id: cvFile.document_id,
      opportunity_id,
      state: "approved",
      lines: [{ text: claim, evidence_ids: [e] }],
    },
  ]);
  const saved = await call<ReadOut>("files.read", { id: cvFile.file_id, encoding: "base64" });
  const bytes = Buffer.from(saved.base64!, "base64");
  expect(bytes.subarray(0, 5).toString()).toBe("%PDF-");
  expect(createHash("sha256").update(bytes).digest("hex")).toBe(cvFile.file_sha);
  expect(await call("careers.numbers")).toMatchObject({
    candidates: 1,
    interviews: 1,
    applications_confirmed: 0,
    applications_reported: 1,
    emails_sent: 0,
    replies: 0,
  });
  const people = await records("candidate");
  expect(people).toMatchObject([{ title: name, fields: { label: candidate!.ref } }]);
  const jobsSaved = await records("role");
  expect(jobsSaved).toMatchObject([{ fields: { link: posting.url } }]);
  const links = { candidate: people![0]!.id, role: jobsSaved![0]!.id };
  expect(await records("application")).toMatchObject([
    { fields: { ...links, confirmed: false }, state: "reported" },
  ]);
  expect(await records("interview")).toMatchObject([
    { fields: { ...links, starts: start, counts: true }, state: "confirmed" },
  ]);
  expect(await call("objects.get", { id: payment.id, links: true })).toMatchObject({
    links: [{ direction: "in", rel: "payment", id: links.candidate }],
  });
  expect(await call("money.summary")).toMatchObject({
    received: { INR: { ids: [payment.id], minor: 12345 } },
  });
  expect((await call<Flag[]>("careers.flags")).filter((f) => f.kind === "money")).toMatchObject([
    { candidate_id: id, state: "open" },
  ]);
  expect((await call<{ is_set: boolean }[]>("careers.terms")).filter((t) => t.is_set)).toEqual([]);

  // The manual entry stays unverified. A separate provider link belongs to this
  // same person. No new application or report is created while we reconcile it.
  const { entry } = await lodge(call, provider, id);
  const ask = { ...who, payment_id: entry.id };
  await expect(viewer("careers.payment_reviews", who, ws)).rejects.toThrow(/Your role/);
  provider.answer = "paid";
  expect(await call("careers.payment_check", ask)).toMatchObject({ confirmed: true });
  const before = await call("money.summary");
  const reviews = () =>
    call<{ first_confirmed_at: number; status: string }[]>("careers.payment_reviews", who);
  const [initial] = await reviews();
  expect(initial).toMatchObject({
    payment_id: entry.id,
    status: "confirmed",
    first_confirmed_at: expect.any(Number),
  });
  await page.goto(person);
  const row = payments.getByRole("group", { name: link, exact: true });
  await expect(row).toContainText("First confirmed");
  await expect(row).toContainText("pay_cedar");
  await expect(payments.getByRole("group", { name: reference })).toContainText("Unverified by provider");
  await page.goto(app.url + "/careers/numbers");
  const dashboard = region("Payment checks");
  await expect(dashboard).toContainText("Confirmed by provider");
  await expect(dashboard).toContainText(name);
  await weekly.click();
  const current = region("Payment checks for the owner");
  await expect(current).toContainText("pay_cedar");
  provider.answer = "reversed";
  await current.getByRole("button", { name: "Refresh payment status" }).click();
  await expect(current).toContainText("Payment reversed");
  await expect(current).toContainText("Compare the refund");
  await expect(panel).toContainText(report.text);
  await page.keyboard.press("Escape");
  await expect(dashboard).toContainText("Payment reversed");
  await page.goto("about:blank");
  await app.kill();
  provider.answer = "offline";
  await app.restart();
  await page.goto(person);
  await expect(row).toContainText("Payment reversed");
  await row.getByRole("button", { name: "Refresh payment status" }).click();
  await expect(row).toContainText("Current status unknown");
  await expect(row).toContainText("Last provider update · Payment reversed");
  await expect(row).toContainText("First confirmed");
  expect(await reviews()).toMatchObject([
    {
      ...ask,
      status: "unavailable",
      first_confirmed_at: initial!.first_confirmed_at,
      last_result: "reversed",
    },
  ]);
  expect(await reports()).toEqual([report]);
  expect(await applications()).toMatchObject([{ state: "reported", ...review }]);
  expect(await call("money.summary")).toEqual(before);
  expect(provider.requests.filter((r) => r === create)).toHaveLength(1);
  expect(
    (await call<Receipt[]>("receipts.list")).filter((r) => r.tool === "careers.application_submit"),
  ).toEqual([]);
  await call("careers.candidate_erase", { id, why: "Mira asked to be forgotten" });
  expect(await call("careers.payment_reviews")).toEqual([]);
  await page.goto(app.url + "/careers/numbers");
  await expect(region("Work done")).toBeVisible();
  await expect(dashboard).toHaveCount(0);
});
