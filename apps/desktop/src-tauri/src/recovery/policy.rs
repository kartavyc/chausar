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
    Watching(u64),
    Checking(u64),
    Timer(u64),
    Hidden,
    Prompt(u64),
    Later,
}

#[derive(Clone, Copy)]
pub enum Event {
    Terminated,
    Check(u64),
    Healthy(u64),
    Timeout(u64),
    Timer(u64),
    Answer(u64, bool),
    Focused,
    ReloadFailed,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Wait(Duration, u64),
    Probe(u64),
    Monitor(u64),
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

    // Registered at webview creation, on navigation and before requesting a
    // reload. Neither a successful navigate() nor a load event proves a paint.
    pub fn watch(&mut self, label: &str) -> Option<u64> {
        if self.stopped {
            return None;
        }
        self.next += 1;
        self.windows.entry(label.to_owned()).or_default().pending = Pending::Watching(self.next);
        Some(self.next)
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
        let event = match (&window.pending, event) {
            (Pending::Checking(expected), Event::Timeout(id)) if *expected == id => {
                if !visible {
                    self.next += 1;
                    window.pending = Pending::Watching(self.next);
                    return Some(Action::Monitor(self.next));
                }
                Event::Terminated
            }
            (_, event) => event,
        };
        match (&window.pending, event) {
            (Pending::Watching(expected), Event::Check(id)) if *expected == id => {
                // Background webviews may have script execution suspended.
                if !visible {
                    return Some(Action::Monitor(id));
                }
                window.pending = Pending::Checking(id);
                return Some(Action::Probe(id));
            }
            (Pending::Checking(expected), Event::Healthy(id)) if *expected == id => {
                // Only macOS reports process termination. Elsewhere, continue
                // checking the visible renderer after its first paint.
                if !cfg!(target_os = "macos") {
                    self.next += 1;
                    window.pending = Pending::Watching(self.next);
                    return Some(Action::Monitor(self.next));
                }
                window.pending = Pending::None;
                return None;
            }
            (Pending::None | Pending::Watching(_) | Pending::Checking(_), Event::Terminated) => {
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
            (Pending::Hidden, Event::Focused)
            | (Pending::None | Pending::Watching(_), Event::ReloadFailed) => {}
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
