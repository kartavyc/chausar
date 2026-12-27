//! What a WhatsApp template says once its values are filled in. A step with a template has no words
//! of its own: its text is this, worked out by code from the wording the account really holds, so
//! that the person who says yes reads what leaves. The rule itself lives with the inbox
//! (`chausar_connect::wording`), the one place every send with a template is checked, so outreach
//! and `inbox.send` cannot read it two ways.

use crate::sequence::store::Template;
use chausar_connect::wording as shared;
use chausar_kernel::{Ctx, Result};

fn asked(t: &Template) -> shared::Asked<'_> {
    shared::Asked { name: &t.name, language: &t.language, params: &t.params }
}

/// What the template reads once filled in, in full. An error says why Chausar cannot tell.
pub async fn filled(c: &Ctx, connection_id: &str, t: &Template) -> Result<String> {
    shared::filled(c, connection_id, &asked(t)).await
}

/// The same words, however they are spaced.
pub fn squash(t: &str) -> String {
    shared::squash(t)
}

/// A step with a template says what the template says; words written next to one have to be those
/// words, or they are refused.
pub async fn settle(
    c: &Ctx,
    connection_id: &str,
    connector: &str,
    template: Option<&Template>,
    text: &mut String,
) -> Result<()> {
    let Some(t) = template else { return Ok(()) };
    *text = shared::settle(c, connection_id, connector, &asked(t), text).await?;
    Ok(())
}
