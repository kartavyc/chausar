//! What leaves a browser (docs/design/money-in-the-browser.md).
//!
//! Chausar cannot know what a page will do when something on it is pressed, chosen, filled in or
//! only loaded, so it does not guess. Every request of a profile's browser passes here: of pages,
//! frames, popups and workers, whoever started them. Reading always goes. What could change
//! something goes or is held by *whose account may be open on that site* and *who has the tab*:
//!
//! - the owner has the tab: it goes;
//! - nobody can be signed in there and no agent put anything of anybody's in: it goes, because an
//!   order would have nothing to be paid with and nobody to be sent to;
//! - an agent typed or attached something there: it is held, and a yes to sending lets it go;
//! - the owner said the site is for work: it goes, but a form is held until its sending is agreed;
//! - the owner is signed in, or may be, and did not say so: money. It is held, and only a yes to
//!   `browser.pay` opens the door, for one act on one tab.
//!
//! Chrome does not ask about web sockets, it only tells of them. Where a site whose account may be open
//! has one, nothing is tried there: what could change something is asked about first (`ops::weigh`).
//! What is left open is in `docs/reviews/safety/README.md`, such as a site that changes something on a GET.

use crate::classify::Element;
use crate::hub::LiveTab;
use chausar_kernel::{Effect, Kernel, NewEvent, Result, rusqlite::params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A yes opens for one press and shuts when the page has come to rest: nothing new left for this long
/// (rule 4). The same request again is nothing new.
const QUIET: Duration = Duration::from_secs(3);
/// At the latest it shuts this long after the press.
const LONGEST: Duration = Duration::from_secs(15);
/// An agent's act may still be under way this long after it.
const RIPE: Duration = Duration::from_secs(30);
/// Every site.
pub const ALL: &str = "*";

/// What the owner said a site is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SiteFor")]
pub enum Use {
    Work,
    Money,
}

/// What a site is to agents, from the least to the most careful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SiteStanding")]
pub enum Standing {
    /// Nobody is signed in and nothing was put in.
    Open,
    /// The owner said it is for work.
    Work,
    /// An agent typed or attached something.
    Filled,
    /// Somebody may be signed in, and it is not said to be for work.
    Money,
}

/// One yes to one press, being carried out on one tab and the windows it opens (rule 4).
struct Door {
    /// The press it is for.
    press: String,
    opened: Instant,
    /// When it was opened, or something new last left by it.
    used: Instant,
    /// What left by it: the same again is nothing new.
    seen: HashSet<String>,
}

/// What a held request is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "HeldState")]
pub enum HeldState {
    /// Held, and held again whenever it is tried.
    Held,
    /// The owner let it go: the next try goes, once.
    LetGo,
    /// It went after the owner let it go.
    Gone,
    /// The owner dropped it: it is held whenever it is tried.
    Dropped,
}
impl HeldState {
    pub fn as_str(self) -> &'static str {
        match self {
            HeldState::Held => "held",
            HeldState::LetGo => "let_go",
            HeldState::Gone => "gone",
            HeldState::Dropped => "dropped",
        }
    }
    pub fn parse(s: &str) -> HeldState {
        match s {
            "let_go" => HeldState::LetGo,
            "gone" => HeldState::Gone,
            "dropped" => HeldState::Dropped,
            _ => HeldState::Held,
        }
    }
}

/// One request held back, with the press that caused it (rule 3). Only its shape and a line in words
/// are kept, never what it carried.
#[derive(Debug, Clone)]
pub struct Held {
    pub id: String,
    pub tab: Option<String>,
    pub site: String,
    pub what: String,
    pub shape: String,
    /// The press that caused it; empty for what the page sent by itself.
    pub press: String,
    /// That press in words, such as `Pressed "Milk every morning"`.
    pub pressed: String,
    pub agent: Option<String>,
    pub state: HeldState,
    pub at: Instant,
    /// Written to the database yet.
    saved: bool,
}

/// An agent's press: what caused what a page sends in the moments after it.
#[derive(Debug, Clone, Default)]
pub struct Press {
    pub id: String,
    /// In words, such as `Pressed "Milk every morning"`.
    pub what: String,
    pub agent: Option<String>,
    /// By the wall clock.
    pub at: i64,
}

#[derive(Default)]
struct Inner {
    /// Somebody may be signed in at any site.
    everywhere: bool,
    accounts: HashSet<String>,
    /// The sites this browser holds a cookie for, as last asked of Chrome.
    jar: HashSet<String>,
    filled: HashSet<String>,
    said: HashMap<String, Use>,
    /// By tab.
    doors: HashMap<String, Door>,
    /// By shape: everything ever held in this browser, as the database has it.
    held: HashMap<String, Held>,
    /// What was held lately, for the result of the act that caused it.
    lately: Vec<(Option<String>, String, String, Instant)>,
    /// The owner pressed something in this tab just now, by tab.
    owner_pressed: HashMap<String, Instant>,
    /// Tabs where a press of the owner's through Chausar is still under way.
    owner_busy: HashSet<String>,
    /// Tabs the owner took after an agent changed something on the page, and has not yet said what
    /// the agent changed is right: what they send is still the agent's (E7).
    unseen: HashSet<String>,
    /// When the owner last pressed in a tab through Chausar, in wall time.
    owner_wall: HashMap<String, i64>,
    /// When each tab last loaded a page: what its earlier page held is gone with that page.
    loaded: HashMap<String, Instant>,
    /// Tabs on a site for work whose page is about an order or a payment: held as signed in (rule 13).
    money_pages: HashSet<String>,
    /// Where each page that is being loaded was sent on from, by its network id.
    hops: Vec<(String, String)>,
    /// Sites with a web socket of their own.
    lines: HashSet<String>,
}

/// The gate of one profile's browser.
#[derive(Default)]
pub struct Gate {
    pub profile: String,
    pub workspace: String,
    inner: Mutex<Inner>,
}

/// One request that could change something.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// Where the page or worker that sends it comes from.
    pub from: String,
    /// The tab it belongs to and those it was opened from, with their addresses; empty for workers.
    pub tabs: Vec<(String, String)>,
    /// For a worker, which may serve any page: the addresses of all tabs agents have open.
    pub around: Vec<String>,
    /// The owner has one of those tabs, or for a worker any tab on its site.
    pub owner: bool,
    /// A page of its own: a form that was sent, or a page loaded again.
    pub document: bool,
    /// Only opens an address, but one that may order; `from` is then that address.
    pub opens: bool,
    pub hash: String,
    pub what: String,
    /// Where it goes (rule 2): judged as carefully as where it comes from.
    pub to: String,
    /// The agent's press that caused it, if one did lately.
    pub cause: Option<Press>,
}

