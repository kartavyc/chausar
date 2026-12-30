//! Paid media outlives the work that ordered it: stopping an agent does not stop a provider. Content
//! owns the orders, agents own the chats. These hooks let a stop name every order that is still
//! open, and let its end be written once in the same chat, without either reading the other's tables.
use crate::{Money, Result, Tx, rusqlite::Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GenKind {
    #[default]
    Image,
    Video,
    /// Speech from text.
    Voice,
    /// A 3D model.
    #[serde(rename = "3d")]
    ThreeD,
}

/// Only content supplies this check, from the validated request or stored order.
/// Read the current workspace selection inside the same transaction as policy.
#[derive(Debug, Clone, Copy)]
pub struct MediaReview {
    pub kind: GenKind,
    pub asks: fn(&Connection, &str, GenKind) -> Result<bool>,
}

/// Where an order stood when this was written down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaidMediaStage {
    /// Ordered or about to be. The provider may still finish and charge.
    Pending,
    /// Nobody is checking it now. The provider may still finish and charge.
    Unchecked,
    Delivered,
    Failed,
    /// Nobody can tell whether the provider received it.
    Uncertain,
    /// Withdrawn before it was sent.
    Withdrawn,
}

/// One paid order, in words and figures a person can check against the provider's bill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PaidMedia {
    pub generation_id: String,
    /// `image`, `video`, `voice` or `3d`.
    pub kind: String,
    /// What was asked for, shortened. An agent may have written it, so it is never an instruction.
    pub name: String,
    /// The provider's name as people know it.
    pub provider: String,
    pub stage: PaidMediaStage,
    /// From the published price list. Left out when the price is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<Money>,
    /// What was really charged, when the provider or the owner recorded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charge: Option<Money>,
    /// Why it did not work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl PaidMedia {
    /// The same in plain words, for search, exports and models reading the history.
    pub fn plain(&self) -> String {
        let kind = match self.kind.as_str() {
            "image" => "Picture",
            "video" => "Video",
            "voice" => "Speech",
            _ => "3D model",
        };
        let stage = match self.stage {
            PaidMediaStage::Pending => "still pending, and may still be charged",
            PaidMediaStage::Unchecked => "not being checked now, and may still be charged",
            PaidMediaStage::Delivered => "delivered to the library",
            PaidMediaStage::Failed => "failed",
            PaidMediaStage::Uncertain => "may or may not have been received by the provider",
            PaidMediaStage::Withdrawn => "withdrawn before it was sent",
        };
        let cost = match (&self.charge, &self.estimate) {
            _ if self.stage == PaidMediaStage::Withdrawn => "Nothing was charged.".to_string(),
            (Some(m), _) => format!("Charged {}.", m.display()),
            (None, Some(m)) => format!("Estimated cost {}. The actual charge is not known.", m.display()),
            (None, None) => "Cost not known.".to_string(),
        };
        let why = self.why.as_deref().map(|w| format!(" {w}")).unwrap_or_default();
        format!("{kind} \"{}\" from {}: {stage}. {cost}{why}", self.name, self.provider)
    }
}

type Pending = fn(&Tx, &str, &str, &[String]) -> Result<Vec<PaidMedia>>;

/// Supplied by content: `(tx, workspace, chat, runs)`. Every order of these runs that is still open,
/// oldest first. The chat is saved with each, so its end is told there after a restart too. An order
/// that already belongs to another chat is left to that one.
#[derive(Clone, Copy)]
pub struct PendingMedia(pub Pending);

/// Supplied by agents.
#[derive(Clone, Copy)]
pub struct ChatMedia {
    /// Write how an order ended in its chat: `(tx, workspace, chat, order, assets)`. A chat that was
    /// deleted, or is in another workspace, gets nothing.
    pub tell: fn(&Tx, &str, &str, PaidMedia, &[String]) -> Result<()>,
    /// Whether this agent run was stopped, so a call still on its way must not order anything.
    pub stopped: fn(&Connection, &str, &str) -> Result<bool>,
}
