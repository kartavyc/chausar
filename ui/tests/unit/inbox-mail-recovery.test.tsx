import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ThreadView } from "@/contracts";
import { useReplyDrafts } from "@/features/inbox/drafts";
import { MailComposer, mailLogin } from "@/features/inbox/mail-recovery";
import { prefs } from "@/kit/prefs";
import { t } from "@/i18n";
import { dispatch, Document } from "./fake-dom";

const call = vi.fn(),
  manual = vi.fn();
const original = prefs.get();
let token = "one",
  page: Document,
  root: Root;
let type: (next: string) => void;
let nameDraft: (next: string) => void;
let finishAction: (() => void) | undefined;
const file = { id: "f", name: "price.csv", path: "old/price.csv", sha256: "a".repeat(64), version: 2 };
const saved = {
  key: "edited",
  text: "चाय ₹250",
  revision: "first",
  files: [file],
  subject: "Quote",
  cc: { value: "clerk@example.test", source: "arrival", added: [], updated: 1 },
};
vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ token }),
  useCall: () => call,
  useAction: (name: string) => ({
    mutate: (input: unknown, callbacks?: { onSettled?: () => void }) => {
      finishAction = callbacks?.onSettled;
      manual(name, input);
    },
  }),
}));
vi.mock("@/shell/role", () => ({ useMay: () => true }));
vi.mock("@/shell/panel", () => ({ canOpen: () => false }));
vi.mock("@/features/chat/talk", () => ({}));
vi.mock("@/features/inbox/dictation", () => ({ useDraftVoice: () => ({}) }));
vi.mock("@/features/inbox/files", () => ({
  useSelection: (files: unknown[]) => ({ files }),
  selections: () => ({}),
  FileList: ({ selection }: { selection: { files: unknown[] } }) => <p>{JSON.stringify(selection.files)}</p>,
  Attach: () => null,
}));
vi.mock("@/features/inbox/suggest", () => ({ Suggest: () => null }));
vi.mock("@/features/inbox/library", () => ({ SavedReplies: () => null }));
vi.mock("@/kit", () => ({
  confirm: async () => true,
  Dialog: ({ children }: { children: ReactNode }) => <div>{children}</div>,
  date: () => "30 Dec",
  clock: () => "10 am",
  Button: ({ children, onClick, disabled, why }: ComponentProps<"button"> & { why?: string }) => (
    <button disabled={disabled || !!why} onClick={onClick}>
      {children}
    </button>
  ),
  Textarea: ({ value, onChange }: ComponentProps<"textarea">) => {
    type = (next) => onChange!({ target: { value: next } } as React.ChangeEvent<HTMLTextAreaElement>);
    return <output>{value}</output>;
  },
  Field: ({ children }: { children: ReactNode }) => children,
  Input: ({ value, maxLength, onChange }: ComponentProps<"input">) => {
    if (maxLength === 60)
      nameDraft = (next) => onChange!({ target: { value: next } } as React.ChangeEvent<HTMLInputElement>);
    return <output>{value}</output>;
  },
}));

function Inbox({ revision = "first", hidden }: { revision?: string; hidden?: boolean }) {
  const editor = useReplyDrafts();
  if (hidden) return null;
  const view = {
    thread: { id: "order", connection_id: "desk", channel: "mail" },
    messages: [],
    mail_edit: "bound",
    reply_revision: revision,
    reply_copies: { sender: "desk@example.test", source: "arrival", addresses: [], mailbox_updated_at: 1 },
  } as unknown as ThreadView;
  return (
    <MailComposer
      {...editor}
      view={view}
      scope="one"
      thread="order"
      sender="desk@example.test"
      recipient="buyer@example.test"
      route="route"
      saved={[]}
      refresh={vi.fn()}
    />
  );
}
const button = (text: string) =>
  page.body.find((el) => el.tagName === "BUTTON" && el.textContent === t(text))[0]!;
const click = (text: string) =>
  act(async () => {
    const target = button(text);
    expect(target.getAttribute("disabled")).toBeNull();
    dispatch(page.body, target, "click");
  });
