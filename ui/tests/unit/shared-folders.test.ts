import { expect, it } from "vitest";
import type { SharedFolderReview } from "@/contracts";
import { accessRows, foldersFor, memberName, selectAccess } from "@/features/files/shared-access";

const review: SharedFolderReview = {
  workspace_id: "shop",
  revision: "review-1",
  agents: [
    { id: "a", name: "Ira", active: true },
    { id: "b", name: "Ira", active: true },
    { id: "c", name: "Rekha", active: false },
    { id: "d", name: "Meena", active: true },
  ],
  folders: [{ name: "Orders", path: "Shared:/Orders", grants: { a: "read", b: "write", c: "read" } }],
};

it("shows only active grants in this business and distinguishes agents with the same name", () => {
  expect(memberName(review, "a")).not.toEqual(memberName(review, "b"));
  for (const id of ["a", "b"]) expect(foldersFor(review, "shop", id)).toEqual(review.folders);
  for (const id of ["c", "d", "other"]) expect(foldersFor(review, "shop", id)).toEqual([]);
  expect(foldersFor(review, "another", "a")).toEqual([]);
  expect(foldersFor(undefined, "shop", "a")).toEqual([]);
});
it("reviews additions, removals and downgrades without changing current grants", () => {
  const before = review.folders[0]!.grants;
  const grants = selectAccess(selectAccess(selectAccess(before, "a", "none"), "b", "read"), "d", "write");
  expect(before).toEqual({ a: "read", b: "write", c: "read" });
  expect(grants).toEqual({ b: "read", c: "read", d: "write" });
  const rows = accessRows(review, grants, before);
  expect(rows).toContainEqual(expect.objectContaining({ id: "a", before: "read", access: undefined }));
  expect(rows).toContainEqual(expect.objectContaining({ id: "b", before: "write", access: "read" }));
  expect(rows).toContainEqual(expect.objectContaining({ id: "c", active: false, access: "read" }));
  expect(rows).toContainEqual(expect.objectContaining({ id: "d", before: undefined, access: "write" }));
  expect(foldersFor({ ...review, folders: [{ ...review.folders[0]!, grants }] }, "shop", "a")).toEqual([]);
});
