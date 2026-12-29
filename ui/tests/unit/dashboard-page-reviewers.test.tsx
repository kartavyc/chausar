import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { PageReviewers } from "@/features/dashboards/page-reviewers";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const state = vi.hoisted(() => ({
  call: vi.fn(),
  revision: "initial",
  granted: false,
  editing: false,
  limited: false,
  viewer: false,
}));
vi.mock("@/engine", () => ({
  useEngine: () => ({}),
  useWorkspace: () => ({ id: "studio" }),
  useCall: () => state.call,
  opQuery: () => ({}),
}));
vi.mock("@tanstack/react-query", () => ({
  useQuery: () => ({
    isFetchedAfterMount: true,
    refetch: async () => {},
    data: {
      restricted: state.granted,
      revision: state.revision,
      devices: ["tablet", "phone"].map((device_id) => ({
        name: "reader@example.test",
        role: state.viewer ? "viewer" : "member",
        edit_widget: state.editing ? "jobs" : undefined,
        edit_value: state.limited ? "Waiting" : undefined,
        device_id,
        first_version: state.granted && device_id === "phone" ? 2 : undefined,
      })),
      versions: [3, 2, 1],
      lists: [
        {
          widget: "jobs",
          table: "Orders",
          label: "Status",
          field: "step",
          record_type: "order",
          schema: 1,
          values: ["Waiting", "Ready"],
        },
      ],
    },
  }),
}));
vi.mock("@/kit", () => ({
  Dialog: ({ actions, children }: { actions: ReactNode; children: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Field: "div",
  List: "div",
  Row: ({
    title,
    sub,
    meta,
    children,
  }: {
    title: string;
    sub: string;
    meta: ReactNode;
    children: ReactNode;
  }) => (
    <div>
      {title}
      {sub}
      {meta}
      {children}
    </div>
  ),
  Button: ({ disabled, onClick, children }: ComponentProps<"button">) => (
    <button disabled={disabled} onClick={onClick}>
      {children}
    </button>
  ),
  Select: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (id: string) => void;
  }) =>
    options.map(({ value, label }) => (
      <button key={value} onClick={() => onChange(value)}>
        {label}
      </button>
    )),
}));

let root: Root;
let host: Element;
const target = { id: "board", page: "notes", version: 3 };
const render = () =>
  act(async () =>
    root.render(<PageReviewers target={target} title="Notes" close={vi.fn()} refresh={vi.fn()} />),
  );
function button(label: string) {
  const found = host.find((e) => e.tagName === "BUTTON" && e.textContent === label)[0];
  if (!found) throw Error(host.textContent);
  return found;
}
const click = (label: string) => act(async () => void dispatch(host, button(label), "click"));
beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  state.revision = "initial";
  state.granted = false;
  state.editing = false;
  state.limited = false;
  state.viewer = false;
  state.call.mockReset();
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
});

it("keeps earlier history tied to one device and a single reviewed revision", async () => {
  await render();
  expect(host.textContent).toContain("Check the device ID");
  await click("reader@example.test (Team member, tablet)");
  await click("Version 1");
  await click("reader@example.test (Team member, phone)");
  await click("Review grant");
  expect(host.textContent).toContain("from version 3 onward");
  expect(host.textContent).toContain("turns off dashboard alerts");
  await click("Back");
  await click("Version 1");
  await click("Review grant");
  expect(host.textContent).toContain("from version 1 onward");
  state.revision = "changed";
  await render();
  expect(button("Grant page access").attributes.has("disabled")).toBe(true);
  expect(state.call).not.toHaveBeenCalled();
  await click("Back");
  await click("Review grant");
  expect(host.textContent).toContain("from version 3 onward");
  await click("Back");
  await click("Version 2");
  await click("Review grant");
  await click("Grant page access");
  expect(state.call).toHaveBeenCalledExactlyOnceWith("dashboards.set_page_reviewer", {
    ...target,
    device_id: "phone",
    revision: "changed",
    first_version: 2,
  });
});

