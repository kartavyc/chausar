import type { Application } from "../../src/contracts";
import { waiting } from "./careers-story";
import { expect, test } from "./fixtures";

type Obj = { id: string };

test("the owner records a yes for exactly the application on screen", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar e2e");
  const { app: a, role } = await waiting(app.call, ws);
  // What went to the engine to record the yes, as it was sent over the socket.
  const sent: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", (f) => {
      const text = String(f.payload);
      if (text.includes("careers.application_approve")) sent.push(text);
    }),
  );
  await app.open(page, "/careers", ws);
  await page
    .getByRole("region", { name: "Waiting for their yes" })
    .getByText(/application to Orbit Labs/)
    .click();
  const panel = page.getByRole("complementary").or(page.getByRole("dialog")).last();
  await expect(
    panel.getByText("Managed the billing product at Orbit Labs for 3 years").first(),
  ).toBeVisible();
  const record = panel.getByRole("button", { name: "Record their yes" });
  await expect(record).toHaveAttribute("aria-disabled", "true");
  const words = panel.getByLabel("Their words");
  for (const reply of ["No", "Yes, but wait", "I never said yes"]) {
    await words.fill(reply);
    await expect(record).toBeDisabled();
  }
  await words.fill("Yes");
  await expect(record).toBeEnabled();

  // A second client changes the checklist while the same application stays open.
  const { pack } = (await app.call("careers.application", { id: a.id }, ws)) as Application;
  const changed = (await app.call(
    "careers.application_prepare",
    {
      opportunity_id: role,
      cv_id: pack.cv!.document_id,
      letter_id: pack.letter!.document_id,
      checklist: ["Notice period: 90 days"],
    },
    ws,
  )) as Application;
  expect(changed.id).toBe(a.id);
  expect(changed.fingerprint).not.toBe(a.fingerprint);
  await expect(panel.getByText("Notice period: 90 days", { exact: true })).toBeVisible();
  await expect(words).toHaveValue("");
  await expect(record).toBeDisabled();
  expect(sent).toHaveLength(0);
  await words.fill("Yes");
  await record.click();
  await expect(panel.getByText("Approved", { exact: false }).first()).toBeVisible();
  expect(sent).toHaveLength(1);
  expect(sent[0]).toContain(changed.fingerprint);
  const after = (await app.call("careers.application", { id: a.id }, ws)) as { approved?: string };
  expect(after.approved).toBe(changed.fingerprint);
});

test("a vacancy source is visible and a changed posting needs a fresh application review", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Vacancy review");
  const { app: a } = await waiting(app.call, ws, "ready", {
    name: "Isha Rao",
    phone: "+447700900176",
  });
  const url = "https://orbitlabs.example/careers/product-manager";
  await app.open(page, "/careers/jobs", ws);
  await page.getByRole("button", { name: /Product Manager, Orbit Labs/ }).click();
  const panel = page.getByRole("complementary").or(page.getByRole("dialog")).last();
  await expect(panel.getByRole("heading", { name: "Posting sources" })).toBeVisible();
  await expect(panel.getByRole("link", { name: url })).toHaveAttribute("href", url);
  await expect(panel.getByText("Added from a posting link")).toBeVisible();

  await page.goto(`${app.url}/careers?panel=job-application:${a.id}`);
  await expect(panel.getByRole("button", { name: "Record their yes" })).toBeVisible();
  await app.call(
    "careers.role_add",
    {
      company: "Orbit Labs",
      company_domain: "orbitlabs.example",
      title: "Product Manager",
      city: "Bengaluru",
      url: `${url}?utm_source=share`,
      posted_on: new Date(Date.now() - 2 * 86_400_000).toISOString().slice(0, 10),
      text: "Own pricing and reporting.",
    },
    ws,
  );
  await expect(panel.getByText("The job posting changed after this application was prepared.")).toBeVisible();
  await expect(panel.getByRole("button", { name: "Record their yes" })).toHaveCount(0);
  await expect(panel.getByText("Own pricing and reporting.")).toBeVisible();
  await panel.getByRole("button", { name: "Prepare again for review" }).click();
  await expect(panel.getByRole("button", { name: "Record their yes" })).toBeVisible();
  const refreshed = (await app.call("careers.application", { id: a.id }, ws)) as Application;
  expect(refreshed.fingerprint).not.toBe(a.fingerprint);
  expect(refreshed.approved).toBeNull();
});

