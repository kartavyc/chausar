# Service status for a shared Chausar

This optional monitor works without signing in. It checks the engine health reply and the Chausar web start page. It cannot tell whether an AI, an external account, or a specific workflow works. It does not change the engine, open a listening port or publish anything. The normal installation leaves it off.

## Check once

Use Python 3.9 or newer on macOS or Linux. Keep `status.py` and `status.html` together. Run as an ordinary account from the extracted release directory.

```sh
python3 -B status.py "$HOME/.local/state/chausar-status"
```

Open `public/index.html` in that directory. It includes a 90-day history, incident changes, a link to the Atom feed and a download of the measured results. The default origin is `http://127.0.0.1:4680`. Set `--origin` to a complete HTTPS origin you operate for an external check. Plain HTTP accepts only a numeric loopback address. Redirects are treated as failures. Use a fresh output directory for each origin.

## Keep checking

Run the command every five minutes. For example, a Linux operator who keeps the two files in `/opt/chausar-monitor` can add this line to their own crontab.

```cron
*/5 * * * * /usr/bin/timeout 90 /usr/bin/python3 -B /opt/chausar-monitor/status.py "$HOME/.local/state/chausar-status"
```

Keep a deadline on the whole job. A second run cannot write over one already in progress. The page labels results as stale after ten minutes and reloads every five. Without JavaScript, check the last observation time yourself. If both the service and monitor share a host, a host outage can leave no page to read. To detect that, run the observer elsewhere and use the service’s HTTPS origin.

Only one observation counts per five-minute interval. Failures affect the figures immediately. Two consecutive failed checks of the same service open an incident. A missed interval breaks the streak. The first successful check closes the incident. For planned work, add `--until` with the UTC end time in the format `YYYY-MM-DDTHH:MMZ` on each scheduled run. The observer pauses requests during that time. Maintenance and gaps do not count as successful checks. The service history contains daily counts, and the page lists up to 20 recent changes. The Atom feed includes up to 60.

## Share with the team

Keep the state directory private with mode 700. If you want to publish, copy **only the three generated files in public** to a separate static site with its own access policy. Serve those as `text/html`, `application/atom+xml` and `application/json`, respectively for `index.html`, `feed.xml` and `status.json`. Use short caching or revalidation. A web server running as another account cannot traverse the private directory. Do not grant it access to that directory or the Chausar home. Public output shows outage and maintenance times. It omits account information, host addresses, error details and software versions.

## Optional alerts

Pass `--hook` with the path of a private file containing an HTTPS webhook URL for your own receiver. Store this file outside public with mode 600. Treat the URL as a password. Without the option there are no notifications. The first successful check is silent. New incidents, recoveries, maintenance starts and maintenance ends generate JSON requests. The receiver gets an event ID, event type, UTC time, service name and plain text. Deduplicate by the `Idempotency-Key` header, which matches the event ID.

The receiver should acknowledge with a 2xx response. A failure leaves the page intact and exits with code 2. The next run retries pending entries in order, up to six per run. Only the latest 100 are retained. Changing or removing the receiver clears the previous queue so an old update cannot go to a new destination.

To check behavior from a source checkout, run `python3 -B scripts/status_test.py`. It uses an invented local site and local receiver.

