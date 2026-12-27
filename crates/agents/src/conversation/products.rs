//! Resolve product cards from a completed agent reply. Requests name source positions,
//! while the saved message supplies all product data, including every web address.

mod cart;

use crate::message::{self, Message, MessageState};
use crate::types::{Part, Sender};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Op, Result, Setup};
use chausar_server::web_photo;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProductBlockSource {
    conversation_id: String,
    message_id: String,
    /// The version marker from the rendered message.
    updated_at: i64,
    part: usize,
    /// One-based opening fence line within the text part.
    line: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProductComparisonRead {
    block: ProductBlockSource,
    /// The contents of the fence as the reader saw them.
    text: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProductSource {
    block: ProductBlockSource,
    /// Digest of the exact source message, independent of pinning and reactions.
    version: String,
    /// The item's position within that product block.
    item: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Product {
    title: String,
    store: Option<String>,
    price: Option<String>,
    detail: Option<String>,
    variant: Option<String>,
    in_stock: Option<bool>,
    href: Option<String>,
    #[serde(default)]
    images: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct ProductCard {
    source: ProductSource,
    title: String,
    store: Option<String>,
    price: Option<String>,
    detail: Option<String>,
    variant: Option<String>,
    in_stock: Option<bool>,
    href: Option<String>,
    /// Only host names reach the screen. Fetching takes a source and an image position.
    photo_hosts: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProductPhoto {
    source: ProductSource,
    photo: usize,
}

fn person(c: &Ctx) -> Result<()> {
    match c.actor {
        Actor::Owner | Actor::Person { .. } => Ok(()),
        _ => Err(Error::new(Code::Denied, "Only a person can use the thread cart.")),
    }
}

fn changed() -> Error {
    Error::conflict("This product comparison changed. Open the current reply and try again.")
}

fn missing() -> Error {
    Error::new(Code::NotFound, "This product comparison is unavailable.")
}

fn message(db: &Connection, ws: &str, source: &ProductBlockSource) -> Result<Message> {
    let m = message::in_workspace(db, ws, &source.message_id)?;
    if m.conversation_id != source.conversation_id
        || m.state != MessageState::Complete
        || !matches!(m.sender, Sender::Agent { .. })
    {
        return Err(missing());
    }
    if m.updated_at != source.updated_at {
        return Err(changed());
    }
    Ok(m)
}

fn version(m: &Message) -> Result<String> {
    let bytes = serde_json::to_vec(&(&m.id, &m.conversation_id, m.updated_at, &m.parts))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

fn marker(line: &str) -> Option<(&str, &str)> {
    let left = line.trim_start_matches(' ');
    if line.len() - left.len() > 3 {
        return None;
    }
    let ch = left.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = left.trim_start_matches(ch);
    let size = left.len() - rest.len();
    (size >= 3).then(|| (&left[..size], rest.trim()))
}

fn fence(text: &str, start_line: usize) -> Option<String> {
    let mut open: Option<&str> = None;
    let mut lines = text.lines().enumerate();
    for (index, raw) in lines.by_ref() {
        if index + 1 > start_line {
            return None;
        }
        let Some((mark, info)) = marker(raw) else { continue };
        if index + 1 == start_line {
            if open.is_some() || raw != "```products" {
                return None;
            }
            let mut body = String::new();
            for (_, raw) in lines {
                if marker(raw).is_some_and(|(end, rest)| end.starts_with(mark) && rest.is_empty()) {
                    return Some(body);
                }
                if body.len() + raw.len() > 24_000 {
                    return None;
                }
                body.push_str(raw);
                body.push('\n');
            }
            return None;
        }
        match open {
            Some(previous) if mark.starts_with(previous) && info.is_empty() => open = None,
            None if !mark.starts_with('`') || !info.contains('`') => open = Some(mark),
            _ => {}
        }
    }
    None
}

fn block_text(m: &Message, source: &ProductBlockSource) -> Option<String> {
    let Part::Text { text } = m.parts.get(source.part)? else { return None };
    fence(text, source.line)
}

fn block(text: &str) -> Option<Vec<Product>> {
    let mut products: Vec<Product> = serde_json::from_str(text).ok()?;
    if !(1..=12).contains(&products.len()) {
        return None;
    }
    for p in &mut products {
        p.title = p.title.trim().to_string();
        if p.title.is_empty()
            || p.title.chars().count() > 160
            || [&p.store, &p.price, &p.detail, &p.variant]
                .into_iter()
                .flatten()
                .any(|s| s.chars().count() > 320)
            || p.images.len() > 5
        {
            return None;
        }
        p.href = p.href.as_deref().and_then(web_photo::public_https).map(|url| url.to_string());
        p.images = p
            .images
            .iter()
            .filter_map(|url| web_photo::public_https(url).map(|url| url.to_string()))
            .collect();
    }
    Some(products)
}

impl Product {
    fn card(self, source: ProductSource) -> ProductCard {
        ProductCard {
            source,
            title: self.title,
            store: self.store,
            price: self.price,
            detail: self.detail,
            variant: self.variant,
            in_stock: self.in_stock,
            href: self.href,
            photo_hosts: self
                .images
                .iter()
                .filter_map(|url| web_photo::public_https(url)?.host_str().map(str::to_owned))
                .collect(),
        }
    }
}

fn product(db: &Connection, ws: &str, source: &ProductSource) -> Result<Product> {
    let m = message(db, ws, &source.block)?;
    if version(&m)? != source.version {
        return Err(changed());
    }
    block_text(&m, &source.block)
        .and_then(|text| block(&text))
        .and_then(|products| products.into_iter().nth(source.item))
        .ok_or_else(missing)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("messages.products", "Read a product comparison").ui_only(),
        |c: Ctx, i: ProductComparisonRead| async move {
            let ws = c.workspace()?;
            person(&c)?;
            c.read(|db| {
                let source = i.block;
                c.k.check_agent_access(db, &c.actor, ws, &source.conversation_id, AgentLevel::View)?;
                let m = message(db, ws, &source)?;
                let text = block_text(&m, &source).ok_or_else(missing)?;
                if !text.trim().lines().eq(i.text.trim().lines()) {
                    return Err(changed());
                }
                let version = version(&m)?;
                let products = block(&text).ok_or_else(missing)?;
                Ok(products
                    .into_iter()
                    .enumerate()
                    .map(|(item, p)| {
                        p.card(ProductSource { block: source.clone(), version: version.clone(), item })
                    })
                    .collect::<Vec<_>>())
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "messages.product_photo", "Load a product photo").ui_only().for_team(),
        |c: Ctx, i: ProductPhoto| async move {
            let ws = c.workspace()?;
            person(&c)?;
            let url = c.read(|db| {
                c.k.check_agent_access(db, &c.actor, ws, &i.source.block.conversation_id, AgentLevel::View)?;
                let p = product(db, ws, &i.source)?;
                p.images.get(i.photo).and_then(|url| web_photo::public_https(url)).ok_or_else(missing)
            })?;
            web_photo::load(url).await
        },
    );
    cart::register(s);
}

pub(crate) use cart::forget;
