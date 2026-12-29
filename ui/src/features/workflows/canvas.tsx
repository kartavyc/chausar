import {
  Background,
  BackgroundVariant,
  type Connection,
  type FinalConnectionState,
  type Edge,
  MiniMap,
  type Node as FlowNode,
  type OnConnectEnd,
  ReactFlow,
  ReactFlowProvider,
  SelectionMode,
  ViewportPortal,
  useReactFlow,
} from "@xyflow/react";
import "@xyflow/react/dist/base.css";
import "./canvas.css";
import { Maximize, Minus, Plus, WandSparkles } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { WorkflowProblem } from "@/contracts";
import { t } from "@/i18n";
import { IconButton, toast } from "@/kit";
import { useReducedMotion } from "@/kit/startup-motion";
import { DRAG, StepPopover, type PaletteDrag } from "./add-step";
import { BoardContext, Card, type CardData } from "./card";
import { IN, OUT, canEnter, connectionIssue, edge, endpointIssue } from "./connections";
import { connectionFeedback } from "./connection-feedback";
import { type WorkflowEdge, dataLabel } from "./data-ports";
import { ActualSize, FindStep } from "./find-step";
import { Line, type LineData } from "./line";
import {
  type Def,
  type NewStep,
  type Place,
  type Spot,
  type Step,
  WIDTH,
  connect,
  disconnect,
  edgeId,
  move,
  portOf,
  waysOut,
  verticalLinks,
} from "./model";
import type { Names } from "./names";
import { type RunLook, asks } from "./overlay";
import { AgentCursor } from "./agent-cursor";
import { type AgentEdits, agentLabel } from "./agent-focus";
import { detail, nameOf } from "./words";

type CardNode = FlowNode<CardData, "card">;
type LineEdge = Edge<LineData, "line">;
const nodeTypes = { card: Card };
/** Smaller than this the words on a card cannot be read. */
const READABLE = 0.8;
const edgeTypes = { line: Line };

export type CanvasProps = {
  def: Def;
  names: Names;
  look?: RunLook;
  problems?: WorkflowProblem[];
  selected: readonly string[];
  agentChanges?: readonly string[];
  agentEdits?: AgentEdits;
  agentRevision?: number;
  agentSuggestion?: string;
  onSelect: (ids: string[]) => void;
  /** Leave out to look only. */
  onChange?: (f: (d: Def) => Def, merge?: string) => void;
  drag?: PaletteDrag | null;
  onAdd?: (step: NewStep, place: Place) => void;
  onTidy?: () => void;
  /** A preview inside a page, with no room for a map. */
  small?: boolean;
  children?: ReactNode;
};

export function Canvas(props: CanvasProps) {
  return (
    <ReactFlowProvider>
      <Board {...props} />
    </ReactFlowProvider>
  );
}

