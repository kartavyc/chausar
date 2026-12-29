use super::*;
use crate::connection::{self, ConnectionEvent, ConnectionMachine};
use chausar_kernel::{Kernel, Role, Secret, rusqlite::params, testkit};

mod preview;

const HEADER: &str = "Message-ID: <plans@example.test>\r\n\r\n";
const FIRST: &[u8] = b"%PDF-1.4\nfirst\n%%EOF";
const SECOND: &[u8] = b"%PDF-1.4\nsecond\n%%EOF";
const META: &str = "UID FETCH 9 (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)]<0.8193> BODYSTRUCTURE)";

fn source() -> Source {
    Source {
        folder: Some("Orders/Plans".into()),
        validity: 81,
        uid: 9,
        item: organize::Item { id: "msg_fixture".into(), rfc: "<plans@example.test>".into(), subject: None },
    }
}

fn structure() -> String {
    let pdf = |bytes| {
        let size = STANDARD.encode(bytes).len();
        format!(
            "(\"application\" \"pdf\" NIL NIL NIL \"base64\" {size} NIL (\"attachment\" (\"filename\" \"plan.pdf\")) NIL)"
        )
    };
    format!("((\"text\" \"plain\" NIL NIL NIL \"7bit\" 1 1){}{} \"mixed\")", pdf(FIRST), pdf(SECOND))
}

fn metadata(uid: u32, header: &str) -> String {
    format!(
        "* 3 FETCH (BODY[HEADER.FIELDS (MESSAGE-ID)]<0> {{{}}}\r\n{header} BODYSTRUCTURE {} FLAGS () UID {uid})\r\n",
        header.len(),
        structure()
    )
}

fn mailbox(validity: u32) -> (String, String) {
    ("EXAMINE \"Orders/Plans\"".into(), format!("* OK [UIDVALIDITY {validity}] selected\r\n"))
}

fn scripted(responses: Vec<(String, String)>) -> (Imap, tokio::task::JoinHandle<()>) {
    let (near, far) = tokio::io::duplex(4096);
    let server = tokio::spawn(async move {
        let mut far = BufReader::new(far);
        for (expected, reply) in responses {
            let mut line = String::new();
            far.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').expect("a requested IMAP command");
            assert_eq!(command, expected);
            far.get_mut().write_all(format!("{reply}{tag} OK done\r\n").as_bytes()).await.unwrap();
        }
        let mut extra = String::new();
        assert_eq!(far.read_line(&mut extra).await.unwrap(), 0, "unexpected command {extra}");
    });
    (Imap { l: Line { s: BufReader::new(Box::new(near)) }, n: 0 }, server)
}

#[tokio::test]
async fn duplicate_pdf_names_select_the_second_exact_mime_section() {
    let encoded = STANDARD.encode(SECOND);
    let response = format!("* 3 FETCH (FLAGS () BODY[3]<0> {{{}}}\r\n{encoded} UID 9)\r\n", encoded.len());
    let (mut m, server) = scripted(vec![
        mailbox(81),
        (META.into(), metadata(9, HEADER)),
        (format!("UID FETCH 9 (UID FLAGS BODY.PEEK[3]<0.{}>)", encoded.len() + 1), response),
    ]);
    let tree = inspect(&mut m, &source()).await.unwrap();
    let parts = tree.attachment_leaves();
    assert_eq!(
        parts.iter().map(|p| (p.path.as_str(), p.metadata().name)).collect::<Vec<_>>(),
        [("2", "plan.pdf".to_string()), ("3", "plan.pdf".to_string())]
    );
    let picked = read_part(&mut m, 9, parts[1]).await.unwrap();
    assert_eq!(picked, SECOND);
    assert_ne!(picked, FIRST);
    drop(m);
    server.await.unwrap();
}

#[tokio::test]
async fn metadata_lookup_never_asks_for_attachment_bytes_and_rejects_mismatches() {
    for (responses, valid) in [
        (vec![mailbox(81), (META.into(), metadata(9, HEADER))], true),
        (vec![mailbox(82)], false),
        (vec![mailbox(81), (META.into(), metadata(10, HEADER))], false),
        (vec![mailbox(81), (META.into(), metadata(9, "Message-ID: <other@example.test>\r\n\r\n"))], false),
        (vec![mailbox(81), (META.into(), metadata(9, &format!("{HEADER}{HEADER}")))], false),
        (
            vec![mailbox(81), (META.into(), metadata(9, HEADER).replace("FLAGS ()", "FLAGS (\\Deleted)"))],
            false,
        ),
    ] {
        let (mut m, server) = scripted(responses);
        assert_eq!(inspect(&mut m, &source()).await.is_ok(), valid);
        drop(m);
        server.await.unwrap();
    }
}

