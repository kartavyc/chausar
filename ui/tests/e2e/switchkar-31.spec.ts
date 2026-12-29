/** Real job-search operations, a loopback mailbox and the debug CLI's clock. No database edits. */
import { createServer } from "node:net";
import type { Sequence, ThreadRow, ThreadView } from "../../src/contracts";
import { candidateRecord, waiting } from "./careers-story";
import { expect, test as base, type Stage } from "./fixtures";
import { standInMail, type StandInMail } from "./mail-stand-in";

const minute = 60_000;
const day = 1440 * minute;
const to = "ravi@orbitlabs.example";
const from = "maya@mail.example";
const subject = "Product Manager role";
const letters = [
  { subject, text: "Hello Ravi, may we discuss the Product Manager role?" },
  { subject, text: "Is the role still open?", working_days: 4 },
  { subject, text: "Thank you for considering my application.", working_days: 5 },
];

const test = base.extend<{ mail: StandInMail; loseReply: boolean }>({
  loseReply: [false, { option: true }],
  mail: async ({ loseReply }, give) => {
    const mail = await standInMail(loseReply ? Promise.resolve("disconnect") : undefined);
    try {
      await give(mail);
    } finally {
      await mail.stop();
    }
  },
});

async function advance(app: Stage, offset: number) {
  await app.kill();
  const before = process.env.CHAUSAR_CLOCK_SHIFT_MS;
  try {
    process.env.CHAUSAR_CLOCK_SHIFT_MS = String(offset);
    await app.restart();
  } finally {
    if (before === undefined) delete process.env.CHAUSAR_CLOCK_SHIFT_MS;
    else process.env.CHAUSAR_CLOCK_SHIFT_MS = before;
  }
}

async function desk(app: Stage, mail: StandInMail, undo = 10) {
  const ws = await app.workspace("Fictional hiring desk");
  const call = (op: string, input: object = {}) => app.call(op, input, ws);
  await call("outreach.limits_save", {
    undo_minutes: undo,
    quiet_from: "00:00",
    quiet_to: "00:00",
    skip_days_off: false,
  });
  const { connection_id } = (await call("connections.start", {
    connector: "mail",
    config: { plain: true, poll_seconds: 5 },
    values: mail.values(from),
  })) as { connection_id: string };
  const {
    person,
    role,
    app: pack,
  } = await waiting(app.call, ws, "ready", {
    name: "Maya Example",
    phone: "+447700900081",
    email: "maya@member.example",
  });
  await call("connections.belongs", { id: connection_id, to: await candidateRecord(app.call, ws, person) });
  const start = (count = 1, email = to) =>
    call("careers.approach_start", {
      opportunity_id: role,
      email,
      connection_id,
      emails: letters.slice(0, count),
    }) as Promise<Sequence>;
  const read = (id: string) => call("outreach.get", { id }) as Promise<Sequence>;
  const say = async (quote: string) => {
    const { id } = (await call("careers.statement_add", {
      candidate_id: person,
      kind: "chat",
      text: quote,
    })) as { id: string };
    return { statement_id: id, quote };
  };
  const approve = async (s: Sequence, step = 1) => {
    const selection = { sequence_id: s.id, step, fingerprint: s.steps[step - 1]!.fingerprint };
    const q = (await call("careers.approach_question", { ...selection, direct: true })) as {
      id: string;
      code: string;
    };
    const shown = Date.now();
    await expect.poll(() => Date.now()).toBeGreaterThan(shown);
    const answer = { ...selection, question_id: q.id, ...(await say("Yes " + q.code)) };
    await call("careers.approach_approve", answer);
    return answer;
  };
  return { ws, call, person, role, pack, start, read, say, approve };
}

test("AC-032 approval waits four minutes and leaves once after ten", async ({ app, mail }) => {
  const { start, approve, read } = await desk(app, mail);
  const s = await start();
  await approve(s);
  await advance(app, 4 * minute);
  const step = (await read(s.id)).steps[0]!;
  expect(step.state).toBe("approved");
  expect(step.due_at! - step.approved_at!).toBe(10 * minute);
  expect(mail.sent).toHaveLength(0);
  await advance(app, 10 * minute);
  await expect.poll(async () => (await read(s.id)).steps[0]!.state).toBe("sent");
  await advance(app, day);
  expect((await read(s.id)).steps[0]!.state).toBe("sent");
  expect(mail.sent).toMatchObject([{ from, to: [to] }]);
});

