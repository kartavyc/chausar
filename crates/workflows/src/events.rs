//! What an event carries, for the events other modules promise in `docs/contracts.md`. It is how a
//! workflow that listens for `{{ trigger.data.recipt }}`, or for an answer that never comes, is
//! refused while it is being written. Events not listed here are allowed and checked no further.

use chausar_kernel::Event;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// One event people can choose, in their words.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct KnownEvent {
    pub topic: String,
    pub event: String,
    pub title: String,
}

/// Topic, kind, what people call it, and its data. A name alone is text. Otherwise `name:` and
/// `flag`, `number`, `ids` (a list of strings), `any`, or the only values it can have.
type Row = (&'static str, &'static str, &'static str, &'static str);

const ENDED: &str = "sequence_id step:number message_id about:any purpose reason";
const HEARD: &str =
    "message_id thread_id reply:bounce|auto|complaint|stop|reply sequence_id about:any purpose";
#[rustfmt::skip]
const KNOWN: &[Row] = &[
    ("inbox", "received", "A message comes in", "message_id thread_id channel connection_id reply_route has_files:flag folder_ids:ids automatic:flag person_id identity_id from subject external_id rfc_message_id in_reply_to:any references:any auto_submitted precedence x_autoreply delivery_failure:flag group:flag opted_out:flag untrusted:flag preview"),
    ("inbox", "sent", "A message is sent", "thread_id message_id connection_id channel"),
    ("inbox", "delivery", "There is news about a sent message", "message_id thread_id external_id status delivery_failure:flag"),
    ("inbox", "opted_out", "Someone asks not to be written to", "note"),
    ("inbox", "thread_created", "A new conversation starts", "channel"),
    ("inbox", "follow_up_set", "A follow-up is planned", "follow_up_id due_at:number"),
    ("inbox", "merged", "Two people turn out to be one", "from"),

    ("outreach", "sent", "An outreach message is sent", ENDED),
    ("outreach", "replied", "Someone answers an outreach message", "+ended ended_by:reply"),
    ("outreach", "bounced", "An outreach message does not arrive", "+ended ended_by:bounce"),
    ("outreach", "stopped", "A run of outreach messages is stopped", "+ended ended_by:stop|complaint|listed|by_hand|rule|duplicate"),
    ("outreach", "paused", "Outreach is paused", "+ended all:flag"),
    ("outreach", "resumed", "Outreach goes on", "+ended all:flag"),
    ("outreach", "heard", "Anything comes back from outreach", "+heard why"),
    ("outreach", "unclear", "An answer fits more than one outreach", "+heard candidates:any"),
    ("outreach", "understood", "An answer to outreach has been read", "+heard intent summary"),
    ("outreach", "limits", "The sending limits change", ""),
    ("outreach", "purposes", "A reason for writing changes", ""),
    ("outreach", "exclusions", "The companies to leave alone change", ""),
    ("outreach", "rules", "The rules for writing change", ""),

    ("consent", "recorded", "Someone agrees, or no longer agrees, to be written to", "purpose channel granted:flag about:any"),
    ("suppression", "added", "Someone is put on the do-not-contact list", "covers:any"),
    ("suppression", "removed", "Someone is taken off the do-not-contact list", ""),

    ("objects", "created", "A record is added", "type fields:any state source projected_by batch"),
    ("objects", "updated", "A record is changed", "type changed:any source from to projected_by batch page_field:flag"),
    ("objects", "state", "A record moves to another stage", "type from event to projected_by machine reason"),
    ("objects", "linked", "Two records are linked", "type rel to to_type"),
    ("objects", "unlinked", "Two records are no longer linked", "type rel to"),
    ("objects", "archived", "A record is put away", "type"),
    ("objects", "restored", "A record is brought back", "type"),
    ("objects", "merged", "Two records become one", "type into"),
    ("objects", "imported", "Records come in from a client's file", "type import file created:number updated:number created_ids:any updated_ids:any"),
];

fn fields(spec: &str) -> Map<String, Value> {
    spec.split_whitespace()
        .flat_map(|w| match w {
            "+ended" => fields(ENDED),
            "+heard" => fields(HEARD),
            _ => {
                let (name, kind) = w.split_once(':').unwrap_or((w, ""));
                let schema = match kind {
                    "" => json!({"type": ["string", "null"]}),
                    "ids" => json!({"type": ["array", "null"], "items": {"type": "string"}}),
                    "flag" => json!({"type": ["boolean", "null"]}),
                    "number" => json!({"type": ["integer", "null"]}),
                    "any" => Value::Bool(true),
                    only => json!({"type": "string", "enum": only.split('|').collect::<Vec<_>>()}),
                };
                Map::from_iter([(name.to_string(), schema)])
            }
        })
        .collect()
}
pub fn known() -> Vec<KnownEvent> {
    KNOWN
        .iter()
        .map(|(t, e, w, _)| KnownEvent { topic: (*t).into(), event: (*e).into(), title: (*w).into() })
        .collect()
}
/// The kinds of a topic, or none when we do not know the topic.
pub fn kinds(topic: &str) -> Vec<&'static str> {
    KNOWN.iter().filter(|k| k.0 == topic).map(|k| k.1).collect()
}
/// What the event's data holds. `None` when we cannot say.
pub fn data(topic: &str, kind: Option<&str>) -> Option<Value> {
    let all: Vec<Value> = KNOWN
        .iter()
        .filter(|k| k.0 == topic && kind.is_none_or(|x| x == k.1))
        .map(|k| json!({"type": "object", "properties": fields(k.3)}))
        .collect();
    match all.len() {
        0 => None,
        1 => all.into_iter().next(),
        _ => Some(json!({ "anyOf": all })),
    }
}
/// Fields a known event carries that the list above does not have: the list is behind.
pub fn surprises(e: &Event) -> Vec<String> {
    let Some(k) = KNOWN.iter().find(|k| k.0 == e.topic && k.1 == e.kind) else { return vec![] };
    let have = fields(k.3);
    e.data
        .as_object()
        .into_iter()
        .flat_map(|o| o.keys())
        .filter(|f| !have.contains_key(*f) && *f != "forgotten")
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_reads() {
        for (topic, kind, title, _) in KNOWN {
            assert!(!title.ends_with('.'), "{title}");
            assert!(data(topic, Some(kind)).is_some());
            assert_eq!(KNOWN.iter().filter(|k| k.0 == *topic && k.1 == *kind).count(), 1, "{topic} {kind}");
        }
        assert!(data("outreach", Some("replied")).unwrap()["properties"]["sequence_id"].is_object());
        assert!(data("weather", None).is_none());
    }
}
