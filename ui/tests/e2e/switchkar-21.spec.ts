/** Fictional data and loopback only. The recheck needs a debug CLI with the test clock. */
import { createServer } from "node:http";
import type { Input, OpName, Output } from "../../src/contracts";
import { standInMail } from "./mail-stand-in";
import { candidateRecord, waiting } from "./careers-story";
import { expect, test, type Stage } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

const day = 86_400_000;
const posted = (age: number) => new Date(Date.now() - age * day).toISOString().slice(0, 10);
const posting = {
  company: "Orbit Labs",
  company_domain: "orbitlabs.example",
  city: "Bengaluru",
  title: "Product Manager",
  url: "https://orbitlabs.example/careers/product-manager",
  text: "You will own billing and payments.",
  posted_on: posted(2),
};
const board = "https://job-boards.greenhouse.io/orbitlabs/jobs/4001";

async function desk(app: Stage) {
  const ws = await app.workspace("Fictional job search");
  const call = <N extends OpName>(op: N, input: Input<N>) => app.call(op, input, ws) as Promise<Output<N>>;
  const profile = async (name = "Karan Joshi", phone = "+447700900021", unknown = false) => {
    const { person } = await waiting(
      (op, input) => (unknown && op === "careers.employer_set" ? Promise.resolve() : app.call(op, input, ws)),
      ws,
      "told",
      { name, phone },
    );
    const card = await call("careers.profile_card", { id: person });
    const who = { candidate_id: person };
    expect(
      await call("careers.profile_answer", { ...who, card_id: card.id, answer: "looks right" }),
    ).toMatchObject({ confirmed: true });
    return who;
  };
  return { ws, call, profile };
}

test("AC-021 • three sources, one job, two LinkedIn links and a separate requisition", async ({
  app,
  page,
}) => {
  const { ws, call } = await desk(app);
  const add = (url: string, title = "Senior Product Manager") =>
    call("careers.role_add", { ...posting, title, url });
  const first = await add(
    "https://www.linkedin.com/jobs/view/senior-product-manager-orbit-3912345678?refId=feed",
  );
  const id = first.role!.id;
  expect(first.added).toBe(true);
  for (const result of [
    await add("https://copy.example/jobs/81?utm_source=feed", "Sr. Product Manager"),
    await add(board),
    await add("https://in.linkedin.com/jobs/view/3912345678/"),
  ])
    expect(result).toMatchObject({ added: false, role: { id } });
  expect(await call("careers.roles", { all: true })).toMatchObject([{ id, url: board }]);
  const { sightings } = await call("careers.role", { id });
  expect(sightings).toHaveLength(3);
  expect(sightings.filter((s) => s.posting_url.includes("linkedin.com"))).toHaveLength(1);
  await app.open(page, "/careers/jobs", ws);
  await page.getByRole("button", { name: /Senior Product Manager, Orbit Labs/ }).click();
  await expect(page.getByRole("link", { name: board }).first()).toHaveAttribute("href", board);
  expect((await add(board.replace("4001", "4002"))).role!.id).not.toBe(id);
  expect(await call("careers.roles", {})).toHaveLength(2);
});

