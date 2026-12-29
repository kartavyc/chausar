import { useQueries } from "@tanstack/react-query";
import { useState } from "react";
import type { Month, PostResult } from "@/contracts";
import { opQuery, useCall, useHasAll, useCurrentServer, useEngine, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, Field, Select, count, date, full, percent, Waiting } from "@/kit";
import { useMay } from "@/shell/role";
import { PostDialog } from "./post";
import {
  ReadingDialog,
  ReadingSummary,
  reported,
  sourceNames,
  metricNames,
  postName,
  windowName,
} from "./reading";
import {
  ambiguousTags,
  baseline,
  day,
  matchingPosts,
  highest,
  metrics,
  posted,
  rate,
  validReading,
  type Reading,
  type Result,
  type RateMetric,
} from "./results";

export function PostReview({ month, previous }: { month: Month; previous: string[] }) {
  const [open, setOpen] = useState(false);
  const server = useCurrentServer();
  const ws = useWorkspace();
  const may = useMay("social.results");
  const has = useHasAll(["social.results", "social.save_result", "social.remove_result"]);
  const me = useOp("people.me", {});
  if (!has || !may || me.error || !me.data?.host_owner) return null;
  const scope = JSON.stringify(["post-results", server.id, ws.id, me.data.role, me.data.device_id]);
  const hasPosts = month.posts.some((p) => posted(p) && p.workspace_id === ws.id);
  return (
    <details onToggle={(e) => setOpen(e.currentTarget.open)} className="border-b border-line py-2">
      <summary className="cursor-pointer font-medium">{t("Review post results")}</summary>
      {open &&
        (hasPosts ? (
          <Review key={scope} name={month.month} previous={previous} />
        ) : (
          <p className="py-3 text-fg2">{t("Choose a month with published posts to review their results.")}</p>
        ))}
    </details>
  );
}

