#!/usr/bin/env python3
"""An optional independent observer for one Chausar installation. See status.md."""
from __future__ import annotations

import argparse
import fcntl
import http.client
import ipaddress
import json
import os
from datetime import datetime, timezone
from html import escape
from pathlib import Path
import re
import stat
import sys
import tempfile
import time
from urllib.parse import urlsplit

PERIOD = 300
WINDOW = 90 * 86400
SERVICES = {"engine": "Chausar engine", "web": "Web app"}
STATES = {"up": "Available", "warning": "Checking again", "down": "Unavailable",
          "maintenance": "Maintenance"}
LABEL = {"incident.created": "Outage confirmed", "incident.resolved": "Service restored",
         "maintenance.started": "Maintenance started", "maintenance.ended": "Maintenance ended"}


def endpoint(raw, *, hook=False):
    """Local HTTP and verified HTTPS only. Don't chase redirects or proxy settings."""
    try:
        u = urlsplit(raw)
        if u.username is not None or u.password is not None or not u.hostname or u.fragment:
            raise ValueError()
        if not hook and (u.query or u.path not in ("", "/")):
            raise ValueError()
        if u.scheme != "https":
            if u.scheme != "http" or not ipaddress.ip_address(u.hostname).is_loopback:
                raise ValueError()
        if u.port == 0 or re.search(r"[\x00-\x20\\]", raw):
            raise ValueError()
        return u
    except ValueError:
        raise ValueError("Supply an HTTPS address, or use a loopback IP for local HTTP.") from None


def exchange(url, path, payload=None):
    connection = http.client.HTTPSConnection if url.scheme == "https" else http.client.HTTPConnection
    c = connection(url.hostname, url.port, timeout=5)
    try:
        headers = {"User-Agent": "Chausar-Status", "Cache-Control": "no-cache"}
        if payload is not None:
            headers["Content-Type"] = "application/json"
            headers["Idempotency-Key"] = payload["id"]
            c.request("POST", path, json.dumps(payload).encode(), headers)
        else:
            c.request("GET", path, headers=headers)
        result = c.getresponse()
        if payload is not None:
            return 200 <= result.status < 300
        if result.status != 200:
            return False
        data = result.read(65537)
        if len(data) > 65536:
            return False
        if path == "/health":
            body = json.loads(data)
            return isinstance(body, dict) and body.get("ok") is True and bool(body.get("version"))
        return b"<title>Chausar</title>" in data and b'id="root"' in data and b'type="module"' in data
    except (OSError, http.client.HTTPException, ValueError, RecursionError):
        return False
    finally:
        c.close()


def utc(ts, fmt="%Y-%m-%dT%H:%M:%SZ"):
    return datetime.fromtimestamp(ts, timezone.utc).strftime(fmt)


def display(ts):
    return utc(ts, "%d %b %Y, %H:%M UTC")


