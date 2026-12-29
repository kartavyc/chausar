# Local bot client acceptance (RZ-183)

From the repository root, point Python 3.9 or later at an existing Chausar CLI build.

```sh
python3 -I -B scripts/openai_client_test.py --bin /path/to/chausar
```

The script starts a fresh [model endpoint](../openai-compatible.md) and a fictional paper shop AI provider on separate loopback ports. It creates temporary homes, uses file-backed key storage and supplies a clean environment to the engine. It needs no account, saved key, package install or running Chausar instance. It stops both services and removes the temporary homes on exit.

The setup uses Chausar operations to connect the provider, create two bots, pair a member and issue separate keys for Receipts and Payroll. The client then uses Python’s standard HTTP library and an independent server-sent event parser.

- The Receipts key sees only Receipts at `GET /v1/models`. Trying Payroll at `POST /v1/chat/completions` returns HTTP 404.
- A normal completion reports ₹7,500 paid. The provider holds the follow-up reply until the client reads the initial assistant event. The client assembles the Hindi answer for ₹4,500 outstanding, checks the completion ID, and requires a stop followed by `[DONE]`.
- After revocation the Receipts key gets HTTP 401 for listing and both completion modes. The Payroll key still lists Payroll. Only the connection check and two authorized turns reach the provider.

A successful run prints `PASS RZ-183`. This checks local HTTP and SSE interoperability with a separate client process. Vendor SDK behavior, live model accounts and token-by-token delivery remain unverified.
