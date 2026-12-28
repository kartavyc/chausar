//! App Studio owns the two files in a declarative project. Model requests only return data.
mod blueprint;
mod history;

use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use chausar_files::{Store, blocking, model::File};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Role, Setup};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Projects(Mutex<HashSet<(String, String)>>);

struct Lease {
    projects: Arc<Projects>,
    key: (String, String),
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.projects.0.lock().unwrap_or_else(|err| err.into_inner()).remove(&self.key);
    }
}

#[derive(Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AppStudioRevision")]
struct Revision {
    id: String,
    version: u32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AppStudioChangeIn")]
struct Change {
    slug: String,
    app: Revision,
    metadata: Revision,
    change: Edit,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "AppStudioEdit")]
enum Edit {
    Save { text: String, note: Option<String> },
    Generate { request: String },
    Restore { version: u32, undo: Option<bool> },
}

fn busy() -> Error {
    Error::new(Code::NotAllowedNow, "This app project is busy.")
        .recovery("Wait for the current app change or chat reply to finish.")
        .data(json!({"reason": "busy"}))
}

fn stale(version: u32) -> Error {
    Error::conflict("This app project changed while you were working.")
        .recovery("Reload the app and review the latest version.")
        .data(json!({"version": version.to_string()}))
}

fn active(c: &Ctx) -> Result<()> {
    if c.cancel.is_cancelled() || c.k.stopping().is_cancelled() {
        return Err(Error::new(Code::Cancelled, "The app change was cancelled."));
    }
    Ok(())
}

fn project_chat(db: &Connection, ws: &str, slug: &str, id: &str) -> Result<Conversation> {
    let chat = conversation::in_workspace(db, ws, id)?;
    if chat.kind != ConversationKind::Direct
        || chat.state == ConversationState::Archived
        || chat.parent_id.is_some()
        || !conversation::direct_context(db, &chat)?
        || !chat.about.as_ref().is_some_and(|a| a.kind == "app_studio" && a.id == slug)
    {
        return Err(Error::not_found("app project", slug));
    }
    if conversation::context_busy(db, &chat)? {
        return Err(busy());
    }
    Ok(chat)
}

fn generation_open(chat: Conversation) -> Result<Conversation> {
    if chat.state != ConversationState::Open {
        return Err(Error::new(Code::NotAllowedNow, "Resume the project chat before using AI."));
    }
    Ok(chat)
}

async fn generate(c: &Ctx, project: &history::Project, request: &str) -> Result<String> {
    let check = project.guard(c);
    let chat = c.read(|db| generation_open(check.check(db)?))?;
    let scope = c.clone().with_write_check(move |db| generation_open(check.check(db)?).map(drop));
    let instructions = "Build or edit a local declarative mini app. Follow the app change request below. \
        Return only the complete app blueprint as a JSON object. Use schemaVersion 1. \
        The blueprint has title, subtitle, accent, initialState, blocks and checks. \
        Use only metric, counter, text_input, toggle, choice, checklist, action_button and note controls. \
        Keep the existing controls and checks unless the request calls for changes. \
        Use plain text and local state only. Do not output code, markup, secrets, or remote resources. \
        If you cannot make the change, return only {\"refused\":true}.";
    let ask = crate::ask::Ask {
        prompt: format!("{instructions}\n\nApp change request:\n{request}"),
        context: Some(Value::String(project.text.clone())),
        agent_id: chat.agent_ids.first().cloned(),
        choice: chat.choice,
        conversation_id: Some(project.conversation.clone()),
        title: Some("Edit app with AI".into()),
        // No tools and no access to live project files. A failed run leaves the before checkpoint.
        tools: Some(vec![]),
        ..Default::default()
    };
    let answer: crate::ask::Answer =
        serde_json::from_value(scope.call("agents.ask", serde_json::to_value(ask)?).await?)?;
    blueprint::from_model(&answer.text)
}

async fn edit(c: Ctx, input: Change) -> Result<File> {
    if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Owner | Role::Member, .. }) {
        return Err(Error::new(Code::Denied, "Your role does not allow changes to this app project."));
    }
    let ws = c.workspace()?.to_string();
    if !history::valid_slug(&input.slug) {
        return Err(Error::not_found("app project", &input.slug));
    }
    let projects = c.k.ext::<Projects>().ok_or_else(|| Error::internal("missing App Studio state"))?;
    let key = (ws, input.slug.clone());
    if !projects.0.lock().unwrap_or_else(|err| err.into_inner()).insert(key.clone()) {
        return Err(busy());
    }
    let lease = Arc::new(Lease { projects, key });
    let copy = c.clone();
    let app = input.app;
    let metadata = input.metadata;
    let slug = input.slug;
    let (project, change) = blocking(move || {
        let store = Store::new(copy.k.clone());
        let project = history::Project::load(&copy, &store, slug, &app, &metadata)?;
        let change = match input.change {
            Edit::Save { text, note } => {
                blueprint::parse(&text)?;
                Prepared::Write(text, note)
            }
            Edit::Generate { request } => {
                if request.trim().is_empty() || request.len() > 8_000 {
                    return Err(Error::invalid("Describe the app change in up to 8,000 bytes."));
                }
                blueprint::check_model_input(&project.text, &request)?;
                project.checkpoint(&copy, "Before AI app change")?;
                Prepared::Generate(request)
            }
            Edit::Restore { version, undo } => {
                let text = project.previous(&store, version)?;
                blueprint::parse(&text)?;
                let note = if undo == Some(true) {
                    format!("Undid restore back to version {version}")
                } else {
                    format!("Restored from version {version}")
                };
                Prepared::Write(text, Some(note))
            }
        };
        Ok((project, change))
    })
    .await?;

    let (text, note, before_saved) = match change {
        Prepared::Write(text, note) => (text, note, false),
        Prepared::Generate(request) => {
            let next = generate(&c, &project, request.trim()).await?;
            (next, Some("Edited app with AI".into()), true)
        }
    };
    // The store deduplicates identical bytes. Do not report a restore or generation that never changed them.
    if serde_json::from_str::<Value>(&project.text).ok() == serde_json::from_str::<Value>(&text).ok() {
        return Err(Error::new(Code::NotAllowedNow, "This change leaves the app as it is."));
    }
    project.publish(&c, lease, text, note, before_saved).await
}

enum Prepared {
    Write(String, Option<String>),
    Generate(String),
}

pub(super) fn register(setup: &mut Setup) {
    setup.provide(Arc::new(Projects::default()));
    setup.ops.add(
        Op::write("app_studio.change", "Change an app project").ui_only().for_team().timeout(3600).describe(
            "Save, generate or restore a local declarative app against the file revisions you opened.",
        ),
        edit,
    );
}
