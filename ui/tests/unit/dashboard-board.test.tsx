import { act, useState, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Object as RecordRow, TypeDef, Update, Widget } from "@/contracts";
import { LiveTable } from "@/features/dashboards/records";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const sent: Update[] = [];
const pageSave = vi.fn();
const denied = new Set<string>();
let stored: RecordRow[];
let kind: TypeDef;
let root: Root;
let page: Document;

vi.mock("@/engine", () => ({
  useStatus: () => ({ state: "online" }),
  useWorkspace: () => ({ id: "workspace" }),
  useOp: () => ({ data: kind }),
  // The engine's two rules that matter here: the version must match, and the answer is the record.
  useAction: (name: string, options: { onSuccess: (record: RecordRow) => void }) => {
    const [error, setError] = useState<{ code: string; message: string }>();
    return {
      isPending: false,
      error,
      mutate: (input: Update) => {
        if (name === "dashboards.page_update_record") return pageSave(input);
        sent.push(input);
        const row = stored.find((r) => r.id === input.id);
        if (!row || row.version !== input.version)
          return setError({ code: "conflict", message: "Changed elsewhere" });
        const next = { ...row, version: row.version + 1, fields: { ...row.fields, ...input.fields } };
        stored = stored.map((r) => (r === row ? next : r));
        options.onSuccess(next);
      },
    };
  },
}));
vi.mock("@/shell/role", () => ({ useCan: () => (op: string) => !denied.has(op) }));
vi.mock("@/shell/panel", () => ({ canOpen: () => true, openPanel: vi.fn() }));
vi.mock("@/shell/router", () => ({ go: vi.fn() }));
vi.mock("@/features/records/form", () => ({ RecordDialog: () => null }));
vi.mock("@/features/records/kinds", () => ({
  addWords: () => "Add record",
  sayFilter: () => "",
  placeOf: () => "entry",
}));
vi.mock("@/kit", () => ({
  cx: (...names: unknown[]) => names.filter(Boolean).join(" "),
  date: String,
  full: String,
  money: String,
  toast: vi.fn(),
  Time: () => null,
  Waiting: () => null,
  Table: ({
    rows,
    columns,
    id,
  }: {
    rows: RecordRow[];
    id: (row: RecordRow) => string;
    columns: { id: string; cell: (row: RecordRow) => ReactNode }[];
  }) => (
    <table>
      {rows.map((row) => (
        <tr key={id(row)}>
          {columns.map((column) => (
            <td key={column.id}>{column.cell(row)}</td>
          ))}
        </tr>
      ))}
    </table>
  ),
  Button: ({ children, onClick, disabled, "aria-label": label }: ComponentProps<"button">) => (
    <button onClick={onClick} disabled={disabled} aria-label={label}>
      {children}
    </button>
  ),
  IconButton: ({ label, onFocus }: ComponentProps<"button"> & { label: string }) => (
    <button aria-label={label} onFocus={onFocus} />
  ),
  Segmented: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
  }) =>
    options.map((option) => (
      <button key={option.value} onClick={() => onChange(option.value)}>
        {option.label}
      </button>
    )),
  Menu: ({
    label,
    trigger,
    items,
  }: {
    label: string;
    trigger: ReactNode;
    items: { label: string; onSelect: () => void }[];
  }) => (
    <>
      {trigger}
      {items.map((item) => (
        <button key={item.label} aria-label={`${label}: ${item.label}`} onClick={item.onSelect} />
      ))}
    </>
  ),
  Dialog: ({ title, children, actions }: { title: string; children: ReactNode; actions: ReactNode }) => (
    <aside aria-label={title}>
      {children}
      {actions}
    </aside>
  ),
  ErrorNote: ({ error }: { error: { message: string } }) => <p>{error.message}</p>,
  Field: ({ children }: { children: ReactNode }) => children,
  Select: ({ value }: { value: string }) => <output>{value}</output>,
}));

