//! A failed installation keeps the same outage until discovery commits a new catalogue.
//! Store its opaque ID with the existing diagnostic, which discovery clears atomically.
use super::*;
use reqwest::StatusCode;
use rmcp::service::ClientInitializeError;
use rmcp::transport::{DynamicTransportError, streamable_http_client::StreamableHttpError};

#[derive(Deserialize, Serialize)]
struct Outage {
    mcp_reconnect_epoch: String,
    message: String,
}

pub(crate) fn diagnostic(message: &str, epoch: Option<&str>) -> Result<String> {
    match epoch {
        None => Ok(message.to_owned()),
        Some(epoch) => Ok(serde_json::to_string(&Outage {
            mcp_reconnect_epoch: epoch.to_owned(),
            message: message.to_owned(),
        })?),
    }
}

pub(super) fn unpack(message: &mut Option<String>) -> Option<String> {
    let outage: Outage = serde_json::from_str(message.as_deref()?).ok()?;
    *message = Some(outage.message);
    Some(outage.mcp_reconnect_epoch)
}

// Only transport evidence counts. JSON-RPC errors, tool content and diagnostic bodies
// can say anything. rmcp 3.15 represents a challenge-less 401 with this fixed prefix.
fn status(error: &DynamicTransportError) -> Option<StatusCode> {
    use legacy_sse::WireError;
    if let Some(WireError::Http(status)) = error.error.downcast_ref::<WireError>() {
        return Some(*status);
    }
    match error.error.downcast_ref::<StreamableHttpError<reqwest::Error>>()? {
        StreamableHttpError::AuthRequired(_) => Some(StatusCode::UNAUTHORIZED),
        StreamableHttpError::InsufficientScope(_) => Some(StatusCode::FORBIDDEN),
        StreamableHttpError::UnexpectedServerResponse(text)
            if text.starts_with("HTTP 401 Unauthorized: ") =>
        {
            Some(StatusCode::UNAUTHORIZED)
        }
        StreamableHttpError::UnexpectedServerResponse(text) if text.starts_with("HTTP 403 Forbidden: ") => {
            Some(StatusCode::FORBIDDEN)
        }
        StreamableHttpError::HttpStatus(e) => StatusCode::from_u16(e.status).ok(),
        _ => None,
    }
}

fn startup(e: &ClientInitializeError) -> Option<StatusCode> {
    match e {
        ClientInitializeError::TransportError { error, .. } => status(error),
        ClientInitializeError::LegacyFallbackFailed { fallback, .. } => startup(fallback),
        _ => None,
    }
}

pub(super) fn initialize_error(ctx: &Ctx, s: &McpServer, e: &ClientInitializeError) -> Error {
    match startup(e) {
        Some(StatusCode::UNAUTHORIZED) => required(ctx, s),
        Some(StatusCode::FORBIDDEN) => diagnostics::forbidden(),
        _ => Error::unavailable(format!("Could not reach {}.", s.title)),
    }
}

pub(super) fn response(e: &rmcp::ServiceError) -> bool {
    matches!(e, rmcp::ServiceError::TransportSend(error) if status(error) == Some(StatusCode::UNAUTHORIZED))
}

pub(super) fn forbidden(e: &rmcp::ServiceError) -> bool {
    matches!(e, rmcp::ServiceError::TransportSend(error) if status(error) == Some(StatusCode::FORBIDDEN))
}

// A delayed response must not fail a replacement session or a later discovery.
pub(super) async fn on_client(
    ctx: &Ctx,
    hub: &Hub,
    s: &McpServer,
    client: &Arc<Client>,
    version: u64,
) -> Error {
    let running = hub.mcp.running.lock().await;
    if !running
        .get(&Key::new(&ctx.actor, s))
        .is_some_and(|r| Arc::ptr_eq(&r.client, client) && client.service().watch.version() == version)
    {
        return Error::not_found("MCP server", &s.id);
    }
    required(ctx, s)
}

pub(super) fn required(ctx: &Ctx, s: &McpServer) -> Error {
    let error = s.require_sign_in().recovery("Use sign in on this server in Connections.");
    record(ctx, s, error, false).unwrap_or_else(|e| e)
}

