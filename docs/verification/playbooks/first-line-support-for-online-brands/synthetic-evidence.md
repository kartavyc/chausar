# Synthetic first-line support verification

The strict playbook check passed with no errors, warnings or blocked steps. All people, addresses, content and mailboxes in this run are fictional. The test approved drafts and selected workflow choices in place of the owner.

| Scenario | Assertions passed | What the check verified |
| --- | ---: | --- |
| `normal` | 26 | Direct brand intake and chargeback handoff. First reply confirmed at 11:10 UTC, 70 elapsed minutes after receipt. Two messages left, one customer response and one sales introduction. The weekly ledger showed one on-time first reply and one expired first reply without confirmation. The prorated December invoice draft was 1,238,710 minor units of INR. |
| `duplicate` | 13 | Two consecutive passes staged one returns draft. A policy revision caused the exact release check to block it. No message left. |
| `missing-information` | 17 | Missing onboarding terms were identified. An unverified sender received a limited order-verification request, which was recorded as late. An unrelated brand with no owned mailbox was escalated without a send. |
| `recent-message` | 13 | A new email on the same brand and sender moved the earlier pending case to the duty owner, including when the thread identifier differed. Outreach moved the draft to Attention. The desk mailbox’s unrelated note created no support ticket. |

## Messages the sandbox sent

### An update on your parcel

- Scenario `normal`
- Workspace time `2026-12-16 16:40`
- To `parcel@plover-customer.example`
- From `con_plover, which belongs to Plover Lantern Goods`
- About `ss_ticket msg_0`
- Prepared by step 8: the workflow reply-queue ran
- Released by step 11: the scenario approved the waiting texts to parcel@plover-customer.example for this test

> Hello,
>
> I checked the shipment you asked about. The carrier has the parcel and it is on its way. If you still need help following the shipment, reply here and we can check the latest scan.
>
> Thank you,
> Plover Lantern Goods support

### Email support for Fern Kite Studio

- Scenario `normal`
- Workspace time `2026-12-16 18:50`
- To `business@fern-kite.example`
- From `con_desk`
- About `ss_brand Fern Kite Studio`
- Prepared by step 20: the workflow find-brands ran
- Released by step 21: the scenario approved the waiting texts to business@fern-kite.example for this test

> Hello,
>
> I came across a hiring notice for part-time email support on Fern Kite Studio’s public pages.
>
> I run Parcel Desk. We cover first-line email for online stores, starting with routine shipping and return enquiries. The brand keeps decisions about refunds, disputes and safety. The weekly ledger shows what was answered, what is waiting and which targets were missed.
>
> If you are considering extra coverage, reply with the channels you need staffed and a rough ticket count. Please leave customer details out of this first note.
>
> If you would rather hear nothing further from us, reply “stop”.

### A detail to help us find your order

- Scenario `missing-information`
- Workspace time `2027-01-01 12:10`
- To `parcel@penny-customer.example`
- From `con_penny, which belongs to Penny Fig Studio`
- About `ss_ticket penny-verify`
- Prepared by step 9: the workflow reply-queue ran
- Released by step 10: the scenario approved the waiting texts to parcel@penny-customer.example for this test

> Hello,
>
> Could you reply from the email address used at checkout and include the order reference from your confirmation email? That gives us what we need to look up your request. Please leave payment details and identity documents out of the reply.
>
> Thank you,
> Penny Fig Studio support

## Reproduction

From the repository root, use the prebuilt CLI with temporary homes. The playbook check’s inbox, model responses and clock are sandboxed.

```sh
chausar playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/first-line-support-for-online-brands
```
