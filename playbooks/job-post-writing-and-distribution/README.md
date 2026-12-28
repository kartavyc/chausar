# Job post writing and distribution

Use this desk for one funded vacancy whose employer can confirm the work and pay, approve the ad and use its own job-board accounts. Chausar checks the brief, renders the ad, shows it for review and keeps the exact approval and board evidence. The employer does the external work in its accounts and supplies the evidence.

## Set up and take the brief

1. Preview and install the playbook in a workspace set to India time. Enter the agreed desk fee and accountant-confirmed billing settings. Enable the optional introductions routine only after you select the desk mailbox and have a real opt-in queue. Prepare replies only to employers who asked to hear from you. Approve each exact reply in Outreach. If preparation fails after claiming a referral, review the existing draft and the reason for failure before using Retry on the introduction.
2. Create or open the **Hiring employer engagement**. Confirm the employer identity, business address, hiring authority and funded vacancy. Keep short references to the dated evidence. Use Offer and Engage after the scope and fee are accepted in writing and the Money Customer is linked.
3. Create a **Job ad and board register** linked to the engagement and the same Money Customer. Enter the role title, gross INR minimum and maximum, pay period, evidence reference and closing date. The closing date is the first day applications are closed, in India time. Use Cleared only after verifying the role is paid, candidate charges are absent and requirements are tied to the work.
4. Enter a JSON brief using the structure below. Replace the example values with the employer's written facts. Store private records separately and cite a short reference. Keep registration documents, credentials and applicant information out of the brief.

```json
{
  "source_ref": "CAFE-VAC-04 revision 2",
  "paid_role": true,
  "no_candidate_charges": true,
  "fair_requirements": true,
  "employment": "full-time",
  "arrangement": "on-site",
  "location": "Indiranagar, Bengaluru",
  "hours": "five shifts a week, 7 am to 3 pm, including Saturdays",
  "benefits": "one staff meal per working shift",
  "duties": ["Prepare the café's espresso recipes", "Open and clean the counter"],
  "requirements": [
    {"need": "Ability to work the stated morning shifts", "reason": "This barista opens the counter before breakfast service."},
    {"need": "Ability to follow a written drink recipe", "reason": "The café uses the same recipes across shifts."}
  ],
  "apply_url": "https://tin-fern.example/careers/barista",
  "data_note": "The hiring manager uses your application to assess this role and arrange interviews.",
  "questions": [
    {"text": "Can you work the stated morning shifts, including Saturdays?", "requirement": 1},
    {"text": "How do you use a written recipe to reproduce an espresso?", "requirement": 2},
    {"text": "How would you check a drink against a written recipe?", "requirement": 2}
  ]
}
```

Supported employment types are `full-time`, `part-time` and `fixed-term`. Work arrangements are `on-site`, `hybrid` and `remote`. Fill the one to six duties, one to five must-haves with a reason for each, and exactly three distinct questions, mapped to the relevant requirement number starting with one. Confirm that the questions each serve a purpose even when they refer to the same requirement. The candidate copy uses the confirmed gross pay and period. Explain variable pay separately in an employer-approved revision when it matters. Keep the ad under 450 words.

## Approve the ad and destinations

1. Run **Review the exact job ad** with the vacancy ID. Use `awaiting review` as the review reference to preview the copy for private employer review. After getting written confirmation, run again with the actual reference and read the exact ad and requirement rationale before approving.
2. Run **Approve a board plan or record listing evidence** with the vacancy ID and a JSON decision. Start with `approve_channels`. Check current eligibility, account access, content requirements, fulfilment of the employer's scope and zero fees on all three to five destinations. The `host` is the exact host of the public job URLs, including any `www` prefix. File the employer's permission to use the approved copy on this exact list.

