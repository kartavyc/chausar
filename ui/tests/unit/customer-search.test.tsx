import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Document, dispatch } from "./fake-dom";

const query = vi.fn();
vi.mock("@/engine", () => ({
  useHas: (op: string) => op === "objects.type_get",
  useAction: () => ({}),
  useOp: (op: string, input: unknown) => {
    if (op === "objects.type_get") return { data: { fields: [{ key: "tags", kind: "multi_select" }] } };
    query(input);
    return { data: { rows: [], total: 51 } };
  },
}));
vi.mock("@/shell/role", () => ({ useOwner: () => true, useCan: () => () => true }));
vi.mock("@/kit", () => ({
  Page: ({ children }: { children: ReactNode }) => children,
  Button: ({ children, onClick }: { children: ReactNode; onClick: () => void }) => (
    <button onClick={onClick}>{children}</button>
  ),
  SearchField: ({
    value,
    placeholder,
    onChange,
  }: {
    value: string;
    placeholder: string;
    onChange: (text: string) => void;
  }) => (
    <input
      placeholder={placeholder}
      value={value}
      onInput={(e) => onChange(e.currentTarget.value)}
      readOnly
    />
  ),
  Load: () => null,
  Empty: () => null,
  Segmented: () => null,
}));
vi.mock("@/features/customers/brief", () => ({ FollowUps: () => null }));
vi.mock("@/features/customers/directory", () => ({ Directory: () => null }));
vi.mock("@/features/customers/add-customer", () => ({ AddCustomer: () => null }));

let root: Root;
let doc: Document;
let go: typeof import("@/shell/router").go;
const location = new URL("https://fixture.invalid/customers");
const replaceState = vi.fn((_: unknown, _title: string, to: string) => {
  location.href = new URL(to, location).href;
});

beforeEach(async () => {
  vi.useFakeTimers();
  location.search = "?q=North&tag=Retail";
  replaceState.mockClear();
  doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    location,
    history: { replaceState },
  });
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  ({ go } = await import("@/shell/router"));
  const { default: CustomersScreen } = await import("@/features/customers/screen");
  root = createRoot(doc.body as never);
  act(() => root.render(<CustomersScreen />));
});
afterEach(() => {
  act(() => root?.unmount());
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetModules();
});

function field(label: string) {
  return doc.body.find((el) => el.getAttribute("placeholder") === label)[0]! as typeof doc.body & {
    value: string;
  };
}
function type(label: string, value: string) {
  const input = field(label);
  input.value = value;
  act(() => {
    dispatch(doc.body, input, "input");
  });
}
function wait(ms: number) {
  act(() => {
    vi.advanceTimersByTime(ms);
  });
}
function traverse(search: string) {
  act(() => {
    location.search = search;
    window.dispatchEvent(new Event("popstate"));
  });
}
const search = "Search customers";
const tag = "Filter by tag";

it("debounces each field independently and keeps the latest customer panel and other filters", () => {
  type(search, "S");
  wait(100);
  type(search, "South");
  wait(100);
  type(tag, "Trade");
  act(() => go("/customers?q=North&tag=Retail&panel=customer:second", { replace: true }));
  wait(99);
  expect(location.searchParams.get("q")).toBe("North");
  wait(1);
  expect(location.searchParams.get("q")).toBe("South");
  expect(field(tag).value).toBe("Trade");
  wait(100);
  expect(Object.fromEntries(location.searchParams)).toEqual({
    q: "South",
    tag: "Trade",
    panel: "customer:second",
  });
  expect(query).toHaveBeenLastCalledWith(
    expect.objectContaining({
      search: "South",
      where: [{ field: "tags", op: "contains", value: "Trade" }],
    }),
  );
});

it("restores both fields on Back and Forward even with pending edits and unchanged parameters", () => {
  type(search, "pending");
  type(tag, "pending");
  wait(199);
  traverse("?q=North&tag=Trade");
  wait(250);
  expect(field(search).value).toBe("North");
  expect(field(tag).value).toBe("Trade");
  traverse("?q=East&tag=Retail");
  wait(250);
  expect(field(search).value).toBe("East");
  expect(field(tag).value).toBe("Retail");
  expect(replaceState).not.toHaveBeenCalled();
});

it("discards stale typing on external replacement, reset and Clear filters", () => {
  type(search, "old");
  type(tag, "old");
  act(() => go("/customers", { replace: true }));
  wait(300);
  expect(location.search).toBe("");
  expect(field(search).value).toBe("");
  expect(field(tag).value).toBe("");
  act(() => go("/customers?q=East&tag=Trade", { replace: true }));
  wait(300);
  expect(field(search).value).toBe("East");
  expect(field(tag).value).toBe("Trade");
  type(search, "new");
  type(tag, "new");
  const clear = doc.body.find((e) => e.tagName === "BUTTON" && e.textContent === "Clear filters")[0]!;
  act(() => {
    dispatch(doc.body, clear, "click");
  });
  wait(300);
  expect(location.search).toBe("");
});

it("returns to the first page when a restored tag changes the results", () => {
  const results = doc.body.find((e) => e.getAttribute("role") === "region")[0]!;
  Object.assign(results, { scrollIntoView: vi.fn() });
  const next = doc.body.find((e) => e.tagName === "BUTTON" && e.textContent === "Next")[0]!;
  act(() => {
    dispatch(doc.body, next, "click");
  });
  expect(query).toHaveBeenLastCalledWith(expect.objectContaining({ offset: 50 }));
  traverse("?q=North&tag=Trade");
  expect(query).toHaveBeenLastCalledWith(expect.objectContaining({ offset: 0, search: "North" }));
});

it("cancels a pending tag when switching to leads and preserves the search", () => {
  type(tag, "stale");
  act(() => go("/customers?q=North&tag=Retail&state=lead", { replace: true }));
  wait(300);
  expect(location.search).toBe("?q=North&tag=Retail&state=lead");
  expect(field("Search leads").value).toBe("North");
  act(() => go("/customers?q=North&tag=Retail", { replace: true }));
  expect(field(tag).value).toBe("Retail");
  wait(300);
  expect(location.search).toBe("?q=North&tag=Retail");
});