/// The site an address belongs to: the part somebody registered.
pub fn base(url: &str) -> String {
    url::Url::parse(url).map(|u| chausar_net::seen::site(&u)).unwrap_or_default()
}
/// The host of an address as the owner sees it.
fn host(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_lowercase)).unwrap_or_default()
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// What was noted about the sites of a profile.
    pub fn load(k: &Kernel, workspace: &str, profile: &str) -> Result<Arc<Gate>> {
        let g = Gate { profile: profile.into(), workspace: workspace.into(), ..Default::default() };
        g.refresh(k)?;
        Ok(Arc::new(g))
    }

    pub fn refresh(&self, k: &Kernel) -> Result<()> {
        let held: Vec<Held> = k.db().read(|c| {
            let mut q = c.prepare(
                "SELECT id, tab_id, site, what, shape, press, pressed, agent_id, state FROM browser_held WHERE profile_id=?",
            )?;
            let rows = q.query_map([&self.profile], |r| {
                Ok(Held {
                    id: r.get(0)?,
                    tab: r.get(1)?,
                    site: r.get(2)?,
                    what: r.get(3)?,
                    shape: r.get(4)?,
                    press: r.get(5)?,
                    pressed: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                    agent: r.get(7)?,
                    state: HeldState::parse(&r.get::<_, String>(8)?),
                    at: Instant::now(),
                    saved: true,
                })
            })?;
            Ok(rows.collect::<chausar_kernel::rusqlite::Result<_>>()?)
        })?;
        self.lock().held = held.into_iter().map(|h| (h.shape.clone(), h)).collect();
        type Row = (String, bool, bool, Option<String>);
        let (rows, window): (Vec<Row>, bool) = k.db().read(|c| {
            let mut q = c.prepare(
                "SELECT site, account_at IS NOT NULL, typed_at IS NOT NULL, use FROM browser_sites WHERE profile_id=?",
            )?;
            let rows = q
                .query_map([&self.profile], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<chausar_kernel::rusqlite::Result<_>>()?;
            // In a window the owner can sign in without Chausar seeing it, and a profile they made
            // is there to hold sign-ins.
            let window = c
                .query_row(
                    "SELECT headless=0 OR kind='named' FROM browser_profiles WHERE id=?",
                    [&self.profile],
                    |r| r.get(0),
                )
                .unwrap_or(true);
            Ok((rows, window))
        })?;
        let mut i = self.lock();
        i.everywhere = window || rows.iter().any(|r| r.0 == ALL && r.1);
        i.accounts = rows.iter().filter(|r| r.1).map(|r| r.0.clone()).collect();
        i.filled = rows.iter().filter(|r| r.2).map(|r| r.0.clone()).collect();
        i.said = rows
            .into_iter()
            .filter_map(|r| {
                let u = match r.3.as_deref()? {
                    "work" => Use::Work,
                    _ => Use::Money,
                };
                Some((r.0, u))
            })
            .collect();
        Ok(())
    }

    /// What the site of an address is to agents.
    pub fn standing(&self, url: &str) -> Standing {
        self.lock().standing(url)
    }

    /// Note that somebody may be signed in at this site.
    pub fn account(&self, k: &Kernel, url: &str) -> Result<()> {
        let site = base(url);
        if site.is_empty() || !self.lock().accounts.insert(site.clone()) {
            return Ok(());
        }
        self.note(k, &site, "account_at")
    }

    /// The owner clicked or typed in this browser: from now on it counts as signed in at every site,
    /// until it is made empty again (rule 1). Nothing is worked out site by site.
    pub fn used_by_owner(&self, k: &Kernel) -> Result<()> {
        if std::mem::replace(&mut self.lock().everywhere, true) && self.knows_all() {
            return Ok(());
        }
        self.lock().accounts.insert(ALL.into());
        self.note(k, ALL, "account_at")
    }
    fn knows_all(&self) -> bool {
        self.lock().accounts.contains(ALL)
    }
    /// Whether the whole browser counts as signed in.
    pub fn signed_in_everywhere(&self) -> bool {
        self.lock().everywhere
    }
    /// The sites Chrome holds a cookie for now.
    pub fn jar(&self, sites: HashSet<String>) {
        self.lock().jar = sites;
    }

    /// A page is being loaded in the first of these tabs. One sign-in can open several sites: while
    /// the owner has the tab, every site it passes is taken to be one of them; and a site that is
    /// handed a ticket by one where somebody is signed in has signed them in too, whoever is looking.
    /// So has a site whose window shows a page of such a one and can hear from it.
    pub fn passes(&self, k: &Kernel, p: &Value, chain: &[Arc<LiveTab>], new: &Opened) -> Result<()> {
        let url = p["request"]["url"].as_str().unwrap_or("");
        if p["resourceType"] != "Document" || !url.starts_with("http") {
            return Ok(());
        }
        let id = p["networkId"].as_str().unwrap_or("").to_string();
        let mut before: Vec<String> = chain.first().map(|t| t.address()).into_iter().collect();
        {
            let mut i = self.lock();
            if let Some(n) = i.hops.iter().rposition(|h| h.0 == id) {
                before.push(i.hops.remove(n).1);
            }
            if i.hops.len() >= 200 {
                i.hops.remove(0);
            }
            i.hops.push((id, url.to_string()));
        }
        let headers = p["request"]["headers"].as_object();
        let referer = headers.and_then(|h| h.iter().find(|(k, _)| k.eq_ignore_ascii_case("referer")));
        before.extend(referer.and_then(|(_, v)| v.as_str()).map(str::to_string));
        let frame = p["frameId"].as_str().unwrap_or("");
        let hears = match (chain, new) {
            ([t, opener, ..], _) if t.target == frame && t.heard.load(Ordering::SeqCst) => Some(opener),
            ([opener, ..], Some((_, true))) if !opener.has_frame(frame) => Some(opener),
            _ => None,
        };
        if let Some(o) = hears.map(|o| o.address())
            && self.signed_in(url, &o)
        {
            self.account(k, &o)?;
        }
        // An address that hands a sign-in over signs in its site, whoever opened it. What the owner only
        // reads signs in nothing (20); their click does, everywhere (`used_by_owner`).
        let fragment = p["request"]["urlFragment"].as_str().unwrap_or("");
        let _ = before;
        if carries_a_ticket(&format!("{url}{fragment}")) { self.account(k, url) } else { Ok(()) }
    }

    /// A page or worker of this site uses a web socket. One to another site is that one's business: a
    /// chat window in the corner of a shop does not order there.
    pub fn line(&self, of: &str, to: Option<&str>) {
        let site = base(of.trim_start_matches("blob:"));
        if !site.is_empty() && to.is_none_or(|to| base(to) == site) {
            self.lock().lines.insert(site);
        }
    }
    /// Whether what a page of this site sends could leave by a web socket, where nothing holds it.
    pub fn has_line(&self, url: &str) -> bool {
        self.lock().lines.contains(&base(url))
    }

    /// Whether somebody may be signed in at `at`, a site other than `here`.
    fn signed_in(&self, at: &str, here: &str) -> bool {
        base(at) != base(here) && matches!(self.standing(at), Standing::Work | Standing::Money)
    }

    /// Whether it was noted already.
    pub fn knows(&self, url: &str) -> bool {
        self.lock().accounts.contains(&base(url))
    }

    /// Note that an agent put something of somebody's in at this site, before it is put there.
    pub fn filled(&self, k: &Kernel, url: &str) -> Result<()> {
        let site = base(url);
        if site.is_empty() || !self.lock().filled.insert(site.clone()) {
            return Ok(());
        }
        self.note(k, &site, "typed_at")
    }

    fn note(&self, k: &Kernel, site: &str, column: &str) -> Result<()> {
        k.db().write(|tx| {
            tx.execute(
                &format!(
                    "INSERT INTO browser_sites(profile_id,workspace_id,site,{column},updated_at) VALUES(?1,?2,?3,?4,?4)
                     ON CONFLICT(profile_id,site) DO UPDATE SET {column}=coalesce({column},?4), updated_at=?4"
                ),
                params![self.profile, self.workspace, site, tx.now],
            )?;
            // The screen says what the site is to agents from now on.
            let data = json!({ "site": site });
            tx.emit(NewEvent::new(&self.workspace, "browser_profiles", "updated", &self.profile, data))?;
            Ok(())
        })
    }

    /// The owner agreed to one press on this tab: what it causes, and what the page sends by itself
    /// meanwhile, leaves until the page rests (rule 4).
    pub fn open(&self, tab: &str, press: &str) {
        let now = Instant::now();
        let door = Door { press: press.into(), opened: now, used: now, seen: HashSet::new() };
        self.lock().doors.insert(tab.into(), door);
    }

    /// An agent did something in one of these tabs: no yes before it covers what follows, in any tab
    /// of the family.
    pub fn shut(&self, family: &[String]) {
        let mut i = self.lock();
        i.doors.retain(|t, _| !family.contains(t));
        i.owner_busy.retain(|t| !family.contains(t));
    }

    /// Whether a yes is still being carried out in any of these tabs.
    pub fn open_in(&self, family: &[String]) -> bool {
        let mut i = self.lock();
        i.expire(Instant::now());
        i.doors.keys().any(|t| family.contains(t))
    }

    /// The owner pressed something in this tab: what it sends while the page comes to rest is theirs,
    /// unless an agent's press caused it before.
    /// A tab is loading a new page: what the page before it tried can no longer be tried by it.
    pub fn loaded(&self, tab: &str) {
        let mut i = self.lock();
        i.loaded.insert(tab.into(), Instant::now());
        i.money_pages.remove(tab);
    }
    /// Whether the page in a tab is about an order or a payment, as read when an agent acts on it.
    pub fn about_money(&self, tab: &str, yes: bool) {
        let mut i = self.lock();
        if yes {
            i.money_pages.insert(tab.into());
        } else {
            i.money_pages.remove(tab);
        }
    }
    /// The owner took a tab where an agent changed the page: until they say that is right, what the
    /// page sends (a tick of the agent's sent "at the next click") is judged as the agent's (E7).
    pub fn unseen(&self, tab: &str) {
        self.lock().unseen.insert(tab.into());
    }
    /// The owner has seen what the agent changed, or the page it was on is gone.
    pub fn seen(&self, tab: &str) {
        self.lock().unseen.remove(tab);
    }
    pub fn waits(&self, tab: &str) -> bool {
        self.lock().unseen.contains(tab)
    }
    pub fn owner_pressed(&self, tab: &str) {
        self.lock().owner_pressed.insert(tab.into(), Instant::now());
    }
    pub fn owner_pressing(&self, tab: &str) -> bool {
        self.lock().owner_pressing(tab)
    }
    /// When a tab last loaded a page, in wall time.
    pub fn loaded_at(&self, tab: &str) -> Option<i64> {
        let i = self.lock();
        i.loaded.get(tab).map(|l| crate::hub::wall() - l.elapsed().as_millis() as i64)
    }
    /// Whether a press of the owner's through Chausar is under way in a tab, or just ended.
    /// Not once an agent acted in the tab since the owner's press began.
    pub fn owner_busy_in(&self, t: &LiveTab) -> bool {
        let i = self.lock();
        let since = i.owner_wall.get(&t.id).copied().unwrap_or(i64::MIN);
        (i.owner_busy.contains(&t.id) || i.owner_pressed.get(&t.id).is_some_and(|p| p.elapsed() < QUIET))
            && t.acted.load(Ordering::SeqCst) < since
    }
    /// A press of the owner's through Chausar starts or ends in a tab.
    pub fn owner_busy(&self, tab: &str, busy: bool) {
        let mut i = self.lock();
        i.owner_pressed.insert(tab.into(), Instant::now());
        if busy {
            i.owner_wall.insert(tab.into(), crate::hub::wall());
            i.owner_busy.insert(tab.into());
        } else {
            i.owner_busy.remove(tab);
        }
    }

    /// What was held for this tab since `from`, in words.
    pub fn held_since(&self, tab: &str, url: &str, from: Instant) -> Vec<String> {
        let site = base(url);
        let mut out: Vec<String> = Vec::new();
        for h in self.lock().lately.iter().filter(|h| h.3 >= from) {
            let ours = h.0.as_deref().map_or(h.1 == site, |t| t == tab);
            if ours && !h.2.is_empty() && !out.contains(&h.2) {
                out.push(h.2.clone());
            }
        }
        out.truncate(10);
        out
    }

    /// Whether this request leaves. What is held is remembered, and written down by `save`.
    pub fn lets(&self, a: &Ask) -> bool {
        self.lock().lets(a)
    }

    /// Write down what was held since last time.
    pub fn save(&self, k: &Kernel) -> Result<()> {
        let new: Vec<Held> = {
            let mut i = self.lock();
            let mut out = vec![];
            for h in i.held.values_mut().filter(|h| !h.saved) {
                h.saved = true;
                out.push(h.clone());
            }
            out
        };
        if new.is_empty() {
            return Ok(());
        }
        k.db().write(|tx| {
            for h in &new {
                tx.execute(
                    "INSERT INTO browser_held(id,workspace_id,profile_id,tab_id,site,what,shape,press,pressed,agent_id,state,tries,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,1,?12,?12)
                     ON CONFLICT(profile_id,shape) DO UPDATE SET tries=tries+1, state=?11, updated_at=?12",
                    params![h.id, self.workspace, self.profile, h.tab, h.site, h.what, h.shape, h.press, h.pressed, h.agent, h.state.as_str(), tx.now],
                )?;
            }
            tx.emit(NewEvent::new(&self.workspace, "browser_held", "held", &self.profile, json!({"count": new.len()})))?;
            Ok(())
        })
    }

    /// The owner answered for a held request: let it go once, or drop it.
    pub fn answered(&self, shape: &str, state: HeldState) {
        if let Some(h) = self.lock().held.get_mut(shape) {
            h.state = state;
        }
    }
}

