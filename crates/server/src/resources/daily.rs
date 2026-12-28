//! Local machine history. Only counts and whole percentages survive a check.
//! Never put this in generic settings, workspace exports or the support draft.
use super::Resources;
use chausar_kernel::{Actor, Ctx, Result, people::nothing_here};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Mutex;

const DAY: i64 = 86_400_000;
const DAYS: usize = 7;
const FILE: &str = "resource-days.json";
const MAX_BYTES: u64 = 4096;
static STORE: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceDay {
    /// UTC midnight in Unix milliseconds, newest day first.
    day: i64,
    checks: u32,
    /// Highest observed percentage for each metric, absent if never measured.
    cpu_percent: Option<u8>,
    memory_percent: Option<u8>,
    disk_percent: Option<u8>,
}

fn used(used: u64, total: u64) -> Option<u8> {
    (total > 0 && used <= total)
        .then(|| ((100 * u128::from(used) + u128::from(total / 2)) / u128::from(total)) as u8)
}

impl ResourceDay {
    fn observe(&mut self, r: &Resources, cpu_ready: bool) {
        self.checks = self.checks.saturating_add(1);
        if cpu_ready && r.cpus > 0 && (0.0..=100.0).contains(&r.cpu_percent) {
            self.cpu_percent = self.cpu_percent.max(Some(r.cpu_percent.round() as u8));
        }
        self.memory_percent = self.memory_percent.max(used(r.memory_used, r.memory_total));
        if let Some(bytes) = r.disk_total.checked_sub(r.disk_free) {
            self.disk_percent = self.disk_percent.max(used(bytes, r.disk_total));
        }
    }

    fn valid(&self) -> bool {
        let values = [self.cpu_percent, self.memory_percent, self.disk_percent];
        values.into_iter().flatten().all(|p| p <= 100)
            && (self.checks != 0 || values.iter().all(Option::is_none))
    }
}

fn allowed(c: &Ctx) -> bool {
    c.actor == Actor::Owner
        && c.approval().is_none()
        && !c.is_local_script()
        && c.model_request().is_none()
        && c.desktop_question().is_none()
        && !c.cancel.is_cancelled()
        && match c.authenticated_device() {
            Some(id) => crate::devices::connections::current(&c.k, id, Some(&c.actor)).unwrap_or(false),
            None => !c.is_paired(),
        }
}

pub(super) fn report(
    c: &Ctx,
    include: bool,
    sample: impl FnOnce(&Path, bool) -> (Resources, bool),
) -> Result<Resources> {
    let owner = allowed(c);
    if include && !owner {
        return Err(nothing_here());
    }
    let home = c.k.home().root();
    let (mut report, cpu_ready) = sample(home, include);
    if !owner {
        return Ok(report);
    }
    let _guard = STORE.lock().unwrap_or_else(|p| p.into_inner());
    if !allowed(c) {
        return Err(nothing_here());
    }
    // An unavailable history must not break the existing live capacity check.
    let days = update(home, c.k.now(), &report, cpu_ready).ok();
    if include {
        if !allowed(c) {
            return Err(nothing_here());
        }
        report.daily = days;
    }
    Ok(report)
}

fn load(path: &Path) -> io::Result<Vec<ResourceDay>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
        Ok(m) if !m.is_file() => return Err(io::ErrorKind::InvalidData.into()),
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    // This is a disposable cache. Start fresh after a damaged or oversized file.
    if bytes.len() as u64 <= MAX_BYTES
        && let Ok(days) = serde_json::from_slice::<Vec<ResourceDay>>(&bytes)
        && days.len() <= DAYS
        && days.iter().all(ResourceDay::valid)
        && days.windows(2).all(|pair| pair[0].day > pair[1].day)
    {
        return Ok(days);
    }
    Ok(Vec::new())
}

fn update(home: &Path, now: i64, report: &Resources, cpu_ready: bool) -> io::Result<Vec<ResourceDay>> {
    let path = home.join(FILE);
    let old = load(&path)?;
    let today = now.div_euclid(DAY) * DAY;
    let mut days: Vec<_> = (0..DAYS)
        .map(|offset| {
            let day = today - offset as i64 * DAY;
            old.iter()
                .find(|row| row.day == day)
                .cloned()
                .unwrap_or(ResourceDay { day, ..Default::default() })
        })
        .collect();
    days[0].observe(report, cpu_ready);

    let bytes = serde_json::to_vec(&days)?;
    let tmp = home.join(format!(".resource-days-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let written = file.write_all(&bytes);
    drop(file);
    if let Err(e) = written.and_then(|()| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(tmp);
        return Err(e);
    }
    Ok(days)
}

#[cfg(test)]
mod tests;