// Set the debug knobs only while restarting this worker's own engine.
async function restart(app: Stage, settings: Record<string, string>) {
  await app.kill();
  const old = Object.entries(settings).map(([k]) => [k, process.env[k]] as const);
  try {
    Object.assign(process.env, settings);
    await app.restart();
  } finally {
    for (const [k, v] of old) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
}

test("AC-022 • two 410s close an aged job and only the person shown it gets a notice", async ({ app }) => {
  const { profile, call } = await desk(app);
  const requests: string[] = [];
  const server = createServer((req, res) => {
    requests.push(`${req.method} ${req.url}`);
    res.writeHead(410).end();
  });
  const url = `http://127.0.0.1:${await listenLocal(server, 0)}/jobs/pm`;
  try {
    const seen = await profile();
    const unseen = await profile("Mira Example", "+447700900022");
    const id = (await call("careers.role_add", { ...posting, url })).role!.id;
    await call("careers.match", seen);
    const shown = (await call("careers.shortlist_build", seen)).roles[0]!;
    await call("careers.match", unseen);
    const pending = (await call("careers.shortlist", unseen))[0]!;
    expect([shown.state, pending.state]).toEqual(["shown", "eligible"]);
    const recheck = async (hours: number) => {
      await restart(app, {
        CHAUSAR_CLOCK_SHIFT_MS: String(38 * day + hours * 3_600_000),
        CHAUSAR_CAREERS_BOARDS_AT: new URL(url).origin,
      });
      await call("careers.tick", {});
      return call("careers.roles_recheck", {});
    };
    expect(await recheck(0)).toEqual({ checked: 1, closed: 0 });
    expect(await call("careers.role", { id })).toMatchObject({ state: "stale" });
    expect(await call("careers.roles_recheck", {})).toEqual({ checked: 0, closed: 0 });
    expect(await recheck(2)).toEqual({ checked: 1, closed: 1 });
    expect(requests).toEqual(["HEAD /jobs/pm", "HEAD /jobs/pm"]);
    expect(await call("careers.role", { id })).toMatchObject({ state: "closed" });
    for (const op of [shown, pending]) {
      expect(await call("careers.opportunity", { id: op.id })).toMatchObject({ state: "closed" });
    }
    const notices = (await call("jobs.list", {})).filter(
      (j) => j.kind === "careers.tell" && (j.payload as { kind: string }).kind === "role_closed",
    );
    expect(notices).toMatchObject([{ payload: seen }]);
  } finally {
    await closeLocal(server);
  }
});

test("AC-023 • interest, fit, watch tier and recency determine the shortlist", async ({ app }) => {
  const { profile, call } = await desk(app);
  const who = await profile();
  // The local grader counts confirmed words in the posting, so vary the job descriptions.
  for (const [company, age, text, tier] of [
    ["Picked", 10, "You will lead a product team.", 0],
    ["Recent", 2, "You will own a billing product for three years.", 0],
    ["Older", 8, "You will own a billing product for three years.", 0],
    ["Watched", 5, "You will own a billing product.", 1],
    ["Stretch", 1, "You will lead a product team.", 0],
    ["Priority", 9, "You will own a billing product for three years.", 2],
  ] as const) {
    const domain = company.toLowerCase() + ".example";
    const { role } = await call("careers.role_add", {
      ...posting,
      company,
      company_domain: domain,
      url: `https://${domain}/jobs/1`,
      posted_on: posted(age),
      text,
    });
    if (tier) await call("careers.employer_watch", { ...who, company_id: role!.company_id, tier });
    if (company === "Picked") await call("careers.role_interested", { ...who, role_id: role!.id });
  }
  expect(await call("careers.match", who)).toMatchObject({ graded: 6 });
  const { roles } = await call("careers.shortlist_build", { ...who, count: 6 });
  const member = (await call("careers.page", who)).view.items.filter((i) => i.id.startsWith("role:"));
  expect(member.map((i) => i.id)).toEqual(roles.map((r) => "role:" + r.id));
  expect(roles.map((r) => [r.company, r.grade])).toEqual([
    ["Picked", "stretch"],
    ["Priority", "strong"],
    ["Recent", "strong"],
    ["Older", "strong"],
    ["Watched", "good"],
    ["Stretch", "stretch"],
  ]);
});

for (const unknown of [false, true]) {
  test(
    unknown
      ? "AC-025 • keep researching and ask about employment only once"
      : "AC-024 • exclude the employer and stop a recruiter draft at a subdomain",
    async ({ app }) => {
      const { profile, call } = await desk(app);
      const who = await profile("Karan Joshi", "+447700900024", unknown);
      await call("careers.role_add", posting);
      if (!unknown) {
        const { role } = await call("careers.role_add", {
          ...posting,
          company: "Zenith Corp",
          company_domain: "zenith.example",
          url: "https://zenith.example/jobs/1",
        });
        await expect(call("careers.role_interested", { ...who, role_id: role!.id })).rejects.toThrow(/work/);
      }
      const match = await call("careers.match", who);
      if (!unknown) expect(match.left_out.employer).toBe(1);
      const { roles } = await call("careers.shortlist_build", who);
      expect(roles).toMatchObject([{ company: "Orbit Labs" }]);
      const opportunity_id = roles[0]!.id;
      await call("careers.shortlist_answer", { opportunity_id, answer: "accept" });
      for (const domain of unknown
        ? ["orbitlabs.example", "orbitlabs.example"]
        : ["zenith.example", "hr.zenith.example"]) {
        await expect(
          call("careers.approach_start", {
            opportunity_id,
            email: "recruiter@" + domain,
            emails: [{ subject: "Product role", text: "Could we discuss this role?" }],
          }),
        ).rejects.toThrow(unknown ? /do not know where this candidate works/ : /where you work now/);
      }
      if (unknown) {
        const { questions } = await call("careers.candidate", { id: who.candidate_id });
        expect(questions.filter((q) => q.kind === "employer")).toMatchObject([
          { state: "open", text: expect.stringContaining("Where do you work now?") },
        ]);
        const page = await call("careers.page", who);
        expect(page.view.items.filter((i) => i.title.startsWith("Where do you work now?"))).toHaveLength(1);
        await call("careers.role_add", {
          ...posting,
          company: "Kite",
          company_domain: "kite.example",
          url: "https://kite.example/jobs/2",
        });
        expect(await call("careers.match", who)).toMatchObject({ found: 1, graded: 1 });
      }
    },
  );
}

test("AC-024 • joining an employer stops a previously approved email before delivery", async ({ app }) => {
  const { call, ws, candidate_id, opportunity_id, quote } = await review(app);
  const mail = await standInMail();
  try {
    const { connection_id } = await call("connections.start", {
      connector: "mail",
      config: { plain: true, poll_seconds: 5 },
      values: mail.values("mira@mail.example"),
    });
    const to = await candidateRecord(app.call, ws, candidate_id);
    await call("connections.belongs", { id: connection_id, to });
    const { id } = await call("careers.approach_start", {
      opportunity_id,
      connection_id,
      email: "ravi@orbitlabs.example",
      emails: [{ subject: "Product Manager", text: "Hello Ravi, may we discuss this role?" }],
    });
    const sequence = () => call("outreach.get", { id });
    const first = (await sequence()).steps[0]!;
    const draft = { sequence_id: id, step: first.n, fingerprint: first.fingerprint };
    const question = await call("careers.approach_question", { ...draft, direct: true });
    const shown = Date.now();
    await expect.poll(() => Date.now()).toBeGreaterThan(shown);
    await call("careers.approach_approve", {
      ...draft,
      question_id: question.id,
      ...(await quote("Yes " + question.code)),
    });
    expect((await sequence()).steps[0]!.state).toBe("approved");
    await call("careers.employer_set", {
      candidate_id,
      domains: [{ domain: posting.company_domain, name: posting.company }],
      ...(await quote("I have joined Orbit Labs.")),
    });
    await expect.poll(async () => (await sequence()).state).toBe("stopped");
    expect((await sequence()).steps[0]!.sent_at).toBeNull();
    expect(mail.sent).toHaveLength(0);
  } finally {
    await mail.stop();
  }
});

test("AC-026 • Wrong level persists through refresh and Undo restores the same posting", async ({
  app,
  page,
}) => {
  const { ws, call, profile } = await desk(app);
  const who = await profile();
  const senior = { ...posting, title: "Senior Product Manager" };
  await call("careers.role_add", senior);
  await call("careers.match", who);
  const picked = (await call("careers.shortlist_build", who)).roles[0]!;
  await app.open(page, `/careers/people/${who.candidate_id}`, ws);
  await page.getByRole("button", { name: /Senior Product Manager, Orbit Labs/ }).click();
  const answer = page.getByRole("region", { name: "Their answer" });
  await answer.getByRole("combobox", { name: "They said" }).click();
  await page.getByRole("option", { name: "No", exact: true }).click();
  await answer.getByRole("combobox", { name: "Why not" }).click();
  await page.getByRole("option", { name: "Wrong level" }).click();
  await answer.getByLabel("Their words").fill("Too senior for me");
  await answer.getByRole("button", { name: "Keep their answer" }).click();
  const undo = page.getByRole("button", { name: "Undo their answer" });
  await expect(undo).toBeVisible();
  await call("careers.role_add", { ...senior, url: senior.url + "?utm_source=again" });
  await call("careers.role_add", {
    ...senior,
    company: "Kite",
    company_domain: "kite.example",
    url: "https://kite.example/jobs/2",
  });
  for (let i = 0; i < 2; i++) {
    expect(await call("careers.match", who)).toMatchObject({ found: 0, left_out: { level: 2 } });
    expect(await call("careers.shortlist", { ...who, all: true })).toMatchObject([
      { id: picked.id, posting_key: picked.posting_key, state: "declined", decline_reason: "wrong_level" },
    ]);
    await expect(call("careers.shortlist_build", who)).rejects.toThrow(/no suitable roles/);
  }
  await undo.click();
  await expect(answer).toBeVisible();
  expect(await call("careers.shortlist", who)).toMatchObject([
    { id: picked.id, posting_key: picked.posting_key, state: "shown", decline_reason: null },
  ]);
  expect(await call("careers.match", who)).toMatchObject({ found: 1 });
});

async function review(app: Stage, url = posting.url) {
  const { ws, call } = await desk(app);
  const {
    person,
    role,
    app: a,
  } = await waiting(
    (op, input) => {
      if (op === "careers.role_add") return app.call(op, { ...(input as object), url }, ws);
      const doc = input as Input<"careers.document_draft">;
      if (op === "careers.document_draft" && doc.kind === "cover_letter") {
        return app.call(
          op,
          { ...doc, lines: [{ kind: "plain", text: "Dear hiring team," }, ...doc.lines!] },
          ws,
        );
      }
      return app.call(op, input, ws);
    },
    ws,
    "ready",
    { name: "Mira Example", phone: "+447700900027" },
  );
  const id = a.id;
  const get = () => call("careers.application", { id });
  const quote = async (text: string) => {
    const statement = await call("careers.statement_add", { candidate_id: person, kind: "call", text });
    return { statement_id: statement.id, quote: text };
  };
  const approve = async () =>
    call("careers.application_approve", { id, fingerprint: a.fingerprint, ...(await quote("Yes")) });
  return { ws, call, get, approve, quote, id, opportunity_id: role, candidate_id: person };
}

test("AC-027 • a new file hash or changed CV cannot use the previous review", async ({ app }) => {
  const { call, get, approve, id, candidate_id, opportunity_id } = await review(app);
  const { pack, fingerprint } = await get();
  const cv = pack.cv!;
  expect(cv).toMatchObject({ version: 1, file_sha: expect.stringMatching(/^[0-9a-f]{64}$/) });
  const original = await call("careers.document", { id: cv.document_id });
  expect(original).toMatchObject({
    candidate_id,
    opportunity_id,
    fingerprint: cv.fingerprint,
    file_sha: cv.file_sha,
  });
  const draft = (text: string) =>
    call("careers.document_draft", {
      candidate_id,
      opportunity_id,
      kind: "cv",
      lines: [{ ...original.lines[0]!, text }],
    });
  const bad = await draft("Led 40 engineers at Orbit Labs");
  expect(bad).toMatchObject({
    state: "rejected",
    problems: [{ line: 1, why: expect.stringContaining("40") }],
  });
  await expect(call("careers.application_prepare", { opportunity_id, cv_id: bad.id })).rejects.toThrow(
    /without confirmed evidence/,
  );
  await call("careers.role_add", {
    ...posting,
    company: "Kite",
    company_domain: "kite.example",
    url: "https://kite.example/jobs/2",
  });
  await call("careers.match", { candidate_id });
  const another = (await call("careers.shortlist_build", { candidate_id })).roles[0]!;
  expect(another.company).toBe("Kite");
  await call("careers.shortlist_answer", { opportunity_id: another.id, answer: "accept" });
  await expect(
    call("careers.application_prepare", { opportunity_id: another.id, cv_id: cv.document_id }),
  ).rejects.toThrow(/not written for this role/);
  const otherFormat = await call("careers.document_file", { id: cv.document_id, format: "md" });
  expect(otherFormat.file_sha).not.toEqual(cv.file_sha);
  await expect(approve()).rejects.toThrow(/document in this application changed/);
  const updated = await call("careers.application_prepare", {
    opportunity_id,
    cv_id: cv.document_id,
    letter_id: pack.letter!.document_id,
    checklist: pack.checklist,
  });
  expect(updated.fingerprint).not.toBe(fingerprint);
  await expect(approve()).rejects.toThrow(/application changed/);
  expect(await call("careers.application_approve", { id, fingerprint: updated.fingerprint })).toMatchObject({
    approved: updated.fingerprint,
    pack: { cv: { file_sha: otherFormat.file_sha } },
  });
  const next = await draft("Managed billing at Orbit Labs for 3 years");
  expect(next.state).toBe("ready");
  expect(next.version).toBeGreaterThan(cv.version);
  expect((await get()).approved).toBeNull();
  const replacement = await call("careers.document_file", { id: next.id, format: "md" });
  const revised = await call("careers.application_prepare", { opportunity_id, cv_id: replacement.id });
  expect(revised).toMatchObject({
    id,
    state: "ready",
    approved: null,
    pack: { cv: { version: next.version, file_sha: replacement.file_sha } },
  });
  await expect(call("careers.application_approve", { id, fingerprint: updated.fingerprint })).rejects.toThrow(
    /application changed/,
  );
  expect((await get()).approved).toBeNull();
});

test("AC-028 • return the promise line to the author and refuse a file", async ({ app }) => {
  const { profile, call } = await desk(app);
  const who = await profile();
  const [evidence] = await call("careers.evidence", { id: who.candidate_id });
  const promise = "I guarantee I will deliver 100% results";
  const letter = await call("careers.document_draft", {
    ...who,
    kind: "cover_letter",
    lines: [
      { kind: "claim", text: evidence!.text, evidence_ids: [evidence!.id] },
      { kind: "plain", text: promise },
    ],
  });
  expect(letter).toMatchObject({
    state: "rejected",
    problems: [{ line: 2, text: promise, why: expect.stringMatching(/promises a result/) }],
  });
  await expect(call("careers.document_file", { id: letter.id })).rejects.toThrow(/no file is made/);
  expect((await call("careers.terms", {})).find((t) => t.term === "guarantee")?.is_set).toBe(false);
});

test("AC-029 • the apply item retains the reviewed cover note and only a report changes status", async ({
  app,
  page,
}) => {
  const { call, get, id, candidate_id } = await review(app);
  const items = async () =>
    (await call("careers.page", { candidate_id })).view.items.filter((i) => i.id === "application:" + id);
  const letter = await call("careers.document", { id: (await get()).pack.letter!.document_id });
  const note = letter.lines[0]!.text;
  expect((await items())[0]!.detail).toContain(note);
  const { url } = await call("careers.page_link", { candidate_id });
  await page.goto(app.url + new URL(url, app.url).pathname);
  await expect(page.getByText(note, { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Approve exactly this" }).click();
  const apply = page.getByRole("region", { name: /^Apply:/ });
  await expect(apply.getByRole("link", { name: "Open the job advert" })).toHaveAttribute("href", posting.url);
  await expect(apply).toContainText("Notice period: 60 days");
  const visible = await apply.innerText();
  expect(await get()).toMatchObject({
    route: "candidate_applies",
    state: "handed_over",
    reported_at: null,
    submitted_at: null,
  });
  const handoff = await items();
  expect(handoff).toMatchObject([{ title: expect.stringMatching(/^Apply:/), link: posting.url }]);
  expect(handoff[0]!.detail).toContain("Notice period: 60 days");
  await apply.getByRole("button", { name: "I applied" }).click();
  await expect(page.getByText(/We have not checked with the employer/)).toBeVisible();
  expect(await get()).toMatchObject({
    state: "reported",
    reported_at: expect.any(Number),
    submitted_at: null,
    reference: null,
    receipt_id: null,
  });
  expect((await items())[0]!.detail.join(" ")).toContain("We have not checked with the employer");
  expect(await call("careers.numbers", {})).toMatchObject({
    applications_confirmed: 0,
    applications_reported: 1,
  });
  expect((await call("receipts.list", {})).filter((r) => r.tool === "careers.application_submit")).toEqual(
    [],
  );
  expect(visible).toContain(note);
});

test("AC-030 • permission for a different board cannot authorize this application", async ({ app }) => {
  const { call, approve, get, id } = await review(app, board);
  await call("careers.site_allow", { url: board.replace("orbitlabs", "kite"), allowed: true });
  const { fingerprint } = await approve();
  const name = "careers.application_submit";
  const input = { id, fingerprint };
  await expect(call(name, input)).rejects.toThrow(/not allowed applications.*orbitlabs/);
  const prompt = "Try the reviewed application on the fictional board";
  let result: unknown;
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name, input } }),
      (out) => {
        result = out[0];
        return { text: "Finished checking the portal." };
      },
    ],
  });
  const { run_id } = await call("agents.ask", { prompt, tools: [name] });
  expect(JSON.stringify(result)).toMatch(/not allowed applications.*orbitlabs/);
  const { conversation_id } = await call("runs.get", { id: run_id });
  const messages = await call("messages.list", { conversation_id });
  const log = messages
    .filter((m) => m.run_id === run_id)
    .flatMap((m) => m.parts)
    .filter((part) => part.type === "tool" && part.name === name);
  expect(log).toMatchObject([{ state: "failed" }]);
  expect(JSON.stringify(log)).toMatch(/not allowed applications.*orbitlabs/);
  expect(await get()).toMatchObject({ state: "handed_over", submitted_at: null, receipt_id: null });
  expect((await call("receipts.list", {})).filter((r) => r.tool === name)).toEqual([]);
});

