//! All captions expire even when nobody is watching. Replay IDs carry no meeting words.
use super::super::transcript::{MeetingCaptions, MeetingLine, MeetingTranscript, empty_live};
use super::Scope;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

const CAPTION_TTL: Duration = Duration::from_secs(60);
// A delivery can arrive early and still be valid for the full two-sided skew window.
const REPLAY_TTL: Duration = Duration::from_secs(2 * super::webhook::CLOCK_SKEW + 1);
const MAX_REPLAY: usize = 32_768;
const MAX_VISITS: usize = 32;
const MAX_LINES: usize = 80;
const MAX_BYTES: usize = 48 * 1024;

#[derive(Default)]
pub(super) struct Buffer {
    visits: HashMap<Scope, Window>,
    replay: HashSet<[u8; 32]>,
    replay_expiry: VecDeque<(Instant, [u8; 32])>,
}

#[derive(Default)]
struct Window {
    events: VecDeque<(Instant, Caption)>,
    truncated: bool,
}

pub(super) struct Caption {
    pub recording: String,
    pub transcript: String,
    pub speaker: i64,
    pub name: Option<String>,
    pub milliseconds: u64,
    pub text: String,
}

impl Caption {
    fn bytes(&self) -> usize {
        self.text.len() + self.name.as_ref().map_or(0, String::len)
    }

    fn same_line(&self, other: &Self) -> bool {
        self.recording == other.recording
            && self.transcript == other.transcript
            && self.speaker == other.speaker
            && self.milliseconds == other.milliseconds
            && self.text == other.text
    }
}

impl Buffer {
    pub fn expire(&mut self, now: Instant) {
        while self.replay_expiry.front().is_some_and(|&(until, _)| until <= now) {
            if let Some((_, id)) = self.replay_expiry.pop_front() {
                self.replay.remove(&id);
            }
        }
        self.visits.retain(|_, window| {
            let before = window.events.len();
            window.events.retain(|(until, _)| *until > now);
            window.truncated |= window.events.len() < before;
            !window.events.is_empty()
        });
    }

    pub fn insert(&mut self, scope: Scope, id: [u8; 32], caption: Caption, now: Instant) -> bool {
        self.expire(now);
        if self.replay.contains(&id) {
            return true;
        }
        if self.replay.len() == MAX_REPLAY
            || self.visits.len() == MAX_VISITS && !self.visits.contains_key(&scope)
        {
            return false;
        }
        self.replay.insert(id);
        self.replay_expiry.push_back((now + REPLAY_TTL, id));
        let window = self.visits.entry(scope).or_default();
        if window.events.iter().any(|(_, event)| event.same_line(&caption)) {
            return true;
        }
        window.events.push_back((now + CAPTION_TTL, caption));
        let mut bytes: usize = window.events.iter().map(|(_, event)| event.bytes()).sum();
        while window.events.len() > MAX_LINES || bytes > MAX_BYTES {
            if let Some((_, first)) = window.events.pop_front() {
                bytes -= first.bytes();
                window.truncated = true;
            }
        }
        true
    }

    pub fn remove(&mut self, scope: &Scope) {
        self.visits.remove(scope);
    }

    pub fn discard(&mut self, receipt: &str) {
        self.visits.retain(|scope, _| scope.receipt != receipt);
    }

    pub fn snapshot(&mut self, scope: &Scope, now: Instant) -> MeetingTranscript {
        self.expire(now);
        let Some(window) = self.visits.get(scope) else { return empty_live(MeetingCaptions::Pending) };
        let mut recordings = HashMap::new();
        let mut lines: Vec<_> = window
            .events
            .iter()
            .map(|(_, event)| {
                let next = recordings.len() + 1;
                let recording = *recordings.entry((&event.recording, &event.transcript)).or_insert(next);
                MeetingLine {
                    recording,
                    participant_id: event.speaker,
                    name: event.name.clone(),
                    seconds: Some(event.milliseconds / 1000),
                    text: event.text.clone(),
                    ask: None,
                    milliseconds: Some(event.milliseconds),
                }
            })
            .collect();
        lines.sort_by_key(|line| (line.recording, line.milliseconds));
        MeetingTranscript { lines, incomplete: window.truncated, live: Some(MeetingCaptions::Ready) }
    }
}
