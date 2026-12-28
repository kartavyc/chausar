//! Webhook routes for services that push incoming messages. Mounted by the server under
//! `/hooks/connect/...`; every request is verified before anything is filed.

use axum::Router;
use chausar_kernel::Kernel;

pub struct Hooks;
impl chausar_server::Routes for Hooks {
    fn routes(&self, k: &Kernel) -> Router {
        crate::adapters::whatsapp::routes(k)
            .merge(crate::adapters::sendblue::routes(k))
            .merge(crate::adapters::lark::routes(k))
            .merge(crate::adapters::linq::routes(k))
            .merge(crate::phone::routes(k))
            .merge(crate::meetings::streaming::routes(k))
    }
}
