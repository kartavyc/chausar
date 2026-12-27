//! A careers-site server on this machine. It serves saved shapes of the public job boards with
//! invented jobs, dated against the test's clock, and can be told to fail.

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chausar_kernel::DAY;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Shelf {
    /// Path and query, to status and body.
    pages: BTreeMap<String, (u16, String)>,
    asked: Vec<(String, String)>,
}
#[derive(Clone)]
pub struct Site {
    pub base: String,
    shelf: Arc<Mutex<Shelf>>,
    now: i64,
}
async fn serve(State(s): State<Arc<Mutex<Shelf>>>, req: Request) -> Response {
    let full = req.uri().path_and_query().map(ToString::to_string).unwrap_or_default();
    let agent = req.headers().get("user-agent").and_then(|a| a.to_str().ok()).unwrap_or("").to_string();
    let mut s = s.lock().unwrap();
    s.asked.push((full.clone(), agent));
    let found = s.pages.get(&full).or_else(|| s.pages.get(req.uri().path())).cloned();
    match found {
        Some((code, body)) => {
            let kind = if body.trim_start().starts_with(['{', '[']) {
                "application/json"
            } else {
                "text/html; charset=utf-8"
            };
            (StatusCode::from_u16(code).unwrap(), [("content-type", kind)], body).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
impl Site {
    pub async fn open(now: i64) -> Site {
        let shelf = Arc::new(Mutex::new(Shelf::default()));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let app = Router::new().fallback(serve).with_state(shelf.clone());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        Site { base, shelf, now }
    }
    pub fn put(&self, path: &str, status: u16, body: &str) {
        self.shelf.lock().unwrap().pages.insert(path.into(), (status, self.dated(body)));
    }
    pub fn drop(&self, path: &str) {
        self.shelf.lock().unwrap().pages.remove(path);
    }
    pub fn asked(&self) -> Vec<(String, String)> {
        self.shelf.lock().unwrap().asked.clone()
    }
    pub fn forget(&self) {
        self.shelf.lock().unwrap().asked.clear();
    }
    /// Fill in dates relative to the test's clock.
    pub fn dated(&self, body: &str) -> String {
        let re = chausar_careers::text::re(r#""?\{\{(ms|day|utc)?([+-]\d+)\}\}"?"#);
        re.replace_all(body, |c: &regex::Captures| {
            let at = self.now + c[2].parse::<i64>().unwrap() * DAY;
            let t = chrono::DateTime::from_timestamp_millis(at).unwrap();
            let quoted = |s: String| {
                format!(
                    "{}{s}{}",
                    if c[0].starts_with('"') { "\"" } else { "" },
                    if c[0].ends_with('"') { "\"" } else { "" }
                )
            };
            match c.get(1).map(|m| m.as_str()) {
                Some("ms") => at.to_string(),
                Some("day") => quoted(t.format("%Y-%m-%d").to_string()),
                Some("utc") => quoted(t.format("%Y-%m-%d %H:%M:%S UTC").to_string()),
                _ => quoted(t.to_rfc3339()),
            }
        })
        .replace("{{base}}", &self.base)
    }
}
