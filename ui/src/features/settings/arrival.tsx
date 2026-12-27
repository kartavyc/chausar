import { useEffect, useEffectEvent, useState } from "react";
import type { WakeList } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, ErrorNote, Load, Section, date, toast } from "@/kit";

type Item = WakeList["items"][number];

const otherwise = (o: Item["otherwise"]) =>
  ({
    off: t("Switched off unless you keep it"),
    prepare: t("Asks you first unless you keep it"),
    void: t("No longer counts unless you keep it"),
    as_shown: t("Goes on as shown"),
  })[o];

/**
 * A workspace that arrived from another engine is asleep: nothing in it acts until a person has
 * seen what would start and switched it on. What is switched on is exactly what was shown here.
 */
export function Arrival({
  workspaceId,
  name,
  putBack = false,
}: {
  workspaceId: string;
  name: string;
  putBack?: boolean;
}) {
  const list = useOp("transfer.waking", { workspace_id: workspaceId });
  // The notice on every page asked for this list before, perhaps long before: what is agreed to here is
  // what stands here, so it is read again on arriving.
  const [fresh, setFresh] = useState(false);
  const again = useEffectEvent(() => void list.refetch().finally(() => setFresh(true)));
  useEffect(() => again(), []);
  const [keep, setKeep] = useState<string[]>([]);
  const [all, setAll] = useState(false);
  const wake = useAction("transfer.wake", {
    onSuccess: () => {
      toast(t("{name} is switched on", { name }));
      // This page and the notice on every other one read the same list.
      void list.refetch();
    },
  });
  return (
    <Section title={t("{name} is asleep", { name })}>
      <p className="mb-3 text-fg2">
        {putBack
          ? t(
              "Its data is from before an update of Chausar, or was put back from an older copy. Nothing in it runs, sends or answers until you switch it on.",
            )
          : t("It came from another engine. Nothing in it runs, sends or answers until you switch it on.")}
      </p>
      <Load query={list} rows={4}>
        {(l) => (
          <>
            {(l.hold?.why === "arrived" || l.hold?.why === "put_back") &&
              l.items.some(
                (i) => i.id.startsWith("connect:program:") || i.id.startsWith("connect:tool:"),
              ) && (
                <p className="mb-3 text-fg2">
                  {t(
                    "Choose connected tools again for queued messages. Previous approvals for those tools won’t carry over.",
                  )}
                </p>
              )}
            {l.items.length === 0 ? (
              <p className="mb-3">{t("Nothing in it would start by itself.")}</p>
            ) : (
              <>
                <p className="mb-2 font-medium">
                  {tn(l.items.length, "1 thing would start", "{n} things would start")}
                </p>
                <ul className="mb-3 divide-y divide-line border-y border-line">
                  {l.items.map((i) => (
                    <li key={i.id} className="flex flex-wrap items-start gap-x-4 gap-y-1 py-2.5">
                      <div className="min-w-0 flex-1 basis-64">
                        <p>{i.title}</p>
                        <p className="text-fg2">{i.detail}</p>
                        {i.next_at != null && (
                          <p className="text-fg2">
                            {t("Next on {when}", { when: date(i.next_at, { weekday: true }) })}
                          </p>
                        )}
                        <p className="text-fg3">{otherwise(i.otherwise)}</p>
                      </div>
                      {i.otherwise !== "as_shown" && (
                        <Checkbox
                          label={t("Keep as it was")}
                          checked={all || keep.includes(i.id)}
                          disabled={all}
                          onChange={(v) => setKeep(v ? [...keep, i.id] : keep.filter((k) => k !== i.id))}
                        />
                      )}
                    </li>
                  ))}
                </ul>
                <div className="mb-3">
                  <Checkbox label={t("Keep everything as it was")} checked={all} onChange={setAll} />
                </div>
              </>
            )}
            {l.not_checked.length > 0 && (
              <p className="mb-3 text-fg2">
                {t("Not checked, so it may also start things: {parts}", { parts: l.not_checked.join(", ") })}
              </p>
            )}
            {wake.error && (
              <ErrorNote
                className="mb-3"
                error={
                  wake.error.code === "conflict"
                    ? {
                        message: t("Something changed since you looked."),
                        recovery: t("Look at the list again."),
                      }
                    : wake.error
                }
              />
            )}
            <Button
              kind="primary"
              busy={wake.isPending || !fresh || list.isFetching}
              onClick={() => {
                wake.reset();
                wake.mutate(
                  { workspace_id: workspaceId, seen: l.content, keep: { all, ids: keep } },
                  { onError: () => void list.refetch() },
                );
              }}
            >
              {t("Switch it on")}
            </Button>
          </>
        )}
      </Load>
    </Section>
  );
}

/**
 * The engine found its data older than it had come to: a backup brought back, or a copy put back
 * by hand. Says from when the data is, and that what left after that is not known here.
 */
export function PutBack() {
  const said = useOp("transfer.put_back", {});
  return (
    <Load query={said} rows={2}>
      {(p) =>
        p == null ? null : (
          <Section
            title={
              p.why === "elsewhere"
                ? t("This data was opened in another place")
                : t("This data was put back from an older copy")
            }
          >
            <div role="status" className="space-y-2">
              {p.elsewhere && (
                <div className="rounded bg-fail-soft p-3">
                  <p>
                    {t(
                      "It last ran in another place: another computer, or another folder on this one. Only one of the two may work with it, or messages could go out twice. If Chausar still runs there, stop it and remove the data there before you switch anything on here. Switching on here makes this place its own.",
                    )}
                  </p>
                </div>
              )}
              <p>
                {p.data_from != null
                  ? t("The newest change in it is from {when}.", {
                      when: date(p.data_from, { weekday: true }),
                    })
                  : t("It holds no changes at all.")}
                {p.had_come_to != null &&
                  " " +
                    t("This computer had come as far as {when}.", {
                      when: date(p.had_come_to, { weekday: true }),
                    })}
              </p>
              {p.why === "no_mark" && (
                <p className="text-fg2">
                  {t(
                    "This computer had no note of how far its data had come, so it cannot tell how old this copy is.",
                  )}
                </p>
              )}
              {p.why === "other" && (
                <p className="text-fg2">{t("It is not the data this computer had before.")}</p>
              )}
              <p>
                {t(
                  "Messages, payments and anything else that left after that may or may not have gone out. The receipts are not in this copy, so before you send something again, check whether it already arrived.",
                )}
              </p>
              {Object.keys(p.carried).length > 0 && (
                <p className="text-fg2">
                  {t(
                    "Kept as they were most recently: people forgotten, do-not-contact entries, consents, devices and their access, rules and their limits, saved sign-ins, invoice numbers.",
                  )}
                </p>
              )}
              {(p.not_put_back ?? []).length > 0 && (
                <div className="rounded bg-fail-soft p-3">
                  <p className="mb-1 font-medium">
                    {t("Some later decisions could not be put back over this copy:")}
                  </p>
                  <ul className="list-disc pl-5">
                    {(p.not_put_back ?? []).map((n) => (
                      <li key={n.table}>
                        {tn(n.rows, "1 row of {table}", "{n} rows of {table}", { table: n.table })}
                      </li>
                    ))}
                  </ul>
                  <p className="mt-1">
                    {t(
                      "These may include people who asked not to be contacted, consents taken back or people forgotten. Check them before you switch it on, because nothing here stops a message to them.",
                    )}
                  </p>
                </div>
              )}
              <p className="text-fg2">{t("Earlier approvals no longer count unless you keep them below.")}</p>
            </div>
          </Section>
        )
      }
    </Load>
  );
}
