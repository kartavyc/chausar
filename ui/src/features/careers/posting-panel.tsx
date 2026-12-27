import type { Application } from "@/contracts";
import { type Output, useOp } from "@/engine";
import { t } from "@/i18n";
import { Load, StateLabel, Status, date } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { ROLE, TOPICS } from "./words";

type Sighting = {
  posting_url: string;
  source_url?: string | null;
  platform?: string | null;
  first_seen_at?: number | null;
  last_seen_at: number;
  withdrawn_at?: number | null;
};

export type PostingDetail = Output<"careers.role"> & { revision?: number; sightings?: Sighting[] };
type VacancyProblem = "changed" | "unavailable" | "choice";

export const vacancyProblem = (a: Application) =>
  (a as Application & { vacancy_problem?: VacancyProblem | null }).vacancy_problem;

export function vacancyMessage(problem: VacancyProblem) {
  switch (problem) {
    case "changed":
      return t("The job posting changed after this application was prepared.");
    case "unavailable":
      return t("This job is no longer open for applications.");
    case "choice":
      return t("The candidate has not chosen this role.");
  }
}

export function usePosting(id?: string | null) {
  return useOp("careers.role", { id: id ?? "" }, { topics: TOPICS, enabled: !!id });
}

export default function PostingPanel({ id }: PanelProps) {
  const query = usePosting(id);
  const job = query.data;
  return (
    <Panel title={job ? `${job.title}, ${job.company}` : t("Job posting")}>
      <Load query={query}>
        {(r) => (
          <div className="flex flex-col gap-5">
            <div className="flex flex-col items-start gap-1">
              <StateLabel state={r.state} words={ROLE} />
              <p className="text-sm text-mute">
                {[r.city, t("Posted {day}", { day: date(r.posted_at) })].filter(Boolean).join(" · ")}
              </p>
            </div>
            <PostingSources job={r} />
            {r.text && <p className="whitespace-pre-wrap wrap-anywhere">{r.text}</p>}
          </div>
        )}
      </Load>
    </Panel>
  );
}

export function PostingSources({ job }: { job: PostingDetail }) {
  return (
    <section className="flex flex-col gap-2">
      <h3 className="font-semibold">{t("Posting sources")}</h3>
      <div className="flex flex-col gap-1">
        <p className="text-sm text-mute">{t("Posting link")}</p>
        <SourceLink url={job.url} />
      </div>
      {job.sightings?.length ? (
        <ul className="flex flex-col divide-y divide-line">
          {job.sightings.map((s) => (
            <li key={JSON.stringify(s)} className="flex flex-col items-start gap-1 py-2 text-sm">
              <p>
                {s.source_url
                  ? (BOARD[s.platform ?? ""] ?? t("Careers website"))
                  : s.platform
                    ? t("Added from a posting link")
                    : t("Earlier record")}
              </p>
              {s.source_url && <SourceLink url={s.source_url} />}
              {s.posting_url !== job.url && s.posting_url !== s.source_url && (
                <SourceLink url={s.posting_url} />
              )}
              <p className="text-mute">
                {s.first_seen_at == null
                  ? t("Last seen {day}", { day: date(s.last_seen_at) })
                  : t("First seen {first} · Last seen {last}", {
                      first: date(s.first_seen_at),
                      last: date(s.last_seen_at),
                    })}
              </p>
              {s.withdrawn_at != null && (
                <Status tone="trouble">
                  {t("Removed from this source {day}", { day: date(s.withdrawn_at) })}
                </Status>
              )}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-mute">{t("First seen {day}", { day: date(job.first_seen_at) })}</p>
      )}
    </section>
  );
}

function SourceLink({ url }: { url: string }) {
  const parsed = URL.canParse(url) ? new URL(url) : null;
  return parsed && ["https:", "http:"].includes(parsed.protocol) && !parsed.username && !parsed.password ? (
    <a
      className="text-sm text-link underline wrap-anywhere"
      href={parsed.href}
      target="_blank"
      rel="noreferrer"
    >
      {url}
    </a>
  ) : (
    <span className="text-sm text-mute wrap-anywhere">{url}</span>
  );
}

const BOARD: Record<string, string> = {
  greenhouse: "Greenhouse",
  lever: "Lever",
  ashby: "Ashby",
  smartrecruiters: "SmartRecruiters",
  workable: "Workable",
  recruitee: "Recruitee",
};
