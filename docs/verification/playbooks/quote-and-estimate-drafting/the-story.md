# Quote and estimate drafting verification

The Round B prebuilt CLI returned **pass** on the isolated strict check, with 75 passing assertions, zero errors, zero warnings and zero blocked checks.
The four fictional scenarios used separate temporary Chausar and Codex homes. The checker supplied the model replies, owner choices, approvals and stand-in mail accounts.

| Scenario | Assertions passed | Stand-in emails | Evidence |
| --- | ---: | ---: | --- |
| `gates-pilot` | 46 | 3 | Two approved editions, paise rounding and GST, one receipt per dispatch, a buyer reply recorded separately, and one desk invoice draft on repeat billing. |
| `missing-selling-rate` | 14 | 1 | Missing, mismatched and stale rates each hold the line. After correction the owner can approve a single quote. |
| `repeated-edition` | 4 | 0 | Duplicate numbered records produce no approval or send. |
| `stale-and-expired` | 11 | 0 | An approved edition becomes stale when the enquiry switches editions. The timed send is skipped, receipt verification fails, and an expired replacement stays held. |

The amounts below are integer paise. An independent decimal recalculation from the fixture quantities and dated rates matched both workflow outputs.

| Edition | Extended lines | Subtotal | GST | Total |
| --- | --- | ---: | ---: | ---: |
| LW-104-R1 | 9,750,010 + 75,003 | 9,825,013 | 1,768,502 | 11,593,515 |
| LW-104-R2 | 9,750,010 + 80,003 | 9,830,013 | 1,769,402 | 11,599,415 |
| AF-220-R1 | 437,504 | 437,504 | 78,751 | 516,255 |

The shop owner supplies dimensions, selling rates and the accountant's GST instructions. The desk saves a plain-text quote and reconciles confirmed transport from connected email. The owner reads a buyer acknowledgment and records the work decision separately. PDF conversion and invoice issue remain owner tasks.

## Complete stand-in correspondence

### Quoting help for Mica Grove Fabrication

- 2026-12-16 15:40 from `con_quote_desk` to `workshop@mica-grove.example`
- Prepared by step 6: the workflow find-shops ran
- Released by step 7: the scenario approved the waiting texts to workshop@mica-grove.example for this test

> Hello,
>
> I found Mica Grove Fabrication through your business page at https://mica-grove.example/services. Your service page lists short-run brackets and shop-fabricated gates.
>
> I run Juniper Estimating Desk. We turn incoming drawing-led enquiries into completed estimates using your quantities, rates and terms. You review the price and the exact version before it leaves your shop's mailbox. When a supplier cost or a scope detail is missing, we tell you which line to resolve.
>
> If a pilot would help, tell me the type of work you quote most often and what you use today to price it. A short description is enough for now. Please keep customer details and drawings out of this first reply.
>
> If you prefer no further contact, reply stop.
>
> Juniper Estimating Desk

### Quote LW-104-R1 | LW-104

- 2026-12-16 16:40 from `con_larkspur, which belongs to Larkspur Workshop` to `nila@lotus-courtyard.example`
- Prepared by step 9: the workflow review-quote ran
- Released by step 13: the scenario approved the waiting texts to nila@lotus-courtyard.example for this test; it left at its set time, at step 14: 1 hour(s) passed
- Attachment LW-104-R1.txt (2 KB)