test("a decision is kept in the owner's words and leaves the list", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar flags");
  await app.call("careers.candidate_create", { name: "Neha Bhatt", phone: "+91 98220 40517" }, ws);
  await app.call("careers.terms_say", { term: "price" }, ws);
  await app.open(page, "/careers", ws);
  const needs = page.getByRole("region", { name: "Needs you" });
  await needs.getByRole("button", { name: "Decide" }).click();
  await needs.getByLabel("What you decided").fill("Price stays undecided until January.");
  await needs.getByRole("button", { name: "Keep this decision" }).click();
  await expect(needs.getByText("Nothing needs you right now.")).toBeVisible();
  const flags = (await app.call("careers.flags", {}, ws)) as { decision?: string }[];
  expect(flags[0]?.decision).toBe("Price stays undecided until January.");
});

test("terms start undecided and are set only with their exact sentence", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar terms");
  await app.call("careers.candidate_create", { name: "Neha Bhatt", phone: "+91 98220 40517" }, ws);
  await app.open(page, "/careers/terms", ws);
  const everyone = page.getByRole("region", { name: "For everyone" });
  await expect(everyone.getByRole("listitem").filter({ hasText: "Not decided" })).toHaveCount(6);
  await page.getByRole("button", { name: "Decide" }).first().click();
  const go = page.getByRole("button", { name: "Decide" }).first();
  await page.getByLabel("Price").fill("4999");
  await expect(go).toHaveAttribute("aria-disabled", "true");
  await page.getByLabel("The exact sentence people are told").fill("The service costs ₹4,999.");
  await go.click();
  await expect(page.getByText('"The service costs ₹4,999."')).toBeVisible();
  const rows = (await app.call("careers.terms", {}, ws)) as {
    term: string;
    is_set: boolean;
    value?: unknown;
  }[];
  expect(rows.find((r) => r.term === "price")).toMatchObject({
    is_set: true,
    value: { minor: 499900, currency: "INR" },
  });
  expect(rows.filter((r) => r.is_set)).toHaveLength(1);
});

test("a person is added, and erasing says what goes before it goes", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar people");
  await app.call("careers.candidate_create", { name: "Ritika Sharma", phone: "+91 99800 22314" }, ws);
  await app.open(page, "/careers/people", ws);
  await page.getByRole("button", { name: "Add a person" }).first().click();
  const d = page.getByRole("dialog", { name: "Add a person" });
  await d.getByLabel("Name").fill("Imran Qureshi");
  await d.getByLabel("Phone").fill("+91 98100 67023");
  await d.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Imran Qureshi" })).toBeVisible();
  await page.getByRole("button", { name: "More for this person" }).click();
  await page.getByRole("menuitem", { name: "Erase everything about them" }).click();
  const e = page.getByRole("dialog", { name: /Erase everything about Imran/ });
  await expect(e.getByText("This cannot be undone.", { exact: false })).toBeVisible();
  await expect(e.getByRole("heading", { name: "What is removed" })).toBeVisible();
  await expect(e.getByRole("button", { name: "Erase for good" })).toHaveAttribute("aria-disabled", "true");
  await e.getByLabel("Why").fill("He asked us to delete everything.");
  await e.getByRole("button", { name: "Erase for good" }).click();
  const kept = page.getByRole("dialog", { name: "Everything about them was erased" });
  await expect(kept.getByText("Some things were kept on purpose:")).toBeVisible();
  await kept.getByRole("button", { name: "Done" }).click();
  await expect(page).toHaveURL(/\/careers\/people$/);
  const left = (await app.call("careers.candidates", {}, ws)) as { name: string }[];
  expect(left.map((c) => c.name)).toContain("Ritika Sharma");
  expect(JSON.stringify(left)).not.toContain("Imran");
});

