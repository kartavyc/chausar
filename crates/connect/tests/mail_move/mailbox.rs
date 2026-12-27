//! A small mailbox that really changes when told to MOVE, so that what the client concludes can be
//! compared with where the fictional messages ended up.
use super::*;
use std::collections::BTreeMap;

pub const VIEW: &str = "Everything";
pub const PLAIN: &str = "Filed orders";

#[derive(Clone, PartialEq)]
pub struct Mail {
    /// Which fictional order the Message-ID names.
    pub order: u32,
    pub size: u32,
}

pub fn order(order: u32) -> Mail {
    Mail { order, size: 100 + order }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum End {
    #[default]
    Done,
    /// A tagged NO after whatever was moved.
    Refused,
    /// The line drops after whatever was moved.
    Dropped,
    /// The answer arrives, then the line drops.
    DoneThenDropped,
}

#[derive(Default)]
pub struct Plays {
    /// Inbox UIDs MOVE takes to the destination.
    pub moves: Vec<u32>,
    /// Inbox UIDs copied to the destination but left in Inbox.
    pub copies: Vec<u32>,
    /// Inbox UIDs another client deletes, everywhere, as MOVE runs.
    pub deleted: Vec<u32>,
    pub mapping: bool,
    /// Unrelated untagged news around SEARCH answers.
    pub chatter: bool,
    pub end: End,
}

pub struct Mailbox {
    /// LIST attributes of the destination.
    attribute: &'static str,
    name: &'static str,
    pub inbox: BTreeMap<u32, Mail>,
    pub folder: BTreeMap<u32, Mail>,
    next: u32,
    plays: Plays,
}

impl Mailbox {
    pub fn new(name: &'static str, attribute: &'static str, plays: Plays) -> Self {
        Mailbox {
            attribute,
            name,
            inbox: [(9, order(9)), (10, order(10))].into(),
            folder: BTreeMap::new(),
            next: 91,
            plays,
        }
    }

    /// A view that already shows both Inbox messages.
    pub fn showing(mut self) -> Self {
        self.folder = [(41, order(9)), (42, order(10))].into();
        self
    }

    fn move_now(&mut self) -> Vec<(u32, u32)> {
        for uid in &self.plays.deleted {
            if let Some(gone) = self.inbox.remove(uid) {
                self.folder.retain(|_, mail| *mail != gone);
            }
        }
        let mut mapped = vec![];
        let takes = self.plays.moves.iter().map(|&uid| (uid, true));
        for (uid, leaves) in takes.chain(self.plays.copies.iter().map(|&uid| (uid, false))) {
            let Some(mail) = self.inbox.get(&uid).cloned() else { continue };
            let shown = (!self.attribute.is_empty())
                .then(|| self.folder.iter().find(|(_, m)| **m == mail).map(|(&id, _)| id))
                .flatten();
            let to = shown.unwrap_or_else(|| {
                self.folder.insert(self.next, mail);
                self.next += 1;
                self.next - 1
            });
            if leaves {
                self.inbox.remove(&uid);
            }
            mapped.push((uid, to));
        }
        mapped
    }
}

fn fetch(mail: &BTreeMap<u32, Mail>, cmd: &str) -> String {
    let uid = cmd.split_ascii_whitespace().nth(2).unwrap().parse::<u32>().unwrap();
    let Some(found) = mail.get(&uid) else { return String::new() };
    if cmd.ends_with("(UID RFC822.SIZE INTERNALDATE)") {
        return format!(
            "* 1 FETCH (UID {uid} RFC822.SIZE {} INTERNALDATE \"01-Dec-2026 10:00:00 +0000\")\r\n",
            found.size
        );
    }
    header(uid, found.order)
}

fn search(mail: &BTreeMap<u32, Mail>, cmd: &str) -> String {
    let ids = if let Some(set) = cmd.strip_prefix("UID SEARCH UID ") {
        set.split(',').map(|n| n.parse::<u32>().unwrap()).filter(|n| mail.contains_key(n)).collect::<Vec<_>>()
    } else {
        let found = |o: &Mail| cmd.ends_with(&format!("\"<item-{}@example.test>\"", o.order));
        mail.iter().filter(|(_, m)| found(m)).map(|(&id, _)| id).collect()
    };
    let ids = ids.iter().map(|id| format!(" {id}")).collect::<String>();
    format!("* SEARCH{ids}\r\n")
}

pub async fn serve(state: Mailbox) -> (u16, Arc<Mutex<Mailbox>>, Commands) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(Mutex::new(state));
    let log: Commands = Arc::default();
    let (shared, commands) = (state.clone(), log.clone());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (read, mut write) = stream.into_split();
            let mut input = BufReader::new(read).lines();
            write.write_all(b"* OK local test\r\n").await.unwrap();
            let mut inbox_open = false;
            while let Ok(Some(line)) = input.next_line().await {
                let (tag, cmd) = line.split_once(' ').unwrap();
                if !cmd.starts_with("LOGIN ") {
                    commands.lock().unwrap().push(cmd.into());
                }
                let mut drop_after = false;
                let reply = {
                    let mut b = shared.lock().unwrap();
                    let mut status = "OK done".to_string();
                    let body = if cmd.starts_with("LOGIN ") {
                        String::new()
                    } else if cmd == "CAPABILITY" {
                        "* CAPABILITY IMAP4rev1 MOVE UIDPLUS SPECIAL-USE\r\n".into()
                    } else if cmd == "SELECT INBOX" || cmd == "EXAMINE INBOX" {
                        inbox_open = true;
                        "* OK [UIDVALIDITY 7] current\r\n".into()
                    } else if cmd == format!("EXAMINE \"{}\"", b.name) {
                        inbox_open = false;
                        format!("* OK [UIDVALIDITY 8] current\r\n* OK [UIDNEXT {}] next\r\n", b.next)
                    } else if cmd == format!("LIST \"\" \"{}\"", b.name) {
                        format!("* LIST ({}) \"/\" \"{}\"\r\n", b.attribute, b.name)
                    } else if cmd.starts_with("UID FETCH ") {
                        fetch(if inbox_open { &b.inbox } else { &b.folder }, cmd)
                    } else if cmd.starts_with("UID SEARCH ") {
                        let found = search(if inbox_open { &b.inbox } else { &b.folder }, cmd);
                        if b.plays.chatter { format!("* 3 EXISTS\r\n{found}* 1 EXPUNGE\r\n") } else { found }
                    } else if cmd.starts_with("UID MOVE ") && inbox_open {
                        let mapped = b.move_now();
                        match b.plays.end {
                            End::Dropped => String::new(),
                            End::Refused => {
                                status = "NO some could not be moved".into();
                                String::new()
                            }
                            End::Done | End::DoneThenDropped if b.plays.mapping && !mapped.is_empty() => {
                                let (from, to): (Vec<_>, Vec<_>) =
                                    mapped.iter().map(|(a, z)| (a.to_string(), z.to_string())).unzip();
                                format!("* OK [COPYUID 8 {} {}] moved\r\n", from.join(","), to.join(","))
                            }
                            End::Done | End::DoneThenDropped => String::new(),
                        }
                    } else {
                        status = "BAD unexpected".into();
                        String::new()
                    };
                    let moving = cmd.starts_with("UID MOVE ");
                    if moving && b.plays.end == End::DoneThenDropped {
                        drop_after = true;
                    }
                    (!(moving && b.plays.end == End::Dropped)).then(|| format!("{body}{tag} {status}\r\n"))
                };
                let Some(reply) = reply else { break };
                if write.write_all(reply.as_bytes()).await.is_err() || drop_after {
                    break;
                }
            }
        }
    });
    (port, state, log)
}
