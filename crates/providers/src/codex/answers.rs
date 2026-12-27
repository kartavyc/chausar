//! Codex sometimes asks its client for a decision. Native approval is not a review of a
//! confined action. Even a request with a command or a file name can be for a sandbox
//! exception. Never translate one into a different action or accept it on the owner's behalf.
//!
//! - Its own commands and edits are governed by the sandbox. Anything that needs more than the
//!   sandbox allows is declined; the model is told and carries on.
//! - Chausar's tools are governed by Chausar's policy when they are called. Asking again here would
//!   be a second, weaker gate, so the approval of the call itself is accepted.
//! - Questions for a person are sent back: the agent should ask in its answer, where the owner is.

use serde_json::{Value, json};

pub enum Answer {
    Give(Value),
    Refuse(&'static str),
}

pub fn mcp(p: &Value, live: bool) -> Value {
    let tool_call = p["_meta"]["codex_approval_kind"] == "mcp_tool_call";
    if live && p["serverName"] == super::items::SERVER && tool_call {
        json!({ "action": "accept", "content": {}, "_meta": null })
    } else {
        json!({ "action": "decline", "content": null, "_meta": null })
    }
}

pub fn answer(method: &str, p: &Value) -> Answer {
    Answer::Give(match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({ "decision": "decline" })
        }
        "item/permissions/requestApproval" => json!({ "permissions": {}, "scope": "turn" }),
        "mcpServer/elicitation/request" => mcp(p, false),
        "item/tool/requestUserInput" => {
            let note = "Nobody is at this prompt. Ask in your reply instead, or carry on with a sensible assumption and say which.";
            let answers: serde_json::Map<String, Value> = p["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|q| q["id"].as_str())
                .map(|id| (id.to_string(), json!({ "answers": [note] })))
                .collect();
            json!({ "answers": answers })
        }
        "item/tool/call" => json!({
            "success": false,
            "contentItems": [{ "type": "inputText", "text": "That tool is not available here." }]
        }),
        "execCommandApproval" | "applyPatchApproval" => {
            json!({ "decision": { "denied": { "rejection": "Not allowed inside Chausar's sandbox." } } })
        }
        _ => return Answer::Refuse("Chausar does not support this request."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn give(m: &str, p: Value) -> Value {
        match answer(m, &p) {
            Answer::Give(v) => v,
            Answer::Refuse(r) => panic!("{m} refused: {r}"),
        }
    }
    #[test]
    fn the_sandbox_is_never_widened_and_only_our_tools_are_waved_through() {
        assert_eq!(give("item/commandExecution/requestApproval", json!({}))["decision"], "decline");
        assert_eq!(
            give("item/permissions/requestApproval", json!({"permissions":{"network":{}}}))["permissions"],
            json!({})
        );
        let ask = |server: &str, kind: &str| {
            mcp(&json!({"serverName": server, "_meta": {"codex_approval_kind": kind}}), true)["action"]
                .clone()
        };
        assert_eq!(ask("chausar", "mcp_tool_call"), "accept");
        assert_eq!(ask("chausar", "other"), "decline");
        assert_eq!(ask("someone", "mcp_tool_call"), "decline");
        assert!(matches!(answer("brand/new", &json!({})), Answer::Refuse(_)));
        let a = give("item/tool/requestUserInput", json!({"questions":[{"id":"q1"}]}));
        assert!(a["answers"]["q1"]["answers"][0].as_str().unwrap().contains("Ask in your reply"));
    }
}
