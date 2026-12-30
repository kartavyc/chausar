//! Content: an asset library with rights and provenance, brand kits, non-destructive picture and
//! design editing, video timelines rendered by a separate FFmpeg process, generation through real
//! providers, campaigns and property walkthroughs. Every document keeps its full history.

pub mod assets;
pub mod brand;
pub mod campaign;
pub mod capabilities;
mod carousel;
mod chat_picture;
pub mod design;
mod design_set;
pub mod forget;
pub mod generation;
pub mod helper;
pub mod image;
pub mod links;
pub mod media;
pub mod pin;
pub mod posting;
pub mod presets;
mod preview;
pub mod proc;
pub mod projects;
pub mod renders;
pub mod rights;
pub mod site;
pub mod store;
pub mod tools;
pub mod transcribe;
pub mod video;
pub mod voice;
pub mod walkthrough;

use chausar_kernel::{Migration, Module, Setup};

#[derive(Default)]
pub struct ContentModule;

#[async_trait::async_trait]
impl Module for ContentModule {
    /// Nothing here reaches outside by itself: pictures and videos are made when someone asks.
    fn waking(
        &self,
        _: &chausar_kernel::rusqlite::Connection,
        _: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        Ok(Some(vec![]))
    }
    fn name(&self) -> &'static str {
        "content"
    }
    async fn start(&self, k: &chausar_kernel::Kernel) -> chausar_kernel::Result<()> {
        links::offer(k);
        Ok(())
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![
            Migration { module: "content", version: 1, sql: include_str!("schema.sql") },
            Migration { module: "content", version: 2, sql: include_str!("generation/spend.sql") },
            Migration { module: "content", version: 3, sql: include_str!("generation/chat.sql") },
            Migration { module: "content", version: 4, sql: include_str!("generation/orders.sql") },
            Migration { module: "content", version: 5, sql: include_str!("generation/approvals.sql") },
        ]
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::Kept>>> {
        forget::forget(tx, f).map(Some)
    }
    fn register(&self, s: &mut Setup) {
        s.job(assets::ANALYSE_JOB, media::Analyse);
        assets::register(s);
        chat_picture::register(s);
        brand::register(s);
        projects::register(s);
        preview::register(s);
        design::register(s);
        design_set::register(s);
        carousel::register(s);
        renders::register(s);
        presets::register(s);
        video::register(s);
        generation::register(s);
        transcribe::register(s);
        campaign::register(s);
        posting::register(s);
        links::register(s);
        walkthrough::register(s);
        capabilities::register(s);
    }
}
