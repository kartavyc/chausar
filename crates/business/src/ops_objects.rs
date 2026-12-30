//! `objects.*` operations: the public surface of the ontology.

pub(crate) mod crm_guard;

use crate::crm::access;
use crate::objects::{self, Change, Fields, Link, Managed, NewObject, Source};
use crate::projection::{self, Project, Projected};
use crate::query::{self, Query, QueryResult};
use crate::types::{self, TypeDef, TypeSave};
use chausar_kernel::{ById, Ctx, Effect, Error, Facts, Op, RecordStage, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const CREATE: &str = "objects.create";

/// Reserved for the transaction that binds the reviewed fee letter to a billing customer.
pub const JOB_SEARCH_FEE_REVIEW_SOURCE: &str = "playbooks.job_search_fee_bind:price_reviewed";

fn check_source(source: Option<&str>) -> chausar_kernel::Result<()> {
    if source == Some(JOB_SEARCH_FEE_REVIEW_SOURCE) {
        return Err(Error::invalid("Only the fee review can record this source."));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LinkInput {
    pub rel: String,
    pub to: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Create {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(default)]
    pub fields: Fields,
    #[serde(default)]
    pub links: Vec<LinkInput>,
    /// For a note or commitment from a customer brief, the active customer version reviewed.
    #[serde(default)]
    pub customer_version: Option<u32>,
    /// `owner`, `playbook:{id}`, `agent:{id}`.
    #[serde(default)]
    pub origin: Option<String>,
    /// Where the values came from (`connector:gmail`, `import:csv`), kept as lineage.
    #[serde(default)]
    pub source: Option<String>,
    /// Start in this state instead of the first one.
    #[serde(default)]
    pub state: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Update {
    pub id: String,
    pub fields: Fields,
    /// The version you saw. A different saved version is a conflict.
    #[serde(default)]
    pub version: Option<u32>,
    #[serde(default)]
    pub source: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Get {
    pub id: String,
    #[serde(default)]
    pub links: bool,
    /// Include which source or run last set each field.
    #[serde(default)]
    pub lineage: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LinkOp {
    pub from: String,
    pub rel: String,
    pub to: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Related {
    pub id: String,
    #[serde(default)]
    pub rel: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Move {
    pub id: String,
    /// A step of the type's lifecycle, such as `win` or `start`.
    pub event: String,
    #[serde(default)]
    pub reason: Option<String>,
    /// The version you saw. A different saved version is a conflict.
    #[serde(default)]
    pub version: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Merge {
    /// The record to keep. Its values win.
    pub into: String,
    /// Duplicates to fold into it.
    pub from: Vec<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListRecordTypes {
    /// Also include agent tables the owner removed from active lists.
    #[serde(default)]
    include_archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TypeName {
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Act {
    pub id: String,
    pub action: String,
    /// Merged over the action's own input.
    #[serde(default)]
    pub input: Option<serde_json::Map<String, Value>>,
    /// The `seen` mark from a first press that answered with what the action does.
    #[serde(default)]
    pub seen: Option<String>,
}

fn object_fact(id: &str, summary: String) -> Facts {
    Facts { object_id: Some(id.into()), summary: Some(summary), ..Default::default() }
}
fn id_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

async fn general_edit(c: Ctx, v: Value) -> chausar_kernel::Result<()> {
    let ws = c.workspace()?;
    let id = id_of(&v, "id");
    c.read(|db| crm_guard::edit(&c, db, ws, &id))
}

async fn general_archive(c: Ctx, v: Value) -> chausar_kernel::Result<()> {
    let ws = c.workspace()?;
    let id = id_of(&v, "id");
    c.read(|db| crm_guard::archive(&c, db, ws, &id))
}

async fn general_create(c: Ctx, v: Value) -> chausar_kernel::Result<()> {
    let i: Create = chausar_kernel::op::parse(v)?;
    check_source(i.source.as_deref())?;
    let ws = c.workspace()?;
    c.read(|db| crm_guard::create(&c, db, ws, &types::get(db, ws, &i.type_)?, &i))
}

async fn general_update(c: Ctx, v: Value) -> chausar_kernel::Result<()> {
    let i: Update = chausar_kernel::op::parse(v)?;
    check_source(i.source.as_deref())?;
    let ws = c.workspace()?;
    c.read(|db| {
        let o = objects::load_visible(db, ws, &i.id)?;
        crm_guard::update(&c, db, ws, &o, &types::get(db, ws, &o.type_)?, &i.fields)
    })
}

async fn general_link(c: Ctx, v: Value, linking: bool) -> chausar_kernel::Result<()> {
    let ws = c.workspace()?;
    let i: LinkOp = chausar_kernel::op::parse(v)?;
    c.read(|db| crm_guard::link(&c, db, ws, &i, linking))
}

/// The dashboard has checked a one-time grant inside this transaction.
/// Only a single field can enter this path. The record never leaves it.
pub fn update_page_field(
    c: &Ctx,
    tx: &chausar_kernel::Tx,
    ws: &str,
    record: (&str, u32),
    field: String,
    value: Value,
    source: String,
) -> chausar_kernel::Result<()> {
    let update = Update {
        id: record.0.to_owned(),
        version: Some(record.1),
        fields: Fields::from_iter([(field, value)]),
        source: Some(source),
    };
    update_record(c, tx, ws, update, true).map(|_| ())
}

fn update_record(
    c: &Ctx,
    tx: &chausar_kernel::Tx,
    ws: &str,
    i: Update,
    page_field: bool,
) -> chausar_kernel::Result<objects::Object> {
    let row = objects::get(tx, ws, &i.id, false, false, tx.now)?;
    let t = types::get(tx, ws, &row.type_)?;
    crm_guard::update(c, tx, ws, &row, &t, &i.fields)?;
    crate::writers::check(&c.actor, &t, &i.fields, false)?;
    objects::patch_record(
        tx,
        ws,
        &i.id,
        i.fields,
        i.version,
        &Source { source: i.source },
        Managed::No,
        page_field,
    )
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(Op::read("objects.types", "List record types").facts_in(crate::says::of("objects.types")).describe("Active record types with fields, links, lifecycle and actions. Use include_archived to include retired agent tables. Read this before querying or creating records. shared_with_me highlights tables the owner picked for you. Usual permissions apply."), |c: Ctx, i: ListRecordTypes| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let snapshot = db.unchecked_transaction()?;
            let mut out = types::list(&snapshot, &ws)?;
            if !i.include_archived {
                out.retain(|t| t.table_archived_at.is_none());
            }
            if let Some(agent) = c.actor.agent_id() {
                crate::table_links::highlight(&snapshot, &ws, c.k.now(), agent, &mut out)?;
            }
            Ok(out)
        })
    });
    o.add(
        Op::read("objects.type_get", "Look at one record type").facts_in(crate::says::of("objects.type_get")),
        |c: Ctx, i: TypeName| async move {
            let ws = c.workspace()?.to_string();
            let t: TypeDef = c.read(|db| types::get(db, &ws, &i.name))?;
            Ok(t)
        },
    );
    o.add(
        Op::write("objects.type_save", "Create or change a record type").facts_in(crate::actions::type_save_facts).shows_or(crate::yes::work::type_save)
            .ready(|c: Ctx, v: Value| async move {
                let i: TypeSave = serde_json::from_value(v).map_err(|e| Error::invalid(e.to_string()))?;
                crm_guard::manual_kind(&c, &i.name)?;
                crate::actions::check(&c, &i).await
            })
            .describe("Add a custom type, or add fields to a built-in one. To maintain your own new table, set agent_owned to true at creation. Only you and the owner can then change its fields, using the current version from objects.type_get. Workspace row permissions still apply. Removed fields are hidden, not deleted; a kind change is refused while saved values would not fit. Adding or changing an action asks the owner; actions may not change permissions, approvals, agents or devices.")
            .facts(|v| Facts { summary: Some(format!("Change the record type {}", id_of(v, "name"))), ..Default::default() }),
        |c: Ctx, i: TypeSave| async move {
            crate::actions::check(&c, &i).await?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                types::save_checked(tx, &ws, i, &c.actor, |old, next, backfills| {
                    crm_guard::schema(&c, tx, &ws, old, next, backfills)
                })
            })
        },
    );
    o.add(
        Op::write(CREATE, "Create a record").facts_in(crate::says::of(CREATE))
            .ready(general_create)
            .describe("Create a record. Agents use objects.customer_create for customers and leads. Fields are checked against the type; relation fields take the other record's id.")
            .facts(|v| Facts { summary: Some(format!("Create a {}", id_of(v, "type"))), ..Default::default() }),
        |c: Ctx, i: Create| async move {
            check_source(i.source.as_deref())?;
            let ws = c.workspace()?.to_string();
            c.write_with_approval_result(CREATE, |tx| {
                let t = types::get(tx, &ws, &i.type_)?;
                crm_guard::create(&c, tx, &ws, &t, &i)?;
                crate::writers::check(&c.actor, &t, &i.fields, true)?;
                let n = NewObject {
                    type_: i.type_,
                    fields: i.fields,
                    links: i.links.into_iter().map(|l| (l.rel, l.to)).collect(),
                    origin: i.origin.or_else(|| Some(c.actor.to_string())),
                    state: i.state,
                };
                let record = objects::create(tx, &ws, n, &Source { source: i.source }, Managed::No)?;
                if let Some(to) = &record.state {
                    let updates = c.k.check_record_stage(tx, &ws, &RecordStage {
                        actor: &c.actor, type_: &record.type_, fields: &record.fields, event: None, reason: None, to,
                    })?;
                    if !updates.is_empty() {
                        crm_guard::relation_changes(&c, tx, &ws, &record, &t, &updates)?;
                        return objects::patch(tx, &ws, &record.id, updates, Some(record.version), &Source::default(), Managed::No);
                    }
                }
                Ok(record)
            })
        },
    );
    o.add(
        Op::write("objects.update", "Change a record").facts_in(crate::says::of("objects.update"))
            .describe("Change some fields of a record. Send the version you read to avoid overwriting someone else's change. Agents use objects.customer_edit for customers and leads.")
            .ready(general_update)
            .facts(|v| object_fact(&id_of(v, "id"), "Change a record".into())),
        |c: Ctx, i: Update| async move {
            check_source(i.source.as_deref())?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| update_record(&c, tx, &ws, i, false))
        },
    );
    o.add(
        Op::read("objects.get", "Open a record").facts_in(crate::says::of("objects.get"))
            .describe("Read a record with its version. Use links to find records explicitly linked to a customer, such as a lead and its source."),
        |c: Ctx, i: Get| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| {
                objects::read_record(db, &ws, &i.id, c.bound(), |db| {
                    let mut record = objects::get(db, &ws, &i.id, i.links, i.lineage, now)?;
                    if access::in_directory(&record.type_) {
                        crate::crm::check_deny(&c, db, &ws, &["objects.get"], Some(&i.id))?;
                    }
                    if let Some(links) = &mut record.links {
                        access::links(&c, db, &ws, &i.id, links)?;
                    }
                    Ok(record)
                })
            })
        },
    );
    o.add(
        Op::write("objects.link", "Link two records")
            .facts_in(crate::says::of("objects.link"))
            .ready(|c, v| general_link(c, v, true))
            .facts(|v| object_fact(&id_of(v, "from"), "Link two records".into())),
        |c: Ctx, i: LinkOp| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                crm_guard::link(&c, tx, &ws, &i, true)?;
                objects::link(tx, &ws, &i.from, &i.rel, &i.to, &Source::default())
            })?;
            Ok(chausar_kernel::DONE)
        },
    );
    o.add(
        Op::write("objects.unlink", "Remove a link")
            .facts_in(crate::says::of("objects.unlink"))
            .ready(|c, v| general_link(c, v, false))
            .facts(|v| object_fact(&id_of(v, "from"), "Remove a link".into())),
        |c: Ctx, i: LinkOp| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                crm_guard::link(&c, tx, &ws, &i, false)?;
                objects::unlink(tx, &ws, &i.from, &i.rel, &i.to)
            })?;
            Ok(chausar_kernel::DONE)
        },
    );
    o.add(
        Op::read("objects.related", "Records linked to a record")
            .facts_in(crate::says::of("objects.related")),
        |c: Ctx, i: Related| async move {
            let ws = c.workspace()?.to_string();
            let out: Vec<Link> = c.read(|db| {
                objects::read_record(db, &ws, &i.id, c.bound(), |db| {
                    let mut links = objects::related(db, &ws, &i.id, i.rel.as_deref())?;
                    access::links(&c, db, &ws, &i.id, &mut links)?;
                    Ok(links)
                })
            })?;
            Ok(out)
        },
    );
    o.add(
        Op::write("objects.move", "Move a record to its next stage")
            .facts_in(crate::says::of("objects.move"))
            .ready(general_edit)
            .describe(
                "Take a lifecycle step, such as win on an opportunity. objects.type_get lists the steps. Agents use objects.customer_edit for customers and leads.",
            )
            .facts(|v| object_fact(&id_of(v, "id"), format!("Move a record: {}", id_of(v, "event")))),
        |c: Ctx, i: Move| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                crm_guard::edit(&c, tx, &ws, &i.id)?;
                objects::move_state(&c, tx, &ws, &i.id, &i.event, i.reason.as_deref(), i.version)
            })
        },
    );
    o.add(
        Op::read("objects.history", "Everything that changed on a record")
            .facts_in(crate::says::of("objects.history")),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            let out: Vec<Change> = c.read(|db| {
                objects::read_record(db, &ws, &i.id, c.bound(), |db| {
                    access::detail(&c, db, &ws, &i.id)?;
                    objects::history(db, &ws, &i.id)
                })
            })?;
            Ok(out)
        },
    );
    o.add(
        Op::write("objects.archive", "Archive a record")
            .facts_in(crate::says::of("objects.archive"))
            .ready(general_archive)
            .facts(|v| object_fact(&id_of(v, "id"), "Archive a record".into())),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                crm_guard::archive(&c, tx, &ws, &i.id)?;
                objects::archive(tx, &ws, &i.id, false, Managed::No)
            })
        },
    );
    o.add(
        Op::write("objects.restore", "Bring back an archived record")
            .facts_in(crate::says::of("objects.restore"))
            .ready(general_archive),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                crm_guard::archive(&c, tx, &ws, &i.id)?;
                objects::archive(tx, &ws, &i.id, true, Managed::No)
            })
        },
    );
    o.add(
        Op::write("objects.merge", "Merge duplicate records").facts_in(merge_facts)
            .shows_or(crate::yes::merge)
            .describe("Fold duplicates into one record. The kept record's values win, gaps are filled, links and the records that pointed at a duplicate move over, and the duplicates are archived. An agent or workflow prepares it and the owner says yes; it can be undone with objects.unmerge.")
            .owners_yes("A merge can move a client's records to another client.")
            .facts(|v| object_fact(&id_of(v, "into"), "Merge duplicate records".into())),
        |c: Ctx, i: Merge| async move {
            let ws = c.workspace()?.to_string();
            if i.from.is_empty() || i.from.len() > 50 {
                return Err(Error::invalid("Choose between 1 and 50 duplicates."));
            }
            let agreed = c.agreed()?;
            c.write(|tx| {
                // In the transaction that merges: exactly the records the owner's yes was tied to.
                let now = crate::yes::merged(tx, &ws, &i.into, &i.from)?;
                chausar_kernel::shown::hold_to_all(agreed.as_ref(), "Records in the merge", &now)?;
                objects::merge(tx, &ws, &i.into, &i.from)
            })
        },
    );
    o.add(
        Op::write("objects.unmerge", "Undo a merge")
            .describe("Bring back a record that was merged away, with its links, the records that pointed at it and the gaps it filled. A record changed since the merge is left as it is and named.")
            .owners_yes("Undoing a merge moves records back from one client to another.")
            .facts_in(unmerge_facts)
            .shows_or(crate::yes::work::unmerge)
            .facts(|v| object_fact(&id_of(v, "id"), "Undo a merge".into())),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| crate::merge::unmerge(tx, &ws, &i.id))
        },
    );
    o.add(
        Op::read("objects.whose", "Whose a record is")
            .describe("What the engine remembers a record pointed at through its relation fields, by type, from the first time, and what it points at now. Nobody writes this; it moves with a merge the owner agreed to."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                objects::read_record(db, &ws, &i.id, c.bound(), |db| {
                    access::detail(&c, db, &ws, &i.id)?;
                    crate::whose::of(db, &ws, &i.id)
                })
            })
        },
    );
    o.add(
        Op::read("objects.query", "Find, count and add up records").facts_in(crate::says::of("objects.query"))
            .describe("Filter (eq ne gt gte lt lte in contains empty not_empty within_days, and `link.field` through one relation), search words, sort, page, or group_by fields (dates by day, week, month, quarter or year in the workspace time zone) with measures count, sum, avg, min, max. Money is summed per currency. with_ids returns the records behind each figure. Find customers and leads by name or state. Built-in former customers have state churned. Use source with eq on leads, or tags with contains on customers to match a whole tag ignoring case. Query contract, recurring_plan or payment with a customer ID in the customer field."),
        |c: Ctx, i: Query| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            let r: QueryResult = c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let hidden = access::hidden(&c, &snapshot, &ws, &i.type_, &["objects.get", "objects.query"])?;
                query::run_visible(&snapshot, &ws, &i, now, &hidden)
            })?;
            Ok(r)
        },
    );
    o.add(
        Op::new(Effect::Write, "objects.act", "Run an action on a record").facts_in(crate::actions::act_facts).shows_or(crate::yes::work::press)
            .describe("Run one of the type's named actions. It calls the action's operation, with the same permissions as calling it directly. An action that does more than change this record first answers with what it will do and a `seen` mark; send the mark back to go ahead."),
        |c: Ctx, i: Act| async move {
            let p = crate::actions::press(&c, &i.id, &i.action, i.input)?;
            crate::actions::confirm(&c, &p, i.seen.as_deref()).await?;
            Box::pin(c.call(&p.action.op, p.input)).await
        },
    );
    o.add(
        Op::new(Effect::Delete, "objects.erase_fields", "Erase fields from records for good")
            .facts_in(crate::privacy::erase_facts)
            .shows_or(crate::yes::erase)
            .describe("Empties the named fields on the named records, all in this workspace, all or nothing: a field the type requires, or does not have, is refused by name before anything changes. The old values leave the records, their change history, search, and the receipts, approvals, suggestions and cached dashboards that quoted them; that each record changed, when and by whom stays. No other record is touched and no address is marked as forgotten. The answer says per record and field what was emptied, and what is kept, never the old values. It does not reach messages (emails and chats) or files, and backups made earlier still hold the values. It cannot be undone. The owner agrees to the exact records and fields; changing either, or a record in between, is a new request."),
        |c: Ctx, i: crate::privacy::Erase| async move {
            let ws = c.workspace()?.to_string();
            let agreed = c.agreed()?;
            let out = c.write(|tx| {
                if agreed.is_none() {
                    crm_guard::erase(&c, tx, &ws, &i)?;
                }
                // In the transaction that erases: exactly the records the owner's yes was tied to.
                let now = crate::yes::erased(tx, &ws, &i.ids)?;
                chausar_kernel::shown::hold_to_all(agreed.as_ref(), "Fields emptied for good on", &now)?;
                crate::privacy::erase_fields(tx, &ws, &i)
            })?;
            // Pages freed earlier still hold old rows: rebuild the file and empty the log.
            c.k.db().vacuum()?;
            c.k.db().checkpoint()?;
            Ok(out)
        },
    );
    o.add(
        Op::write("objects.project", "Publish a read-only copy of a module's record").facts_in(crate::says::of("objects.project"))
            .describe("For Chausar's own modules only. Upserts the read-only copy of a record whose truth lives in another module, by (type, key). An identical copy changes nothing.")
            .ui_only(),
        |c: Ctx, i: Project| async move {
            let module = projection::check_actor(&c.actor)?;
            let ws = c.workspace()?.to_string();
            let out: Projected = c.write(|tx| projection::project(tx, &ws, i, &module))?;
            Ok(out)
        },
    );
}