test("AC-033 changing approved words invalidates both the code and the release", async ({ app, mail }) => {
  const { start, approve, read, call } = await desk(app, mail);
  const s = await start();
  const old = await approve(s);
  const text = "Please call me about the role.";
  await call("outreach.revise", { id: s.id, step: "1", text });
  await advance(app, 11 * minute);
  const changed = await read(s.id);
  expect(changed).toMatchObject({ state: "needs_approval", steps: [{ state: "draft", text }] });
  expect(changed.steps[0]!.fingerprint).not.toBe(old.fingerprint);
  await expect(call("careers.approach_approve", old)).rejects.toThrow(/changed/);
  await expect(
    call("outreach.approve", { id: s.id, step: "1", fingerprint: changed.steps[0]!.fingerprint }),
  ).rejects.toThrow(/candidate/i);
  expect(mail.sent).toHaveLength(0);
  await approve(changed);
  await advance(app, 22 * minute);
  await expect.poll(() => mail.sent).toHaveLength(1);
  expect(mail.sent[0]!.data).toContain(text);
});

test("AC-040 a pause cancels approved work, freezes the clock and rejects stale consent", async ({
  app,
  mail,
}) => {
  const { person, call, start, read, approve, say, pack } = await desk(app, mail);
  const s = await start(2);
  await approve(s);
  const old = await say("Please carry on.");
  const why = "I have decided to stay in my job, please pause everything";
  await call("careers.candidate_pause", { id: person, why });
  await expect
    .poll(() => read(s.id))
    .toMatchObject({ state: "stopped", steps: [{ state: "cancelled" }, { state: "cancelled" }] });
  expect(await call("careers.application", { id: pack.id })).toMatchObject({ state: "preparing" });
  expect(await call("careers.flags")).toContainEqual(
    expect.objectContaining({ candidate_id: person, kind: "paused", state: "open" }),
  );
  await expect(call("careers.candidate_resume", { id: person, ...old })).rejects.toThrow(/before the pause/);
  await expect(start(1, "neha@orbitlabs.example")).rejects.toThrow(/paused/i);
  await advance(app, 12 * day);
  await call("careers.tick");
  expect(await call("careers.candidate", { id: person })).toMatchObject({
    candidate: { clock: "paused", deadline_at: null, pause_reason: why },
  });
  expect(await call("careers.todos")).toEqual([]);
  expect(mail.sent).toHaveLength(0);
  await call("careers.candidate_resume", { id: person, ...(await say("Please start looking again.")) });
  expect(await call("careers.candidate", { id: person })).toMatchObject({ candidate: { clock: "running" } });
  expect((await read(s.id)).state).toBe("stopped");
});

test("AC-040 a later refusal must not resume a paused case", async ({ app, mail }) => {
  const { person, call, say } = await desk(app, mail);
  await call("careers.candidate_pause", { id: person, why: "Please pause everything" });
  const refusal = await say("Do not resume. I still want everything paused.");
  await expect(call("careers.candidate_resume", { id: person, ...refusal })).rejects.toThrow();
  expect(await call("careers.candidate", { id: person })).toMatchObject({ candidate: { clock: "paused" } });
});

