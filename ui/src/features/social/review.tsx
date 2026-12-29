import { useQueries } from "@tanstack/react-query";
import { useState } from "react";
import type { Month, PostView } from "@/contracts";
import { opQuery, useCurrentServer, useEngine, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Field, Select, count, date, full, percent, useNow } from "@/kit";
import { useMay } from "@/shell/role";
import { readDraft, writeDraft } from "../content/draft";
import { PostDialog } from "./post";
import { ReadingDialog, deliveryNames, metricNames, postName, windowName } from "./reading";
import {
  ambiguousTags,
  baseline,
  day,
  matchingPosts,
  highest,
  metrics,
  posted,
  rate,
  readingKey,
  validReading,
  type Reading,
  type Result,
  type RateMetric,
} from "./results";

export function PostReview({ month, previous }: { month: Month; previous: string[] }) {
  const [open, setOpen] = useState(false);
  const server = useCurrentServer();
  const ws = useWorkspace();
  const may = useMay("social.month");
  const me = useOp("people.me", {});
  if (!may || me.error || !me.data || (!me.data.device_id && me.data.role !== "owner")) return null;
  const scope = JSON.stringify(["post-results", server.id, ws.id, me.data.role, me.data.device_id]);
  const posts = month.posts.filter((p) => posted(p) && p.workspace_id === ws.id).reverse();
  return (
    <details onToggle={(e) => setOpen(e.currentTarget.open)} className="border-b border-line py-2">
      <summary className="cursor-pointer font-medium">{t("Review post results")}</summary>
      {open &&
        (posts.length ? (
          <Review key={scope} posts={posts} previous={previous} scope={scope} />
        ) : (
          <p className="py-3 text-fg2">{t("Choose a month with published posts to review their results.")}</p>
        ))}
    </details>
  );
}

function Review({ posts, previous, scope }: { posts: PostView[]; previous: string[]; scope: string }) {
  const now = useNow();
  const engine = useEngine();
  const ws = useWorkspace().id;
  const [chosen, choose] = useState("");
  const [editing, edit] = useState("");

  function read(items: PostView[]) {
    return items.flatMap((post) => {
      if (!posted(post) || post.workspace_id !== ws) return [];
      const reading = readDraft<Reading>(readingKey(scope, post));
      return validReading(reading, post, now) ? [{ post, reading }] : [];
    });
  }
  const month = read(posts);
  const recorded = new Map(month.map(({ post, reading }) => [post.id, reading]));
  const post = posts.find((p) => p.id === chosen) ?? month[0]?.post ?? posts[0]!;
  const current = month.find((item) => item.post.id === post.id);
  const key = readingKey(scope, post);
  const latest =
    current &&
    month
      .filter((item) => matchingPosts(item, [current]).length)
      .sort((a, b) => b.reading.published - a.reading.published)[0];
  const past = useQueries({
    queries: current ? previous.map((month) => opQuery(engine, ws, "social.month", { month })) : [],
  });
  const unavailable = past.some((q) => q.isError);
  const loaded = past.every((q) => q.isSuccess);
  const results = month.concat(...past.map((q) => (q.isSuccess ? read(q.data.posts) : [])));
  const canOpen = useMay("social.get");
  const [show, setShow] = useState(false);
  return (
    <div className="@container space-y-4 py-4">
      <div className="flex flex-wrap items-end gap-2">
        <Field className="min-w-0 flex-auto @min-[30rem]:flex-1" label={t("Published post")}>
          <Select
            value={post.id}
            onChange={(id) => {
              choose(id);
              setShow(false);
            }}
            options={posts.map((p) => ({
              value: p.id,
              label: [
                date(recorded.get(p.id)?.published ?? p.said_posted_at ?? p.done_at ?? p.due_at),
                p.platform,
                p.client,
                recorded.get(p.id)?.account ?? p.account,
                postName(p),
              ]
                .filter(Boolean)
                .join(" · "),
              hint: recorded.has(p.id) ? t("Results added") : undefined,
            }))}
          />
        </Field>
        <Button size="sm" onClick={() => edit(key)}>
          {current ? t("Edit results") : t("Add results")}
        </Button>
      </div>
      <p className="text-sm text-mute">
        {t(
          "Results for {n} of {total} published posts this month. Your entries stay in this tab until you close it.",
          { n: count(month.length), total: count(posts.length) },
        )}
      </p>
      {latest && (
        <Button size="sm" onClick={() => choose(latest.post.id)}>
          {t("Compare with the latest match")}
        </Button>
      )}
      {current ? (
        <Comparison key={key} current={current} results={results} loaded={loaded} unavailable={unavailable} />
      ) : (
        <p className="text-fg2">
          {t(
            "Add the counts you have from post analytics or tagged enquiries. No account connection is needed.",
          )}
        </p>
      )}
      {canOpen && (
        <Button kind="ghost" size="sm" onClick={() => setShow(true)}>
          {t("Read the post")}
        </Button>
      )}
      {show && canOpen && <PostDialog id={post.id} onClose={() => setShow(false)} />}
      {editing === key && (
        <ReadingDialog
          post={post}
          existing={current?.reading}
          onClose={() => edit("")}
          onSave={(reading) => {
            if (!writeDraft(key, reading)) return false;
            choose(post.id);
            edit("");
            return true;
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
  function reported(reading: Reading, metric: keyof Reading["counts"]) {
    return ambiguous.has(reading.tag) && (metric === "enquiries" || metric === "visits")
      ? t("Source unclear")
      : number(reading.counts[metric]);
  }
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
      <p className="font-medium wrap-anywhere">
        {[r.offer, r.account, r.format, deliveryNames()[r.delivery], windowName(r.days)].join(" · ")}
      </p>
      {checkTag && (
        <p role="alert" className="text-fg2">
          {t("Several posts use this tag. Visits and enquiries cannot be assigned to one post.")}
        </p>
      )}
      <dl className="nums grid grid-cols-2 gap-3 @min-[32rem]:grid-cols-4">
        {metrics.map((k) => (
          <div key={k}>
            <dt className="text-sm text-fg2">{names[k]}</dt>
            <dd className="font-medium">{reported(r, k)}</dd>
          </div>
        ))}
      </dl>
      <div className="text-sm text-fg2 wrap-anywhere">
        <p>
          {t("Entered from {source}", { source: r.source })}
          {r.tag && " · " + t("Tag {tag}", { tag: r.tag })}
        </p>
        <p>
          {full(r.published)} → {full(r.published + r.days * day)} ·{" "}
          {Intl.DateTimeFormat().resolvedOptions().timeZone}
        </p>
        <p>
          {t(
            "Views and impressions can include repeats. Enquiries are entered by hand. Sales are not measured here.",
          )}
        </p>
      </div>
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
                              {reading.source} · {reading.tag} · {full(reading.published)} →{" "}
                              {full(reading.published + reading.days * day)}
                              {metrics.map((k) => (
                                <p key={k}>
                                  {names[k]} · {reported(reading, k)}
                                </p>
                              ))}
                            </div>
                          </details>
                        </th>
                        {columns.map((k) => (
                          <td className="p-2" key={k}>
                            {reported(reading, k)}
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
