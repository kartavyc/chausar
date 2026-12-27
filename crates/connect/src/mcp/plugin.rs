//! File review uses the regular server operation. Recheck the destination inside
//! the write transaction in case a second window added it during review.
use super::{Code, Ctx, Error, Result, Transport, params};
use chausar_kernel::{Actor, db::Tx};

pub const ORIGIN: &str = "import:plugin";

pub fn check(ctx: &Ctx, tx: &Tx, ws: &str, transport: &Transport) -> Result<()> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can add a tool account."));
    }
    let invalid = || Error::invalid("That server address is not a web address.");
    let Transport::Http { url, .. } = transport else { return Err(invalid()) };
    let address = url::Url::parse(url).map_err(|_| invalid())?;
    if address.scheme() != "https"
        || address.domain().is_none()
        || address.port().is_some()
        || address.query().is_some()
        || address.fragment().is_some()
    {
        return Err(invalid());
    }
    // Compare the URL rather than the title. The same service may expose two
    // endpoints at one host. Extra accounts go through the named account flow.
    let mut existing = tx.prepare(
        "SELECT json_extract(transport,'$.url') FROM mcp_servers
         WHERE workspace_id=? AND state<>'removed' AND json_extract(transport,'$.kind')='http'",
    )?;
    for other in existing.query_map(params![ws], |row| row.get::<_, String>(0))? {
        if url::Url::parse(&other?)
            .is_ok_and(|other| other.as_str().trim_end_matches('/') == address.as_str().trim_end_matches('/'))
        {
            return Err(Error::conflict("The tool server changed. Open it again."));
        }
    }
    Ok(())
}