const show = async (revision = "first") => {
  await act(async () => {
    root.render(<Inbox key={token} revision={revision} />);
  });
  await act(async () => {
    await mailLogin(token);
  });
};
const advance = () =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(700);
  });
beforeEach(() => {
  token = "one";
  finishAction = undefined;
  vi.useFakeTimers();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(original);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("coalesces edits, preserves typing in flight and reopens the most recent confirmed version", async () => {
  const response = Promise.withResolvers<{ version: string }>();
  call
    .mockResolvedValueOnce({ version: "empty" })
    .mockReturnValueOnce(response.promise)
    .mockResolvedValueOnce({ version: "v2" });
  await show();
  await act(() => type("one"));
  await act(() => type("two"));
  await advance();
  expect(call).toHaveBeenCalledTimes(2);
  expect(call.mock.calls[1]?.[1].reply.text).toBe("two");
  await act(() => type("three"));
  await advance();
  expect(call).toHaveBeenCalledTimes(2);
  await act(async () => {
    response.resolve({ version: "v1" });
  });
  await advance();
  const last = call.mock.calls[2]?.[1];
  expect(last).toMatchObject({ version: "v1", reply: { text: "three", revision: "first" } });
  expect(page.body.textContent).toContain("Saved on this computer");
  await act(() => root.render(null));
  call.mockResolvedValueOnce({ version: "v2", reply: last.reply });
  await show();
  expect(page.body.textContent).toContain("three");
  expect(page.body.textContent).toContain("Unfinished reply restored");
  await advance();
  expect(call).toHaveBeenCalledTimes(4);
  expect(manual).not.toHaveBeenCalled();
  await click("Save as draft");
  expect(manual).toHaveBeenCalledWith(
    "inbox.draft",
    expect.objectContaining({
      text: "three",
      mail_recovery: { version: "v2", login: await mailLogin(token) },
    }),
  );
});

it("keeps an earlier message stale in Hindi, including its Cc and file, until reviewed or discarded", async () => {
  prefs.set({ ...original, language: "hi" });
  call.mockResolvedValueOnce({ version: "v1", reply: saved }).mockResolvedValueOnce({ version: "empty" });
  await show("new");
  expect(page.body.textContent).toContain(saved.text);
  expect(page.body.textContent).toContain(saved.cc.value);
  expect(page.body.textContent).toContain(file.path);
  expect(button("Review email with Cc").getAttribute("disabled")).toBe("");
  expect(button("Save as draft").getAttribute("disabled")).toBe("");
  await advance();
  expect(call).toHaveBeenCalledTimes(1);
  await click("Discard reply");
  expect(call).toHaveBeenLastCalledWith(
    "inbox.keep_mail_reply",
    expect.objectContaining({ version: "v1", reply: undefined }),
  );
  expect(page.body.textContent).not.toContain(saved.text);
  expect(manual).not.toHaveBeenCalled();
});

it("does not replace typing on a delayed read or save over a different reply", async () => {
  const pending = Promise.withResolvers<unknown>();
  call.mockReturnValueOnce(pending.promise);
  await show();
  await act(() => type("my new words"));
  await act(async () => {
    pending.resolve({ version: "other", reply: saved });
  });
  await advance();
  expect(page.body.textContent).toContain("my new words");
  expect(page.body.textContent).not.toContain(saved.text);
  expect(page.body.textContent).toContain("Save a separate draft");
  expect(call).toHaveBeenCalledTimes(1);
  expect(button("Send").getAttribute("disabled")).toBe("");
  await click("Save as draft");
  expect(manual.mock.calls[0]?.[1].mail_recovery).toBeUndefined();
});

it("keeps failed writes editable, checks before retry, and rejects a stale version", async () => {
  call
    .mockResolvedValueOnce({ version: "first" })
    .mockRejectedValueOnce(new Error("private diagnostic"))
    .mockResolvedValueOnce({ version: "first" })
    .mockRejectedValueOnce({ code: "conflict" });
  await show();
  await act(() => type("quote"));
  await advance();
  expect(page.body.textContent).toContain("Could not keep this reply");
  expect(page.body.textContent).not.toContain("private diagnostic");
  await act(() => type("new quote"));
  await click("Check again");
  await act(async () => {
    await mailLogin(token);
  });
  await advance();
  expect(call.mock.calls.at(-1)?.[1]).toMatchObject({ version: "first", reply: { text: "new quote" } });
  expect(page.body.textContent).toContain("Check again before continuing");
  expect(page.body.textContent).toContain("new quote");
  expect(manual).not.toHaveBeenCalled();
});

it("drops a late restoration on sign out and never passes the credential to the operation", async () => {
  const old = Promise.withResolvers<unknown>();
  call.mockReturnValueOnce(old.promise).mockResolvedValueOnce({ version: "empty" });
  await show();
  token = "two";
  await show();
  await act(async () => {
    old.resolve({ version: "first", reply: saved });
  });
  expect(page.body.textContent).not.toContain(saved.text);
  expect(call.mock.calls.map(([, e]) => e.login)).toEqual([await mailLogin("one"), await mailLogin("two")]);
  await advance();
  expect(call).toHaveBeenCalledTimes(2);
});

it("finishes a debounced edit on leaving Inbox and never repeats it when the timer expires", async () => {
  call.mockResolvedValueOnce({ version: "v1" }).mockResolvedValueOnce({ version: "v2" });
  await show();
  await act(() => type("saved before leaving"));
  await act(() => root.render(null));
  await advance();
  expect(call).toHaveBeenCalledTimes(2);
  expect(call.mock.calls[1]?.[1]).toMatchObject({ version: "v1", reply: { text: "saved before leaving" } });
  expect(manual).not.toHaveBeenCalled();
});

it("keeps the text visible when removal fails and waits for a fresh version before trying again", async () => {
  call
    .mockResolvedValueOnce({ version: "v1", reply: saved })
    .mockRejectedValueOnce({ code: "conflict" })
    .mockResolvedValueOnce({ version: "v2", reply: saved })
    .mockResolvedValueOnce({ version: "gone" });
  await show();
  await click("Discard reply");
  expect(page.body.textContent).toContain(saved.text);
  expect(button("Discard reply").getAttribute("disabled")).toBe("");
  await click("Check again");
  await act(async () => {
    await mailLogin(token);
  });
  await click("Discard reply");
  expect(call).toHaveBeenLastCalledWith(
    "inbox.keep_mail_reply",
    expect.objectContaining({ version: "v2", reply: undefined }),
  );
  expect(page.body.textContent).not.toContain(saved.text);
  expect(manual).not.toHaveBeenCalled();
});

it("compares the empty version before discarding when the first save answer was lost", async () => {
  call
    .mockResolvedValueOnce({ version: "empty" })
    .mockRejectedValueOnce({ code: "unavailable" })
    .mockRejectedValueOnce({ code: "conflict" });
  await show();
  await act(() => type("possibly saved"));
  await advance();
  await click("Discard reply");
  expect(call).toHaveBeenLastCalledWith(
    "inbox.keep_mail_reply",
    expect.objectContaining({ version: "empty", reply: undefined }),
  );
  expect(page.body.textContent).toContain("possibly saved");
  expect(page.body.textContent).toContain("Check again before continuing");
});

it("keeps the open reply mounted while rechecking a new message without reusing the old version", async () => {
  const pending = Promise.withResolvers<{ version: string; reply: typeof saved }>();
  call.mockResolvedValueOnce({ version: "v1", reply: saved }).mockReturnValueOnce(pending.promise);
  await show();
  const original = button("Save as draft");
  expect(original).toBeDefined();
  await show("later");
  expect(button("Save as draft")).toBe(original);
  expect(original.getAttribute("disabled")).toBe("");
  await act(async () => pending.resolve({ version: "v2", reply: saved }));
  expect(button("Save as draft")).toBe(original);
  expect(button("I reviewed the changes")).toBeDefined();
  expect(call).toHaveBeenCalledTimes(2);
});

it.each([false, true])("checks the exact outbox edit after a failed send, prior save %s", async (prior) => {
  call.mockResolvedValueOnce({ version: "empty" });
  await show();
  if (prior) {
    call.mockResolvedValueOnce({ version: "earlier" });
    await act(() => type("first price"));
    await advance();
  }
  await act(() => type("updated price"));
  await click("Send");
  const [op, input] = manual.mock.calls[0]!;
  expect(op).toBe("inbox.send");
  expect(input.key).toBeTruthy();
  call.mockResolvedValueOnce({ version: "outbox", submitted_key: input.key });
  await act(async () => {
    finishAction!();
  });
  await act(async () => {
    await mailLogin(token);
  });
  expect(call.mock.calls.at(-1)).toEqual([
    "inbox.mail_recovery",
    expect.objectContaining({ check_key: input.key }),
  ]);
  const reads = call.mock.calls.length;
  await advance();
  expect(call).toHaveBeenCalledTimes(reads);
  expect(page.body.textContent).not.toContain("updated price");
  expect(page.body.textContent).not.toContain("Check again");
  expect(manual).toHaveBeenCalledTimes(1);
  call.mockResolvedValueOnce({ version: "next" });
  await act(() => type("a new reply"));
  await advance();
  expect(call.mock.calls.at(-1)?.[1]).toMatchObject({ version: "outbox", reply: { text: "a new reply" } });
});

it.each(["new", "saved", "updated"])(
  "keeps later typing during an outbox check (%s reply)",
  async (stage) => {
    call.mockResolvedValueOnce({ version: "empty" });
    await show();
    if (stage !== "new") {
      call.mockResolvedValueOnce({ version: "autosaved" });
      await act(() => type("first"));
      await advance();
    }
    if (stage !== "saved") await act(() => type("first updated"));
    await click("Send");
    const submitted_key = manual.mock.calls[0]![1].key;
    const response = Promise.withResolvers<{ version: string; submitted_key: string }>();
    call.mockReturnValueOnce(response.promise);
    await act(async () => {
      finishAction!();
    });
    await act(async () => {
      await mailLogin(token);
    });
    await act(() => type("second"));
    await act(async () => {
      response.resolve({ version: "outbox", submitted_key });
    });
    expect(page.body.textContent).toContain("second");
    call.mockResolvedValueOnce({ version: "second" });
    await advance();
    expect(call.mock.calls.at(-1)?.[1]).toMatchObject({ version: "outbox", reply: { text: "second" } });
    expect(manual).toHaveBeenCalledTimes(1);
  },
);

it("checks the submitted key again when the first read failed and typing has continued", async () => {
  call.mockResolvedValueOnce({ version: "empty" });
  await show();
  call.mockResolvedValueOnce({ version: "saved" });
  await act(() => type("first"));
  await advance();
  await act(() => type("corrected"));
  await click("Send");
  const submitted_key = manual.mock.calls[0]![1].key;
  call.mockRejectedValueOnce(new Error("temporarily offline"));
  await act(async () => {
    finishAction!();
  });
  await act(async () => {
    await mailLogin(token);
  });
  await act(() => type("follow up"));
  call.mockResolvedValueOnce({ version: "confirmed", submitted_key });
  await click("Check again");
  await act(async () => {
    await mailLogin(token);
  });
  expect(call.mock.calls.at(-1)?.[1]).toMatchObject({ check_key: submitted_key });
  expect(page.body.textContent).not.toContain("Check again");
  expect(page.body.textContent).toContain("follow up");
  call.mockResolvedValueOnce({ version: "next" });
  await advance();
  expect(call.mock.calls.at(-1)?.[1]).toMatchObject({ version: "confirmed", reply: { text: "follow up" } });
  expect(manual).toHaveBeenCalledTimes(1);
});

it("does not write over a different window's new reply after the previous send", async () => {
  call.mockResolvedValueOnce({ version: "empty" });
  await show();
  call.mockResolvedValueOnce({ version: "saved" });
  await act(() => type("first"));
  await advance();
  await click("Send");
  const submitted_key = manual.mock.calls[0]![1].key;
  const response = Promise.withResolvers<{ version: string; submitted_key: string; reply: typeof saved }>();
  call.mockReturnValueOnce(response.promise);
  await act(async () => {
    finishAction!();
  });
  await act(async () => {
    await mailLogin(token);
  });
  await act(() => type("other price"));
  await act(async () => {
    response.resolve({ version: "different", submitted_key, reply: saved });
  });
  const reads = call.mock.calls.length;
  await advance();
  expect(call).toHaveBeenCalledTimes(reads);
  expect(page.body.textContent).toContain("other price");
  expect(page.body.textContent).toContain("Save a separate draft");
  expect(manual).toHaveBeenCalledTimes(1);
});

const second = {
  local_id: "2".repeat(32),
  name: "Retail",
  preview: "Small order",
  updated_at: 10,
  version: "retail-v1",
  has_cc: false,
  files: 0,
};
const listed = {
  version: "base",
  reply: saved,
  choices: [
    second,
    {
      ...second,
      version: "base",
      local_id: undefined,
      name: undefined,
      preview: saved.text,
      has_cc: true,
      files: 1,
    },
  ],
};
const retail = {
  version: second.version,
  local_id: second.local_id,
  reply: {
    name: second.name,
    text: second.preview,
    revision: "first",
    key: "retail",
    files: [],
  },
};

it("switches the entire edit, never bringing the earlier Cc, file or subject into another draft", async () => {
  call.mockResolvedValueOnce(listed).mockResolvedValueOnce(listed).mockResolvedValueOnce(retail);
  await show();
  expect(page.body.textContent).toContain(file.path);
  await click("Local drafts");
  expect(page.body.textContent).toContain("30 Dec · 10 am");
  expect(page.body.textContent).toContain("Retail");
  expect(page.body.textContent).toContain("Files · 1");
  await click("Continue");
  expect(page.body.textContent).toContain(second.preview);
  expect(page.body.textContent).not.toContain(file.path);
  expect(page.body.textContent).not.toContain(saved.cc.value);
  expect(page.body.textContent).not.toContain(saved.subject);
  expect(call.mock.calls.at(-1)![1].local_id).toBe(second.local_id);
  await act(() => type("New quantity"));
  call.mockResolvedValueOnce({ version: "retail-v2" });
  await advance();
  const update = call.mock.calls.at(-1)![1];
  expect(update).toMatchObject({
    editor: { local_id: second.local_id },
    version: second.version,
    reply: { name: second.name, text: "New quantity", files: [] },
  });
  expect(update.reply.cc).toBeUndefined();
  await click("Save as draft");
  expect(manual.mock.calls[0]![1].mail_recovery).toEqual({
    login: await mailLogin(token),
    local_id: second.local_id,
    version: "retail-v2",
  });
});

it("creates a named empty draft without copying private fields and keeps its name when cleared", async () => {
  call
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce({ version: "new-slot" })
    .mockResolvedValueOnce({ version: "stored" });
  await show();
  await click("Local drafts");
  await act(() => nameDraft("retail"));
  expect(button("New draft").getAttribute("disabled")).toBe("");
  await act(() => nameDraft("आपूर्ति"));
  await click("New draft");
  const creation = call.mock.calls.at(-1)![1];
  expect(creation.editor.local_id).toMatch(/^[a-f0-9]{32}$/);
  expect(creation.reply).toEqual({ name: "आपूर्ति", key: expect.any(String), text: "", revision: "first" });
  expect(page.body.textContent).not.toContain(file.path);
  await act(() => type("New words"));
  await act(() => type(""));
  call.mockResolvedValueOnce({ version: "cleared" });
  await advance();
  expect(call.mock.calls.at(-1)![1]).toMatchObject({
    editor: creation.editor,
    version: "stored",
    reply: { name: "आपूर्ति", text: "" },
  });
  expect(manual).not.toHaveBeenCalled();
});

it("keeps the current edit when another window replaced the preview before Continue", async () => {
  call
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce({ ...retail, version: "newer" });
  await show();
  await click("Local drafts");
  await click("Continue");
  expect(page.body.textContent).toContain("Could not confirm this draft");
  expect(page.body.textContent).toContain(saved.cc.value);
  expect(page.body.textContent).toContain(file.path);
  await advance();
  expect(call).toHaveBeenCalledTimes(3);
  expect(manual).not.toHaveBeenCalled();
});

it("discards only the reviewed sibling and keeps the current edit and version", async () => {
  call.mockResolvedValueOnce(listed).mockResolvedValueOnce(listed).mockResolvedValueOnce({ version: "gone" });
  await show();
  await click("Local drafts");
  await click("Discard");
  expect(call.mock.calls.at(-1)![1]).toMatchObject({
    editor: { local_id: second.local_id },
    version: second.version,
  });
  expect(page.body.textContent).not.toContain(second.preview);
  expect(page.body.textContent).toContain(saved.cc.value);
  expect(page.body.textContent).toContain(file.path);
  expect(manual).not.toHaveBeenCalled();
});

it("after a named send failure checks the exact outbox key and keeps the independent original", async () => {
  call.mockResolvedValueOnce(retail);
  await show();
  await click("Send");
  const sent = manual.mock.calls[0]![1];
  expect(sent.mail_recovery).toMatchObject({ local_id: second.local_id, version: second.version });
  call
    .mockResolvedValueOnce({ version: "consumed", local_id: second.local_id, submitted_key: sent.key })
    .mockResolvedValueOnce({ ...listed, submitted_key: sent.key });
  await act(async () => {
    finishAction!();
  });
  await act(async () => {
    await mailLogin(token);
  });
  expect(call.mock.calls.at(-2)![1]).toMatchObject({ local_id: second.local_id, check_key: sent.key });
  expect(call.mock.calls.at(-1)![1].local_id).toBeUndefined();
  expect(page.body.textContent).toContain(saved.cc.value);
  expect(page.body.textContent).toContain(file.path);
  expect(page.body.textContent).not.toContain(second.preview);
  await advance();
  expect(call).toHaveBeenCalledTimes(3);
  expect(manual).toHaveBeenCalledTimes(1);
});

it.each([false, true])(
  "rechecks a submitted edit after leaving and reopening the thread (named %s)",
  async (named) => {
    const initial = named
      ? retail
      : { version: "saved", reply: { text: "first", key: "base", revision: "first", files: [] } };
    call.mockResolvedValueOnce(initial);
    await show();
    await act(() => type("corrected"));
    await click("Send");
    const submitted_key = manual.mock.calls[0]![1].key;
    call.mockRejectedValueOnce(new Error("offline"));
    await act(async () => {
      finishAction!();
    });
    await act(async () => {
      await mailLogin(token);
    });
    await act(() => type("follow up"));
    await act(() => root.render(<Inbox key={token} hidden />));
    const local_id = named ? second.local_id : undefined;
    call.mockResolvedValueOnce({ version: "after", local_id, submitted_key });
    await show();
    expect(call.mock.calls.at(-1)?.[1]).toMatchObject({ local_id, check_key: submitted_key });
    expect(page.body.textContent).toContain("follow up");
    call.mockResolvedValueOnce({ version: "next" });
    await advance();
    expect(call.mock.calls.at(-1)?.[1]).toMatchObject({
      editor: { local_id },
      version: "after",
      reply: { text: "follow up" },
    });
    expect(manual).toHaveBeenCalledTimes(1);
  },
);

it("finishes later typing in the same named draft before a quick return can read it", async () => {
  const first = Promise.withResolvers<{ version: string }>();
  const last = Promise.withResolvers<{ version: string }>();
  call.mockResolvedValueOnce(retail).mockReturnValueOnce(first.promise).mockReturnValueOnce(last.promise);
  await show();
  await act(() => type("First edit"));
  await advance();
  await act(() => type("Final price ₹200"));
  await act(() => root.render(<Inbox key={token} hidden />));
  await show();
  expect(call).toHaveBeenCalledTimes(2);
  await act(async () => first.resolve({ version: "confirmed-first" }));
  expect(call).toHaveBeenCalledTimes(3);
  const tail = call.mock.calls[2]![1];
  expect(call.mock.calls[2]![0]).toBe("inbox.keep_mail_reply");
  expect(tail).toMatchObject({
    version: "confirmed-first",
    editor: { thread_id: "order", local_id: second.local_id, mail_edit: "bound" },
    reply: { text: "Final price ₹200", name: second.name },
  });
  call.mockResolvedValueOnce({ ...retail, version: "confirmed-last", reply: tail.reply });
  await act(async () => last.resolve({ version: "confirmed-last" }));
  expect(call.mock.calls[3]![0]).toBe("inbox.mail_recovery");
  expect(page.body.textContent).toContain("Final price ₹200");
  expect(page.body.textContent).toContain("Saved on this computer");
  await advance();
  expect(call).toHaveBeenCalledTimes(4);
  expect(manual).not.toHaveBeenCalled();
});

it("never chains another save after an unconfirmed write while leaving a thread", async () => {
  const pending = Promise.withResolvers<{ version: string }>();
  call.mockResolvedValueOnce({ version: "empty" }).mockReturnValueOnce(pending.promise);
  await show();
  await act(() => type("One"));
  await advance();
  await act(() => type("Two"));
  await act(() => root.render(<Inbox key={token} hidden />));
  await act(async () => pending.reject({ code: "conflict" }));
  await advance();
  expect(call).toHaveBeenCalledTimes(2);
  call.mockResolvedValueOnce({ version: "other", reply: saved });
  await show();
  expect(page.body.textContent).toContain("Two");
  expect(page.body.textContent).toContain("Save a separate draft");
  expect(button("Send").getAttribute("disabled")).toBe("");
  await advance();
  expect(call).toHaveBeenCalledTimes(3);
  expect(manual).not.toHaveBeenCalled();
});

it("keeps the original Cc and files in place when making a named text-only copy in Hindi", async () => {
  prefs.set({ ...original, language: "hi" });
  call
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce({ version: "empty" })
    .mockResolvedValueOnce({ version: "new" });
  await show();
  await click("Local drafts");
  expect(page.body.textContent).toContain("मूल ड्राफ़्ट और उसकी फ़ाइलें वैसी ही रहेंगी।");
  expect(button("Copy text only").getAttribute("disabled")).toBe("");
  await act(() => nameDraft("नया दाम"));
  await click("Copy text only");
  const input = call.mock.calls.at(-1)![1];
  expect(input.editor.local_id).toMatch(/^[a-f0-9]{32}$/);
  expect(input).toMatchObject({ version: "empty", copy_text_from: listed.version });
  expect(input.reply).toEqual({
    name: "नया दाम",
    text: saved.text,
    revision: "first",
    key: expect.any(String),
  });
  expect(input.reply.key).not.toBe(saved.key);
  expect(page.body.textContent).toContain(saved.text);
  expect(page.body.textContent).not.toContain(saved.cc.value);
  expect(page.body.textContent).not.toContain(file.path);
  expect(page.body.textContent).not.toContain(saved.subject);
  expect(manual).not.toHaveBeenCalled();
});

it("keeps the original editor visible if the source changed while copying only its text", async () => {
  call
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce(listed)
    .mockResolvedValueOnce({ version: "empty" })
    .mockRejectedValueOnce({ code: "conflict" });
  await show();
  await click("Local drafts");
  await act(() => nameDraft("Revised"));
  await click("Copy text only");
  expect(page.body.textContent).toContain("Could not confirm this draft");
  expect(page.body.textContent).toContain(saved.cc.value);
  expect(page.body.textContent).toContain(file.path);
  await advance();
  expect(call).toHaveBeenCalledTimes(4);
  expect(manual).not.toHaveBeenCalled();
});
