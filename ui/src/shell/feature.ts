/**
 * How an area joins the app. Put `index.tsx` in `src/features/<area>/` with a default export made
 * by `defineFeature`; the shell finds it. No shared file to edit.
 */
import type { LucideIcon } from "lucide-react";
import type { ComponentType } from "react";
import type { Input, OpName, Output } from "@/engine";

export type Group = "top" | "run" | "setup";
export type ScreenProps = { params: Record<string, string> };
export type PanelProps = { id: string };
type Lazy<P> = () => Promise<{ default: ComponentType<P> }>;

export type Command = {
  id: string;
  title: string;
  /** Other words people may type. */
  keywords?: string[];
  icon?: LucideIcon;
  /** Default shortcut, such as `mod+shift+n`. People can change it in Settings. */
  shortcut?: string;
  /** Commands tied to a mounted screen can still be discovered and rebound anywhere. */
  scope?: string;
  available?: () => boolean;
  acceptsKey?: (event: KeyboardEvent) => boolean;
  needs?: OpName[];
  run: (tools: { go: (to: string) => void; event?: KeyboardEvent }) => void;
};

/** Decides whether an area has anything in it yet. */
export type InUse = { op: OpName; input: unknown; when: (out: unknown) => boolean };
export function inUse<N extends OpName>(op: N, input: Input<N>, when: (out: Output<N>) => boolean): InUse {
  return { op, input, when: when as (out: unknown) => boolean };
}

/** Records this area adds to global search. Called with at least two typed characters. */
export type Hit = { id: string; title: string; sub?: string | null; to: string };
export type Finder = {
  title: string;
  icon?: LucideIcon;
  op: OpName;
  input: (text: string) => unknown;
  hits: (out: unknown, text: string) => Hit[];
  /** Words inside things come after the things themselves. */
  last?: boolean;
};
export function finder<N extends OpName>(f: {
  title: string;
  icon?: LucideIcon;
  op: N;
  input: (text: string) => Input<N>;
  hits: (out: Output<N>, text: string) => Hit[];
  last?: boolean;
}): Finder {
  return f as unknown as Finder;
}

export type Feature = {
  /** Same as the folder name. */
  id: string;
  title: string;
  icon: LucideIcon;
  /** Where it sits in the sidebar. Leave out for screens reached from elsewhere. */
  group?: Group;
  /** Exclude owner-only destinations from discovery on paired devices. */
  ownerOnly?: boolean;
  order?: number;
  /** Its main address. */
  path: string;
  keywords?: string[];
  /** Operations it cannot work without. Until the engine has them the area does not appear. */
  needs: OpName[];
  /** Stay out of the sidebar until this is true, or the person opens it from search. */
  inUse?: InUse;
  /** How many things here wait for the person. A hook, so it can use `useOp`. */
  useBadge?: () => number;
  /** Address patterns and their screens, loaded when first opened. */
  routes: Record<string, Lazy<ScreenProps>>;
  /** Side-panel views by object kind: `{ task: () => import("./task-panel") }`. Open with `openPanel`. */
  panels?: Record<string, Lazy<PanelProps>>;
  /** Can explain a denied link without receiving any panel or record identifiers. */
  PanelDenied?: ComponentType;
  /**
   * Takes the whole window until it is no longer needed: the first start. `useNeeded` answers
   * `undefined` while it does not know yet.
   */
  first?: { useNeeded: () => boolean | undefined; Screen: ComponentType };
  /** Drawn while the app is open, whatever is on screen. For notices, not for pictures. */
  Always?: ComponentType;
  commands?: Command[];
  find?: Finder[];
};

export const defineFeature = (f: Feature) => f;
