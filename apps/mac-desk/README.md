# Mac Desk

Mac Desk connects Chausar to Contacts, Notes, Mail, Messages and Location Services on the Mac running the engine. It is optional and requires macOS 14 or later. Keep that Mac unlocked to review requests. It does not run on a remote Linux engine.

## Connect

1. Run `apps/mac-desk/build.sh` from the repository on a Mac with Xcode Command Line Tools and Node. This compiles the scripts and Swift app, signs the bundle locally, verifies its signature and writes `dist/mac-desk/desk.json`. Leave the app where you built it.
2. In **Connections → MCP tools → Import MCP settings**, choose the file option. Paste the full path printed by the build. Preview, select **Mac Desk**, import and press **Check**. The ten actions below should appear. Discovery does not request access to Mac records.
3. Connect it only in a private workspace you trust. The local review cannot verify which person or AI started a request. A search or read can share personal data with the workspace and its AI. Keep Chausar’s review on for changes.
4. Try “Find contacts named Example” or “Find notes with Project in the title”. Read each request on this Mac before approving. Cancel declines. Each request has an 80-second approval window. The first use of an action can also trigger a Mac permission prompt. Review access under **System Settings → Privacy & Security → Contacts**, **Automation** or **Location Services**.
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
| `read_mac_messages` | None. Paste the recent text you choose into the local review window | Shares one plain text excerpt from a Messages conversation |
| `send_mac_message` | One iMessage email address or international phone number in `to` and the full `text` | Passes the approved text to Messages for one verified, existing direct iMessage recipient |
| `get_current_location` | None | Latitude, longitude, accuracy in meters and capture time from one fresh location fix |

Queries need 2 to 120 characters. Use plain text of up to 200 characters for titles and subjects and 4,000 for bodies. Search IDs stay valid for at most ten minutes within one connection. The connector remembers at most 100 matching items. Search again if an item changes, the connector restarts or a selection expires.

Mail and Notes can sync with your accounts. If the connection drops while saving a note or opening a draft, check that app before trying again.

## Messages and location

- To share recent Messages, copy the text you want from one conversation in Messages and paste it into the Mac Desk review window. You can edit the selection before pressing **Share once**. The helper does not look up history, read attachments, monitor the clipboard or require Full Disk Access. The excerpt is limited to 4,000 UTF-16 code units. The helper returns exactly the text you shared, with no inferred sender or time.
- To send an iMessage, open Messages first. **Verify address** allows Mac Desk to check the exact address in Messages using Automation. Review the verified address and the full text, then choose **Send once**. Mac Desk rechecks the address before sending. Group chats, new conversations, SMS and RCS sending are outside this action. The text limit is 4,000 UTF-16 code units. A successful reply means Messages accepted the send command. If the outcome is uncertain, check the conversation before trying again.
- To share location, choose **Share once** and permit Location Services if prompted. Mac Desk asks for a single fix and gives it up to 20 seconds within the request’s approval window. A fresh approval is required for every request. Mac Desk keeps no history of fixes or Messages excerpts. The workspace and its AI receive any result you share, and the workspace may retain it in the conversation.

## Offline checks

Run the Swift checks in the repository on a Mac with Command Line Tools.

```sh
apps/mac-desk/test.sh
```

The Swift checks use invented data and an AppleScript that echoes its arguments. They exercise tool discovery, consent, result handling, recipient changes and stale fixes without contacting personal apps or Location Services. System permission prompts and live app operations require separate testing on a disposable Mac account.
