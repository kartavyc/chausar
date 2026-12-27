import { CalendarDays, Download } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { WorkspaceYear } from "@/contracts";
import { useHas, useOp, useWorkspace } from "@/engine";
import { locale, t } from "@/i18n";
import { Button, Checkbox, Dialog, Load, Select } from "@/kit";
import { count } from "@/kit/format";

export function YearReview() {
  const [open, setOpen] = useState(false);
  const ws = useWorkspace();
  if (!useHas("conversations.year")) return null;
  return (
    <>
      <Button icon={CalendarDays} aria-label={t("Year in review")} onClick={() => setOpen(true)}>
        <span className="narrow:hidden">{t("Year in review")}</span>
      </Button>
      {open && <Review key={ws.id} close={() => setOpen(false)} name={ws.name} />}
    </>
  );
}
function Review({ name, close }: { name: string; close: () => void }) {
  const [year, choose] = useState<number>();
  const q = useOp("conversations.year", year ? { year } : {}, { topics: ["tasks", "runs", "workspaces"] });
  return (
    <Dialog
      open
      onOpenChange={(v) => {
        if (!v) close();
      }}
      width="lg"
      title={t("Year in review")}
      about={name}
    >
      <Load query={q}>{(y) => <Story key={y.year} y={y} choose={choose} name={name} />}</Load>
    </Dialog>
  );
}
function day(s: string) {
  return new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    month: "short",
    year: "numeric",
    timeZone: "UTC",
  }).format(new Date(s + "T12:00:00Z"));
}
type Stat = [string, number];
function Story({ y, choose, name }: { y: WorkspaceYear; choose: (n: number) => void; name: string }) {
  const [step, set] = useState(0);
  const active = !!(y.messages + y.replies + y.tasks_done + y.runs_done);
  const labels = [t("Rhythm"), t("AI team"), t("Finished work"), t("Share card")];
  const through = t("Through {date}", { date: day(y.through) });
  const peak = Math.max(1, ...y.monthly);
  const stats: Stat[] =
    step === 0
      ? [
          [t("Days with messages"), y.active_days],
          [t("Longest streak in days"), y.longest_streak],
          [t("Chats used"), y.conversations],
        ]
      : step === 1
        ? [
            [t("Agents replying"), y.agents],
            [t("Known models"), y.models],
            [t("Replies without a model name"), y.unlabelled_replies],
          ]
        : [
            [t("Agent runs finished"), y.runs_done],
            [t("Of those, helper runs"), y.helpers_done],
          ];
  return (
    <div className="grid gap-4">
      <div className="flex items-center gap-3 flex-wrap">
        <div className="w-28 shrink-0">
          <Select
            label={t("Review year")}
            value={String(y.year)}
            onChange={(v) => choose(Number(v))}
            options={Array.from({ length: y.current_year - 1969 }, (_, i) => ({
              label: String(y.current_year - i),
              value: String(y.current_year - i),
            }))}
          />
        </div>
        <p className="text-sm">
          {through} · {y.timezone}
        </p>
      </div>
      {!active ? (
        <p>{t("No saved activity for this year. Try another year.")}</p>
      ) : (
        <>
          <div
            className="flex flex-wrap gap-1"
            role="group"
            aria-label={t("Year in review")}
            onKeyDown={(e) => {
              if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
              const buttons = Array.from(e.currentTarget.querySelectorAll("button"));
              const next =
                (buttons.indexOf(e.target as HTMLButtonElement) + (e.key === "ArrowRight" ? 1 : 3)) % 4;
              e.preventDefault();
              set(next);
              buttons[next]?.focus();
            }}
          >
            {labels.map((label, i) => (
              <Button
                key={label}
                kind={i === step ? "primary" : "ghost"}
                aria-pressed={i === step}
                onClick={() => set(i)}
              >
                {label}
              </Button>
            ))}
          </div>
          {step === 3 ? (
            <Share y={y} name={name} through={through} />
          ) : (
            <section
              aria-live="polite"
              className="relative isolate overflow-hidden rounded-xl bg-[#10352e] p-5 text-[#ffffff] sm:p-7"
            >
              {[0, 1, 2, 3].map((i) => (
                <span
                  aria-hidden
                  key={i}
                  className="pointer-events-none absolute -right-8 -top-28 -z-10 rounded-full border border-[#72f0c0]/25"
                  style={{ width: 180 + i * 30, height: 180 + i * 30 }}
                />
              ))}
              <p className="text-sm font-semibold tracking-wider text-[#87f1ca]">
                {y.year} · {labels[step]}
              </p>
              <p className="mt-6 text-[3rem] leading-tight font-semibold tracking-tight">
                {count(step === 0 ? y.messages : step === 1 ? y.replies : y.tasks_done)}
              </p>
              <h3 className="mt-1 text-lg">
                {step === 0 ? t("Messages from people") : step === 1 ? t("AI replies") : t("Tasks completed")}
              </h3>
              {step === 0 && (
                <div className="my-5 flex gap-1 sm:gap-2">
                  {y.monthly.map((n, i) => {
                    const month = new Date(y.year, i, 1);
                    const label = month.toLocaleDateString(locale(), { month: "long" }) + " · " + count(n);
                    const future = i >= Number(y.through.slice(5, 7));
                    return (
                      <div
                        key={i}
                        className="flex min-w-0 flex-1 flex-col items-center gap-1"
                        title={future ? undefined : label}
                      >
                        <div className="flex h-20 w-full items-end rounded bg-[#ffffff]/5">
                          {n > 0 && (
                            <div
                              className="w-full rounded bg-[#87f1ca]"
                              style={{ height: Math.max(3, (100 * n) / peak) + "%" }}
                            />
                          )}
                        </div>
                        <span aria-hidden className="text-xs">
                          {month.toLocaleDateString(locale(), { month: "narrow" })}
                        </span>
                        {!future && <span className="sr-only">{label}</span>}
                      </div>
                    );
                  })}
                </div>
              )}
              <dl className="my-6 flex flex-wrap gap-4">
                {stats.map(([key, n]) => (
                  <div key={key} className="flex min-w-24 flex-1 flex-col-reverse justify-end">
                    <dt className="text-sm text-[#cce5dc]">{key}</dt>
                    <dd className="text-2xl font-semibold">{count(n)}</dd>
                  </div>
                ))}
              </dl>
              <p className="text-sm text-[#cce5dc]">
                {step === 0
                  ? y.peak_day
                    ? t("Busiest day was {date} with {n} messages.", {
                        date: day(y.peak_day),
                        n: count(y.peak_messages),
                      })
                    : t("No messages from people this year.")
                  : step === 1
                    ? t("Only saved chat replies count. Imported history is excluded.")
                    : t("Only tasks still marked done count. Several agent runs can contribute to one task.")}
              </p>
            </section>
          )}
        </>
      )}
    </div>
  );
}