function Review({ name, previous }: { name: string; previous: string[] }) {
  const engine = useEngine();
  const call = useCall();
  const ws = useWorkspace().id;
  const [chosen, choose] = useState("");
  const [days, setDays] = useState<1 | 7>(7);
  // Keep the exact version opened, even if another window changes the live query.
  const [editing, edit] = useState<{ row: PostResult; existing?: Reading }>();
  const query = useOp("social.results", { month: name, days }, { topics: ["connections"] });
  const rows = (query.data ?? []).filter(({ post }) => posted(post) && post.workspace_id === ws);
  function read(items: PostResult[]): Result[] {
    return items.flatMap(({ post, reading, blocked, owner_entered, ambiguous_tag, saved_at }) =>
      owner_entered &&
      !blocked &&
      post.workspace_id === ws &&
      reading?.days === days &&
      validReading(reading, post, saved_at ?? 0)
        ? [{ post, reading, ambiguous: ambiguous_tag }]
        : [],
    );
  }
  const month = read(rows);
  const recorded = new Map(month.map(({ post, reading }) => [post.id, reading]));
  function label(p: PostResult["post"]) {
    const saved = recorded.get(p.id);
    const at = saved?.published ?? p.said_posted_at ?? p.done_at;
    return [
      postName(p),
      p.platform,
      p.client,
      p.account ?? saved?.account,
      at && Number.isFinite(new Date(at).getTime()) ? full(at) : null,
    ]
      .filter(Boolean)
      .join(" · ");
  }
  const row = rows.find((r) => r.post.id === chosen) ?? rows.find((r) => r.owner_entered) ?? rows[0];
  const current = month.find((item) => item.post.id === row?.post.id);
  const latest =
    current &&
    month
      .filter((item) => matchingPosts(item, [current]).length)
      .sort((a, b) => b.reading.published - a.reading.published)[0];
  const past = useQueries({
    queries: current
      ? previous.map((month) => opQuery(engine, ws, "social.results", { month, days }, ["connections"]))
      : [],
  });
  const unavailable = past.some((q) => q.isError);
  const loaded = past.every((q) => q.isSuccess);
  const results = month.concat(...past.map((q) => (q.isSuccess ? read(q.data) : [])));
  const canOpen = useMay("social.get");
  const [show, setShow] = useState(false);
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  if (!query.data) return <Waiting />;
  if (!row) return <p>{t("Choose a month with published posts to review their results.")}</p>;
  const { post } = row;
  return (
    <div className="@container space-y-4 py-4">
      <div className="flex flex-wrap items-end gap-2">
        <Field label={t("Measurement window")}>
          <Select
            value={String(days)}
            options={[1, 7].map((d) => ({ value: String(d), label: windowName(d) }))}
            onChange={(v) => {
              choose(post.id);
              setDays(v === "1" ? 1 : 7);
            }}
          />
        </Field>
        <Field className="min-w-0 flex-auto @min-[30rem]:flex-1" label={t("Published post")}>
          <Select
            value={post.id}
            onChange={(id) => {
              choose(id);
              setShow(false);
            }}
            options={rows.map(({ post: p }) => ({
              value: p.id,
              label: label(p),
              hint: recorded.has(p.id) ? t("Results added") : undefined,
            }))}
          />
        </Field>
        {(!row.blocked || row.owner_entered) && (
          <Button size="sm" onClick={() => edit({ row, existing: current?.reading })}>
            {row.blocked ? t("Remove results") : current ? t("Edit results") : t("Add results")}
          </Button>
        )}
      </div>
      <p className="text-sm text-mute">
        {t(
          "Results for {n} of {total} published posts this month. Only the owner on this computer can review them.",
          { n: count(month.length), total: count(rows.length) },
        )}
      </p>
      {latest && (
        <Button size="sm" onClick={() => choose(latest.post.id)}>
          {t("Compare with the latest match")}
        </Button>
      )}
      {row.blocked ? (
        <p role="alert">
          {t(
            "These results are unavailable. Check the original account and reopen the review. You can still remove saved results.",
          )}
        </p>
      ) : current ? (
        <Comparison
          key={row.revision}
          current={current}
          results={results}
          loaded={loaded}
          unavailable={unavailable}
        />
      ) : (
        <p className="text-fg2">
          {t(
            "Add the counts you have from post analytics or tagged enquiries. No account connection is needed.",
          )}
        </p>
      )}
      {current && row.saved_at && (
        <p className="text-sm text-mute">{t("Saved {date}", { date: full(row.saved_at) })}</p>
      )}
      {canOpen && (
        <Button kind="ghost" size="sm" onClick={() => setShow(true)}>
          {t("Read the post")}
        </Button>
      )}
      {show && canOpen && <PostDialog id={post.id} onClose={() => setShow(false)} />}
      {editing && (
        <ReadingDialog
          post={editing.row.post}
          days={days}
          removeOnly={editing.row.blocked}
          existing={editing.existing}
          onClose={() => {
            edit(undefined);
            void query.refetch();
          }}
          onSave={async (reading) => {
            const key = { id: editing.row.post.id, days, revision: editing.row.revision };
            if (reading) await call("social.save_result", { key, reading });
            else await call("social.remove_result", key);
            choose(key.id);
            edit(undefined);
            await query.refetch();
          }}
        />
      )}
    </div>
  );
}

function number(value: number | null) {
  return value === null ? t("Not reported") : count(value);
}

function ratio(value: number) {
  return value > 0 && value < 0.0001 ? t("Less than 0.01%") : percent(value, 2);
}