const record = (id: string, title: string, stage: string | undefined, version = 1): RecordRow => ({
  id,
  workspace_id: "workspace",
  type: "job",
  title,
  fields: stage === undefined ? {} : { stage },
  version,
  created_at: 1,
  updated_at: 1,
  archived: false,
});
const widget: Widget = {
  id: "live",
  kind: "records",
  title: "Jobs",
  query: { records: { type: "job" } },
  options: { columns: ["stage"], change: "stage" },
};

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  sent.length = 0;
  pageSave.mockReset();
  denied.clear();
  prefs.set((p) => ({ ...p, language: "en" }));
  kind = {
    name: "job",
    title: "Job",
    plural: "Jobs",
    title_field: "name",
    version: 1,
    fields: [
      { key: "name", title: "Name", kind: "text" },
      { key: "stage", title: "Stage", kind: "select", options: ["todo", "doing", "done"] },
    ],
  };
  stored = [record("one", "Paint the gate", "todo"), record("two", "Fix the tap", "doing")];
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
});

const show = (presenting = false) =>
  act(() =>
    root.render(
      <LiveTable w={{ ...widget }} data={{ rows: stored, total: stored.length }} presenting={presenting} />,
    ),
  );
const named = (label: string) =>
  page.body.find((e) => (e.getAttribute("aria-label") ?? e.textContent) === label);
const button = (label: string) => named(label).find((e) => e.tagName === "BUTTON");
const column = (value: string) => page.body.find((e) => e.getAttribute("data-column") === value)[0]!;
const card = (title: string) =>
  page.body.find((e) => e.tagName === "LI" && e.textContent.includes(title))[0]!;
const dialog = () => page.body.find((e) => e.tagName === "ASIDE")[0];

async function click(label: string) {
  const target = button(label);
  if (!target || target.getAttribute("disabled") !== null) throw new Error(`No enabled button: ${label}`);
  await act(() => void dispatch(page.body, target, "click"));
}
function transfer() {
  const held = new Map<string, string>();
  return {
    get types() {
      return [...held.keys()];
    },
    setData: (type: string, value: string) => void held.set(type, value),
    getData: (type: string) => held.get(type) ?? "",
  };
}
async function fire(target: Element, type: string, dataTransfer: object) {
  let prevented = false;
  await act(() => {
    prevented = dispatch(page.body, target, type, { dataTransfer }).defaultPrevented;
  });
  return prevented;
}
async function drag(title: string, to: string) {
  const data = transfer();
  await fire(card(title), "dragstart", data);
  const over = await fire(column(to), "dragover", data);
  await fire(column(to), "drop", data);
  // A browser ends every drag, taken or not. A moved card may be gone by then.
  if (card(title)) await fire(card(title), "dragend", data);
  return over;
}

it("moves a dragged card only after review, against the version that was picked up", async () => {
  await show();
  await click("Board");
  expect(column("todo").textContent).toContain("Paint the gate");
  expect(await drag("Paint the gate", "done")).toBe(true);
  expect(dialog()?.textContent).toContain("done");
  expect(sent).toEqual([]);
  await click("Save change");
  expect(sent).toEqual([{ id: "one", version: 1, fields: { stage: "done" } }]);
  await show();
  expect(column("done").textContent).toContain("Paint the gate");
});

it("offers the same move from a menu and cancels without writing", async () => {
  await show();
  await click("Board");
  expect(button("Move Paint the gate: Todo")).toBeUndefined();
  await click("Move Paint the gate: Doing");
  expect(dialog()?.textContent).toContain("doing");
  await click("Cancel");
  expect(dialog()).toBeUndefined();
  expect(sent).toEqual([]);
});

it("ignores a drop on the same column, a foreign drag and a drop that names another record", async () => {
  await show();
  await click("Board");
  expect(await drag("Paint the gate", "todo")).toBe(false);
  expect(await fire(column("done"), "dragover", transfer())).toBe(false);
  await fire(column("done"), "drop", transfer());
  await fire(card("Paint the gate"), "dragstart", transfer());
  await fire(column("done"), "drop", transfer());
  expect(dialog()).toBeUndefined();
  expect(sent).toEqual([]);
});

it("refuses to save when the record changes while it is being dragged", async () => {
  await show();
  await click("Board");
  const data = transfer();
  await fire(card("Paint the gate"), "dragstart", data);
  stored = [record("one", "Paint the gate", "todo", 2), stored[1]!];
  await show();
  await fire(column("done"), "drop", data);
  expect(dialog()?.textContent).toContain("This record or table changed");
  expect(button("Save change")!.getAttribute("disabled")).not.toBeNull();
  expect(sent).toEqual([]);
});