impl Inner {
    fn standing(&self, url: &str) -> Standing {
        let (h, b) = (host(url), base(url));
        // What the owner said counts for exactly that host and what is under it; the nearest wins.
        let said = self
            .said
            .iter()
            .filter(|(s, _)| h == **s || h.ends_with(&format!(".{s}")))
            .max_by_key(|(s, _)| s.len());
        match said {
            Some((_, Use::Work)) => Standing::Work,
            Some((_, Use::Money)) => Standing::Money,
            None if self.everywhere || self.accounts.contains(&b) => Standing::Money,
            None if self.filled.contains(&b) => Standing::Filled,
            None => Standing::Open,
        }
    }

    fn owner_pressing(&self, tab: &str) -> bool {
        self.owner_busy.contains(tab) || self.owner_pressed.get(tab).is_some_and(|t| t.elapsed() < QUIET)
    }

    fn expire(&mut self, now: Instant) {
        self.doors
            .retain(|_, d| now.duration_since(d.used) < QUIET && now.duration_since(d.opened) < LONGEST);
    }

    fn lets(&mut self, a: &Ask) -> bool {
        let now = Instant::now();
        self.expire(now);
        let site = base(&a.from);
        // Held before: what an agent's press caused is let go by nothing but the owner's answer, also
        // in the owner's own tab (rule 3).
        // Held on a page its tab has left since: a request of the same shape now is the new page's.
        // So is one the owner causes by pressing in that tab themselves after it was held.
        let left = |h: &Held| {
            h.tab.as_ref().is_some_and(|t| {
                a.tabs.iter().any(|x| &x.0 == t) && self.loaded.get(t).is_some_and(|l| *l > h.at)
            }) || h.tab.as_ref().is_some_and(|t| !a.tabs.iter().any(|x| &x.0 == t))
                // Held in another tab: a yes to a press here lets go what this page sends.
                && a.tabs.iter().any(|x| self.doors.contains_key(&x.0))
                || a.owner
                    && a.tabs.first().is_some_and(|t| {
                        h.tab.as_ref() == Some(&t.0)
                            && self.owner_pressed.get(&t.0).is_some_and(|p| *p > h.at)
                            && self.owner_pressing(&t.0)
                    })
        };
        let known = self.held.get(&a.hash).filter(|h| !left(h)).map(|h| (h.state, h.press.clone()));
        match known {
            Some((HeldState::LetGo, _)) => {
                let h = self.held.get_mut(&a.hash).expect("known");
                h.state = HeldState::Gone;
                h.saved = false;
                return true;
            }
            Some((HeldState::Held | HeldState::Dropped, press)) if !press.is_empty() => {
                let door = a.tabs.iter().find_map(|t| self.doors.get(&t.0));
                if door.is_none_or(|d| d.press != press) {
                    return self.hold(a, now);
                }
            }
            _ => {}
        }
        if a.owner {
            return true;
        }
        // Workers get no opening (rule 5); a page's own requests go past its worker.
        // An opening is for the site the press was on, and for a frame of another site talking to
        // itself; not for a third site that page sends to (E4).
        let door = a.tabs.iter().find(|t| self.doors.contains_key(&t.0)).map(|t| t.0.clone());
        let to = base(&a.to);
        let near = a.opens
            || a.to.is_empty()
            || to == site
            || a.tabs.first().is_some_and(|t| base(&t.1) == to)
            || self.standing(&a.to) == Standing::Open;
        if let Some(tab) = door.filter(|_| near) {
            let d = self.doors.get_mut(&tab).expect("found");
            if d.seen.insert(a.hash.clone()) {
                d.used = now;
            }
            return true;
        }
        // The most careful of where it comes from and the pages around it.
        let own = (!a.from.is_empty()).then(|| self.standing(&a.from));
        let worst = if a.opens || a.tabs.is_empty() && own == Some(Standing::Work) {
            own
        } else {
            let pages = a.tabs.iter().map(|t| &t.1).chain(&a.around);
            pages.map(|u| self.standing(u)).chain(own).max()
        };
        // A page about an order at a site for work is held as if signed in (rule 13).
        let worst = match worst {
            Some(Standing::Work) if a.tabs.iter().any(|t| self.money_pages.contains(&t.0)) => {
                Some(Standing::Money)
            }
            w => w,
        };
        // Where it goes counts too (rule 2). A work page may send to a place this browser holds no
        // cookie for: nobody is signed in there.
        let to = (!a.to.is_empty() && !a.opens).then(|| self.standing(&a.to));
        let to = match to {
            Some(t)
                if worst == Some(Standing::Work)
                    && t > Standing::Work
                    && base(&a.to) != site
                    && !self.jar.contains(&base(&a.to)) =>
            {
                Some(Standing::Open)
            }
            t => t,
        };
        let worst = worst.max(to);
        let goes = match worst {
            Some(Standing::Open) => true,
            Some(Standing::Work) => a.opens || !a.document,
            Some(Standing::Filled | Standing::Money) => false,
            // Nothing is known about it at all.
            None => !self.everywhere && self.accounts.is_empty() && self.filled.is_empty(),
        };
        if goes { true } else { self.hold(a, now) }
    }