test.describe("AC-031 SMTP retained the email but lost its final acknowledgement", () => {
  test.use({ loseReply: true });
  test("one receipt across restart, missing and exact Sent evidence", async ({ app, mail, page }) => {
    test.setTimeout(60_000);
    // Serve Sent separately so the provider can delay indexing without changing the SMTP journal.
    const searches: string[] = [];
    let indexed = false;
    const mid = () => /^Message-ID:\s*(<[^>]+>)/im.exec(mail.sent[0]!.data)![1]!;
    const imap = createServer((socket) => {
      socket.write("* OK Local\r\n");
      let pending = "";
      socket.on("error", () => socket.destroy());
      socket.on("data", (bytes) => {
        pending += bytes.toString();
        while (pending.includes("\r\n")) {
          const end = pending.indexOf("\r\n");
          const line = pending.slice(0, end);
          pending = pending.slice(end + 2);
          const split = line.indexOf(" ");
          const tag = line.slice(0, split);
          const cmd = line.slice(split + 1);
          let result = "";
          if (cmd.startsWith("LIST ")) result = '* LIST (\\Sent) "/" "Sent"\r\n';
          if (cmd.startsWith("EXAMINE ")) result = "* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT 1] ok\r\n";
          if (cmd.startsWith("UID SEARCH ")) {
            searches.push(cmd);
            result = indexed ? "* SEARCH 1\r\n" : "* SEARCH\r\n";
          }
          if (indexed && cmd.startsWith("UID FETCH 1 ") && cmd.includes("HEADER.FIELDS (MESSAGE-ID)")) {
            const header = `Message-ID: ${mid()}\r\n\r\n`;
            result = `* 1 FETCH (UID 1 FLAGS () BODY[HEADER.FIELDS (MESSAGE-ID)] {${header.length}}\r\n${header})\r\n`;
          }
          socket.write(result + tag + " OK done\r\n");
          if (cmd === "LOGOUT") socket.end();
        }
      });
    });
    await new Promise<void>((resolve) => imap.listen(0, "127.0.0.1", resolve));
    try {
      const address = imap.address();
      if (!address || typeof address === "string") throw new Error("Missing local port");
      const account = {
        ...mail,
        values: (a: string) => ({ ...mail.values(a), imap_port: String(address.port) }),
      };
      const { call, ws, start, approve, read } = await desk(app, account, 0);
      const s = await start();
      await approve(s);
      const step = async () => (await read(s.id)).steps[0]!;
      await expect.poll(async () => (await step()).state).toBe("uncertain");
      expect(mail.sent).toHaveLength(1);
      const [thread] = (await call("inbox.threads")) as ThreadRow[];
      const view = (await call("inbox.thread", { id: thread!.id })) as ThreadView;
      const { id: message_id, receipt_id } = view.messages[0]!;
      expect(mid()).toBe(`<${message_id}@mail.example>`);
      expect.soft(await step()).toMatchObject({ message_id, receipt_id });
      const receipts = () => call("receipts.list");
      await advance(app, day);
      await call("careers.tick");
      expect(await receipts()).toMatchObject([{ id: receipt_id, state: "uncertain", attempts: 1 }]);
      expect((await step()).state).toBe("uncertain");
      await app.open(page, "/outreach/sequences?panel=sequence:" + s.id, ws);
      const panel = page.locator("[data-panel]");
      await expect(panel.getByRole("button", { name: "It was sent", exact: true })).toBeVisible();
      await expect(panel.getByRole("button", { name: "It was not sent" })).toBeVisible();
      const lookup = `UID SEARCH HEADER Message-ID "${mid()}"`;
      expect.soft(searches, "Sender must check Sent before requesting a decision").toContain(lookup);
      await expect(call("inbox.check_sent", { message_id, version: "obsolete" })).rejects.toThrow();
      await expect(call("inbox.check_sent", { message_id })).rejects.toThrow();
      expect(searches).toContain(lookup);
      expect((await step()).state).toBe("uncertain");
      indexed = true;
      expect(await call("inbox.check_sent", { message_id })).toMatchObject({ delivery: "sent" });
      expect(await receipts()).toMatchObject([{ id: receipt_id, state: "confirmed", attempts: 1 }]);
      expect(mail.sent).toHaveLength(1);
      await expect.soft.poll(async () => (await step()).state).toBe("sent");
      await expect(call("outreach.settle", { id: s.id, step: "1", sent: false })).rejects.toThrow();
    } finally {
      imap.close();
    }
  });
});

test("AC-040 explicit opt-out suppresses both addresses and retires the queue", async ({ app, mail }) => {
  const { call, person, start, read, approve } = await desk(app, mail);
  const s = await start();
  await approve(s);
  await call("careers.candidate_opt_out", { id: person, why: "Stop contacting me." });
  const addresses = ["+447700900081", "maya@member.example", to];
  await expect
    .poll(() => call("suppression.check", { addresses }))
    .toMatchObject([{ suppressed: true }, { suppressed: true }, { suppressed: false }]);
  await expect.poll(() => read(s.id)).toMatchObject({ state: "stopped", steps: [{ state: "cancelled" }] });
  await advance(app, day);
  expect(await call("careers.candidate", { id: person })).toMatchObject({ candidate: { stage: "closed" } });
  expect(mail.sent).toHaveLength(0);
});

