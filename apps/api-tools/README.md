# Connect a service that has an API

This optional tool runs locally with Node 22 or later. It lets you choose which lookups Chausar can request. It does not sign up for services or make purchases.

1. Run `npm ci --ignore-scripts` once in this folder on a fresh checkout. On a Mac, open **Connect an API.command**. On other systems run `node setup.mjs` in this folder.
2. Enter the service’s address. Choose **1** for a local OpenAPI 3.0 or 3.1 JSON or YAML description, **2** for saved GraphQL queries or **3** to explore a local GraphQL schema. The importer reads the variables, separates queries and keeps the fragments each query uses. Supply a local GraphQL SDL or introspection JSON file for schema checks, enums and nested input types. Only use descriptions and queries you trust. Keep credentials and customer data out of these files. Choose the lookups you want.
3. In **Connections → MCP tools → Import MCP settings**, choose a file and enter the path the program printed. Preview the server. Check the program, arguments and service, then import and test it.
4. For a private service requiring a bearer token, use **Add a tool server** instead. Select a local program. Copy the command and argument list from the generated import file. Use **Add an environment variable** with the name `CHAUSAR_SERVICE_TOKEN` and enter the key in **Private value**. For a service using a custom key header, also set `CHAUSAR_SERVICE_HEADER` to a name such as `X-API-Key`. Never put a key in arguments or the JSON files.
5. Inspect each action before allowing an agent to use it. Keep the default review for sensitive or paid lookups. To turn it off, disable or remove the server in Chausar.

The settings and import files live in a new folder under your home directory. Keep the files and this bridge in place. A changed configuration requires review and a fresh import. If you edit a saved configuration, run `node bridge.mjs install /absolute/path/settings.json /absolute/path/new-import.json` and replace the old server. Remove credentials separately with the service if needed.

## Choose a read from a GraphQL schema

Run `node setup.mjs` and choose **3**. For Hindi, run `node setup.mjs --hi`. Enter the GraphQL endpoint and the path to a local SDL file or complete introspection JSON export under 8 MB. Setup reads the file offline. It never requests the schema or credentials from the service.

Review each field’s service notes, arguments, return type and exact proposed query. A starter selects up to three direct scalar or enum fields that need no arguments, or just `__typename` when there are none. Unsupported optional arguments are left out. Mutations, subscriptions and reads with incompatible names or required inputs have no selection number.

Enter up to 100 read numbers separated by commas, or press Return to cancel. Only the selected read queries and their variable definitions go into the connection settings. To choose different fields, copy the proposed query into a file, edit it and use **2** with the same schema for validation. Review and import the settings as described above. After a schema change, use a fresh export and review the new settings again.

## Scope

One address per connection. Requests use HTTPS, with an exception for credential-free tests on 127.0.0.1. The bridge refuses redirects. Agents cannot choose their own URL, query document or headers. The bridge accepts GET operations with scalar path parameters and scalar or array query parameters. It supports local component references, named GraphQL read queries, standard scalar variables, lists and declared input objects. It refuses external references, YAML aliases, unknown fields and unsupported input types. The bridge cannot run mutations, subscriptions, file uploads or general writes. Custom scalar inputs are unsupported. Responses must be JSON under 1 MB. Run `npm test` in this folder to verify import, selection, input validation and the outgoing request on a local fixture.

The [OpenAPI specification](https://spec.openapis.org/oas/v3.1.1.html) describes operation IDs and parameters. The [GraphQL HTTP guide](https://graphql.org/learn/serving-over-http/) describes the query and variables. Chausar discovers the selected operations as [MCP tools](https://modelcontextprotocol.io/specification/2025-06-18/server/tools). The local integration test lives in `ui/tests/e2e/api-tools.spec.ts`.
