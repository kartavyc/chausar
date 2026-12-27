//! The wording of every message the service sends by itself. The owner writes all of it. Until a
//! message has wording, it is work for a person instead.

use crate::db::setting;
use crate::{lint, topics};
use chausar_kernel::{Ctx, DONE, Empty, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// One message there is.
struct Known {
    kind: &'static str,
    /// When it goes.
    note: &'static str,
    /// The blanks that can be filled in besides `{name}` and `{page}`, which every one has.
    blanks: &'static [&'static str],
}
const KNOWN: &[Known] = &[
    Known { kind: "invite", note: "You picked somebody from the waiting list.", blanks: &[] },
    Known {
        kind: "opt_in_reminder",
        note: "They have not answered the invitation for two days. It goes once.",
        blanks: &[],
    },
    Known {
        kind: "holding",
        note: "Somebody is unhappy, in trouble, asks for a person, money back or their data. One sentence, with no time and no money in it.",
        blanks: &[],
    },
    Known { kind: "question", note: "Something they need to decide is on their page.", blanks: &[] },
    Known { kind: "shortlist_ready", note: "Roles were put on their page.", blanks: &["count"] },
    Known {
        kind: "role_closed",
        note: "A role they chose is no longer open.",
        blanks: &["title", "company"],
    },
    Known {
        kind: "application_ready",
        note: "An application waits for their yes.",
        blanks: &["title", "company"],
    },
    Known {
        kind: "apply_yourself",
        note: "An employer wants them to apply themselves.",
        blanks: &["title", "company", "link"],
    },
    Known {
        kind: "contact_declined",
        note: "An employer asked us not to write again.",
        blanks: &["company"],
    },
    Known {
        kind: "interview_confirm",
        note: "An interview has a time, and they should confirm it.",
        blanks: &["company", "when"],
    },
    Known {
        kind: "interview_prep",
        note: "Their interview preparation is on their page.",
        blanks: &["company"],
    },
    Known { kind: "nudge_opted_in", note: "Their profile has waited for them.", blanks: &["times"] },
    Known { kind: "nudge_targets_proposed", note: "Roles have waited for their answer.", blanks: &["times"] },
    Known {
        kind: "nudge_awaiting_approval",
        note: "An application has waited for their yes.",
        blanks: &["times"],
    },
    Known { kind: "nudge_interview", note: "An interview has waited for their answer.", blanks: &["times"] },
];

/// One message the service sends by itself.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Wording {
    pub kind: String,
    /// When it goes.
    pub when: String,
    /// What can be filled in, written like `{name}`.
    pub blanks: Vec<String>,
    /// Your words. Without any, it becomes a to-do instead.
    pub text: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct TextSave {
    /// Which message, such as `opt_in_reminder` or `nudge_targets_proposed`.
    pub kind: String,
    /// The words. `{name}` is the candidate's first name and `{page}` a new private link for them.
    /// With `{company}`, `{title}` or `{link}` in it, you are shown each message before it goes.
    /// Empty removes it.
    pub text: String,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.texts", "Read the wording of the service's messages")
            .describe("Every message the service sends by itself, when it goes, and your words for it."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                KNOWN
                    .iter()
                    .map(|k| {
                        Ok(Wording {
                            kind: k.kind.into(),
                            when: k.note.into(),
                            blanks: ["name", "page"]
                                .iter()
                                .chain(k.blanks)
                                .map(|b| format!("{{{b}}}"))
                                .collect(),
                            text: setting(db, ws, &format!("text.{}", k.kind))?,
                        })
                    })
                    .collect::<Result<Vec<_>>>()
            })
        },
    );
    s.ops.add(
        Op::write("careers.text_save", "Set the wording of a service message")
            .describe("Until a message has wording, it becomes a to-do instead of being sent.")
            .ui_only(),
        |c: Ctx, i: TextSave| async move {
            let ws = c.workspace()?.to_string();
            if let Some(p) = lint::promises(&i.text) {
                return Err(Error::invalid(p.message));
            }
            // It goes to somebody who is unhappy or in trouble, before anybody has looked.
            if i.kind.trim() == topics::HOLDING
                && let Some(why) = topics::not_holding(&i.text)
            {
                return Err(
                    Error::invalid(why).recovery("Write one sentence that says a person will look at it.")
                );
            }
            c.write(|tx| {
                // The same words go to everyone, so only a term decided for everyone may be in them.
                if let Some(f) = lint::unset_terms(tx, &ws, None, &i.text)?.into_iter().next() {
                    return Err(Error::invalid(f.message));
                }
                let key = format!("text.{}", i.kind.trim());
                if i.text.trim().is_empty() {
                    tx.execute("DELETE FROM careers_settings WHERE workspace_id=? AND key=?", [&ws, &key])?;
                } else {
                    crate::db::set(tx, &ws, &key, &json!(i.text.trim()))?;
                }
                Ok(DONE)
            })
        },
    );
}
