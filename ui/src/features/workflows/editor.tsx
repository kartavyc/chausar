/** The workflow editor. The canvas and the list are two views of one definition; the panel beside them is shared. */
import { Ellipsis, History, Play, Redo2, Undo2, Keyboard } from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import type { WorkflowDraft, WorkflowProblem, WorkflowView } from "@/contracts";
import { useAction, useCall, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  IconButton,
  Load,
  Menu,
  Page,
  StateLabel,
  confirm,
  toast,
  toastError,
  typing,
  useShortcut,
  useStore,
} from "@/kit";
import { useNarrow, useRoomy } from "@/shell/layout";
import { go, useQueryValue } from "@/shell/router";
import type { ScreenProps } from "@/shell/feature";
import { type PaletteDrag, StepList, StepPopover } from "./add-step";
import { ChooseWay, EditingHelp, type Insertion } from "./insert";
import { useHostDraft, useMay } from "@/shell/role";
import { AskSide, type Request } from "./ask-side";
import { AgentReview } from "./agent-review";
import { agentFocus, suggestionKey } from "./agent-focus";
import { Canvas } from "./canvas";
import { useFile } from "./file";
import {
  type Def,
  type NewStep,
  type Place,
  type Step,
  outlets,
  addStep,
  copy,
  defOf,
  find,
  move,
  paste,
  remove,
} from "./model";
import { notOwners } from "./hands";
import { useNames } from "./names";
import { Preflight } from "./preflight-side";
import { Outline } from "./outline";
import { useLook, useRun } from "./overlay";
import { RunStrip } from "./run-strip";
import { RunsSide } from "./runs-side";
import { SettingsSide } from "./settings-side";
import { type Ask, StartDialog, ready } from "./start-dialog";
import { StepPanel, type Tab } from "./step-panel";
import { TestsSide } from "./tests-side";
import { problemWords } from "./tool-input-words";
import type { ToolDrafts } from "./typed-tool-input";
import { useAgentEdits } from "./use-agent-edits";
import { useEditing } from "./use-editing";
import { VersionPreview } from "./version-preview";
import { VersionsSide } from "./versions-side";
import { type View, viewing } from "./view";
import { workflowWords } from "./words";
import { Hands, LiveButton, ProblemStrip, SavedNote, Tools, useSteps } from "./editor-bits";
import { Clash, KeptCopies, NotSaved } from "./kept-bars";

type SideName = "check" | "runs" | "versions" | "tests" | "settings" | "ask";

export default function WorkflowScreen({ params }: ScreenProps) {
  const q = useOp(
    "workflows.get",
    { id: params.id ?? "" },
    { topics: ["workflows", "providers"], keep: true },
  );
  if (!q.data)
    return (
      <Page title={t("Workflow")} up={{ to: "/workflows", label: t("Workflows") }}>
        <Load query={q}>{() => null}</Load>
      </Page>
    );
  return <Editor key={q.data.id} view={q.data} />;
}

