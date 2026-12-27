//! Reader-bound records have a narrower audience than their workspace or agent.

use super::{ids_in, nothing_here};
use crate::{Actor, Ctx, Event, Kernel, Result, Signal};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashSet;

/// Installed by the module that owns reader-bound records. Other IDs remain visible here.
pub struct ReaderAccess(pub fn(&Kernel, &Connection, &Actor, &str) -> Result<bool>);

impl Kernel {
    pub fn reader_can_see(&self, db: &Connection, actor: &Actor, id: &str) -> Result<bool> {
        self.ext::<ReaderAccess>().map_or(Ok(true), |rule| rule.0(self, db, actor, id))
    }

    pub(crate) fn reader_event(&self, actor: &Actor, event: &Event) -> bool {
        self.reader_feed(actor, &event.entity_id, &event.data)
    }

    pub(crate) fn reader_signal(&self, actor: &Actor, signal: &Signal) -> bool {
        self.reader_feed(actor, &signal.channel, &signal.data)
    }

    fn reader_feed(&self, actor: &Actor, id: &str, data: &Value) -> bool {
        if matches!(actor, Actor::System { .. }) || self.ext::<ReaderAccess>().is_none() {
            return true;
        }
        self.db()
            .read(|db| Ok(self.reader_can_see(db, actor, id)? && visible(self, db, actor, data)?))
            .unwrap_or(false)
    }
}

pub(crate) fn check(
    c: &Ctx,
    input: &Value,
) -> Result<Option<impl Fn(&Connection) -> Result<()> + Send + Sync + 'static + use<>>> {
    if matches!(c.actor, Actor::System { .. }) || c.k.ext::<ReaderAccess>().is_none() {
        return Ok(None);
    }
    let text = input.to_string();
    let ids: HashSet<String> = ids_in(&text).into_iter().map(str::to_owned).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let (k, actor) = (c.k.clone(), c.actor.clone());
    let check = move |db: &Connection| {
        for id in &ids {
            if !k.reader_can_see(db, &actor, id)? {
                return Err(nothing_here());
            }
        }
        Ok(())
    };
    c.read(&check)?;
    Ok(Some(check))
}

fn visible(k: &Kernel, db: &Connection, actor: &Actor, value: &Value) -> Result<bool> {
    let text = value.to_string();
    for id in ids_in(&text).into_iter().collect::<HashSet<_>>() {
        if !k.reader_can_see(db, actor, id)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn answer(c: &Ctx, mut value: Value) -> Result<Value> {
    if matches!(c.actor, Actor::System { .. }) || c.k.ext::<ReaderAccess>().is_none() {
        return Ok(value);
    }
    fn filter(k: &Kernel, db: &Connection, actor: &Actor, value: &mut Value) -> Result<()> {
        match value {
            Value::Array(items) => {
                let mut kept = Vec::with_capacity(items.len());
                for item in std::mem::take(items) {
                    if visible(k, db, actor, &item)? {
                        kept.push(item);
                    }
                }
                *items = kept;
            }
            Value::Object(fields) => {
                for value in fields.values_mut() {
                    filter(k, db, actor, value)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    c.read(|db| {
        filter(&c.k, db, &c.actor, &mut value)?;
        if !visible(&c.k, db, &c.actor, &value)? {
            return Err(nothing_here());
        }
        Ok(value)
    })
}
