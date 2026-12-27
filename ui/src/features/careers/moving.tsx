/**
 * Moving the service over from the old one: bring in its records, run both side by side and compare
 * each day, then the move itself one decision at a time, turning people on a few at a time, and going
 * back if it has to. Every sentence the owner stands behind has its own tick, none ticked to begin
 * with, and what cannot be undone is said before the button.
 */
import { useState } from "react";
import type { Cutover, Day, Gate, Import, Shadow } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Checkbox,
  ErrorNote,
  Field,
  Input,
  List,
  Load,
  Row,
  Section,
  StateIcon,
  Status,
  Textarea,
  date,
  store,
  toast,
  useStore,
  when,
} from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { Frame } from "./frame";
import { CUT, CUT_STEPS, TOPICS } from "./words";

/**
 * Which comparison and which move this workspace is on. The engine has no list of them yet, so the
 * ids are kept on this device until it does.
 */
const kept = store<Record<string, { shadow?: string; move?: string }>>("chausar.careers.moving", {});
const useKept = () => {
  const ws = useWorkspace().id;
  const all = useStore(kept, (v) => v);
  const mine = all[ws] ?? {};
  const set = (v: { shadow?: string; move?: string }) =>
    kept.set((a) => ({ ...a, [ws]: { ...a[ws], ...v } }));
  return [mine, set] as const;
};

export default function MovingScreen() {
  const known = useOwner() !== undefined;
  const can = useCan();
  const [ids] = useKept();
  if (known && !can("careers.import_check"))
    return (
      <Frame>
        <p className="text-fg2">{t("Moving the service over is the owner's to do.")}</p>
      </Frame>
    );
  return (
    <Frame>
      <p className="mb-8 max-w-[60ch] text-fg2 text-pretty">
        {t(
          "First the old service's records are brought in and both run side by side, compared every day. Only after seven clean days in a row can the move begin, and each step of it is your decision.",
        )}
      </p>
      <Imports />
      <SideBySide id={ids.shadow} />
      <Move id={ids.move} shadow={ids.shadow} />
    </Frame>
  );
}

/* 1. Bringing in the old records */

function Imports() {
  const imports = useOp("careers.imports", {}, { topics: TOPICS });
  const [all, setAll] = useState(false);
  return (
    <Section title={t("1. Bring in the old records")}>
      <CheckFolder />
      <Load query={imports} empty={<p className="py-2 text-mute">{t("Nothing brought in yet")}</p>}>
        {(list) => {
          const shown = all ? list : list.slice(0, 3);
          return (
            <>
              <List>
                {shown.map((m) => (
                  <ImportRow key={m.id} m={m} />
                ))}
              </List>
              {list.length > 3 && (
                <Button kind="ghost" size="sm" className="mt-2" onClick={() => setAll(!all)}>
                  {all ? t("Show fewer") : tn(list.length - 3, "Show 1 more", "Show {n} more")}
                </Button>
              )}
            </>
          );
        }}
      </Load>
    </Section>
  );
}

/** Reading a folder of copies changes nothing; it says what bringing them in would do. */
function CheckFolder() {
  const [folder, setFolder] = useState("");
  const [tests, setTests] = useState("");
  const [notice, setNotice] = useState(false);
  const check = useAction("careers.import_check", { quiet: true, onSuccess: () => setFolder("") });
  return (
    <form
      className="mb-4 flex max-w-xl flex-col gap-3"
      onSubmit={(e) => {
        e.preventDefault();
        const refs = tests
          .split(/[\s,]+/)
          .map((r) => r.trim())
          .filter(Boolean);
        check.mutate({ folder: folder.trim(), options: { test_refs: refs, notice_allows_transfer: notice } });
      }}
    >
      <Field
        label={t("Folder with copies of the old databases")}
        hint={t("All seven of them, copied while the old service was running. Reading them changes nothing.")}
      >
        <Input value={folder} onChange={(e) => setFolder(e.target.value)} className="font-mono" />
      </Field>
      <Field label={t("References of your own test accounts there")} optional>
        <Input value={tests} onChange={(e) => setTests(e.target.value)} />
      </Field>
      <Checkbox
        checked={notice}
        onChange={setNotice}
        label={t("The notice people saw when they signed up allows moving their details to a new system")}
      />
      {check.error && <ErrorNote error={check.error} />}
      <div>
        <Button type="submit" busy={check.isPending} why={!folder.trim() && t("Give the folder first")}>
          {t("Read the copies")}
        </Button>
      </div>
    </form>
  );
}

