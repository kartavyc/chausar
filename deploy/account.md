# Optional email accounts

An account identifies a verified mailbox on one Chausar server. You can keep using Chausar offline without an account. An email code cannot pair a device, change a role, unlock a workspace or sign in to a mail inbox. The existing local owner and securely paired owner devices can use this feature. Local owner windows on the same engine share one session. Each paired owner device has its own session. Remote devices need a direct TLS connection or a local connection recognized by the engine.

## Set up on the computer running Chausar

1. Create a [Turnstile widget](https://developers.cloudflare.com/turnstile/get-started/) for a separate HTTPS hostname you control. In [account-check.html](account-check.html), replace `YOUR_PUBLIC_SITE_KEY` with the public site key. Serve this file on that hostname. Keep the private key off the page. The page runs Cloudflare's script, so keep it on a different origin from Chausar and any other signed-in app.
2. Set up a verified sender and a sending key for [Resend](https://resend.com/docs/api-reference/emails/send-email). The service receives the destination and the email, including the one-time code. Check the provider's retention settings before use.
3. Open **Settings → Email account** locally as the owner. Enter the page URL, Turnstile secret, sender address and Resend key. Save. The engine seals both keys in its vault. Changing or disabling the service signs out all email sessions and cancels pending codes. Disabling removes the keys. Existing verified identities stay on the server.
4. On an owner device, enter your email, open the person check, copy the result and paste it back within five minutes. Request the code. Enter the eight digits from your email on the same device. The first successful sign-in creates your account. Sign out from the same settings page.

The server checks [Turnstile responses](https://developers.cloudflare.com/turnstile/get-started/server-side-validation/) for the configured hostname and action `chausar_sign_in`. Only the check result goes to Cloudflare from the engine. The checking page receives no account email, device token or sign-in code from Chausar. Both external services use fixed HTTPS endpoints. An uncertain delivery is never retried automatically.

## Limits

- Codes expire after ten minutes or five failed attempts. A new request on that device replaces its previous code. A code is usable once. An email session lasts 30 days.
- Wait a minute between requests for a device or mailbox. In a rolling hour the engine allows five requests per mailbox, ten per device, five for as-yet unverified addresses across the engine and thirty total. Failed checks and delivery failures count. Common mailbox aliases share a limit. The verified identity uses the exact normalized email including tags.
- Verified addresses, sessions and rate history stay on the engine when a workspace moves. Restoring a detected backup invalidates old codes and sessions. Signing out leaves workspace and device access unchanged.