it("explains the first restriction in Hindi and revokes only the selected pairing", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  await render();
  expect(host.textContent).toContain("डिवाइस की आईडी जाँचें");
  await click("reader@example.test (टीम का सदस्य, phone)");
  await click("दी जाने वाली पहुँच देखें");
  expect(host.textContent).toContain("डैशबोर्ड के अलर्ट भी बंद हो जाएँगे");
  await click("पीछे");
  state.granted = true;
  state.revision = "granted";
  await render();
  await click("पहुँच हटाएँ");
  expect(host.textContent).toContain("डैशबोर्ड की पहुँच सीमित रहेगी");
  await click("पेज की पहुँच हटाएँ");
  expect(state.call).toHaveBeenCalledExactlyOnceWith("dashboards.set_page_reviewer", {
    ...target,
    device_id: "phone",
    revision: "granted",
    first_version: null,
  });
});

it("reviews one existing member’s field and refuses a stale list choice", async () => {
  const label = "Orders (jobs), Status (order.step)";
  await render();
  expect(host.textContent).not.toContain(label);
  state.granted = true;
  state.viewer = true;
  await render();
  expect(host.textContent).not.toContain(label);
  state.viewer = false;
  await render();
  await click(label);
  expect(host.textContent).toContain("Team member, phone");
  expect(host.textContent).toContain(label);
  expect(host.textContent).toContain("version 3");
  expect(host.textContent).toContain("original records");
  await click("Only “Ready”");
  state.revision = "schema changed";
  await render();
  expect(button("Save list access").attributes.has("disabled")).toBe(true);
  expect(state.call).not.toHaveBeenCalled();
  await click("Back");
  await click(label);
  expect(button("Save list access").attributes.has("disabled")).toBe(true);
  await click("Any available value");
  await click("Save list access");
  expect(state.call).toHaveBeenCalledExactlyOnceWith("dashboards.set_page_reviewer", {
    ...target,
    device_id: "phone",
    revision: state.revision,
    first_version: 2,
    edit_widget: "jobs",
    all_values: true,
  });
});

it("removes the edit grant in Hindi without changing the page history grant", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  state.granted = state.editing = true;
  await render();
  await click("सिर्फ़ पढ़ें");
  expect(host.textContent).toContain("अब भी पढ़ा जा सकेगा");
  await click("सूची की पहुँच सहेजें");
  expect(state.call).toHaveBeenCalledExactlyOnceWith("dashboards.set_page_reviewer", {
    ...target,
    device_id: "phone",
    revision: state.revision,
    first_version: 2,
    edit_widget: null,
  });
});

it("narrows history in place and warns that the list grant will end", async () => {
  state.granted = state.editing = true;
  await render();
  expect(host.textContent).not.toContain("Version 1 onward");
  await click("Version 3 onward");
  expect(host.textContent).toContain("List edits will also stop");
  await click("Limit version access");
  expect(state.call).toHaveBeenCalledExactlyOnceWith("dashboards.set_page_reviewer", {
    ...target,
    device_id: "phone",
    revision: state.revision,
    first_version: 3,
  });
});

it("limits the reviewed field to one destination and requires an explicit choice to widen it", async () => {
  state.granted = true;
  await render();
  await click("Orders (jobs), Status (order.step)");
  await click("Only “Waiting”");
  await click("Save list access");
  const grant = {
    ...target,
    device_id: "phone",
    revision: state.revision,
    first_version: 2,
    edit_widget: "jobs",
  };
  expect(state.call).toHaveBeenCalledExactlyOnceWith("dashboards.set_page_reviewer", {
    ...grant,
    edit_value: "Waiting",
  });
  state.editing = state.limited = true;
  await render();
  await click("Only “Waiting”");
  await click("Any available value");
  await click("Save list access");
  expect(state.call).toHaveBeenLastCalledWith("dashboards.set_page_reviewer", { ...grant, all_values: true });
});
