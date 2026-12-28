//! Cursor can report account billing problems in place of an ACP answer.

use crate::fault::reason;
use chausar_kernel::{Code, Error};
use serde_json::json;

pub(super) const ID: &str = "cursor";

#[derive(Clone, Copy)]
pub(super) enum Billing {
    PaymentMethod,
    PlanDepleted,
}

impl Billing {
    pub(super) fn from_notice(text: &str) -> Option<Self> {
        match text.trim() {
            "Add a payment method to continue" | "Add a payment method to continue." => {
                Some(Self::PaymentMethod)
            }
            "Upgrade your plan to continue" | "Upgrade your plan to continue." => Some(Self::PlanDepleted),
            _ => None,
        }
    }

    pub(super) fn error(self) -> Error {
        let (error, reason) = match self {
            Self::PaymentMethod => (
                Error::new(Code::BudgetExceeded, "Your Cursor account needs a payment method.")
                    .recovery("Add a payment method in your Cursor account, then try again."),
                reason::PAYMENT_METHOD_REQUIRED,
            ),
            Self::PlanDepleted => (
                Error::new(Code::BudgetExceeded, "You have used up your Cursor plan.")
                    .recovery("Upgrade your Cursor plan or choose another provider."),
                reason::PLAN_DEPLETED,
            ),
        };
        error.data(json!({"provider": ID, "reason": reason}))
    }
}
