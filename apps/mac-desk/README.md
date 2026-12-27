# Mac Desk

Mac Desk connects Chausar to Contacts, Notes and Mail on the Mac running the engine. It is optional and requires macOS 14 or later. Keep that Mac unlocked to review requests. It does not run on a remote Linux engine.

## Connect

1. Run `apps/mac-desk/build.sh` from the repository on a Mac with Xcode Command Line Tools and Node. This compiles the scripts and Swift app, signs the bundle locally, verifies its signature and writes `dist/mac-desk/desk.json`. Leave the app where you built it.
2. In **Connections → MCP tools → Import MCP settings**, choose the file option. Paste the full path printed by the build. Preview, select **Mac Desk**, import and press **Check**. The seven actions below should appear. Discovery does not request access to Mac records.
3. Connect it only in a private workspace you trust. The local review cannot verify which person or AI started a request. A search or read can share personal data with the workspace and its AI. Keep Chausar’s review on for changes.
4. Try “Find contacts named Example” or “Find notes with Project in the title”. On this Mac, read the request before choosing **Share once**, **Add note** or **Open draft**. Cancel declines. Each review expires after 80 seconds. The first use can also trigger a Mac permission prompt. Review access under **System Settings → Privacy & Security → Contacts** or **Automation**.
5. Disconnect by removing the server in Chausar. Revoke system access separately in Privacy & Security. If the app moves, remove the old server and rebuild and import again.

## Actions

| Action | Input | Result |
| --- | --- | --- |
| `search_contacts` | A name in `query` | Names, first email addresses and first phone numbers of up to ten matches |
| `search_notes` | Title text in `query` | Up to ten matching private, unlocked titles and temporary IDs among the first 100 notes |
| `read_note` | An `id` from that search | Up to 8,000 characters of plain text |
| `add_note` | A `title` and `body` | Adds a note in the default account’s default folder. Shared folders are refused |
| `search_mail` | Subject or sender text in `query` | Up to ten subjects, senders and temporary IDs among the first 100 messages in the combined inbox |
| `read_mail` | An `id` from that search | Up to 8,000 characters of plain text without attachments |
| `open_mail_draft` | One plain email address in `to`, a `subject` and a `body` | Opens a draft in Mail. Review the sending account and any signature there. Only you can send it |

Queries need 2 to 120 characters. Use plain text of up to 200 characters for titles and subjects and 4,000 for bodies. Search IDs stay valid for at most ten minutes within one connection. The connector remembers at most 100 matching items. Search again if an item changes, the connector restarts or a selection expires.

The connector uses the Contacts framework and typed Apple events. It has no send, delete or edit action. Mail and Notes can sync with your accounts. If the connection drops while saving a note or opening a draft, check that app before trying again.

## Offline checks

After building, run these commands in the repository. The second check requires the built Chausar app and engine. Neither check reads personal records.

```sh
apps/mac-desk/test.sh
(cd ui && ./node_modules/.bin/playwright test tests/e2e/mac-desk.spec.ts --workers=1)
```

The Swift checks use invented data and an AppleScript that echoes its arguments. The engine test imports, discovers and removes the signed app. System permission prompts and live app operations require separate testing on a disposable Mac account.