function Editor({ view: w }: { view: WorkflowView }) {
  const e = useEditing(w);
  const { def, change } = e;
  const names = useNames();
  const narrow = useNarrow();
  const roomy = useRoomy();
  const chosen = useStore(viewing, (s) => s.view);
  const as: View = narrow ? "list" : chosen;
  const [picked, setPicked] = useState<string[]>([]);
  const [toolDrafts] = useState(() => new Map<string, ToolDrafts>());
  const [issue, setIssue] = useState<{ problem: WorkflowProblem; config: Step["config"] }>();
  const selected = useMemo(() => picked.filter((id) => find(def, id)), [picked, def]);
  const [side, setSide] = useState<SideName | null>(null);
  const [request, remember] = useState<Request>();
  const [agentDraft, setAgentDraft] = useState<{ base: Def; draft: WorkflowDraft } | null>(null);
  const agentChanges = useMemo(
    () =>
      side === "ask" && agentDraft && e.saving !== "clash"
        ? agentFocus(agentDraft.base, def, agentDraft.draft)
        : [],
    [side, agentDraft, def, e.saving],
  );
  const [preview, setPreview] = useState<{ version: number; hash: string; draft: Def } | null>(null);
  const workspace = useWorkspace();
  const canBrowse = useMay("workflows.versions") && w.workspace_id === workspace.id;
  const edits = useAgentEdits(w, e, canBrowse);
  const [review, setReview] = useState<number>();
  const reviewing = review !== undefined && review === edits?.revision;
  const canRestore = useMay("workflows.restore") && w.state !== "archived";
  const [palette, setPalette] = useState(false);
  const [ask, setAsk] = useState<Ask | null>(null);
  const localDraft = useHostDraft();
  const mayEdit = useMay("workflows.save") || localDraft;
  const [drag, setDrag] = useState<PaletteDrag | null>(null);
  const [route, askRoute] = useState<Insertion>();
  const [help, showHelp] = useState(false);
  const [adding, setAdding] = useState<{ def: Def; place: Place; anchor: HTMLElement } | null>(null);
  const [run, setRun] = useQueryValue("run");
  const [fix, setFix] = useState<string | undefined>();
  const [tab, setTab] = useState<Tab>("result");
  const [connectionFocus, setConnectionFocus] = useState(0);
  const shown = useRun(run);
  const look = useLook(run ? shown.data : undefined, def);
  const call = useCall();
  const file = useFile();
  const errors = e.problems.filter((p) => p.severity === "error");
  // A step that was just added is empty, not wrong. What it lacks is said once the person moves on.
  const [fresh, setFresh] = useState<string | null>(null);
  const problems = e.problems.map(problemWords);
  const shownProblems = problems.filter((p) => p.node !== fresh || p.code !== "missing_input");

  const select = useCallback((ids: string[]) => {
    setPicked(ids);
    setIssue(undefined);
    setFresh((f) => (f && ids.includes(f) ? f : null));
    if (ids.length) setSide(null);
  }, []);
  const inspect = (id: string, problem?: WorkflowProblem) => {
    setTab("setup");
    setFresh(null);
    select([id]);
    const target = find(def, id);
    if (problem && target) setIssue({ problem, config: target.config });
  };
  const add = (step: NewStep, place: Place) => {
    if (!mayEdit) return;
    if (place && "on" in place && !place.via && outlets(step).length > 1) {
      askRoute({ def, step, on: place.on });
      return;
    }
    const x = addStep(def, step, place);
    if (!x.id) {
      toast(
        x.issue === "source_data" || x.issue === "target_data"
          ? t("A data connection does not fit these steps.")
          : x.issue === "crosses_loop"
            ? t("Use After all to keep the next step outside the Repeat.")
            : t("This line changed. Choose it again."),
      );
      return;
    }
    change((current) => (current === def ? x.def : current));
    select([x.id]);
    setFresh(step.existing ? null : x.id);
  };
  const drop = (ids = selected) => {
    if (!ids.length) return;
    change((d) => remove(d, ids));
    setPicked([]);
    toast({
      title: tn(ids.length, "Step removed", "{n} steps removed"),
      action: { label: t("Undo"), run: e.undo },
    });
  };
  const again = (ids = selected) => {
    if (!ids.length) return;
    const x = paste(def, copy(def, ids));
    change(() => x.def);
    select(x.ids);
  };
  const tidy = async () => {
    if (e.credential) return;
    const d = await call("workflows.layout", { definition: def });
    change((now) =>
      move(now, new Map(defOf(d).nodes.map((n) => [n.id, { x: n.position?.x ?? 0, y: n.position?.y ?? 0 }]))),
    );
  };

  // --- starting ---
  const start = useAction("workflows.run", {
    onSuccess: (r) => {
      setRun(r.id, true);
      setSide(null);
    },
  });
  const begin = async (a: Ask) => {
    if (!(await e.flush())) return;
    if (a.from)
      return start.mutate({
        id: w.id,
        definition: def,
        from_node: a.from.node,
        from_run: a.from.run,
        dry_run: a.dry,
      });
    if (ready(def) && a.dry)
      return start.mutate({ id: w.id, definition: def, dry_run: true, until_node: a.until?.id });
    setAsk({ ...a, expectedHash: a.dry ? undefined : e.hash() });
  };

  // --- keyboard ---
  const editable = mayEdit && !reviewing && !route && !help && !(preview && canBrowse);
  const only = editable && (as === "canvas" || selected.length > 0);
  useShortcut("mod+z", (ev) => (typing(ev.target) ? document.execCommand("undo") : e.undo()), editable);
  useShortcut("mod+shift+z", (ev) => (typing(ev.target) ? document.execCommand("redo") : e.redo()), editable);
  useShortcut("backspace", () => drop(), editable && selected.length > 0);
  useShortcut("delete", () => drop(), editable && selected.length > 0);
  useShortcut(
    "escape",
    () => (selected.length ? setPicked([]) : setSide(null)),
    !reviewing && !help && !route && !preview && (selected.length > 0 || side !== null),
  );
  useSteps({ def, selected, only, again, drop, change, select });

  const step = selected.length === 1 ? find(def, selected[0]) : undefined;
  const problemFocus =
    step && issue && issue.problem.node === step.id && issue.config === step.config
      ? issue.problem
      : undefined;
  const stepProblems = step ? shownProblems.filter((p) => p.node === step.id) : [];
  if (
    problemFocus &&
    !stepProblems.some(
      (p) =>
        p.field === problemFocus.field && p.code === problemFocus.code && p.message === problemFocus.message,
    )
  )
    stepProblems.push(problemFocus);
  const open = (s: SideName) => {
    setAgentDraft(null);
    setPicked([]);
    setSide(side === s ? null : s);
  };
  const panel = step ? (
    <StepPanel
      key={step.id}
      step={step}
      def={def}
      workflow={w.id}
      names={names}
      problems={stepProblems}
      problemFocus={problemFocus}
      toolDrafts={toolDrafts}
      look={look}
      tab={tab}
      onTab={setTab}
      change={change}
      mayEdit={mayEdit}
      dataConnection={e.dataConnection}
      connectionFocus={connectionFocus}
      onClose={() => setPicked([])}
      onTry={() => void begin({ dry: true, until: step })}
      onFrom={(from) => void begin({ dry: look?.run.mode !== "live", from: { node: step.id, run: from } })}
      onDuplicate={() => again([step.id])}
      onRemove={() => drop([step.id])}
    />
  ) : side === "check" ? (
    <Preflight
      editing={e}
      names={names}
      workflow={w}
      pick={inspect}
      tests={() => open("tests")}
      settings={() => open("settings")}
      close={() => setSide(null)}
    />
  ) : side === "runs" ? (
    <RunsSide
      workflow={w.id}
      shown={run}
      onShow={(r) => setRun(r, r !== null)}
      onClose={() => setSide(null)}
    />
  ) : side === "versions" && canBrowse ? (
    <VersionsSide
      workflow={w}
      editing={e}
      canRestore={canRestore}
      onPreview={(version, hash) => setPreview({ version, hash, draft: def })}
      onClose={() => setSide(null)}
      onPick={(id) => select([id])}
    />
  ) : side === "tests" ? (
    <TestsSide
      workflow={w.id}
      def={def}
      look={look}
      onShow={(r) => setRun(r, true)}
      onClose={() => setSide(null)}
    />
  ) : side === "settings" ? (
    <SettingsSide view={w} def={def} change={change} names={names} onClose={() => setSide(null)} />
  ) : side === "ask" ? (
    <AskSide
      key={fix ?? "new"}
      request={request?.run === fix ? request : undefined}
      remember={remember}
      blocked={e.saving === "clash"}
      workflow={w.id}
      def={def}
      run={fix}
      onDraft={(base, draft) => setAgentDraft(draft ? { base, draft } : null)}
      onUse={(d) => {
        change(() => d);
        setRun(null);
      }}
      onClose={() => {
        setAgentDraft(null);
        setSide(null);
      }}
    />
  ) : null;

  return (
    <Page
      flush
      width="full"
      title={w.title}
      up={{ to: "/workflows", label: t("Workflows") }}
      actions={
        <>
          <SavedNote editing={e} />
          <span className="mr-1 narrow:hidden">
            <StateLabel state={w.state} words={workflowWords} />
          </span>
          <span className="flex narrow:hidden">
            <IconButton
              icon={Undo2}
              label={t("Undo")}
              shortcut="mod+z"
              disabled={!e.canUndo}
              onClick={e.undo}
            />
            <IconButton
              icon={Redo2}
              label={t("Redo")}
              shortcut="mod+shift+z"
              disabled={!e.canRedo}
              onClick={e.redo}
            />
          </span>
          <Button onClick={() => void begin({ dry: true })} busy={start.isPending}>
            {t("Try it")}
          </Button>
          <LiveButton view={w} editing={e} errors={errors.length} onRun={() => void begin({ dry: false })} />
          <Menu
            label={t("More")}
            trigger={<IconButton icon={Ellipsis} label={t("More")} plainTip />}
            items={[
              narrow && { label: t("Undo"), onSelect: e.undo, disabled: !e.canUndo },
              narrow && { label: t("Redo"), onSelect: e.redo, disabled: !e.canRedo },
              { label: t("Run it now"), icon: Play, onSelect: () => void begin({ dry: false }) },
              "separator",
              { label: t("Runs"), icon: History, onSelect: () => open("runs") },
              canBrowse && { label: t("Versions"), onSelect: () => open("versions") },
              { label: t("Tests"), onSelect: () => open("tests") },
              { label: t("Settings"), onSelect: () => open("settings") },
              mayEdit && { label: t("Editing shortcuts"), icon: Keyboard, onSelect: () => showHelp(true) },
              "separator",
              {
                label: t("Make a copy"),
                onSelect: () =>
                  void call("workflows.duplicate", { id: w.id }).then(
                    (x) => go(`/workflows/${x.id}`),
                    toastError,
                  ),
              },
              { label: t("Save as a file"), onSelect: () => void file.save(w.id) },
              w.state === "live" && {
                label: t("Pause it"),
                onSelect: () =>
                  void call("workflows.pause", { id: w.id, revision: w.revision }).then(
                    () => toast(t("Paused. Nothing sets it off until you make it live again.")),
                    toastError,
                  ),
              },
              w.state !== "archived" && {
                label: t("Put away"),
                danger: true,
                onSelect: () =>
                  void confirm({
                    title: t("Put “{name}” away?", { name: w.title }),
                    about: t("It stops running and leaves the list. You can bring it back."),
                    action: t("Put away"),
                  }).then((yes) => {
                    if (yes)
                      void call("workflows.archive", { id: w.id }).then(() => go("/workflows"), toastError);
                  }),
              },
            ]}
          />
        </>
      }
    >
      <div className="flex h-full min-h-0">
        {as === "canvas" && palette && roomy && (
          <aside aria-label={t("Steps to add")} className="flex w-72 shrink-0 flex-col border-r border-line">
            <StepList
              names={names}
              onPick={(s) => add(s, null)}
              drag={(d) => setDrag(d ? { ...d, def } : null)}
              className="min-h-0 flex-1"
            />
          </aside>
        )}
        <div className="flex min-w-0 flex-1 flex-col">
          {e.saving === "clash" && <Clash editing={e} />}
          {e.saving === "failed" && (
            <NotSaved
              editing={e}
              onPick={(id) => {
                setTab("setup");
                setConnectionFocus((n) => n + 1);
                select([id]);
              }}
            />
          )}
          <KeptCopies editing={e} />
          {notOwners(w.hands) && <Hands view={w} names={names} />}
          <AgentReview edits={edits} pick={inspect} open={reviewing} read={setReview} />
          {run && (
            <RunStrip
              query={shown}
              onClose={() => setRun(null)}
              onStep={(id) => {
                if (!find(def, id)) return go(`/workflows/runs/${encodeURIComponent(run)}`);
                setTab("result");
                select([id]);
              }}
              onFix={() => {
                setAgentDraft(null);
                setFix(run);
                setPicked([]);
                setSide("ask");
              }}
            />
          )}
          <div className="relative min-h-0 flex-1">
            {as === "canvas" ? (
              <Canvas
                def={def}
                names={names}
                look={look}
                problems={shownProblems}
                selected={selected}
                agentChanges={agentChanges}
                agentEdits={edits?.marks}
                agentRevision={edits?.revision}
                agentSuggestion={side === "ask" && agentDraft ? suggestionKey(agentDraft.draft) : undefined}
                onSelect={select}
                onChange={change}
                drag={drag}
                onAdd={mayEdit ? add : undefined}
                onTidy={() => void tidy().catch(toastError)}
              />
            ) : (
              <div className="h-full overflow-y-auto pt-12">
                <Outline
                  def={def}
                  names={names}
                  look={look}
                  problems={shownProblems}
                  selected={selected}
                  agentChanges={agentChanges}
                  agentEdits={edits?.marks}
                  onSelect={select}
                  onAdd={(place, anchor) => setAdding({ def, place, anchor })}
                />
              </div>
            )}
            <Tools
              as={as}
              palette={palette}
              onPalette={() => setPalette(!palette)}
              onAdd={(anchor) => setAdding({ def, place: null, anchor })}
              onAsk={() => {
                setFix(undefined);
                open("ask");
              }}
              onRuns={() => open("runs")}
              onCheck={() => open("check")}
              checking={side === "check"}
            />
            {!run && e.problems.length > 0 && !step && (
              <ProblemStrip list={problems} onPick={(p) => p.node && inspect(p.node, p)} />
            )}
          </div>
        </div>
        {panel}
      </div>
      <StepPopover
        key={adding ? "open" : "closed"}
        anchor={adding?.def === def ? adding.anchor : null}
        between={adding?.place && "on" in adding.place ? def : undefined}
        names={names}
        onClose={() => setAdding(null)}
        onPick={(s) => {
          const place = adding?.place ?? null;
          setAdding(null);
          if (adding?.def === def) add(s, place);
        }}
      />
      {preview && canBrowse && (
        <VersionPreview
          id={w.id}
          version={preview.version}
          hash={preview.hash}
          draft={preview.draft}
          editing={e}
          canRestore={canRestore}
          names={names}
          view={as}
          onClose={() => setPreview(null)}
        />
      )}
      {help && <EditingHelp close={() => showHelp(false)} />}
      {route && (
        <ChooseWay
          insertion={route}
          current={def}
          close={() => askRoute(undefined)}
          pick={(via) => {
            askRoute(undefined);
            if (route.def === def) add(route.step, { on: route.on, via });
          }}
        />
      )}
      {ask && (
        <StartDialog
          id={w.id}
          def={def}
          ask={ask}
          names={names}
          onClose={() => setAsk(null)}
          onStarted={(r) => {
            setAsk(null);
            setRun(r, true);
          }}
        />
      )}
    </Page>
  );
}
