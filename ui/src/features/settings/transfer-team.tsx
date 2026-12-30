import { useState } from "react";
import type { TransferAuthor, TransferCandidate, TransferTeam } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Section, date } from "@/kit";
import { Link } from "@/shell/router";
import { settingPath } from "./targets";

export function MoveNotice() {
  return (
    <p className="mb-3 text-sm text-fg2">
      {t(
        "In a business, shared messages and open tasks keep teammate references. Access, personal sign-ins, private chats and computers stay here. On the new server, open Settings, Data to review teammates.",
      )}
    </p>
  );
}

function label(person: TransferCandidate) {
  return t("{name} · {devices} · joined {date}", {
    name: person.name,
    devices: person.device_suffixes.map((id) => t("Device {id}", { id })).join(", "),
    date: date(person.joined, { year: true }),
  });
}

function Author({
  author,
  team,
  candidates,
  disabled,
  decide,
}: {
  author: TransferAuthor;
  team: TransferTeam;
  candidates: TransferCandidate[];
  disabled: boolean;
  decide: (target?: string) => void;
}) {
  const [key, setKey] = useState("");
  const name = author.name || t("Name withheld");
  const same = (value: string) => !!author.name && value.trim().toLowerCase() === name.trim().toLowerCase();
  const matches = team.candidates.filter((p) => same(p.name));
  const ambiguous = matches.length > 1 || team.authors.filter((a) => same(a.name)).length > 1;
  const matched = team.candidates.find((p) => p.key === author.matched);
  return (
    <fieldset className="min-w-0 space-y-2 border-t border-line py-3 wrap-anywhere" disabled={disabled}>
      <legend className="pr-2 font-medium">
        {t("{name} · source {ref}", { name, ref: author.key.slice(-6) })}
      </legend>
      <p className="text-sm text-fg2">{t("Shared messages · {n}", { n: author.messages })}</p>
      {author.assigned > 0 && <p>{t("Tasks assigned during this move · {n}", { n: author.assigned })}</p>}
      {matched ? (
        <p role="status">{t("Matched with {name}", { name: label(matched) })}</p>
      ) : author.ended ? (
        <p>{t("This match ended. Review any remaining assignments on the Work board.")}</p>
      ) : !author.tasks.length ? (
        <p className="text-fg2">
          {author.unavailable
            ? t("Tasks that changed or were set aside will stay as they are · {n}", { n: author.unavailable })
            : t("No open tasks to assign.")}
        </p>
      ) : (
        <>
          <div>
            <p>{t("Open tasks to assign")}</p>
            <ul className="list-disc pl-5">
              {author.tasks.map((title, i) => (
                <li key={i}>{title}</li>
              ))}
            </ul>
          </div>
          {author.unavailable > 0 && (
            <p>
              {t("Tasks that changed or were set aside will stay as they are · {n}", {
                n: author.unavailable,
              })}
            </p>
          )}
          {author.deferred && <p role="status">{t("Saved for later. No tasks were assigned.")}</p>}
          {ambiguous && (
            <p>
              {t(
                "Several teammates have this name. Check the work and match the device ID in Phones and computers.",
              )}
            </p>
          )}
          {matches.length > 0 && !candidates.some((p) => same(p.name)) && (
            <p>
              {t(
                "Everyone with this name is already matched. Check access before inviting another teammate.",
              )}
            </p>
          )}
          {!matches.length && (
            <p>
              {t(
                "No matching name here. If this teammate needs access, invite them separately and return after they join.",
              )}
            </p>
          )}
          {!team.held && (
            <div className="flex flex-wrap items-end gap-2">
              {candidates.length > 0 && (
                <>
                  <label className="grid min-w-0 gap-1 text-sm">
                    {t("Teammate in this business")}
                    <select
                      className="max-w-full min-w-0 rounded border border-line bg-surface p-2"
                      value={key}
                      onChange={(e) => setKey(e.target.value)}
                    >
                      <option value="">{t("Choose a teammate")}</option>
                      {candidates.map((person) => (
                        <option key={person.key} value={person.key}>
                          {label(person)}
                        </option>
                      ))}
                    </select>
                  </label>
                  <Button disabled={!key} onClick={() => decide(key)}>
                    {t("Match and assign listed tasks")}
                  </Button>
                </>
              )}
              {!author.deferred && <Button onClick={() => decide()}>{t("Decide later")}</Button>}
            </div>
          )}
        </>
      )}
    </fieldset>
  );
}

export function TransferredTeam({ name }: { name: string }) {
  const list = useOp(
    "transfer.review_team",
    {},
    { topics: ["workspaces", "holds", "transfers", "routines"] },
  );
  const save = useAction("transfer.match_author", { quiet: true });
  const team = list.data;
  const refresh = () => void list.refetch();
  if (!team && !list.error) return null;
  const used = new Set(team?.authors.filter((a) => a.assigned > 0).map((a) => a.matched));
  const candidates = team?.candidates.filter((p) => !used.has(p.key)) ?? [];
  return (
    <Section title={t("Review the team after moving {name}", { name })}>
      {team && (
        <>
          <p>
            {t("Brought in · {agents} agents · {files} files · {tasks} tasks · {messages} messages", {
              agents: team.agents,
              files: team.files,
              tasks: team.tasks,
              messages: team.messages,
            })}
          </p>
          {team.paused_routines.length > 0 && (
            <p className="mt-1 wrap-anywhere">
              {t("Paused routines · {names}", { names: team.paused_routines.join(", ") })}
            </p>
          )}
          <p className="my-2 text-fg2">
            {t(
              "A match assigns only the tasks listed below. It gives no access and does not change who wrote earlier messages.",
            )}
          </p>
          {team.held && <p>{t("Switch on the workspace before matching teammates.")}</p>}
          <div className="my-3 flex flex-wrap items-center gap-3">
            <Link className="text-accent-text underline" to={settingPath("paired-devices")}>
              {t("Review access or invite a teammate")}
            </Link>
            <Button
              disabled={save.isPending}
              busy={list.isFetching}
              onClick={() => {
                save.reset();
                refresh();
              }}
            >
              {t("Check team again")}
            </Button>
          </div>
          {team.authors.map((author) => (
            <Author
              key={team.seen + author.key}
              team={team}
              candidates={candidates}
              author={author}
              disabled={save.isPending || list.isFetching}
              decide={(key) =>
                save.mutate(
                  {
                    seen: team.seen,
                    author: author.key,
                    choice: key ? { action: "match", key } : { action: "defer" },
                  },
                  { onSettled: refresh },
                )
              }
            />
          ))}
        </>
      )}
      {(save.error || list.error) && <ErrorNote error={(save.error || list.error)!} />}
      {!team && <Button onClick={refresh}>{t("Check team again")}</Button>}
    </Section>
  );
}