    fn hold(&mut self, a: &Ask, now: Instant) -> bool {
        let tab = a.tabs.first().map(|t| t.0.clone());
        let site = base(&a.to);
        self.lately.retain(|h| now.duration_since(h.3) < Duration::from_secs(600));
        if self.lately.len() >= 500 {
            self.lately.remove(0);
        }
        self.lately.push((tab.clone(), base(&a.from), a.what.clone(), now));
        let cause = a.cause.clone().unwrap_or_default();
        match self.held.get_mut(&a.hash) {
            Some(h) => {
                if h.state == HeldState::Gone {
                    h.state = HeldState::Held;
                }
                h.saved = false;
            }
            None => {
                self.held.insert(
                    a.hash.clone(),
                    Held {
                        id: format!("bheld_{}", uuid::Uuid::new_v4().simple()),
                        tab,
                        site,
                        what: if a.what.is_empty() {
                            format!("send to {}", host(&a.to))
                        } else {
                            a.what.clone()
                        },
                        shape: a.hash.clone(),
                        press: cause.id,
                        pressed: cause.what,
                        agent: cause.agent,
                        state: HeldState::Held,
                        at: now,
                        saved: false,
                    },
                );
            }
        }
        false
    }
}

/// Have Chrome ask about every request of the whole browser. This is on from before the first page
/// until the browser is closed.
pub async fn watch(cdp: &Arc<dyn crate::cdp::Cdp>) -> Result<()> {
    // Every kind: an address that orders is looked at for pictures and frames too (rule 10).
    let mut patterns = vec![json!({"urlPattern": "*", "requestStage": "Request"})];
    // Pages and worker scripts are looked at once more as they come back, for rule 6.
    for kind in ["Document", "Script", "Other"] {
        patterns.push(json!({"urlPattern": "*", "resourceType": kind, "requestStage": "Response"}));
    }
    cdp.call(None, "Fetch.enable", json!({ "patterns": patterns })).await.map(|_| ())
}

/// What Chrome is told about one request, and the site the owner used it on.
pub struct Answer {
    pub method: &'static str,
    pub params: Value,
    pub owner_on: Option<String>,
}

/// A window that was just opened: by which target, and whether it can tell that one something.
pub type Opened = Option<(String, bool)>;

/// The tab a frame is in, then the tabs that opened it. Chrome waits with the first page of a new
/// window for an answer, so that one is not a tab yet, and the list begins with who opened it.
pub fn chain(tabs: &[Arc<LiveTab>], frame: &str, new: &Opened) -> Vec<Arc<LiveTab>> {
    let mut out: Vec<Arc<LiveTab>> = Vec::new();
    let by = new.as_ref().map(|n| n.0.as_str());
    let mut next = tabs
        .iter()
        .find(|t| t.has_frame(frame))
        .or_else(|| by.and_then(|by| tabs.iter().find(|t| t.has_frame(by))));
    while let Some(t) = next {
        if out.len() >= 8 || out.iter().any(|c| c.id == t.id) {
            break;
        }
        out.push(t.clone());
        next = t.opener.as_ref().and_then(|o| tabs.iter().find(|x| x.id == *o));
    }
    out
}
/// Whether the owner has the first of these tabs: it is in their hands, or it was opened from one
/// that is and no agent did anything on it since.
pub fn owners(chain: &[Arc<LiveTab>]) -> bool {
    for t in chain {
        if t.with_owner() {
            return true;
        }
        if t.acted.load(Ordering::SeqCst) != 0 {
            return false;
        }
    }
    false
}

