import { describe, expect, it } from "vitest";
import type { OutreachSettings, Prepared } from "@/contracts";
import { changes, draftOf, wrong } from "@/features/outreach/limits";
import {
  type Reading,
  approvable,
  changed,
  delays,
  isRead,
  opened,
  stoppers,
} from "@/features/outreach/reading";

const message = (n: number, more: Partial<Prepared> = {}): Prepared => ({
  id: `seq_${n}`,
  step: `stp_${n}`,
  n: 1,
  of: 1,
  recipient: { name: "Asha Rao", address: `asha${n}@example.com`, channel: "gmail" },
  from: { connection_id: "con_mail" },
  sender: "desk@studio.example",
  about: null,
  purpose: "outreach",
  approval: "each",
  subject: "The oak chair",
  text: "Your chair is ready.",
  due_at: null,
  fingerprint: `words-${n}`,
  checks: { ok: true, blocks: [], warnings: [] },
  ...more,
});
const none: Reading = new Map();

describe("approving what was read", () => {
  it("leaves out messages nobody opened", () => {
    const read = opened(none, message(1));
    expect(approvable([message(1), message(2)], read)).toEqual([
      { id: "seq_1", step: "stp_1", fingerprint: "words-1" },
    ]);
  });
  it("never puts employer emails in a bulk approval, even after reading or editing them", () => {
    const employer = message(1, { purpose: "job_application" });
    const read = opened(opened(none, employer), message(2));
    expect(approvable([employer, message(2)], read)).toEqual([
      { id: "seq_2", step: "stp_2", fingerprint: "words-2" },
    ]);
  });
  it("counts a message as unread again when its words change", () => {
    const read = opened(none, message(1));
    const now = message(1, { text: "Pay today.", fingerprint: "other words" });
    expect([isRead(read, now), changed(read, now)]).toEqual([false, true]);
    expect(approvable([now], read)).toEqual([]);
    expect(approvable([now], opened(read, now))[0]?.fingerprint).toBe("other words");
    expect(changed(none, now)).toBe(false);
  });
  it("leaves out what the rules stop, and not what only has to wait", () => {
    const block = (kind: "person" | "text" | "wait" | "setup") =>
      message(1, {
        checks: { ok: false, blocks: [{ code: "x", message: "No.", kind, until: null }], warnings: [] },
      });
    const read = opened(none, message(1));
    expect(approvable([block("person")], read)).toEqual([]);
    expect(approvable([block("text")], read)).toEqual([]);
    expect(approvable([block("wait")], read)).toHaveLength(1);
  });
  it("leaves out what a permission forbids, and shows it as a stop before Approve", () => {
    const forbidden = message(1, {
      checks: {
        ok: false,
        blocks: [
          { code: "permission_denies", message: '"No Asha" does not allow it.', kind: "setup", until: null },
        ],
        warnings: [],
      },
    });
    expect(approvable([forbidden], opened(none, forbidden))).toEqual([]);
    expect(stoppers(forbidden.checks)).toHaveLength(1);
    expect(delays(forbidden.checks)).toEqual([]);
    const setup = message(2, {
      checks: {
        ok: false,
        blocks: [{ code: "no_account", message: "Connect it.", kind: "setup", until: null }],
        warnings: [],
      },
    });
    expect([stoppers(setup.checks).length, delays(setup.checks).length]).toEqual([0, 1]);
  });
  it("mentions a wait only if it is still on when the message is due", () => {
    const checks = {
      ok: false,
      blocks: [{ code: "too_soon", message: "They had one today.", kind: "wait" as const, until: 2_000 }],
      warnings: [],
    };
    expect(delays(checks, 1_000)).toHaveLength(1);
    expect(delays(checks, 3_000)).toEqual([]);
    expect(delays(checks)).toHaveLength(1);
  });
});

describe("limits", () => {
  const now = {
    daily: 40,
    domain_daily: null,
    recipient_daily: null,
    gap_days: 2,
    undo_minutes: 10,
    approval_hours: 24,
    quiet_from: "21:00",
    quiet_to: "08:00",
  } as unknown as OutreachSettings;
  it("sends only what changed, and clears what was emptied", () => {
    expect(changes(now, draftOf(now))).toBeNull();
    expect(changes(now, { ...draftOf(now), daily: "", domain_daily: "3", quiet_to: "09:00" })).toEqual({
      clear: ["daily"],
      domain_daily: 3,
      quiet_to: "09:00",
    });
  });
  it("tells no limit from no answer", () => {
    expect([
      wrong("daily", ""),
      wrong("gap_days", ""),
      wrong("daily", "lots"),
      wrong("quiet_from", ""),
    ]).toEqual([false, true, true, true]);
  });
});