fn title_or(c: &chausar_kernel::rusqlite::Connection, ws: &str, id: &str) -> String {
    objects::load_visible(c, ws, id)
        .map(|o| o.title)
        .unwrap_or_else(|_| format!("a record that could not be found ({id})"))
}

fn names(l: &[String]) -> String {
    match l.len() {
        0 => "none".into(),
        n if n <= 10 => l.join(", "),
        n => format!("{} and {} more", l[..10].join(", "), n - 10),
    }
}

/// The yes to a merge reads both names, every record that moves from one to the other, and that
/// it can be undone.
fn merge_facts(c: Ctx, v: Value) -> futures::future::BoxFuture<'static, Facts> {
    Box::pin(async move {
        let into = id_of(&v, "into");
        let from: Vec<String> = v["from"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect();
        let Ok(ws) = c.workspace().map(str::to_string) else {
            return object_fact(&into, "Merge duplicate records".into());
        };
        let words = c
            .read(|db| {
                if c.bound() {
                    for id in std::iter::once(&into).chain(&from) {
                        objects::load_live(db, &ws, id)?;
                    }
                }
                let keep = title_or(db, &ws, &into);
                let mut parts = Vec::new();
                for f in from.iter().filter(|f| **f != into) {
                    let name = title_or(db, &ws, f);
                    let moving: Vec<String> = crate::merge::pointing(db, &ws, f)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|m| m.1)
                        .collect();
                    parts.push(format!(
                        "{name} into {keep}: {} record(s) move from {name} to {keep} ({})",
                        moving.len(),
                        names(&moving)
                    ));
                }
                Ok(format!("Merge {}. It can be undone with Undo merge.", parts.join("; ")))
            })
            .unwrap_or_else(|_| "Merge duplicate records".into());
        object_fact(&into, words)
    })
}

fn unmerge_facts(c: Ctx, v: Value) -> futures::future::BoxFuture<'static, Facts> {
    Box::pin(async move {
        let id = id_of(&v, "id");
        let Ok(ws) = c.workspace().map(str::to_string) else {
            return object_fact(&id, "Undo a merge".into());
        };
        let words = c
            .read(|db| {
                let name = title_or(db, &ws, &id);
                let j = crate::merge::journal(db, &ws, &id).ok().flatten().unwrap_or(Value::Null);
                let into = title_or(db, &ws, j["into"].as_str().unwrap_or_default());
                let moving: Vec<String> = j["moved"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| m["title"].as_str().map(str::to_string))
                    .collect();
                Ok(format!(
                    "Undo the merge of {name} into {into}: {} record(s) move from {into} back to {name} ({})",
                    moving.len(),
                    names(&moving)
                ))
            })
            .unwrap_or_else(|_| "Undo a merge".into());
        object_fact(&id, words)
    })
}