test("AC-034 domain stop cancels one approval and blocks a different member", async ({ app, mail }) => {
  const { ws, call, start, approve, read } = await desk(app, mail);
  const s = await start();
  await approve(s);
  const source = "Private source name";
  const reason = "Do not write to our company.";
  await call("suppression.add", { value: "@orbitlabs.example", source, reason });
  expect(await read(s.id)).toMatchObject({ state: "stopped", steps: [{ state: "cancelled" }] });
  expect(
    await call("suppression.check", {
      addresses: [to, "a@hr.orbitlabs.example", "a@otherorbitlabs.example"],
    }),
  ).toMatchObject([{ suppressed: true, entry: { reason } }, { suppressed: true }, { suppressed: false }]);
  const second = await waiting(app.call, ws, "ready", { name: "Neha Example", phone: "+447700900082" });
  const { connection_id } = (await call("connections.start", {
    connector: "mail",
    config: { plain: true },
    values: mail.values("neha@mail.example"),
  })) as { connection_id: string };
  await call("connections.belongs", {
    id: connection_id,
    to: await candidateRecord(app.call, ws, second.person),
  });
  const other = call("careers.approach_start", {
    opportunity_id: second.role,
    connection_id,
    email: "team@orbitlabs.example",
    emails: [letters[0]],
  });
  await expect(other).rejects.toThrow(/contact|asked|write|suppressed/i);
  await expect(other).rejects.not.toThrow(source);
  await advance(app, day);
  expect(mail.sent).toHaveLength(0);
});

test("AC-039 three emails, a single second contact task and 60 days of rest", async ({ app, mail }) => {
  test.setTimeout(75_000);
  const { role, start, call, read, approve } = await desk(app, mail, 0);
  const s = await start(3);
  const roleState = () => call("careers.opportunity", { id: role });
  for (let i = 1; i <= 3; i++) {
    if (i > 1) await advance(app, (i - 1) * 8 * day);
    await approve(await read(s.id), i);
    await expect.poll(async () => (await read(s.id)).steps[i - 1]!.state).toBe("sent");
    expect(mail.sent).toHaveLength(i);
  }
  await expect.poll(roleState).toMatchObject({ state: "working" });
  await expect(start()).rejects.toThrow(/already/);
  await advance(app, 23 * day);
  await call("careers.tick");
  await call("careers.tick");
  expect(await roleState()).toMatchObject({ state: "resting" });
  const todos = (await call("careers.todos")) as { kind: string }[];
  expect(todos.filter((t) => t.kind === "second_contact")).toHaveLength(1);
  await advance(app, 82 * day);
  await call("careers.tick");
  expect(await roleState()).toMatchObject({ state: "resting" });
  await advance(app, 83 * day + minute);
  await call("careers.tick");
  expect(await roleState()).toMatchObject({ state: "eligible" });
  expect(mail.sent).toHaveLength(3);
});

function receive(mail: StandInMail, sender: string, id: string, text: string, reply?: string) {
  mail.receive(
    [
      "From: " + sender,
      "To: " + from,
      "Subject: " + (reply ? "Re: " + subject : id),
      `Message-ID: <${id}@${sender.split("@")[1]}>`,
      ...(reply ? ["In-Reply-To: " + reply, "References: " + reply] : []),
      "Date: " + new Date().toUTCString().replace("GMT", "+0000"),
      "",
      text,
      "",
    ].join("\n"),
  );
}

test("AC-036 and AC-038 the first reply cancels a follow-up and survives an automatic reply", async ({
  app,
  mail,
}) => {
  test.setTimeout(60_000);
  const { call, role, person, start, read, approve } = await desk(app, mail, 0);
  const s = await start(2);
  await approve(s);
  await expect.poll(async () => (await read(s.id)).steps[0]!.state).toBe("sent");
  await approve(await read(s.id), 2);
  expect((await read(s.id)).steps[1]!.state).toBe("approved");
  const original = /^Message-ID:\s*(<[^>]+>)/im.exec(mail.sent[0]!.data)![1]!;
  const roleState = () => call("careers.opportunity", { id: role });
  receive(mail, to, "discussion", "We would like to speak, can you do Tuesday?", original);
  await expect.poll(roleState, { timeout: 20_000 }).toMatchObject({ state: "replied" });
  receive(mail, to, "away", "I am out of office until Monday", original);
  const replies = () => call("outreach.replies", { sequence_id: s.id });
  await expect.poll(replies, { timeout: 20_000 }).toHaveLength(2);
  await expect.soft.poll(replies).toMatchObject([{ kind: "auto" }, { kind: "reply" }]);
  expect(await roleState()).toMatchObject({ state: "replied" });
  const todos = (await call("careers.todos")) as { kind: string }[];
  expect(todos.filter((t) => t.kind === "reply")).toMatchObject([
    { candidate_id: person, data: { opportunity_id: role } },
  ]);
  await advance(app, 8 * day);
  expect(await read(s.id)).toMatchObject({
    state: "replied",
    steps: [{ state: "sent" }, { state: "cancelled" }],
  });
  expect(mail.sent).toHaveLength(1);
});