function ImportRow({ m }: { m: Import }) {
  const [open, setOpen] = useState(m.state === "checked");
  const apply = useAction("careers.import_apply", { quiet: true });
  const r = m.report;
  const tone = m.state === "failed" ? "trouble" : m.state === "checked" ? "needs" : "done";
  const word =
    m.state === "checked"
      ? t("Read, not brought in")
      : m.state === "running"
        ? t("Bringing in")
        : m.state === "done"
          ? t("Brought in")
          : t("Stopped");
  return (
    <Row
      stack
      title={<span className="font-mono text-sm">{m.folder}</span>}
      sub={
        r
          ? [
              tn(r.new_rows, "1 new record", "{n} new records"),
              r.ask_first.length > 0 &&
                tn(r.ask_first.length, "1 person needs you first", "{n} people need you first"),
              r.unknown.length > 0 && tn(r.unknown.length, "1 part not read", "{n} parts not read"),
            ]
              .filter(Boolean)
              .join(" · ")
          : m.problem && said(m.problem)
      }
      meta={
        <>
          <span className="text-sm text-mute">{when(m.updated_at)}</span>
          <Status tone={tone}>{word}</Status>
        </>
      }
      onOpen={() => setOpen(!open)}
    >
      {open && r && (
        <div className="flex flex-col gap-3 pb-4 text-sm">
          <p className="text-fg2">
            {r.tables.every((x) => x.matches)
              ? tn(
                  r.tables.length,
                  "Every row of 1 table is accounted for.",
                  "Every row of all {n} tables is accounted for.",
                )
              : t("Some rows are not accounted for: {tables}", {
                  tables: r.tables
                    .filter((x) => !x.matches)
                    .map((x) => x.table)
                    .join(", "),
                })}{" "}
            {t("{n} on the do-not-contact list, {r} refusals and {a} agreements carried over.", {
              n: r.safety.blocks,
              r: r.safety.refusals,
              a: r.safety.agreements,
            })}
          </p>
          {r.ask_first.length > 0 && (
            <div>
              <p className="font-medium">{t("People who need your decision or a fresh yes first")}</p>
              <ul className="mt-1 flex flex-col gap-0.5">
                {r.ask_first.map(([ref, why]) => (
                  <li key={ref}>
                    <span className="font-mono">{ref}</span> {said(why)}
                  </li>
                ))}
              </ul>
            </div>
          )}
          {r.unknown.length > 0 && (
            <p className="text-fg2">
              {t("Not read, because this does not know them: {what}", { what: r.unknown.join(", ") })}
            </p>
          )}
          {m.state === "checked" && (
            <div className="flex flex-col gap-2">
              <p className="text-fg2">
                {t(
                  "Bringing them in adds these people and their records here. It cannot be taken back, but nothing is sent to anyone.",
                )}
              </p>
              {apply.error && <ErrorNote error={apply.error} />}
              <div>
                <Button kind="primary" busy={apply.isPending} onClick={() => apply.mutate({ id: m.id })}>
                  {t("Bring them in")}
                </Button>
              </div>
            </div>
          )}
        </div>
      )}
    </Row>
  );
}

/* 2. Side by side */

function SideBySide({ id }: { id?: string }) {
  const [, set] = useKept();
  const imports = useOp("careers.imports", {}, { topics: TOPICS });
  const done = imports.data?.filter((m) => m.state === "done") ?? [];
  const begin = useAction("careers.shadow_start", { quiet: true, onSuccess: (s) => set({ shadow: s.id }) });
  if (!id)
    return (
      <Section title={t("2. Run both side by side")}>
        <p className="mb-3 max-w-[60ch] text-fg2">
          {t(
            "Each day, the old service's copies are compared with what is here. Nothing is sent from here meanwhile.",
          )}
        </p>
        {begin.error && <ErrorNote className="mb-3" error={begin.error} />}
        <Button
          busy={begin.isPending}
          why={!done.length && t("Bring in the old records first")}
          onClick={() => begin.mutate({})}
        >
          {t("Start comparing")}
        </Button>
      </Section>
    );
  return <ShadowView id={id} latest={done[0]} />;
}

