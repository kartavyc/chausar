//! The approved WhatsApp templates this service may use: one that says there is news, with a button,
//! and one that invites somebody. The owner picks them from the ones WhatsApp approved. WhatsApp can
//! move a template to another category later, which changes how many of them a person may get.

use crate::db::{need, setting};
use crate::{flags, heard};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Ms, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// Says that there is news and has a button to see it.
    Notice,
    /// Asks somebody who signed up whether they want to take part.
    Invite,
}
impl Which {
    pub fn key(self) -> &'static str {
        match self {
            Which::Notice => "template.notice",
            Which::Invite => "template.invite",
        }
    }
}
/// A template the owner chose, as WhatsApp had it then.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Template {
    pub name: String,
    pub language: String,
    /// What WhatsApp counts it as, such as `UTILITY` or `MARKETING`.
    pub category: String,
    /// Whether it has a blank for their first name.
    pub with_name: bool,
    pub chosen_at: Ms,
}
impl Template {
    pub fn params(&self, name: &str) -> Vec<String> {
        self.with_name.then(|| crate::messages::first_name(name).to_string()).into_iter().collect()
    }
}
fn said(category: &str) -> String {
    category.to_lowercase()
}
/// The chosen template with this name, whichever it is for.
pub fn chosen(c: &Connection, ws: &str, name: &str) -> Result<Option<Template>> {
    for w in [Which::Notice, Which::Invite] {
        if let Some(t) = setting::<Template>(c, ws, w.key())?.filter(|t| t.name == name) {
            return Ok(Some(t));
        }
    }
    Ok(None)
}
/// The template as WhatsApp has it now.
async fn look(c: &Ctx, name: &str, language: &str) -> Result<Value> {
    let c = c.clone().with_actor(Actor::system("careers"));
    let all = need(&c, "connections.list", "WhatsApp", json!({})).await?;
    let id = all
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["connector"] == "whatsapp" && x["state"] == "ready")
        .and_then(|x| x["id"].as_str())
        .ok_or_else(|| Error::missing("whatsapp", "Connect your WhatsApp number first."))?;
    let mut cursor = Value::Null;
    for _ in 0..20 {
        let page = need(&c, "whatsapp.templates", "WhatsApp", json!({"connection_id": id, "cursor": cursor}))
            .await?;
        if let Some(t) = page["templates"].as_array().into_iter().flatten().find(|t| {
            t["name"] == name && t["language"].as_str().unwrap_or("en").eq_ignore_ascii_case(language)
        }) {
            return Ok(t.clone());
        }
        cursor = page["next"].clone();
        if cursor.is_null() {
            break;
        }
    }
    Err(Error::not_found("WhatsApp template", name)
        .recovery("Choose one from your WhatsApp account, with its language."))
}
/// Its words, and whether it has a button that answers.
fn parts(t: &Value) -> (String, bool) {
    let all = || t["components"].as_array().into_iter().flatten();
    let is = |c: &Value, k: &str| c["type"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(k));
    let body = all().find(|c| is(c, "BODY")).and_then(|c| c["text"].as_str()).unwrap_or_default().to_string();
    let answers = all()
        .filter(|c| is(c, "BUTTONS"))
        .flat_map(|c| c["buttons"].as_array().into_iter().flatten())
        .any(|b| b["type"].as_str().is_some_and(|k| k.eq_ignore_ascii_case("QUICK_REPLY")));
    (body, answers)
}

/// WhatsApp accepted a template and did not deliver it, because the person had enough of its kind.
/// Trying again makes that worse, so the owner is told which template and what it counts as.
pub async fn held_back(c: &Ctx, ws: &str, t: Option<&Template>, name: &str) -> Result<()> {
    let words = match t {
        None => format!(
            "WhatsApp held back a message to {name}: it limits how many messages one person gets from a business. It goes out when {name} writes. Nothing is tried again by itself."
        ),
        Some(t) => {
            let now = look(c, &t.name, &t.language)
                .await
                .ok()
                .and_then(|v| v["category"].as_str().map(str::to_string));
            let is = now.as_deref().unwrap_or(&t.category);
            let (name_of, is, was) = (&t.name, said(is), said(&t.category));
            if is == was {
                format!(
                    "WhatsApp held back the template \"{name_of}\" to {name}. Its category is {is}, and WhatsApp limits how many of those one person gets. What it was about is kept and goes out when {name} writes. Nothing is tried again by itself. A template approved as utility is not limited like this."
                )
            } else {
                format!(
                    "WhatsApp held back the template \"{name_of}\" to {name}. Its category is now {is}, and it was {was} when you chose it. WhatsApp limits how many of those one person gets. What it was about is kept and goes out when {name} writes. Nothing is tried again by itself. A template approved as utility is not limited like this."
                )
            }
        }
    };
    let key = format!("template:{}", t.map_or("-", |t| t.name.as_str()));
    c.write(|tx| flags::raise(tx, ws, None, "ops", &key, &words))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TemplateSave {
    /// `notice` for "there is news" with a button, `invite` for asking somebody to take part.
    pub which: Which,
    /// Its name in your WhatsApp account. Empty stops using one.
    pub name: String,
    /// Such as `en` or `hi`.
    pub language: Option<String>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Chosen {
    pub notice: Option<Template>,
    pub invite: Option<Template>,
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.template_save", "Choose the WhatsApp template for a first message")
            .describe("Used when somebody has not written for a day. Read from your WhatsApp account, and only one that WhatsApp approved.")
            .ui_only(),
        |c: Ctx, i: TemplateSave| async move {
            heard::owner_only(&c, "choose a template")?;
            let ws = c.workspace()?.to_string();
            if i.name.trim().is_empty() {
                c.write(|tx| {
                    tx.execute("DELETE FROM careers_settings WHERE workspace_id=? AND key=?", [&ws, i.which.key()])?;
                    Ok(())
                })?;
                return Ok(None);
            }
            let language = i.language.as_deref().unwrap_or("en");
            let t = look(&c, i.name.trim(), language).await?;
            if !t["status"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("approved")) {
                return Err(Error::new(Code::NotAllowedNow, "WhatsApp has not approved that template yet.")
                    .recovery("Wait for its approval, or choose another one."));
            }
            let (body, answers) = parts(&t);
            if i.which == Which::Notice && !answers {
                return Err(Error::invalid("That template has no button they can tap to see the news.")
                    .recovery("Choose one with a quick reply button, such as \"Show me\"."));
            }
            let blanks = body.matches("{{").count();
            if blanks > 1 {
                return Err(Error::invalid("That template has more blanks than their first name.")
                    .recovery("Choose one that says the same to everybody, with a blank for the name at most."));
            }
            let t = Template {
                name: i.name.trim().into(),
                language: language.into(),
                category: t["category"].as_str().unwrap_or("unknown").into(),
                with_name: blanks == 1,
                chosen_at: c.k.now(),
            };
            c.write(|tx| crate::db::set(tx, &ws, i.which.key(), &serde_json::to_value(&t)?))?;
            Ok(Some(t))
        },
    );
    s.ops.add(
        Op::read("careers.templates", "See which WhatsApp templates are used"),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                Ok(Chosen {
                    notice: setting(db, ws, Which::Notice.key())?,
                    invite: setting(db, ws, Which::Invite.key())?,
                })
            })
        },
    );
}
