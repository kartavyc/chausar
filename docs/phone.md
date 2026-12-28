# Phone calls in Inbox

Use **Inbox → Phone calls** to place one requested service call or to speak once on a live incoming call. Twilio reads the words you approve in English or Hindi. On an outgoing call you can also invite one optional spoken reply and, if the caller opts in, approve one response on that same call. Leave that option clear for a message that plays once and hangs up.

The phone line uses typed messages and Twilio speech. Chat voice uses the device microphone for dictation and can read answers aloud with the device's voices. Chat dictation uses the local speech setup or OpenAI if you enable it in voice settings. The phone line has its own setup and consent. Chausar never redials a recipient automatically. Caller ID can be spoofed, and a completed call may have reached voicemail. Keep sensitive information out of calls and use another channel for emergencies.

## Connect a line

1. Use a dedicated Twilio account or subaccount with Programmable Voice, billing, permission to call the destination and an existing voice number. Trial accounts may restrict destinations. Set geographic and spending limits in Twilio.
2. Enter the **Account SID**, **Twilio auth token** and Twilio number in **Inbox → Phone calls**. Use the full international number starting with `+` and the country code. The token grants broad access to the account. Use a trusted engine, which saves the token in its vault. To rotate credentials in Chausar, disconnect the line and reconnect with the new token.
3. For incoming calls, enable **Show incoming calls and let me reply on the line**. Create a TwiML Bin in Twilio using the XML shown in Inbox. Choose the interface language before copying. On the dedicated number select the Bin under **A call comes in** and save. This replaces how that number answers. Check for existing application, forwarding or recording rules. Leave the box clear for outbound only.
4. Choose **Verify and connect**. Chausar checks that the exact number belongs to the account and supports voice. For incoming calls it checks that a voice URL exists. Check the Bin contents and routing in Twilio yourself. Each workspace can connect one line, and each account and number can belong to one workspace on the same engine. Line setup stays with that engine when a workspace moves.

**Disconnect phone line** removes the local binding and token. To stop Twilio from answering and billing incoming calls, change the number's route in Twilio. Manage active calls, the number and account billing there after disconnecting.

## Set up the public callback

The optional spoken reply requires a public HTTPS callback on the engine that owns the connected line. The same setup also lets Twilio report call status for ordinary outgoing calls and provides evidence you can use to verify a call if its submission acknowledgement is lost. The incoming-call TwiML Bin is a separate setup.

Set `CHAUSAR_PHONE_CALLBACK_ORIGIN` in the engine's environment to a public HTTPS origin with a domain name. Supply the origin alone, with no path beyond the root, query, fragment or credentials. Run the engine where Twilio can reach it over HTTPS, either directly or through a proxy. If the proxy forwards the public hostname, allow that hostname with `--host` or `CHAUSAR_HOSTS`. Forward POSTs under `/hooks/connect/phone/` to that same running engine, preserving the path, query and form body. Keep callback query strings and bodies out of proxy and application logs. The query carries a private proof and the speech callback can contain the caller's words.

Chausar generates the per-call URLs and sends them to Twilio. Keep the engine running and the Phone calls panel open for the optional reply. The checkbox can appear as soon as the engine recognizes the configured origin. Confirm public reachability, TLS and routing separately.

## Review and place one call

Open **Permission for one service call** to check the person's agreement or record where they agreed and their exact words. Chausar needs their own agreement for this number, recorded for channel `call` and purpose `service`. An incoming call alone gives no permission to speak. A withdrawal, suppression, forgotten address or Inbox opt-out blocks speech. Outgoing calls also respect Inbox quiet hours.

Enter a full international number and up to 300 characters on one line. Choose the language and, if wanted, select **Offer the caller one optional spoken reply**. Choose **Review call and cost**. Chausar sends both numbers to Twilio for a voice rate. Review places no call. Check the numbers, account, words, language, spoken disclosure and the rounded-up one-minute voice estimate. When offering a reply, also check the prompts about transcription and the callback address. Twilio may charge for speech synthesis and transcription as well as voice time. Taxes, billing increments and other fees may apply. The estimate covers the quoted voice rate and does not cap charges. Chausar blocks speech if the rate is missing or ambiguous.

Choose **Approve and call once**, or **Approve one call with a reply** if you offered one. Only the owner can approve. Chausar rechecks the line, permission and price. Review again if the details change, you open another review for the line or five minutes pass. A confirmed submission uses the agreement even if nobody answers. The workspace limit is ten confirmed openings or incoming replies in 24 hours. Abandoned outgoing attempts also count toward that limit.

## Read and answer the optional reply

Use the owner session on the computer running the engine. Twilio plays your opening, explains the optional transcription and asks the caller to press **1**. Only that keypress on the verified call opens the speech step. The caller can decline by hanging up or doing nothing. A wrong key or no usable speech ends the exchange.

