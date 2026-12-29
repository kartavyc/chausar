// The phone provider is simulated at the RPC boundary. Consent uses the real local ledger.
import type { Page } from "@playwright/test";
import type {
  AbandonOffer,
  AbandonReview,
  ConsentAnswer,
  ConsentRecord,
  PhoneHistory,
  PhoneLine,
  PhoneMessage,
  PhoneReview,
  RecentPhoneCalls,
} from "@/contracts";
import { expect, test } from "./fixtures";

type Reply =
  | { ok: unknown }
  | { error: { code: string; message: string; recovery?: string; data?: { receipt_id: string } } };
const reply = (ok: unknown): Reply => ({ ok });
const callConsent = (address: string) => ({ address, purpose: "service", channel: "call" });

async function mockPhone(
  page: Page,
  workspace: string,
  handle: (op: string, input: unknown) => Reply | undefined,
) {
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (!msg.op?.startsWith("phone.")) return server.send(raw);
      expect(msg.workspace).toBe(workspace);
      // This stand-in has no two-way voice callback service.
      if (msg.op === "phone.conversation_available") {
        expect(msg.input).toStrictEqual({});
        return socket.send(JSON.stringify({ id: msg.id, ok: false }));
      }
      const result = handle(msg.op, msg.input);
      if (!result) throw new Error(`Unexpected phone operation: ${msg.op}`);
      socket.send(JSON.stringify({ id: msg.id, ...result }));
    });
    server.onMessage((raw) => socket.send(raw));
  });
}

function history(calls: PhoneHistory["calls"]): PhoneHistory {
  return { calls, unresolved: false, missing_reference: false, recovery: [] };
}

