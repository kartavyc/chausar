/**
 * Backups, and bringing one back. Only the owner sees this: a backup holds every workspace's data
 * and files (see docs/operations.md, "Backup and recovery"). Opening a backup explains what
 * would be lost. Before restoring, the engine makes a backup of the current data and files.
 */
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { BackupCopy, Restored } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  Empty,
  Facts,
  List,
  Load,
  Row,
  Section,
  StateLabel,
  type StateWords,
  Time,
  bytes,
  useNow,
  confirm,
  clock,
  date,
  when,
  toast,
} from "@/kit";
import { useOwner } from "@/shell/role";

/** What kinds of record changed, in words. Anything else is counted as "other changes". */
const kinds: Record<string, [one: string, many: string]> = {
  messages: ["One message", "{n} messages"],
  conversations: ["One conversation", "{n} conversations"],
  customers: ["One customer record", "{n} customer records"],
  files: ["One file", "{n} files"],
  tasks: ["One task", "{n} tasks"],
  agents: ["One change to agents", "{n} changes to agents"],
  memories: ["One thing an agent noted", "{n} things agents noted"],
  workflows: ["One change to workflows", "{n} changes to workflows"],
  invoices: ["One invoice", "{n} invoices"],
};

/** A day with its time, for telling backups apart. */
const stamp = (ms: number) => `${date(ms, { year: true })}, ${clock(ms)}`;

const looks: StateWords = {
  checked: ["done", "Checked"],
  unchecked: ["quiet", "Not checked yet"],
  damaged: ["trouble", "Damaged"],
};
const stateOf = (b: BackupCopy) => (b.problem ? "damaged" : b.checked_at ? "checked" : "unchecked");

function savedSigninsLoss() {
  return t(
    "This permanently deletes saved browser sign-ins across all workspaces on the computer running Chausar. Backups cannot recover them. You will need to enter the usernames and passwords again.",
  );
}

export function Backups() {
  const owner = useOwner();
  const has = useHas("backups.list");
  const list = useOp("backups.list", {}, { enabled: has && owner });
  const make = useAction("backups.make", {
    quiet: true,
    onSuccess: () => {
      toast(t("Backed up and checked"));
      void list.refetch();
    },
  });
  const [open, setOpen] = useState<BackupCopy | null>(null);
  if (!has) return null;
  return (
    <Section
      title={t("Backups")}
      aside={
        owner && (
          <Button size="sm" busy={make.isPending} onClick={() => make.mutate({})}>
            {t("Back up now")}
          </Button>
        )
      }
    >
      <p className="mb-3 text-fg2">
        {t(
          "A copy of the data and the files of every workspace, kept where Chausar runs. One is made every day and the last seven are kept. Passwords stay locked with this computer's key, and sign-ins are not copied.",
        )}
      </p>
      {!owner ? (
        <p className="text-sm text-mute">{t("Only the owner can see and bring back backups.")}</p>
      ) : (
        <>
          <LastRestore />
          <Load query={list}>
            {(d) =>
              d.backups.length ? (
                <List>
                  {d.backups.map((b) => (
                    <Row
                      key={b.id}
                      title={stamp(b.created_at)}
                      sub={[
                        bytes(b.bytes),
                        b.files == null
                          ? t("Data only, without files")
                          : tn(b.files, "One file", "{n} files"),
                        b.before_restore && t("Made just before a backup was brought back"),
                      ]
                        .filter(Boolean)
                        .join(" · ")}
                      meta={<StateLabel state={stateOf(b)} words={looks} />}
                      onOpen={() => setOpen(b)}
                    />
                  ))}
                </List>
              ) : (
                <Empty title={t("No backups yet")}>
                  {t("The first one is made today, or now with Back up now.")}
                </Empty>
              )
            }
          </Load>
        </>
      )}
      {open && <OneBackup b={open} onClose={() => setOpen(null)} />}
    </Section>
  );
}

