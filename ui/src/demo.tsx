// Standalone sample. Import neither the engine nor the user's local preferences.
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { CalendarDays, Check, Clock3, Inbox, Mail, RotateCcw } from "lucide-react";
import { hi } from "./features/start/hi";
import { requests, useSampleSchedule } from "./features/start/sample-schedule";
import mark from "../public/icon.svg?inline";
import "./styles/base.css";

function Demo() {
  const { view, show, slot, setSlot, priority, setPriority, accepted, inside, reset } = useSampleSchedule();
  const [hindi, setHindi] = useState(false);
  function say(en: keyof typeof hi, vars: Record<string, string | number> = {}) {
    return (hindi ? hi[en] : en).replace(/\{(\w+)\}/g, (_, k: string) => String(vars[k]));
  }
  return (
    <main className="h-full overflow-y-auto">
      <div className="mx-auto max-w-3xl px-4 pb-10 sm:px-8">
        <header className="flex items-center gap-2 py-6">
          <img width={25} height={25} src={mark} alt="" />
          <strong className="mr-auto text-lg">Chausar</strong>
          <button
            className="rounded-lg px-3 py-2 hover:bg-hover"
            onClick={() => {
              document.documentElement.lang = hindi ? "en" : "hi";
              setHindi(!hindi);
            }}
            lang={hindi ? "en" : "hi"}
          >
            {hindi ? "English" : "हिन्दी"}
          </button>
          <button
            className="inline-flex items-center gap-2 rounded-lg border bg-surface px-3 py-2 hover:bg-hover"
            onClick={reset}
          >
            <RotateCcw size={15} aria-hidden />
            {say("Reset example")}
          </button>
        </header>
        <h1 className="mt-5 text-3xl">{say("Which interviews fit?")}</h1>
        <p className="mt-2 max-w-xl text-fg2">
          {say("Four sample requests for Tuesday, 45 minutes each. This example uses no AI or account data.")}
        </p>
        <nav className="my-6 flex justify-between border-b">
          {(
            [
              ["inbox", say("Invites"), Inbox],
              ["schedule", hindi ? "समय तय करें" : "Schedule", CalendarDays],
              ["replies", hindi ? "जवाब" : "Replies", Mail],
            ] as const
          ).map(([v, label, Icon], i) => (
            <button
              key={v}
              aria-pressed={view === v}
              onClick={() => show(v)}
              className="flex flex-1 flex-col items-center justify-center gap-1 border-b-2 border-transparent py-3 text-mute transition-colors hover:bg-inner aria-pressed:border-accent aria-pressed:font-semibold aria-pressed:text-accent-text sm:flex-row sm:gap-2"
            >
              <Icon size={18} aria-hidden />
              {i + 1}. {label}
            </button>
          ))}
        </nav>
        {view === "schedule" && (
          <fieldset className="mb-5 flex flex-wrap gap-2">
            <legend className="mb-2 font-medium">{say("When are you free?")}</legend>
            {(
              [
                ["morning", "Morning"],
                ["afternoon", "Afternoon"],
                ["evening", "Evening"],
              ] as const
            ).map(([value, label]) => (
              <button
                key={value}
                aria-pressed={slot === value}
                className="rounded-lg border px-3 py-2 hover:bg-hover aria-pressed:border-fg aria-pressed:bg-fg aria-pressed:text-bg"
                onClick={() => setSlot(value)}
              >
                {say(label)}
              </button>
            ))}
          </fieldset>
        )}
        <p role="status" className="py-2 font-medium">
          {view === "inbox"
            ? say("Tuesday’s invitations")
            : say("Can confirm {fit} · Reschedule {move}", {
                fit: accepted.length,
                move: requests.length - accepted.length,
              })}
        </p>
        <ul className="divide-y border-y">
          {requests.map((r) => {
            const keep = accepted.includes(r),
              clash = !keep && inside(r);
            const body =
              view === "inbox"
                ? say("Can you meet on Tuesday at {time} for 45 minutes?", { time: r.at })
                : view === "replies"
                  ? say(
                      keep
                        ? "Thank you. Tuesday at {time} works for me."
                        : "I can’t make Tuesday at {time}. Could we find another time?",
                      { time: r.at },
                    )
                  : keep
                    ? say("Fits your schedule")
                    : clash
                      ? say("Overlaps with {name}", { name: priority.name })
                      : say("Outside your hours");
            return (
              <li key={r.name} className="flex flex-wrap items-center gap-x-5 gap-y-2 py-4">
                {view === "schedule" && <span className="font-medium tabular-nums">{r.at}</span>}
                <div className="flex-1 basis-40">
                  <strong>{view === "replies" ? say("Draft for {name}", { name: r.name }) : r.name}</strong>
                  <p className="flex items-center gap-1 text-fg2">
                    {view === "schedule" &&
                      (keep ? <Check size={15} aria-hidden /> : <Clock3 size={15} aria-hidden />)}
                    {body}
                  </p>
                </div>
                {view === "schedule" && clash && (
                  <button
                    className="rounded-lg border bg-surface px-3 py-2 font-medium hover:bg-hover"
                    onClick={() => setPriority(r)}
                  >
                    {say("Keep {name} instead", { name: r.name })}
                  </button>
                )}
              </li>
            );
          })}
        </ul>
        <div className="mt-6 flex flex-wrap items-center justify-between gap-4">
          <p className="max-w-md text-fg2">
            {say("These sample replies stay here. Nothing is sent or booked.")}
          </p>
          {view !== "replies" && (
            <button
              className="rounded-lg bg-accent px-4 py-2.5 font-semibold text-accent-ink hover:bg-accent-strong"
              onClick={() => show(view === "schedule" ? "replies" : "schedule")}
            >
              {view === "inbox" ? (hindi ? "समय जाँचें" : "Check times") : hindi ? "मसौदे देखें" : "Review drafts"}
            </button>
          )}
        </div>
      </div>
    </main>
  );
}
document.documentElement.dataset.theme = matchMedia("(prefers-color-scheme: dark)").matches
  ? "dark"
  : "light";
createRoot(document.getElementById("root")!).render(<Demo />);
