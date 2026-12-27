# The monthly settlement and margin report

The message as the deciding scenario (tests/the-story.yaml) produced it, message 6 on 2026-12-18 of the story, copied from docs/verification/playbooks/seller-settlement-reconciliation-and-margins/the-story.md. The seller, products, orders and figures are invented.

Subject: Kaveri Home Goods: Amazon, November 2026, settlement and margins

Hello Kaveri Menon,

This is your Amazon month of November 2026, worked out in code from the files you sent. Every figure comes from the rows named beside it. The three things to act on come first, the detail after.

Three things first

1. Money you have not received. 1 shipped order has no payment at all, though the waiting time has passed: ₹1,944.70 by your fee card. 1 more is still inside the waiting time and should bring ₹910.40 when paid.
2. What to raise with Amazon. Against your fee card, the payments are ₹2,381.50 short in all, ₹10 of it tax collected at source for your CA to look at, the rest in these items:
   - Not paid: 403-1006: ₹1,944.70
   - Fee above your fee card: 403-1008: ₹259.60
   - Row for an order we do not have: 403-9999: ₹120
   - Fee above your fee card: 403-1004: ₹23.60
   - Fee above your fee card: 403-1009: ₹23.60
   Also in the files, but not part of that figure:
   - Return not received back on 403-1010: ₹2,360
   - Payout not in the bank: S-5003: ₹448.80
   - Payout short: S-5002: ₹50
3. What reached your bank. ₹9,487.10 of the ₹9,935.90 paid out reached your bank. ₹448.80 did not, or came short. Credits in your bank that tie to no payout: ₹1,000.

The detail

What Amazon should have paid, and what it paid

We read 15 orders: 12 with payments, 1 shipped and not paid, 1 shipped and still inside the waiting time, 1 cancelled (cancelled orders are in none of the figures).

- Going by your fee card, the orders that have had time to be paid should have brought ₹12,367.40.
- Amazon paid ₹9,985.90.
- That is ₹2,381.50 less than the card says. It is made up of these lines:
  - orders not paid at all: ₹1,944.70
  - fees above your fee card (a fee charged twice shows here), with the GST on them: ₹306.80
  - tax collected at source above your rate: ₹10
  - payment rows for 1 order we do not have: ₹120
  - Not explained by any finding: ₹0
- Left out of both totals: 1 order still inside the waiting time. By your fee card it should bring ₹910.40 when paid.
- The payouts announced are ₹9,935.90, which is ₹50 less than the payment rows add to.

Each item to raise, with the rows behind it

- Not paid: 403-1006: ₹1,944.70. Ordered on 2026-11-05, 43 days ago and shipped, and no settlement row names this order. By your fee card it should have paid ₹1,944.70: the sale, less the fees and the tax collected at source at your rate.
- Fee above your fee card: 403-1008: ₹259.60. Charged above the fee card: commission ₹300 against ₹150; fixed fee ₹40 against ₹20; shipping fee ₹100 against ₹50, with the GST on the difference. The order settled ₹649.80 where the card gives ₹909.40. Rows: S-5001 Order 403-1008.
- Row for an order we do not have: 403-9999: ₹120. Settlement rows S-5002 Adjustment 403-9999 name order 403-9999, which is not in the orders file, and net -₹120 taken from your payouts. Rows: S-5002 Adjustment 403-9999.
- Fee above your fee card: 403-1004: ₹23.60. Charged above the fee card: commission ₹70 against ₹50, with the GST on the difference. The order settled ₹425.20 where the card gives ₹448.80. Rows: S-5001 Order 403-1004.
- Fee above your fee card: 403-1009: ₹23.60. Charged above the fee card: reverse shipping fee ₹75 against ₹55, with the GST on the difference. The order settled -₹165.20 where the card gives -₹141.60. Rows: S-5001 Order 403-1009, S-5001 Refund 403-1009.

Also in the files, outside that difference

- Return not received back on 403-1010: ₹2,360. The refund of ₹2,360 was taken from your payout, and the returns report shows no delivery of the goods back to you since the return was asked for on 2026-11-19. This is a loss on the goods, not a fee difference, and it is not part of the difference between the two totals. Rows: S-5002 Order 403-1010, S-5002 Refund 403-1010.
- Payout not in the bank: S-5003: ₹448.80. Payout S-5003 of ₹448.80 for deposit on 2026-12-05 has no bank credit of that amount within ten days of that date.
- Payout short: S-5002: ₹50. The rows of settlement S-5002 add to ₹4,417 but the payout announced is ₹4,367.

For your CA to look at

The tax collected at source differs from the rate your CA gave us on these orders. This is information from the files, not a claim, and we neither file nor advise on tax.

- Tax collected at source differs: 403-1011: ₹10. Tax collected at source is ₹20 against ₹10 at the rate you gave. For your CA to look at; it is not a claim.

Tax collected at source in the payment rows: ₹125. Tax deducted at source: ₹11.50. Your CA ties these to your returns.

What each product earns

- Sandalwood soy candle (KHG-CAND-01): 6 sold and paid, 0 returned, 1 shipped and still inside the waiting time (403-1016). Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted. Taxable revenue after returns ₹6,000, fees ₹1,734.60, advertising ₹300, left after both ₹3,965.40. Product cost ₹2,400, margin ₹1,565.40, 26.09 percent of revenue. Orders: 403-1001, 403-1002, 403-1008, 403-1011, 403-1014.
- Blue ceramic mug (KHG-MUG-02): 3 sold and paid, 1 returned. Taxable revenue after returns ₹1,500, fees ₹595.90, advertising ₹150, left after both ₹754.10. Product cost ₹660, margin ₹94.10, 6.27 percent of revenue. Orders: 403-1003, 403-1004, 403-1009, 403-1015.
- Cotton bath towel (KHG-TOWEL-03): 2 sold and paid, 1 returned (1 not back with you), 1 shipped and not paid (403-1006). Revenue and fees are of the paid units only, and the cost of a unit not yet paid is not counted. Taxable revenue after returns ₹4,000, fees ₹997.10, advertising ₹0, left after both ₹3,002.90. No product cost on file, so no margin is shown. Orders: 403-1005, 403-1010, 403-1013.

Together the products left ₹7,722.40 after fees and advertising, and the products with a cost on file earned a margin of ₹1,659.50.

Margin here is before income tax. GST on sales is taken out of revenue, and GST on marketplace fees counts as a cost only if you told us you do not claim input credit on it. Tax collected and deducted at source is shown above and is not a cost.

If you would like every order's own line, reply and we will send the order table as a spreadsheet. If any finding has an explanation, such as a cash order or a claim you already raised, tell us the order and we will note it. When money comes back on a finding, tell us the amount, the date and the marketplace's reference.

Regards,
Isha Kulkarni
Tallyfold Seller Desk
