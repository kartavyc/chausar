//! One file per service. Each describes itself in a `Manifest` and implements `Connector` against
//! the service's official API.
#![allow(clippy::new_without_default)]

pub mod chat;
pub mod dev;
pub mod email;
mod email_reply;
pub mod feeds;
pub mod google;
pub mod graph;
pub mod jobboards;
pub(crate) mod lark;
pub(crate) mod linq;
pub mod mail;
pub mod payments;
pub mod search;
pub(crate) mod sendblue;
pub mod social;
pub mod studio;
pub mod teams;
pub mod telegram;
pub mod web;
pub mod whatsapp;
pub(crate) mod whatsapp_device;

pub(crate) use crate::connector::{Batch, Conn, Connector, Identity, Inbound, parse, unknown_verb};
pub(crate) use crate::manifest::*;
pub(crate) use chausar_kernel::{Code, Effect, Error, Result};
pub(crate) use schemars::JsonSchema;
pub(crate) use serde::Deserialize;
pub(crate) use serde_json::{Value, json};
use std::sync::Arc;

pub fn all() -> Vec<Arc<dyn Connector>> {
    let mut v: Vec<Arc<dyn Connector>> = vec![
        Arc::new(web::Web::new()),
        Arc::new(jobboards::JobBoards::new()),
        Arc::new(google::Gmail::new()),
        Arc::new(google::GoogleCalendar::new()),
        Arc::new(google::Sheets::new()),
        Arc::new(mail::Mail::new()),
        Arc::new(graph::Outlook::new()),
        Arc::new(graph::OutlookCalendar::new()),
        Arc::new(teams::Teams::new()),
        Arc::new(crate::meetings::connector()),
        Arc::new(chat::Slack::new()),
        Arc::new(chat::Discord::new()),
        Arc::new(dev::GitHub::new()),
        Arc::new(dev::Notion::new()),
        Arc::new(search::Exa::new()),
        Arc::new(search::Firecrawl::new()),
        Arc::new(search::Monid::new()),
        Arc::new(feeds::Rss::new()),
        Arc::new(payments::Razorpay::new()),
        Arc::new(payments::Stripe::new()),
        Arc::new(telegram::Telegram::new()),
        Arc::new(lark::Lark::new()),
        Arc::new(linq::Linq::new()),
        Arc::new(whatsapp::WhatsApp::new()),
        Arc::new(sendblue::Sendblue::new()),
        Arc::new(whatsapp_device::WhatsAppDevice::new()),
        Arc::new(social::FacebookPage::new()),
        Arc::new(social::Instagram::new()),
    ];
    v.extend(studio::all().into_iter().map(|s| Arc::new(s) as Arc<dyn Connector>));
    v
}

/// Milliseconds from an RFC 3339 time.
pub(crate) fn rfc3339(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp_millis())
}
pub(crate) fn iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