Twilio turns one short reply into text and sends it to Chausar. When the text arrives, you have up to 22 seconds to review a response, possibly less if the call ends sooner. Read the text in **Private phone conversation**, enter up to 300 characters on one line and choose **Review exact response**. Check the exact words, recipient, call and language, then choose **Approve and speak this response**. Twilio speaks the response on that same live outgoing call and hangs up. The first owner approval authorizes the opening and the invitation. The caller's keypress authorizes their transcription. Speaking the owner's response takes its own approval.

Twilio's callback can continue the prompts only while the reviewed call and permission are current. If the dial request is still awaiting its acknowledgement, the callback needs a matching call reference from Twilio's status report before it can accept the keypress. An identical callback retry during the same step can repeat the current instructions. It cannot replace the transcript, extend the review window or send the owner's response. If the dial ends up uncertain, the private reply closes. Verifying the dial later does not reopen it. If the response submission itself is uncertain, review the receipt manually. Chausar closes the private reply and does not speak it again.

## Answer an incoming call

The TwiML Bin greets the caller, waits 40 seconds, says goodbye and hangs up. Twilio handles and bills this even when Chausar is closed. While the caller is waiting and the person's service-call agreement is recorded, choose **Reply on this call**. Review and choose **Approve and speak on this call**. Chausar checks and updates that exact live call. This mode plays one message and hangs up. It does not invite or transcribe a reply. Use **End call** to cancel a verified call while it queues or rings, or to end it while connected.

## What Twilio and Chausar keep

- Twilio receives the account and phone numbers used for the call and the words and prompts it reads aloud. It handles the call, keeps its own call records and reports the call reference, status, duration and voice charge when available. Chausar requests recording off on outgoing calls and does not request recordings for the incoming greeting or reply.
- With the optional reply, Twilio receives the caller's keypress and processes their speech after they opt in. The speech callback delivers text to Chausar. Check Twilio's applicable terms and account settings for its handling and retention of audio, text and request data. The Chausar panel's time limit applies only to the copy in Chausar.
- Chausar keeps the caller's reply briefly in engine memory and shows it in the owner's private panel. **Close private reply**, the deadline, call completion, loss of access, disconnect or an engine restart ends access to it. Phone receipts keep numbers, call references when known, and hashes of the submitted words. They contain no audio, transcript, spoken message body or callback proof URL. The consent ledger separately keeps the agreement and evidence you record.

## Check calls and handle uncertainty

**Recent calls** refreshes every five seconds while open and requests up to 20 results per direction. It shows outgoing calls matched to Chausar receipts and incoming calls since setup with an identifiable international caller. More history may be available in Twilio. The outgoing ring timeout requested by Chausar is 25 seconds and the connected time limit is 60 seconds. Twilio accepting a request does not establish that anyone heard the words.

If Chausar gets no reliable acknowledgement, the call or update may already have happened. Check the receipt in **Activity** and compare the account, numbers, time and reference with Twilio's call log. While a phone request is unresolved, the workspace blocks new speech. You can still end an independently verified active call through Chausar.

- **Outgoing call with callback evidence.** Use **Verify this call** in **Recover an outgoing call** when Twilio reported one matching reference and the original line is connected. Chausar looks up that exact call and checks it against the receipt. The check places no call. Matching the numbers and time alone cannot identify the request. Activity cannot settle an outgoing receipt that requires callback evidence.
- **Missing or conflicting callback evidence, or an original line that is disconnected.** The owner on the engine computer can open **Unverified call attempts** and choose **Review abandonment** after the call window ends, 100 seconds after the receipt's last state update. Check the original call in Twilio if you can. New evidence or a line change requires a fresh review. **Abandon this attempt** records that the outcome remains uncertain, uses up the original permission and clears that receipt's block on future speech. A new call needs fresh agreement and approval. A late callback may add evidence to the old receipt. It cannot verify or reissue an abandoned attempt.
- **Other uncertain requests.** Review the evidence manually in Activity, including for an outgoing call placed without a callback, a live-call response or a hangup. Settle only what the evidence establishes. If a call is confirmed without a usable reference, check or end it in Twilio. Chausar does not retry an uncertain request automatically. After a definite refusal of an initial submission, you can correct the issue and get a fresh review if permission is still valid.

## Local checks

- The engine phone integration suite uses the real consent, suppression and receipt logic with fictional numbers, a temporary home and a loopback Twilio simulator. Synthetic callbacks cover opt-in, early and duplicate callbacks, lost acknowledgements, verification and abandonment. See [engine phone tests](../crates/engine/tests/phone.rs).
- The desktop phone tests stub the phone operations. The conversation unit tests check how the reviewed prompts, caller text and exact response are displayed. See [desktop phone tests](../ui/tests/e2e/phone.spec.ts) and [conversation unit tests](../ui/tests/unit/phone-conversation.test.tsx).
- The debug-only **Two-way call test** uses synthetic audio on the same machine. It tests a local exchange and uses no Twilio line. See [local audio tests](../crates/connect/tests/phone_media.rs).

These checks use no real accounts or carrier calls. Live deployment still needs separate verification of the public HTTPS route, Twilio's handling of the callbacks, carrier delivery, speech quality and actual billing.
