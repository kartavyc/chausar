import {
  Columns2,
  Maximize2,
  Minimize2,
  PanelRightClose,
  Plus,
  Rows2,
  Square,
  SquareTerminal,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";
import type { Terminal } from "@/contracts";
import { useAction, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  ErrorNote,
  Field,
  IconButton,
  Input,
  Select,
  Textarea,
  Time,
  Waiting,
  confirm,
  cx,
} from "@/kit";
import { useCan } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { ReadOutput } from "./terminal-log";
import { TerminalScreen } from "./terminal-screen";
import { stateOf, useSessions } from "./sessions";

type Props = { cwd: string; close: () => void; expanded: boolean; expand: (v: boolean) => void };
/** Only the terminal ids belong in navigation. Output and commands never go in
 * history or browser storage. Hiding, switching and splitting never stop a process. */
export default function TerminalPanel(props: Props) {
  const workspace = useWorkspace();
  return <Drawer key={workspace.id} {...props} />;
}
function Drawer({ cwd, close, expanded, expand }: Props) {
  const { sessions, recent } = useSessions();
  const [requested, show] = useQueryValue("terminal");
  const [pinned, pin] = useQueryValue("beside");
  const [stacked, stack] = useState(false);
  const [launch, setLaunch] = useState(false);
  const can = useCan();
  // Bind a fresh drawer to a particular id before it can accept input.
  // A task starting or leaving the recent list must never switch the user's shell.
  const fresh = !requested || requested === "open";
  const initial = sessions.find((s) => s.state === "running") ?? sessions[0];
  useEffect(() => {
    if (fresh && initial) show(initial.id);
  }, [fresh, initial, show]);
  const first = sessions.find((x) => x.id === requested);
  const second = sessions.find((x) => x.id === pinned && x.id !== first?.id);
  const other =
    sessions.find((x) => x.id !== first?.id && x.state === "running") ??
    sessions.find((x) => x.id !== first?.id);
  const activate = (session: Terminal) => {
    void recent.refetch();
    show(session.id);
  };
  const open = useAction("terminals.open");
  const create = () =>
    open.mutate(
      { cwd: cwd || null, title: cwd ? cwd.split("/").at(-1) : null, cols: 100, rows: 20 },
      { onSuccess: activate },
    );
  const split = () => {
    if (!first) return;
    if (other) {
      pin(other.id);
      expand(true);
    } else if (can("terminals.open"))
      open.mutate(
        { cwd: cwd || null, cols: 100, rows: 20 },
        {
          onSuccess: (s) => {
            activate(s);
            pin(first.id);
            expand(true);
          },
        },
      );
  };
  const controls = (
    <>
      {can("terminals.open") && (
        <IconButton
          icon={Plus}
          label={t("New terminal")}
          size="sm"
          disabled={open.isPending}
          onClick={create}
        />
      )}
      {can("terminals.run") && (
        <Button size="sm" kind="ghost" icon={SquareTerminal} onClick={() => setLaunch(true)}>
          {t("Run in background")}
        </Button>
      )}
      <span className="min-w-0 flex-1 truncate text-xs text-mute narrow:hidden" title={cwd}>
        {cwd || t("Files")}
      </span>
      {first && (other || can("terminals.open")) && (
        <IconButton
          icon={second ? PanelRightClose : Columns2}
          size="sm"
          disabled={open.isPending}
          label={second ? t("Show one terminal") : other ? t("Split view") : t("Open a second terminal")}
          onClick={() => (second ? pin(null) : split())}
        />
      )}
      {second && (
        <IconButton
          icon={stacked ? Columns2 : Rows2}
          label={stacked ? t("Side by side") : t("Stack terminals")}
          size="sm"
          className="narrow:hidden"
          onClick={() => stack(!stacked)}
        />
      )}
      <IconButton
        icon={expanded ? Minimize2 : Maximize2}
        size="sm"
        className="narrow:hidden"
        label={expanded ? t("Show files") : t("Expand terminal")}
        onClick={() => expand(!expanded)}
      />
      <IconButton icon={X} size="sm" label={t("Hide terminal")} onClick={close} />
    </>
  );
  return (
    <section aria-label={t("Terminals")} className="flex h-full min-w-0 flex-col bg-surface">
      <div className="flex flex-wrap items-center gap-1 border-b border-line px-2 py-1">{controls}</div>
      {recent.error ? (
        <ErrorNote error={recent.error} onRetry={() => void recent.refetch()} />
      ) : recent.isPending || (!first && (recent.isFetching || (fresh && initial))) ? (
        <Waiting />
      ) : !first && initial ? (
        <div className="mx-auto flex w-full max-w-xl flex-1 flex-col justify-center gap-2 p-3">
          <p className="text-sm text-fg2">{t("That session is no longer listed. Choose one below.")}</p>
          <Select
            label={t("Session")}
            placeholder={t("Session")}
            value=""
            onChange={show}
            options={sessionChoices(sessions)}
          />
        </div>
      ) : !first ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-3">
          {can("terminals.open") ? (
            <Button disabled={open.isPending} onClick={create}>
              {t("Open a terminal in {folder}", { folder: cwd || t("Files") })}
            </Button>
          ) : (
            <p>{t("No terminal sessions yet.")}</p>
          )}
          <p className="max-w-xl text-center text-sm text-fg2">
            {t("Hiding a terminal keeps it running. Keep passwords and keys out of commands.")}
          </p>
        </div>
      ) : (
        <div className={cx("flex min-h-0 flex-1 gap-px bg-line narrow:flex-col", stacked && "flex-col")}>
          <Pane
            key={first.id}
            current={first}
            sessions={sessions}
            exclude={second?.id}
            change={show}
            label={t("Session")}
          />
          {second && (
            <Pane
              key={second.id}
              current={second}
              sessions={sessions}
              exclude={first.id}
              change={pin}
              label={t("Second session")}
            />
          )}
        </div>
      )}
      {launch && <Background cwd={cwd} close={() => setLaunch(false)} started={activate} />}
    </section>
  );
}

