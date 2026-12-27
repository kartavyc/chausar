//! A private request never opens a question or hands text to another run.

use crate::redact;
use crate::run::write::Writer;
use crate::types::Part;
use chausar_kernel::Result;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

const ITEM: &str = "private_input";
const NOTICE: &str = "This request needs private input. Use the sign-in page or connection settings. Keep private information out of chat.";
pub(super) const NEXT: &str = "Private input cannot be collected in chat or answered later. For a sign-in page already open in your browser tab, use browser.ask_person with that tab and a generic sign-in reason. For an app connection, use connections.request with its connector. If neither is available, report the blocker without quoting the request or asking for the value.";

fn asks_for_credential(text: &str) -> bool {
    static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
        let credential = r"(?:password|passphrase|api[\s_-]?key|(?:access|auth|reset|refresh)\s+token|(?:one[\s-]time|login|sign[\s-]in|verification|recovery|2fa|mfa)\s+code|otp|pin|signing\s+secret|private\s+key|card\s+number|cvv)";
        Regex::new(&format!(
            r"(?ix)
                \b(?:what(?:'s|\s+is)|who\s+knows)\b[^\n?.]{{0,45}}\b(?:your|the|my)\s+{credential}
                    (?:\s+for\b[^\n?.]{{0,45}})?\s*(?:[?.!]|$)
                |\b(?:give|share|paste|send|enter|type|provide|tell|supply)\b[^\n?.]{{0,45}}\b{credential}
                    (?:\s+(?:here|please|below|for\b[^\n?.]{{0,45}}|so\b[^\n?.]{{0,45}}))?\s*(?:[?.!]|$)
                |^\s*(?:(?:your|the)\s+)?{credential}\s*[?:.]?\s*$
                |(?:पासवर्ड|एपीआई\s*की|ओटीपी|पिन\b|सत्यापन\s*कोड|लॉगिन\s*कोड)[^\n?।]{{0,45}}(?:बताइए|बताएँ|बताएं|भेजें|भेजिए|दर्ज\s*करें|लिखें|साझा\s*करें|क्या\s*है)
            "
        ))
        .expect("credential question pattern")
    });
    !redact::safe_to_share(text) || REQUEST.is_match(text)
}

pub(crate) fn sensitive(input: &Value) -> bool {
    input["sensitive"] == true
        || ["question", "file_name"].iter().any(|key| input[*key].as_str().is_some_and(asks_for_credential))
        || input["options"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|option| option.as_str().is_some_and(asks_for_credential))
}

/// Replace sensitive arguments before call digests, policy, or provider tool cards see them.
pub(crate) fn safe_input(name: &str, input: Value) -> Value {
    if name == "messages.ask" && sensitive(&input) {
        json!({"question": "", "sensitive": true})
    } else {
        input
    }
}

pub(crate) fn show(writer: &Writer) -> Result<()> {
    writer.item(ITEM, Part::note(NOTICE))
}

pub(crate) fn routine_notice(
    db: &rusqlite::Connection,
    ws: &str,
    occurrence: &str,
) -> Result<Option<&'static str>> {
    let seen: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs r
         JOIN messages m ON m.run_id=r.id AND m.workspace_id=r.workspace_id
         JOIN message_parts p ON p.message_id=m.id AND p.item=?3 AND p.body->>'$.type'='note'
         WHERE r.workspace_id=?1 AND r.actor->>'$.kind'='workflow'
           AND r.actor->>'$.run_id'=?2 AND r.actor->>'$.step'='work')",
        [ws, occurrence, ITEM],
        |row| row.get(0),
    )?;
    Ok(seen.then_some(NOTICE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_and_credential_requests_lose_all_their_arguments() {
        for input in [
            json!({"sensitive": true, "question": "Fictional private label", "options": ["Fictional option"], "file_name": "sample.txt"}),
            json!({"question": "What is your sign-in code?"}),
            json!({"question": "Can you paste the API key here?"}),
            json!({"question": "कृपया अपना पासवर्ड बताइए।"}),
            json!({"question": "Choose one", "options": ["API key"]}),
        ] {
            assert_eq!(safe_input("messages.ask", input), json!({"question": "", "sensitive": true}));
        }
        for question in [
            "Which bed first?",
            "Is the API key already configured?",
            "What is the password policy?",
            "What is your postal code?",
            "पहले कौन-सी क्यारी?",
        ] {
            let input = json!({"question":question,"person_only":true});
            assert_eq!(safe_input("messages.ask", input.clone()), input);
        }
    }
}
