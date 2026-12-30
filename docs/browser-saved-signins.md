# Saved browser sign-ins on this computer

The owner enters the site, username and password directly in the desktop app. Each managed browser profile in the selected workspace has a separate list. The site must be an exact HTTPS origin. The list shows its canonical ASCII form and includes a port when it differs from the HTTPS default. Only one sign-in can be saved per origin in a profile.

Open the list by unlocking that profile. An unlock belongs to the current desktop connection, workspace and profile. A new connection starts locked, including when the desktop reconnects to an engine that kept working in the background. The desktop renews its private connection lease while connected. When the desktop detects that this lease ended, its native shell tells every open desktop window to clear sign-in lists and drafts, including in the background. Profile reset and account change events also clear affected editors as soon as the app receives them. Delayed replies from an earlier unlock cannot put the list or draft back. The engine retires the lease when the desktop disconnects or replaces it, with a 15-second lease limit after a sudden loss of contact.

A profile also locks after five minutes without a successful edit, creation, deletion or import that adds a sign-in. Reading the list does not extend the unlock. A locked list is empty. The unlocked list shows the site and last change time, with the username and password masked. To edit a sign-in, enter the complete replacement. To remove one, select the site in the unlocked list and confirm the deletion.

If a reply goes missing, unlock and check the list before making the change again. After an interrupted replacement, the same open editor can tell whether the entry has changed, stayed the same, or disappeared. Another edit could also have changed that entry. If unsure which details are saved, enter the intended replacement again. The comparison uses only the opaque entry and revision references in memory. It keeps no site address or credentials while locked and clears those references when you close or switch profiles, reset the profile, or change the signed-in account.

## Using a saved sign-in

In the desktop app, open a private tab with the same browser profile selected. Click a blank sign-in field on the site, expand **Saved sign-ins**, unlock and choose **Username** or **Password**. Read the HTTPS address on the button before filling. The website can read the selected value immediately. Check the form and submit it yourself.

Only a focused field in the main frame of a conventional same-origin POST form with a single current-password input is eligible. The field must be visible and marked for the chosen purpose. The desktop sends only the selection and references. The engine rechecks the document, site, unlock, revision and exact node before assigning a value. No automatic submission or retry occurs. For other forms, passkeys and payment verification, complete the step privately yourself.

## Importing from a CSV file

Unlock the destination profile, expand **Import sign-ins from CSV**, check the profile and workspace names, then select **Choose CSV and import**. Choosing a file starts the import. Cancelling keeps the existing list. Keep the original file private. It contains readable passwords and Chausar leaves it in place.

Choose a regular UTF-8 file up to 256 KiB with a header and up to 2,000 data rows. Use commas and at most 64 columns. The required columns are `url` (also accepted as `website` or `origin`), `username` and `password`. For an owner-selected Bitwarden CSV, the complete set of `login_uri`, `login_username` and `login_password` works as well. If a `type` column is present in that format, only login rows are eligible. Mixed headers are rejected. Notes and verification codes are ignored. Column names ignore case and surrounding spaces. A quoted value may contain commas and uses two double quotes for a literal double quote. An ambiguous header, malformed record or inconsistent column count rejects the whole file before any changes.

Chausar keeps the HTTPS site and port from a login URL and drops its path, query and fragment. Existing entries always win. If a new site occurs more than once, all its rows are skipped. Invalid sites and invalid credentials are skipped. Each profile holds up to 200 sign-ins. The app reports how many rows it saved and how many it skipped for each reason. If confirmation is interrupted, unlock and check the list before trying again.

## Desktop operations

The registered sign-in operations require the authenticated desktop connection on the host. The engine opens a separate loopback port and creates a fresh Ed25519 key on every launch. Before sending the owner token, attachment proof or request body, the native shell checks the current engine record and authenticates the connection using TLS 1.3 and the raw public key from the owner-only endpoint file. If the key or engine identity changes, the shell drops the request and retires the connection. It never retries an import automatically. Paired devices, relayed requests, agents, workflows and approval replay cannot use them.

The lease protects the app across disconnects and restarts. The local owner token and desktop proof rely on the host user's file permissions. Processes running as that same operating system user may be able to read those files and open their own attachment.

| Operation | Input | Output |
| --- | --- | --- |
| `browser.saved_signins_list` | `{profile}` | `{locked, entries}` |
| `browser.saved_signins_unlock` | `{profile}` | `{ok: true}` |
| `browser.saved_signins_lock` | `{profile}` | `{ok: true}` |
| `browser.saved_signins_create` | `{profile, origin, username, password}` | Entry |
| `browser.saved_signins_update` | `{profile, id, revision, origin, username, password}` | Entry |
| `browser.saved_signins_delete` | `{profile, id, revision}` | `{ok: true}` |
| `browser.saved_signins_fill` | `{profile, id, revision, origin, tab, document, field}` | `{ok: true}` |
| `browser.saved_signins_prepare_import` | `{profile}` | `{ticket}` |
| `browser.saved_signins_import` | `{profile, ticket, csv}` | `{imported, existing, duplicate, invalid, full}` |

The editor requests import with only the profile and workspace. The native shell prepares a single-use ticket before opening the picker and sends the selected contents directly to the engine. A new selection replaces the prior ticket. Locking, a changed unlock or connection, a profile reset or a host identity change invalidates it. Selecting a file does not extend the unlock. The path, ticket and file contents stay out of the editor. Only the import request may use the larger 2 MiB encoded request limit.

Each entry contains `{id, revision, origin, updated_at}`. The revision changes on each successful replacement and guards both edit and deletion. None of these operations returns a username or password, or triggers a page visit. Only an explicit fill can change a private page.

The kernel vault seals the origin separately from the credentials. Listing opens only the sealed origin and returns it only to the unlocked local desktop view. The vault name contains scoped identifiers and a record revision. The app keeps sign-in data out of activity, approvals, backups and workspace transfers.

Forgetting or emptying a complete browser profile on the host removes its saved sign-ins and locks its list. Clearing one live site's page data is separate. The saved sign-in can be removed from the local list. Logical deletion removes the sealed records from the active SQLite database, with secure deletion enabled during the delete. Older filesystem copies, write-ahead logs and drive behavior are outside that guarantee.
