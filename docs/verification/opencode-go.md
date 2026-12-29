# OpenCode Go and the installed OpenCode program

The owner can open **OpenCode Go** in AI settings or choose **Connect OpenCode Go with a key** from the installed program’s model picker. Choose a model, paste a Go key in the masked field and review the business and possible charge. One short test must confirm the selected model before the key is saved. A failed replacement leaves the working key and workspace access unchanged.

The reviewed business can use the saved connection, including its agents and teammates. A replacement removes other businesses’ grants. In AI settings, turn off the workspace switch to stop that business using the account. **Stop using it** deletes the saved key for every business. To invalidate the key at the issuer as well, use OpenCode Console.

## Where the key goes

The direct account uses the [Go API](https://opencode.ai/docs/console/go/) and OpenAI Chat Completions at `https://opencode.ai/inference/go/openai/v1/chat/completions`. The three starter choices are a subset of the [Go model catalogue](https://opencode.ai/inference/go/v1/models) checked on 29 December 2026. Availability, allowances and prices depend on OpenCode. Chausar identifies itself and sends an opaque routing ID per chat and agent. A new key or revoked grant retires that identity. Chausar manages the conversation history, tool calls and shortening. Replies are checked for credential echoes before text or tool requests reach the chat.

The installed OpenCode program keeps its own sign-ins, model list, Zen options and native session shortening. The direct account never passes a saved key to that program or its settings. A personal Go model listed by the program still uses the program’s own sign-in.

## Local checks

Use disposable homes and the repository’s test environment. The Rust fixture substitutes a loopback service in the test roster. The desktop spec uses an OpenCode stand-in and a deliberately invalid value rejected locally. Neither case needs a real key.

```sh
cargo test --offline -j1 -p chausar-providers --lib opencode_go
cargo test --offline -j1 -p chausar-providers --test acp_opencode --test acp_opencode_shorten
cd ui
npm test -- opencode
node_modules/.bin/playwright test tests/e2e/ai-programs.spec.ts -g 'OpenCode Go masks|OpenCode Zen'
```

The fixtures cover permission denial, wrong-model answers, a rejected replacement, split credential echoes, stale account reviews, revocation, session rotation and disconnect during a test. They do not establish live subscription acceptance, service availability or billing.
