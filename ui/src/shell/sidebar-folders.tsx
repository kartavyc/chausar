import { ArrowDown, ArrowUp, Copy, FolderInput, FolderPlus, Pencil, Pin, PinOff, Trash2 } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type DragEvent } from "react";
import type { Agent, DirectPeople } from "@/contracts";
import { useEngine, type Engine } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, type MenuItem } from "@/kit";
import {
  readLayout,
  reorder,
  sidebarTree,
  type Entry,
  type Folder,
  type Layout,
  type SidebarChannel,
  type Pin as Position,
} from "./sidebar-tree";

// Keep user-entered labels through drawer closes, but never persist private names.
// A new login creates a new engine even if the address is the same.
const windows = new WeakMap<Engine, Map<string, Map<string, string>>>();
function names(engine: Engine, scope: string) {
  let spaces = windows.get(engine);
  if (!spaces) windows.set(engine, (spaces = new Map()));
  let labels = spaces.get(scope);
  if (!labels) spaces.set(scope, (labels = new Map()));
  return labels;
}
type Edit = { action: "create" | "duplicate" | "rename" | "delete"; id: string };
function load(key: string) {
  try {
    return readLayout(localStorage.getItem(key));
  } catch {
    return readLayout(null);
  }
}
export function useSidebarFolders(
  scope: string,
  workspace: string,
  agents: Agent[],
  chats: SidebarChannel[],
  people?: DirectPeople,
) {
  const key = "chausar.sidebar.layout." + scope;
  const labels = names(useEngine(), scope);
  const [layout, set] = useState(() => load(key));
  const [edit, show] = useState<Edit>();
  const [draft, change] = useState("");
  const [folded, fold] = useState<string[]>([]);
  const tree = useMemo(
    () => sidebarTree(layout, labels, workspace, agents, chats, people),
    [layout, labels, workspace, agents, chats, people],
  );
  const dragging = useRef<{ id: string; siblings: Folder[] } | null>(null);
  const [over, highlight] = useState<string>();
  useEffect(() => {
    const refresh = (e: StorageEvent) => {
      if (e.key !== key && e.key !== null) return;
      set(load(key));
      show(undefined);
    };
    window.addEventListener("storage", refresh);
    return () => window.removeEventListener("storage", refresh);
  }, [key]);
  function save(next: Layout) {
    set(next);
    try {
      localStorage.setItem(key, JSON.stringify(next));
    } catch {
      /* Still usable in a private window. */
    }
  }
  function closed(id: string) {
    return id.startsWith("g:") ? folded.includes(id) : layout.closed.includes(id);
  }
  function toggle(id: string) {
    const update = (ids: string[]) => (ids.includes(id) ? ids.filter((k) => k !== id) : [...ids, id]);
    // Folding an engine group alone should never write its members' IDs.
    if (id.startsWith("g:")) fold(update);
    else save({ ...layout, closed: update(layout.closed) });
  }
  function reveal(to: string) {
    const path = tree.path(to);
    fold((ids) => ids.filter((k) => !path.some((f) => f.id === k)));
  }
  // A move between lists remounts the row. Restore keyboard focus on its new button.
  function focusRow(id: string) {
    requestAnimationFrame(() => {
      if (document.activeElement === document.body)
        document.querySelector<HTMLElement>(`[data-sidebar-row="${CSS.escape(id)}"]`)?.focus();
    });
  }
  function move(id: string, to: string, pin?: Position) {
    if (!tree.accepts(id, to)) return;
    reveal(to);
    save(tree.move(id, to, pin));
    focusRow(id);
  }
  function start(action: Edit["action"], id = "") {
    const current = tree.folders.find((f) => f.id === id)?.label ?? "";
    change(
      action === "rename" ? current : action === "duplicate" ? t("Copy of {name}", { name: current }) : "",
    );
    show({ action, id });
  }
  const name = cleanText(draft);
  const editing = edit && tree.folders.find((f) => f.id === edit.id);
  const dest = edit?.action === "create" ? edit.id : editing ? tree.parent(editing.id) : "";
  const conflict = tree
    .children(dest)
    .some((f) => f.label === name && (edit?.action !== "rename" || f.id !== edit.id));
  const deleting = edit?.action === "delete";
  const valid = deleting || (!!name && !conflict && (edit?.action !== "rename" || name !== editing?.label));
  function submit() {
    if (!valid || !edit || (edit.id && !editing)) return;
    const { action, id } = edit;
    if (action === "delete") {
      labels.delete(id);
      save(tree.remove(id));
    } else if (action === "rename") {
      labels.set(id, name);
      set({ ...layout });
    } else {
      const next = { ...layout, folders: [...layout.folders], parent: { ...layout.parent } };
      // Duplicate the structure, never agents, conversations or people.
      function add(label: string, to: string, source?: string) {
        const key = "f:" + crypto.randomUUID();
        labels.set(key, label);
        next.folders.push(key);
        next.parent[key] = to;
        if (source) for (const child of tree.children(source)) add(child.label, key, child.id);
      }
      add(name, dest, action === "duplicate" ? id : undefined);
      reveal(dest);
      next.closed = next.closed.filter((k) => k !== dest && k !== "all");
      save(next);
    }
    show(undefined);
  }
  function arrange(item: Folder, siblings: Folder[]): MenuItem[] {
    const at = siblings.indexOf(item);
    const up = siblings[at - 1],
      down = siblings[at + 1];
    return [
      up && {
        label: t("Move up"),
        icon: ArrowUp,
        onSelect: () => save(reorder(layout, siblings, item.id, up.id, false)),
      },
      down && {
        label: t("Move down"),
        icon: ArrowDown,
        onSelect: () => save(reorder(layout, siblings, item.id, down.id, true)),
      },
    ];
  }
  function destinations(id: string, folder: boolean) {
    const current = tree.parent(id);
    const items: MenuItem[] = [
      !!current && { label: folder ? t("Top level") : t("Unassigned"), onSelect: () => move(id, "") },
      ...tree.folders
        .filter((f) => f.id !== current && tree.accepts(id, f.id))
        .map((f) => ({
          label: tree
            .path(f.id)
            .map((p) => p.label)
            .join(" / "),
          onSelect: () => move(id, f.id),
        })),
    ];
    return items.some(Boolean) && { label: t("Move to folder"), icon: FolderInput, items };
  }
  function folderMenu(folder: Folder, siblings: Folder[]): MenuItem[] {
    const id = folder.id;
    return [
      tree.path(id).length < 3 && {
        label: t("New subfolder"),
        icon: FolderPlus,
        onSelect: () => start("create", id),
      },
      { label: t("Rename folder"), icon: Pencil, onSelect: () => start("rename", id) },
      { label: t("Duplicate folder"), icon: Copy, onSelect: () => start("duplicate", id) },
      destinations(id, true),
      ...arrange(folder, siblings),
      "separator",
      { label: t("Delete folder"), icon: Trash2, danger: true, onSelect: () => start("delete", id) },
    ];
  }
  function entryMenu(entry: Entry, siblings: Entry[]): MenuItem[] {
    const { id } = entry,
      parent = tree.parent(id),
      pin = tree.pin(id);
    const options: MenuItem[] = [
      pin !== "top" && { label: t("Pin to top"), onSelect: () => move(id, parent, "top") },
      !!parent &&
        pin !== "folder" && { label: t("Pin in folder"), onSelect: () => move(id, parent, "folder") },
      !!pin && { label: t("Unpin"), icon: PinOff, onSelect: () => move(id, parent) },
    ];
    return [
      { label: t("Pin"), icon: Pin, items: options },
      destinations(id, false),
      ...arrange(
        entry,
        siblings.filter((s) => tree.pin(s.id) === pin),
      ),
    ];
  }
  // Accept drags begun in this instance only. No names or IDs on the system clipboard.
  function drag(id: string, siblings: Folder[], folder = false) {
    function target(e: DragEvent) {
      const from = dragging.current;
      if (!from || from.id === id) return;
      const same = from.siblings.some((s) => s.id === id) && tree.pin(from.id) === tree.pin(id);
      if (!same) {
        if (tree.sections.some((s) => s.id === from.id)) return;
        return folder && tree.parent(from.id) !== id && tree.accepts(from.id, id) ? "inside" : undefined;
      }
      const rect = e.currentTarget.getBoundingClientRect();
      const ratio = (e.clientY - rect.top) / rect.height;
      if (folder && ratio > 0.25 && ratio < 0.75 && tree.accepts(from.id, id)) return "inside";
      return ratio < 0.5 ? "before" : "after";
    }
    function end() {
      dragging.current = null;
      highlight(undefined);
    }
    return {
      draggable: !!id,
      onDragStart: (e: DragEvent) => {
        e.stopPropagation();
        dragging.current = { id, siblings };
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", "");
      },
      onDragEnd: end,
      onDragOver: (e: DragEvent) => {
        const where = target(e);
        if (!where) return;
        e.preventDefault();
        highlight(where + id);
      },
      onDragLeave: () => highlight(undefined),
      onDrop: (e: DragEvent) => {
        const where = target(e),
          from = dragging.current;
        end();
        if (!from || !where) return;
        e.preventDefault();
        if (where === "inside") move(from.id, id);
        else save(reorder(layout, siblings, from.id, id, where === "after"));
      },
      style: {
        boxShadow:
          over === "inside" + id
            ? "inset 0 0 0 2px var(--accent)"
            : over === "before" + id
              ? "inset 0 2px var(--accent)"
              : over === "after" + id
                ? "inset 0 -2px var(--accent)"
                : undefined,
      },
    };
  }
  const title = deleting
    ? t("Delete folder")
    : edit?.action === "rename"
      ? t("Rename folder")
      : edit?.action === "duplicate"
        ? t("Duplicate folder")
        : edit?.id
          ? t("New subfolder")
          : t("New folder");
  const dialog = edit && (!edit.id || editing) && (
    <Dialog
      open
      title={title}
      onOpenChange={(o) => !o && show(undefined)}
      about={
        deleting
          ? t("Anything in {name} moves up one level. No chats, people or agents are deleted.", {
              name: editing!.label,
            })
          : edit.action === "duplicate"
            ? t("Only the folders are copied.")
            : undefined
      }
      actions={
        <>
          <Button onClick={() => show(undefined)}>{t("Cancel")}</Button>
          <Button kind={deleting ? "danger" : "primary"} disabled={!valid} onClick={submit}>
            {deleting ? t("Delete folder") : t("Save")}
          </Button>
        </>
      }
    >
      {!deleting && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            submit();
          }}
        >
          <Field
            label={t("Folder name")}
            error={conflict ? t("Choose another name in this folder.") : undefined}
            hint={t("Names stay in this window until you reload. Your layout stays on this device.")}
          >
            <Input autoFocus maxLength={80} value={draft} onChange={(e) => change(e.target.value)} />
          </Field>
        </form>
      )}
    </Dialog>
  );
  return {
    tree,
    closed,
    toggle,
    arrange,
    create: () => start("create"),
    folderMenu,
    entryMenu,
    drag,
    dialog,
  };
}
export type Organization = ReturnType<typeof useSidebarFolders>;