/// Whether it matters who sends a request: it can change something, or it opens an address that may
/// order, whatever kind of request it is (rule 10).
pub fn matters(p: &Value, _tab: bool) -> bool {
    changes(p) || address_orders(p["request"]["url"].as_str().unwrap_or(""))
}

/// Whether a request goes to a site other than the one of the page that sends it.
pub fn elsewhere(p: &Value) -> bool {
    let h = p["request"]["headers"].as_object();
    let origin = h.and_then(|h| {
        h.iter().find(|(k, _)| k.eq_ignore_ascii_case("origin") || k.eq_ignore_ascii_case("referer"))
    });
    let from = origin.and_then(|(_, v)| v.as_str()).unwrap_or("");
    !from.is_empty() && base(from) != base(p["request"]["url"].as_str().unwrap_or(""))
}

/// Whether a request can change something.
pub fn changes(p: &Value) -> bool {
    !matches!(
        p["request"]["method"].as_str().unwrap_or("").to_uppercase().as_str(),
        "GET" | "HEAD" | "OPTIONS"
    )
}

/// The answer to Chrome about one request.
pub fn answer(g: &Gate, tabs: &[Arc<LiveTab>], p: &Value, new: &Opened) -> Answer {
    let id = &p["requestId"];
    let go =
        |owner_on| Answer { method: "Fetch.continueRequest", params: json!({ "requestId": id }), owner_on };
    let r = &p["request"];
    let method = r["method"].as_str().unwrap_or("").to_uppercase();
    let frame = p["frameId"].as_str().unwrap_or("");
    if !matters(p, new.is_some() || tabs.iter().any(|t| t.target == frame)) {
        return go(None);
    }
    let opens = !changes(p);
    let url = r["url"].as_str().unwrap_or("");
    let kind = p["resourceType"].as_str().unwrap_or("");
    let header = |n: &str| {
        let h = r["headers"].as_object()?;
        h.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).and_then(|(_, v)| v.as_str()).map(str::to_string)
    };
    let from = header("origin").filter(|o| o != "null").or_else(|| header("referer")).unwrap_or_default();
    let from = if opens { url.to_string() } else { from };
    let chain = chain(tabs, frame, new);
    let site = base(&from);
    // A worker's request is the owner's only where only the owner has the site open (rule 5). A tab
    // the owner took right after an agent's act is theirs only for what their own press causes (8).
    let owner = if chain.is_empty() {
        let there: Vec<_> = tabs.iter().filter(|t| base(&t.address()) == site).collect();
        // and only for what follows their own press, never what an agent set going there (E3).
        !there.is_empty()
            && there.iter().all(|t| t.with_owner() && ripe(t))
            && there.iter().any(|t| g.owner_pressing(&t.id))
    } else {
        // Where an agent ever acted, only what follows the owner's own press is theirs, never what
        // the page sends by itself while they look (E2).
        // A press of the owner's through Chausar in the tab is theirs, whoever held the tab before.
        owners(&chain)
            && (chain.iter().all(|t| t.acted.load(Ordering::SeqCst) == 0) || g.owner_pressing(&chain[0].id))
    };
    // What caused it: an agent's press on this tab or its openers in the moments before.
    // Later than that it is still that press's while the page it was made on is shown (E1).
    let now = crate::hub::wall();
    // A press of the owner's through Chausar in the tab is theirs, whoever held the tab before; it
    // goes, and says nothing of where they are signed in.
    let busy = !owner && chain.first().is_some_and(|t| g.owner_busy_in(t));
    // Not before the owner has seen what an agent changed on the page, whatever press it follows.
    let waits = chain.first().is_some_and(|t| g.waits(&t.id));
    let busy = busy && !waits;
    let owner = (owner || busy) && !waits;
    if !owner && (!opens || address_orders(url)) && chain.iter().any(|t| crate::checkout::private(t)) {
        return Answer {
            method: "Fetch.failRequest",
            params: json!({"requestId":id, "errorReason":"Aborted"}),
            owner_on: None,
        };
    }
    let cause = chain.iter().find_map(|t| {
        lock_press(t)
            .filter(|p| now - p.at < RIPE.as_millis() as i64 || g.loaded_at(&t.id).is_none_or(|l| l < p.at))
    });
    let body = r["postData"].as_str().unwrap_or("");
    let a = Ask {
        tabs: chain.iter().map(|t| (t.id.clone(), t.address())).collect(),
        around: match chain.is_empty() {
            true => tabs.iter().filter(|t| !t.with_owner()).map(|t| t.address()).collect(),
            false => vec![],
        },
        owner,
        // A form keeps asking for a page when the site's own worker passes it on, and is then no
        // longer called a document.
        document: kind == "Document" || header("accept").is_some_and(|a| a.contains("text/html")),
        hash: shape(&method, url, body),
        // A beacon only counts visitors: held like the rest, and not worth a word.
        opens,
        what: if kind == "Ping" { String::new() } else { format!("{method} {}", crate::ops::site(url)) },
        to: url.to_string(),
        cause,
        from,
    };
    if g.lets(&a) {
        return go((a.owner && !busy).then_some(a.from));
    }
    // A held request fails; it is not answered with a made-up 403, after which some pages sign the
    // owner out (rule 8). The page stays as it is.
    Answer {
        method: "Fetch.failRequest",
        params: json!({"requestId": id, "errorReason": "Aborted"}),
        owner_on: None,
    }
}

/// What a page or a worker script says it may connect to, when an agent has it in a signed-in
/// browser: only http and https, so that Chrome itself refuses a live line (rule 6, finding 12). Tried
/// in Chrome 159: this stops `WebSocket` and `WebSocketStream` from the page, its frames, a worker
/// made from a blob and a worker script that carries it. It does not stop WebRTC or WebTransport.
pub const NO_LINES: &str = "connect-src http: https: data: blob:";

/// Whether Chrome asks about a request as its answer comes back.
pub fn answered(p: &Value) -> bool {
    p.get("responseStatusCode").is_some() || p.get("responseErrorReason").is_some()
}

/// The answer to Chrome about what came back: a page or a worker script of an agent's in a signed-in
/// browser gets one more policy, everything else goes on as it is.
pub fn coming_back(g: &Gate, tabs: &[Arc<LiveTab>], p: &Value) -> Answer {
    let id = &p["requestId"];
    let plain =
        Answer { method: "Fetch.continueRequest", params: json!({ "requestId": id }), owner_on: None };
    let code = p["responseStatusCode"].as_i64().unwrap_or(0);
    if !g.signed_in_everywhere() || !(200..300).contains(&code) {
        return plain;
    }
    let frame = p["frameId"].as_str().unwrap_or("");
    let chain = chain(tabs, frame, &None);
    let site = base(p["request"]["url"].as_str().unwrap_or(""));
    // A worker's script: an agent has a tab on its site, or nobody does.
    let agents = if chain.is_empty() {
        let there: Vec<_> = tabs.iter().filter(|t| base(&t.address()) == site).collect();
        there.is_empty() || there.iter().any(|t| !t.with_owner())
    } else {
        !owners(&chain)
    };
    // A site for work is the owner's choice to let agents send there; its pages keep their lines.
    let page = chain
        .first()
        .map(|t| t.address())
        .unwrap_or_else(|| p["request"]["url"].as_str().unwrap_or("").into());
    if !agents || g.standing(&page) == Standing::Work {
        return plain;
    }
    let mut headers: Vec<Value> = p["responseHeaders"].as_array().cloned().unwrap_or_default();
    headers.push(json!({"name": "Content-Security-Policy", "value": NO_LINES}));
    Answer {
        method: "Fetch.continueResponse",
        params: json!({"requestId": id, "responseCode": code, "responseHeaders": headers}),
        owner_on: None,
    }
}

