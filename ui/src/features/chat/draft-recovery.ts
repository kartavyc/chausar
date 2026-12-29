import type { Attached, DraftStore } from "./drafts";

type State = ReturnType<DraftStore["get"]>;
type Entry = State["saved"][number];

// A tray key identifies a local transfer, not the uploaded version. Keep
// different versions for the normal pre-send check, even at the same path.
export function uniqueFiles(files: Attached[]) {
  const seen = new Set<string>();
  return files.filter(({ file }) => {
    if (!file) return true;
    const pin = JSON.stringify([file.id, file.version, file.sha256]);
    if (seen.has(pin)) return false;
    seen.add(pin);
    return true;
  });
}

function plain(d: State | Entry) {
  return (
    (!d.channelReceipt || (d.channelReceipt.direct && !d.channelReceipt.review)) &&
    !d.home &&
    d.replyTo === undefined &&
    !d.quotes?.length &&
    !d.choice &&
    !d.tab &&
    !d.mentions?.length &&
    !d.contextMentions?.length &&
    !d.skill &&
    !d.tool &&
    !/(^|[^\p{L}\p{N}])@/u.test(d.text.toLowerCase())
  );
}

// Only a definite rejection can rejoin newer writing. Keep separate requests
// on the shelf if combining them could change the recipient or instructions.
export function recoverRejected(d: State, id: string): State {
  const entry = d.saved.find((s) => s.id === id && s.uncertain);
  if (!entry || entry.channelReceipt?.review) return d;
  // A side thread records its single agent on both versions of the draft.
  // Never combine different recipients or let a group choose one route for two requests.
  const sameRecipient =
    (!d.team && !entry.team) ||
    (d.team?.length === 1 && entry.team?.length === 1 && d.team[0] === entry.team[0]);
  if (!sameRecipient || !plain(d) || !plain(entry)) {
    return {
      ...d,
      saved: d.saved.map((s) => (s === entry ? { ...s, channelReceipt: undefined, uncertain: false } : s)),
    };
  }
  return {
    ...d,
    text: entry.text === d.text ? d.text : [entry.text, d.text].filter(Boolean).join("\n\n"),
    files: uniqueFiles([...entry.files, ...d.files]),
    saved: d.saved.filter((s) => s !== entry),
  };
}
