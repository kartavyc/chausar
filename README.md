# Chausar

A desktop workspace for running a service business with AI agents. Plan the work in chat, turn repeatable steps into workflows and see what needs a decision before anything goes out.

**Development build · macOS tested locally · English and Hindi**

![Work showing completed tasks, blockers and next steps with fictional data](docs/screenshots/work.png)

## What you can try

- **Plan a service.** Start with your skills and a conversation, or adapt a [playbook](playbooks). Assign tasks and review the steps before a run.
- **Work together.** Set up two people with separate personal spaces and a shared team chat. A host administrator can access server data.
- **Create client work.** Make a carousel, edit a clip from its transcript or review internal links from search and crawl exports.
- **Follow the work.** Inspect messages, files, task history and dashboards. Review a group of file edits together or grant one agent a limited writing window.
- **Use your own tools.** Connect an AI provider for real replies. External services require their own accounts and may charge for usage.

<details>
<summary>See the carousel editor</summary>

![Three-slide project with a headline, image description and style controls](docs/screenshots/carousel.png)

</details>

## Run a separate development window

Start with Git, Node.js 22 or later, Rust via rustup and the macOS Command Line Tools. The [development launcher](docs/dev-profile.md) keeps sample data separate from an installed app.

```sh
git clone https://github.com/kartavyc/chausar.git
cd chausar
(cd ui && npm ci)
cargo fetch --locked
cargo fetch --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
node scripts/dev-profile.mjs
```

For the engine alone, run `cargo run -p chausar-cli -- --help`. For desktop packaging and optional local speech support, see [Desktop](docs/desktop.md).

## What has been checked

The first public snapshot passed 688 local interface tests and 281 UI unit tests on the development Mac. Tests used fictional data, local services and scripted AI replies. These results do not establish production readiness, live account access or coverage on other devices. Use a separate test profile and keep customer records and real transactions out of test runs.

See [what the tests demonstrate](docs/research/outcomes.md) and [the desktop comparison](docs/research/desktop-comparison.md). To list known missing features locally, run `python3 scripts/desktop-comparison.py --status missing`.

## Project guide

| Area | Start here |
| --- | --- |
| Rust engine, operations and persistent jobs | [Architecture](docs/architecture.md) · [Contracts](docs/contracts.md) · [State machines](docs/machines) |
| Tauri desktop and React interface | [Desktop](apps/desktop) · [UI](ui) · [Design](docs/design/brand.md) |
| Service automation | [Playbook authoring](docs/guides/playbook-author.md) · [Plugin files](docs/guides/plugin-files.md) |
| Development | [Contributing](CONTRIBUTING.md) · [Local checks](AGENTS.md) |

Licensed under [AGPL-3.0-only](LICENSE). See [third-party notices](THIRD_PARTY.md).
