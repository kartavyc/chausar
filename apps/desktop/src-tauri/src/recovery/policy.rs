//! Only destroying a window releases its budget. Loading a document can cancel
//! obsolete work, but says nothing about whether the next renderer is stable.
use std::collections::HashMap;
use std::time::Duration;

#[derive(Default)]
pub struct Recovery {
    windows: HashMap<String, Budget>,
    // Shared across openings, since the dock and installed pages reuse labels.
    next: u64,
    stopped: bool,
}

#[derive(Default)]
struct Budget {
    attempts: usize,
    pending: Pending,
}

#[derive(Default)]
enum Pending {
    #[default]
    None,
    Timer(u64),
    Hidden,
    Prompt(u64),
    Later,
}

#[derive(Clone, Copy)]
pub enum Event {
    Terminated,
    Timer(u64),
    Answer(u64, bool),
    Focused,
    ReloadFailed,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Wait(Duration, u64),
    Reload,
    Ask(u64),
}

impl Recovery {
    pub fn stop(&mut self) {
        self.stopped = true;
        self.windows.clear();
    }

    pub fn closed(&mut self, label: &str) {
        self.windows.remove(label);
    }

    pub fn navigating(&mut self, label: &str) {
        if let Some(window) = self.windows.get_mut(label) {
            window.pending = Pending::None;
        }
    }

    pub fn waiting_for_focus(&self, label: &str) -> bool {
        self.windows.get(label).is_some_and(|window| matches!(window.pending, Pending::Hidden))
    }

    pub fn blurred(&mut self, label: &str) {
        // Dismissing the sheet can itself return focus. Don't ask again until
        // the person has actually left this window and returned.
        if let Some(window) = self.windows.get_mut(label)
            && matches!(window.pending, Pending::Later)
        {
            window.pending = Pending::Hidden;
        }
    }

    pub fn handle(&mut self, label: &str, event: Event, visible: bool) -> Option<Action> {
        if self.stopped {
            return None;
        }
        let window = if matches!(event, Event::Terminated) {
            self.windows.entry(label.to_owned()).or_default()
        } else {
            self.windows.get_mut(label)?
        };
        match (&window.pending, event) {
            (Pending::None, Event::Terminated) => {
                if let Some(&seconds) = [1, 5].get(window.attempts) {
                    window.attempts += 1;
                    self.next += 1;
                    window.pending = Pending::Timer(self.next);
                    return Some(Action::Wait(Duration::from_secs(seconds), self.next));
                }
            }
            (Pending::Timer(expected), Event::Timer(id)) if *expected == id => {
                window.pending = Pending::None;
                return Some(Action::Reload);
            }
            (Pending::Prompt(expected), Event::Answer(id, yes)) if *expected == id => {
                window.pending = if yes { Pending::None } else { Pending::Later };
                return yes.then_some(Action::Reload);
            }
            (Pending::Hidden, Event::Focused) | (Pending::None, Event::ReloadFailed) => {}
            _ => return None,
        }
        if !visible {
            window.pending = Pending::Hidden;
            return None;
        }
        self.next += 1;
        window.pending = Pending::Prompt(self.next);
        Some(Action::Ask(self.next))
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
