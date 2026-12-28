//! Read one public GitHub snapshot for the Marketplace review. Nothing is checked out.
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Op, Result, Setup};
use futures::{StreamExt, TryStreamExt, stream};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, time::Duration};

const PREVIEW: &str = "market.repository_preview";
const MAX_TREE_BYTES: usize = 4 * 1024 * 1024;
const MAX_FILES: usize = 48;
const MAX_FILE_BYTES: usize = 200_000;
const MAX_CONFIG_BYTES: usize = 128 * 1024;

#[derive(Deserialize, JsonSchema)]
struct RepositorySource {
    repository: String,
    revision: String,
    #[serde(default)]
    folder: String,
}

#[derive(Serialize, JsonSchema)]
struct RepositoryPreview {
    repository: String,
    revision: String,
    folder: String,
    files: Vec<RepositoryFile>,
    omitted: usize,
}

#[derive(Serialize, JsonSchema)]
struct RepositoryFile {
    path: String,
    base64: String,
}

struct Source {
    repo: String,
    revision: String,
    folder: String,
}

fn sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn segment(s: &str) -> bool {
    s.len() <= 100
        && s.as_bytes().first().is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
        && !s.ends_with(['.', ' '])
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_. -".contains(&b))
}

fn relative(path: &str) -> bool {
    path.len() <= 260 && path.split('/').count() <= 8 && path.split('/').all(segment)
}

impl Source {
    fn parse(input: RepositorySource) -> Result<Self> {
        let bad_repo = || Error::invalid("Enter a public GitHub repository URL.");
        let address = input.repository.trim();
        let repo = address.strip_prefix("https://github.com/").ok_or_else(bad_repo)?;
        let repo = repo.strip_suffix('/').unwrap_or(repo);
        let (owner, name) = repo.split_once('/').ok_or_else(bad_repo)?;
        let name = name.strip_suffix(".git").unwrap_or(name);
        if !segment(owner) || !segment(name) || repo.contains(' ') {
            return Err(bad_repo());
        }
        let revision = input.revision.trim().to_ascii_lowercase();
        if !sha(&revision) {
            return Err(Error::invalid("Enter the full 40-character commit SHA."));
        }
        let folder = input.folder.trim().to_string();
        if !folder.is_empty() && !skill_path(&folder) {
            return Err(Error::invalid("Enter a folder path inside the repository."));
        }
        Ok(Self { repo: format!("{owner}/{name}"), revision, folder })
    }

    fn api(&self, path: &str) -> String {
        format!("https://api.github.com/repos/{}/git/{path}", self.repo)
    }
}

#[derive(Deserialize)]
struct ObjectId {
    sha: String,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
    tree: ObjectId,
}

#[derive(Deserialize)]
struct Tree {
    sha: String,
    truncated: bool,
    tree: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    mode: String,
    sha: String,
    size: Option<usize>,
}

#[derive(Deserialize)]
struct Blob {
    sha: String,
    encoding: String,
    content: String,
}

fn invalid_snapshot() -> Error {
    Error::conflict("GitHub did not return the requested repository snapshot.")
}

fn large() -> Error {
    Error::invalid("This repository snapshot is too large to review.")
        .recovery("Choose a smaller plugin subfolder or a smaller repository.")
}

fn config(path: &str) -> bool {
    matches!(
        path,
        ".mcp.json"
            | "mcp.json"
            | "plugin.json"
            | ".claude-plugin/plugin.json"
            | ".codex-plugin/plugin.json"
            | ".cursor-plugin/plugin.json"
            | ".grok-plugin/plugin.json"
    )
}

fn skill_path(path: &str) -> bool {
    relative(path)
        && !path.split('/').any(|s| {
            s.split(['.', '-', '_', ' ']).any(|part| {
                matches!(
                    part.to_ascii_lowercase().as_str(),
                    "hooks"
                        | "scripts"
                        | "automations"
                        | "secrets"
                        | "secret"
                        | "credentials"
                        | "credential"
                        | "password"
                        | "passwords"
                        | "token"
                        | "tokens"
                        | "cookies"
                )
            })
        })
}

