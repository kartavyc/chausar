# Hiring review desk for small businesses

Use this desk when an employer already has applications for one vacancy and wants to review the same job duties across the batch. The employer owns the originals, reviewer access and every shortlist and interview choice. See the [fictional blind worksheet](samples/blind-worksheet.md).

## Set up a role

1. Preview the playbook. Enter the fixed fee, due days and accountant-confirmed tax settings. Use an owner-controlled workspace for this service. Keep the optional employer mailbox disconnected for local practice. The optional inquiry routine uses only the employer inquiry table and prepares at most one requested business reply per inquiry, with a separate outreach approval. It never reads application data.
2. Open a role engagement and agree the batch, fee, reviewer and private handoff in writing. Confirm the employer's notice, withdrawal route and retention process. Review the signed brief with the employer before using **Open**. Mark fictional engagements as practice. Mark a live engagement's practice field false only when its employer record and accepted quote are in place.
3. Enter exactly three criteria in the role's **Three approved role tasks and questions** JSON field. Use distinct short uppercase keys. Include a concrete duty and one common interview question per key. A criterion entry looks like this.

   ```json
   {"key":"LOG","task":"Maintain a dispatch log","question":"How do you spot a missing pickup entry?"}
   ```

   Decline the service if the employer insists on a personal filter or wants the desk to take an employment decision. If the work changes, move the role to scoping with **Revise**, record the new brief and open it again after the employer signs off.

## Intake and review

1. In the employer's private system, confirm the applicant's permission for the particular role. Keep the raw materials, actual consent document, identity mapping and contacts in that system. Compare source copies there and use one stable opaque intake token for that applicant on that role across all submissions. Use a distinct blind review code. Both tokens use `APP-XXXXXXXX` with eight uppercase letters or digits. Use opaque references for permission and blinding. Enter the earlier of the consent and retention cutoffs with an explicit time zone.
2. Create a dedicated Chausar **Person** record with a unique pseudonym as its sole detail. Link it in **Dedicated pseudonymous person record** on one blind application. Keep this record separate from any real contact record. The privacy record ID is the workflow input `subject_id` and is also what the owner later previews for workflow erasure.
3. A human reads and redacts materials before putting them into the application. Remove names, contact details, photographs, ages, dates of birth, home locations, family details, personal organisations and indirect clues that are unrelated to the duty. Spot-check the remaining excerpt against its original locator. Set the blinding reference and use **Confirm** only once the application is ready for review.
4. In **Redacted evidence observations**, enter up to twelve JSON rows with fields `criterion`, `source`, `locator` and `excerpt`. Sources are `application`, `answer` or `work_sample`. Locators use uppercase letters, digits and hyphens. Keep the locator map in the employer's system. Enter short plain-text excerpts. Omit an unusable passage so the worksheet shows the gap. Keep conflicting passages with their separate locators.

   ```json
   [{"criterion":"LOG","source":"application","locator":"DOC-A-P2-L4","excerpt":"Recorded outgoing parcels on a shift dispatch sheet."}]
   ```

5. Run **Review one blind application** with `subject_id`. Before choosing anything, compare evidence with the employer's originals and check that each common question still refers to the task. The worksheet groups by the brief's task order, collapses exact copies and surfaces multiple passages for the same task. Resolve conflicting intake tokens in the employer's system and withdraw extra records. The desk leaves gaps open.
6. Use **Record my shortlist choice** only to record the employer's own choice. Start a fresh review to use **Record my interview choice** after a current shortlist. **Leave unchanged** records neither choice. The desk reports a stale choice when either record version changes and rechecks versions, consent, time and duplicate count after the question is answered. Use a fresh worksheet before relying on a choice. A review run expires after eight hours. Candidate contact, interview scheduling, feedback and subsequent decisions remain in the employer's system.

The employer's acknowledgement of the private handoff belongs on the role. Use **Hand off**, then review the one draft for the completed billing period in Money and issue it yourself. Role handoff closes the active worksheet so plan any remaining review before handoff. The operational dashboard reports batch activity and withdrawal work. It does not report applicant outcomes as performance or generate a decision list.

## Withdrawal and deletion

1. Move the application to **Withdrawn** as soon as you receive withdrawal or reach the agreed cutoff. Cancel or close any waiting review run for its privacy record. Ask the employer to reconcile any prior interview arrangements and copies. For a batch withdrawal, repeat these steps separately for each affected record.
2. Save the application ID for this procedure. While its privacy record still exists, use **Forget a person** with the dedicated pseudonymous Person record ID and read the preview. Confirm only when the scope matches the applicant. This is the workspace-wide privacy operation. Using a dedicated Person ID ties applicant workflow runs to the subject and lets the workflow privacy hook clear them, including open questions. If the preview shows real contact data or unrelated records, stop and resolve the links with the employer's privacy owner before confirming.
3. Review and confirm **Erase fields** on the single withdrawn application ID. Supply exactly these fields.

   ```json
   ["review_code","role","subject","intake_key","consent_ref","valid_until","blind_ref","evidence","decision"]
   ```

4. Verify the erasure report, search for the former blind code, and check that the application fields and old run contents are gone. Use **Mark erased** after those checks. Audit metadata can remain about the cleanup. Have the employer verify their own source, mapping, downloaded copies and backup handling under the agreed terms. Erasing fields is the record-level step. The separate privacy operation handles the workflow run copies.

## Operational limits

Blinding and consent verification rely on the employer and the desk operator. The worksheet checks a constrained format and some obvious identifier patterns. It cannot certify de-identification, distinguish identities across mismatched tokens or verify what a passage claims. Redacting an excerpt is different from granting access to it. Treat generic CSV exports as containing the full workspace record. Whoever can open the workspace records or workflow history can see the stored excerpts. The desk agents have no applicant tools or role in review. Keep generic write access restricted to trusted operators and rely on the standard workflow path, with its human answer and version checks, to record decisions.

You enter excerpts and source pointers manually. There is no CV upload, OCR, applicant tracker or calendar integration. Exact consent text, erasure of employer-held systems and handling of older backups remain the employer's responsibility. This is a service workflow, with employment and privacy terms agreed independently by the employer.