pub(crate) fn record(ctx: &Ctx, s: &McpServer, error: Error, expired: bool) -> Result<Error> {
    ctx.write(|tx| {
        let current = get(tx, ctx.workspace()?, &s.id)?;
        current.ensure_enabled()?;
        if current.event_epoch != s.event_epoch
            || current.reconnect_epoch != s.reconnect_epoch
            || current.asking.is_some()
            || !matches!(current.transport, Transport::Http { .. })
        {
            return Err(current.require_sign_in());
        }
        let epoch = current.reconnect_epoch.clone().unwrap_or_else(|| new_id("outage"));
        let saved = diagnostic(&error.message, Some(&epoch))?;
        if expired {
            crate::mcp_oauth::forget_tokens(ctx, tx, current)?;
        } else if current.reconnect_epoch.is_none() {
            // Fence other in-flight sessions, including servers using a static header.
            tx.execute("UPDATE mcp_servers SET event_epoch=event_epoch+1 WHERE id=?", [&s.id])?;
        }
        tx.execute("UPDATE mcp_servers SET last_error=? WHERE id=?", params![saved, s.id])?;
        tx.advance::<McpServerMachine>(&s.id, McpServerEvent::Fail, Some(&error.message))?;
        Ok(error.data(json!({"mcp_server":s.id,"mcp_reconnect_epoch":epoch})))
    })
}

// A remote challenge came back from the POST itself. Never treat that as
// proof that a tool with an external effect did nothing.
pub(super) fn after_dispatch(mut error: Error, effect: Effect) -> Error {
    if effect.leaves_chausar() {
        error.code = Code::Uncertain;
    }
    error
}

/// Only metadata from this attempt may accompany an uncertain receipt. A replay
/// refused by the kernel never runs dispatch and cannot create a fresh outage.
#[derive(Default)]
pub(super) struct Receipt(Option<Value>);

impl Receipt {
    pub(super) fn dispatch(&mut self, result: Result<Value>) -> Dispatch {
        match result {
            Ok(v) => Dispatch::Confirmed(v),
            Err(e) if crate::http::maybe_happened(&e) => {
                self.0 = e.data.filter(|d| d["mcp_reconnect_epoch"].is_string());
                Dispatch::Unknown(e.message)
            }
            Err(e) => Dispatch::Rejected(e),
        }
    }