function ShadowView({ id, latest }: { id: string; latest?: Import }) {
  const shadow = useOp("careers.shadow", { id }, { topics: TOPICS });
  const compare = useAction("careers.shadow_compare", { quiet: true });
  const [stopping, setStopping] = useState(false);
  return (
    <Section title={t("2. Run both side by side")}>
      <Load query={shadow}>
        {(s) => {
          const used = s.days.some((d) => d.import_id === latest?.id);
          return (
            <div className="flex flex-col gap-3">
              <p className="text-fg2">
                {s.state === "stopped"
                  ? t("Stopped: {why}", { why: said(s.stopped_why ?? s.explain) })
                  : tn(
                      s.clean_in_a_row,
                      "1 clean day in a row of the 7 needed.",
                      "{n} clean days in a row of the 7 needed.",
                    )}
              </p>
              {s.state === "running" && (
                <div className="flex flex-wrap gap-2">
                  <Button
                    busy={compare.isPending}
                    why={
                      !latest
                        ? t("Bring in today's copies first")
                        : used && t("Bring in today's copies first")
                    }
                    onClick={() => latest && compare.mutate({ id: s.id, import_id: latest.id })}
                  >
                    {t("Compare today's copies")}
                  </Button>
                  {!stopping && (
                    <Button kind="ghost" onClick={() => setStopping(true)}>
                      {t("Stop comparing")}
                    </Button>
                  )}
                </div>
              )}
              {compare.error && <ErrorNote error={compare.error} />}
              {stopping && <StopShadow s={s} onClose={() => setStopping(false)} />}
              {s.days.length > 0 ? (
                <List>
                  {s.days.map((d) => (
                    <DayRow key={d.import_id} d={d} />
                  ))}
                </List>
              ) : (
                <p className="text-mute">{t("No day compared yet")}</p>
              )}
            </div>
          );
        }}
      </Load>
    </Section>
  );
}

function DayRow({ d }: { d: Day }) {
  const [open, setOpen] = useState(!d.clean);
  const off = d.lines.filter((l) => l.verdict !== "same");
  return (
    <Row
      stack
      lead={<StateIcon tone={d.clean ? "done" : "trouble"} />}
      title={date(Date.parse(d.day))}
      sub={
        d.clean
          ? t("Everything that has to match did")
          : tn(off.length, "1 thing differs or was not compared", "{n} things differ or were not compared")
      }
      meta={<span className="text-sm text-mute">{when(d.at)}</span>}
      onOpen={off.length || d.not_compared.length ? () => setOpen(!open) : undefined}
    >
      {open && (off.length > 0 || d.not_compared.length > 0) && (
        <ul className="flex flex-col gap-2 pb-4 text-sm">
          {off.map((l) => (
            <li key={l.what}>
              <p className="flex flex-wrap items-baseline gap-x-2">
                <span className="font-medium first-letter:uppercase">{said(l.what)}</span>
                <Status tone={l.must ? "trouble" : "needs"}>
                  {l.verdict === "different" ? t("Differs") : t("Not compared")}
                </Status>
              </p>
              {l.note && <p className="text-fg2">{said(l.note)}</p>}
              {l.differences.length > 0 && (
                <p className="font-mono text-mute wrap-anywhere">
                  {l.differences.slice(0, 8).join(", ")}
                  {l.differences.length > 8 &&
                    ` ${tn(l.differences.length - 8, "and 1 more", "and {n} more")}`}
                </p>
              )}
            </li>
          ))}
          {d.not_compared.some((x) => !off.some((l) => l.what === x)) && (
            <li className="text-fg2">
              {t("Could not be looked at: {what}", { what: d.not_compared.map((x) => said(x)).join(", ") })}
            </li>
          )}
        </ul>
      )}
    </Row>
  );
}

function StopShadow({ s, onClose }: { s: Shadow; onClose: () => void }) {
  const [why, setWhy] = useState("");
  const stop = useAction("careers.shadow_stop", { quiet: true, onSuccess: onClose });
  return (
    <form
      className="flex max-w-xl flex-col gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (why.trim()) stop.mutate({ id: s.id, why: why.trim() });
      }}
    >
      <Field label={t("Why stop")} hint={t("The days compared so far no longer count. You can start again.")}>
        <Input autoFocus value={why} onChange={(e) => setWhy(e.target.value)} />
      </Field>
      {stop.error && <ErrorNote error={stop.error} />}
      <div className="flex gap-2">
        <Button type="submit" busy={stop.isPending} why={!why.trim() && t("Say why first")}>
          {t("Stop comparing")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}

