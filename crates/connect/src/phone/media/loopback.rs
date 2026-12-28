//! In-process duplex transport. Each endpoint receives bounded PCM from its peer.
//! The fixtures decode distinct tones into transcript phrases without speech services.

use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::Serialize;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

pub(super) const EXCHANGES: u8 = 2;
type Frame = [i16; 160]; // 20 ms of mono signed PCM at 8 kHz.

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Phrase {
    AskAboutRepair,
    OfferRepairTime,
    AcceptRepairTime,
    ConfirmRepairTime,
}

impl Phrase {
    fn audio(self) -> Frame {
        let half_period = match self {
            Self::AskAboutRepair => 10,
            Self::OfferRepairTime => 8,
            Self::AcceptRepairTime => 5,
            Self::ConfirmRepairTime => 4,
        };
        std::array::from_fn(|i| if (i / half_period) % 2 == 0 { 768 } else { -768 })
    }
}

fn interrupted() -> Error {
    Error::unavailable("The two-way test audio was interrupted.")
}

struct Endpoint {
    send: SyncSender<Frame>,
    receive: Receiver<Frame>,
}

impl Endpoint {
    fn send(&self, phrase: Phrase) -> Result<()> {
        self.send.try_send(phrase.audio()).map_err(|_| interrupted())
    }

    fn receive(&self, phrases: [Phrase; 2]) -> Result<Phrase> {
        let frame = self.receive.try_recv().map_err(|_| interrupted())?;
        phrases.into_iter().find(|p| p.audio() == frame).ok_or_else(interrupted)
    }
}

pub(super) struct Call {
    caller: Endpoint,
    assistant: Endpoint,
}

impl Call {
    pub(super) fn new() -> Self {
        let (to_assistant, at_assistant) = sync_channel(1);
        let (to_caller, at_caller) = sync_channel(1);
        Self {
            caller: Endpoint { send: to_assistant, receive: at_caller },
            assistant: Endpoint { send: to_caller, receive: at_assistant },
        }
    }

    pub(super) fn exchange(&self, sequence: u8) -> Result<(Phrase, Phrase)> {
        use Phrase::*;
        self.caller.send(if sequence == 1 { AskAboutRepair } else { AcceptRepairTime })?;
        let heard = self.assistant.receive([AskAboutRepair, AcceptRepairTime])?;
        self.assistant.send(match heard {
            AskAboutRepair => OfferRepairTime,
            AcceptRepairTime => ConfirmRepairTime,
            _ => return Err(interrupted()),
        })?;
        let reply = self.caller.receive([OfferRepairTime, ConfirmRepairTime])?;
        Ok((heard, reply))
    }
}