#[tokio::test]
async fn partial_replies_wrong_sections_deleted_flags_and_oversized_literals_are_refused() {
    let tree = match structure::answer(format!("* 1 FETCH (BODYSTRUCTURE {})\r\n", structure()).as_bytes()) {
        structure::Answer::Row(row) => Part::read(row.unique("BODYSTRUCTURE").unwrap()),
        other => panic!("{other:?}"),
    };
    let part = tree.attachment_leaves()[1];
    let encoded = STANDARD.encode(SECOND);
    for (section, origin, flags, announced, bytes) in [
        ("2", "<0>", "", encoded.len(), encoded.as_str()),
        ("3", "<1>", "", encoded.len(), encoded.as_str()),
        ("3", "", "", encoded.len(), encoded.as_str()),
        ("3", "<0>", "\\Deleted", encoded.len(), encoded.as_str()),
        ("3", "<0>", "", encoded.len() - 1, &encoded[1..]),
        ("3", "<0>", "", 1_000_000_000, ""),
    ] {
        let (mut m, server) = scripted(vec![(
            format!("UID FETCH 9 (UID FLAGS BODY.PEEK[3]<0.{}>)", encoded.len() + 1),
            format!(
                "* 3 FETCH (UID 9 FLAGS ({flags}) BODY[{section}]{origin} {{{announced}}}\r\n{bytes})\r\n"
            ),
        )]);
        assert!(read_part(&mut m, 9, part).await.is_err());
        drop(m);
        server.await.unwrap();
    }
}

fn account(k: &Kernel, ws: &str, address: &str) -> connection::Connection {
    let config =
        json!({"address": address, "imap_host": "imap.example.test", "smtp_host": "smtp.example.test"});
    configured(k, ws, address, config)
}

fn configured(k: &Kernel, ws: &str, address: &str, config: Value) -> connection::Connection {
    k.db()
        .write(|tx| {
            let row =
                connection::create(tx, ws, "mail", address, crate::manifest::SignInKind::Password, &config)?;
            tx.advance::<ConnectionMachine>(&row.id, ConnectionEvent::Start, None)?;
            let row = connection::get(tx, ws, &row.id)?;
            let identity = Identity {
                id: address.into(),
                name: address.into(),
                email: Some(address.into()),
                handle: None,
            };
            let row = connection::ready(tx, &row, &identity, None)?;
            tx.execute("DELETE FROM jobs WHERE kind='connect.poll'", [])?;
            k.vault().put(tx, &connection::secret_name(&row.id, "password"), &Secret::new("fixture"))?;
            Ok(row)
        })
        .unwrap()
}

#[tokio::test]
async fn filed_source_rejects_other_workspace_thread_login_rotated_secret_and_revoked_account() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let row = account(&k, &ws, "desk@example.test");
    let other = account(&k, &ws, "other@example.test");
    let key = folders::source_key(&email::binding(&row), "Orders/Plans");
    let msg = k
        .db()
        .write(|tx| {
            let item = Inbound {
                from: "sender@example.test".into(),
                text: "Plans".into(),
                thread: "<plans@example.test>".into(),
                external_id: format!("folder:{key}:81:9"),
                meta: json!({ "message_id": "<plans@example.test>", "folder_ids": ["Orders/Plans"] }),
                attachments: vec![crate::connector::Attachment {
                    name: "plan.pdf".into(),
                    mime: "application/pdf".into(),
                    size: 24,
                    reference: None,
                }],
                ..Default::default()
            };
            let filed = crate::inbox::ingest::file_poll(tx, &row, &[item])?;
            crate::inbox::message(tx, &ws, &filed.new_messages[0])
        })
        .unwrap();
    let request = AttachmentMessage { thread_id: msg.thread_id.clone(), message_id: msg.id.clone() };
    let input = json!({"thread_id": msg.thread_id, "message_id": msg.id});
    let viewer = k.ctx(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }, Some(&ws));
    assert_eq!(viewer.call("inbox.mail_attachments", input).await.unwrap_err().code, Code::Denied);
    assert!(Target::load(&k.ctx(Actor::Owner, Some("elsewhere")), &request).is_err());
    assert!(
        Target::load(&owner, &AttachmentMessage { thread_id: "wrong".into(), message_id: msg.id }).is_err()
    );
    let target = Target::load(&owner, &request).unwrap();
    assert_eq!(target.source.folder.as_deref(), Some("Orders/Plans"));
    let secret = connection::secret_name(&row.id, "password");
    k.db().write(|tx| k.vault().put(tx, &secret, &Secret::new("changed fixture"))).unwrap();
    assert!(target.recheck().is_err());
    let refreshed = Target::load(&owner, &request).unwrap();
    let tree = match structure::answer(format!("* 1 FETCH (BODYSTRUCTURE {})\r\n", structure()).as_bytes()) {
        structure::Answer::Row(row) => Part::read(row.unique("BODYSTRUCTURE").unwrap()),
        other => panic!("{other:?}"),
    };
    let parts = tree.attachment_leaves();
    assert_ne!(target.offer(parts[1]).reference, refreshed.offer(parts[1]).reference);
    assert_ne!(refreshed.offer(parts[0]).reference, refreshed.offer(parts[1]).reference);
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE inbox_threads SET connection_id=? WHERE id=?",
                params![other.id, request.thread_id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(Target::load(&owner, &request).is_err());
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE inbox_threads SET connection_id=? WHERE id=?",
                params![row.id, request.thread_id],
            )?;
            tx.advance::<ConnectionMachine>(&row.id, ConnectionEvent::Expire, None)?;
            Ok(())
        })
        .unwrap();
    assert!(refreshed.recheck().is_err());
    assert!(Target::load(&owner, &request).is_err());
    k.shutdown().await;
}

#[test]
fn filenames_cannot_supply_paths_or_spoof_extensions_with_bidi_controls() {
    assert_eq!(file_name("../../foo\\r\u{202e}.pdf"), "_.._foo_r_.pdf");
    assert_eq!(file_name(".CON.pdf. "), "_CON.pdf");
    assert_eq!(file_name(" . "), "attachment");
}