/* 3. The move */

function Move({ id, shadow }: { id?: string; shadow?: string }) {
  const [, set] = useKept();
  const s = useOp("careers.shadow", { id: shadow ?? "" }, { topics: TOPICS, enabled: !!shadow && !id });
  const begin = useAction("careers.cutover_start", { quiet: true, onSuccess: (x) => set({ move: x.id }) });
  if (!id) {
    const clean = s.data?.clean_in_a_row ?? 0;
    return (
      <Section title={t("3. The move")}>
        <p className="mb-3 max-w-[60ch] text-fg2">
          {t(
            "The old service is stopped, its last records come in, and people are turned on here a few at a time.",
          )}
        </p>
        {begin.error && <ErrorNote className="mb-3" error={begin.error} />}
        <Button
          busy={begin.isPending}
          why={
            !shadow
              ? t("Compare side by side first")
              : clean < 7 &&
                tn(
                  clean,
                  "Needs 7 clean days in a row. 1 so far.",
                  "Needs 7 clean days in a row. {n} so far.",
                )
          }
          onClick={() => begin.mutate({})}
        >
          {t("Begin the move")}
        </Button>
      </Section>
    );
  }
  return <MoveView id={id} />;
}

function MoveView({ id }: { id: string }) {
  const move = useOp("careers.cutover", { id }, { topics: TOPICS });
  return (
    <Load query={move}>
      {(x) => (
        <>
          <Section title={t("3. The move")}>
            <Steps x={x} />
            {x.state === "enabling" && <TurnOn x={x} />}
            {x.next && !["rolled_back", "finished"].includes(x.state) && (
              <Step key={x.state} x={x} gate={x.next} />
            )}
            {x.decisions.length > 0 && <Decisions x={x} />}
          </Section>
          <GoBack x={x} />
        </>
      )}
    </Load>
  );
}

/** Every step, the ones taken ticked and the one it is at marked. */
function Steps({ x }: { x: Cutover }) {
  const at = (CUT_STEPS as readonly string[]).indexOf(x.state);
  return (
    <>
      <ol className="mb-4 flex flex-col gap-1">
        {CUT_STEPS.map((s, i) => (
          <li
            key={s}
            className={i === at ? "font-semibold" : i < at ? "text-fg2" : "text-mute"}
            aria-current={i === at ? "step" : undefined}
          >
            <span className="inline-flex items-center gap-2">
              {i < at ? (
                <StateIcon tone="done" size={14} />
              ) : (
                <span className="inline-block w-3.5 text-center nums">{i + 1}</span>
              )}
              {t(CUT[s] ?? s)}
            </span>
          </li>
        ))}
      </ol>
      {at < 0 && <p className="mb-4 font-semibold">{t(CUT[x.state] ?? x.state)}</p>}
      <p className="mb-4 max-w-[60ch] text-fg2 text-pretty">{said(x.explain)}</p>
    </>
  );
}

