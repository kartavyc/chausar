# Connect a model client to Chausar

Start Chausar with `chausar serve --openai-compat` or `chausar start --openai-compat`. For the desktop sidecar, set `CHAUSAR_OPENAI_COMPAT=true` in the app's launch environment and restart the engine. The API is off by default.

If Chausar runs at login as a service, use `chausar service print --openai-compat` to preview the definition. `chausar service install --openai-compat` writes the opt-in so it takes effect when the service next starts. Include `--mcp-client` as well if you use both APIs. Keep the address on loopback and set the API key in the client.

## Issue a key

On the computer running Chausar, choose a paired **member** device as the reader. Find its ID with `chausar call devices.list`. Find workspace IDs with `chausar call workspaces.list` and bot IDs with `chausar call agents.list --workspace WS_ID`.

Issue a named key for one workspace and the bots this reader can chat with. Substitute the IDs, and name the key after the client that will use it.

```sh
chausar call devices.model_key_issue \
  '{"name":"Local model client","device_id":"DEVICE_ID","workspace_id":"WS_ID","bot_ids":["BOT_ID"]}'
```

Copy the `key` from the response into the client's API key field. Chausar shows the secret once. It accepts only model client keys on these endpoints. The owner and paired device tokens are for Chausar's other interfaces.

Set the client's base URL to `http://127.0.0.1:4680/v1`, using the port Chausar is listening on. Chausar must listen on loopback and the client must connect to it directly. The same endpoints are available under `/api/v1`.

## List or revoke keys

```sh
chausar call devices.model_keys
chausar call devices.model_key_revoke '{"id":"KEY_ID"}'
```

The list shows each key's ID, reader device, workspace, bots, and revocation status. Use the ID from the list to revoke a lost or retired key. Revoking a key ends its open requests and leaves the paired device connected. Disconnecting the reader device or removing its workspace grant also ends access. Restoring a workspace grant requires a fresh key.

## Use the API

- `GET /models` lists active bots named on the key that the reader can still chat with.
- `POST /chat/completions` accepts a bot model ID or an unambiguous exact name. If the client sends `X-Chausar-Workspace`, it must match the key's workspace.
- End `messages` with a user message containing a string or text parts. Chausar adds that text to the existing model-client chat for the reader and bot. Prior messages, system instructions, attachments, tool declarations, and sampling settings from the client do not affect the reply.
- Use `"stream": true` for server-sent events. A successful stream ends with a stop chunk and `[DONE]`. Disconnecting or revoking access stops that request's run. A busy conversation returns a conflict. Requests can wait up to 15 minutes.
- The bot answers with its configured AI and without tools or local program actions. Model-client chats are visible in Chausar under the usual workspace permissions. Their transcripts stay out of workspace exports and moves.
