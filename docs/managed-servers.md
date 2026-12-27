# Managed servers

Chausar has no default hosting provider. The owner can still self-host, pair an engine and work offline without configuring billing. The managed option needs an operator that implements the billing v1 extension below. The operator runs the infrastructure, metering, idle timer, wake gateway and payment service.

## Connect and order

1. Obtain an HTTPS origin, account ID, server slot ID and read-only billing token from the operator. A slot can be vacant before the first purchase. Use **Settings → Plans and credits** on a trusted engine to verify and save this connection. Only one connection is active on an engine.
2. On that host, open **Settings → Servers → Check plans and storage with the provider**. This starts live reads while the report is visible. A billing-only provider can still offer checkout or management pages in **Plans and credits**. Those actions require a separate sign-in and confirmation on its site.
3. Choose a plan, location and one of the offered sizes, storage amounts and sleep policies. Review the amount due now and the full monthly price including tax. Get a short-lived order token for this slot from the operator. Enter it only in the order form and confirm once. Chausar keeps the read token in the vault and does not save the order token.
4. Check the receipt and the next provider reports. Acceptance means the operator accepted the request. Wait for the reported state to become running. Obtain the engine address and pairing code securely from the operator and use **Add a server**. No pairing secret travels in a billing report. No workspace moves automatically.
5. Use the same review flow for a storage increase, an idle policy change, sleep or wake when offered. A 15-minute idle policy with wake on use requires the provider to measure actual activity, keep an ingress service awake and resume the server on use. Billing reads must neither wake the server nor reset its idle timer.

**Storage on …** shows the selected Chausar engine's disk and the active workspace's current files, version storage, agent folders and up to 200 running terminals and processes. Switch engines and workspaces to inspect another one. These readings are independent of the provider's reported disk usage. Disconnecting billing removes the connection and read token. It leaves orders, subscriptions and receipts in place.

## Operator protocol

Use a public HTTPS origin without a path, query, credentials or redirects. For development the host owner can use an HTTP loopback origin. Chausar pins the checked addresses and uses no proxy. Use separate, scoped bearer credentials of 12–4096 characters from the billing token alphabet (ASCII letters, digits and `-._~+/=`). Never return credentials in any field.

`GET /v1/billing/snapshot` uses the read-only bearer. Return the complete [billing snapshot](../crates/billing/src/provider.rs) as JSON, at most 256 KiB. Required fields are `account`, `server`, `revision`, `as_of` (Unix milliseconds), `live`, `subscription`, `plans`, `usage`, `transactions` and `actions`. Empty arrays are valid. Use `subscription: "none"` when applicable. Include only real figures and options. Reports expire after one minute. With `live: true`, support `?after=N&wait=15` and return a fresh full report on change or heartbeat. Increase the revision on any change except the timestamp. Return the same terms for a given revision.

Omit `managed` to keep billing v1 behavior. For a provisionable or existing server, include this object using the [typed definitions](../crates/billing/src/managed.rs).

| Field | Meaning |
| --- | --- |
| `generation` | Stable ID for one opportunity to change the slot. Keep it across report updates and reconnects. Rotate exactly once when accepting a change and never reuse it. |
| `state` | `vacant`, `provisioning`, `running`, `sleeping`, `waking`, `suspending`, `updating` or `failed`. |
| `current` | Actual configuration, required while running or sleeping. Omit when vacant. |
| `used_bytes` | Optional measured disk usage. Omit when unknown or vacant. |
| `offers` | Up to 256 complete, currently available changes. Use an empty array for read-only or transitional states. |

A configuration contains `plan` and `location` IDs, positive integers `vcpus`, `memory_mib`, `storage_gib`, integer `idle_minutes` (0 disables automatic sleep, maximum 10080) and boolean `wake_on_use`. All IDs and references use 1–128 ASCII letters, digits, hyphens or underscores. Each offer has a unique `id`, a `kind`, the complete `target` configuration, and `due_now` and `monthly` amounts. Both are tax-inclusive objects with integer `minor` in 0–9007199254740991 and the same three-letter uppercase `currency`. State the full recurring monthly charge following the change, including when unchanged. Use provider-only review pages for other charge models.

Only vacant slots offer `provision`. For running or sleeping servers, `storage` can only increase storage, `policy` changes idle minutes or wake behavior, and `sleep` or `wake` leaves configuration intact and must match the current power state. Provider-only links belong in the pre-existing billing actions. The engine adds `managed.local` with access and receipt data itself.

## Approval and recovery

`billing.server_review {connection, revision, offer}` checks a fresh report and issues a single-use review for at most a minute. Only the most recent review on that host remains valid. `billing.server_order {review, token}` is a host-owner Spend operation. It verifies the unedited review, reads the snapshot again, and records the intent before sending. A restart discards pending reviews.

`POST /v1/billing/server-orders` uses the separate order bearer. Its JSON body is exactly `review.request`, containing `account`, `server`, `revision`, `generation`, `offer` (the entire offer) and `expires_at` (Unix milliseconds). Neither the local review ticket nor the read credential is included. Atomically verify the bearer scope, expiry, current state, revision, generation, stock and exact terms before accepting. Deduplicate by the supplied `Idempotency-Key` and by slot generation. Persist the outcome before replying. Return HTTP 202 with exactly `{"request": <identical request>, "reference": <public order ID>}`. Advance the snapshot to show actual progress and costs.

A missing, malformed, mismatched or unsuccessful reply leaves an uncertain receipt. Chausar blocks further orders for that origin, account and server across workspaces, reconnects and restarts. Look up the receipt with `receipts.get {id}`, check the outcome with the operator using its key, then use `receipts.settle {id, happened}` only with confirmed evidence. If it did happen, wait for the operator's next generation. Otherwise review a fresh offer. There is no automatic retry.

Run `cargo test -p chausar-billing --test billing` for the [loopback provider regression](../crates/billing/tests/billing.rs) and `npm test -- managed-server billing.test said.test` from `ui` for the report, prices, review links and engine translations.