export function sessionChoices(sessions: Terminal[], exclude?: string) {
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  for (const s of sessions) {
    if (seen.has(s.title)) duplicates.add(s.title);
    seen.add(s.title);
  }
  return sessions
    .filter((s) => s.id !== exclude)
    .map((s) => ({
      value: s.id,
      label: duplicates.has(s.title) ? s.title + " · " + s.id.slice(-5) : s.title,
      hint: [
        stateOf(s),
        s.kind === "shell" ? t("Terminal") : t("Background command"),
        s.cwd || t("Files"),
        new Date(s.created_at).toLocaleString(),
      ].join(" · "),
    }));
}

export function Pane({
  current,
  sessions,
  exclude,
  change,
  label,
}: {
  current: Terminal;
  sessions: Terminal[];
  exclude?: string;
  change: (id: string) => void;
  label: string;
}) {
  const can = useCan();
  const process = current.kind === "process";
  const op = process ? "terminals.stop" : "terminals.close";
  const stop = useAction(op);
  const running = current.state === "running";
  const state = stateOf(current);
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col bg-surface">
      <div className="flex flex-wrap items-center gap-2 px-2 py-1">
        <div className="min-w-0 flex-1">
          <Select
            label={label}
            value={current.id}
            onChange={change}
            options={sessionChoices(sessions, exclude)}
          />
        </div>
        <span
          className={cx(
            "text-xs",
            running
              ? "text-accent-text"
              : current.state === "lost" || current.exit_code
                ? "text-fail"
                : "text-fg2",
          )}
        >
          {state}
        </span>
        <ReadOutput session={current} />
        {running && can(op) && (
          <IconButton
            size="sm"
            icon={Square}
            label={process ? t("Stop command") : t("Close terminal")}
            disabled={stop.isPending}
            onClick={async () => {
              if (
                await confirm({
                  title: t("Stop {title}?", { title: current.title }),
                  about: t("This ends the process. You can still read the output."),
                  action: t("Stop"),
                })
              )
                stop.mutate({ id: current.id });
            }}
          />
        )}
      </div>
      <div className="flex items-center gap-2 px-3 pb-1 text-xs text-fg2">
        <span className="truncate" title={current.cwd}>
          {current.cwd || t("Files")}
        </span>
        <span>·</span>
        <Time at={current.created_at} clock />
        {process && <span className="truncate text-mute">· {t("Background command")}</span>}
        {current.confinement !== "none" && <span className="truncate">· {t("Agent session")}</span>}
      </div>
      <TerminalScreen session={current} />
    </div>
  );
}

function Background({
  cwd,
  close,
  started,
}: {
  cwd: string;
  close: () => void;
  started: (s: Terminal) => void;
}) {
  const [title, name] = useState("");
  const [command, type] = useState("");
  const run = useAction("terminals.run", { quiet: true });
  return (
    <Dialog
      open
      title={t("Run in background")}
      onOpenChange={(v) => {
        if (!v && !run.isPending) close();
      }}
      actions={
        <>
          <Button kind="ghost" disabled={run.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={run.isPending}
            why={!command.trim() && t("Enter a command first")}
            onClick={() =>
              run.mutate(
                { cwd: cwd || null, command, title: title.trim() || t("Background command") },
                {
                  onSuccess: (s) => {
                    started(s);
                    close();
                  },
                },
              )
            }
          >
            {t("Run command")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <p className="break-words text-sm">
          {t("Start in {folder} on the computer running Chausar. Follow the output in Work or Files.", {
            folder: cwd || t("Files"),
          })}
        </p>
        <Field label={t("Name")} optional>
          <Input value={title} onChange={(e) => name(e.target.value)} />
        </Field>
        <Field label={t("Command")} hint={t("Commands and output are saved. Leave out passwords and keys.")}>
          <Textarea
            value={command}
            onChange={(e) => type(e.target.value)}
            className="font-mono"
            autoComplete="off"
            spellCheck={false}
          />
        </Field>
        {run.error && <ErrorNote error={run.error} />}
      </div>
    </Dialog>
  );
}
