# Saved browser sign-ins on this computer

The owner enters the site, username and password directly in the desktop app. Each managed browser profile in the selected workspace has a separate list. The site must be an exact HTTPS origin. The list shows its canonical ASCII form and includes a port when it differs from the HTTPS default. Only one sign-in can be saved per origin in a profile.

Open the list by unlocking that profile. An unlock belongs to the current desktop connection, workspace and profile. A new connection starts locked, including when the desktop reconnects to an engine that kept working in the background. The desktop renews its private connection lease while connected. When the desktop detects that this lease ended, its native shell tells every open desktop window to clear sign-in lists and drafts, including in the background. Profile reset and account change events also clear affected editors as soon as the app receives them. Delayed replies from an earlier unlock cannot put the list or draft back. The engine retires the lease when the desktop disconnects or replaces it, with a 15-second lease limit after a sudden loss of contact.

A profile also locks after five minutes without a successful edit, creation or deletion. Reading the list does not extend the unlock. A locked list is empty. The unlocked list shows the site and last change time, with the username and password masked. To edit a sign-in, enter the complete replacement. To remove one, select the site in the unlocked list and confirm the deletion.

If a reply goes missing, unlock and check the list before making the change again. After an interrupted replacement, the same open editor can tell whether the entry has changed, stayed the same, or disappeared. Another edit could also have changed that entry. If unsure which details are saved, enter the intended replacement again. The comparison uses only the opaque entry and revision references in memory. It keeps no site address or credentials while locked and clears those references when you close or switch profiles, reset the profile, or change the signed-in account.

The six registered operations require the authenticated desktop connection on the host. They run through a dedicated ingress. Paired devices, relayed requests, agents, workflows and approval replay cannot use them.

The lease protects the app across disconnects and restarts. The local owner token and desktop proof rely on the host user's file permissions. Processes running as that same operating system user may be able to read those files and open their own attachment.

| Operation | Input | Output |
| --- | --- | --- |
| `browser.saved_signins_list` | `{profile}` | `{locked, entries}` |
| `browser.saved_signins_unlock` | `{profile}` | `{ok: true}` |
| `browser.saved_signins_lock` | `{profile}` | `{ok: true}` |
| `browser.saved_signins_create` | `{profile, origin, username, password}` | Entry |
| `browser.saved_signins_update` | `{profile, id, revision, origin, username, password}` | Entry |
| `browser.saved_signins_delete` | `{profile, id, revision}` | `{ok: true}` |

Each entry contains `{id, revision, origin, updated_at}`. The revision changes on each successful replacement and guards both edit and deletion. None of these operations returns a username or password, triggers a page visit, imports sign-ins or fills in a form.

The kernel vault seals the origin separately from the credentials. Listing opens only the sealed origin and returns it only to the unlocked local desktop view. The vault name contains scoped identifiers and a record revision. The app keeps sign-in data out of activity, approvals, backups and workspace transfers.

Forgetting or emptying a complete browser profile on the host removes its saved sign-ins and locks its list. Clearing one live site's page data is separate. The saved sign-in can be removed from the local list. Logical deletion removes the sealed records from the active SQLite database, with secure deletion enabled during the delete. Older filesystem copies, write-ahead logs and drive behavior are outside that guarantee.
