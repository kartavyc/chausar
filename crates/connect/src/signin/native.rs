//! A key entered in the Mac secure field. Only the owner's local app can
//! finish an unchanged, new sign-in for an allowlisted research or studio service.
use super::*;
use crate::connector::Identity;
use chausar_kernel::{Code, rusqlite};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeKey {
    connection_id: String,
    connector: String,
    origin: String,
    workspace_name: String,
    revision: Ms,
    key: String,
}

fn changed() -> Error {
    Error::conflict("This sign-in changed. Open the connection again before entering a key.")
}

impl NativeKey {
    fn studio(&self) -> bool {
        crate::adapters::studio::settings_provider(&self.connector).is_some()
    }

    fn check(&self, db: &rusqlite::Connection, ws: &str) -> Result<Connection> {
        let active: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND name=? AND state='active')",
            params![ws, self.workspace_name],
            |r| r.get(0),
        )?;
        crate::mcp::restrictions::require_personal(db, ws)?;
        let c = connection::get(db, ws, &self.connection_id)?;
        if !active
            || (self.studio() && !settings_key::fixed_destination(db, &self.connector, &self.origin)?)
            || c.connector != self.connector
            || c.method != SignInKind::ApiKey
            || c.state != ConnectionState::SigningIn
            || c.updated_at != self.revision
            || c.account.is_some()
            || !connection::free(&c)
            || c.config != json!({})
        {
            return Err(changed());
        }
        Ok(c)
    }
}

pub(super) async fn finish(ctx: Ctx, input: NativeKey) -> Result<Done> {
    if !settings_key::local_owner(&ctx) {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can use the Mac key field."));
    }
    let ws = ctx.workspace()?;
    let hub = hub(&ctx)?;
    let (_, manifest) = hub.connector(&input.connector)?;
    if !(input.studio() || matches!(input.connector.as_str(), "exa" | "firecrawl" | "monid"))
        || manifest.base_url != input.origin
        || !input.origin.starts_with("https://")
        || input.key.is_empty()
        || input.key.len() > 4096
        || !input.key.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(changed());
    }
    let lock = hub.sign_in_lock(&input.connection_id);
    let _attempt = lock.lock().await;
    if ctx.cancel.is_cancelled() || hub.base_override(&input.connector).is_some() {
        return Err(changed());
    }
    ctx.read(|db| input.check(db, ws))?;
    let who = if input.studio() {
        settings_key::check_studio_key(&hub, &input.connector, &Secret::new(&input.key)).await?
    } else {
        crate::adapters::search::check_key(&input.connector, &manifest.base_url, &input.key).await?
    };
    store(&ctx, &input, &who)
}

fn store(ctx: &Ctx, input: &NativeKey, who: &Identity) -> Result<Done> {
    let ws = ctx.workspace()?;
    ctx.write(|tx| {
        let row = input.check(tx, ws)?;
        if ctx.cancel.is_cancelled() || hub(ctx)?.base_override(&row.connector).is_some() {
            return Err(changed());
        }
        let field = if input.studio() { "token" } else { "key" };
        ctx.k.vault().put(tx, &secret_name(&row.id, field), &Secret::new(&input.key))?;
        connection::ready(tx, &row, who, None)?;
        Ok(DONE)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::testkit;

    #[tokio::test]
    async fn only_an_unchanged_local_new_account_can_save_the_checked_key() {
        let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
        let ctx = testkit::owner(&k);
        let row = ctx.call("connections.start", json!({"connector":"exa"})).await.unwrap();
        let id = &row["connection_id"];
        let item = ctx.call("connections.get", json!({"id":id})).await.unwrap();
        let ws = ctx.workspace().unwrap();
        let name: String = ctx
            .read(|db| Ok(db.query_row("SELECT name FROM workspaces WHERE id=?", [ws], |r| r.get(0))?))
            .unwrap();
        let key = "invented-test";
        let input = json!({"connection_id":id, "workspace_name":name, "origin":"https://api.exa.ai","connector":"exa","revision":item["updated_at"],"key":key});
        let target: NativeKey = serde_json::from_value(input.clone()).unwrap();
        ctx.read(|db| target.check(db, ws)).unwrap();
        // Reject before any provider call, including an owner using a paired device.
        let agent = testkit::agent(&k, "test");
        let paired = ctx.clone().with_paired(true);
        let remote = ctx.clone().with_remote_origin(true);
        let script = ctx.clone().with_local_script();
        for actor in [&agent, &paired, &remote, &script] {
            assert!(actor.call("connections.native_key", input.clone()).await.is_err());
        }
        for (field, change) in [
            ("origin", json!("https://example.invalid")),
            ("connector", json!("firecrawl")),
            ("revision", json!(-1)),
            ("workspace_name", json!("Elsewhere")),
            ("key", json!("one\ntwo")),
        ] {
            let mut bad = input.clone();
            bad[field] = change;
            assert!(ctx.call("connections.native_key", bad).await.is_err(), "{field}");
        }
        let who = Identity { id: "exa".into(), name: "Exa account".into(), ..Default::default() };
        let id = id.as_str().unwrap();
        let secret = secret_name(id, "key");
        assert!(k.vault().get(&secret).unwrap().is_none());
        store(&ctx, &target, &who).unwrap();
        assert_eq!(k.vault().get(&secret).unwrap().unwrap().expose(), key);
        assert!(store(&ctx, &target, &who).is_err());
        let saved = ctx.call("connections.get", json!({"id":id})).await.unwrap();
        assert_eq!(saved["state"], "ready");
        assert!(!saved.to_string().contains(key));
        ctx.call("connections.remove", json!({"id":id})).await.unwrap();
        assert!(k.vault().get(&secret).unwrap().is_none());
        assert!(store(&ctx, &target, &who).is_err());
        k.shutdown().await;
    }
}
