import { describe, expect, it } from "vitest";
import { recoverRejected, uniqueFiles } from "../../src/features/chat/draft-recovery";
import type { Attached } from "../../src/features/chat/drafts";

const file = (key: string, id = "proof", version = 1): Attached => ({
  key,
  name: "proof.txt",
  size: 10,
  mime: "text/plain",
  file: { id, version, sha256: "fixture" },
});
const rejected = { id: "attempt", uncertain: true, text: "Review the ink", files: [file("one")] };
const other = { id: "other", uncertain: true, text: "Missing receipt", files: [file("two")] };
const draft = {
  text: "Try blue",
  files: [file("three"), file("four", "sample")],
  saved: [other, rejected],
};

describe("Recovering a rejected send", () => {
  it("merges only the matching attempt in order and consumes it once", () => {
    const recovered = recoverRejected(draft, rejected.id);
    expect(recovered).toEqual({
      text: "Review the ink\n\nTry blue",
      files: [file("one"), file("four", "sample")],
      saved: [other],
    });
    expect(recoverRejected(recovered, rejected.id)).toBe(recovered);
    expect(recoverRejected(draft, "unknown")).toBe(draft);
  });

  it("does not duplicate retyped words or discard different revisions and local uploads", () => {
    const retyped = recoverRejected({ ...draft, text: rejected.text }, rejected.id);
    expect(retyped.text).toBe(rejected.text);
    const local = { ...file("local"), file: null };
    const files = [file("one"), file("two", "proof", 2), local, { ...local, key: "another" }];
    expect(uniqueFiles([...files, file("duplicate")])).toEqual(files);
  });

  it("recovers a file-only message without adding blank lines", () => {
    const recovered = recoverRejected({ ...draft, saved: [{ ...rejected, text: "" }] }, rejected.id);
    expect(recovered.text).toBe(draft.text);
    expect(recovered.files).toHaveLength(2);
    expect(recovered.saved).toEqual([]);
  });

  it("joins two plain drafts only for the same single agent", () => {
    const saved = { ...rejected, team: ["artist"] };
    const current = { ...draft, saved: [saved], team: ["artist"] };
    expect(recoverRejected(current, saved.id)).toMatchObject({
      text: "Review the ink\n\nTry blue",
      team: ["artist"],
      saved: [],
    });
    for (const team of [["planner"], ["artist", "planner"], []]) {
      const next = { ...current, team };
      expect(recoverRejected(next, saved.id)).toEqual({
        ...next,
        saved: [{ ...saved, uncertain: false }],
      });
    }
    const team = ["artist", "planner"];
    expect(recoverRejected({ ...current, team, saved: [{ ...saved, team }] }, saved.id).text).toBe(
      draft.text,
    );
  });

  it("keeps separately addressed or constrained requests available for review", () => {
    for (const context of [
      { replyTo: "original" },
      { text: "@Nila check these" },
      { mentions: [{ id: "nila", label: "Nila" }] },
      { choice: { provider_id: "fictional" } },
      { home: { agent: "artist" } },
      { team: ["artist", "planner"] },
      { skill: { id: "ink", name: "Ink", revision: "v1", agent: "artist" } },
    ]) {
      const current = { ...draft, ...context };
      expect(recoverRejected(current, rejected.id)).toEqual({
        ...current,
        saved: [other, { ...rejected, uncertain: false }],
      });
      const saved = { ...rejected, ...context };
      expect(recoverRejected({ ...draft, saved: [saved] }, rejected.id)).toEqual({
        ...draft,
        saved: [{ ...saved, uncertain: false }],
      });
    }
  });
});
