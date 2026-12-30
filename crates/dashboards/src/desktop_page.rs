//! The packaged shell asks for one page, under the host owner's authority. Its
//! launcher and isolated window hold neither an engine credential nor a general API.
mod questions;
mod upgrade;

use crate::{data, doc::Doc, hash, question, render, store};
use chausar_kernel::{Code, Ctx, Error, Kernel, Ms, Op, Result, Setup, base, new_id};
use chausar_server::desktop_questions as desktop;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DesktopPageTarget")]
struct Page {
    id: String,
    page: String,
    version: u32,
    /// The native installation's saved scope. Omitted only when reviewing an installation.
    scope: Option<String>,
    /// Native windows bind even a render to their own saved copy.
    launcher: Option<String>,
    revision: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct View {
    target: Page,
    render: bool,
    review_launcher: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct ViewResult {
    title: String,
    scope: String,
    records_omitted: bool,
    ask_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    audience: Option<upgrade::DesktopAudience>,
    #[serde(skip_serializing_if = "Option::is_none")]
    upgrade: Option<upgrade::DesktopUpgrade>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launcher: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    html: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LauncherAccess {
    targets: Vec<Page>,
    /// Inspect individual installed copies without reading or running the page.
    #[serde(default)]
    launchers: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct LauncherAccessResult {
    account: String,
    current: Vec<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    permissions: Vec<LauncherPermissions>,
}

#[derive(Serialize, JsonSchema)]
struct LauncherPermissions {
    launcher: String,
    version: u32,
    current: bool,
    ask: bool,
    notify: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Ask {
    target: Page,
    question: String,
    key: String,
}

fn unavailable() -> Error {
    Error::new(Code::NotFound, "This desktop page is no longer available.")
}

fn host(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.is_local_script() || c.model_request().is_some() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Open this page on the computer that installed it."));
    }
    c.workspace()
}

struct CheckedPage {
    scope: String,
    workspace: String,
    page: crate::doc::Page,
    source: Result<Option<question::Source>>,
}

fn check_copy(k: &Kernel, ws: &str, target: &Page) -> Result<()> {
    if let Some(id) = &target.launcher {
        let grant = desktop::Grant::installed(k, id)?;
        if !questions::matches(&grant, ws, target) {
            return Err(unavailable());
        }
    } else if target.revision.is_some() {
        return Err(unavailable());
    }
    Ok(())
}

fn checked(k: &Kernel, db: &Connection, ws: &str, target: &Page) -> Result<CheckedPage> {
    check_copy(k, ws, target)?;
    PageAccess::read(db, k.now())?.check(db, ws, target)
}

struct PageAccess {
    now: Ms,
    account: String,
    session: Value,
}

impl PageAccess {
    fn read(db: &Connection, now: Ms) -> Result<Self> {
        let (account, session) = chausar_server::desktop_account_scope(db, now)?;
        Ok(Self { now, account: hash(&account.to_string()), session })
    }

    fn check(&self, db: &Connection, ws: &str, target: &Page) -> Result<CheckedPage> {
        self.resolve(db, ws, target, false)
    }

    // Historical documents are used only to prove continuity of a grant, never to render or ask.
    fn resolve(&self, db: &Connection, ws: &str, target: &Page, historical: bool) -> Result<CheckedPage> {
        let workspace = base::workspace(db, ws).map_err(|_| unavailable())?;
        let mut dashboard = store::get(db, self.now, ws, &target.id).map_err(|_| unavailable())?;
        if historical && target.version < dashboard.version {
            let mut doc = store::version_doc(db, ws, &target.id, target.version)?;
            crate::doc::page_ids(&mut doc.pages);
            dashboard.pages = doc.pages;
            dashboard.title = doc.title;
            dashboard.version = target.version;
        }
        if workspace.state != base::WorkspaceState::Active
            || dashboard.version != target.version
            || chausar_kernel::hold::is_held(db, ws)?
        {
            return Err(unavailable());
        }
        let index = dashboard.pages.iter().position(|page| page.id == target.page).ok_or_else(unavailable)?;
        let page = dashboard.pages.swap_remove(index);
        let page_scope = hash(&serde_json::to_string(&(
            &self.session,
            ws,
            workspace.created_at,
            workspace.updated_at,
            &dashboard.id,
            dashboard.created_at,
            dashboard.version,
            &dashboard.title,
            &page,
        ))?);
        // An older installation only approved a standalone question. It must
        // never acquire a chat audience. Bind new installations to that audience,
        // including the source run, for every subsequent grant check.
        let source =
            question::source(db, ws, &target.id, &target.page, target.version, &chausar_kernel::Actor::Owner)
                .map_err(|_| unavailable());
        let page_scope = match &source {
            Ok(None) => page_scope,
            Ok(Some(source)) => hash(&json!([page_scope, source]).to_string()),
            Err(_) => hash(&json!([page_scope, "no questions"]).to_string()),
        };
        let scope = format!("{}:{page_scope}", self.account);
        let scope = match &target.scope {
            // Older installations stored only the page and login fingerprint.
            Some(saved) if *saved == scope || *saved == page_scope => saved.clone(),
            Some(_) => return Err(unavailable()),
            None => scope,
        };
        Ok(CheckedPage { scope, workspace: workspace.name, page, source })
    }
}

async fn launcher_access(c: Ctx, i: LauncherAccess) -> Result<LauncherAccessResult> {
    let ws = host(&c)?;
    if i.launchers.len() > 100 {
        return Err(unavailable());
    }
    let installed = i
        .launchers
        .iter()
        .filter_map(|id| desktop::Grant::installed(&c.k, id).ok())
        .filter(|g| g.workspace == ws)
        .collect::<Vec<_>>();
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let access = PageAccess::read(&snapshot, c.k.now())?;
        let mut current = Vec::with_capacity(i.targets.len());
        for target in i.targets {
            // A current page only proves access to an installation when its saved scope matches.
            let available = if target.scope.is_some() && check_copy(&c.k, ws, &target).is_ok() {
                match access.check(&snapshot, ws, &target) {
                    Ok(_) => true,
                    Err(e) if e.code == Code::NotFound => false,
                    Err(e) => return Err(e),
                }
            } else {
                false
            };
            current.push(available);
        }
        let mut permissions = Vec::new();
        for grant in installed {
            let page = questions::target(&grant);
            let valid = access.check(&snapshot, ws, &page).is_ok();
            // Same ownership rule as native revocation. A legacy copy with no
            // known owner must still match this session and exact page.
            let account = grant.scope.split_once(':').map(|(id, _)| id).or(grant.owner.as_deref());
            if account.map_or(valid, |id| id == access.account) {
                permissions.push(LauncherPermissions {
                    version: page.version,
                    current: valid,
                    ask: grant.can_ask(),
                    notify: grant.can_notify(),
                    launcher: grant.id,
                });
            }
        }
        Ok(LauncherAccessResult { account: access.account, current, permissions })
    })
}

async fn view(c: Ctx, i: View) -> Result<ViewResult> {
    let ws = host(&c)?;
    let read = || {
        c.read(|db| {
            let snapshot = db.unchecked_transaction()?;
            checked(&c.k, &snapshot, ws, &i.target)
        })
    };
    let (shown, upgrade) = if let Some(id) = &i.review_launcher {
        if i.render || i.target.scope.is_some() || i.target.launcher.is_some() || i.target.revision.is_some()
        {
            return Err(unavailable());
        }
        let (shown, review) = upgrade::review(&c, ws, id, &i.target)?;
        (shown, Some(review))
    } else {
        (read()?, None)
    };
    let CheckedPage { scope, workspace, mut page, source } = shown;
    let ask_available = source.is_ok();
    let audience = source.ok().flatten().map(upgrade::DesktopAudience::from);
    if i.render && i.target.scope.is_none() {
        return Err(unavailable());
    }
    let title = page.title.clone();
    let records_omitted = page.widgets.iter().any(|w| w.kind == "records");
    let html = if i.render {
        // A rendered page has the same boundary as a printable report. Live records
        // with workspace actions stay in the main dashboard.
        page.widgets.retain(|w| w.kind != "records");
        let mut dashboard = c.read(|db| store::get(db, c.k.now(), ws, &i.target.id))?;
        if dashboard.version != i.target.version {
            return Err(unavailable());
        }
        dashboard.pages = vec![page];
        let values = data(&c, &dashboard, Some(&i.target.page)).await?;
        read()?;
        let doc = Doc { title: title.clone(), pages: dashboard.pages };
        let html = render::report(&doc, &values, &workspace, "");
        Some(html.replacen(
            "<head>",
            "<head><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">",
            1,
        ))
    } else {
        None
    };
    Ok(ViewResult {
        title,
        scope,
        launcher: (i.target.scope.is_none() && upgrade.is_none()).then(|| new_id("pageapp")),
        ask_available,
        audience,
        upgrade,
        html,
        records_omitted,
    })
}

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(desktop::Check(questions::check_run)));
    let o = &mut s.ops;
    o.add(
        Op::read("dashboards.desktop_question", "Read the desktop page question").ui_only().owner_only(),
        questions::status,
    );
    o.add(Op::read("dashboards.desktop_page", "Read one desktop page").ui_only(), view);
    o.add(
        Op::read("dashboards.desktop_launcher_access", "Check desktop launcher access")
            .ui_only()
            .owner_only(),
        launcher_access,
    );
    o.add(
        Op::write("dashboards.desktop_ask", "Ask about one desktop page").ui_only(),
        |c: Ctx, i: Ask| async move {
            let ws = host(&c)?.to_owned();
            let question = i.question.trim();
            if question.is_empty() || question.chars().count() > 2000 {
                return Err(unavailable());
            }
            let (launcher, request) = desktop::request_parts(&i.key).ok_or_else(unavailable)?;
            let (mut input, scope) = c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let (page, source, scope) = questions::authorized(&c.k, &snapshot, &ws, launcher, &i.target)?;
                let mut input = json!({
                    "prompt": question,
                    "context": {"page": page.title},
                    "tools": [],
                    "background": true,
                });
                question::address_launcher(&mut input, &i.target.id, source.as_ref());
                Ok((input, scope))
            })?;
            let key = desktop::key(launcher, &scope, request);
            let k = c.k.clone();
            input["key"] = json!(key);
            c.with_desktop_question(key.clone())
                .with_write_check(move |db| questions::check_run(&k, db, &ws, &key))
                .call("agents.ask", input)
                .await
        },
    );
}
