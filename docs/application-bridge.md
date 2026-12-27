# Reviewed applications through a local employer adapter

The default is a manual handoff. The candidate applies on the employer's site. Their report counts separately from applications confirmed by an employer.

On macOS or Linux, an operator with permission from one employer can connect a local adapter to that employer's documented submission service. Chausar supplies the client and the receipt checks. The operator supplies the adapter, its private journal and the employer's authorised connection. Public job listings alone give no permission to submit. This route never signs in as the candidate, drives a browser or connects to a URL from an advert.

## Set up one board

1. Run the trusted adapter under the account that owns the engine home. Listen on the Unix stream socket `$CHAUSAR_HOME/applications.sock` inside a private engine directory. Restrict access to that account. The client checks the peer user ID against the owner of the engine home. Keep the directory and account under the operator's control. Anyone running as that user is inside this trust boundary.
2. Set `CHAUSAR_APPLICATION_BRIDGE='{"workspace":"ws_example","board":"cedarplain"}'` on the engine process, replacing the fictional workspace ID and board slug, and restart. No credentials, remote endpoints or commands belong here. Removing the variable disables the route after restart.
3. As owner, call `careers.site_allow` in that workspace with the employer's posting URL, `allowed: true` and a note identifying the permission. Check `careers.sites`. Both permission and configured support are necessary. Only a posting exactly like `https://job-boards.greenhouse.io/cedarplain/jobs/4001` with the configured slug and a numeric job ID qualifies. Other boards, URLs with query parameters and unsupported sites stay manual.
4. Prepare the tailored files and answers after allowing the board. Review the application and its destination with the candidate. A new route or changed pack requires a new review. The candidate can approve sending on their private page. Alternatively the owner records the candidate's complete affirmative reply to this exact request with `careers.statement_add`, then calls `careers.application_approve` with the application ID, fingerprint, statement ID and quote. Accepted replies are “Yes”, “Haan”, “हाँ” or “Yes, submit this application”. The statement must belong to the candidate, be current and cover only this version.
5. The owner separately chooses **Send it** on the reviewed application. This calls `careers.application_submit` with the exact ID and fingerprint. No assistant, workflow, standing permission or recorded candidate answer triggers delivery. The engine checks consent, the employer, the still-open job, the approved documents, their bytes and the answers before writing to the socket.

## Protocol for the operator

One connection carries one UTF-8 JSON request followed by a newline and a write shutdown. Reply with a single JSON object of at most 8192 bytes and close the connection within 30 seconds. The exchange below uses fictional IDs and abbreviated file data.

```json
{
  "operation": "submit",
  "binding": {
    "protocol": "chausar.application/1",
    "workspace": "ws_example",
    "key": "verified:application:app_example:PACK_DIGEST",
    "application": "app_example",
    "candidate": "cand_example",
    "opportunity": "opp_example",
    "posting": "https://job-boards.greenhouse.io/cedarplain/jobs/4001",
    "fingerprint": "PACK_DIGEST"
  },
  "payload": {
    "files": {"cv": {"sha256": "FILE_DIGEST", "base64": "FILE_BYTES"}},
    "answers": [{"question": "Office?", "answer": "Bengaluru"}]
  }
}
```

The optional `letter` has the same shape as `cv`. Keep identifiers local. Use only the approved files and answers to apply. Verify the posting, candidate and file digests. Stop if a required field or permission is missing. Never invent answers. Journal the full binding before attempting delivery, deduplicate by workspace and key, and never repeat an unresolved attempt. The adapter must match an actual employer acceptance and reference to this exact submission before returning `{"status":"accepted","binding":BINDING,"reference":"CEDAR-41"}` where `BINDING` is the original object. The reference must be 1–128 ASCII letters, digits or characters from `-_.:/`. Keep credentials in the adapter's own secret store. Return no secrets or personal details.

## Checking an interrupted submission

A connection failure before a write allows the owner to correct the setup and send again. Once delivery might have happened, missing, malformed or mismatched proof leaves the application uncertain. Restart never sends it again. If the receipt was already committed, startup finishes the application from that proof.

Choose **Check application status**. For a bridge application the existing `careers.application_settle` input `{"id":"app_example","arrived":true}` requests proof of arrival. A typed reference or manual negative answer is refused. The adapter receives only `{"operation":"status","binding":BINDING}`. Read the local journal without resubmitting or contacting the employer. Only the same bound acceptance can settle the existing receipt. If a restored copy lost the receipt, Chausar can recover one from this proof. Its request records the status check and its attempt count is zero because this engine made no new submission. A missing journal entry, a conflicting receipt or an unverifiable answer leaves the application uncertain. Do not resubmit. Restore the original authorised adapter and journal if needed. The generic receipt screen cannot override the result.

Run `cargo test -p chausar-careers --test submission_bridge` for a synthetic local example. It uses a temporary engine and a socket listener with invented replies.