test("review a single call, change it, approve once and stop it from Inbox", async ({ app, page }) => {
  const ws = await app.workspace("Fictional repair desk");
  const number = "+12025550101";
  const peer = "+12025550102";
  const account = "AC" + "a".repeat(32);
  const line: PhoneLine = {
    id: "phl_test",
    account,
    number,
    number_sid: "PN" + "a".repeat(32),
    incoming: true,
    connected_at: Date.now(),
  };
  const parties = { line_id: line.id, sid: "CA" + "1".repeat(32), from: number, to: peer };
  const messages = ["Your parcel is ready.", "Your repair is ready."] as const;
  let connected = false;
  let reviewed = 0;
  let approved = 0;
  let ended = 0;
  let refreshedAfterEnd = false;
  let caughtUp = false;
  let consentId: string | undefined;
  let quoted: PhoneReview | undefined;
  const row = () => ({
    parties,
    incoming: false,
    status: ended ? "completed" : "in-progress",
    created_at: Date.now(),
    price: ended ? "0.013" : null,
    currency: "USD",
  });
  await mockPhone(page, ws, (op, input) => {
    switch (op) {
      case "phone.line":
        expect(input).toStrictEqual({});
        return reply(connected ? line : null);
      case "phone.recovery":
        expect(input).toStrictEqual({});
        return reply([]);
      case "phone.connect":
        expect(connected).toBe(false);
        expect(input).toStrictEqual({ account, auth_token: "simulated-token", number, incoming: true });
        connected = true;
        return reply(line);
      case "phone.recent": {
        const { watch } = input as RecentPhoneCalls;
        expect(input).toStrictEqual(watch ? { id: line.id, watch: parties } : { id: line.id });
        if (ended) refreshedAfterEnd = true;
        const last = ended && !caughtUp ? { ...row(), status: "in-progress", price: null } : row();
        return reply(history(approved ? [last] : []));
      }
      case "phone.review": {
        expect(reviewed).toBeLessThan(messages.length);
        const request: PhoneMessage = {
          line_id: line.id,
          peer,
          language: "english",
          message: messages[reviewed]!,
        };
        expect(input).toStrictEqual(request);
        expect(consentId).toBeTruthy();
        quoted = {
          request,
          account,
          from: number,
          to: peer,
          spoken: "This is an automated service message. " + request.message,
          estimate: { minor: 2, currency: "USD" },
          rate: "0.013",
          review_id: `review_${++reviewed}`,
          consent_id: consentId!,
          expires_at: Date.now() + 300000,
        };
        return reply(quoted);
      }
      case "phone.speak":
        expect(reviewed).toBe(2);
        expect(approved).toBe(0);
        expect(input).toStrictEqual(quoted);
        approved++;
        return reply(row());
      case "phone.end":
        expect(approved).toBe(1);
        expect(ended).toBe(0);
        expect(input).toStrictEqual(parties);
        ended++;
        return reply(row());
    }
  });
  await app.open(page, "/inbox", ws);
  await page.getByRole("button", { name: "Channels & settings" }).click();
  await page.getByRole("button", { name: "Phone calls", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Phone calls" });
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  await dialog.getByLabel("Account SID").fill(account);
  await dialog.getByLabel("Twilio auth token").fill("simulated-token");
  await dialog.getByLabel("Twilio number").fill(number);
  await dialog.getByRole("checkbox", { name: "Show incoming calls and let me reply on the line" }).check();
  await expect(dialog.getByText(/TwiML Bin/)).toBeVisible();
  await button("Verify and connect").click();
  await dialog.getByLabel("Number to call").fill(peer);
  await dialog.getByText("Permission for one service call").click();
  await dialog.getByLabel("Where they agreed").fill("Repair form");
  await dialog.getByLabel("Their exact words").fill("Please call once.");
  await button("Record agreement").click();
  await expect(dialog.getByText("They agreed to this.")).toBeVisible();
  const agreement = (await app.call("consent.check", callConsent(peer), ws)) as ConsentAnswer;
  expect(agreement.allowed).toBe(true);
  consentId = agreement.record?.id;
  await dialog.getByLabel("Words to speak").fill(messages[0]);
  await button("Review call and cost").click();
  await expect(dialog.getByText("This is an automated service message. Your parcel is ready.")).toBeVisible();
  await expect(dialog.getByText("From " + number + " to " + peer)).toBeVisible();
  await expect(dialog.getByText(/USD 0.013 per minute/)).toBeVisible();
  await button("Edit").click();
  await expect(button("Approve and call once")).toHaveCount(0);
  await dialog.getByLabel("Words to speak").fill(messages[1]);
  await button("Review call and cost").click();
  await expect(dialog.getByText(/Your repair is ready/)).toBeVisible();
  expect(approved).toBe(0);
  await button("Approve and call once").click();
  await expect(dialog.getByText("Outgoing · On the line")).toBeVisible();
  await button("End call").click();
  await expect(dialog.getByText("Outgoing · Completed")).toBeVisible();
  await button("Refresh calls").click();
  await expect.poll(() => refreshedAfterEnd).toBe(true);
  await expect(dialog.getByText(/Twilio charge USD 0.013/)).toBeVisible();
  await expect(button("End call")).toHaveCount(0);
  caughtUp = true;
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Phone calls", exact: true }).click();
  await expect(dialog.getByText("Outgoing · Completed")).toBeVisible();
  expect(approved).toBe(1);
  expect(ended).toBe(1);
});

test("a live reply stays on its incoming call and a stale review cannot dial back", async ({ app, page }) => {
  const ws = await app.workspace("Fictional help line");
  const account = "AC" + "b".repeat(32);
  const line: PhoneLine = {
    id: "phl_fixture",
    number: "+12025550103",
    account,
    number_sid: "PN" + "b".repeat(32),
    incoming: true,
    connected_at: Date.now(),
  };
  const first = { line_id: line.id, sid: "CA" + "2".repeat(32), from: "+12025550104", to: line.number };
  const second = { ...first, sid: "CA" + "4".repeat(32) };
  const next = { ...first, sid: "CA" + "3".repeat(32), from: "+12025550105" };
  const messages = ["We open at noon.", "Please check your booking."] as const;
  let parties = first;
  let finished = false;
  let reviewed = 0;
  let speaks = 0;
  let erased = false;
  let watching = false;
  let quoted: PhoneReview | undefined;
  const agreement = (await app.call(
    "consent.record",
    {
      ...callConsent(first.from),
      granted: true,
      evidence: {
        text: "Please answer the service call.",
        source: "Fictional support form",
        given_by: "person",
      },
    },
    ws,
  )) as ConsentRecord;
  const row = () => ({
    parties: erased ? next : parties,
    incoming: true,
    status: finished ? "completed" : "in-progress",
    created_at: Date.now(),
  });
  await mockPhone(page, ws, (op, input) => {
    switch (op) {
      case "phone.line":
        expect(input).toStrictEqual({});
        return reply(line);
      case "phone.recovery":
        expect(input).toStrictEqual({});
        return reply([]);
      case "phone.recent": {
        const { watch } = input as RecentPhoneCalls;
        expect(input).toStrictEqual(watch ? { id: line.id, watch: second } : { id: line.id });
        watching = !!watch;
        return reply({ ...history([row()]), missing_reference: erased });
      }
      case "phone.review": {
        expect(reviewed).toBeLessThan(messages.length);
        const incoming = reviewed === 0 ? first : second;
        const request: PhoneMessage = {
          line_id: line.id,
          incoming_sid: incoming.sid,
          peer: incoming.from,
          language: "english",
          message: messages[reviewed]!,
        };
        expect(input).toStrictEqual(request);
        quoted = {
          request,
          account,
          from: incoming.from,
          to: incoming.to,
          spoken: "This is an automated service message. " + request.message,
          rate: "0.0085",
          estimate: { minor: 1, currency: "USD" },
          consent_id: agreement.id,
          review_id: `review_${++reviewed}`,
          expires_at: Date.now() + 300000,
        };
        return reply(quoted);
      }
      case "phone.speak":
        expect(reviewed).toBe(2);
        expect(speaks).toBe(0);
        expect(input).toStrictEqual(quoted);
        speaks++;
        return reply(row());
    }
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/inbox", ws);
  await page.getByRole("button", { name: "Channels & settings" }).click();
  await page.getByRole("button", { name: "Phone calls", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Phone calls" });
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  await button("Reply on this call").click();
  await expect(dialog.getByLabel("Caller", { exact: true })).toBeDisabled();
  await expect(dialog.getByLabel("Caller", { exact: true })).toHaveValue(first.from);
  await expect(dialog.getByText("They agreed to this.")).toBeVisible();
  await dialog.getByLabel("Words to speak").fill(messages[0]);
  await button("Review call and cost").click();
  await expect(button("Approve and speak on this call")).toBeEnabled();
  await expect(button("Approve and call once")).toHaveCount(0);
  finished = true;
  await button("Refresh calls").click();
  await expect(
    dialog.getByText("This caller is no longer on the line. No callback will be placed."),
  ).toBeVisible();
  await expect(button("Approve and speak on this call")).toBeDisabled();
  await button("Back to outgoing calls").click();
  await expect(dialog.getByLabel("Number to call")).toHaveValue("");
  await expect(dialog.getByLabel("Words to speak")).toHaveValue("");
  expect(speaks).toBe(0);

  // Erasure must stop the direct lookup without hiding the next incoming caller.
  parties = second;
  finished = false;
  await button("Refresh calls").click();
  await button("Reply on this call").click();
  await dialog.getByLabel("Words to speak").fill(messages[1]);
  await button("Review call and cost").click();
  await button("Approve and speak on this call").click();
  await expect.poll(() => watching).toBe(true);
  erased = true;
  await button("Refresh calls").click();
  await expect(dialog.getByText("From " + next.from + " to " + next.to)).toBeVisible();
  await expect(dialog.getByText(/A confirmed outgoing call has no reference/)).toBeVisible();
  await button("Refresh calls").click();
  await expect.poll(() => watching).toBe(false);
  await expect(dialog.getByText(new RegExp(first.from.slice(1)))).toHaveCount(0);
  expect(speaks).toBe(1);
});

test("the owner can abandon an uncertain call in Hindi without redialing or reusing consent", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Fictional collection desk");
  const line: PhoneLine = {
    id: "phl_" + "c".repeat(32),
    account: "AC" + "c".repeat(32),
    number: "+12025550106",
    number_sid: "PN" + "c".repeat(32),
    incoming: false,
    connected_at: Date.now(),
  };
  const peer = "+12025550107";
  const id = "rct_" + "a".repeat(32);
  const from = line.number;
  const to = peer;
  const evidence = { source: "काल्पनिक सेवा फ़ॉर्म", text: "कृपया एक बार कॉल करें।", given_by: "person" };
  const request: PhoneMessage = {
    line_id: line.id,
    peer,
    language: "hindi",
    message: "आपका सामान तैयार है।",
  };
  const spoken = "यह एक स्वचालित सेवा संदेश है। " + request.message;
  let consentId: string | undefined;
  let quote: PhoneReview | undefined;
  const createdAt = Date.now();
  const reviewAfter = createdAt + 100_000;
  let receiptClock = createdAt;
  let attempted = false;
  let abandonedAt: number | null = null;
  let abandonmentReviews = 0;
  let blockedReuse = 0;
  const version = "fictional-abandon-review-version";
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await mockPhone(page, ws, (op, input) => {
    switch (op) {
      case "phone.line":
        expect(input).toStrictEqual({});
        return reply(line);
      case "phone.recent": {
        expect(input).toStrictEqual({ id: line.id });
        const unresolved = attempted && abandonedAt === null;
        return reply({
          ...history([]),
          unresolved,
          recovery: unresolved ? [{ id, created_at: createdAt, proof: "waiting" }] : [],
        } satisfies PhoneHistory);
      }
      case "phone.recovery": {
        expect(input).toStrictEqual({});
        if (!attempted) return reply([]);
        const offer = {
          id,
          created_at: createdAt,
          original_line_connected: true,
          proof: "waiting",
          verification_failed: false,
          review_after: reviewAfter,
          can_review: receiptClock >= reviewAfter && abandonedAt === null,
          abandoned_at: abandonedAt,
        } satisfies AbandonOffer & { verification_failed: boolean };
        return reply([offer]);
      }
      case "phone.review":
        expect(input).toStrictEqual(request);
        if (abandonedAt !== null) {
          blockedReuse++;
          return {
            error: { code: "conflict", message: "That permission or incoming call has already been used." },
          };
        }
        expect(quote).toBeUndefined();
        expect(attempted).toBe(false);
        expect(consentId).toBeTruthy();
        quote = {
          request,
          account: line.account,
          from,
          to,
          spoken,
          estimate: { minor: 2, currency: "USD" },
          rate: "0.013",
          consent_id: consentId!,
          review_id: "phr_" + "c".repeat(32),
          expires_at: Date.now() + 300_000,
          callback_origin: "https://phone-fixture.invalid",
        };
        return reply(quote);
      case "phone.speak":
        expect(attempted).toBe(false);
        expect(quote).toBeDefined();
        expect(input).toStrictEqual(quote);
        attempted = true;
        return {
          error: {
            code: "uncertain",
            message: "We can't confirm whether this happened: One automated service message by phone",
            recovery: "Check the status through the connected service. Do not send it again.",
            data: { receipt_id: id },
          },
        };
      case "phone.abandon_review":
        expect(input).toStrictEqual({ id });
        expect(receiptClock).toBeGreaterThanOrEqual(reviewAfter);
        expect(attempted).toBe(true);
        expect(abandonedAt).toBeNull();
        abandonmentReviews++;
        return reply({
          id,
          created_at: createdAt,
          from,
          to,
          proof: "waiting",
          original_line_connected: true,
          version,
        } satisfies AbandonReview);
      case "phone.abandon":
        expect(input).toStrictEqual({ id, version });
        expect(abandonmentReviews).toBe(2);
        expect(abandonedAt).toBeNull();
        abandonedAt = receiptClock;
        return reply({ ok: true });
    }
  });
  await app.open(page, "/inbox", ws);
  await page.getByRole("button", { name: "चैनल और सेटिंग" }).click();
  const open = page.getByRole("button", { name: "फ़ोन कॉल", exact: true });
  const dialog = page.getByRole("dialog", { name: "फ़ोन कॉल", exact: true });
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  const region = dialog.getByRole("region", { name: "ऐसी कॉल कोशिशें जिनकी पुष्टि नहीं हुई" });
  const reviewCall = button("कॉल और खर्च जाँचें");
  const approve = button("मंज़ूर करके एक बार कॉल करें");
  const reviewAbandonment = region.getByRole("button", { name: "कोशिश बंद करने की समीक्षा करें" });
  const abandon = region.getByRole("button", { name: "इस कोशिश को बंद करें" });
  await open.click();
  await dialog.getByLabel("जिस नंबर पर कॉल करनी है").fill(peer);
  await dialog.getByText("सेवा के लिए एक कॉल की अनुमति", { exact: true }).click();
  const record = button("सहमति दर्ज करें");
  await expect(record).toBeDisabled();
  await dialog.getByLabel("उन्होंने कहाँ सहमति दी").fill(evidence.source);
  await dialog.getByLabel("उनके हूबहू शब्द").fill(evidence.text);
  await record.click();
  await expect(dialog.getByText("उन्होंने इसके लिए सहमति दी है।")).toBeVisible();
  const agreement = (await app.call("consent.check", callConsent(peer), ws)) as ConsentAnswer;
  expect(agreement.allowed).toBe(true);
  expect(agreement.record?.evidence).toMatchObject(evidence);
  consentId = agreement.record?.id;
  await dialog.getByLabel("बोले जाने वाले शब्द").fill(request.message);
  await reviewCall.click();
  await expect(dialog.getByText(spoken, { exact: true })).toBeVisible();
  await expect(dialog.getByText(`${from} से ${to} तक`, { exact: true })).toBeVisible();
  expect(attempted).toBe(false);
  await approve.click();
  await expect(dialog.getByRole("alert")).toContainText("हम पक्का नहीं कह सकते कि यह हुआ या नहीं");
  await expect(dialog.getByRole("alert")).toContainText("इसे दोबारा न भेजें।");
  await button("कॉल फिर जाँचें").click();
  await expect(reviewCall).toBeDisabled();
  await expect(approve).toHaveCount(0);
  await expect(region.getByText(`रसीद ${id}`, { exact: false })).toBeVisible();
  await expect(region.getByText("इस कोशिश की समीक्षा से पहले कॉल की समय सीमा पूरी होने दें।")).toBeVisible();
  await expect(reviewAbandonment).toHaveCount(0);
  await expect(button("इस कॉल की पुष्टि करें")).toHaveCount(0);

  receiptClock = reviewAfter;
  await reviewAbandonment.click();
  await expect(region.getByText(`${from} से ${to} तक`, { exact: true })).toBeVisible();
  await expect(
    region.getByText("अगर हो सके, तो Twilio में मूल कॉल जाँचें। हो सकता है कि कॉल लग गई हो।"),
  ).toBeVisible();
  await expect(
    region.getByText(/नतीजा अनिश्चित रहेगा.*एक बार की अनुमति इस्तेमाल हो जाएगी.*दोबारा कॉल नहीं लगाएगा/),
  ).toBeVisible();
  await region.getByRole("button", { name: "रद्द करें", exact: true }).click();
  await expect(abandon).toHaveCount(0);
  await expect(reviewCall).toBeDisabled();
  expect(abandonedAt).toBeNull();
  await reviewAbandonment.click();
  await abandon.click();
  const stillUncertain = region.getByText("कॉल की कोशिश बंद कर दी गई। नतीजा अब भी अनिश्चित है।");
  await expect(stillUncertain).toBeVisible();
  await expect(reviewAbandonment).toHaveCount(0);
  await expect(abandon).toHaveCount(0);
  await expect(reviewCall).toBeEnabled();

  await page.keyboard.press("Escape");
  await open.click();
  await expect(stillUncertain).toBeVisible();
  await expect(dialog.getByText("इस लाइन पर अभी कोई कॉल नहीं है।")).toBeVisible();
  await dialog.getByLabel("जिस नंबर पर कॉल करनी है").fill(peer);
  await dialog.getByLabel("बोले जाने वाले शब्द").fill(request.message);
  await reviewCall.click();
  await expect(dialog.getByRole("alert")).toContainText("यह अनुमति या आने वाली कॉल पहले ही इस्तेमाल हो चुकी है।");
  await expect(approve).toHaveCount(0);
  expect(blockedReuse).toBe(1);
  const records = (await app.call("consent.history", callConsent(peer), ws)) as ConsentRecord[];
  expect(records.map(({ id }) => id)).toEqual([consentId]);
});
