# Phone chat

The standard UI build places the companion at `/phone/` on the same server. Use an approved HTTPS address. Loopback HTTP is available for local tests.

In Settings, invite a member and copy the phone chat link. A recipient can instead open the phone page and type the one-use member code. The page removes the fragment, shows the offered workspaces and asks the person to join. A changed offer requires another review. Only member invitations work in this client. The normal web client at `/app` has more features.

Choose a business and a chat, then read or send text. Use Refresh to see new messages. Check the conversation before repeating a send whose result was unclear. The companion does not resend in the background.

The app clears chat text and drafts when hidden. Anyone holding the phone can show chats again by default. **Lock when hidden** on the business list lets you choose a passphrase for this open page. It wraps the in-memory member credential with the browser’s Web Crypto API. The app discards its unwrapped copy on hide and needs the passphrase to reopen. Use the device screen lock too. This feature does not protect a compromised page or device.

Sign out to revoke this device on the server. Closing or reloading the tab clears local access only. If sign-out did not finish, or if the passphrase was forgotten, the owner can revoke this phone from Sessions. Use a new invitation to reconnect. There is no persistent credential, offline chat archive, native biometrics or background push registration in this companion.

Run `node --test apps/mobile/tests/*.test.mjs` from the repository root. In `ui`, run `npm run build` then `npm run e2e -- tests/e2e/phone-member.spec.ts` with the local CLI built. The first check uses a loopback fixture. The browser check uses the real local engine.

Where the installed browser supports share targets, choose Chausar to bring in a title, text or link. The service worker reads a bounded text form, requests the public shell and places the text in a fresh page for review. Files are unsupported. A member still needs to join, pick a chat and choose **Add to this draft**. Existing draft text is preserved. Switching apps clears the pending text. A browser test submits a real form through the local worker. OS share menus and shortcuts still need device checks.