/** The step it is at: what it rests on, the sentences to stand behind, and the decision. */
function Step({ x, gate }: { x: Cutover; gate: Gate }) {
  const [ticked, setTicked] = useState<Set<string>>(new Set());
  const [folder, setFolder] = useState("");
  const [note, setNote] = useState("");
  const decide = useAction("careers.cutover_decide", {
    quiet: true,
    onSuccess: (_, v) =>
      toast({ title: v.approve ? t("Step taken") : t("Your no is written down"), tone: "done" }),
  });
  // A refused step comes back with what it rests on now, which is shown in place of the earlier look.
  const shown = (decide.error?.data as { next?: Gate } | undefined)?.next ?? gate;
  const needsFolder = x.state === "frozen" || x.state === "terms_confirmed";
  // Only sentences still on screen count; a code is sent back only when its sentence is ticked.
  const confirmed = shown.confirm.filter((c) => ticked.has(c.code)).map((c) => c.code);
  const all = shown.confirm.length === confirmed.length;
  const bad = shown.checks.filter((c) => !c.ok);
  const go = (approve: boolean) =>
    decide.mutate({
      id: x.id,
      step: x.state,
      approve,
      confirmed,
      note: note.trim() || null,
      folder: needsFolder ? folder.trim() || null : null,
    });
  return (
    <div className="flex max-w-2xl flex-col gap-4 border-t border-line pt-4">
      {shown.checks.length > 0 && (
        <ul className="flex flex-col gap-1.5">
          {shown.checks.map((c) => (
            <li key={c.what} className="flex items-start gap-2">
              <StateIcon tone={c.ok ? "done" : "trouble"} size={15} className="mt-0.5" />
              <span>
                {said(c.what)}
                {c.detail && <span className="block text-sm text-fg2">{said(c.detail)}</span>}
              </span>
            </li>
          ))}
        </ul>
      )}
      {needsFolder && (
        <Field
          label={
            x.state === "frozen"
              ? t("Folder with the copies you just made")
              : t("Folder with a second set of copies, made just now")
          }
        >
          <Input value={folder} onChange={(e) => setFolder(e.target.value)} className="font-mono" />
        </Field>
      )}
      {shown.confirm.length > 0 && (
        <fieldset className="flex flex-col gap-2.5">
          <legend className="mb-1.5 font-medium">{t("Tick only what you can stand behind")}</legend>
          {shown.confirm.map((c) => (
            <Checkbox
              key={c.code}
              checked={ticked.has(c.code)}
              onChange={(v) => {
                const next = new Set(ticked);
                if (v) next.add(c.code);
                else next.delete(c.code);
                setTicked(next);
              }}
              label={said(c.text)}
            />
          ))}
        </fieldset>
      )}
      <Field label={t("Note")} optional>
        <Textarea value={note} onChange={(e) => setNote(e.target.value)} />
      </Field>
      {(UNDO[x.state] ?? null) && <p className="text-fg2">{t(UNDO[x.state]!)}</p>}
      {decide.error && <ErrorNote error={decide.error} />}
      <div className="flex flex-wrap gap-2">
        <Button
          kind="primary"
          busy={decide.isPending && decide.variables?.approve}
          why={
            bad.length
              ? tn(bad.length, "1 thing above is not right yet", "{n} things above are not right yet")
              : needsFolder && !folder.trim()
                ? t("Give the folder first")
                : !all && t("Tick every sentence first")
          }
          onClick={() => go(true)}
        >
          {t("Take this step")}
        </Button>
        <Button kind="ghost" busy={decide.isPending && !decide.variables?.approve} onClick={() => go(false)}>
          {t("I looked and do not agree")}
        </Button>
      </div>
    </div>
  );
}

/** What taking a step does that cannot be taken back, said before the button. */
const UNDO: Record<string, string> = {
  planned: "This ends the side-by-side comparison. From here, the old service has to stay stopped.",
  backed_up: "The last records are brought in. That cannot be taken back.",
  terms_confirmed:
    "Anyone turned on in an earlier try is turned off again, and from here people are turned on by name.",
  live: "After this the old service's data is archived and there is no going back.",
};

/** What going back cannot carry, said before anybody is moved and again before going back. */
const STAYS =
  "If you ever go back, some things stay in Chausar and the old service never learns of them: WhatsApp conversations held here, preferences changed here, CVs and letters made here, and interviews.";

/** One test person first, then up to five at a time. */
function TurnOn({ x }: { x: Cutover }) {
  const people = useOp("careers.candidates", {}, { topics: TOPICS });
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [tested, setTested] = useState(false);
  const enable = useAction("careers.cutover_enable", {
    quiet: true,
    onSuccess: () => {
      setChosen(new Set());
      setTested(false);
    },
  });
  const name = (id: string) => people.data?.find((c) => c.id === id)?.name ?? id;
  const first = x.enabled.length === 0;
  return (
    <div className="mb-4 flex max-w-2xl flex-col gap-3 border-t border-line pt-4">
      <h3 className="font-semibold">{t("Turn people on")}</h3>
      <p className="text-fg2">
        {first
          ? t(
              "Begin with one test person. When a message and an email from here reached them and were right, up to five at a time.",
            )
          : tn(
              x.enabled.length,
              "1 person is looked after from here.",
              "{n} people are looked after from here.",
            )}
      </p>
      {x.still_to_enable.length === 0 ? (
        <p className="text-mute">{t("Everybody is turned on")}</p>
      ) : (
        <fieldset className="flex flex-col gap-2">
          <legend className="sr-only">{t("Who to turn on")}</legend>
          {x.still_to_enable.map((id) => (
            <Checkbox
              key={id}
              checked={chosen.has(id)}
              onChange={(v) => {
                const next = new Set(chosen);
                if (v) next.add(id);
                else next.delete(id);
                setChosen(next);
              }}
              label={name(id)}
            />
          ))}
        </fieldset>
      )}
      {!first && (
        <Checkbox
          checked={tested}
          onChange={setTested}
          label={t("The test person got a message and an email from here, and both were right")}
        />
      )}
      <p className="text-fg2">
        {t("From then on, messages to them go from here and no longer from the old service.")}
      </p>
      <p className="text-fg2">{t(STAYS)}</p>
      {enable.error && <ErrorNote error={enable.error} />}
      <div>
        <Button
          kind="primary"
          busy={enable.isPending}
          why={
            !chosen.size
              ? t("Choose who first")
              : first && chosen.size > 1
                ? t("Only one test person to begin with")
                : chosen.size > 5 && t("Five at most at a time")
          }
          onClick={() =>
            enable.mutate({ id: x.id, candidate_ids: [...chosen], tested: first ? undefined : tested })
          }
        >
          {tn(chosen.size, "Turn on 1 person", "Turn on {n} people")}
        </Button>
      </div>
    </div>
  );
}

