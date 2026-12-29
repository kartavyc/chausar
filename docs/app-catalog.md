# App directory

Open Marketplace and choose **Browse app directory**. Search runs locally. Only **Search public MCP directory** sends the search to the public registry. Opening a listing shows the workspace and setup requirements. Review the destination before adding anything. A saved address alone establishes neither sign-in nor access to tools.

| Search in English or Hindi | What to check |
| --- | --- |
| Customer.io, कस्टमर ईयू | Choose the account’s region. EU uses `mcp-eu.customer.io`. Accounts outside the EU use `mcp.customer.io`. Have an admin enable MCP. |
| Paper Desktop, पेपर डेस्कटॉप | Choose **Paper** for an installed program. Open a file in Paper Desktop and review the full program path and the argument `mcp`. |
| Paper Cloud, पेपर क्लाउड | Check `https://mcp.paper.design/`, add the address and sign in separately in the browser. |
| Monid, मोनिड | The existing Monid guide uses `https://mcp.monid.ai/v1`. |
| Plugent, प्लगेंट | Review `https://app.plugent.eu/mcp` before adding it. |
| Datadog, डेटाडॉग | Check US1 or EU against your account. Each uses a different host. |

For **HeyReach** and **Excalidraw**, use a name search, an existing link or **No built-in setup**. These two entries stay outside the current catalog. Manual setup starts blank. Verify any address, local program or plugin file independently. A saved account’s title cannot verify which service it reaches.

## Offline catalog review

The 269 current names and categories match the public marketplace manifests at OpenBot revision `686e46b3b180e8599d558ef58b52c6fbd9721053`. The comparison checked each name, category, transport, address or program and authentication field against Chausar’s own setup paths. The app ships these facts locally. Provider availability and live sign-in remain unverified.

- **254 web setups** include 234 with browser sign-in, of which three also accept a key. Seven require a key and 13 start with a tool check. Monid uses the existing guide once. Chausar keeps its web presets for Figma, Firecrawl and Hindsight. Composio and Hindsight use browser sign-in here. The optional reference key routes are absent. The directory preserves existing trailing slash conventions for Mem0, Stripe, Tavily and Vercel.
- **Seven direct setups** use Chausar connectors for ElevenLabs, fal, Feishu, Gmail, Google Calendar, Google Sheets and Lark. Feishu and Lark use separate regions of the same connector.
- **Eight local programs** require an installed executable. The Apple apps package reference is now `mcp-icloud@2.2.1`. The directory still recognises earlier saved versions. It does not download or launch a package during review.

To repeat the local checks from `ui`, run `npm test -- market-app-directory market-app-guide market-desktop-link market-web-setup market-hindi words.test.ts`. With a built UI and a local fixture engine available, run `npm run e2e -- market-app-directory.spec.ts market-app-guide.spec.ts market-apps.spec.ts`. The tests use fictional workspaces and intercept outside actions.

## App packages and offline review

**Marketplace → Apps → Manage sources** opens the same sources used by Discover. Add a public HTTPS address for a Chausar index. Give the full path to a JSON file or a directory containing `index.json`. Do not put credentials in the address. The engine reads the address once and again on **Read again** or an optional daily check. The included directory stays available without a source. Packages appear separately so a source cannot replace a built-in sign-in address or change a saved account.

An index has `format` set to `chausar.catalog/1` and a `packages` array of Chausar package files. For a paired app, its MCP manifest lists one or more `skill/<id>` entries under `needs.packages`. Include each skill in that source without nested dependencies. Only a complete valid response replaces the previous list. A matching HTTP 304 updates the last successful check. After a failed check the saved list remains available, including after restart. Refreshing grants no access.

For an offline walkthrough, search for Notion in Apps and choose the package with Evidence brief. Review both files and the destination. Installation saves a new skill for separate review and starts with no selected tools. A matching existing skill keeps its access. Do not sign in or run a tool for this walkthrough. Remove the app first, then review the separate skill removal under Installed.

If installation stops, open **Installed** or **Apps** to see how many new parts were saved. **Undo installation** checks that the same attempt is still unfinished, removes its new server first and then its untouched draft skills. If a part has since been used or changed, review it separately before trying cleanup again. A new installation requires a new review.

Run `cargo test -p chausar-market --test catalogue paired::` to exercise a loopback source, conditional requests, broken replies, an offline restart, a changed review, a failed install and a lost receipt. These tests do not contact Notion.