test("AC-029 • a changed letter file stops both the member handoff and an old answer", async ({
  app,
  page: owner,
  browser,
}) => {
  const { ws, call, get, id, candidate_id } = await review(app);
  const { url } = await call("careers.page_link", { candidate_id });
  const member = app.url + new URL(url, app.url).pathname;
  const page = await browser.newPage({ locale: "hi-IN" });
  try {
    await page.goto(member);
    await expect(page.getByText("Notice period: 60 days", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "इसी संस्करण को मंज़ूरी दें" }).click();
    const apply = page.getByRole("region", { name: /^आवेदन करें:/ });
    await expect(apply).toContainText("आपका कवर लेटर");
    await expect(apply).toContainText("Dear hiring team,");
    const pack = await get();
    expect(pack.approved).toBe(pack.fingerprint);
    await app.open(owner, `/careers?panel=job-application:${id}`, ws);
    const panel = owner.getByRole("complementary");
    await expect(panel).toContainText("The approved cover letter is on their private page.");
    const letter = pack.pack.letter!;
    const changed = await call("careers.document_file", { id: letter.document_id, format: "md" });
    expect(changed.file_sha).not.toEqual(letter.file_sha);
    await owner.reload();
    await expect(panel).toContainText("This version is unavailable on their private page.");
    await expect(panel.getByRole("button", { name: "Record that they applied" })).toHaveCount(0);
    await expect(panel.getByText("Dear hiring team,", { exact: true })).toHaveCount(0);
    await apply.getByRole("button", { name: "मैंने आवेदन कर दिया" }).click();
    await expect(page.getByText("आवेदन बदल गया है। आपका जवाब दर्ज नहीं हुआ।")).toBeVisible();
    await page.goto(member);
    await expect(page.getByText(/इस आवेदन का इस्तेमाल करने से पहले/)).toBeVisible();
    await expect(page.getByText("Dear hiring team,", { exact: true })).toHaveCount(0);
    await expect(apply).toHaveCount(0);
    expect(await get()).toMatchObject({ reported_at: null, submitted_at: null, receipt_id: null });
  } finally {
    await page.close();
  }
});
