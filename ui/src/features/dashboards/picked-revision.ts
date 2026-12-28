import type { Dashboard, RevisionChange, RevisionRequest } from "@/contracts";
import { type Edit, revise, selection } from "./revision";

/** A resize and the moves it causes must stay together, or cards could overlap. */
export function group(change: RevisionChange) {
  return ["width", "height", "place"].includes(change.field)
    ? "layout"
    : JSON.stringify([change.widget_id, change.field]);
}

/** Rebuild only the chosen edits from the reviewed version. The engine checks the
 * resulting draft and returns its actual differences for a separate publication. */
export function pickedRevision(d: Dashboard, request: RevisionRequest, changes: RevisionChange[]) {
  const scope = request.scope;
  const page = d.pages.find((p) => p.id === scope.page);
  if (!page || scope.version !== d.version || scope.id !== d.id) return;
  const picked = selection(page, new Set(scope.cards), [], !!scope.notes, "");
  const edits: Edit[] = [];
  const note = changes.find((c) => c.field === "add_note");
  for (const c of changes) {
    if (c.field === "place" || c.field === "add_note") continue;
    const card = picked.cards.findIndex((w) => w.id === c.widget_id) + 1;
    if (!card) return;
    edits.push({ card, field: c.field, value: c.after });
  }
  const added = { id: note?.widget_id ?? "", title: note?.card ?? "" };
  let updated = revise(page, picked, edits, added);
  // The engine places a new note *after* fitting the resized cards.
  if (note) updated = revise(updated, picked, [{ card: 0, field: "add_note", value: note.after }], added);
  return {
    id: d.id,
    comment: scope.comment,
    version: scope.version,
    stamp: scope.stamp,
    pages: d.pages.map((p) => (p === page ? updated : p)),
  };
}
