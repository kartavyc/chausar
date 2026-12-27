import { describe, expect, it } from "vitest";
import { diagnostics, usageReport } from "../../src/features/privacy/reports";
import { counts } from "../../src/features/privacy/visits";

describe("private local reports", () => {
  it("requires affirmative consent and rejects invalid counters", () => {
    const good = { enabled: true, home: 0, chat: 1, files: 2 };
    for (const enabled of [false, undefined, 1, "true", {}]) expect(counts({ ...good, enabled })).toBeNull();
    for (const chat of [undefined, null, "private", 1.2, -1, Infinity, Number.MAX_SAFE_INTEGER + 1]) {
      expect(counts({ ...good, chat })).toBeNull();
    }
    const stored = { ...good, workspace: "private", text: "private", url: "/files/private", id: "private" };
    const visits = { home: 0, chat: 1, files: 2 };
    expect(counts(stored)).toEqual(visits);
    expect(usageReport(stored)).toEqual({ format: "chausar-usage-1", visits });
  });

  it("reduces health to a release number and two checks even with private errors or extra fields", () => {
    const health = {
      version: "0.2.4+private-build",
      database: "error in /private/path",
      jobs: { failed: 3, "private job": 1 },
      last_seq: 17001,
      uncertain_receipts: 7,
      pending_approvals: 3,
      restart: { signing_in: true, sending: true },
      logs: ["private"],
    };
    expect(diagnostics(health)).toEqual({
      format: "chausar-diagnostics-1",
      version: "0.2.4",
      database_ok: false,
      failed_jobs: true,
    });
    expect(diagnostics({ ...health, version: "private" }).version).toBeNull();
  });
});