function OneBackup({ b, onClose }: { b: BackupCopy; onClose: () => void }) {
  const since = useOp("backups.since", { id: b.id });
  const check = useAction("backups.check", { quiet: true });
  const [now, setNow] = useState(b);
  const restore = useBringBack();
  const lost = since.data?.changes ?? 0;
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Backup from {when}", {
        when: stamp(b.created_at),
      })}
      width="md"
      actions={
        <>
          <Button
            busy={check.isPending}
            onClick={() => check.mutate({ id: b.id }, { onSuccess: (c) => setNow(c) })}
          >
            {t("Check it")}
          </Button>
          <Button
            kind="danger"
            disabled={!!now.problem || restore.isPending}
            busy={restore.isPending}
            onClick={async () => {
              const yes = await confirm({
                title: t("Bring back the backup from {when}?", {
                  when: stamp(b.created_at),
                }),
                about: [
                  b.files == null &&
                    t(
                      "This backup was made before files were part of backups: it brings back the data only, and the files stay as they are now.",
                    ),
                  lost
                    ? tn(
                        lost,
                        "One change made since then will be gone.",
                        "{n} changes made since then will be gone.",
                      )
                    : false,
                  t("A backup of your current data and files is made first, so you can go back to it."),
                  savedSigninsLoss(),
                  t("Any phone or browser paired since then has to be paired again."),
                ]
                  .filter(Boolean)
                  .join(" "),
                action: t("Bring this back"),
                danger: true,
              });
              if (yes) restore.mutate({ id: b.id }, { onSuccess: onClose });
            }}
          >
            {t("Bring this back")}
          </Button>
        </>
      }
    >
      <Facts
        rows={[
          [t("Made"), <Time key="t" at={b.created_at} />],
          [t("Size"), bytes(b.bytes)],
          [
            t("Holds"),
            b.files == null
              ? t("The data only. The files stay as they are when it is brought back.")
              : tn(b.files, "The data and one file", "The data and {n} files"),
          ],
          [
            t("Checked"),
            now.problem
              ? t("Damaged: it cannot be brought back.")
              : now.checked_at
                ? t("Whole and unchanged, checked {when}", {
                    when: when(now.checked_at),
                  })
                : t("Not checked yet. It is checked again before it is brought back."),
          ],
        ]}
      />
      {now.problem && <p className="mt-2 text-sm text-mute">{said(now.problem)}</p>}
      <h3 className="mb-1.5 mt-5 font-medium">{t("What would be lost")}</h3>
      <Load query={since}>
        {(s) =>
          s.changes ? (
            <>
              <p className="text-fg2">
                {tn(
                  s.changes,
                  "One change was made after this backup.",
                  "{n} changes were made after this backup.",
                )}{" "}
                {s.last_at &&
                  t("The last one {when}.", {
                    when: when(s.last_at),
                  })}
              </p>
              <ul className="mt-2 list-disc pl-5 text-fg2">
                {s.by_topic
                  .filter((c) => kinds[c.topic])
                  .map((c) => {
                    const [one, many] = kinds[c.topic] ?? ["", ""];
                    return <li key={c.topic}>{tn(c.count, one, many)}</li>;
                  })}
                {(() => {
                  const other =
                    s.changes - s.by_topic.filter((c) => kinds[c.topic]).reduce((n, c) => n + c.count, 0);
                  return other > 0 ? <li>{tn(other, "One other change", "{n} other changes")}</li> : null;
                })()}
              </ul>
            </>
          ) : (
            <p className="text-fg2">{t("Nothing was changed after this backup.")}</p>
          )
        }
      </Load>
    </Dialog>
  );
}

function useBringBack() {
  return useAction("backups.restore", {
    quiet: true,
    onSuccess: () => toast(t("Chausar is stopping to bring it back. It starts again by itself.")),
  });
}

const SEEN = "chausar.restore-seen";

/** While Chausar starts again, and after: what came back, and the way back. */
function LastRestore() {
  const client = useQueryClient();
  const [seenAt, setSeenAt] = useState(() => Number(localStorage.getItem(SEEN) ?? 0));
  const last = useOp("backups.restored", {}, { every: 2000 });
  const back = useBringBack();
  const now = useNow();
  const r: Restored | null | undefined = last.data?.last;
  const fresh = r && r.at > now - 24 * 3600_000 && r.at !== seenAt;
  // The data underneath every screen changed: read it all again once Chausar is back.
  const at = r?.at;
  useEffect(() => {
    if (at) void client.invalidateQueries({ predicate: (q) => q.queryKey[0] !== "backups.restored" });
  }, [at, client]);
  if (last.data?.waiting || (last.isError && seenAt === 0 && back.isSuccess)) {
    return (
      <p role="status" className="mb-4 rounded-md bg-inner p-3">
        {t("Bringing the backup back. Chausar stops and starts again; this takes a moment.")}
      </p>
    );
  }
  if (!fresh) return null;
  return (
    <div role="status" className="mb-4 rounded-lg border border-line-strong p-4">
      {r.ok ? (
        <>
          <h3 className="font-medium">
            {t("Your data is as it was on {when}.", {
              when: stamp(r.from_created_at),
            })}
          </h3>
          <p className="mt-0.5 text-fg2">
            {t("Your data and files from just before the restore are kept in a backup.")} <Time at={r.at} />
          </p>
        </>
      ) : (
        <>
          <h3 className="font-medium">{t("The backup was not brought back")}</h3>
          <p className="mt-0.5 text-fg2">
            {/* The engine's own sentence for a restore that was cut off; its own words, said here. */}
            {r.problem === "It was stopped part way, so nothing was changed."
              ? t("It was stopped part way.")
              : said(r.problem ?? "")}
          </p>
          <p className="text-fg2">{t("Nothing was changed.")}</p>
        </>
      )}
      <div className="mt-3 flex flex-wrap gap-2">
        {r.ok && (
          <Button
            busy={back.isPending}
            onClick={async () => {
              const yes = await confirm({
                title: t("Go back to how it was just before?"),
                about: [
                  t("This brings back the backup made just before the last restore."),
                  savedSigninsLoss(),
                ].join(" "),
                action: t("Go back"),
                danger: true,
              });
              if (yes) back.mutate({ id: r.before });
            }}
          >
            {t("Go back to how it was")}
          </Button>
        )}
        <Button
          kind="ghost"
          onClick={() => {
            localStorage.setItem(SEEN, String(r.at));
            setSeenAt(r.at);
          }}
        >
          {t("Done")}
        </Button>
      </div>
    </div>
  );
}
