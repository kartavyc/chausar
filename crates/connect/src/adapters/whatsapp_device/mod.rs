//! A personal linked device, separate from the Meta Business connector.
//! WAHA owns the device credentials. The owner selects what enters this workspace.
mod bridge;
pub(crate) mod dispatch;
mod inbox;
mod pair;
pub(crate) mod replies;

use super::*;
use crate::connection::{self, Connection, ConnectionState};
pub(crate) use bridge::Bridge;
use chausar_kernel::{Actor, Ctx, Setup};

pub(crate) use inbox::still_linked;
pub(crate) use pair::{begin, unlink};

pub(crate) const ID: &str = "whatsapp_device";

pub struct WhatsAppDevice(Manifest);

impl WhatsAppDevice {
    pub fn new() -> Self {
        Self(Manifest {
            id: ID.into(),
            name: "WhatsApp linked device".into(),
            category: "messaging".into(),
            enables:
                "Import selected direct chats and review each reply and attachment before sending from your linked phone."
                    .into(),
            sign_in: vec![key_sign_in(
                SignInKind::ApiKey,
                "Link with a QR code",
                vec![
                    Field::text("port", "Local WAHA port", "Use WAHA on the computer running Chausar.")
                        .default("3000"),
                    Field::secret("api_key", "WAHA API key", "Use the key from your own WAHA installation."),
                ],
            )],
            cost: "Requires your own WAHA installation with the GOWS engine.".into(),
            setup: strings(&[
                "Run WAHA with GOWS, an API key and local access only. WAHA can read and store chats you don’t import.",
                "Only link your own number. WAHA is unofficial and WhatsApp may restrict your account.",
                "In WhatsApp on your phone, open Linked devices, choose Link a device and scan the code.",
            ]),
            scopes: vec![],
            capabilities: strings(&["link a phone", "import WhatsApp chats"]),
            triggers: strings(&["message received"]),
            alternatives: strings(&["whatsapp"]),
            keywords: strings(&["WhatsApp", "linked device", "pair phone", "QR code"]),
            verification: Verification::Documented,
            verification_note: Some("Checked with a local test bridge only.".into()),
            docs_url: "https://waha.devlike.pro/docs/how-to/sessions/".into(),
            base_url: "http://127.0.0.1:3000".into(),
            // Only the dedicated owner review in Inbox can send. No generic bridge verb.
            verbs: vec![],
        })
    }
}

pub(crate) fn register(s: &mut Setup) {
    pair::register(s);
    inbox::register(s);
}

pub(crate) fn owner(ctx: &Ctx) -> Result<()> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can manage a linked WhatsApp device."));
    }
    Ok(())
}

fn lookup(ctx: &Ctx, id: &str) -> Result<Connection> {
    let ws = ctx.workspace()?;
    let row = ctx.read(|db| connection::get(db, ws, id))?;
    if row.connector != ID || row.state == ConnectionState::Removed {
        return Err(Error::not_found("connection", id));
    }
    Ok(row)
}

pub(crate) fn read_only() -> Error {
    Error::invalid("Only the owner can review and send a direct WhatsApp reply from Inbox.")
}

fn changed() -> Error {
    Error::conflict("This connection changed during the check. Review it again.")
}

pub(crate) fn expired() -> Error {
    Error::new(Code::AuthRequired, "The WhatsApp link expired. Unlink the device and start again.")
}

#[async_trait::async_trait]
impl Connector for WhatsAppDevice {
    fn manifest(&self) -> &Manifest {
        &self.0
    }

    async fn identify(&self, c: &Conn) -> Result<Identity> {
        owner(&c.ctx)?;
        let bridge = Bridge::load(&c.ctx, &c.row)?.ok_or_else(expired)?;
        bridge.verify(&c.row).await
    }

    // A phone can revoke the link at any time. The ordinary connection job
    // checks identity only. Reading chats always requires an owner action.
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        if c.row.orphaned {
            return Ok(None);
        }
        // The first job is enqueued immediately by ready(), which just checked this identity.
        let linked = cursor.and_then(|v| v["linked_at"].as_i64()).ok_or_else(expired)?;
        if c.ctx.k.now() - linked >= chausar_kernel::MINUTE {
            let bridge = Bridge::load(&c.ctx, &c.row)?.ok_or_else(expired)?;
            bridge.verify(&c.row).await?;
        }
        Ok(Some(Batch::default()))
    }

    async fn call(&self, _: &Conn, verb: &str, _: Value) -> Result<Value> {
        Err(unknown_verb(ID, verb))
    }
}
