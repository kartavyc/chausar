"""An independent mail editor. Only IMAP and MIME cross the test boundary."""

import hashlib
import imaplib
import json
import sys
from email import policy
from email.message import EmailMessage
from email.parser import BytesParser


def ok(result):
    status, rows = result
    if status != "OK":
        raise RuntimeError(status)
    return rows


def fetch(client, uid):
    rows = ok(client.uid("FETCH", uid, "(UID FLAGS BODY.PEEK[])"))
    meta, raw = rows[0]
    assert b"\\Draft" in imaplib.ParseFlags(meta)
    assert b"\\Deleted" not in imaplib.ParseFlags(meta)
    msg = BytesParser(policy=policy.default).parsebytes(raw)
    assert not any(part.defects for part in msg.walk())
    return raw, msg


def describe(client, uid):
    raw, msg = fetch(client, uid)
    return {
        "uid": uid.decode(),
        "digest": hashlib.sha256(raw).hexdigest(),
        "id": str(msg["Message-ID"]),
        "parent": str(msg["In-Reply-To"]),
        "references": str(msg["References"]),
        "sender": msg["From"].addresses[0].addr_spec,
        "to": [a.addr_spec for a in msg["To"].addresses],
        "cc": [a.addr_spec for a in msg["Cc"].addresses] if "Cc" in msg else [],
        "bcc": msg.get_all("Bcc", []),
        "subject": str(msg["Subject"]),
        "text": msg.get_body(("plain",)).get_content().rstrip("\r\n"),
        "files": [
            [part.get_filename(), part.get_payload(decode=True).decode()]
            for part in msg.iter_attachments()
        ],
    }


def edit(client, uid, folder):
    _, original = fetch(client, uid)
    updated = EmailMessage(policy=policy.SMTP)
    for name in ("From", "To", "Message-ID", "In-Reply-To", "References"):
        updated[name] = original[name]
    updated["Cc"] = "estimates@stationery.test"
    updated["Subject"] = "Re: Revised quantities"
    updated.set_content("Please check the revised rate.")
    updated.add_attachment(
        b"Revised price", maintype="text", subtype="plain", filename="Rates.txt"
    )
    ok(client.append(folder, r"(\Draft \Seen)", None, updated.as_bytes()))


port, address, password, action, target = json.load(sys.stdin)
with imaplib.IMAP4("127.0.0.1", port, timeout=5) as client:
    ok(client.login(address, password))
    (folder,) = (row.split(b' "/" ')[1] for row in ok(client.list()) if b"\\Drafts" in row)
    ok(client.select(folder))
    if action == "append":
        # A normal replacement has a window with two drafts sharing one Message-ID.
        edit(client, target, folder)
    elif action == "remove":
        ok(client.uid("STORE", target, "+FLAGS.SILENT", r"(\Deleted)"))
        ok(client.uid("EXPUNGE", target))
    uids = ok(client.uid("SEARCH", None, "UNDELETED", "DRAFT"))[0].split()
    print(json.dumps([describe(client, uid) for uid in uids]))
