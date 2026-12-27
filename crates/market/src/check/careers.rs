//! The job search in a check: everything it keeps and decides, and nothing that reaches outside.

use chausar_kernel::{Kernel, Module, Setup};

/// What the job-search module cannot do in a check: read an employer's site or a job board, bring in
/// another service's records, or run beside one. Without a source nothing is ever due to be read, so
/// its own clock reaches nothing either. Jobs in a scenario are added by hand (`careers.role_add`).
pub const CAREERS_OUT: &[&str] = &[
    "careers.sources_add",
    "careers.sources_sweep",
    "careers.roles_recheck",
    "careers.import",
    "careers.cutover",
    "careers.shadow",
    "careers.service_at_work",
];

/// The assembly's job-search module without [`CAREERS_OUT`]. It sends only through `inbox.send` and
/// `outreach.start`, which are the stand-in mailboxes here, and no way to submit an application
/// ships with it, so every application goes to the candidate. The second part is the table of web
/// addresses Chausar has seen, which the assembly's connect module brings and a check leaves out.
pub struct Careers(pub Box<dyn Module>, pub Vec<chausar_kernel::Migration>);

#[async_trait::async_trait]
impl Module for Careers {
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        self.0.migrations().into_iter().chain(self.1.iter().copied()).collect()
    }
    fn register(&self, s: &mut Setup) {
        self.0.register(s);
        s.ops.retain(|n| !CAREERS_OUT.iter().any(|out| n.starts_with(out)));
    }
    fn also_known(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<chausar_kernel::forget::Known> {
        self.0.also_known(c, f)
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::Kept>>> {
        self.0.forget(tx, f)
    }
    fn held(
        &self,
        c: &chausar_kernel::forget::ReadOnly<'_>,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<Option<chausar_kernel::forget::Held>> {
        self.0.held(c, f)
    }
    fn stamp(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        id: &str,
    ) -> chausar_kernel::Result<Option<chausar_kernel::shown::Stamp>> {
        self.0.stamp(c, ws, id)
    }
    fn leave_alone(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        m: &chausar_kernel::Writing,
    ) -> chausar_kernel::Result<Option<String>> {
        self.0.leave_alone(c, ws, m)
    }
    fn withheld(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        m: &chausar_kernel::Releasing,
    ) -> chausar_kernel::Result<Option<chausar_kernel::Withheld>> {
        self.0.withheld(c, ws, m)
    }
    fn waking(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        self.0.waking(c, ws)
    }
    fn wake(
        &self,
        tx: &chausar_kernel::Tx,
        ws: &str,
        keep: &chausar_kernel::hold::Keep,
    ) -> chausar_kernel::Result<()> {
        self.0.wake(tx, ws, keep)
    }
    async fn start(&self, k: &Kernel) -> chausar_kernel::Result<()> {
        self.0.start(k).await
    }
}

/// What the owner of a job-search service does on its own screens: choose somebody from the waiting
/// list by name, decide a term, or decide the newest thing of one kind that waits for them.
pub(super) async fn as_owner(
    c: &chausar_kernel::Ctx,
    op: &str,
    input: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let failed = |e: chausar_kernel::Error| format!("{op}: {}", e.message);
    let (list, by, open): (_, _, &[&str]) = match op {
        "careers.lead_pick" => ("careers.leads", "name", &["new", "scored"]),
        "careers.flag_decide" => ("careers.flags", "kind", &["open"]),
        // The screen shows a form and nothing to choose from: what is typed is what is decided.
        _ => return Ok(input.clone()),
    };
    let wanted = input[by].as_str().ok_or_else(|| format!("{op} as the owner needs a {by}."))?;
    let shown = c.call(list, json!({})).await.map_err(failed)?;
    let one = shown
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x[by] == wanted && x["state"].as_str().is_some_and(|s| open.contains(&s)))
        .max_by_key(|x| x["created_at"].as_i64())
        .ok_or_else(|| format!("Nothing with the {by} {wanted} waits for the owner in {list}."))?;
    Ok(match op {
        "careers.lead_pick" => json!({ "id": one["id"] }),
        _ => json!({ "id": one["id"], "decision": input["decision"] }),
    })
}
