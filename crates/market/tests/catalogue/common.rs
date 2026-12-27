#![allow(dead_code)]
use chausar_kernel::{Ctx, Kernel, Module, testkit};
use chausar_market::Market;
use chausar_market::catalog::sign;
use chausar_providers::testkit::{Scripted, Step, answer};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Desk {
    pub k: Kernel,
    pub c: Ctx,
    pub brain: Arc<Scripted>,
    pub dir: PathBuf,
}

fn none() -> Vec<Box<dyn Module>> {
    vec![]
}

impl Desk {
    pub async fn new() -> Desk {
        Self::with(Scripted::replying(|_| vec![answer("Noted.")])).await
    }
    pub async fn with(brain: Arc<Scripted>) -> Desk {
        let ms: Vec<Box<dyn Module>> = vec![
            Box::new(chausar_business::Business),
            Box::new(chausar_agents::Agents),
            Box::new(chausar_providers::testkit::module(brain.clone())),
            Box::new(chausar_workflows::Workflows),
            Box::new(chausar_dashboards::Dashboards),
            Box::new(chausar_connect::Connect::default()),
            Box::new(Market::new(none)),
        ];
        let k = testkit::kernel(ms).await;
        let c = testkit::owner(&k);
        let dir = k.home().root().join("packages");
        std::fs::create_dir_all(&dir).unwrap();
        Desk { k, c, brain, dir }
    }
    pub async fn ok(&self, op: &str, input: Value) -> Value {
        match self.c.call(op, input.clone()).await {
            Ok(v) => v,
            Err(e) => panic!("{op} {input}: {} {:?} {:?} {:?}", e.message, e.recovery, e.data, e.detail),
        }
    }
    pub async fn get(&self, kind: &str, id: &str, source: Option<&str>) -> Value {
        self.ok("market.get", json!({"kind": kind, "id": id, "source": source})).await
    }
    /// Preview, then install exactly what was shown.
    pub async fn install(&self, kind: &str, id: &str, source: Option<&str>, values: Value) -> Value {
        let d = self.get(kind, id, source).await;
        assert!(d["blocked"].as_array().unwrap().is_empty(), "{kind}/{id} blocked: {}", d["blocked"]);
        self.ok(
            "market.install",
            json!({"kind": kind, "id": id, "source": source, "content": d["content"], "values": values}),
        )
        .await
    }
    /// A folder source the owner added, holding `packages`.
    pub async fn folder(&self, name: &str) -> (String, PathBuf) {
        let p = self.dir.join(name);
        std::fs::create_dir_all(&p).unwrap();
        let s = self.ok("market.source_add", json!({"kind": "folder", "location": p, "title": name})).await;
        (s["id"].as_str().unwrap().to_string(), p)
    }
}

/// A shipped package's files, to copy into a folder and change.
pub fn shipped(kind_dir: &str, id: &str) -> BTreeMap<String, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog").join(kind_dir).join(id);
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(&root).unwrap().flatten() {
        if e.path().is_file() {
            out.insert(
                e.file_name().to_string_lossy().to_string(),
                std::fs::read_to_string(e.path()).unwrap(),
            );
        }
    }
    out
}

/// Write a package into a folder, as `publisher`, signed with `seed` when given.
pub fn write(
    dir: &Path,
    mut files: BTreeMap<String, String>,
    publisher: (&str, &str),
    version: &str,
    seed: Option<[u8; 32]>,
) -> PathBuf {
    let mut m: Value = serde_norway::from_str(&files["package.yaml"]).unwrap();
    m["publisher"] = json!({"id": publisher.0, "name": publisher.1});
    m["version"] = json!(version);
    files.insert("package.yaml".into(), serde_norway::to_string(&m).unwrap());
    files.remove("package.sig");
    if let Some(seed) = seed {
        let hash = chausar_market::catalog::package::hash_files(&files);
        files.insert("package.sig".into(), sign::sign(&seed, publisher.0, &hash));
    }
    let out = dir.join(format!("{}-{version}", m["id"].as_str().unwrap()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    for (k, v) in &files {
        std::fs::write(out.join(k), v).unwrap();
    }
    out
}

pub fn edit(files: &mut BTreeMap<String, String>, file: &str, f: impl FnOnce(&mut Value)) {
    let mut v: Value = serde_norway::from_str(&files[file]).unwrap();
    f(&mut v);
    files.insert(file.into(), serde_norway::to_string(&v).unwrap());
}

pub fn says(steps: Vec<Step>) -> Vec<Step> {
    steps
}
