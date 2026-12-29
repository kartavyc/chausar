import { ChevronLeft, ChevronRight } from "lucide-react";
import { useState } from "react";
import type { PostView } from "@/contracts";
import { useOp } from "@/engine";
import { locale, t } from "@/i18n";
import { Button, Empty, IconButton, List, Load, Page, Row, Section, StateLabel, dayLabel } from "@/kit";
import { useMay } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { PostReview } from "./review";
import { Channels } from "./channels";
import { ByHand } from "./hand";
import { PostDialog } from "./post";
import { Yes } from "./yes";
import { Write } from "./write";
import { POST_STATES, first, hm, stateOf } from "./words";

const monthOf = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
};
const parse = (month: string): [number, number] => {
  const [y = 1970, m = 1] = month.split("-").map(Number);
  return [y, m];
};
const shift = (month: string, by: number) => {
  const [y, m] = parse(month);
  return monthOf(new Date(y, m - 1 + by, 15).getTime());
};
const label = (month: string) => {
  const [y, m] = parse(month);
  return new Intl.DateTimeFormat(locale(), { month: "long", year: "numeric" }).format(new Date(y, m - 1, 1));
};

/** The month's posts, what to post by hand today, and where posts can go. */
export default function PostsScreen() {
  return (
    <Page title={t("Posts")} width="wide" actions={<WriteButton />}>
      <Posts />
    </Page>
  );
}

export function WriteButton() {
  const [writing, setWriting] = useState(false);
  const may = useMay("social.schedule");
  if (!may) return null;
  return (
    <>
      <Button kind="primary" onClick={() => setWriting(true)}>
        {t("Write a post")}
      </Button>
      {writing && <Write onClose={() => setWriting(false)} />}
    </>
  );
}

/** Everything on this screen, so Content can show it as one of its own views. */
export function Posts() {
  const [at, setAt] = useQueryValue("month");
  const [today] = useState(() => monthOf(Date.now()));
  const month = at && /^\d{4}-\d{2}$/.test(at) ? at : today;
  const posts = useOp("social.month", { month }, { keep: true });
  // What is left to post by hand is above; it is not said twice.
  const hand = new Set((useOp("social.today", {}).data ?? []).map((i) => i.post.id));
  const [open, setOpen] = useState<string | null>(null);
  const [asking, setAsking] = useState<PostView[] | null>(null);
  const may = useMay("social.approve");
  return (
    <div className="flex flex-col gap-8">
      <ByHand />
      <Section
        title={label(month)}
        aside={
          <div className="flex items-center gap-1">
            <IconButton
              icon={ChevronLeft}
              size="sm"
              kind="plain"
              label={t("Previous month")}
              onClick={() => setAt(shift(month, -1))}
            />
            <Button
              size="sm"
              onClick={() => setAt(null)}
              why={month === today ? t("This is this month") : undefined}
            >
              {t("This month")}
            </Button>
            <IconButton
              icon={ChevronRight}
              size="sm"
              kind="plain"
              label={t("Next month")}
              onClick={() => setAt(shift(month, 1))}
            />
          </div>
        }
      >
        {posts.isSuccess && !posts.isPlaceholderData && posts.data.month === month && (
          <PostReview key={month} month={posts.data} previous={[1, 2, 3, 4].map((n) => shift(month, -n))} />
        )}
        <Load
          query={posts}
          rows={3}
          isEmpty={(v) => v.posts.filter((p) => !hand.has(p.id)).length === 0}
          empty={<Empty title={t("No posts this month")} />}
        >
          {(v) => {
            const waiting = v.posts.filter(
              (p) =>
                p.connection_id &&
                ["draft", "needs_yes", "failed"].includes(p.state) &&
                p.problems.length === 0,
            );
            return (
              <div className="flex flex-col gap-4">
                {may && waiting.length > 0 && (
                  <div className="flex items-center justify-between gap-3">
                    <p className="text-fg2">
                      {waiting.length === 1
                        ? t("One post waits for your yes.")
                        : t("{n} posts wait for your yes.", { n: waiting.length })}
                    </p>
                    <Button kind="primary" onClick={() => setAsking(waiting)}>
                      {waiting.length === 1 ? t("Read it and say yes") : t("Read them and say yes")}
                    </Button>
                  </div>
                )}
                {[
                  ...Map.groupBy(
                    v.posts.filter((p) => !hand.has(p.id)),
                    (p) => dayLabel(p.due_at),
                  ),
                ].map(([day, list]) => (
                  <section key={day} aria-label={day} className="flex flex-col gap-1">
                    <h3 className="text-sm font-medium text-fg2">{day}</h3>
                    <List>
                      {list.map((p) => (
                        <Row
                          key={p.id}
                          title={first(p.text) || t("A picture")}
                          sub={[hm(p.due_at), p.platform, p.account ?? t("You post it by hand")].join(" · ")}
                          meta={<StateLabel state={stateOf(p)} words={POST_STATES} />}
                          onOpen={() => setOpen(p.id)}
                          stack
                        />
                      ))}
                    </List>
                  </section>
                ))}
              </div>
            );
          }}
        </Load>
      </Section>
      <Channels />
      {open && <PostDialog id={open} onClose={() => setOpen(null)} />}
      {asking && <Yes posts={asking} onClose={() => setAsking(null)} />}
    </div>
  );
}
