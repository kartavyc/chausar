# Provider integration checks

The integrated implementation uses Chausar’s existing account flow. Provider installation, connection, plan data and payments are separate decisions. The local tests use scripted accounts and read-only discovery. They cannot verify account terms, real sign-ins, available credits or vendor downloads.

| Capability | Local path and check | Remaining limits |
| --- | --- | --- |
| OB-providers-001 | Codex retains the reviewed local reach policy and isolated program home. See `crates/providers/src/codex/reach.rs` and `crates/providers/tests/codex.rs`. | No host credential reuse. |
| OB-providers-002 | Claude Code retains its private configuration and existing cache controls. See `crates/providers/src/manage/prompt_cache.rs`. | Billing and actual savings require provider evidence. |
| OB-providers-003 | Grok executable override and read-only discovery in `acp/catalog.rs`. | Test the actual program. |
| OB-providers-004 | OpenCode discovery and program inventory. The bundled download checks remain Mac-specific. | Windows and Linux require a separately installed program. |
| OB-providers-005 | Antigravity sign-in checks for an available display and a configured executable. | Real loopback sign-in needs a desktop. |
| OB-providers-006 | The program scan checks installed ACP executables without starting them. Test in `parity_batch1.rs`. | Check each installed version and its login. |
| OB-providers-007 | The Hermes check counts memory files and skill directories without opening configurations. Tested with a temporary home. | No automatic import or provider enumeration. |
| OB-providers-008 | Added named DeepSeek and Inception accounts using Chat Completions. The roster and base URLs have offline checks. | Live service compatibility, Pi and Muse remain open. |
| OB-providers-010 | The registry keeps its reviewed binary flow. Known program discovery works from Settings. | Package runners remain informational. |
| OB-providers-011 | Local program inventory marks managed copies on supported Macs. | Other hosts need installer verification. |
| OB-providers-012 | Settings shows program scans and per-account windows in Hindi and English. | Real accounts and installed programs need checks. |
| OB-providers-014 | A scripted backend reports five-hour and weekly usage. Rechecking a particular account observes the saved check time. | Provider-specific windows vary. |
| OB-providers-015 | The existing `plan-credits.tsx` advisory requires an actual recent provider reading. | No automatic debit or shared credit policy. |
| OB-providers-018 | `connections.request` uses the existing owner setup card. See `crates/connect/tests/saved_account_request.rs`. | Only supported connectors can use saved account references. |
| OB-providers-019 | Keep the existing browser and device-code handoffs. | No general-purpose OAuth relay or remote revocation. |
| OB-security-010 | The program inventory does not copy credentials. Existing CLI isolation stays in place. | No real-account access was tested. |
