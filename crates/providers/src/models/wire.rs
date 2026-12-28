//! What the loop needs from one provider's HTTP format. A conversation is a list of messages in the
//! provider's own JSON and only ever grows: reasoning models sign or encrypt their thinking and
//! reject a history that was edited around it.

pub use crate::attach::Part;
use crate::manage::prompt_cache::CacheMode;
use crate::prices::{Seller, Tokens};
use crate::runtime::{Effort, ModelInfo};
use chausar_kernel::Secret;
use reqwest::header::HeaderMap;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Tool {
    /// The name on the wire. Providers do not allow dots.
    pub name: String,
    pub description: String,
    pub schema: Value,
}
#[derive(Debug, Clone)]
pub struct Call {
    pub id: String,
    pub name: String,
    /// The raw text when it was not a JSON object.
    pub args: Result<Value, String>,
}
#[derive(Debug, Clone)]
pub struct Done {
    pub id: String,
    pub name: String,
    pub text: String,
    pub ok: bool,
}

/// One request to the model.
#[derive(Debug, Clone)]
pub struct Ask {
    pub model: String,
    pub system: String,
    pub talk: Vec<Value>,
    pub tools: Vec<Tool>,
    /// Off for the last round, when the model has to answer with what it has.
    pub may_call: bool,
    pub effort: Option<Effort>,
    pub(super) service_tier: Option<super::openrouter::Tier>,
    pub info: Option<ModelInfo>,
    /// Already in the strict dialect.
    pub format: Option<Value>,
    /// Things this server turned out not to accept.
    pub without: Vec<Extra>,
    /// Talking to the provider's own address rather than something compatible with it.
    pub official: bool,
    pub cache: CacheMode,
    pub review_output_limit: Option<u32>,
}
/// Optional request fields that not every compatible server or account takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extra {
    Effort,
    TopEffort,
    Summary,
    Format,
    UsageInStream,
}
impl Ask {
    pub fn has(&self, e: Extra) -> bool {
        !self.without.contains(&e)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// `part` tells apart several messages in one reply.
    Text {
        part: usize,
        text: String,
    },
    Thinking {
        text: String,
    },
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stop {
    #[default]
    Done,
    /// Reached the output limit.
    Cut,
    Refused,
    ContextFull,
    /// The provider paused a long turn: send the conversation back to continue.
    Paused,
}
#[derive(Debug, Clone, Default)]
pub struct Reply {
    /// To append to the conversation exactly as it is.
    pub native: Vec<Value>,
    pub texts: Vec<(usize, String)>,
    pub calls: Vec<Call>,
    pub stop: Stop,
    pub tokens: Tokens,
    pub model: Option<String>,
    pub inconsistent_model: bool,
    /// Millionths of a dollar, when the provider says what it charged.
    pub charged: Option<u64>,
    /// Served in a class of service with other prices than the listed ones.
    pub other_tier: bool,
}

/// An error the provider sent in its own words.
#[derive(Debug, Clone, Default)]
pub struct Complaint {
    pub code: String,
    pub message: String,
    pub limit_source: Option<String>,
}

pub trait Wire: Send + Sync {
    fn seller(&self) -> Option<Seller>;
    fn headers(&self, key: Option<&Secret>) -> HeaderMap;
    fn path(&self) -> &'static str;
    fn past(&self, from_agent: bool, text: &str) -> Value;
    fn user(&self, parts: &[Part]) -> Value;
    /// Unsupported protocols always retain the ordinary transcript representation.
    fn voice(&self, _data: &str) -> Option<Value> {
        None
    }
    fn results(&self, done: &[Done]) -> Vec<Value>;
    fn body(&self, ask: &Ask) -> Value;
    fn reader(&self) -> Box<dyn Reader>;
    /// Where the model list is, page by page: the path for the first page, then given a page, the
    /// path of the next.
    fn models_path(&self, after: Option<&Value>) -> Option<String>;
    fn models(&self, page: &Value) -> Vec<ModelInfo>;
}
pub trait Reader: Send {
    fn on(&mut self, data: &Value) -> Result<Vec<Piece>, Complaint>;
    /// `None` when the stream stopped before the provider said it was finished.
    fn finish(&mut self) -> Option<Reply>;
}

/// Join text to the message with this number.
pub fn push(texts: &mut Vec<(usize, String)>, part: usize, more: &str) {
    match texts.iter_mut().find(|t| t.0 == part) {
        Some(t) => t.1 += more,
        None => texts.push((part, more.into())),
    }
}
/// Arguments as the provider streamed them. Nothing at all means a tool without input.
pub fn args(raw: &str) -> Result<Value, String> {
    if raw.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    match serde_json::from_str(raw) {
        Ok(v @ Value::Object(_)) => Ok(v),
        _ => Err(raw.into()),
    }
}
pub fn complaint(v: &Value) -> Complaint {
    let e = if v["error"].is_null() { v } else { &v["error"] };
    let s = |k: &str| e[k].as_str().map(str::to_string);
    let code = s("code").filter(|c| !c.is_empty()).or_else(|| s("type")).or_else(|| s("status"));
    Complaint {
        code: code.or_else(|| e["code"].as_i64().map(|n| n.to_string())).unwrap_or_default(),
        message: s("message").or_else(|| e.as_str().map(Into::into)).unwrap_or_default(),
        limit_source: s("limit_source")
            .or_else(|| e["metadata"]["limit_source"].as_str().map(str::to_string)),
    }
}