function Board({
  def,
  names,
  look,
  problems,
  selected,
  agentChanges,
  agentEdits,
  agentRevision,
  agentSuggestion,
  onSelect,
  onChange,
  onAdd,
  drag,
  onTidy,
  small,
  children,
}: CanvasProps) {
  const flow = useReactFlow<CardNode, LineEdge>();
  const readOnly = !onChange;
  const reduced = useReducedMotion();
  const [initialized, setInitialized] = useState(false);
  const [adding, setAdding] = useState<{ place: Place; anchor: HTMLElement; def: Def } | null>(null);
  const box = useRef<HTMLDivElement>(null);

  const built = useMemo(() => {
    const worst = new Map<string, WorkflowProblem>();
    for (const p of problems ?? [])
      if (p.node && worst.get(p.node)?.severity !== "error") worst.set(p.node, p);
    const ids = new Map(def.nodes.map((n) => [n.id, n]));
    const joined = new Set(
      def.edges
        .filter((e) => !endpointIssue(ids.get(e.from), ids.get(e.to), e, def.inputs))
        .map((e) => `${e.from}:${portOf(e)}`),
    );
    const chosen = new Set(selected);
    const { top, down } = verticalLinks(def);
    return def.nodes.map<CardNode>((step) => {
      const run = look?.steps.get(step.id);
      const label = agentLabel(step.id, agentChanges, agentEdits);
      return {
        id: step.id,
        type: "card",
        position: step.position ?? { x: 0, y: 0 },
        selected: chosen.has(step.id),
        ariaLabel: `${nameOf(step)}. ${detail(step, def, names)}${label ? `. ${label}` : ""}`,
        data: {
          step,
          agentLabel: label,
          top: top.has(step.id),
          down: down.has(step.id),
          ports: waysOut(step).map((p) => ({ ...p, open: !joined.has(`${step.id}:${p.id}`) })),
          detail: detail(step, def, names),
          problem: look ? undefined : worst.get(step.id),
          run,
          idle: Boolean(look) && !run,
        },
      };
    });
  }, [def, names, look, problems, selected, agentChanges, agentEdits]);

  // React Flow measures cards and moves them while they are dragged; the definition has the rest.
  const [nodes, setNodes] = useState<CardNode[]>(built);
  const [drawnFrom, setDrawnFrom] = useState(built);
  if (drawnFrom !== built) {
    setDrawnFrom(built);
    const was = new Map(nodes.map((n) => [n.id, n]));
    setNodes(
      built.map((n) => {
        const o = was.get(n.id);
        return o ? { ...o, ...n, position: o.dragging ? o.position : n.position } : n;
      }),
    );
  }

  const edges = useMemo(() => {
    const ids = new Map(def.nodes.map((n) => [n.id, n]));
    return def.edges
      .filter((e) => !endpointIssue(ids.get(e.from), ids.get(e.to), e, def.inputs))
      .map<LineEdge>((e) => {
        const id = edgeId(e);
        const to = look?.steps.get(e.to);
        return {
          id,
          type: "line",
          source: e.from,
          sourceHandle: portOf(e),
          reconnectable: false,
          target: e.to,
          targetHandle: IN,
          data: {
            went: look?.went.has(id) ?? false,
            live: look?.live.has(id) ?? false,
            waits: asks(to),
            faint: Boolean(look) && !look?.went.has(id),
            label: e.type && dataLabel(e.type),
          },
        };
      });
  }, [def, look]);
  const [line, setLine] = useState<string | null>(null);
  const [over, setOver] = useState<{ token: string; edge: string }>();
  const insert = drag && over?.token === drag.token && drag.def === def ? over.edge : undefined;
  const targetEdge = (el: EventTarget) =>
    el instanceof Element ? el.closest<HTMLElement>("[data-insert-edge]")?.dataset.insertEdge : undefined;
  const drawn = useMemo(
    () =>
      edges.map((e) =>
        e.id === insert && e.data
          ? { ...e, data: { ...e.data, inserting: true } }
          : e.id === line
            ? { ...e, selected: true, reconnectable: !readOnly }
            : e,
      ),
    [edges, line, insert, readOnly],
  );

  const byId = useCallback((id: string) => def.edges.find((e) => edgeId(e) === id), [def.edges]);
  const tools = useMemo(
    () => ({
      readOnly,
      add: (from: string, port: string, anchor: HTMLElement) =>
        setAdding({ def, place: { after: from, port }, anchor }),
      insert: (id: string, anchor: HTMLElement) => {
        const on = byId(id);
        if (on) setAdding({ def, place: { on }, anchor });
      },
      cut: (id: string) => {
        const gone = byId(id);
        if (gone) onChange?.((d) => disconnect(d, gone));
      },
    }),
    [readOnly, byId, onChange, def],
  );

  // Show a step that was just added or picked in the list, if it is out of sight. Look again when
  // the drawing gets narrower, as it does when the step's settings open beside it.
  const first = selected.length === 1 ? selected[0] : undefined;
  const [narrowed, setNarrowed] = useState(0);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    let width = el.clientWidth;
    const seen = new ResizeObserver(() => {
      if (el.clientWidth < width) setNarrowed((n) => n + 1);
      width = el.clientWidth;
    });
    seen.observe(el);
    return () => seen.disconnect();
  }, []);

  /** All of it when that can be read, else the beginning of it. */
  const show = useCallback(() => {
    const r = box.current?.getBoundingClientRect();
    if (!r || !def.nodes.length) return;
    const at = def.nodes.map((n) => n.position ?? { x: 0, y: 0 });
    const left = Math.min(...at.map((p) => p.x));
    const right = Math.max(...at.map((p) => p.x)) + WIDTH;
    const top = Math.min(...at.map((p) => p.y));
    const bottom = Math.max(...at.map((p) => p.y)) + 90;
    const [side, above, below] = [32, 72, 56];
    const fits = Math.min(
      (r.width - 2 * side) / (right - left),
      (r.height - above - below) / (bottom - top),
      1,
    );
    const zoom = Math.max(fits, READABLE);
    const wide = (right - left) * zoom;
    const tall = (bottom - top) * zoom;
    const first = def.nodes.find((n) => n.kind === "trigger")?.position ?? { x: left, y: top };
    const middle = above + (r.height - above - below) / 2;
    void flow.setViewport({
      zoom,
      x: wide <= r.width - 2 * side ? (r.width - wide) / 2 - left * zoom : side - first.x * zoom,
      y:
        tall <= r.height - above - below
          ? middle - ((top + bottom) / 2) * zoom
          : middle - (first.y + 30) * zoom,
    });
  }, [def, flow]);

  useEffect(() => {
    const n = first && def.nodes.find((x) => x.id === first);
    const el = box.current;
    if (!n || !el || !initialized) return;
    const r = el.getBoundingClientRect();
    const zoom = flow.getZoom();
    const seen = (p: { x: number; y: number } | undefined) => {
      const at = flow.flowToScreenPosition(p ?? { x: 0, y: 0 });
      return (
        at.x >= r.left + 8 &&
        at.y >= r.top + 8 &&
        at.x + 240 * zoom <= r.right - 8 &&
        at.y + 70 * zoom <= r.bottom - 8
      );
    };
    if (def.nodes.every((m) => seen(m.position))) return;
    // The whole drawing when it can be read whole, so that no step is half out of sight; else this step.
    const xs = def.nodes.map((m) => m.position?.x ?? 0);
    if ((Math.max(...xs) + WIDTH - Math.min(...xs)) * Math.min(zoom, READABLE) <= r.width - 64) show();
    else if (!seen(n.position))
      void flow.setCenter((n.position?.x ?? 0) + 120, (n.position?.y ?? 0) + 60, {
        zoom,
        duration: reduced ? 0 : 160,
      });
    // Only when another step is chosen or there is less room, not while one is being dragged.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [first, narrowed, initialized]);

  const onNodesChange = useCallback(
    (changes: { applyTo: (n: CardNode[]) => CardNode[] }) => setNodes((n) => changes.applyTo(n)),
    [],
  );
  const placeAll = useCallback(
    (moved: CardNode[]) => {
      const spots = new Map<string, Spot>(
        moved.map((n) => [n.id, { x: Math.round(n.position.x), y: Math.round(n.position.y) }]),
      );
      onChange?.((d) => {
        const real = d.nodes.some((n) => {
          const s = spots.get(n.id);
          return s && (s.x !== n.position?.x || s.y !== n.position?.y);
        });
        return real ? move(d, spots) : d;
      });
    },
    [onChange],
  );
  const reconnecting = useRef<WorkflowEdge | undefined>(undefined);
  const saveLine = ({ source, sourceHandle, target, targetHandle }: Connection, old?: WorkflowEdge) => {
    if (sourceHandle && targetHandle === IN) onChange?.((d) => connect(d, source, sourceHandle, target, old));
  };
  const invalidDrop = (state: FinalConnectionState, card: Step | undefined, old?: WorkflowEdge) => {
    const start = state.fromHandle;
    const end = state.toHandle;
    const candidate =
      start && end && start.type !== end.type
        ? start.type === "source"
          ? edge(start.nodeId, start.id ?? OUT, end.nodeId, old?.type)
          : edge(end.nodeId, end.id ?? OUT, start.nodeId, old?.type)
        : undefined;
    const fault = candidate && connectionIssue(def, candidate, old);
    const feedback = candidate?.type && connectionFeedback(def, candidate, fault);
    if (feedback) {
      toast({
        title: feedback.message,
        about: feedback.fix,
        tone: "trouble",
        about_key: "workflow-connection",
      });
      return;
    }
    const title =
      fault === "changed"
        ? t("This line changed. Choose it again.")
        : fault === "circle"
          ? t("That line would make a circle. Use a Repeat step to repeat work.")
          : fault === "crosses_loop"
            ? t("Connect a Repeat through For each or After all.")
            : fault === "duplicate"
              ? t("These steps already have this line.")
              : fault === "no_input" || (card && !canEnter(card) && start?.type === "source")
                ? t("Start steps only lead out. Choose another step.")
                : fault === "no_output" || (card && start?.type === "target" && !waysOut(card).length)
                  ? t("That step has no matching path out. Choose another path.")
                  : t("Drop the line on a connection point at the edge of a step.");
    toast({ title, tone: "trouble", about_key: "workflow-connection" });
  };
  const dropPoint = (e: MouseEvent | TouchEvent) => ("changedTouches" in e ? e.changedTouches[0] : e);
  const cardAt = (at: { clientX: number; clientY: number }) => {
    const el = document
      .elementFromPoint(at.clientX, at.clientY)
      ?.closest<HTMLElement>("[data-workflow-step]");
    return def.nodes.find((n) => n.id === el?.dataset.workflowStep);
  };
  // Letting go over empty space offers to add a step. An invalid drop on a card keeps the draft.
  const onConnectEnd: OnConnectEnd = (e, state) => {
    if (state.isValid || !state.fromHandle || readOnly || reconnecting.current) return;
    const at = dropPoint(e);
    if (!at) return;
    const card = cardAt(at);
    if (state.toHandle || card) {
      invalidDrop(state, card);
      return;
    }
    if (state.fromHandle.type !== "source") return;
    const spot = document.createElement("span");
    spot.style.cssText = `position:fixed;left:${at.clientX}px;top:${at.clientY}px;width:1px;height:1px`;
    box.current?.append(spot);
    setAdding({
      def,
      place: { after: state.fromHandle.nodeId, port: state.fromHandle.id ?? OUT },
      anchor: spot,
    });
  };
  const close = () => {
    if (adding?.anchor.parentElement === box.current) adding.anchor.remove();
    setAdding(null);
  };

  return (
    <BoardContext value={tools}>
      <div
        ref={box}
        className="relative h-full"
        onDragOver={(e) => {
          if (!drag || drag.def !== def || !onAdd || !e.dataTransfer.types.includes(DRAG)) return;
          e.preventDefault();
          const edge = targetEdge(e.target);
          const allowed = !edge || (drag.step.kind !== "trigger" && drag.step.kind !== "end" && byId(edge));
          e.dataTransfer.dropEffect = allowed ? "copy" : "none";
          if (edge && allowed) {
            if (insert !== edge) setOver({ token: drag.token, edge });
          } else if (insert) setOver(undefined);
        }}
        onDragLeave={(e) => {
          if (!(e.relatedTarget instanceof Node) || !e.currentTarget.contains(e.relatedTarget))
            setOver(undefined);
        }}
        onDrop={(e) => {
          setOver(undefined);
          if (!drag || drag.def !== def || !onAdd || e.dataTransfer.getData(DRAG) !== drag.token) return;
          e.preventDefault();
          const edge = targetEdge(e.target);
          if (edge) {
            const on = byId(edge);
            if (on) onAdd(drag.step, { on });
            return;
          }
          const at = flow.screenToFlowPosition({ x: e.clientX, y: e.clientY });
          onAdd(drag.step, { at: { x: Math.round(at.x - 120), y: Math.round(at.y - 28) } });
        }}
      >
        <ReactFlow<CardNode, LineEdge>
          nodes={nodes}
          edges={drawn}
          nodeTypes={nodeTypes}
          edgeTypes={edgeTypes}
          onNodesChange={onNodesChange}
          onNodeDragStop={(_, __, moved) => placeAll(moved)}
          onSelectionDragStop={(_, moved) => placeAll(moved)}
          onSelectionChange={({ nodes: n, edges: l }) => {
            setLine(l.length === 1 && !n.length ? (l[0] as LineEdge).id : null);
            const ids = n.map((x) => x.id);
            if (ids.toSorted().join() !== [...selected].toSorted().join()) onSelect(ids);
          }}
          onEdgeClick={(_, e) => setLine(e.id)}
          onPaneClick={() => setLine(null)}
          onConnect={(c) => saveLine(c)}
          onConnectEnd={onConnectEnd}
          onReconnectStart={(_, line) => {
            reconnecting.current = byId(line.id);
          }}
          onReconnect={(_, c) => {
            const old = reconnecting.current;
            if (old) saveLine(c, old);
          }}
          onReconnectEnd={(e, _, __, state) => {
            const old = reconnecting.current;
            reconnecting.current = undefined;
            const at = dropPoint(e);
            const card = at && cardAt(at);
            if (old && !state.isValid && (state.toHandle || card)) invalidDrop(state, card, old);
          }}
          isValidConnection={({ source, sourceHandle, target, targetHandle }) =>
            !!sourceHandle &&
            targetHandle === IN &&
            !connectionIssue(
              def,
              edge(source, sourceHandle, target, reconnecting.current?.type),
              reconnecting.current,
            )
          }
          nodesDraggable={!readOnly}
          nodesConnectable={!readOnly}
          edgesReconnectable={!readOnly}
          deleteKeyCode={null}
          selectionKeyCode="Shift"
          multiSelectionKeyCode={["Meta", "Shift", "Control"]}
          selectionMode={SelectionMode.Partial}
          panOnScroll
          zoomOnDoubleClick={false}
          connectionRadius={28}
          nodeDragThreshold={3}
          minZoom={0.2}
          maxZoom={1.6}
          onInit={() => {
            show();
            setInitialized(true);
          }}
          connectionLineStyle={{ stroke: "var(--accent)", strokeWidth: 1.5 }}
        >
          {(onChange || agentSuggestion) && (
            <ViewportPortal>
              <AgentCursor
                def={def}
                revision={agentRevision}
                edits={agentEdits}
                suggestion={agentSuggestion}
                proposed={agentChanges}
              />
            </ViewportPortal>
          )}
          <Background variant={BackgroundVariant.Dots} gap={20} size={1} color="var(--line-strong)" />
          {def.nodes.length > 7 && !small && (
            <MiniMap
              pannable
              zoomable
              position="bottom-right"
              ariaLabel={t("Map of the workflow")}
              className="narrow:hidden"
              nodeBorderRadius={6}
              nodeColor="var(--line-strong)"
              maskColor="color-mix(in oklab, var(--bg) 70%, transparent)"
              bgColor="var(--surface)"
              style={{ width: 160, height: 100, bottom: 14 }}
            />
          )}
        </ReactFlow>
        <div className="absolute bottom-3 left-3 z-10 flex rounded-md border border-line bg-surface p-0.5">
          <IconButton
            size="sm"
            icon={Minus}
            label={t("Zoom out")}
            onClick={() => void flow.zoomOut({ duration: 120 })}
          />
          {!small && <ActualSize />}
          <IconButton
            size="sm"
            icon={Plus}
            label={t("Zoom in")}
            onClick={() => void flow.zoomIn({ duration: 120 })}
          />
          <IconButton
            size="sm"
            icon={Maximize}
            label={t("Show everything")}
            onClick={() => void flow.fitView({ maxZoom: 1, padding: "32px", duration: reduced ? 0 : 160 })}
          />
          {!small && (
            <FindStep
              items={built.map((n) => n.data)}
              select={(id) => {
                const step = def.nodes.find((n) => n.id === id);
                if (!step) return;
                onSelect([id]);
                const pos = step.position ?? { x: 0, y: 0 };
                void flow.setCenter(pos.x + WIDTH / 2, pos.y + 32, { zoom: Math.max(1, flow.getZoom()) });
              }}
            />
          )}
          {onTidy && <IconButton size="sm" icon={WandSparkles} label={t("Tidy up")} onClick={onTidy} />}
        </div>
        {children}
        {onAdd && (
          <StepPopover
            key={adding ? "open" : "closed"}
            anchor={adding?.def === def ? adding.anchor : null}
            between={adding?.place && "on" in adding.place ? def : undefined}
            names={names}
            onClose={close}
            onPick={(s) => {
              const place = adding?.place ?? null;
              close();
              if (adding?.def === def) onAdd(s, place);
            }}
          />
        )}
      </div>
    </BoardContext>
  );
}
