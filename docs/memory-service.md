# Conversation copies in a memory service

The conversation menu has a **Memory service** action for the workspace owner in a one-to-one chat. Enter the service origin, select completed turns, and review the destination and exact text before pressing **Send these turns**. Every share needs its own review. Each copy has a status and can be removed separately. Clearing the conversation or deleting the conversation or its agent schedules cleanup at the original destination.

The service receives reviewed plain text and a speaker role. Imported history, model-client chats, chats belonging to or containing messages from another reader, attachments, tool results, and known or likely credentials are excluded. Local notes under **What they know** are managed independently.

## Service API

Use an HTTPS origin accessible from the engine, or an HTTP loopback IP when operating the engine's own desktop. The origin has no path, credentials, query, or fragment. Chausar follows no redirects and sends no authentication headers. Run the service behind network access controls appropriate for the text it stores.

For each copy, Chausar assigns an opaque ID at `/v1/conversation-memory/{id}`.

- `PUT` creates the copy. Its JSON body has the shape `{"turns":[{"role":"owner","text":"The orchard opens on Tuesday."}]}`. An agent reply has role `agent`. The copy ID identifies that exact body across attempts. The service must treat repeated PUTs of the same body as the same write and refuse a changed body.
- `DELETE` removes the copy and any index entries or derived memory from it. The service must also tombstone the ID, including when DELETE arrives before PUT or before asynchronous processing has finished. A tombstoned ID must never create a copy.
- Respond with `200`, `201`, or `204` after committing the change. Respond with `429` when rate limiting has rejected a request before applying it. The client also treats `400`, `401`, `403`, `404`, `405`, `413`, `415`, and `422` as definitive refusals without a change. Other results may leave the request unconfirmed. Response bodies are ignored.

Chausar retries known failures with the saved copy ID. An unconfirmed request is recorded for review. An unconfirmed write can still be removed by its original copy ID. If removal is unconfirmed, check the service to finish cleanup.

Copy records stay on the engine that approved them. Workspace files and moves carry no memory-service approval. Clear active copies on the original engine before moving a workspace.