it("undoes a saved move through another review, even after the card has left the list", async () => {
  await show();
  await click("Board");
  await click("Move Paint the gate: Done");
  await click("Save change");
  const saved = stored;
  stored = stored.filter((r) => r.id !== "one");
  await show();
  await click("Undo");
  expect(dialog()?.textContent).toContain("todo");
  expect(sent).toHaveLength(1);
  stored = saved;
  await click("Save change");
  expect(sent[1]).toEqual({ id: "one", version: 2, fields: { stage: "todo" } });
  await show();
  expect(page.body.textContent).toContain("Change undone");
  expect(button("Undo")).toBeUndefined();
});

it("does not undo over a later change, whether it is already listed or not", async () => {
  await show();
  await click("Board");
  await click("Move Paint the gate: Done");
  await click("Save change");
  // Another person writes before this list hears of it: the engine refuses the old version.
  stored = stored.map((r) => (r.id === "one" ? { ...r, version: 3 } : r));
  await click("Undo");
  await click("Save change");
  expect(page.body.textContent).toContain("This record or table changed");
  expect(stored[0]!.fields.stage).toBe("done");
  await click("Cancel");
  await show();
  expect(button("Undo")).toBeUndefined();
});

it("keeps unset records visible and offers no undo back to empty", async () => {
  stored = [record("one", "Paint the gate", undefined)];
  await show();
  await click("Board");
  expect(column("").textContent).toContain("Paint the gate");
  await click("Move Paint the gate: Todo");
  await click("Save change");
  await show();
  expect(button("Undo")).toBeUndefined();
  expect(column("")).toBeUndefined();
});

it("has no board without edit access, in presentation or for a checkbox", async () => {
  denied.add("objects.update");
  await show();
  expect(button("Board")).toBeUndefined();
  denied.clear();
  await show(true);
  expect(button("Board")).toBeUndefined();
  kind = { ...kind, fields: [kind.fields[0]!, { key: "stage", title: "Stage", kind: "boolean" }] };
  await show();
  expect(button("Board")).toBeUndefined();
});

it("drops the board as soon as edit access is withdrawn", async () => {
  await show();
  await click("Board");
  await click("Move Paint the gate: Done");
  denied.add("objects.update");
  await show();
  expect(dialog()).toBeUndefined();
  expect(button("Move Paint the gate: Done")).toBeUndefined();
  expect(sent).toEqual([]);
});

it("names the board controls in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  await show();
  await click("बोर्ड");
  expect(button("Paint the gate को दूसरे कॉलम में ले जाएँ: Done")).toBeDefined();
  await click("Paint the gate को दूसरे कॉलम में ले जाएँ: Done");
  await click("बदलाव सहेजें");
  await show();
  expect(page.body.textContent).toContain("Paint the gate का Stage सहेजा गया");
  expect(button("वापस लें")).toBeDefined();
});

it("uses only the reviewed page operation, freezes the grant and hides wider record controls", async () => {
  const grant = {
    id: "board",
    page: "today",
    version: 3,
    widget: "live",
    field: "stage",
    schema: 1,
    revision: "one",
  };
  kind = { ...kind, fields: [kind.fields[0]!, { key: "stage", title: "Packed", kind: "boolean" }] };
  stored = [{ ...stored[0]!, fields: { stage: false } }];
  const shared = (access = grant) =>
    act(() =>
      root.render(<LiveTable w={widget} data={{ rows: stored, total: 1 }} presenting grant={access} />),
    );
  const edit = "Change Packed for Paint the gate";
  for (const op of ["objects.update", "dashboards.page_update_record"]) {
    denied.add(op);
    await shared();
    expect(button(edit)).toBeUndefined();
    denied.clear();
  }
  await shared({ ...grant, schema: 2 });
  expect(button(edit)).toBeUndefined();
  await shared({ ...grant, widget: "other" });
  expect(button(edit)).toBeUndefined();
  await shared();
  expect(button("Open in Records")).toBeUndefined();
  expect(button("Add record")).toBeUndefined();
  await click(edit);
  expect(pageSave).not.toHaveBeenCalled();
  await shared({ ...grant, revision: "two" });
  expect(button("Save change")?.attributes.has("disabled")).toBe(true);
  await click("Cancel");
  await shared();
  await click(edit);
  await click("Save change");
  expect(pageSave).toHaveBeenCalledExactlyOnceWith({
    grant,
    record_id: "one",
    record_version: 1,
    value: true,
  });
  expect(sent).toEqual([]);
});
