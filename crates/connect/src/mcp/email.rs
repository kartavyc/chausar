//! Recognise one plain email request. The shape identifies the proposed fields,
//! never the service or the sending identity. It must not grant recipient rules,
//! change the arguments or discard a second action. Anything else keeps the full
//! generic review including every nested input.
use chausar_kernel::shown::{Shown, input_in_words};
use serde_json::Value;

const SEND: &str = "GMAIL_SEND_EMAIL";
const BATCH: &str = "COMPOSIO_MULTI_EXECUTE_TOOL";

fn addresses(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Array(a) if !a.is_empty() => {
            let list =
                a.iter().map(|v| v.as_str().filter(|s| !s.trim().is_empty())).collect::<Option<Vec<_>>>()?;
            Some(list.join(", "))
        }
        _ => None,
    }
}

pub(crate) fn review(server: &str, name: &str, input: &Value) -> Option<Vec<Shown>> {
    let mut extra = Vec::new();
    let args = match name {
        SEND => input,
        BATCH => {
            let [one] = input["tools"].as_array()?.as_slice() else { return None };
            if one["tool_slug"] != SEND || one.as_object()?.len() != 2 {
                return None;
            }
            let mut envelope = input.as_object()?.clone();
            envelope.remove("tools");
            // Preserve the session and execution options alongside the draft.
            if envelope.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "session_id"
                        | "sync_response_to_workbench"
                        | "current_step"
                        | "current_step_metric"
                        | "thought"
                )
            }) {
                return None;
            }
            extra = input_in_words(&Value::Object(envelope));
            &one["arguments"]
        }
        _ => return None,
    };
    let obj = args.as_object()?;
    if obj.keys().any(|k| {
        !matches!(
            k.as_str(),
            "recipient_email"
                | "to"
                | "cc"
                | "bcc"
                | "subject"
                | "body"
                | "thread_id"
                | "user_id"
                | "is_html"
        )
    }) || obj.get("is_html").is_some_and(|v| v != false)
        || obj.get("user_id").is_some_and(|v| v != "me")
    {
        return None;
    }
    let to = match (obj.get("recipient_email"), obj.get("to")) {
        (Some(v), None) | (None, Some(v)) => addresses(v)?,
        _ => return None,
    };
    let mut shown = vec![Shown::new("Server", server), Shown::new("To", to)];
    let copies = |key: &str| obj.get(key).filter(|v| !v.as_array().is_some_and(Vec::is_empty));
    if let Some(cc) = copies("cc") {
        shown.push(Shown::new("Cc", addresses(cc)?));
    }
    if let Some(bcc) = copies("bcc") {
        shown.push(Shown::new("Bcc", addresses(bcc)?));
    }
    if let Some(subject) = obj.get("subject") {
        shown.push(Shown::new("Subject", subject.as_str()?));
    }
    shown.push(Shown::new("Message", obj.get("body")?.as_str()?));
    // Include any control fields in the signed preview too. Empty copy lists
    // carry no recipients. The unmodified input is always part of the decision.
    let options = obj
        .iter()
        .filter(|(k, _)| matches!(k.as_str(), "thread_id" | "is_html" | "user_id"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    shown.extend(input_in_words(&Value::Object(options)));
    shown.extend(extra);
    Some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn single_tool_and_batch_keep_recipients_separate_and_cannot_claim_a_sender() {
        let a = json!({"recipient_email":"target@example.test","cc":["team@example.test"],"bcc":"private@example.test","subject":"A note","body":"Just text","user_id":"me","is_html":false,"thread_id":"old"});
        let b = json!({"tools":[{"tool_slug":SEND,"arguments":a}],"current_step":"Send one email"});
        let plain = review("Studio", SEND, &a).unwrap();
        let batch = review("Studio", BATCH, &b).unwrap();
        for rows in [&plain, &batch] {
            let read = |key: &str| rows.iter().find(|s| s.label == key).map(|s| s.text.as_str());
            assert_eq!(read("Server"), Some("Studio"));
            assert_eq!(read("From"), None);
            assert_eq!(read("To"), Some("target@example.test"));
            assert_eq!(read("Cc"), Some("team@example.test"));
            assert_eq!(read("Bcc"), Some("private@example.test"));
            assert_eq!(read("Subject"), Some("A note"));
            assert_eq!(read("Message"), Some("Just text"));
            assert!(rows.iter().any(|s| s.written && s.text == "old"));
        }
        assert!(batch.iter().any(|s| s.written && s.text == "Send one email"));
    }

    #[test]
    fn mixed_batches_ambiguous_addresses_and_unsupported_fields_keep_full_review() {
        let a = json!({"to":"first@example.test","body":"Hello"});
        let one = json!({"tool_slug":SEND,"arguments":a});
        assert!(review("Studio", SEND, &a).is_some());
        for bad in [
            json!({"tools":[one,one]}),
            json!({"tools":[one],"extra":"something"}),
            json!({"tools":[{"tool_slug":"OTHER","arguments":a}]}),
        ] {
            assert!(review("Studio", BATCH, &bad).is_none());
        }
        for (k, v) in [
            ("recipient_email", json!("other@example.test")),
            ("from", json!("fake")),
            ("is_html", json!(true)),
            ("cc", json!(["a", 5])),
            ("attachments", json!(["file"])),
            ("user_id", json!("another")),
        ] {
            let mut bad = a.clone();
            bad[k] = v;
            assert!(review("Studio", SEND, &bad).is_none());
        }
        assert!(review("Gmail", "other_gmail_send_email", &a).is_none());
    }
}
