# Working on Chausar

Read [AGENTS.md](AGENTS.md): it holds the rules, the commands and how to commit, for people and for agents alike.
See [desktop coverage](docs/research/desktop-comparison.md) for known gaps.

1. Rust (stable) and Node 22. `cd ui && npm ci`, then `cargo run -p chausar-cli -- serve` with `CHAUSAR_HOME` set to a new folder.
2. Change one area, with a test that fails without your change. A new sentence needs its Hindi in the same commit.
3. `scripts/check.sh`, then `scripts/land.sh message.txt <file>...`.

By contributing you agree that your work is published under the licence of the project, AGPL-3.0-only ([LICENSE](LICENSE)). Do not
bring in code from OpenBot or from any source whose licence does not allow it.