test("the owner's work is reached and done with the keyboard alone", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar keys");
  await app.call("careers.candidate_create", { name: "Neha Bhatt", phone: "+91 98220 40517" }, ws);
  await app.call("careers.terms_say", { term: "price" }, ws);
  await app.open(page, "/careers", ws);
  const reach = async (name: string) => {
    const target = page.getByRole("button", { name, exact: true }).first();
    for (let i = 0; i < 60; i++) {
      await page.keyboard.press("Tab");
      if (await target.evaluate((el) => el === document.activeElement)) return;
    }
    throw new Error(`Not reachable with Tab: ${name}`);
  };
  await reach("Decide");
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("What you decided")).toBeFocused();
  await page.keyboard.type("Price waits until January.");
  await reach("Keep this decision");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Decide", exact: true })).toHaveCount(0);

  await page.goto(`${app.url}/careers/people`);
  await reach("Add a person");
  await page.keyboard.press("Enter");
  const d = page.getByRole("dialog", { name: "Add a person" });
  await expect(d).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(d).toBeHidden();
});

/** Their yes, recorded the way the owner would, so the application is with them to send. */
async function handedOver(call: (op: string, input?: unknown, ws?: string) => Promise<unknown>, ws: string) {
  const { person, app: a } = await waiting(call, ws);
  const s = (await call(
    "careers.statement_add",
    { candidate_id: person, kind: "call", text: "Yes, send it" },
    ws,
  )) as Obj;
  await call(
    "careers.application_approve",
    { id: a.id, fingerprint: a.fingerprint, statement_id: s.id, quote: "Yes, send it" },
    ws,
  );
  return { person, app: a };
}

test("their profile card is shown with its sources, and their answer confirms it", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar card");
  const { person } = await waiting(app.call, ws, "told");
  await app.open(page, `/careers/people/${person}`, ws);
  const card = page.getByRole("region", { name: "Their profile card" });
  await card.getByRole("button", { name: "Show the card" }).click();
  await expect(card.getByText("Managed the billing product at Orbit Labs for 3 years")).toBeVisible();
  await card.getByRole("button", { name: /^They said: Looks right/i }).click();
  await expect(card.getByText("Every line is confirmed")).toBeVisible();
});

test("a shortlist is put in front of them and their no is kept with its reason", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar list");
  const { person } = await waiting(app.call, ws, "matched");
  await app.open(page, `/careers/people/${person}`, ws);
  const jobs = page.getByRole("region", { name: "Jobs" });
  await jobs.getByRole("button", { name: "Make a shortlist" }).click();
  await jobs.getByRole("button", { name: "Make the list" }).click();
  await expect(jobs.getByText(/1 jobs are on their list now/)).toBeVisible();
  await jobs.getByRole("button", { name: "Done" }).click();
  await jobs.getByRole("button", { name: /Product Manager, Orbit Labs/ }).click();
  const answer = page.getByRole("region", { name: "Their answer" });
  await answer.getByRole("combobox", { name: "They said" }).click();
  await page.getByRole("option", { name: "No", exact: true }).click();
  await answer.getByRole("combobox", { name: "Why not" }).click();
  await page.getByRole("option", { name: "Wrong city" }).click();
  await answer.getByLabel("Their words").fill("I will not move to Bengaluru");
  await answer.getByRole("button", { name: "Keep their answer" }).click();
  await expect(page.getByRole("button", { name: "Undo their answer" })).toBeVisible();
  const [o] = (await app.call("careers.shortlist", { candidate_id: person, all: true }, ws)) as {
    state: string;
    decline_reason?: string;
  }[];
  expect(o).toMatchObject({ state: "declined" });
});

