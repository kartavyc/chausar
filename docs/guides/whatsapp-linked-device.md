# Bring selected WhatsApp texts into Inbox

Use **Connections → WhatsApp linked device** to pair your own phone. Only the owner can review and send individual replies through this connection. The WhatsApp Business connector still uses Meta credentials and has its own permissions.

## Before linking

Use a private installation of [WAHA](https://waha.devlike.pro/docs/overview/quick-start/) on the computer running the Chausar engine. WAHA is an unofficial bridge. It holds a linked device's credentials and can read and store messages outside the chat you choose for Inbox. WhatsApp may restrict your account. Use a number and machine you control, and check who can access the computer, backups and workspace.

* Choose a WAHA release supporting [named sessions](https://waha.devlike.pro/docs/how-to/sessions/) and the [GOWS engine](https://waha.devlike.pro/docs/engines/gows/). Set `WHATSAPP_DEFAULT_ENGINE=GOWS` and configure a strong, private `WAHA_API_KEY`. A setup limited to the `default` session will not work.
* Bind the API to loopback only. For Docker, publish the port as `127.0.0.1:3000:3000`. Keep the dashboard private, disable media downloads with `WAHA_API_DOWNLOAD_MEDIA=false`, and use persistent storage protected like your phone. Avoid shared instances and global webhooks.
* Chausar contacts only `http://127.0.0.1` on the port you enter. Use a dedicated local instance you trust. Its API key can control other sessions on that instance. Chausar stores the key in its vault and chooses a new session name for each connection in each workspace.

## Pair your phone

1. As the owner, open the destination workspace. Go to **Connections → WhatsApp linked device → Link a device**.
2. Enter the local WAHA port and API key. Choose **Show QR code**. Keep the code private.
3. On your phone, open WhatsApp → **Linked devices → Link a device** and scan the current code. Leave the panel open until it shows the linked number. Verify the number before importing anything.
4. Choose **Done**. Use **Check** to verify the link later. Chausar also checks the session identity periodically without reading chats.

Only a working session with a confirmed number can finish pairing after a QR has been issued. The panel refreshes the code during the two-minute attempt. Closing the panel hides the code. **Continue setup** resumes the same attempt. **Cancel setup** ends it immediately. An expired attempt cannot be reused. Choose **Unlink**, then start again. Pairing by phone code, passkey challenges and confirmation codes are unsupported.

## Choose what to share

Select **Choose a direct chat**, pick the sender and choose **Add to Inbox**. Check the workspace name first. People and automations with Inbox access can read the imported messages.

The picker checks up to 100 recent [incoming messages](https://waha.devlike.pro/docs/how-to/chats/) across chats. It shows sender IDs and dates. Import checks up to 100 recent messages for the selected sender. Only direct incoming texts from whole seconds after linking are eligible. Groups, media and earlier history are skipped. Outgoing texts are skipped by default. A chat may show a WhatsApp ID instead of a phone number. Older messages can fall outside these windows. Repeat the import manually for new texts. Repeating it on the same connection skips duplicates.

To include manual replies from your phone, select the option to include sent texts for that chat. It applies only to this import. An unquoted response can follow your most recent imported text. A quote still points to the matching earlier message, including a reply sent through Chausar. Unknown quotes and ambiguous times stay unlinked.

## Review a reply

Choose **Open Inbox** and open the direct chat. Write a text or ask for a draft. Choose **Review WhatsApp reply**, check both numbers and the entire text, then choose **Send this WhatsApp reply**. Editing the text or changing the conversation requires a new review. Only a direct incoming chat with a verified phone number is eligible. Reply on your phone if you see only a WhatsApp ID or the bridge cannot confirm that groups are disabled.

Use **Attach a file** to include one finished file from this workspace, up to 16 MB. Open the file in the picker, select **Attach this version**, and check the name, version and type alongside the words and both phone numbers. A reply with a file goes as one WhatsApp document with your text as its caption. This requires a GOWS installation with WAHA's [Send File](https://waha.devlike.pro/docs/how-to/send-messages/) API. Choose the file again if it changes or loses permission to be shared. Review expires after ten minutes and must be repeated if the engine restarts before the reply is sent.

Quiet hours and outreach checks apply. Automatic sends, new conversations, group posts and scheduled replies are unavailable on the linked device. If the result is unclear, check the chat on your phone and settle the receipt in Activity. Relinking the same number does not clear an unresolved receipt.

Before sending, Chausar checks the selected chat again, including replies from your phone, from the second of the incoming message you reviewed. If the chat changed or WAHA cannot return a complete, readable list within the 100-message limit, nothing is sent. Check the chat on your phone and import it again from Connections before reviewing a reply. To bring in a phone reply, select the option to include sent texts. The send check itself files only a stop request, which also blocks later replies. The check depends on what WAHA has received by then.

## Disconnect

Choose **Unlink** to remove local access and request deletion of that WAHA session. Imported Inbox messages stay in the workspace. If deletion cannot be confirmed, remove the device in WhatsApp's **Linked devices** and check the session in your WAHA dashboard. Do this too if the computer was offline during expiry, lost, or restored from a backup. Changing the linked number requires a new connection.

## Local verification

For OB-communications-004 and OB-communications-021, the Rust integration suites (`cargo test -p chausar-connect --test whatsapp_device` and `cargo test -p chausar-outreach --test linked_whatsapp`) use loopback WAHA stand-ins, fictional messages and a controlled clock. They cover owner review, partial checks, revocation during dispatch, phone replies, and receipt replay after restart. The UI tests in `ui/tests/unit/whatsapp-device.test.ts` exercise code refresh and timeout. With the CLI and UI built, run `npm run e2e -- --workers=1 --trace=off whatsapp-device.spec.ts` from `ui` for the owner flow against the local stand-in. These checks require no WhatsApp account. Live phone compatibility remains unverified.