function Share({ y, name, through }: { y: WorkspaceYear; name: string; through: string }) {
  const [named, include] = useState(false);
  const ref = useRef<HTMLCanvasElement>(null);
  const metrics: Stat[] = [
    [t("Messages from people"), y.messages],
    [t("Days with messages"), y.active_days],
    [t("Tasks completed"), y.tasks_done],
    [t("Agent runs finished"), y.runs_done],
  ];
  const title = named ? name : t("Year in review");
  const text = [
    "Chausar · " + y.year,
    title,
    through,
    ...metrics.map(([label, n]) => label + " · " + count(n)),
  ].join("\n");
  useLayoutEffect(() => {
    const c = ref.current?.getContext("2d");
    if (!c) return;
    c.fillStyle = "#10352e";
    c.fillRect(0, 0, 1200, 660);
    c.strokeStyle = "#286757";
    c.lineWidth = 2;
    for (let i = 0; i < 8; i++) {
      c.beginPath();
      c.arc(1110, 40, 66 + i * 27, 0, 2 * Math.PI);
      c.stroke();
    }
    function line(s: string, x: number, b: number, max: number, size: number, green = false) {
      if (!c) return;
      c.fillStyle = green ? "#87f1ca" : "white";
      c.font = "600 " + size + "px system-ui";
      c.fillText(s, x, b, max);
    }
    line("Chausar · " + y.year, 64, 80, 700, 34, true);
    line(title, 64, 169, 1050, 64);
    line(through, 64, 218, 1000, 25);
    metrics.forEach(([label, n], i) => {
      const x = 64 + (i % 2) * 550,
        b = 374 + Math.floor(i / 2) * 174;
      line(count(n), x, b, 516, 83, true);
      line(label, x, b + 46, 516, 30);
    });
  });
  return (
    <div className="grid gap-3">
      <canvas
        className="w-full rounded-xl"
        role="img"
        aria-label={text}
        ref={ref}
        width={1200}
        height={660}
      />
      <Checkbox label={t("Include workspace name")} checked={named} onChange={include} />
      <div className="flex flex-wrap gap-2">
        <Button
          kind="primary"
          icon={Download}
          onClick={() => {
            ref.current?.toBlob((image) => {
              if (!image) return;
              const href = URL.createObjectURL(image);
              Object.assign(document.createElement("a"), {
                href,
                download: "chausar-" + y.year + ".png",
              }).click();
              setTimeout(() => URL.revokeObjectURL(href), 60_000);
            }, "image/png");
          }}
        >
          {t("Download PNG")}
        </Button>
      </div>
      <details>
        <summary className="cursor-pointer text-sm">{t("Select text to copy")}</summary>
        <textarea
          className="mt-2 w-full p-2"
          readOnly
          rows={7}
          value={text}
          onFocus={(e) => e.target.select()}
          aria-label={t("Share card")}
        />
      </details>
    </div>
  );
}