fn resource(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| {
        matches!(
            extension.to_ascii_lowercase().as_str(),
            "md" | "txt"
                | "csv"
                | "json"
                | "yaml"
                | "yml"
                | "toml"
                | "xml"
                | "html"
                | "htm"
                | "css"
                | "svg"
                | "mustache"
                | "hbs"
                | "liquid"
                | "j2"
                | "jinja"
                | "jinja2"
                | "png"
                | "webp"
        )
    })
}

fn skill_document(path: &str) -> bool {
    path.rsplit('/').next() == Some("SKILL.md")
}

fn candidates(tree: &Tree) -> Result<(Vec<(String, &Entry)>, usize)> {
    let skill_roots: Vec<_> = tree
        .tree
        .iter()
        .filter(|e| skill_document(&e.path) && skill_path(&e.path) && e.kind == "blob" && e.mode == "100644")
        .filter_map(|e| e.path.strip_suffix("SKILL.md"))
        .collect();
    let mut paths = BTreeSet::new();
    let mut files = Vec::new();
    let mut omitted = 0;
    let mut bytes = 0;
    for e in &tree.tree {
        let path = e.path.as_str();
        if e.kind == "tree" {
            continue;
        }
        let definition = config(path);
        let skill = skill_document(path) || skill_roots.iter().any(|root| path.starts_with(root));
        if !definition && !skill {
            continue;
        }
        let limit = if definition { MAX_CONFIG_BYTES } else { MAX_FILE_BYTES };
        if (!definition && (!skill_path(path) || !resource(path)))
            || e.kind != "blob"
            || e.mode != "100644"
            || !e.size.is_some_and(|size| size <= limit)
        {
            omitted += 1;
            continue;
        }
        if !sha(&e.sha) || !paths.insert(path.to_ascii_lowercase()) {
            return Err(invalid_snapshot());
        }
        bytes += e.size.unwrap_or_default();
        if files.len() >= MAX_FILES || bytes > 3_000_000 {
            return Err(large());
        }
        files.push((path.to_string(), e));
    }
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok((files, omitted))
}

async fn tree<F: Future<Output = Result<Vec<u8>>> + Send>(
    source: &Source,
    sha: &str,
    recursive: bool,
    read: &(impl Fn(String, usize) -> F + Sync),
) -> Result<Tree> {
    let query = if recursive { "?recursive=1" } else { "" };
    let payload = read(source.api(&format!("trees/{sha}{query}")), MAX_TREE_BYTES).await?;
    let tree: Tree = serde_json::from_slice(&payload).map_err(|_| invalid_snapshot())?;
    if tree.sha != sha {
        return Err(invalid_snapshot());
    }
    if tree.truncated || tree.tree.len() > 12_000 {
        return Err(large());
    }
    Ok(tree)
}

