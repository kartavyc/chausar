//! Only the main server can outlive Quit. Extra servers belong to RunEvent::Exit.
use super::listener::{Listener, read};
use super::{Conn, Engine};
use crate::locale::decision::{self, Answer, Decision};
use serde_json::{Value, json};
use std::fs::{File, TryLockError};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

impl Engine {
    pub fn confirm_quit(&self, hindi: bool, ask: impl FnMut(Decision) -> Answer) -> bool {
        self.choose_quit(hindi, ask, Duration::from_secs(30))
    }

    fn choose_quit(&self, hindi: bool, mut ask: impl FnMut(Decision) -> Answer, wait: Duration) -> bool {
        // A retry must never follow a restart, even at the same address.
        let connection = self.connection();
        let launch = Listener::read(&self.home);
        match ask(decision::quit(hindi)) {
            Answer::Cancel => return false,
            Answer::First => self.disconnect(),
            Answer::Second => {
                // Let an in-flight start finish. Keep supervision paused through the
                // failure dialog, but leave recovery and the connection intact on Cancel.
                let _round = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
                self.stopping.store(true, Ordering::SeqCst);
                while !self.stop_confirmed(connection.as_ref(), launch.as_ref(), wait) {
                    match ask(decision::stop_failed(hindi)) {
                        Answer::Cancel => {
                            self.stopping.store(false, Ordering::SeqCst);
                            return false;
                        }
                        Answer::First => break,
                        Answer::Second => continue,
                    }
                }
                self.disconnect();
            }
        }
        true
    }

    // The CLI's general stop command can follow a changed home record and signal a PID.
    // Quit can only ask the reviewed private listener, never signal a detached process.
    fn stop_confirmed(
        &self,
        connection: Option<&Arc<Conn>>,
        launch: Option<&Listener>,
        wait: Duration,
    ) -> bool {
        let path = self.home.join("engine.lock");
        let no_record = || matches!(self.home.join("engine.json").try_exists(), Ok(false));
        match path.symlink_metadata() {
            Ok(info) if info.is_file() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return connection.is_none() && no_record(),
            _ => return false,
        }
        let Ok(lock) = File::options().write(true).open(path) else { return false };
        match lock.try_lock() {
            Ok(()) => return no_record(),
            Err(TryLockError::WouldBlock) => {}
            Err(_) => return false,
        }
        let (Some(conn), Some(server)) = (connection, launch) else { return false };
        let current = || {
            self.connection().is_some_and(|now| Arc::ptr_eq(&now, conn))
                && read(&self.home, "owner.token")
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .is_some_and(|token| token.trim() == conn.token)
                && matches!(lock.try_lock(), Err(TryLockError::WouldBlock))
        };
        if conn.pid == 0
            || conn.token.is_empty()
            || !server.matches(&self.home, conn.pid, &conn.version)
            || server.url != conn.url
            || Listener::read(&self.home).as_ref() != Some(server)
            || !current()
            || server.post(&conn.token, "/api/shutdown", json!({}), current) != Some(Value::Bool(true))
        {
            return false;
        }
        // The acknowledgement precedes draining jobs. The CLI holds this lock until
        // the database is closed or the process exits.
        let deadline = Instant::now() + wait;
        loop {
            match lock.try_lock() {
                Ok(()) => return true,
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(_) => return false,
            }
        }
    }
}

#[cfg(test)]
mod tests;