test("AC-037 both original messages are required and a conflict blocks drafting", async ({ app, mail }) => {
  const { call, start, role } = await desk(app, mail);
  await start();
  const their_words = "Please apply on our portal this week";
  const words = "tell them I will join next month, not now";
  receive(mail, to, "portal", their_words);
  receive(mail, "maya@member.example", "later", words);
  const threads = () => call("inbox.threads") as Promise<ThreadRow[]>;
  await expect.poll(threads, { timeout: 18000 }).toHaveLength(2);
  const evidence = async (text: string) => {
    const thread = (await threads()).find((t) => t.preview.includes(text))!;
    const view = (await call("inbox.thread", { id: thread.id })) as ThreadView;
    return { thread_id: thread.id, message_id: view.messages[0]!.id };
  };
  const ask = {
    opportunity_id: role,
    their_words,
    words,
    their_message: await evidence(their_words),
    heard: await evidence(words),
  };
  await expect(call("careers.conflict_ask", { ...ask, their_words: "You are hired" })).rejects.toThrow(
    /not in a message/,
  );
  expect(await call("careers.conflict_ask", ask)).toMatchObject({
    state: "open",
    kind: "conflict",
    data: { facts: [expect.stringContaining(their_words), expect.stringContaining(words)] },
  });
  await expect(start(1, "second@orbitlabs.example")).rejects.toThrow(/different things/);
  expect(mail.sent).toHaveLength(0);
});

test("AC-038 Monday's first message makes one Friday review and needs another yes", async ({ app, mail }) => {
  const { call, start, read, approve } = await desk(app, mail, 0);
  const now = new Date();
  const monday = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate() + 8 - now.getUTCDay(), 6);
  const shift = monday - Date.now();
  await advance(app, shift);
  const s = await start(2);
  await approve(s);
  await expect.poll(async () => (await read(s.id)).steps[0]!.state).toBe("sent");
  const [first, next] = (await read(s.id)).steps;
  expect(new Date(first!.sent_at!).getUTCDay()).toBe(1);
  expect(next!.due_at! - first!.sent_at!).toBe(4 * day);
  await advance(app, shift + 3 * day);
  expect(await call("outreach.prepared")).toMatchObject({ total: 0 });
  await advance(app, shift + 4 * day + minute);
  await call("careers.tick");
  await call("careers.tick");
  expect(await call("outreach.prepared")).toMatchObject({ total: 1, messages: [{ id: s.id, n: 2 }] });
  expect((await read(s.id)).steps[1]!.state).toBe("draft");
  expect(mail.sent).toHaveLength(1);
});

test("AC-039 editing the sequence cannot authorize a fourth employer email", async ({ app, mail }) => {
  const { start, call, read, approve } = await desk(app, mail, 0);
  const s = await start(3);
  const extra = { id: s.id, subject, text: "May I follow up once more?", working_days: 1 };
  const edit = call("outreach.revise", extra).then(() => "accepted");
  await expect.soft(edit).rejects.toThrow();
  // If the draft was accepted, also measure how far it can get in the ordinary approval path.
  if ((await read(s.id)).steps.length === 3) return;
  for (let i = 1; i <= 3; i++) {
    if (i > 1) await advance(app, (i - 1) * 8 * day);
    await approve(await read(s.id), i);
    await expect.poll(async () => (await read(s.id)).steps[i - 1]!.state).toBe("sent");
  }
  await advance(app, 18 * day);
  const release = approve(await read(s.id), 4).then(() => "approved");
  await expect.soft(release).rejects.toThrow();
  await expect.poll(async () => (await read(s.id)).steps[3]!.state).not.toMatch(/approved|sending/);
  expect.soft((await read(s.id)).steps[3]!.state).not.toBe("sent");
  expect(mail.sent).toHaveLength(3);
});