function Comparison({
  current,
  results,
  loaded,
  unavailable,
}: {
  current: Result;
  results: Result[];
  loaded: boolean;
  unavailable: boolean;
}) {
  const { reading: r } = current;
  const names = metricNames();
  const columns = ["enquiries", "visits", "saves", "reach", "views"] as const;
  const other = loaded ? matchingPosts(current, results) : [];
  const ambiguous = ambiguousTags(results);
  const cohort = [current, ...other];
  const highlights = metrics.flatMap((metric) => {
    const top = highest(cohort, metric, ambiguous);
    return top
      ? [
          t("{metric} · {n} for “{post}”", {
            metric: names[metric],
            n: number(top.reading.counts[metric]),
            post: postName(top.post),
          }),
        ]
      : [];
  });
  const prior = other.map((item) => item.reading);
  const typical = (metric: RateMetric) => baseline(r, prior, metric, ambiguous);
  const visits = typical("visits"),
    saves = typical("saves");
  const checkTag = ambiguous.has(r.tag);
  const advice =
    r.delivery === "mixed"
      ? t(
          "Record two unpaid posts separately. Use the same offer and a different form tag for each. Compare enquiries over the same period.",
        )
      : checkTag || r.counts.enquiries === null
        ? t(
            "Use a different form tag for each of two similar posts. Count distinct requests for a price or appointment over the same period.",
          )
        : visits !== null && rate(r, "visits")! < visits
          ? t(
              "Check the link first. Next time, change only the last line to say what happens after a click. Compare tagged visits per 100 accounts reached.",
            )
          : saves !== null && rate(r, "saves")! < saves
            ? t(
                "Turn the same advice into a three-step checklist. Keep the offer and closing line fixed and compare saves per 100 accounts reached.",
              )
            : t(
                "Try opening with a customer’s question instead of the product name. Keep the offer, format and closing line fixed. Compare tracked enquiries after the same interval.",
              );
  return (
    <div className="space-y-3">
      <ReadingSummary post={current.post} reading={r} checkTag={checkTag} />
      {highlights.length > 0 && (
        <div className="space-y-1">
          <h3 className="font-medium">
            {t("Highest reported counts")} · {tn(cohort.length, "1 post", "{n} posts")}
          </h3>
          <ul className="text-sm wrap-anywhere">
            {highlights.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
      )}
      {loaded && (
        <>
          <h3 className="font-medium">{t("What to try next")}</h3>
          <p>{advice}</p>
        </>
      )}
      {r.delivery === "mixed" ? (
        <p>{t("Separate paid and unpaid results before comparing posts.")}</p>
      ) : unavailable ? (
        <p>{t("Earlier posts could not be checked. Reopen the review to try again.")}</p>
      ) : !loaded ? (
        <p role="status">{t("Checking earlier posts…")}</p>
      ) : (
        <>
          <h3 className="font-medium">
            {tn(other.length, "1 comparable earlier post", "{n} comparable earlier posts")}
          </h3>
          <p className="text-sm text-fg2">
            {t(
              "Up to five earlier posts in 90 days with the same account, platform, client, offer, format, distribution and window.",
            )}
          </p>
          {other.length > 0 && (
            <details>
              <summary className="cursor-pointer font-medium">
                {t("Counts and sources for {n} posts", { n: count(cohort.length) })}
              </summary>
              <div className="overflow-x-auto">
                <table className="nums w-full text-right text-sm">
                  <thead>
                    <tr>
                      <th scope="col" className="text-left">
                        {t("Post")}
                      </th>
                      {columns.map((k) => (
                        <th key={k} scope="col" className="px-2">
                          {names[k]}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {cohort.map(({ post, reading }) => (
                      <tr key={post.id} className="border-t border-line align-top">
                        <th scope="row" className="min-w-32 py-2 text-left font-medium wrap-anywhere">
                          <details>
                            <summary className="cursor-pointer">
                              {date(reading.published)} · {postName(post)}
                            </summary>
                            <div className="font-normal text-fg2">
                              {sourceNames()[reading.source]} · {reading.tag} · {full(reading.published)} →{" "}
                              {full(reading.published + reading.days * day)}
                              {metrics.map((k) => (
                                <p key={k}>
                                  {names[k]} · {reported(reading, k, ambiguous.has(reading.tag))}
                                </p>
                              ))}
                            </div>
                          </details>
                        </th>
                        {columns.map((k) => (
                          <td className="p-2" key={k}>
                            {reported(reading, k, ambiguous.has(reading.tag))}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </details>
          )}
          {(["visits", "saves"] as const).map((metric) => {
            const value = rate(r, metric),
              median = typical(metric);
            return value === null || (metric === "visits" && checkTag) ? null : (
              <p key={metric} className="nums text-sm">
                {t("{metric} per account reached · {n} / {total} ({rate})", {
                  metric: names[metric],
                  n: number(r.counts[metric]),
                  total: number(r.counts.reach),
                  rate: ratio(value),
                })}
                {median !== null && " · " + t("Median of five earlier posts {rate}", { rate: ratio(median) })}
              </p>
            );
          })}
          {visits === null && saves === null && (
            <p className="text-sm text-mute">
              {t(
                "Too early to compare a rate without five earlier counts and at least 200 accounts reached on each post. These are review guidelines.",
              )}
            </p>
          )}
        </>
      )}
    </div>
  );
}
