# Give another trusted desktop tool a read-only view

This local MCP server works with Node 22 or later, including Chausar as a client. It talks only to a Chausar engine running on the same machine. The owner chooses the business in Chausar and chooses which lists the client can see.

1. In the source Chausar app pair a new device with **Viewer** access. Select exactly one business and create a one-time pairing code.
2. In the other app, add a local program. Choose the absolute path to Node, with the absolute path to `apps/host-tools/host.mjs` as its only argument. For Chausar, use **Connections → MCP tools → Add a tool server → A program on this computer**.
3. In private environment fields, set `CHAUSAR_PAIR_CODE` to the one-time code. If the source engine is on a different port, set `CHAUSAR_HOST_PORT` to its number. The default is 4680. Set `CHAUSAR_HOST_LISTS` to a comma-separated subset of `agents,tasks,dashboards,routines,workflows`. Only agents are offered by default.
4. Start the server. The code is redeemed once when listing or using tools. Try `list_agents`. Each list accepts a name search in `query`, an `offset` and a `limit` up to 50. Results are titles, identifiers and status fields. The lists do not expose agent instructions, chat history, email, task briefs or customer records. Titles themselves can be sensitive.
5. Revoke the device on the source to cut off further calls. Remove the connector on the receiving side too.

Use only trusted clients. The one-time pairing keeps the resulting token in memory for this process. Restarting it needs fresh pairing. A client that already holds a dedicated viewer token can supply it in the private environment field `CHAUSAR_VIEWER_TOKEN` instead. Never use a personal owner token. The helper checks the role and business on each call. The viewer credential itself authorizes more reads than the list filter. Keep it private. The scope here controls this adapter only.

No commands, delegation, writes or remote network listener are exposed. See `ui/tests/e2e/host-tools.spec.ts` for the two-business and revocation check.