```json
{
  "action": "approve_channels",
  "approval_ref": "PLAN-04 signed by the hiring manager",
  "channels": [
    {"label":"Shift Board","host":"shiftboard.example","account_ref":"EMP-ACCOUNT-1","terms_ref":"FREE-REVIEW-1","fee_minor":0},
    {"label":"Main Street Jobs","host":"mainstreet-jobs.example","account_ref":"EMP-ACCOUNT-2","terms_ref":"FREE-REVIEW-2","fee_minor":0},
    {"label":"Cafe Hiring","host":"cafe-hiring.example","account_ref":"EMP-ACCOUNT-3","terms_ref":"FREE-REVIEW-3","fee_minor":0}
  ]
}
```

3. The employer posts the approved ad from the named accounts. Have the employer check its existing submissions after an interrupted or uncertain attempt before publishing again. If a board requires a material wording change or the employer changes the ad after destination approval, close out that register and open a new one with **Earlier register for this vacancy** linked. A replacement is covered by the original engagement. If a free channel becomes unavailable, resolve scope and any incomplete delivery with the employer.
4. Record each moderation response or public verification separately. The owner must check the actual public page in a signed-out session, compare it to the approved ad and get a test reference for the employer's application route. Save a dated redacted screenshot or other evidence under the reference you enter. Missing or rejected results remain visible in the register.

```json
{"action":"observe","host":"shiftboard.example","result":"live","on":"2026-12-16","url":"https://shiftboard.example/jobs/tin-fern-barista","signed_out":true,"ad_matches":true,"apply_test_ref":"APPLY-TEST-1","evidence_ref":"PUBLIC-SCREEN-1"}
```

For `pending`, `rejected` or `unavailable` observations supply the host, date, evidence reference and `reason`. Use `unavailable` when a previously verified link fails or its application path stops working. The register retains that URL for closeout.

## Review, close and bill

- Open the **Check reviews and stale listings** run history from the daily routine, or run it on demand. Reviews are due three and seven calendar days after the first verified placement. The watch reads up to 250 open registers ordered by closing date and flags when more exist. For additional work, filter the vacancy records by close date and consult their individual registers.
- Record cumulative employer-deduplicated totals with `{"action":"check_in","day":3,"on":"2026-12-19","ref":"COUNT-D3","applicants":5,"qualified":3}`. For day seven, change the day, date, source and counts. Run the register workflow with `{"action":"show_report"}` to reopen the latest report without editing. The share uses qualified applicants divided by all unique applicants at that check. The employer decides who met the confirmed must-haves and holds the applicant records. Where available, compare the issued service fee plus any separately agreed recruitment spending against qualified applicants as a separate overall cost measure.
- Start closeout with `{"action":"begin_close","reason":"expired","close_ref":"CLOSE-04 confirmed by the employer"}`. Other reasons are `filled`, `withdrawn` and `superseded`. From the employer account, close all live placements and cancel any pending submissions. Recheck what a signed-out applicant sees, including the application route.
- Use `{"action":"close_channel","host":"shiftboard.example","result":"public_closed","on":"2026-12-24","url":"https://shiftboard.example/jobs/tin-fern-barista","signed_out":true,"application_closed":true,"evidence_ref":"CLOSED-SCREEN-1"}`. For an approved channel with no publication, use `never_published`, omit the URL and confirm `"account_checked":true` with a dated reference. For a channel previously marked Pending, also confirm `"submission_cancelled":true`. Where an unverified URL is discovered during closeout, record its public closure on its approved host.
- Move the register to Closed once every destination is accounted for. Leave a board with unresolved access or removal visible on the closeout queue. Where the employer has its own careers page, it also checks that page, the associated form and any search markup or indexing settings.
- Billing drafts the fixed fee once per original vacancy after all approved boards have recorded a verified live posting and the billing month ends. The desk owner reviews, issues and supplies the invoice in Money. If a linked replacement completes an undelivered original, review both registers and draft the agreed original fee manually after checking for any existing invoice.

Live board eligibility, fees, login, publication, dummy submissions, moderation and removals stay with the employer. The playbook validates the recorded evidence and URL host. It receives no board response or screenshot automatically. English is the checked copy format. Translation, structured data and legal, privacy or local pay advice require separate human review.
