import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Agent, Asset, Generation } from "@/contracts";
import { portraitPreview } from "@/features/agents/portrait-pixels";
import {
  ChatAssetPortrait,
  ProfilePortraitTarget,
  generatedPicture,
} from "@/features/content/chat-asset-portrait";

const reader = vi.hoisted(() => ({ owner: true, manage: true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHasAll: () => true,
  useWorkspace: () => ({ id: "workspace", state: "active" }),
  useOp: (_op: string, _input: unknown, options: { enabled: boolean }) => ({
    data: options.enabled ? generation : undefined,
  }),
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => reader.owner,
  useAgentAccess: () => () => reader.manage,
}));

const asset = {
  id: "ast_test_picture",
  kind: "image",
  mime: "image/png",
  state: "active",
  provenance: { generation_id: "gen_test_picture" },
  meta: { thumb: "thumbnail" },
} as Asset;
const generation = {
  id: "gen_test_picture",
  kind: "image",
  state: "done",
  asset_ids: [asset.id],
} as Generation;

afterEach(() => vi.unstubAllGlobals());

it("offers the action only for the active picture linked to a completed image generation", () => {
  expect(generatedPicture(asset, generation)).toBe(true);
  expect(generatedPicture(asset)).toBe(false);
  for (const record of [
    { ...generation, kind: "video" },
    { ...generation, state: "submitted" },
    { ...generation, state: "failed" },
    { ...generation, asset_ids: ["ast_other"] },
    { ...generation, id: "gen_other" },
  ] as Generation[]) {
    expect(generatedPicture(asset, record)).toBe(false);
  }
  expect(generatedPicture({ ...asset, state: "archived" }, generation)).toBe(false);
  expect(generatedPicture({ ...asset, mime: "image/svg+xml" }, generation)).toBe(false);
  expect(generatedPicture({ ...asset, provenance: {} }, generation)).toBe(false);
});

it("suppresses the workspace portrait picker when the profile chat has a restricted reader or target", () => {
  const agent = { id: "ag_leena", workspace_id: "workspace", state: "active", hidden: false } as Agent;
  const action = createElement(ChatAssetPortrait, { asset });
  const render = (target?: Agent | null) =>
    renderToStaticMarkup(createElement(ProfilePortraitTarget.Provider, { value: target }, action));
  expect(render()).toContain("Use as agent portrait");
  expect(render(agent)).toContain("Use as agent portrait");
  expect(render(null)).toBe("");
  expect(render({ ...agent, workspace_id: "other" })).toBe("");
  expect(render({ ...agent, state: "paused" })).toBe("");
  try {
    reader.manage = false;
    expect(render(agent)).toBe("");
    reader.owner = false;
    expect(render()).toBe("");
  } finally {
    Object.assign(reader, { owner: true, manage: true });
  }
});

/** A synthetic WebP header. The stub stands in for the browser's decoder. */
function preview(width: number, height: number) {
  const bytes = Buffer.alloc(30);
  bytes.write("RIFF", 0);
  bytes.write("WEBPVP8X", 8);
  bytes.writeUIntLE(width - 1, 24, 3);
  bytes.writeUIntLE(height - 1, 27, 3);
  return { mime: "image/webp", base64: bytes.toString("base64") };
}

it("bounds compressed bytes and header dimensions before decoding the inline preview", async () => {
  const bitmap = { width: 320, height: 160, close: vi.fn() };
  const decode = vi.fn().mockResolvedValue(bitmap);
  vi.stubGlobal("createImageBitmap", decode);
  for (const picture of [
    preview(321, 160),
    preview(160, 321),
    { mime: "image/png", base64: preview(160, 160).base64 },
    { mime: "image/webp", base64: "a".repeat(700_000) },
    { mime: "image/webp", base64: "https://example.invalid/portrait.webp" },
    { mime: "image/webp", base64: btoa('<svg><image href="https://example.invalid/photo"/></svg>') },
  ]) {
    expect(await portraitPreview(picture)).toBeNull();
  }
  expect(decode).not.toHaveBeenCalled();
  expect(await portraitPreview(preview(320, 160))).toBe(bitmap);
  expect(decode).toHaveBeenCalledWith(expect.any(Blob), { imageOrientation: "from-image" });
  expect(bitmap.close).not.toHaveBeenCalled();
  bitmap.width = 321;
  expect(await portraitPreview(preview(320, 160))).toBeNull();
  expect(bitmap.close).toHaveBeenCalledOnce();
});