async fn snapshot<F: Future<Output = Result<Vec<u8>>> + Send>(
    source: Source,
    read: &(impl Fn(String, usize) -> F + Sync),
) -> Result<RepositoryPreview> {
    let commit: Commit =
        serde_json::from_slice(&read(source.api(&format!("commits/{}", source.revision)), 256 * 1024).await?)
            .map_err(|_| invalid_snapshot())?;
    if commit.sha != source.revision || !sha(&commit.tree.sha) {
        return Err(invalid_snapshot());
    }
    let mut root = commit.tree.sha;
    for segment in source.folder.split('/') {
        if segment.is_empty() {
            continue;
        }
        let directory = tree(&source, &root, false, read).await?;
        root = directory
            .tree
            .into_iter()
            .find(|e| e.path == segment && e.kind == "tree" && e.mode == "040000")
            .ok_or_else(|| Error::new(Code::NotFound, "That subfolder is not in the pinned revision."))?
            .sha;
        if !sha(&root) {
            return Err(invalid_snapshot());
        }
    }
    let selected_tree = tree(&source, &root, true, read).await?;
    let (files, omitted) = candidates(&selected_tree)?;
    let mut downloads = Vec::with_capacity(files.len());
    for (path, e) in files {
        let url = source.api(&format!("blobs/{}", e.sha));
        downloads.push(async move {
            let blob: Blob = serde_json::from_slice(&read(url, MAX_FILE_BYTES * 2 + 1024).await?)
                .map_err(|_| invalid_snapshot())?;
            if blob.sha != e.sha || blob.encoding != "base64" {
                return Err(invalid_snapshot());
            }
            let base64: String = blob.content.chars().filter(|ch| !ch.is_ascii_whitespace()).collect();
            let bytes = STANDARD.decode(&base64).map_err(|_| invalid_snapshot())?;
            if Some(bytes.len()) != e.size {
                return Err(invalid_snapshot());
            }
            Ok(RepositoryFile { path, base64 })
        });
    }
    let files = stream::iter(downloads).buffered(6).try_collect().await?;
    Ok(RepositoryPreview {
        repository: format!("https://github.com/{}", source.repo),
        revision: source.revision,
        folder: source.folder,
        files,
        omitted,
    })
}

