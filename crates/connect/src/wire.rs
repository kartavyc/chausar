//! Webhook routes for services that only push (WhatsApp Cloud API). Mounted by the server under
//! `/hooks/connect/...`; every request is verified before anything is filed.

use axum::Router;
use chausar_kernel::Kernel;

pub struct Hooks;
impl chausar_server::Routes for Hooks {
    fn routes(&self, k: &Kernel) -> Router {
        crate::adapters::whatsapp::routes(k)
    }
}
