# Connect a local MCP client to Chausar

Run Chausar with `chausar serve --mcp-client` or `chausar start --mcp-client`. For the desktop app, set `CHAUSAR_MCP_CLIENT=true` in its launch environment and restart the sidecar. If an engine is already running for that home, stop it before starting the app with the new setting. Use `chausar status` to find the engine's address and port.

The endpoint is off by default. It requires a direct connection from a program on the same computer to a loopback listener. Use Streamable HTTP at `http://127.0.0.1:4680/mcp/client`, adjusting the port to match the engine.

If Chausar runs at login as a service, use `chausar service print --mcp-client` to preview the definition. `chausar service install --mcp-client` writes the opt-in so it takes effect when the service next starts. Include `--openai-compat` as well if you use both APIs. Keep the address on loopback and set the key in the client.

## Authorize one client

From a terminal on the computer running Chausar, use the owner's CLI for the same home. Run `chausar call devices.list` to find a paired member device, `chausar call workspaces.list` for its workspace ID, and `chausar call agents.list --workspace WORKSPACE_ID` for agent IDs. The device must have chat access to each chosen agent. The owner's device settings can constrain the member's agent access first.

Issue a separate named key for each client. The command's `bot_ids` field takes the chosen agent IDs.

```sh
chausar call devices.mcp_key_issue \
  '{"name":"Local MCP client","device_id":"MEMBER_DEVICE_ID","workspace_id":"WORKSPACE_ID","bot_ids":["AGENT_ID"]}'
```

Copy the one-time `key` from the response into the client's secret or bearer-token field. Configure it to send the key in the `Authorization: Bearer` header. Give the client only this key. Use a client that supports custom bearer credentials with Streamable HTTP.

## Work with agents

- `list_agents` lists active agents that the key names and the member can still chat with.
- `submit_task` takes `agent_id` and `message`, and returns a `run_id`. Each submission starts a fresh text-only run using that agent's configured AI.
- `get_task` takes that `run_id` and returns its current state. Call it again to follow progress after the submission connection closes. The final text appears in `result` when the state becomes `done`. Failed or stopped runs return their state and an empty result.

The client can follow only work submitted with its own key. The runs use the same text-only limits as model clients. Attachments, local programs, agent tools and instructions to perform external actions provide no additional authority.

## Review or revoke access

```sh
chausar call devices.mcp_keys
chausar call devices.mcp_key_revoke '{"id":"KEY_ID"}'
```

The list shows keys by ID, workspace, member device, agents and revocation status. Revoking a key stops its open tasks and prevents further access. The member device and other clients keep their own access. Disconnecting the member or removing its workspace grant also ends access. Restoring a workspace grant requires a fresh key.