async fn preview(c: Ctx, input: RepositorySource) -> Result<RepositoryPreview> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can review a repository plugin."));
    }
    c.workspace()?;
    let source = Source::parse(input)?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(12))
        .user_agent("Chausar")
        .build()
        .map_err(Error::internal)?;
    snapshot(source, &|url, limit| {
        let client = &client;
        async move {
            let unavailable = || {
                Error::unavailable("Could not read this repository from GitHub.")
                    .recovery("Check that it is public and try again.")
            };
            // The only destination is the GitHub API. No redirects, cookies or authentication.
            let mut response = client
                .get(url)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                .send()
                .await
                .map_err(|_| unavailable())?;
            match response.status().as_u16() {
                200 => {}
                404 => {
                    return Err(Error::new(
                        Code::NotFound,
                        "GitHub could not find this public repository or revision.",
                    ));
                }
                403 | 429 => {
                    return Err(Error::new(Code::RateLimited, "GitHub is limiting repository previews.")
                        .recovery("Wait a few minutes and try again."));
                }
                _ => return Err(unavailable()),
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
                if bytes.len() + chunk.len() > limit {
                    return Err(large());
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(bytes)
        }
    })
    .await
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, PREVIEW, "Preview a pinned repository plugin")
            .ui_only()
            .owner_only()
            .timeout(40),
        preview,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::sync::Mutex;

    const COMMIT: &str = "1111111111111111111111111111111111111111";
    const ROOT: &str = "2222222222222222222222222222222222222222";
    const FOLDER: &str = "3333333333333333333333333333333333333333";
    const BLOB: &str = "4444444444444444444444444444444444444444";

    fn input(repository: &str, revision: &str, folder: &str) -> RepositorySource {
        RepositorySource { repository: repository.into(), revision: revision.into(), folder: folder.into() }
    }

    #[test]
    fn source_requires_a_public_github_url_a_full_pin_and_plain_relative_folders() {
        let repo = "https://github.com/fictional/tools";
        let source = Source::parse(input(&format!("{repo}.git/"), COMMIT, "samples/my plugin")).unwrap();
        assert_eq!(source.repo, "fictional/tools");
        for address in [
            "https://github.com:443/fictional/tools",
            "https://github.com@example.test/fictional/tools",
            "https://github.com/fictional/tools?next=repo",
            "https://github.com/fictional/tools/tree/main",
            "https://github.com/fictional/tools#samples",
            "https://github.com/fictional/../tools",
            "https://github.com/fictional/%74ools",
        ] {
            assert!(Source::parse(input(address, COMMIT, "")).is_err(), "{address}");
        }
        for revision in ["", "main", "v1.0", "1111111", "refs/heads/main"] {
            assert!(Source::parse(input(repo, revision, "")).is_err(), "{revision}");
        }
        for path in ["/samples", "samples/../else", "a\\b", "a//b", "a/%2e%2e", ".git", "a/hooks"] {
            assert!(Source::parse(input(repo, COMMIT, path)).is_err(), "{path}");
        }
    }

    fn entry(path: &str, kind: &str, mode: &str, sha: &str) -> Value {
        json!({"path": path, "type": kind, "mode": mode, "sha": sha, "size": 4})
    }

    #[tokio::test]
    async fn preview_reads_only_regular_blobs_from_the_pinned_subtree() {
        let source = Source::parse(input("https://github.com/fictional/tools", COMMIT, "samples")).unwrap();
        let calls = Mutex::new(vec![]);
        let reviewed = snapshot(source, &|url: String, _| {
            let calls = &calls;
            async move {
                let endpoint = url.strip_prefix("https://api.github.com/repos/fictional/tools/git/").unwrap();
                calls.lock().unwrap().push(endpoint.to_owned());
                let value = match endpoint {
                    x if x == format!("commits/{COMMIT}") => json!({"sha": COMMIT, "tree": {"sha": ROOT}}),
                    x if x == format!("trees/{ROOT}") => json!({"sha": ROOT, "truncated": false, "tree": [
                        entry("samples", "tree", "040000", FOLDER),
                        entry("other", "tree", "040000", "not-read"),
                    ]}),
                    x if x == format!("trees/{FOLDER}?recursive=1") => {
                        json!({"sha": FOLDER, "truncated": false, "tree": [
                            entry("skills/dates/SKILL.md", "blob", "100644", BLOB),
                            entry(".mcp.json", "blob", "100644", BLOB),
                            entry("skills/dates/linked.md", "blob", "120000", "not-read"),
                            entry("skills/dates/program.md", "blob", "100755", "not-read"),
                            entry("skills/dates/hooks/start.md", "blob", "100644", "not-read"),
                            entry("skills/dates/submodule", "commit", "160000", "not-read"),
                            entry("skills/dates/../escape.md", "blob", "100644", "not-read"),
                        ]})
                    }
                    x if x == format!("blobs/{BLOB}") => {
                        json!({"sha": BLOB, "encoding": "base64", "content": "dGVz\ndA=="})
                    }
                    _ => panic!("unexpected read: {endpoint}"),
                };
                Ok(serde_json::to_vec(&value).unwrap())
            }
        })
        .await
        .unwrap();
        assert_eq!(reviewed.revision, COMMIT);
        assert_eq!(reviewed.folder, "samples");
        assert_eq!(reviewed.omitted, 5);
        assert_eq!(
            reviewed.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
            [".mcp.json", "skills/dates/SKILL.md"]
        );
        assert!(reviewed.files.iter().all(|file| file.base64 == "dGVzdA=="));
        assert_eq!(calls.into_inner().unwrap().len(), 5);
    }

    #[tokio::test]
    async fn preview_refuses_a_moved_commit_or_a_truncated_tree() {
        for truncated in [false, true] {
            let source = Source::parse(input("https://github.com/fictional/tools", COMMIT, "")).unwrap();
            let error = snapshot(source, &|url: String, _| async move {
                let value = if url.ends_with(COMMIT) {
                    json!({"sha": if truncated { COMMIT } else { BLOB }, "tree": {"sha": ROOT}})
                } else if truncated && url.ends_with("?recursive=1") {
                    json!({"sha": ROOT, "truncated": true, "tree": []})
                } else {
                    panic!("unexpected read after rejected snapshot");
                };
                Ok(serde_json::to_vec(&value).unwrap())
            })
            .await
            .err()
            .unwrap();
            assert_eq!(error.code, if truncated { Code::InvalidInput } else { Code::Conflict });
        }
    }
}
