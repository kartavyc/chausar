//! A grant outlives its rotating tokens. Keep its identity and the revisions
//! it covers together in the vault, under the existing token cleanup prefix.

use super::vault_key;
use chausar_kernel::{Ctx, Result, Secret, Tx};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize, Deserialize)]
struct Grant {
    id: String,
    credentials: String,
}

fn credentials(ctx: &Ctx, tx: &Tx, id: &str, access: &str) -> Result<String> {
    let refresh = ctx.k.vault().revision_in(tx, &vault_key(id, "refresh"))?;
    Ok(crate::content_hash(&json!([access, refresh])))
}

pub(crate) fn source(ctx: &Ctx, tx: &Tx, id: &str) -> Result<Option<String>> {
    let vault = ctx.k.vault();
    let Some(access) = vault.revision_in(tx, &vault_key(id, "token"))? else {
        return Ok(None);
    };
    let Some(saved) = vault.get_in(tx, &vault_key(id, "token:events"))? else {
        // Preserve checkpoints written before grant tracking on the first refresh.
        return Ok(Some(access));
    };
    let grant: Grant = serde_json::from_str(saved.expose())?;
    let current = credentials(ctx, tx, id, &access)?;
    // Replacing a credential outside the refresh transaction breaks continuity.
    Ok(Some(if grant.credentials == current { grant.id } else { current }))
}

pub(super) fn bind(ctx: &Ctx, tx: &Tx, id: &str, previous: Option<String>) -> Result<()> {
    let vault = ctx.k.vault();
    let access = vault
        .revision_in(tx, &vault_key(id, "token"))?
        .ok_or_else(|| chausar_kernel::Error::internal("missing MCP access token after sign-in"))?;
    let grant = Grant {
        id: previous.unwrap_or_else(|| chausar_kernel::new_id("grant")),
        credentials: credentials(ctx, tx, id, &access)?,
    };
    vault.put(tx, &vault_key(id, "token:events"), &Secret::new(serde_json::to_string(&grant)?))
}

#[cfg(test)]
mod tests {
    use super::super::{SignIn, Stored, keep, sign_out};
    use super::*;
    use chausar_kernel::{Clock, Code, testkit};
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn fresh_login_replaces_the_grant_even_if_the_provider_reuses_token_values() {
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(testkit::START),
            vec![Box::new(crate::Connect::with(vec![]))],
        );
        let ctx = testkit::owner(&k);
        let url = "https://parcels.example.invalid/mcp";
        let server = ctx
            .call("mcp.add", json!({"name":"Parcels","transport":{"kind":"http","url":url}}))
            .await
            .unwrap();
        let id = server["id"].as_str().unwrap();
        let row = Stored {
            client_id: "fixture".into(),
            token_endpoint: "https://parcels.example.invalid/token".into(),
            resource: url.into(),
            expires_at: None,
        };
        let answer = json!({"access_token":"fixture-a","refresh_token":"fixture-b"});
        let login =
            || keep(&ctx, id, row.clone(), SignIn::Browser(&CancellationToken::new()), 200, &answer).unwrap();
        let grant = || ctx.write(|tx| source(&ctx, tx, id)).unwrap().unwrap();
        login();
        let first = grant();
        let epoch = ctx.read(|db| Ok(crate::mcp::get(db, ctx.workspace()?, id)?.event_epoch)).unwrap();
        login();
        let second = grant();
        assert_ne!(first, second);
        let late =
            keep(&ctx, id, row.clone(), SignIn::Refresh(epoch), 200, &json!({"access_token":"fixture-late"}));
        assert_eq!(late.unwrap_err().code, Code::AuthRequired);
        assert_eq!(grant(), second);
        for key in ["token", "refresh"] {
            let before = grant();
            ctx.write(|tx| k.vault().put(tx, &vault_key(id, key), &Secret::new("fixture-replaced"))).unwrap();
            assert_ne!(grant(), before);
        }
        sign_out(&ctx, id).unwrap();
        assert!(k.vault().get(&vault_key(id, "token:events")).unwrap().is_none());
        k.shutdown().await;
    }
}
