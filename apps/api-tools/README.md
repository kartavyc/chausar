# Connect a service that has an API

This optional tool runs locally with Node 22 or later. It lets you choose which lookups Chausar can request. Changes require a separate connection and explicit selection. Existing read connections stay read-only.

1. Run `npm ci --ignore-scripts` once in this folder on a fresh checkout. On a Mac, open **Connect an API.command**. On other systems run `node setup.mjs` in this folder.
2. Enter the service’s address. Choose **1** for a local OpenAPI 3.0 or 3.1 JSON or YAML description, **2** for saved GraphQL queries or **3** to explore a local GraphQL schema. To load the schema from the service instead of a file, see **Load a GraphQL schema from the service**. The importer reads the variables, separates queries and keeps the fragments each query uses. Supply a local GraphQL SDL or introspection JSON file for schema checks, enums and nested input types. Only use descriptions and queries you trust. Keep credentials and customer data out of these files. Choose the lookups you want. For operations that change service data, see the separate setup below.
3. In **Connections → MCP tools → Import MCP settings**, choose a file and enter the path the program printed. Preview the server. Check the program, arguments and service, then import and test it.
4. For a private service requiring a bearer token, use **Add a tool server** instead. Select a local program. Copy the command and argument list from the generated import file. Use **Add an environment variable** with the name `CHAUSAR_SERVICE_TOKEN` and enter the key in **Private value**. For a service using a custom key header, also set `CHAUSAR_SERVICE_HEADER` to a name such as `X-API-Key`. Never put a key in arguments or the JSON files.
5. Inspect each action before allowing an agent to use it. Keep the default review for sensitive or paid lookups. To turn it off, disable or remove the server in Chausar.

The settings and import files live in a new folder under your home directory. Keep the files and this bridge in place. A changed configuration requires review and a fresh import. If you edit a saved read configuration, run `node bridge.mjs install /absolute/path/settings.json /absolute/path/new-import.json` and replace the old server. For changes, run setup again with the local service description. Remove credentials separately with the service if needed.

## Choose a read from a GraphQL schema

Run `node setup.mjs` and choose **3**. For Hindi, run `node setup.mjs --hi`. Enter the GraphQL endpoint and the path to a local SDL file or complete introspection JSON export under 8 MB. With **3**, setup reads the file offline and does not contact the service.

Review each field’s service notes, arguments, return type and exact proposed query. A starter selects up to three direct scalar or enum fields that need no arguments, or just `__typename` when there are none. Unsupported optional arguments are left out. Mutations, subscriptions and reads with incompatible names or required inputs have no selection number.

Enter up to 100 read numbers separated by commas, or press Return to cancel. Only the selected read queries and their variable definitions go into the connection settings. To choose different fields, copy the proposed query into a file, edit it and use **2** with the same schema for validation. Review and import the settings as described above. After a schema change, use a fresh export and review the new settings again.

## Load a GraphQL schema from the service

Choose **7** to select reads or **8** to select mutations when you do not have a schema file. Setup shows the exact address and whether a key will be sent, then waits for you to type `LOAD`. Press Return to cancel before anything is sent. It asks that address for its schema and nothing else, with a second request only when the service supports exclusive input objects. It does not run the service’s operations.

The schema is a list to review. Nothing is selected for you. **7** continues with the same review as **3**, and **8** with the same exact confirmation for each mutation as **5**. Only your selection is saved. The installed server never requests the schema, so load it again after the service changes.

For a private service, supply the key only to this run. In zsh or bash:

```sh
read -rs CHAUSAR_SERVICE_TOKEN && export CHAUSAR_SERVICE_TOKEN
node setup.mjs
unset CHAUSAR_SERVICE_TOKEN
```

Set `CHAUSAR_SERVICE_HEADER` as well for a custom key header. Setup does not save the key, so add it in Chausar as described in step 4. A key is sent only over HTTPS. Setup stops on a redirect, an error, a partial schema, a reply over 8 MB or after 15 seconds, and does not retry. Many services block schema requests. Export the schema to a file and use **3** or **5** for those.

## Choose changes for review

Use a separate connection name. In `node setup.mjs` or `node setup.mjs --hi`, choose one of these options, or **8** to load a GraphQL schema from the service.

