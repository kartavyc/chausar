import type { Input, OpName, Output } from "@/contracts";
import type { Locator, Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const words = {
  en: {
    matched: "Matched",
    unmatched: "Not matched",
    details: "Details",
    closePanel: "Close panel",
    reviewLine: "Review a statement line",
    reviewReceipt: "Review receipt",
    linkReceipt: "Link existing receipt",
    staleReview: "The matches changed while you were reviewing.",
    notNow: "Not now",
    cleared: "Cleared",
    mistake: "Recorded by mistake",
    reviewReversal: "Take this payment back?",
    effect: "Reversing it restores the balances of any invoices it paid.",
    cancel: "Cancel",
    reverse: "Take it back",
    reversed: "Taken back",
    history: "Reversal history",
    emptyHistory: "No earlier matches were released by a reversal.",
    historicalPayment: /^Payment reversed on /,
    done: "Done",
    reviewNew: "Review new payment",
    writeNew: "Record new payment",
    openBalance: "Left to pay ₹100",
    recordNewExplanation: "Record ₹100 as a new payment on this invoice.",
  },
  hi: {
    matched: "मिलाया गया",
    unmatched: "मिलाए नहीं गए",
    details: "विवरण",
    closePanel: "पैनल बंद करें",
    reviewLine: "स्टेटमेंट की प्रविष्टि की समीक्षा करें",
    reviewReceipt: "रसीद की समीक्षा करें",
    linkReceipt: "मौजूदा रसीद जोड़ें",
    staleReview: "आपकी समीक्षा के दौरान संभावित मिलान बदल गए।",
    notNow: "अभी नहीं",
    cleared: "क्लियर हुआ",
    mistake: "गलती से दर्ज हुआ",
    reviewReversal: "यह भुगतान वापस लें?",
    effect: "इससे उस भुगतान से चुकाई गई रकम फिर से बिलों में बकाया हो जाएगी।",
    cancel: "रद्द करें",
    reverse: "वापस लें",
    reversed: "वापस लिया गया",
    history: "वापस लिए गए भुगतानों का इतिहास",
    emptyHistory: "भुगतान की एंट्री वापस लेने से कोई पिछला मिलान नहीं हटा।",
    historicalPayment: / को भुगतान की एंट्री वापस ली गई$/,
    done: "हो गया",
    reviewNew: "नए भुगतान की समीक्षा करें",
    writeNew: "नया भुगतान दर्ज करें",
    openBalance: "देना बाकी ₹100",
    recordNewExplanation: "इस बिल में ₹100 का नया भुगतान दर्ज करें।",
  },
};

const statement = "Fixture Weavers transfer";
const reference = "FIXTURE-BANK-100";
const receivedOn = "2026-11-03";
const button = (scope: Page | Locator, name: string | RegExp) =>
  scope.getByRole("button", { name, exact: true });
const rupees = (minor: number) => ({ minor, currency: "INR" });

test.use({ viewport: { width: 1440, height: 960 } });

for (const language of ["en", "hi"] as const) {
  test(`${language}: desktop reverses a reconciled receipt and retains both payments after restart`, async ({
    page,
    fresh,
  }) => {
    test.setTimeout(60_000);
    const w = words[language];
    const workspace = await fresh.workspace(`Switchkar bank reversal fixture (${language})`);
    const call = <N extends OpName>(op: N, input: Input<N>) =>
      fresh.call(op, input, workspace) as Promise<Output<N>>;
    const buyer = await call("objects.create", { type: "customer", fields: { name: "Fixture Weavers" } });
    const issue = async (description: string, unit_minor: number) => {
      const draft = await call("money.invoice_create", {
        customer: buyer.id,
        currency: "INR",
        lines: [{ description, qty: 1, unit_minor }],
      });
      return call("money.invoice_issue", { id: draft.id, issue_date: "2026-11-01" });
    };
    const primary = await issue("Fixture service", 10_000);
    const secondary = await issue("Fixture follow-up", 4_000);
    const original = await call("money.payment_record", {
      allocations: [
        { invoice: primary.id, minor: 6_000 },
        { invoice: secondary.id, minor: 4_000 },
      ],
      amount_minor: 10_000,
      currency: "INR",
      method: "bank_transfer",
      received_on: receivedOn,
      reference,
    });
    const imported = await call("money.bank_import", {
      csv: `Date,Description,Credit,Reference\n${receivedOn},${statement},100.00,${reference}\n`,
      currency: "INR",
    });
    expect(imported.added).toBe(1);
    const line = imported.lines[0]!;
    const review = await call("money.bank_review", { line: line.id });
    expect(review.receipts).toMatchObject([{ payment: original.id, status: "can_link" }]);
    const link = { line: line.id, receipt: review.receipts[0]!.choice, review: review.proof };
    const reverse = { id: original.id, event: "reverse" };

    const get = (id: string) => call("objects.get", { id });
    const states = (id: string) => call("activity.states", { id });
    const bankLines = () => call("money.bank_lines", {});
    const payments = () => call("objects.query", { type: "payment" });
    const totals = async () => {
      const { received, outstanding, refunded } = await call("money.summary", {
        from: "2026-11-01",
        to: "2026-11-30",
      });
      return { received, outstanding, refunded };
    };
    const startingTotals = {
      received: { INR: { ...rupees(10_000), ids: [original.id] } },
      outstanding: { INR: { ...rupees(4_000), ids: [primary.id] } },
      refunded: {},
    };
    const show = (name: string) => page.getByRole("radio", { name, exact: true }).click();
    const row = page.getByRole("row").filter({ hasText: statement });
    const openMatch = () => row.getByRole("cell", { name: statement, exact: true }).click();
    const statementReview = page.getByRole("dialog", { name: w.reviewLine, exact: true });
    const panel = page.getByRole("complementary", { name: w.details, exact: true });
    const confirm = page.getByRole("dialog", { name: w.reviewReversal, exact: true });
    const history = page.getByRole("dialog", { name: w.history, exact: true });
    const openHistory = () => button(row, w.history).click();
    const historyEntry = button(history, w.historicalPayment);
    const expectOpenPayment = (id: string) =>
      expect(page).toHaveURL((url) => url.searchParams.get("panel") === `doc:${id}`);

    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language,
      lookedAround: [workspace],
    });
    await fresh.open(page, "/money?tab=bank", workspace);

    // Another owner action matches the line while this window still has its receipt choice open.
    await openMatch();
    await expect(statementReview).toContainText(reference);
    await button(statementReview, w.reviewReceipt).click();
    await expect(button(statementReview, w.linkReceipt)).toBeEnabled();
    const matched = await call("money.bank_link", link);
    expect(matched).toMatchObject({ state: "matched", payment_id: original.id });
    await expect(statementReview.getByRole("status").filter({ hasText: w.staleReview })).toBeVisible();
    await expect(button(statementReview, w.linkReceipt)).toBeDisabled();
    await button(statementReview, w.notNow).click();
    expect(await totals()).toEqual(startingTotals);

    await show(w.matched);
    await openHistory();
    await expect(history.getByText(w.emptyHistory, { exact: true })).toBeVisible();
    await button(history, w.done).click();
    await openMatch();
    await expectOpenPayment(original.id);
    await expect(panel.getByText(w.cleared, { exact: true })).toBeVisible();
    await expect(panel.getByRole("heading", { name: reference, exact: true })).toBeVisible();
    await expect(panel.getByText("₹100", { exact: true })).toBeVisible();
    const reversalHistoryBefore = await states(original.id);

    await button(panel, w.mistake).click();
    await expect(confirm).toContainText(w.effect);
    await expect(button(confirm, w.reverse)).toBeEnabled();
    await button(confirm, w.cancel).click();
    await expect(confirm).toBeHidden();
    await expect(panel.getByText(w.cleared, { exact: true })).toBeVisible();
    expect(await bankLines()).toEqual([matched]);
    expect(await states(original.id)).toEqual(reversalHistoryBefore);
    expect(await totals()).toEqual(startingTotals);

    await button(panel, w.mistake).click();
    await button(confirm, w.reverse).click();
    await expect(panel.getByText(w.reversed, { exact: true })).toBeVisible();
    await expect(button(panel, w.mistake)).toHaveCount(0);
    await expect(row).toHaveCount(0);
    const reversed = await get(original.id);
    expect(reversed.state).toBe("reversed");
    expect(reversed.fields).toEqual(original.fields);
    expect(await get(primary.id)).toMatchObject({ state: "issued", fields: { balance: rupees(10_000) } });
    expect(await get(secondary.id)).toMatchObject({ state: "issued", fields: { balance: rupees(4_000) } });
    expect(await totals()).toEqual({
      received: {},
      outstanding: { INR: { ...rupees(14_000), ids: expect.arrayContaining([primary.id, secondary.id]) } },
      refunded: {},
    });
    const released = await call("money.bank_review", { line: line.id });
    expect(released.line).toEqual({ ...matched, state: "unmatched", payment_id: null });
    expect(released.receipts).toEqual([]);
    await expect(call("money.bank_link", link)).rejects.toThrow(
      "The statement or payment details changed since review.",
    );
    await expect(
      call("money.bank_confirm", { line: line.id, invoice: primary.id, review: review.proof }),
    ).rejects.toThrow("The statement or payment details changed since review.");
    expect(await payments()).toMatchObject({ total: 1, rows: [{ id: original.id, state: "reversed" }] });
    expect(await bankLines()).toEqual([released.line]);

    await button(panel, w.closePanel).click();
    await show(w.unmatched);
    await openMatch();
    const primaryChoice = statementReview
      .getByRole("listitem")
      .filter({ hasText: String(primary.fields.number) });
    await expect(primaryChoice).toContainText(w.openBalance);
    await button(primaryChoice, w.reviewNew).click();
    await expect(statementReview).toContainText(w.recordNewExplanation);
    await button(statementReview, w.writeNew).click();
    await expect(statementReview).toBeHidden();
    const [rematched] = await bankLines();
    const replacement = rematched?.payment_id;
    expect(rematched).toMatchObject({ id: line.id, state: "matched" });
    expect(replacement).toMatch(/^paym_/);
    expect(replacement).not.toBe(original.id);

    await fresh.kill();
    await fresh.restart();
    await page.reload();
    await show(w.matched);
    await openHistory();
    await expect(history).toContainText("₹100");
    await expect(historyEntry).toHaveCount(1);
    await historyEntry.click();
    await expectOpenPayment(original.id);
    await expect(panel.getByText(w.reversed, { exact: true })).toBeVisible();
    await expect(panel.getByRole("heading", { name: reference, exact: true })).toBeVisible();
    await expect(button(panel, w.mistake)).toHaveCount(0);
    await button(panel, w.closePanel).click();
    await openMatch();
    await expectOpenPayment(replacement!);
    await expect(panel.getByText(w.cleared, { exact: true })).toBeVisible();

    await expect(call("money.payment_step", reverse)).rejects.toThrow("That is not possible now.");
    await expect(
      call("money.bank_confirm", { line: line.id, invoice: primary.id, review: released.proof }),
    ).rejects.toThrow("That line is already matched or ignored.");
    expect(await bankLines()).toEqual([rematched]);
    const audit = await states(line.id);
    expect(audit.map(({ event }) => event)).toEqual(["match", "unmatch", "match"]);
    expect(audit[1]).toMatchObject({
      machine: "bank_line",
      from: "matched",
      to: "unmatched",
      reason: original.id,
    });
    const reversals = (await states(original.id)).filter(({ event }) => event === "reverse");
    expect(reversals).toHaveLength(1);
    expect(reversals[0]).toMatchObject({ from: "cleared", to: "reversed" });
    expect(await payments()).toMatchObject({
      total: 2,
      rows: expect.arrayContaining([
        expect.objectContaining({ id: original.id, state: "reversed" }),
        expect.objectContaining({
          id: replacement,
          state: "cleared",
          fields: expect.objectContaining({ bank_line: line.id }),
        }),
      ]),
    });
    expect(await get(primary.id)).toMatchObject({ state: "paid", fields: { balance: rupees(0) } });
    expect(await get(secondary.id)).toMatchObject({ state: "issued", fields: { balance: rupees(4_000) } });
    expect(await totals()).toEqual({
      received: { INR: { ...rupees(10_000), ids: [replacement] } },
      outstanding: { INR: { ...rupees(4_000), ids: [secondary.id] } },
      refunded: {},
    });
  });
}
