// The engine contract and consent ledger are real. No phone action ever leaves
// this temporary browser. The Rust integration test covers the Twilio wire.
import { expect, test } from "./fixtures";

test("review a single call, change it, approve once and stop it from Inbox", async ({ app, page }) => {
  const ws = await app.workspace("Fictional repair desk");
  const number = "+12025550101";
  const peer = "+12025550102";
  const account = "AC" + "a".repeat(32);
  const line = { id: "phl_test", account, number, incoming: true };
  const parties = { line_id: line.id, sid: "CA" + "1".repeat(32), from: number, to: peer };
  let connected = false;
  let approved = 0;
  let ended = 0;
  let refreshedAfterEnd = false;
  let caughtUp = false;
  let quoted: unknown;
  const row = () => ({
    parties,
    incoming: false,
    status: ended ? "completed" : "in-progress",
    created_at: Date.now(),
    price: ended ? "0.013" : null,
    currency: "USD",
  });
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (!msg.op?.startsWith("phone.")) return host.send(raw);
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: msg.id, ok }));
      switch (msg.op) {
        case "phone.line":
          return reply(connected ? line : null);
        case "phone.connect":
          expect(msg.input).toMatchObject({ account, number, incoming: true });
          connected = true;
          return reply(line);
        case "phone.recent":
          if (ended) refreshedAfterEnd = true;
          const last = ended && !caughtUp ? { ...row(), status: "in-progress", price: null } : row();
          return reply({ calls: approved ? [last] : [], unresolved: false });
        case "phone.review":
          quoted = {
            request: msg.input,
            account,
            from: number,
            to: peer,
            spoken: "This is an automated service message. " + msg.input.message,
            estimate: { minor: 2, currency: "USD" },
            rate: "0.013",
            review_id: "review",
            consent_id: "record",
            expires_at: Date.now() + 300000,
          };
          return reply(quoted);
        case "phone.speak":
          expect(msg.input).toEqual(quoted);
          approved++;
          return reply(row());
        case "phone.end":
          expect(msg.input).toEqual(parties);
          ended++;
          return reply(row());
        default:
          throw new Error("Unexpected phone operation");
      }
    });
    host.onMessage((message) => socket.send(message));
  });
  await app.open(page, "/inbox", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Phone calls").click();
  const dialog = page.getByRole("dialog", { name: "Phone calls" });
  await dialog.getByLabel("Account SID").fill(account);
  await dialog.getByLabel("Twilio auth token").fill("simulated-token");
  await dialog.getByLabel("Twilio number").fill(number);
  await dialog.getByRole("checkbox").click();
  await expect(dialog.getByText(/TwiML Bin/)).toBeVisible();
  await button("Verify and connect").click();
  await dialog.getByLabel("Number to call").fill(peer);
  await dialog.getByText("Permission for one service call").click();
  await dialog.getByLabel("Where they agreed").fill("Repair form");
  await dialog.getByLabel("Their exact words").fill("Please call once.");
  await button("Record agreement").click();
  await expect(dialog.getByText("They agreed to this.")).toBeVisible();
  await dialog.getByLabel("Words to speak").fill("Your parcel is ready.");
  await button("Review call and cost").click();
  await expect(dialog.getByText("This is an automated service message. Your parcel is ready.")).toBeVisible();
  await expect(dialog.getByText("From " + number + " to " + peer)).toBeVisible();
  await expect(dialog.getByText(/USD 0.013 per minute/)).toBeVisible();
  await button("Edit").click();
  await expect(button("Approve and call once")).toHaveCount(0);
  await dialog.getByLabel("Words to speak").fill("Your repair is ready.");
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
  await button("Phone calls").click();
  await expect(dialog.getByText("Outgoing · Completed")).toBeVisible();
  expect(approved).toBe(1);
  expect(ended).toBe(1);
});

test("a live reply stays on its incoming call and a stale review cannot dial back", async ({ app, page }) => {
  const ws = await app.workspace("Fictional help line");
  const account = "AC" + "b".repeat(32);
  const line = { id: "phl_fixture", number: "+12025550103", account, incoming: true };
  const parties = { line_id: line.id, sid: "CA" + "2".repeat(32), from: "+12025550104", to: line.number };
  let finished = false;
  let speaks = 0;
  let erased = false;
  let watching = false;
  const next = { ...parties, sid: "CA" + "3".repeat(32), from: "+12025550105" };
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (!msg.op?.startsWith("phone.")) return server.send(raw);
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: msg.id, ok }));
      switch (msg.op) {
        case "phone.line":
          return reply(line);
        case "phone.recent":
          watching = !!msg.input.watch;
          return reply({
            unresolved: false,
            missing_reference: erased,
            calls: [
              {
                parties: erased ? next : parties,
                incoming: true,
                status: finished ? "completed" : "in-progress",
                created_at: Date.now(),
              },
            ],
          });
        case "phone.review": {
          expect(msg.input).toMatchObject({
            line_id: line.id,
            incoming_sid: parties.sid,
            peer: parties.from,
          });
          return reply({
            request: msg.input,
            account,
            from: parties.from,
            to: parties.to,
            spoken: "This is an automated service message. " + msg.input.message,
            rate: "0.0085",
            estimate: { minor: 1, currency: "USD" },
            consent_id: "fixture",
            review_id: "review",
            expires_at: Date.now() + 300000,
          });
        }
        case "phone.speak":
          speaks++;
          return reply({ parties, incoming: true, status: "in-progress", created_at: Date.now() });
        default:
          throw new Error("Unexpected phone action");
      }
    });
    server.onMessage((msg) => socket.send(msg));
  });
  await app.call(
    "consent.record",
    {
      address: parties.from,
      purpose: "service",
      channel: "call",
      granted: true,
      evidence: {
        text: "Please answer the service call.",
        source: "Fictional support form",
        given_by: "person",
      },
    },
    ws,
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/inbox", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Phone calls").click();
  await button("Reply on this call").click();
  await expect(page.getByLabel("Caller", { exact: true })).toBeDisabled();
  await page.getByLabel("Words to speak").fill("We open at noon.");
  await button("Review call and cost").click();
  await expect(button("Approve and speak on this call")).toBeEnabled();
  await expect(button("Approve and call once")).toHaveCount(0);
  finished = true;
  await button("Refresh calls").click();
  await expect(button("Approve and speak on this call")).toBeDisabled();
  await button("Back to outgoing calls").click();
  await expect(page.getByLabel("Number to call")).toHaveValue("");
  await expect(page.getByLabel("Words to speak")).toHaveValue("");
  expect(speaks).toBe(0);

  // The stand-in now accepts a new, deliberately reviewed reply. Erasure
  // must stop the direct lookup without hiding the next incoming caller.
  parties.sid = "CA" + "4".repeat(32);
  finished = false;
  await button("Refresh calls").click();
  await button("Reply on this call").click();
  await page.getByLabel("Words to speak").fill("Please check your booking.");
  await button("Review call and cost").click();
  await button("Approve and speak on this call").click();
  await expect.poll(() => watching).toBe(true);
  erased = true;
  await button("Refresh calls").click();
  await expect(page.getByText("From " + next.from + " to " + next.to)).toBeVisible();
  await expect(page.getByText(/A confirmed outgoing call has no reference/)).toBeVisible();
  await button("Refresh calls").click();
  await expect.poll(() => watching).toBe(false);
  await expect(page.getByText(new RegExp(parties.from.slice(1)))).toHaveCount(0);
  expect(speaks).toBe(1);
});