fn lock_press(t: &LiveTab) -> Option<Press> {
    t.pressed.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// A request with its numbers, times and random parts taken out, so that a later try of the same thing
/// is known again (rule 3).
pub fn shape(method: &str, url: &str, body: &str) -> String {
    let plain = |s: &str| {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| if w.chars().any(|c| c.is_ascii_digit()) || w.len() > 24 { "#" } else { w })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (path, keys) = match url::Url::parse(url) {
        Ok(u) => {
            let mut keys: Vec<String> = u.query_pairs().map(|(k, _)| k.to_string()).collect();
            keys.sort();
            (format!("{}{}", u.host_str().unwrap_or(""), u.path()), keys.join("&"))
        }
        Err(_) => (url.to_string(), String::new()),
    };
    hex::encode(Sha256::digest(format!("{method}\n{}\n{keys}\n{}", plain(&path), plain(body))))
}

/// Whether an address hands a sign-in over: something like a ticket anywhere in it (query, the part
/// after `#`, or the path), under any name but the marks advertisers put on links (rule 1).
fn carries_a_ticket(url: &str) -> bool {
    const ADS: &[&str] = &[
        "gclid",
        "fbclid",
        "msclkid",
        "yclid",
        "dclid",
        "gbraid",
        "wbraid",
        "mc_eid",
        "mc_cid",
        "_ga",
        "_gl",
        "igshid",
        "ttclid",
        "twclid",
        "li_fat_id",
        "srsltid",
    ];
    // Letters and digits mixed, long enough not to be a word or a number someone chose.
    let ticket = |v: &str| {
        let v = v.trim();
        let mixed = v.chars().any(|c| c.is_ascii_lowercase()) && v.chars().any(|c| c.is_ascii_uppercase());
        v.chars().count() >= 8
            && (v.chars().any(|c| c.is_ascii_digit()) || mixed)
            && v.chars().any(|c| c.is_ascii_alphabetic())
            && !v.contains(' ')
    };
    let Ok(u) = url::Url::parse(url) else { return false };
    let named = |k: &str| {
        let k = k.to_lowercase();
        !k.starts_with("utm_") && !ADS.contains(&k.as_str())
    };
    let pairs = |q: &str| {
        url::form_urlencoded::parse(q.as_bytes())
            .any(|(k, v)| named(&k) && (ticket(&v) || carries_a_ticket(&v)))
    };
    u.query().is_some_and(pairs)
        || u.fragment().is_some_and(|f| pairs(f) || ticket(f))
        || u.path_segments().into_iter().flatten().any(|s| s.len() >= 16 && ticket(s))
}

/// Whether the owner's taking a tab frees it at once, or only their first click: what an agent
/// started a moment ago is not theirs.
pub fn ripe(t: &LiveTab) -> bool {
    let at = t.acted.load(Ordering::SeqCst);
    at == 0 || crate::hub::wall() - at > RIPE.as_millis() as i64
}

/// What an agent types that could name or reach somebody, or be a message: everything but a search,
/// a choice or a number in a field that says it is one.
pub fn tells(e: Option<&Element>, text: &str) -> bool {
    let Some(e) = e else { return true };
    let digits = text.chars().filter(|c| c.is_numeric()).count();
    if text.trim().is_empty() {
        return false;
    }
    let short = text.chars().count() <= 60 && !text.contains(['@', '\n']) && digits < 8;
    let plain = e.search || chausar_intent::has(&crate::classify::called(e), LOOKING).is_some();
    !(short && plain && e.tag == "input")
}

/// What a field for looking is called.
const LOOKING: &[&str] = &[
    "search",
    "find",
    "filter",
    "query",
    "keyword",
    "keywords",
    "from",
    "to",
    "where",
    "city",
    "town",
    "area",
    "locality",
    "location",
    "destination",
    "origin",
    "pin code",
    "pincode",
    "postcode",
    "zip",
    "postal",
    "brand",
    "model",
    "category",
    "colour",
    "color",
    "size",
    "min",
    "max",
    "minimum",
    "maximum",
    "price",
    "budget",
    "quantity",
    "qty",
    "date",
    "check in",
    "check out",
    "departure",
    "return",
    "guests",
    "rooms",
    "nights",
    "adults",
    "children",
    "skills",
    "job title",
    "salary",
    "experience",
    "year",
    "month",
    "खोजें",
    "शहर",
    "कीमत",
    "मात्रा",
];

/// Words on a link that go on with something rather than to somewhere.
const GOES_ON: &[&str] = &[
    "continue",
    "confirm",
    "proceed",
    "done",
    "complete",
    "finish",
    "accept",
    "agree",
    "yes",
    "ok",
    "okay",
    "place",
    "book",
    "reserve",
    "activate",
    "start",
    "submit",
    "again",
    "reorder",
    "जारी रखें",
    "आगे बढ़ें",
    "पुष्टि करें",
    "स्वीकार करें",
    "हाँ",
    "weiter",
    "bestätigen",
    "continuer",
    "confirmer",
    "continuar",
    "confirmar",
    "continua",
    "conferma",
];
/// Parts of an address that take an order.
const ORDERS: &[&str] = &[
    "order",
    "reorder",
    "pay",
    "buy",
    "purchase",
    "confirm",
    "charge",
    "subscribe",
    "placeorder",
    "complete",
    "submit",
    "transfer",
    "donate",
    "proceed",
];

/// Whether opening this address may itself place an order: a site that does so breaks the rules of
/// the web, so this is the only guess left, and it only ever asks more. A harmless word beside it
/// clears nothing, and words run together are seen (rule 10).
pub fn address_orders(url: &str) -> bool {
    // "/%6Frder" is "/order" to the shop (E6).
    let url = &unescape(url);
    let rest = url.split("://").nth(1).and_then(|r| r.split_once('/')).map_or("", |x| x.1).to_lowercase();
    let rest = rest.split('#').next().unwrap_or("");
    let parts: Vec<&str> = rest.split(['/', '?', '&', '=']).collect();
    const JOINED: &[&str] = &[
        "order",
        "pay",
        "buy",
        "purchase",
        "checkout",
        "subscribe",
        "renew",
        "extend",
        "1click",
        "oneclick",
    ];
    parts.iter().enumerate().any(|(n, part)| {
        // `/order/7` shows an order that was placed.
        let shows = *part == "order"
            && parts.get(n + 1).is_some_and(|id| id.chars().any(|c| c.is_ascii_digit()))
            && n + 2 == parts.len();
        let words: Vec<&str> = part.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let orders = words.iter().any(|w| {
            ORDERS.contains(w)
                || (*w != "orders"
                    && *w != "checkout"
                    && *w != "payments"
                    && JOINED.iter().any(|j| w.len() > j.len() && w.starts_with(j))
                    || (w.len() > 5 && w.ends_with("order")))
                || JOINED[6..].contains(w)
        });
        !shows && orders
    })
}
pub fn link_orders(e: &Element) -> bool {
    chausar_intent::has(&e.text, GOES_ON).is_some() || address_orders(&e.href)
}
/// The same for a form that only asks for a page, when its button is pressed or Enter in a field.
pub fn form_orders(e: &Element) -> bool {
    let label = if e.editable { &e.submit_text } else { &e.text };
    !e.search && (chausar_intent::has(label, GOES_ON).is_some() || address_orders(&e.form_action))
}

/// What a page that takes an order, a payment or a daily budget says about itself. Only for a page
/// on a site for work, or one an agent filled in, where sending may be allowed in advance: there a
/// "Send" beside this is asked about as paying, each time.
const ORDERING: &[&str] = &[
    "place order",
    "your order",
    "order summary",
    "order total",
    "order details",
    "total payable",
    "amount payable",
    "to pay",
    "you pay",
    "pay now",
    "payable",
    "subtotal",
    "sub total",
    "grand total",
    "total amount",
    "checkout",
    "your cart",
    "your basket",
    "your bag",
    "shopping cart",
    "cash on delivery",
    "delivery address",
    "savings",
    "current account",
    "account balance",
    "available balance",
    "upi",
    "saved card",
    "card ending",
    "entry fee",
    "registration fee",
    "joining fee",
    "free trial",
    "daily budget",
    "campaign budget",
    "buy now",
    "shares",
    "wallet balance",
    "कुल राशि",
    "भुगतान",
    "ऑर्डर",
    "बचत खाता",
    "gesamtbetrag",
    "warenkorb",
    "panier",
    "carrito",
    "carrinho",
];
/// What is paid again and again, unless it is a wage.
const RATES: &[&str] = &["a month", "per month", "a year", "per year", "a day", "per day", "a week"];
const WAGES: &[&str] =
    &["salary", "salaries", "ctc", "stipend", "compensation", "wage", "wages", "pay scale", "lpa", "वेतन"];
fn money(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '$' | '£' | '¥' | '¢') || ('\u{20a0}'..='\u{20cf}').contains(&c))
        || chausar_intent::has(text, &["rs", "rs.", "inr", "usd", "eur", "gbp", "aed", "rupees", "रुपये"])
            .is_some()
}
/// Whether a page speaks of money at all: a currency, or a word about paying.
pub fn speaks_of_money(text: &str) -> bool {
    money(text)
        || chausar_intent::has(text, &["pay", "payment", "price", "total", "checkout", "भुगतान"]).is_some()
}

