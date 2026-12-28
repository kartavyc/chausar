import type { Me } from "@/contracts";
import { prefs } from "@/kit/prefs";
import { accountMenuExportScope } from "@/shell/account-menu-exports";
import { afterEach, describe, expect, it } from "vitest";

const localHost = { url: "http://127.0.0.1:4680", token: "host-token" };
const remoteServer = { url: "http://127.0.0.1:4681", token: "remote-token" };
const allOps = new Set(["system.backup", "transfer.export", "system.health"]);

afterEach(() => {
  prefs.set((p) => ({ ...p, language: "en" }));
});

describe("account menu export access and scope", () => {
  it("connects a local desktop owner to both trusted review surfaces with clear sensitive-content copy", () => {
    const scope = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: true },
      server: localHost,
      host: localHost,
      ops: allOps,
    });
    expect(scope.owner).toBe(true);
    expect(scope.remote).toBe(false);
    expect(scope.local).toBe(true);
    expect(scope.actions).toEqual([
      {
        kind: "workspace",
        path: "/settings/data",
        label: "Export local workspace data",
        hint: "Includes chats, records, files and pictures. Keys and passwords stay on this computer. Review before downloading.",
      },
      {
        kind: "diagnostics",
        path: "/settings/privacy",
        label: "Export privacy-safe diagnostics",
        hint: "Version, database and failed jobs only. No chats, files, logs or personal data. Review before downloading.",
      },
    ]);
  });

  it("distinguishes a remote paired owner or non-host login from local data", () => {
    const remoteOwner = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: false },
      server: remoteServer,
      host: localHost,
      ops: allOps,
    });
    expect(remoteOwner.owner).toBe(true);
    expect(remoteOwner.remote).toBe(true);
    expect(remoteOwner.local).toBe(false);
    expect(remoteOwner.actions).toEqual([
      {
        kind: "workspace",
        path: "/settings/data",
        label: "Export workspace data",
        hint: "Includes chats, records, files and pictures from this server. Keys and passwords stay there. Review before downloading.",
      },
      {
        kind: "diagnostics",
        path: "/settings/privacy",
        label: "Export privacy-safe diagnostics",
        hint: "Server version, database and failed jobs only. No chats, files, logs or personal data. Review before downloading.",
      },
    ]);

    const sameUrlPaired = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: false },
      server: { url: localHost.url, token: "paired-owner-token" },
      host: localHost,
      ops: allOps,
    });
    expect(sameUrlPaired.remote).toBe(true);
    expect(sameUrlPaired.local).toBe(false);
    expect(sameUrlPaired.actions[0]?.label).toBe("Export workspace data");

    const browserRemote = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: false },
      server: { url: "https://team.example", token: "paired-owner-token" },
      host: undefined,
      pageOrigin: "https://team.example",
      ops: allOps,
    });
    expect(browserRemote.remote).toBe(false);
    expect(browserRemote.local).toBe(false);
    expect(browserRemote.actions[0]?.label).toBe("Export workspace data");

    const browserLocal = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: true },
      server: localHost,
      host: undefined,
      pageOrigin: localHost.url,
      ops: allOps,
    });
    expect(browserLocal.remote).toBe(false);
    expect(browserLocal.local).toBe(true);
    expect(browserLocal.actions[0]?.label).toBe("Export local workspace data");
  });

  it.each(["member", "viewer", undefined] as const)(
    "denies export actions when the role is %s on local or remote connections",
    (role) => {
      const me: Me | undefined = role ? { role, host_owner: false, may: ["workspaces.list"] } : undefined;
      for (const server of [localHost, remoteServer]) {
        const scope = accountMenuExportScope({
          online: true,
          me,
          server,
          host: localHost,
          ops: allOps,
        });
        expect(scope.owner).toBe(false);
        expect(scope.actions).toEqual([]);
      }
    },
  );

  it("hides export actions when offline or when operations are unavailable", () => {
    expect(
      accountMenuExportScope({
        online: false,
        me: { role: "owner", host_owner: true },
        server: localHost,
        host: localHost,
        ops: allOps,
      }).actions,
    ).toEqual([]);

    expect(
      accountMenuExportScope({
        online: true,
        me: { role: "owner", host_owner: true },
        server: localHost,
        host: localHost,
        ops: undefined,
      }).actions,
    ).toEqual([]);

    const diagnosticsOnly = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: true },
      server: localHost,
      host: localHost,
      ops: new Map([["system.health", {}]]),
    });
    expect(diagnosticsOnly.actions.map((a) => [a.kind, a.path])).toEqual([
      ["diagnostics", "/settings/privacy"],
    ]);

    const workspaceOnly = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: true },
      server: localHost,
      host: localHost,
      ops: new Map([
        ["system.backup", {}],
        ["transfer.export", {}],
      ]),
    });
    expect(workspaceOnly.actions.map((a) => [a.kind, a.path])).toEqual([["workspace", "/settings/data"]]);

    const missingBackupRoute = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: true },
      server: localHost,
      host: localHost,
      ops: new Map([["transfer.export", {}]]),
    });
    expect(missingBackupRoute.actions).toEqual([]);
  });

  it("provides Hindi labels and sensitive-content explanations for both local and remote owners", () => {
    prefs.set((p) => ({ ...p, language: "hi" }));
    const localScope = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: true },
      server: localHost,
      host: localHost,
      ops: allOps,
    });
    expect(localScope.actions).toEqual([
      {
        kind: "workspace",
        path: "/settings/data",
        label: "स्थानीय कार्यक्षेत्र डेटा निर्यात करें",
        hint: "इसमें चैट, रिकॉर्ड, फ़ाइलें और तस्वीरें शामिल हैं। कुंजियाँ और पासवर्ड इसी कंप्यूटर पर रहते हैं। डाउनलोड करने से पहले जाँचें।",
      },
      {
        kind: "diagnostics",
        path: "/settings/privacy",
        label: "गोपनीयता-सुरक्षित जाँच रिपोर्ट निर्यात करें",
        hint: "केवल वर्ज़न, डेटाबेस और असफल काम। चैट, फ़ाइलें, लॉग या निजी डेटा शामिल नहीं हैं। डाउनलोड करने से पहले जाँचें।",
      },
    ]);

    const remoteScope = accountMenuExportScope({
      online: true,
      me: { role: "owner", host_owner: false },
      server: remoteServer,
      host: localHost,
      ops: allOps,
    });
    expect(remoteScope.actions).toEqual([
      {
        kind: "workspace",
        path: "/settings/data",
        label: "कार्यक्षेत्र डेटा निर्यात करें",
        hint: "इसमें इस सर्वर की चैट, रिकॉर्ड, फ़ाइलें और तस्वीरें शामिल हैं। कुंजियाँ और पासवर्ड वहीं रहते हैं। डाउनलोड करने से पहले जाँचें।",
      },
      {
        kind: "diagnostics",
        path: "/settings/privacy",
        label: "गोपनीयता-सुरक्षित जाँच रिपोर्ट निर्यात करें",
        hint: "इस सर्वर का केवल वर्ज़न, डेटाबेस और असफल काम। चैट, फ़ाइलें, लॉग या निजी डेटा शामिल नहीं हैं। डाउनलोड करने से पहले जाँचें।",
      },
    ]);
  });
});