    pub(super) fn report(self, mut e: Error) -> Error {
        if e.code == Code::Uncertain
            && let (Some(data), Some(auth)) = (&mut e.data, self.0)
        {
            data["mcp_reconnect"] = auth;
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::{Clock, testkit};
    use rmcp::transport::streamable_http_client::AuthRequiredError;

    fn wire(e: impl std::error::Error + Send + Sync + 'static) -> DynamicTransportError {
        DynamicTransportError::from_parts("synthetic", std::any::TypeId::of::<()>(), Box::new(e))
    }

    #[test]
    fn only_a_transport_challenge_can_report_a_lost_login() {
        type Http = StreamableHttpError<reqwest::Error>;
        let challenge = Http::AuthRequired(AuthRequiredError::new("Bearer".into()));
        assert_eq!(
            startup(&ClientInitializeError::TransportError {
                error: wire(challenge),
                context: "init".into()
            }),
            Some(StatusCode::UNAUTHORIZED)
        );
        for (status, expected) in [
            ("HTTP 401 Unauthorized: login needed", true),
            ("HTTP 400 Bad Request: HTTP 401 Unauthorized: login needed", false),
            ("HTTP 403 Forbidden: auth", false),
        ] {
            let e = Http::UnexpectedServerResponse(status.into());
            assert_eq!(response(&rmcp::ServiceError::TransportSend(wire(e))), expected);
        }
        let denied = legacy_sse::WireError::Http(reqwest::StatusCode::UNAUTHORIZED);
        assert!(response(&rmcp::ServiceError::TransportSend(wire(denied))));
        assert_eq!(startup(&ClientInitializeError::ConnectionClosed("401 unauthorized".into())), None);
        assert!(!response(&rmcp::ServiceError::McpError(rmcp::ErrorData::internal_error(
            "401 unauthorized",
            None
        ))));
    }

    #[tokio::test]
    async fn named_account_expiry_survives_restart_until_verified_discovery() {
        let home = testkit::temp_home();
        let open = || {
            testkit::open(
                home.clone(),
                Clock::manual(testkit::START),
                vec![Box::new(crate::Connect::with(vec![]))],
            )
        };
        let k = open();
        let ctx = testkit::owner(&k);
        let url = "https://tools.example.invalid/mcp";
        let base = add(
            &ctx,
            McpAdd {
                name: "Notes".into(),
                origin: None,
                transport: Transport::Http { url: url.into(), headers: BTreeMap::new(), legacy_sse: false },
            },
        )
        .unwrap();
        let other = ctx.call("mcp.add_account", json!({"id":base.id,"label":"Studio"})).await.unwrap();
        let id = other["id"].as_str().unwrap();
        let grant = json!({"client_id":"test","token_endpoint":url,"resource":url,"expires_at":0});
        let stale = ctx
            .write(|tx| {
                tx.execute("UPDATE mcp_servers SET oauth=? WHERE id=?", params![grant.to_string(), id])?;
                tx.advance::<McpServerMachine>(id, McpServerEvent::Connect, None)?;
                get(tx, &base.workspace_id, id)
            })
            .unwrap();
        // No token or refresh credential is installed, so no request can leave.
        let error = crate::mcp_oauth::token(&ctx, &stale).await.unwrap_err();
        assert_eq!(error.code, Code::AuthRequired);
        let data = error.data.unwrap();
        assert_eq!(data["mcp_server"], id);
        let epoch = data["mcp_reconnect_epoch"].as_str().unwrap();
        drop(ctx);
        drop(k);
        let k = open();
        let ctx = testkit::owner(&k);
        let read = || ctx.read(|db| get(db, &base.workspace_id, id)).unwrap();
        let failed = read();
        assert!(!failed.signed_in);
        assert_eq!(failed.reconnect_epoch.as_deref(), Some(epoch));
        assert_eq!(required(&ctx, &failed).data.unwrap(), data);
        record_failure(&ctx, &failed, "Offline", false).unwrap();
        let rows = ctx.call("mcp.list", json!({})).await.unwrap();
        let row = |id: &str| rows.as_array().unwrap().iter().find(|s| s["id"] == id).unwrap();
        assert!(row(&base.id).get("reconnect_epoch").is_none());
        assert_eq!(row(id)["last_error"], "The tool server failed its last check.");
        assert_eq!(row(id)["reconnect_epoch"], epoch);
        ctx.write(|tx| {
            tx.execute(
                "UPDATE mcp_servers SET oauth=?,name=? WHERE id=?",
                params![grant.to_string(), accounts::namespace(), id],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(read().reconnect_epoch.as_deref(), Some(epoch));
        assert!(record(&ctx, &stale, stale.require_sign_in(), true).is_err());
        assert!(read().signed_in);
        ctx.write(|tx| {
            tx.execute("UPDATE mcp_servers SET tools='[]', last_error=NULL WHERE id=?", [id])?;
            tx.advance::<McpServerMachine>(id, McpServerEvent::Connect, None)
        })
        .unwrap();
        let ready = read();
        assert_eq!(ready.reconnect_epoch, None);
        let second = required(&ctx, &ready).data.unwrap();
        assert_eq!(second["mcp_server"], id);
        assert_ne!(second["mcp_reconnect_epoch"], epoch);
        assert_eq!(read().reconnect_epoch.as_deref(), second["mcp_reconnect_epoch"].as_str());
    }

    #[tokio::test]
    async fn a_dispatched_effect_keeps_its_uncertain_receipt_and_cannot_replay() {
        let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), vec![]);
        let ctx = testkit::owner(&k);
        let mut sent = 0;
        let data = json!({"mcp_server":"mcp_test","mcp_reconnect_epoch":"outage_test"});
        let mut receipt = Value::Null;
        for first in [true, false] {
            let mut outage = Receipt::default();
            let result = ctx
                .external("mcp.notes.send", "synthetic", "Fixture", json!({}), || async {
                    sent += 1;
                    let denied = Error::new(Code::AuthRequired, "Fixture").data(data.clone());
                    outage.dispatch(Err(after_dispatch(denied, Effect::Send)))
                })
                .await;
            let error = outage.report(result.unwrap_err());
            assert_eq!(error.code, Code::Uncertain);
            let info = error.data.unwrap();
            if first {
                assert_eq!(info["mcp_reconnect"], data);
                receipt = info["receipt_id"].clone();
                assert!(receipt.is_string());
            } else {
                assert_eq!(info["receipt_id"], receipt);
                assert!(info.get("mcp_reconnect").is_none());
            }
        }
        assert_eq!(sent, 1);
    }
}