/// `label` is what is on the control, `text` the page.
pub fn about_an_order(label: &str, text: &str) -> bool {
    let has = |t: &str, w: &[&str]| chausar_intent::has(t, w).is_some();
    money(text)
        && (has(label, &["order", "payment", "ऑर्डर"])
            || has(text, ORDERING)
            || (!has(text, WAGES) && has(text, RATES))
            || text.lines().any(|l| money(l) && has(l, &["total", "amount"]) && !has(l, WAGES)))
}

/// The operation that asks for an act on a site.
pub fn op_for(s: Standing, effect: Effect) -> &'static str {
    match (s, effect) {
        (Standing::Money, _) | (_, Effect::Spend) => "browser.pay",
        (_, Effect::Publish) => "browser.publish",
        _ => "browser.send",
    }
}

/// An address with its `%XX` written out, twice over, as a server may read it.
fn unescape(url: &str) -> String {
    let once = |s: &str| {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if b[i] == b'%'
                && i + 2 < b.len()
                && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
            {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    once(&once(url))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(accounts: &[&str], filled: &[&str], said: &[(&str, Use)]) -> Gate {
        let g = Gate::default();
        {
            let mut i = g.lock();
            i.accounts = accounts.iter().map(|s| s.to_string()).collect();
            i.filled = filled.iter().map(|s| s.to_string()).collect();
            i.said = said.iter().map(|(s, u)| (s.to_string(), *u)).collect();
        }
        g
    }
    fn ask(from: &str, tabs: &[(&str, &str)], hash: &str) -> Ask {
        Ask {
            from: from.into(),
            tabs: tabs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            hash: hash.into(),
            what: "POST x".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_site_stands_by_its_account_and_by_what_the_owner_said() {
        let g = gate(
            &["shop.in", "google.com"],
            &["portal.in"],
            &[("mail.google.com", Use::Work), ("crm.test", Use::Work), ("pay.crm.test", Use::Money)],
        );
        for (url, want) in [
            ("https://www.shop.in/cart", Standing::Money),
            ("https://pay.shop.in/", Standing::Money),
            ("https://mail.google.com/mail", Standing::Work),
            ("https://ads.google.com/", Standing::Money),
            ("https://crm.test/", Standing::Work),
            ("https://eu.crm.test/", Standing::Work),
            ("https://pay.crm.test/", Standing::Money),
            ("https://notcrm.test/", Standing::Open),
            ("https://www.portal.in/apply", Standing::Filled),
            ("https://else.test/", Standing::Open),
        ] {
            assert_eq!(g.standing(url), want, "{url}");
        }
        g.lock().everywhere = true;
        assert_eq!(g.standing("https://else.test/"), Standing::Money);
        assert_eq!(g.standing("https://crm.test/"), Standing::Work);
    }

    #[test]
    fn the_most_careful_page_around_a_request_decides() {
        let g = gate(&["shop.in"], &[], &[("crm.test", Use::Work)]);
        let shop = ("t1", "https://www.shop.in/cart");
        // The shop, its worker, a payment frame in it, and a window it opened.
        assert!(!g.lets(&ask("https://www.shop.in", &[shop], "a")));
        assert!(!g.lets(&ask("https://www.shop.in", &[], "a")));
        // A worker of the payment frame, and one of a site for work beside it.
        // (Once held, the same request stays held until the owner answers, so each asks anew.)
        let beside = |from: &str, h: &str| Ask { around: vec![shop.1.into()], ..ask(from, &[], h) };
        assert!(!g.lets(&beside("https://api.payments.test", "w")));
        assert!(g.lets(&beside("https://crm.test", "w2")));
        assert!(!g.lets(&ask("https://api.payments.test", &[shop], "b")));
        assert!(!g.lets(&ask(
            "https://api.payments.test",
            &[("t2", "https://api.payments.test/"), shop],
            "c"
        )));
        // Elsewhere, and at work, where only a form is held.
        assert!(g.lets(&ask("https://else.test", &[("t3", "https://else.test/")], "d")));
        let work = ("t4", "https://crm.test/a");
        assert!(g.lets(&ask("https://crm.test", &[work], "e")));
        assert!(!g.lets(&Ask { document: true, ..ask("https://crm.test", &[work], "f") }));
        assert!(!g.lets(&ask("https://www.shop.in", &[work], "g")));
        // The owner.
        assert!(g.lets(&Ask { owner: true, ..ask("https://www.shop.in", &[shop], "h") }));
        // An address that may order, opened from anywhere.
        let opens = |url: &str, h: &str| Ask { opens: true, ..ask(url, &[work], h) };
        assert!(
            !g.lets(&opens("https://shop.in/order/confirm", "o"))
                && g.lets(&opens("https://crm.test/order/confirm", "o2"))
        );
        assert!(g.lets(&opens("https://else.test/order/confirm", "o3")));
        // One that says nothing about itself.
        assert!(!g.lets(&ask("", &[], "i")));
        assert!(gate(&[], &[], &[]).lets(&ask("", &[], "i")));
    }

    fn by(press: &str) -> Option<Press> {
        Some(Press { id: press.into(), what: format!("Pressed {press}"), ..Default::default() })
    }

    #[test]
    fn a_yes_is_for_one_press_and_what_another_press_caused_stays_held() {
        let g = gate(&["shop.in"], &[], &[]);
        let (t1, t2) = (("t1", "https://shop.in/cart"), ("t2", "https://shop.in/cart"));
        // The agent ticks a box; what it causes is held, with that press.
        assert!(!g.lets(&Ask { cause: by("milk"), ..ask("https://shop.in", &[t1], "milk") }));
        g.open("t1", "bill");
        assert!(!g.lets(&ask("https://shop.in", &[t2], "order")), "another tab");
        assert!(g.lets(&ask("https://shop.in", &[t1], "bill")));
        assert!(g.lets(&ask("https://shop.in", &[t1], "bill")), "the same again, as the page needs (17)");
        assert!(!g.lets(&ask("https://shop.in", &[t1], "milk")), "what the other press caused (4)");
        assert!(!g.lets(&ask("https://shop.in", &[], "order")), "workers get no opening (5)");
        assert!(g.lets(&ask("https://bank.test", &[("t3", "https://bank.test"), t1], "code")), "its window");
        // An agent's act in the family shuts it (6, 13).
        g.shut(&["t3".into(), "t1".into()]);
        assert!(!g.lets(&ask("https://shop.in", &[t1], "more")));
        // The owner's tab does not let go what the agent's press caused (8).
        assert!(!g.lets(&Ask { owner: true, ..ask("https://shop.in", &[t2], "milk") }));
        assert!(g.lets(&Ask { owner: true, ..ask("https://shop.in", &[t2], "mine") }));
        // Unless the owner lets it go: once.
        let shape = "milk".to_string();
        g.answered(&shape, HeldState::LetGo);
        assert!(g.lets(&ask("https://shop.in", &[t1], "milk")));
        assert!(!g.lets(&ask("https://shop.in", &[t1], "milk")));
        let from = Instant::now();
        assert!(!g.lets(&ask("https://shop.in", &[t1], "w")));
        assert_eq!(g.held_since("t1", "https://shop.in/cart", from), ["POST x"]);
        assert!(g.held_since("t9", "https://else.test/", from).is_empty());
    }

    #[test]
    fn an_opening_shuts_when_the_page_rests() {
        let g = gate(&["shop.in"], &[], &[]);
        let t1 = ("t1", "https://shop.in/cart");
        g.open("t1", "p");
        assert!(g.lets(&ask("https://shop.in", &[t1], "a")));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(g.lets(&ask("https://shop.in", &[t1], "a")), "the same again");
        std::thread::sleep(Duration::from_millis(1700));
        assert!(!g.lets(&ask("https://shop.in", &[t1], "b")), "rested: nothing new for three seconds");
    }

    #[test]
    fn the_same_request_has_the_same_shape() {
        assert_eq!(
            shape(
                "POST",
                "https://s.in/cart/add?t=1734420000&id=77",
                "{\"ts\":1734420000,\"n\":\"a8f3k2m9q7\"}"
            ),
            shape(
                "POST",
                "https://s.in/cart/add?id=78&t=1734420999",
                "{\"ts\":1734420999,\"n\":\"b1c2d3e4f5\"}"
            ),
        );
        assert_ne!(
            shape("POST", "https://s.in/got/session", "x"),
            shape("POST", "https://s.in/got/order", "x")
        );
    }

    #[test]
    fn a_sign_in_handed_on_is_one() {
        for u in [
            "https://office.test/cb?code=0.AXoA12345",
            "https://a.test/?id_token=eyJhbGciOi",
            "https://a.test/?sso_ticket=ST-123456",
            "https://a.test/in?magic=k2m9q7x1a8f3z5",
            "https://a.test/in#access_token=eyJhbGciOi12345",
            "https://a.test/in?jwt=eyJhbGciOi12345",
            "https://a.test/in/eyJhbGciOiJIUzI1NiJ9xq7",
            "https://a.test/go?to=https%3A%2F%2Fb.test%2Fin%3Fx%3Dk2m9q7x1a8",
        ] {
            assert!(carries_a_ticket(u), "{u}");
        }
        for u in [
            "https://a.test/?q=code",
            "https://a.test/?code=IN",
            "https://a.test/page?utm_source=google_search",
            "https://a.test/page?gclid=Cj0KCQiA1234567890",
            "https://a.test/sofas/oak-sofa-three-seater",
        ] {
            assert!(!carries_a_ticket(u), "{u}");
        }
    }

    #[test]
    fn what_is_put_in_that_tells_of_somebody() {
        let f = |names: &str, tag: &str| Element {
            tag: tag.into(),
            names: names.into(),
            editable: true,
            ..Default::default()
        };
        for (names, tag, text) in [
            ("Email", "input", "asha@x.test"),
            ("Name", "input", "Asha"),
            ("", "input", "Asha"),
            ("Message", "textarea", "Hello"),
            ("From", "input", "asha@x.test"),
            ("Search", "input", "98765 43210"),
            ("Search", "div", "oak"),
        ] {
            assert!(tells(Some(&f(names, tag)), text), "{names} {text}");
        }
        for (names, text) in [("From city", "Pune"), ("Deliver to pincode", "411001"), ("maxPrice", "20000")]
        {
            assert!(!tells(Some(&f(names, "input")), text), "{names}");
        }
        assert!(tells(None, "x"));
    }

    #[test]
    fn addresses_and_pages_that_order() {
        for u in ["https://s.test/order/new", "https://s.test/api/buy?x=1", "https://s.test/place-order"] {
            assert!(address_orders(u), "{u}");
        }
        for u in [
            "https://s.test/orders",
            "https://s.test/order/OD-77",
            "https://s.test/checkout",
            "https://s.test/oak-sofa",
            "https://pay.test/",
        ] {
            assert!(!address_orders(u), "{u}");
        }
        for t in
            ["To Ravi, ₹5,000 from Savings 4411", "Your order ₹20,000", "Entry fee Rs 2000", "₹500 a day"]
        {
            assert!(about_an_order("Send", t), "{t}");
        }
        assert!(about_an_order("Send order", "Sofa, ₹20,000"));
        for t in [
            "Salary ₹12,00,000",
            "Salary ₹40,000 a month\nSubmit application",
            "Total CTC ₹12,00,000 a year",
            "Send message",
            "Order by date",
            "Hello Ravi, see you at 5",
        ] {
            assert!(!about_an_order("Send", t), "{t}");
        }
    }
}