function Decisions({ x }: { x: Cutover }) {
  return (
    <div className="mt-6">
      <h3 className="mb-1 font-semibold">{t("Decided so far")}</h3>
      <ol className="flex flex-col gap-1 text-sm">
        {x.decisions.map((d, i) => (
          <li key={i} className="flex justify-between gap-4">
            <span className="text-fg2">
              {d.approved
                ? t("Agreed: {step}", { step: t(CUT[d.gate] ?? d.gate) })
                : t("Did not agree: {step}", { step: t(CUT[d.gate] ?? d.gate) })}
              {d.note && <span className="text-mute"> · {d.note}</span>}
            </span>
            <span className="shrink-0 text-mute nums">{date(d.at)}</span>
          </li>
        ))}
      </ol>
    </div>
  );
}

/* Going back */

function GoBack({ x }: { x: Cutover }) {
  const [why, setWhy] = useState("");
  const [folder, setFolder] = useState("");
  const back = useAction("careers.cutover_roll_back", { quiet: true });
  const out = useAction("careers.cutover_export", { quiet: true });
  if (x.state === "finished" || x.state === "rolled_back") return null;
  if (x.state === "rolling_back")
    return (
      <Section title={t("Going back")}>
        <p className="mb-3 max-w-[60ch] text-fg2">
          {t(
            "Write what changed here into files for the old service, load each into its database of the same name, then take the last step above.",
          )}
        </p>
        <div className="flex max-w-xl flex-col gap-3">
          <Field label={t("An empty folder for the files")}>
            <Input value={folder} onChange={(e) => setFolder(e.target.value)} className="font-mono" />
          </Field>
          {out.error && <ErrorNote error={out.error} />}
          <div>
            <Button
              busy={out.isPending}
              why={!folder.trim() && t("Give the folder first")}
              onClick={() => out.mutate({ id: x.id, folder: folder.trim() })}
            >
              {t("Write the files")}
            </Button>
          </div>
          {out.data && (
            <div className="text-sm">
              <ul className="font-mono">
                {out.data.files.map((f) => (
                  <li key={f}>{f}</li>
                ))}
              </ul>
              {out.data.stays.length > 0 && (
                <p className="mt-2 text-fg2">
                  {t("Stays here only: {what}", { what: out.data.stays.map((s) => said(s)).join("; ") })}
                </p>
              )}
            </div>
          )}
        </div>
      </Section>
    );
  return (
    <Section title={t("Going back")}>
      <div className="flex max-w-xl flex-col gap-3">
        <p className="text-fg2">
          {t(
            "Going back stops Chausar acting for anyone in the service. The old service has to be started again, with files written from here.",
          )}
        </p>
        <p className="text-fg2">{t(STAYS)}</p>
        <Field label={t("Why go back")}>
          <Textarea value={why} onChange={(e) => setWhy(e.target.value)} />
        </Field>
        {back.error && <ErrorNote error={back.error} />}
        <div>
          <Button
            kind="danger"
            busy={back.isPending}
            why={!why.trim() && t("Say why first")}
            onClick={() => back.mutate({ id: x.id, reason: why.trim() })}
          >
            {t("Go back to the old service")}
          </Button>
        </div>
      </div>
    </Section>
  );
}
