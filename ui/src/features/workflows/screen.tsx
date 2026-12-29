import { Ellipsis, History, Workflow } from "lucide-react";
import { useMemo, useRef } from "react";
import type { WorkflowRow } from "@/contracts";
import { useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Empty,
  IconButton,
  List,
  Load,
  Menu,
  Page,
  Row,
  SearchField,
  Section,
  Select,
  StateLabel,
  Time,
  confirm,
  toastError,
} from "@/kit";
import { go, useQueryValue } from "@/shell/router";
import { useFile } from "./file";
import { Waits } from "./waits";
import { runState, runWords, workflowWords } from "./words";
import { useMay } from "@/shell/role";

const TOPICS = ["workflows", "workflow_runs", "workflow_steps"];

/** Every workflow: what waits for the person first, then what it does, when it goes next, how it went. */
export default function WorkflowsScreen() {
  const [show, setShow] = useQueryValue("show");
  const [text, setText] = useQueryValue("q");
  const q = useOp(
    "workflows.list",
    { archived: show === "archived" || undefined, search: text ?? undefined },
    { topics: TOPICS, keep: true },
  );
  const file = useFile();
  const pick = useRef<HTMLInputElement>(null);
  const any = Boolean(text || show);
  const list = useMemo(
    () => q.data?.workflows.filter((w) => (w.state === "archived") === (show === "archived")) ?? [],
    [q.data, show],
  );
  const groups = useMemo(() => {
    const by = new Map<string, WorkflowRow[]>();
    for (const w of list) by.set(w.folder ?? "", [...(by.get(w.folder ?? "") ?? []), w]);
    return [...by].toSorted(([a], [b]) => a.localeCompare(b));
  }, [list]);
  return (
    <Page
      title={t("Workflows")}
      actions={
        <>
          <Menu
            label={t("More")}
            trigger={<IconButton icon={Ellipsis} label={t("More")} plainTip />}
            items={[{ label: t("Open from a file"), onSelect: () => pick.current?.click() }]}
          />
          <Button kind="primary" onClick={() => go("/workflows/new")}>
            {t("New workflow")}
          </Button>
        </>
      }
      tools={
        <>
          <SearchField
            aria-label={t("Find a workflow")}
            placeholder={t("Find a workflow")}
            value={text ?? ""}
            onChange={(v) => setText(v || null)}
            className="w-64"
          />
          <Select
            quiet
            label={t("Show")}
            value={show ?? "all"}
            onChange={(v) => setShow(v === "all" ? null : v)}
            options={[
              { value: "all", label: t("In use") },
              { value: "archived", label: t("Put away") },
            ]}
          />
          <Button icon={History} size="sm" onClick={() => go("/workflows/runs")}>
            {t("Run history")}
          </Button>
        </>
      }
    >
      <input
        ref={pick}
        type="file"
        accept="application/json,.json"
        hidden
        onChange={(e) => {
          const f = e.target.files?.[0];
          e.target.value = "";
          if (f) void file.open(f);
        }}
      />
      <Waits />
      <Load
        query={q}
        isEmpty={() => list.length === 0}
        empty={
          any ? (
            <Empty title={t("None like that")} />
          ) : (
            <Empty
              icon={Workflow}
              title={t("No workflows yet")}
              action={
                <Button kind="primary" onClick={() => go("/workflows/new")}>
                  {t("Describe one")}
                </Button>
              }
            >
              {t("Say what should happen and when. You see every step before it runs.")}
            </Empty>
          )
        }
      >
        {() =>
          groups.map(([folder, some]) =>
            folder || groups.length > 1 ? (
              <Section key={folder} title={folder || t("Others")}>
                <Rows list={some} />
              </Section>
            ) : (
              <Rows key="all" list={some} />
            ),
          )
        }
      </Load>
    </Page>
  );
}

function Rows({ list }: { list: WorkflowRow[] }) {
  const call = useCall();
  // Removing for good is the owner's alone; archiving stays open to the team.
  const mayRemove = useMay("workflows.remove");
  const file = useFile();
  const act = (op: "workflows.archive" | "workflows.unarchive", id: string) =>
    void call(op, { id }).catch(toastError);
  return (
    <List aria-label={t("Workflows")}>
      {list.map((w) => (
        <Row
          key={w.id}
          to={`/workflows/${w.id}`}
          title={w.title}
          sub={w.starts.join(" · ") || w.description}
          stack
          meta={
            <>
              {w.needs_you > 0 ? (
                <StateLabel state="needs_you" words={runWords} />
              ) : w.last_run && w.last_run.state !== "done" && w.last_run.state !== "cancelled" ? (
                <StateLabel state={runState(w.last_run)} words={runWords} />
              ) : w.next_at && w.state === "live" ? (
                <span>
                  {t("Next")} <Time at={w.next_at} />
                </span>
              ) : (
                w.last_run && (
                  <span>
                    {t("Ran")} <Time at={w.last_run.created_at} />
                  </span>
                )
              )}
              <span className="flex w-24 narrow:w-auto">
                <StateLabel state={w.state} words={workflowWords} />
              </span>
            </>
          }
          actions={
            <Menu
              label={t("More for {name}", { name: w.title })}
              trigger={
                <IconButton
                  icon={Ellipsis}
                  size="sm"
                  label={t("More for {name}", { name: w.title })}
                  plainTip
                />
              }
              items={[
                w.state === "live" && {
                  label: t("Pause it"),
                  onSelect: () =>
                    void call("workflows.pause", { id: w.id, revision: w.revision }).catch(toastError),
                },
                w.last_run && {
                  label: t("Show the last run"),
                  onSelect: () => go(`/workflows/${w.id}?run=${w.last_run?.id}`),
                },
                {
                  label: t("Run history"),
                  onSelect: () => go(`/workflows/runs?workflow=${w.id}&trials=1`),
                },
                {
                  label: t("Make a copy"),
                  onSelect: () =>
                    void call("workflows.duplicate", { id: w.id }).then(
                      (x) => go(`/workflows/${x.id}`),
                      toastError,
                    ),
                },
                { label: t("Save as a file"), onSelect: () => void file.save(w.id) },
                "separator",
                w.state === "archived"
                  ? { label: t("Bring back"), onSelect: () => act("workflows.unarchive", w.id) }
                  : { label: t("Put away"), onSelect: () => act("workflows.archive", w.id) },
                w.state === "archived" &&
                  mayRemove && {
                    label: t("Remove for good"),
                    danger: true,
                    onSelect: () =>
                      void confirm({
                        title: t("Remove “{name}” for good?", { name: w.title }),
                        about: t(
                          "Its versions and tests go with it. What it did stays in the history. This cannot be undone.",
                        ),
                        action: t("Remove for good"),
                        danger: true,
                      }).then((yes) => {
                        if (yes) void call("workflows.remove", { id: w.id }).catch(toastError);
                      }),
                  },
              ]}
            />
          }
        />
      ))}
    </List>
  );
}