- **4** reads a local OpenAPI description. It lists named POST, PUT and PATCH operations with one typed `application/json` or `multipart/form-data` body. Review the method, full destination, path and query parameters, and the body. For forms, see **Send a form or a file**. A JSON body is the required `body` input. It can be a closed object, including an explicitly empty object, a bounded array, a string, a number or a boolean. Local component references, nested objects, scalar enums, length and count limits, and inclusive numeric bounds are supported. Unsupported constraints, open dictionaries, conflicting operation IDs and header parameters are excluded.
- **5** reads local GraphQL SDL or a complete introspection JSON export. Each proposed mutation calls one declared field with typed variables. Setup checks the exact document against the export. Composite results request only `__typename`. Free-form mutations, subscriptions, custom scalar inputs, recursive inputs and exclusive input objects are unavailable.
- **6** imports deletions separately. Use only a service you trust where a single resource ID identifies the item to delete. Review each full DELETE route and type `DELETE` followed by a space and the exact operation ID. This enables the action for review only. Keep the generated `chausar_api_delete_` tool on **Send** so Chausar can record an external receipt. Use this bridge only with a Chausar engine that supports deletion review.

Enter up to 100 numbers. Review each destination, input schema and proposed mutation, then type the confirmation shown for each operation. Press Return to cancel the whole selection. Only the selected operations and their resolved inputs are saved for these connections. Setup makes no service requests for **4**, **5** and **6**, and tool discovery makes none. A changed description requires a new review and import.

**Keep the default Send review in Chausar.** The bridge labels changes as potentially destructive and unsafe to retry. Setup selects what is available. Chausar applies its usual MCP permissions, approvals and external receipts when a tool is called. Check the account, destination and arguments before approval. Do not classify these tools as reads or fetches. Use only services and operations you trust, especially where service defaults could affect the outcome.

For DELETE, ask an agent to propose the selected action. Only the owner can approve the exact destination and account in **Needs you**. Direct calls and standing permissions cannot approve a deletion. Decline if the address, identifier or account is unexpected. Use a new request if the settings change. A deletion may be permanent.

DELETE supports required string and integer path parameters only, ending in an identifier such as `/items/{id}`. Query parameters, bodies, callbacks, route-specific servers and collection-wide deletes are excluded. A successful response must be HTTP 200 with JSON or HTTP 204 with no body. HTTP 202 leaves the outcome uncertain.

The bridge makes one attempt per approved call. A lost reply, redirect, HTTP failure, malformed or oversized reply, or GraphQL error after dispatch leaves the change unconfirmed. Check the service and the receipt before considering another action. A change may already have happened.

## Send a form or a file

Option **4** lists an operation with a `multipart/form-data` body when every field can be reviewed. Each form field is a separate input, so Chausar shows each value under its own name before approval. The bridge sends those values and no others.

A file is given as `filename`, `media_type` and its contents. Readable files use `text` and all others use `base64`. The bridge never opens a file path or a link, so an agent must supply the contents itself. Chausar shows `base64` as it is, without a preview of the file. Decline a file you do not recognize.

- A field can be a string, number, boolean, a list of those values, or one file. A file field is a string with `format: binary`, or with `contentMediaType` in OpenAPI 3.1. When the description names exact file types, only those are accepted.
- Lists of files, nested objects, part headers, wildcard file types and defaults are excluded. So are fields with names such as `password` or `access_token`, because Chausar hides their values in the review.
- File contents are limited to 100,000 characters each, as text or base64. That is about 75 KB for a base64 file. A form can have 100 values, and the whole request is limited to 256,000 bytes.
- The bridge refuses folders in file names, hidden characters, text with Windows line breaks, readable files sent as base64, and list values with commas or line breaks. Give `text` after the name and type.

## Scope

One address per connection. Requests use HTTPS, with an exception for credential-free tests on 127.0.0.1. The bridge refuses redirects. Agents cannot choose their own destination, document, method or request headers. They supply the name and type of a form file, and both are shown for review. GET, JSON and form operations support scalar path parameters and scalar or array query parameters. GraphQL reads support named queries, standard scalar variables, lists and declared input objects. GraphQL arguments, input fields and list items allow explicit `null` where declared nullable. Omitted optional values stay absent, so the service can apply its defaults. The importer refuses external references, YAML aliases, unknown input fields and unsupported input types.

Use local descriptions and loaded schemas up to 8 MB. Arguments and outgoing write bodies are limited to 256,000 bytes each, arrays to 500 items and strings to 4,096 UTF-16 code units, except for file contents. Responses to tool calls must be JSON up to 1 MB, except for empty HTTP 204 replies to DELETE. Run `npm test` in this folder to verify import, selection, validation, outgoing requests and uncertain write outcomes with local fixtures.

The [OpenAPI specification](https://spec.openapis.org/oas/v3.1.1.html) describes operation IDs and parameters. The [GraphQL HTTP guide](https://graphql.org/learn/serving-over-http/) describes the query and variables. Chausar discovers the selected operations as [MCP tools](https://modelcontextprotocol.io/specification/2025-06-18/server/tools). The local integration test lives in `ui/tests/e2e/api-tools.spec.ts`.
