//! A connected WhatsApp number with its templates, and the search services, as careers asks them.
//! Each service answers what the test says. Nothing leaves the process. They are there as connected
//! services are in the real engine: tools found by name, and not in the list of operations.

use super::{Any, Out};
use chausar_kernel::{Ctx, DAY, Effect, Error, Module, Op, Result, Setup, ToolSource, ToolSpec};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Desk {
    /// What a service answers, by its operation.
    pub answers: BTreeMap<&'static str, Result<Value>>,
    pub templates: Vec<Value>,
    pub asked: Vec<(String, Value)>,
}
#[derive(Clone, Default)]
pub struct Phone(pub Arc<Mutex<Desk>>);
impl Phone {
    pub fn says(&self, op: &'static str, v: Result<Value>) {
        self.0.lock().unwrap().answers.insert(op, v);
    }
    pub fn asked(&self, op: &str) -> usize {
        self.0.lock().unwrap().asked.iter().filter(|a| a.0 == op).count()
    }
    /// An approved template, as WhatsApp lists it.
    pub fn template(&self, name: &str, category: &str, text: &str, button: Option<&str>) {
        let mut parts = vec![json!({"type": "BODY", "text": text})];
        parts.extend(
            button.map(|b| json!({"type": "BUTTONS", "buttons": [{"type": "QUICK_REPLY", "text": b}]})),
        );
        let mut d = self.0.lock().unwrap();
        d.templates.retain(|t| t["name"] != name);
        d.templates.push(json!({"name": name, "language": "en", "category": category, "status": "APPROVED", "components": parts}));
    }
}
/// WhatsApp's own rule: free text only within a day of their last message.
pub fn window(o: &Arc<super::Others>, k: &chausar_kernel::Kernel, i: &Value) -> Result<Value> {
    let open = i["to"].as_str().and_then(|t| o.last_from(t)).is_some_and(|t| k.now() - t < DAY);
    if i["template"].is_null() && !open {
        return Err(Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "They have not written in the last 24 hours, so WhatsApp only allows a template.",
        ));
    }
    Ok(json!({"state": "sent", "message": {"id": format!("msg_{}", i["key"].as_str().unwrap_or_default())}}))
}
impl Module for Phone {
    fn name(&self) -> &'static str {
        "phone"
    }
    fn register(&self, s: &mut Setup) {
        s.tools("services", self.clone());
        s.ops.add(Op::read("connections.list", "connections"), |_: Ctx, _: Any| async move {
            Ok(Out(json!([
                {"id": "con_wa", "connector": "whatsapp", "state": "ready"},
                {"id": "con_exa", "connector": "exa", "state": "ready"},
                {"id": "con_fire", "connector": "firecrawl", "state": "ready"}
            ])))
        });
    }
}
#[async_trait::async_trait]
impl ToolSource for Phone {
    async fn tools(&self, _: &Ctx) -> Result<Vec<ToolSpec>> {
        let spec = |name: &str, effect| ToolSpec {
            name: name.into(),
            title: name.into(),
            description: name.into(),
            effect,
            agent: true,
            input_schema: json!({"type": "object"}),
            output_schema: None,
            idempotent: true,
            timeout_secs: 60,
        };
        let all = ["exa.search", "firecrawl.search", "web.fetch"].map(|n| spec(n, Effect::Fetch));
        Ok(all.into_iter().chain([spec("whatsapp.templates", Effect::Read)]).collect())
    }
    async fn call(&self, _: &Ctx, name: &str, input: Value) -> Result<Value> {
        let mut d = self.0.lock().unwrap();
        if name == "whatsapp.templates" {
            return Ok(json!({"templates": d.templates, "next": null}));
        }
        d.asked.push((name.into(), input));
        d.answers.get(name).cloned().unwrap_or_else(|| Err(Error::not_found("page", "x")))
    }
}
