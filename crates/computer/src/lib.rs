//! Native computer control behind a trait. macOS uses accessibility and Core Graphics events;
//! Windows and Linux adapters exist but are unverified. Nothing is controlled unless the owner
//! allowed that app, sensitive apps never are, and an emergency stop works from anywhere.

mod activity;
pub mod asks;
mod capability;
pub mod checked;
mod desktop;
pub mod forget;
mod handoff;
pub mod judge;
pub mod keys;
pub mod listing;
pub mod lists;
pub mod machines;
pub mod model;
pub mod ops;
pub mod pictures;
pub mod platform;
pub mod safety;
mod sandbox;
mod sessions;
mod task;
pub mod verdict;
mod view;
pub mod watch;

use chausar_kernel::{Actor, Kernel, Migration, Module, Result, Setup};
use std::sync::Arc;

/// Whether the keyboard stop is listening.
pub struct Shortcut(pub std::sync::OnceLock<bool>);

#[derive(Default)]
pub struct ComputerModule;

#[async_trait::async_trait]
impl Module for ComputerModule {
    /// Nothing here starts by itself; control of this computer stays with it.
    fn waking(
        &self,
        _: &chausar_kernel::rusqlite::Connection,
        _: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        Ok(Some(vec![]))
    }
    fn name(&self) -> &'static str {
        "computer"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![
            Migration { module: "computer", version: 1, sql: include_str!("schema.sql") },
            Migration { module: "computer", version: 2, sql: include_str!("control.sql") },
            Migration { module: "computer", version: 3, sql: include_str!("view.sql") },
            Migration { module: "computer", version: 4, sql: include_str!("sandbox.sql") },
            Migration { module: "computer", version: 5, sql: include_str!("machines.sql") },
            Migration { module: "computer", version: 6, sql: include_str!("recovery.sql") },
        ]
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> Result<Option<Vec<chausar_kernel::Kept>>> {
        forget::forget(tx, f).map(Some)
    }
    fn register(&self, s: &mut Setup) {
        s.machine::<model::ControlMachine>();
        s.provide(Arc::new(ops::Native(platform::native())));
        s.provide(Arc::new(lists::Lists::default()));
        s.provide(Arc::new(desktop::Desktop::default()));
        s.provide(Arc::new(checked::Repeats::default()));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        s.provide(Arc::new(StopChannel(std::sync::Mutex::new(Some(rx)))));
        s.provide(Arc::new(OwnerHands(tx)));
        s.provide(Arc::new(Shortcut(Default::default())));
        ops::register(s);
        sessions::register(s);
        task::register(s);
        handoff::register(s);
        view::register(s);
        activity::register(s);
        sandbox::register(s);
        machines::register(s);
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        sessions::restart(k)?;
        desktop::restart(k)?;
        sandbox::start(k)?;
        machines::start(k)?;
        sessions::watch(k.clone());
        // Registration also runs for schema generation. Neither that nor a
        // manual-clock fixture should listen to a person's real keyboard.
        #[cfg(target_os = "macos")]
        if !matches!(k.clock(), chausar_kernel::Clock::Manual(_))
            && let (Some(shortcut), Some(hands)) = (k.ext::<Shortcut>(), k.ext::<OwnerHands>())
        {
            shortcut.0.get_or_init(|| {
                platform::mac::watch_owner(move |says| {
                    let _ = hands.0.send(says);
                })
            });
        }
        if let Some(rx) = k.ext::<StopChannel>().and_then(|c| c.0.lock().ok().and_then(|mut g| g.take())) {
            let k = k.clone();
            tokio::spawn(async move {
                let mut rx = rx;
                while let Some(says) = rx.recv().await {
                    owner_said(&k, says);
                }
            });
        }
        Ok(())
    }
}

struct StopChannel(std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<watch::Says>>>);

/// Where the owner's hands are heard: the tap sends here, and so can a test.
pub struct OwnerHands(pub tokio::sync::mpsc::UnboundedSender<watch::Says>);

/// What the owner's hands mean for every workspace: a stop stops all of them; a touch while
/// Chausar moved the pointer hands the computer to the owner wherever an agent had it.
pub fn owner_said(k: &Kernel, says: watch::Says) {
    if matches!(says, watch::Says::Stop) {
        if let Err(e) = sessions::emergency(k) {
            tracing::error!(%e,"emergency stop failed");
        }
        return;
    }
    let wss: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT id FROM workspaces")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap_or_default();
    for ws in wss {
        let c = k.ctx(Actor::Owner, Some(&ws));
        let _ = ops::owner_took_over(&c, &ws);
    }
}