test("after their yes, the owner records that they applied, as their word", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar applied");
  const { app: a } = await handedOver(app.call, ws);
  await app.open(page, `/careers?panel=job-application:${a.id}`, ws);
  const panel = page.getByRole("complementary");
  await expect(panel.getByText("Aarav has it and sends it to the employer themselves.")).toBeVisible();
  await expect(panel.getByRole("button", { name: "Send it" })).toHaveCount(0);
  await panel.getByLabel("Their words").fill("Done, I applied this morning");
  await panel.getByRole("button", { name: "Record that they applied" }).click();
  await expect(
    panel.getByText("Aarav says they applied. It is their word until the employer replies."),
  ).toBeVisible();
  const after = (await app.call("careers.application", { id: a.id }, ws)) as { state: string };
  expect(after.state).toBe("reported");
});

test("an interview goes from offered times to booked, confirmed and prepared", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar interview");
  const { person } = await handedOver(app.call, ws);
  await app.open(page, `/careers/people/${person}`, ws);
  const box = page.getByRole("region", { name: "Interviews" });
  const day = new Date(Date.now() + 3 * 86_400_000);
  const local = `${day.toISOString().slice(0, 10)}T10:00`;
  // First the times they said they can do, in their words.
  await box.getByRole("button", { name: "Times they can do" }).click();
  const free = page.getByRole("form", { name: "Times they can do" });
  await free.getByLabel("Starts").fill(`${day.toISOString().slice(0, 10)}T09:30`);
  await free.getByRole("combobox", { name: "How long" }).click();
  await page.getByRole("option", { name: "90 minutes" }).click();
  await free.getByRole("button", { name: "Add this time" }).click();
  await free.getByLabel("Their words").fill("Thursday morning is free");
  await free.getByRole("button", { name: "Keep their times" }).click();
  await expect(free).toBeHidden();
  await box.getByRole("button", { name: "Times an employer offered" }).click();
  const offered = page.getByRole("form", { name: "Times an employer offered" });
  await offered.getByLabel("Starts").fill(local);
  await offered.getByRole("button", { name: "Add this time" }).click();
  await offered.getByRole("button", { name: "Match with their times" }).click();
  await expect(
    box.getByText(/they are asked which they can do|fits the times they gave|fit the times they gave/),
  ).toBeVisible();
  await box.getByRole("button", { name: "Done" }).click();
  await box.getByRole("button", { name: /Orbit Labs, Product Manager/ }).click();

  const panel = page.getByRole("complementary");
  await panel.getByRole("button", { name: "Book a time" }).click();
  const book = panel.getByRole("form", { name: "Book a time" });
  if (await book.getByLabel("Starts").count()) {
    await book.getByLabel("Starts").fill(local);
    await book.getByRole("button", { name: "Add this time" }).click();
  }
  await book.getByLabel("Where").fill("Video call");
  await book.getByLabel("Its link, subject or id").fill("Interview invitation from Orbit Labs");
  await book.getByLabel("Written on").fill(new Date().toISOString().slice(0, 10));
  await book.getByRole("button", { name: "Book it" }).click();
  await expect(panel.getByText("The calendar entry waits until they confirm the time.")).toBeVisible();
  await expect(panel.getByText("Included in the interview total.")).toBeVisible();
  await expect(panel.getByText(/promised/i)).toHaveCount(0);

  await panel.getByRole("button", { name: "They confirmed the time" }).click();
  await panel.getByLabel("Their words").fill("Yes, Thursday at 11 works");
  await panel.getByRole("button", { name: "Record their confirmation" }).click();
  await expect(panel.getByText(/They confirmed on/)).toBeVisible();

  await panel.getByRole("button", { name: "Prepare them" }).click();
  await expect(
    panel
      .getByRole("region", { name: "Preparation" })
      .getByText(/The posting says/)
      .first(),
  ).toBeVisible();
  const [i] = (await app.call("careers.interviews", { candidate_id: person }, ws)) as { state: string }[];
  expect(i?.state).toBe("confirmed");
});
