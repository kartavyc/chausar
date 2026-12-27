//! Lifecycles of money documents. They live in the `objects` table; the same tables are exposed to
//! the type catalogue as data so screens can show the steps.

use crate::types::StatesDef;
use chausar_kernel::machine;
use chausar_kernel::machine::{Machine, MachineInfo, describe};

machine! {
    /// A bill to a customer. Paid states follow from payments and credit notes, never set by hand.
    InvoiceMachine: "invoice" on "objects";
    states InvoiceState {
        Draft = "draft" ("Being prepared. Nothing is final yet."),
        Issued = "issued" ("Issued with its number. Figures are locked."),
        PartPaid = "part_paid" ("Partly paid."),
        Paid = "paid" ("Nothing left to pay."),
        Void = "void" final ("Cancelled. Its number stays used."),
        Discarded = "discarded" final ("A draft that was never issued."),
    }
    events InvoiceEvent { Issue = "issue", Discard = "discard", SettlePart = "settle_part", SettleFull = "settle_full", Reopen = "reopen", Void = "void" }
    Draft: Issue => Issued, Discard => Discarded;
    Issued: SettlePart => PartPaid, SettleFull => Paid, Void => Void;
    PartPaid: SettlePart => PartPaid, SettleFull => Paid, Reopen => Issued;
    Paid: SettlePart => PartPaid, Reopen => Issued;
}

machine! {
    /// A priced proposal for a customer.
    OfferMachine: "offer" on "objects";
    states OfferState {
        Draft = "draft" ("Being written."),
        Sent = "sent" ("With the customer."),
        Accepted = "accepted" final ("Agreed. An order was made from it."),
        Declined = "declined" final ("The customer said no."),
        Expired = "expired" final ("It ran past its date."),
        Withdrawn = "withdrawn" final ("You took it back."),
    }
    events OfferEvent { Send = "send", Accept = "accept", Decline = "decline", Expire = "expire", Revise = "revise", Withdraw = "withdraw" }
    Draft: Send => Sent, Accept => Accepted, Withdraw => Withdrawn;
    Sent: Accept => Accepted, Decline => Declined, Expire => Expired, Revise => Draft, Withdraw => Withdrawn;
}

machine! {
    /// Agreed work. Delivery is tracked here; billing is the sum of its invoices.
    OrderMachine: "order" on "objects";
    states OrderState {
        Open = "open" ("Agreed and being delivered."),
        Delivered = "delivered" ("Delivered."),
        Closed = "closed" final ("Delivered and settled."),
        Cancelled = "cancelled" final ("Called off."),
    }
    events OrderEvent { Deliver = "deliver", Close = "close", Reopen = "reopen", Cancel = "cancel" }
    Open: Deliver => Delivered, Cancel => Cancelled;
    Delivered: Close => Closed, Reopen => Open;
}

machine! {
    /// Money received. A cheque counts only once it clears.
    PaymentMachine: "payment" on "objects";
    states PaymentState {
        Pending = "pending" ("Waiting to clear."),
        Cleared = "cleared" ("Received."),
        Bounced = "bounced" final ("Did not clear."),
        Reversed = "reversed" final ("Recorded by mistake and taken back."),
    }
    events PaymentEvent { Clear = "clear", Bounce = "bounce", Reverse = "reverse" }
    Pending: Clear => Cleared, Bounce => Bounced;
    Cleared: Reverse => Reversed;
}

machine! {
    /// A plan that raises an invoice every month, quarter or year.
    RecurringMachine: "recurring_plan" on "objects";
    states RecurringState {
        Active = "active" ("Raising invoices on schedule."),
        Paused = "paused" ("Not raising invoices for now."),
        Ended = "ended" final ("Finished."),
    }
    events RecurringEvent { Pause = "pause", Resume = "resume", End = "end" }
    Active: Pause => Paused, End => Ended;
    Paused: Resume => Active, End => Ended;
}

machine! {
    /// One line of an imported bank statement.
    BankLineMachine: "bank_line" on "bank_lines";
    states BankLineState {
        Unmatched = "unmatched" ("Not yet matched to anything."),
        Matched = "matched" ("Recorded as a payment."),
        Ignored = "ignored" ("Not a customer payment."),
    }
    events BankLineEvent { Match = "match", Unmatch = "unmatch", Ignore = "ignore", Restore = "restore" }
    Unmatched: Match => Matched, Ignore => Ignored;
    Matched: Unmatch => Unmatched;
    Ignored: Restore => Unmatched;
}

pub fn all() -> Vec<MachineInfo> {
    vec![
        describe::<InvoiceMachine>(),
        describe::<OfferMachine>(),
        describe::<OrderMachine>(),
        describe::<PaymentMachine>(),
        describe::<RecurringMachine>(),
        describe::<BankLineMachine>(),
    ]
}

/// The machine of a managed type, as data for the type catalogue.
pub fn states_for(name: &str) -> Option<StatesDef> {
    let info = match name {
        "invoice" => describe::<InvoiceMachine>(),
        "offer" => describe::<OfferMachine>(),
        "order" => describe::<OrderMachine>(),
        "payment" => describe::<PaymentMachine>(),
        "recurring_plan" => describe::<RecurringMachine>(),
        _ => return None,
    };
    Some(StatesDef::from_info(&info, &[]))
}

pub fn state_of<M: Machine>(s: Option<&str>) -> Option<M::State> {
    s.and_then(M::parse)
}