def sample(state, when, results, maintenance):
    """One sample per five-minute bucket. Do not invent downtime across gaps."""
    last = state.get("checked")
    if last is not None and when < last:
        raise ValueError("Check the clock. The previous observation is in the future.")
    if last is not None and when // PERIOD == last // PERIOD:
        return []
    recent = last is not None and (when // PERIOD - last // PERIOD) == 1
    state["checked"] = when
    events = []
    def emit(key, name):
        events.append({"id": f"{key}-{name}-{when}", "type": name, "at": when, "service": key})

    for key in SERVICES:
        s = state.setdefault(key, {"days": {}, "incident": False})
        before = s.get("status")
        if maintenance:
            if before != "maintenance":
                emit(key, "maintenance.started")
            status = "maintenance"
        else:
            if before == "maintenance":
                emit(key, "maintenance.ended")
            if results[key]:
                status = "up"
                if s["incident"]:
                    s["incident"] = False
                    emit(key, "incident.resolved")
            elif s["incident"]:
                status = "down"
            elif recent and before == "warning":
                s["incident"] = True
                status = "down"
                emit(key, "incident.created")
            else:
                status = "warning"
        s["status"] = status
        # Count all failed checks, including the first sample of an outage.
        day = utc(when, "%Y-%m-%d")
        d = s["days"].setdefault(day, {"ok": 0, "failed": 0, "planned": 0})
        d["planned" if maintenance else "ok" if results[key] else "failed"] += 1
        cutoff = utc(when - WINDOW + 86400, "%Y-%m-%d")
        s["days"] = {k: v for k, v in s["days"].items() if k >= cutoff}
    state["events"] = [e for e in state.get("events", []) + events if e["at"] >= when - WINDOW][-500:]
    return events


def title(event):
    return SERVICES[event["service"]] + " · " + LABEL[event["type"]]


def feed(state):
    lines = ['<?xml version="1.0" encoding="UTF-8"?>', '<feed xmlns="http://www.w3.org/2005/Atom">',
             '<title>Chausar service updates</title>', '<author><name>Chausar</name></author>',
             f'<id>urn:uuid:{state["instance"]}</id>', f'<updated>{utc(state["checked"])}</updated>']
    for e in reversed(state["events"][-60:]):
        text = escape(title(e))
        lines.extend(['<entry>', f'<id>urn:chausar:{state["instance"]}:{e["id"]}</id>',
                      f'<title>{text}</title>', f'<content type="text">{text}</content>',
                      f'<updated>{utc(e["at"])}</updated>', '</entry>'])
    return "\n".join(lines + ["</feed>"])


def summary(state):
    today = state["checked"]
    keys = [utc(today - i * 86400, "%Y-%m-%d") for i in reversed(range(90))]
    def describe(s):
        days = [s["days"].get(k) for k in keys]
        totals = {key: sum(day[key] for day in days if day) for key in ["ok", "failed", "planned"]}
        samples = totals["ok"] + totals["failed"]
        return {"state": s["status"], "days": days, "totals": totals,
                "availability": round(100 * totals["ok"] / samples, 3) if samples else None}
    return {"checked": utc(today), "days": keys,
            "services": {key: describe(state[key]) for key in SERVICES},
            "events": [{**e, "at": utc(e["at"])} for e in state["events"]]}


def publish(root, state):
    data = summary(state)
    panels = []
    for key, service in data["services"].items():
        bars = []
        for date, day in zip(data["days"], service["days"]):
            if not day:
                status, label = "missing", "No samples"
            else:
                status = "down" if day["failed"] else "maintenance" if day["planned"] else "up"
                label = f'{day["ok"]} passed, {day["failed"]} failed, {day["planned"]} planned'
            bars.append(f'<i class="{status}" title="{date} · {label}"></i>')
        t = service["totals"]
        passed, total = t["ok"], t["ok"] + t["failed"]
        value = str(service["availability"]) + "%" if total else "No samples"
        caption = f'{passed:,} of {total:,} checks passed · {t["planned"]:,} planned'
        status = service["state"]
        panels.append(f'<article><header><h3>{SERVICES[key]}</h3><strong class="{status}">'
                      f'{STATES[status]}</strong></header><div class="history" aria-hidden="true">'
                      + "".join(bars) + f'</div><header><b>{value}</b><span>{caption}</span></header></article>')
    entries = "".join(f'<li>{escape(title(e))}<time>{display(e["at"])}</time></li>'
                      for e in reversed(state["events"][-20:]))
    template = Path(__file__).with_name("status.html").read_text(encoding="utf-8")
    html = (template.replace("{{checked}}", display(state["checked"]))
            .replace("{{expires}}", str((state["checked"] + 2 * PERIOD) * 1000))
            .replace("{{services}}", "".join(panels))
            .replace("{{events}}", entries or '<li>No incidents or maintenance recorded.</li>'))
    atomic(root / "status.json", json.dumps(data, separators=(",", ":")), public=True)
    atomic(root / "feed.xml", feed(state), public=True)
    atomic(root / "index.html", html, public=True)


def atomic(path, text, *, public=False):
    # Never serve a half-written page. Keep private state out of the web root.
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, encoding="utf-8", delete=False) as f:
        try:
            f.write(text)
            f.flush()
            os.fsync(f.fileno())
            if public:
                os.fchmod(f.fileno(), 0o644)
            os.replace(f.name, path)
        finally:
            Path(f.name).unlink(missing_ok=True)


