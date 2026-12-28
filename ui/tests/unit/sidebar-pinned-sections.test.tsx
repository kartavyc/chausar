import type { Agent } from "@/contracts";
import { prefs } from "@/kit/prefs";
import { SidebarRows } from "@/shell/sidebar-agent-rows";
import { useSidebarFolders } from "@/shell/sidebar-folders";
import { emptyLayout, type SidebarChannel } from "@/shell/sidebar-tree";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";

const workspace = "ws_print";
const folder = "f:proofs";
const agent: Agent = {
  id: "proofreader",
  workspace_id: workspace,
  name: "Kiran",
  lead: false,
  pinned: false,
  hidden: false,
  position: 0,
  state: "active",
  origin: "owner",
  activity: "idle",
  unread: 0,
  created_at: 1,
  updated_at: 1,
};
const channel: SidebarChannel = {
  id: "schedule",
  workspace_id: workspace,
  kind: "group",
  state: "open",
  title: "Print schedule",
  pinned: false,
  unread: 0,
};
let label: string;

vi.mock("@/engine", () => ({
  useEngine: () => ({}),
  useWorkspace: () => ({ id: workspace }),
}));
vi.mock("@/engine/files", () => ({ useFileUrl: () => ({ url: null }) }));
vi.mock("@/shell/sidebar-storage", () => ({
  useSidebarStorage: () => ({
    layout: {
      ...emptyLayout,
      folders: [folder],
      parent: { "a:proofreader": folder, "c:schedule": folder },
      pins: { "a:proofreader": "folder", "c:schedule": "folder" },
    },
    labels: new Map([[folder, label]]),
  }),
}));

function Roster() {
  const org = useSidebarFolders("synthetic", workspace, [agent], [channel]);
  return (
    <SidebarRows
      closed={false}
      actions={{
        org,
        asleep: false,
        openingId: null,
        canStartChat: () => false,
        menuFor: (entry) => org.entryMenu(entry, org.tree.rows(folder)),
        onOpen: () => {},
        onNewChat: () => {},
      }}
    />
  );
}

afterEach(() => prefs.set((p) => ({ ...p, language: "en" })));

it.each([
  { language: "en", name: "Print proofs", pinned: "Pinned", unassigned: "Unassigned" },
  { language: "hi", name: "छपाई के नमूने", pinned: "पिन किया हुआ", unassigned: "बिना ज़िम्मेदार के" },
] as const)("renders one accessible pinned row per entry in the $language named folder", (words) => {
  prefs.set((p) => ({ ...p, language: words.language }));
  label = words.name;
  const html = renderToStaticMarkup(<Roster />);
  expect(html).toContain(`role="group" aria-label="${words.unassigned}"`);
  expect(html).not.toContain(`role="group" aria-label="${words.pinned}"`);
  const namedFolder = `role="group" aria-label="${words.name}"`;
  expect(html).toContain(namedFolder);
  for (const id of ["a:proofreader", "c:schedule"]) {
    const row = `data-sidebar-row="${id}"`;
    expect(html.split(row)).toHaveLength(2);
    const markup = html.slice(html.indexOf(namedFolder));
    const button = markup.match(new RegExp(`<button[^>]*${row}[^>]*>`))?.[0];
    const description = button?.match(/aria-describedby="([^"]+)"/)?.[1];
    expect(description).toBeTruthy();
    expect(markup).toContain(`id="${description}" class="sr-only">${words.pinned}</span>`);
  }
});
