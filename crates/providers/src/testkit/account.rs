//! A provider with an account, for tests: its health is whatever the test says, and it answers with
//! a script.

use super::Scripted;
use crate::backend::*;
use crate::runtime::*;
use async_trait::async_trait;
use chausar_kernel::Result;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, watch};

pub struct Account {
    brain: Arc<Scripted>,
    health: Mutex<Health>,
    one_request: bool,
    checks: AtomicUsize,
    glances: AtomicUsize,
    sign_ins: AtomicUsize,
    news: watch::Sender<u64>,
    caution: Option<String>,
    before: Mutex<Option<String>>,
}
impl Account {
    pub fn new(brain: Arc<Scripted>, health: Health) -> Arc<Self> {
        Self::beyond(brain, health, None, None)
    }
    /// One that Chausar cannot control, and what connecting it does outside Chausar.
    pub fn beyond(
        brain: Arc<Scripted>,
        health: Health,
        caution: Option<&str>,
        before: Option<&str>,
    ) -> Arc<Self> {
        Self::configured(brain, health, caution, before, false)
    }
    /// An account whose provider can explicitly guarantee a single model request.
    pub fn with_one_request(brain: Arc<Scripted>, health: Health) -> Arc<Self> {
        Self::configured(brain, health, None, None, true)
    }
    fn configured(
        brain: Arc<Scripted>,
        health: Health,
        caution: Option<&str>,
        before: Option<&str>,
        one_request: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            one_request,
            caution: caution.map(Into::into),
            before: Mutex::new(before.map(Into::into)),
            brain,
            health: Mutex::new(health),
            checks: AtomicUsize::new(0),
            glances: AtomicUsize::new(0),
            sign_ins: AtomicUsize::new(0),
            news: watch::Sender::new(0),
        })
    }
    /// What the next check finds.
    pub fn becomes(&self, health: Health) {
        *self.health.lock().unwrap_or_else(|e| e.into_inner()) = health;
    }
    pub fn change_warning(&self, warning: &str) {
        *self.before.lock().unwrap_or_else(|e| e.into_inner()) = Some(warning.into());
    }
    /// The provider says its account changed.
    pub fn tells(&self) {
        self.news.send_modify(|n| *n += 1);
    }
    pub fn checks(&self) -> usize {
        self.checks.load(Ordering::SeqCst)
    }
    pub fn glances(&self) -> usize {
        self.glances.load(Ordering::SeqCst)
    }
    pub fn sign_ins(&self) -> usize {
        self.sign_ins.load(Ordering::SeqCst)
    }
    /// Like the real ones: it tells what is missing, and proves nothing.
    fn presence(&self) -> Health {
        self.glances.fetch_add(1, Ordering::SeqCst);
        let h = self.health();
        match h.found {
            Found::NotInstalled | Found::NeedsSignIn => h,
            _ => Health::new(Found::Unproven)
                .because("It is on this computer.", Fix::new(FixKind::CheckAgain, "Check it")),
        }
    }
    fn health(&self) -> Health {
        self.health.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait]
impl Runtime for Account {
    fn supports_one_request(&self) -> bool {
        self.one_request && self.brain.supports_one_request()
    }
    fn capabilities(&self) -> Capabilities {
        self.brain.capabilities()
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.brain.models().await
    }
    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.brain.turn(req, events).await
    }
    async fn turn_once(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        if !self.supports_one_request() {
            return Err(chausar_kernel::Error::internal("runtime does not support a one-request turn"));
        }
        self.brain.turn_once(req, events).await
    }
    fn review_cost_bound(&self, model: &str, bytes: usize, now: chausar_kernel::Ms) -> Option<u64> {
        self.brain.review_cost_bound(model, bytes, now)
    }
    async fn review_turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.brain.review_turn(req, events).await
    }
    async fn turn_tracked(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
    ) -> Result<Ended> {
        self.brain.turn_tracked(req, events, receipts).await
    }
    async fn forget(&self, session: &str) -> Result<bool> {
        self.brain.forget(session).await
    }
}
#[async_trait]
impl Backend for Account {
    async fn check(&self) -> Health {
        self.checks.fetch_add(1, Ordering::SeqCst);
        self.health()
    }
    async fn glance(&self) -> Health {
        self.presence()
    }
    fn program_presence(&self) -> Option<Health> {
        Some(self.presence())
    }
    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        self.sign_ins.fetch_add(1, Ordering::SeqCst);
        Ok(SignIn::OpenUrl { url: "http://127.0.0.1/sign-in".into() })
    }
    fn caution(&self) -> Option<String> {
        self.caution.clone()
    }
    fn before(&self) -> Option<String> {
        self.before.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn changed(&self) -> Option<watch::Receiver<u64>> {
        Some(self.news.subscribe())
    }
}
