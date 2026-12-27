# Bring selected WhatsApp texts into Inbox

Use **Connections → WhatsApp linked device** to pair your own phone. This is a separate, read-only connection. The WhatsApp Business connector still uses Meta credentials and has its own permissions.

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

The picker checks up to 100 recent [incoming messages](https://waha.devlike.pro/docs/how-to/chats/) across chats. It shows sender IDs and dates. Import checks up to 100 recent messages for the selected sender. Only direct incoming texts from whole seconds after linking are eligible. Groups, media, outgoing messages and earlier history are skipped. A chat may show a WhatsApp ID instead of a phone number. Older messages can fall outside these windows. Repeat the import manually for new texts. Repeating it on the same connection skips duplicates.

Use **Open Inbox** to read and organize the conversation. Reply from your phone. This connector offers no sending action.

## Disconnect

Choose **Unlink** to remove local access and request deletion of that WAHA session. Imported Inbox messages stay in the workspace. If deletion cannot be confirmed, remove the device in WhatsApp's **Linked devices** and check the session in your WAHA dashboard. Do this too if the computer was offline during expiry, lost, or restored from a backup. Changing the linked number requires a new connection.

## Local verification

For OB-communications-004, the Rust integration suite (`cargo test -p chausar-connect --test whatsapp_device`) uses a loopback WAHA stand-in, fictional messages and a controlled clock. It covers confirmation, expiry, cancellation, isolation, cleanup, and read-only import. The UI tests in `ui/tests/unit/whatsapp-device.test.ts` exercise code refresh and timeout. With the CLI and UI built, run `npm run e2e -- --workers=1 --trace=off whatsapp-device.spec.ts` from `ui` for the owner flow against the local stand-in. These checks require no WhatsApp account and do not establish live compatibility.
