import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Agent, Asset, Generation } from "@/contracts";
import { ProfilePortrait } from "@/features/agents/profile-portrait";
import { ProfilePortraitTarget } from "@/features/content/chat-asset-portrait";
import { prefs } from "@/kit/prefs";

const { read, write } = vi.hoisted(() => ({ read: vi.fn(), write: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "bindery", state: "active" }),
  useHasAll: () => true,
  useHas: () => true,
  useAction: () => ({ mutate: write }),
  useOp: read,
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => true,
  useMay: () => true,
  useAgentAccess: () => () => true,
}));
vi.mock("@/features/agents/use-agents", () => ({ Face: () => null }));
vi.mock("@/features/content/common", () => ({ Thumb: () => null }));

const agent = {
  id: "lina",
  name: "Lina Roy",
  workspace_id: "bindery",
  state: "active",
  portrait: "old",
} as Agent;
const generation = { id: "gen-fern", kind: "image", state: "done", asset_ids: ["asset-fern"] } as Generation;
const asset = {
  id: "asset-fern",
  kind: "image",
  state: "active",
  mime: "image/webp",
  name: "Fern illustration",
  provenance: { generation_id: generation.id },
  meta: { thumb: "fern-thumb" },
} as Asset;
const render = (picture: Asset, made: Generation) => {
  read.mockImplementation((op: string) => {
    if (op === "content.generation_get") return { data: made };
    if (op === "content.asset_get") return { data: { asset: picture } };
    throw new Error("Unexpected request " + op);
  });
  return renderToStaticMarkup(
    <ProfilePortraitTarget value={agent}>
      <ProfilePortrait agent={agent} ids={[generation.id]} onMade={write} />
    </ProfilePortraitTarget>,
  );
};

afterEach(() => {
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.clearAllMocks();
});

it.each(["en", "hi"] as const)("leaves a separate picture decision after the rename in %s", (language) => {
  prefs.set((p) => ({ ...p, language }));
  const hindi = language === "hi";
  const use = hindi ? "एजेंट के पोर्ट्रेट के लिए इस्तेमाल करें" : "Use as agent portrait";
  const html = render(asset, generation);
  for (const item of [
    "Lina Roy",
    "Fern illustration",
    "image/jpeg,image/png,image/webp",
    hindi ? "तस्वीर बदलें" : "Replace picture",
    hindi ? "तस्वीर हटाएँ" : "Remove picture",
    hindi ? "पोर्ट्रेट बनाएँ" : "Generate a portrait",
    use,
  ])
    expect(html).toContain(item);
  const wrong = render({ ...asset, provenance: { ...asset.provenance, generation_id: "other" } }, generation);
  expect(wrong).not.toContain(use);
  expect(wrong).toContain(
    hindi ? "कॉन्टेंट की यह तस्वीर अब उपलब्ध नहीं है।" : "This Content picture is no longer available.",
  );
  expect(render(asset, { ...generation, id: "other" })).not.toContain(use);
  expect(render({ ...asset, state: "archived" }, generation)).not.toContain(use);
  expect(write).not.toHaveBeenCalled();
});
