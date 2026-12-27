# Connect a model client to Chausar

Start Chausar with `chausar serve --openai-compat` or `chausar start --openai-compat`. For the desktop sidecar, set `CHAUSAR_OPENAI_COMPAT=true` in the app's launch environment and restart the engine. The API is off by default.

Set your OpenAI-compatible client's base URL to `http://127.0.0.1:4680/v1`, using the port Chausar is listening on. The same endpoints are available under `/api/v1`.

Use a paired member device's bearer token. Limit its workspaces and agents when you pair it. The client can use a paired member token over direct loopback or HTTPS served by Chausar. The local owner token works only on a loopback listener through a direct loopback connection. Keep the owner token on the host and use it only with tools you trust with owner access.

- `GET /models` lists active bots the credential may chat with. A reader-only device receives an empty list.
- `POST /chat/completions` accepts a bot model ID or an unambiguous exact name. If the client supports custom headers, set `X-Chausar-Workspace` to restrict both requests to one workspace.
- End `messages` with a user message containing a string or text parts. Chausar adds that text to the existing model-client chat for the reader and bot. Prior messages, system instructions, attachments, tool declarations, and sampling settings from the client do not affect the reply.
- Use `"stream": true` for server-sent events. A successful stream ends with a stop chunk and `[DONE]`. Disconnecting or revoking access stops that request's run. A busy conversation returns a conflict. Requests can wait up to 15 minutes.
- The bot answers with its configured AI and without tools or local program actions. Model-client chats are visible in Chausar under the usual workspace permissions. Their transcripts stay out of workspace exports and moves.
