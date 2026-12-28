import type { AttachmentRevision, Conversation, Message, TeamPost } from "@/contracts";
import { store, type Store, useStore } from "@/kit";
import type { FileTransfer } from "./drafts";

export type TeamFile = {
  key: string;
  name: string;
  pin?: AttachmentRevision;
  transfer?: Pick<FileTransfer, "source" | "attempt" | "progress">;
  reading?: boolean;
};

type TeamDraft = Omit<TeamPost, "files" | "expect_files">;
type TeamState = {
  team: boolean;
  draft?: TeamDraft;
  files: TeamFile[];
  busy?: "upload" | "post";
};

export type TeamSource = Store<TeamState>;

function openDraft(key: string, chat: string): TeamSource {
  const initial: TeamState = { team: false, files: [] };
  try {
    const saved = JSON.parse(sessionStorage.getItem(key) ?? "null");
    const d = saved?.draft;
    if (typeof saved?.team === "boolean") initial.team = saved.team;
    if (
      d?.conversation_id === chat &&
      typeof d.text === "string" &&
      typeof d.request_id === "string" &&
      Array.isArray(d.expected_agents) &&
      typeof d.expected_access === "string"
    ) {
      initial.draft = {
        conversation_id: chat,
        text: d.text,
        request_id: d.request_id,
        expected_agents: d.expected_agents,
        expected_access: d.expected_access,
        ...(typeof d.reply_to === "string" && {
          reply_to: d.reply_to,
          expected_reply_updated_at:
            typeof d.expected_reply_updated_at === "number" ? d.expected_reply_updated_at : undefined,
        }),
      };
      if (Array.isArray(saved.files)) {
        initial.files = saved.files.flatMap((f: TeamFile) => {
          if (typeof f?.key !== "string" || typeof f.name !== "string") return [];
          const p = f.pin;
          const pin =
            p && typeof p.id === "string" && Number.isInteger(p.version) && typeof p.sha256 === "string"
              ? { id: p.id, version: p.version, sha256: p.sha256 }
              : undefined;
          return [{ key: f.key, name: f.name, pin }];
        });
      }
    }
  } catch {
    // A private window can still keep the draft while this chat is open.
  }
  const source = store<TeamState>(null, initial);
  source.subscribe(() => {
    try {
      const { team, draft, files } = source.get();
      if (team || draft) {
        const saved = files.map(({ key, name, pin }) => ({ key, name, pin }));
        sessionStorage.setItem(key, JSON.stringify({ team, draft, files: saved }));
      } else sessionStorage.removeItem(key);
    } catch {
      // Keep editing in memory.
    }
  });
  return source;
}

// Team drafts belong to this tab, chat, server and writer.
const drafts = new Map<string, TeamSource>();
const empty = store<TeamState>(null, { team: false, files: [] });
export function teamDraft(key: string, c: Conversation) {
  if (c.kind !== "group") return empty;
  if (!drafts.has(key)) drafts.set(key, openDraft("chausar.team-post." + key, c.id));
  return drafts.get(key)!;
}

export function useHasTeamDraft(key: string, c: Conversation) {
  return useStore(teamDraft(key, c), (s) => !!s.draft);
}

export function teamReplyable(m: Message) {
  return (
    m.state === "complete" &&
    m.sender.kind !== "chausar" &&
    !m.parts.some((p) => p.type === "automated_update" || p.type === "imported_turn") &&
    m.parts.some((p) => p.type === "team_post" || p.type === "file" || (p.type === "text" && !!p.text.trim()))
  );
}

export function teamPostInput(draft: TeamDraft, files: TeamFile[]): TeamPost | undefined {
  const { reply_to, expected_reply_updated_at, ...body } = draft;
  if (reply_to && expected_reply_updated_at == null) return;
  const request = reply_to ? { ...body, reply_to, expected_reply_updated_at } : body;
  const expect_files: NonNullable<TeamPost["expect_files"]> = [];
  for (const { pin, name } of files) {
    if (!pin) return;
    expect_files.push({ ...pin, name });
  }
  return expect_files.length
    ? { ...request, files: expect_files.map((pin) => pin.id), expect_files }
    : request;
}