def notify(state, hook, private):
    # A delivery can be retried after a timeout. Keep IDs stable so the receiver
    # can filter duplicates, and never redirect old events to a replacement hook.
    queue = state["pending"]
    for _ in range(min(6, len(queue))):
        item = queue[0]
        payload = {"id": state["instance"] + "-" + item["id"], "event": item["type"],
                   "at": utc(item["at"]), "service": item["service"], "text": title(item)}
        path = (hook.path or "/") + ("?" + hook.query if hook.query else "")
        if not exchange(hook, path, payload):
            return False
        queue.pop(0)
        atomic(private, json.dumps(state))
    return True


def run(args):
    import hashlib
    import uuid
    site = endpoint(args.origin)
    private = args.directory.expanduser().resolve()
    private.mkdir(mode=0o700, parents=True, exist_ok=True)
    if private.stat().st_uid != os.getuid() or stat.S_IMODE(private.stat().st_mode) != 0o700:
        raise ValueError("Use a dedicated directory owned by this account with mode 700.")
    public = private / "public"
    if public.is_symlink():
        raise ValueError("Use a real public subdirectory.")
    public.mkdir(mode=0o755, exist_ok=True)
    data = private / "observer.json"
    key = hashlib.sha256(site.geturl().rstrip("/").encode()).hexdigest()
    hook = None
    fingerprint = None
    if args.hook:
        info = args.hook.lstat()
        if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077
                or public in args.hook.resolve().parents or info.st_size > 4096):
            raise ValueError("Use a private hook file outside public, readable only by its owner.")
        hook = endpoint(args.hook.read_text().strip(), hook=True)
        fingerprint = hashlib.sha256(hook.geturl().encode()).hexdigest()
    with (private / "observer.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        state = (json.loads(data.read_text()) if data.exists()
                 else {"target": key, "instance": str(uuid.uuid4()), "pending": []})
        if state["target"] != key:
            raise ValueError("Use a new status directory for a different installation.")
        when = int(time.time())
        maintenance = False
        if args.until:
            end = datetime.strptime(args.until, "%Y-%m-%dT%H:%MZ").replace(tzinfo=timezone.utc)
            maintenance = when < end.timestamp()
        old = state.get("checked")
        fresh = old is None or old // PERIOD != when // PERIOD
        results = {}
        if fresh and not maintenance:
            results = {"engine": exchange(site, "/health"), "web": exchange(site, "/")}
        events = sample(state, when, results, maintenance)
        if state.get("receiver") != fingerprint:
            state.update(receiver=fingerprint, pending=[])
        if hook is not None:
            state["pending"] = (state["pending"] + events)[-100:]
        atomic(data, json.dumps(state))
        publish(public, state)
        if hook is not None and not notify(state, hook, data):
            print("Status published. Notification pending for the next check.", file=sys.stderr)
            return 2
        return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Dedicated private output folder")
    parser.add_argument("--origin", default="http://127.0.0.1:4680")
    parser.add_argument("--until", help="Planned maintenance until YYYY-MM-DDTHH:MMZ in UTC")
    parser.add_argument("--hook", type=Path, help="Optional private file with an HTTPS receiver URL")
    try:
        return run(parser.parse_args())
    except BlockingIOError:
        print("A check is still running.", file=sys.stderr)
    except (OSError, ValueError, KeyError, TypeError):
        print("Check the status directory, configuration and permissions. See status.md.", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())