> Hello Nila Pawar,
>
> Here is Larkspur Workshop's quote LW-104-R1 for LW-104.
>
> Included work and assumptions
> Fabricate ten mild-steel pedestrian gates to the supplied opening schedule. Include grey shop primer, hinges and a measured length of wall-side trim. The buyer will confirm all opening sizes on the signed shop drawing before manufacture.
>
> Exclusions
> Site measurements, masonry, power, installation, delivery and final topcoat are outside this quote. The buyer arranges pickup and fitting.
>
> Itemised price in INR
> 1. Mild-steel pedestrian gate with primer and hinges — 10 gate × 9,750.01 = 97,500.10
> 2. Grey-primed wall trim — 3.125 m × 240.01 = 750.03
> Subtotal before GST: 98,250.13
> GST at 18%: 17,685.02
> Total including GST: 115,935.15
>
> Valid through 30 January 2027, India time. Ask us to review the price again after that date or if the quantity, finish or site conditions change.
>
> Payment terms
> Thirty percent on written order confirmation and the balance before pickup. The shop will confirm the planned collection date after the drawing is signed and the deposit is received.
>
> Please reply with LW-104-R1 to confirm receipt or to tell us what needs changing. We will confirm any order and its work schedule separately.
>
> Larkspur Workshop

### Quote LW-104-R2 | LW-104

- 2026-12-16 18:40 from `con_larkspur, which belongs to Larkspur Workshop` to `nila@lotus-courtyard.example`
- Prepared by step 24: the workflow review-quote ran
- Released by step 26: the scenario approved the waiting texts to nila@lotus-courtyard.example for this test; it left at its set time, at step 27: 1 hour(s) passed
- Attachment LW-104-R2.txt (2 KB)

> Hello Nila Pawar,
>
> Here is Larkspur Workshop's quote LW-104-R2 for LW-104.
>
> Use this edition in place of earlier quotes if you decide to order. Change in this edition: The trim now has a black topcoat.
>
> Included work and assumptions
> Fabricate ten mild-steel pedestrian gates to the supplied opening schedule with grey shop primer and hinges. Supply the measured wall-side trim with an added black topcoat. The buyer will confirm all opening sizes on the signed shop drawing before manufacture.
>
> Exclusions
> Site measurements, masonry, power, installation and delivery are outside this quote. Gate topcoat is excluded. The buyer arranges pickup and fitting.
>
> Itemised price in INR
> 1. Mild-steel pedestrian gate with primer and hinges — 10 gate × 9,750.01 = 97,500.10
> 2. Black-coated wall trim — 3.125 m × 256.01 = 800.03
> Subtotal before GST: 98,300.13
> GST at 18%: 17,694.02
> Total including GST: 115,994.15
>
> Valid through 30 January 2027, India time. Ask us to review the price again after that date or if the quantity, finish or site conditions change.
>
> Payment terms
> Thirty percent on written order confirmation and the balance before pickup. The shop will confirm the planned collection date after the drawing is signed and the deposit is received.
>
> Please reply with LW-104-R2 to confirm receipt or to tell us what needs changing. We will confirm any order and its work schedule separately.
>
> Larkspur Workshop

### Quote AF-220-R1 | AF-220

- 2027-01-02 11:00 from `con_alder, which belongs to Alder Fold Fabrication` to `jaya@alder-court.example`
- Prepared by step 11: the workflow review-quote ran
- Released by step 12: the scenario approved the waiting texts to jaya@alder-court.example for this test; it left at its set time, at step 13: 1 hour(s) passed
- Attachment AF-220-R1.txt (1 KB)

> Hello Jaya Damle,
>
> Here is Alder Fold Fabrication's quote AF-220-R1 for AF-220.
>
> Included work and assumptions
> Cut galvanised flashing in lengths on the owner's reviewed sketch.
>
> Exclusions
> Site survey and fitting.
>
> Itemised price in INR
> 1. Galvanised flashing — 3.5 m × 1,250.01 = 4,375.04
> Subtotal before GST: 4,375.04
> GST at 18%: 787.51
> Total including GST: 5,162.55
>
> Valid through 5 March 2027, India time. Ask us to review the price again after that date or if the quantity, finish or site conditions change.
>
> Payment terms
> Pay the balance before pickup.
>
> Please reply with AF-220-R1 to confirm receipt or to tell us what needs changing. We will confirm any order and its work schedule separately.
>
> Alder Fold Fabrication
