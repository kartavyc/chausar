import { t } from "./words.js";
const $ = (id) => document.getElementById(id);
const main = document.querySelector("main");
for (const node of document.querySelectorAll("[data-t]"))
  node.textContent = t(node.dataset.t);
for (const node of document.querySelectorAll("[data-label]"))
  node.setAttribute("aria-label", t(node.dataset.label));
$("question").placeholder = t("ask");
const { id: windowId } = await chrome.windows.getCurrent();
let drafts = new Map();
let session,
  active = "",
  agents = [],
  chats = [],
  page = null,
  pending = false,
  last = "",
  poll = 0,
  epoch = 0;
const notice = (message = "") => {
  $("notice").textContent = message;
  $("notice").hidden = !message;
};
const status = (message = "") => {
  $("progress").textContent = message;
};
const error = (e) => {
  if (e.name !== "AbortError") notice(e.message);
};
const busy = (value) => {
  pending = value;
  for (const id of [
    "send",
    "question",
    "attach",
    "chats",
    "agents",
    "excerpt",
    "remove",
    "refresh",
  ])
    $(id).disabled = value;
};
const clearPage = () => {
  page = null;
  $("source").textContent = "";
  $("excerpt").value = "";
  $("clip").hidden = true;
  $("attach").hidden = false;
};
// Questions belong to one browser window, one device and one conversation.
// Excerpts are never cached. A lost response is not permission to send again.
const draftPrefix = (device) => "draft/" + device + "/";
const draftKey = (account) =>
  draftPrefix(account.device) + account.ws + "/" + windowId;
function remember(uncertain = false) {
  const current = session;
  if (!current?.ws) return;
  const question = $("question").value;
  if (question || page)
    drafts.set(active, {
      question,
      agent: $("agents").value,
      reattach: !!page,
      uncertain,
    });
  else drafts.delete(active);
  chrome.storage.session
    .set({
      [draftKey(current)]: { active, entries: [...drafts] },
    })
    .catch(() => {
      if (current === session) notice(t("unsaved"));
    });
}
function recall() {
  const draft = drafts.get(active);
  $("question").value = draft?.question || "";
  if (draft?.agent) $("agents").value = draft.agent;
  if (draft?.uncertain) notice(t("unknown"));
  else if (draft?.reattach) notice(t("reattach"));
  if (draft && !$("agents").value) notice(t("chooseAgain"));
}
$("question").oninput = () => remember();
$("agents").onchange = () => remember();
function reset() {
  drafts = new Map();
  clearTimeout(poll);
  epoch++;
  session = null;
  active = "";
  agents = [];
  chats = [];
  last = "";
  clearPage();
  busy(false);
  notice();
  status();
  $("question").value = "";
  $("code").value = "";
  $("workspace").textContent = "";
  for (const id of ["history", "agents", "chats"]) $(id).replaceChildren();
  $("leave").hidden = main.hidden = true;
  $("join").hidden = false;
}
async function request(current, path, input) {
  const headers = { "Content-Type": "application/json" };
  if (current.token) headers.Authorization = "Bearer " + current.token;
  if (current.ws) headers["X-Chausar-Workspace"] = current.ws;
  let res, data;
  try {
    res = await fetch("http://127.0.0.1:" + current.port + "/api/" + path, {
      method: "POST",
      headers,
      body: JSON.stringify(input),
      credentials: "omit",
      redirect: "error",
      cache: "no-store",
      signal: AbortSignal.timeout(12000),
    });
    data = await res.json();
  } catch {
    throw new Error(t("offline"));
  }
  if (path === "pair" && (!res.ok || !data.ok)) throw new Error(t("denied"));
  if (
    res.status === 401 ||
    data.error?.code === "auth_required" ||
    data.error?.code === "denied"
  ) {
    if (current === session) await forget();
    throw new Error(t("lost"));
  }
  if (!res.ok || data.error)
    throw new Error(data.error?.message || t("offline"));
  return data.ok;
}
async function call(op, input = {}) {
  const current = session;
  if (!current) throw new DOMException("", "AbortError");
  const result = await request(current, "op/" + op, input);
  if (session !== current) throw new DOMException("", "AbortError");
  return result;
}
async function forget() {
  const previous = session;
  reset();
  if (!previous) return;
  const stored = await chrome.storage.session.get(null);
  const remove = Object.keys(stored).filter((key) =>
    key.startsWith(draftPrefix(previous.device)),
  );
  if (previous.device === stored.paired?.device) remove.push("paired");
  await chrome.storage.session.remove(remove);
}
$("leave").onclick = async () => {
  const previous = session;
  await forget();
  try {
    await request(previous, "op/devices.sign_out", {});
  } catch {
    notice(t("localOut"));
  }
};
chrome.storage.onChanged.addListener((changes, area) => {
  if (
    area === "session" &&
    changes.paired &&
    session &&
    session.device !== changes.paired.newValue?.device
  ) {
    reset();
    notice(t("lost"));
  }
});
$("join").onsubmit = async (e) => {
  e.preventDefault();
  const button = $("join").querySelector("button");
  if (button.disabled) return;
  button.disabled = true;
  notice();
  const port = $("port").valueAsNumber;
  try {
    const { token, role, device_id } = await request({ port }, "pair", {
      code: $("code").value.trim(),
      platform: "Chrome panel",
      panel_protocol: 1,
    });
    if (role !== "member" || !device_id || !token) throw new Error(t("denied"));
    await connect({ port, token, device: device_id });
  } catch (e) {
    error(e);
  } finally {
    button.disabled = false;
    $("code").value = "";
  }
};
async function connect(current) {
  const initial = current !== session;
  session = current;
  $("port").value = current.port;
  $("join").hidden = true;
  $("leave").hidden = false;
  main.hidden = false;
  busy(true);
  try {
    const work = await call("workspaces.list");
    if (work.length !== 1 || (current.ws && current.ws !== work[0].id)) {
      await forget();
      throw new Error(t("lost"));
    }
    current.ws = work[0].id;
    if (initial) {
      const key = draftKey(current);
      const saved = (await chrome.storage.session.get(key))[key];
      if (current !== session) return;
      active = saved?.active || "";
      drafts = new Map(saved?.entries);
      await chrome.storage.session.set({ paired: current });
      if (current !== session) return;
    }
    $("workspace").textContent = work[0].name;
    await list(initial);
  } finally {
    if (current === session) busy(false);
  }
}
async function list(initial) {
  const [people, rooms] = await Promise.all([
    call("agents.list"),
    call("conversations.list"),
  ]);
  agents = people.filter((a) => a.state === "active");
  chats = rooms.filter((c) => c.state === "open");
  $("chats").replaceChildren(
    new Option(t("new"), ""),
    ...chats.map((c) => new Option(c.title, c.id)),
  );
  if (active && !chats.some((c) => c.id === active)) {
    drafts.delete(active);
    active = "";
    initial = true;
    last = "";
    $("history").replaceChildren();
    $("question").value = "";
    clearPage();
    notice(t("lost"));
  }
  $("chats").value = active;
  chooseAgent();
  if (initial) recall();
  await read();
}
function chooseAgent() {
  const chat = chats.find((c) => c.id === active);
  const available = agents.filter(
    (a) => !chat || chat.agent_ids.includes(a.id),
  );
  const prior = $("agents").value;
  $("agents").replaceChildren(
    ...available.map((a) => new Option(a.name, a.id)),
  );
  if (available.some((a) => a.id === prior)) $("agents").value = prior;
  else if (prior && ($("question").value || page)) {
    $("agents").value = "";
    notice(t("chooseAgain"));
  }
}
$("refresh").onclick = async () => {
  if (!session || pending) return;
  notice();
  busy(true);
  try {
    await connect(session);
  } catch (e) {
    error(e);
  } finally {
    busy(false);
  }
};
$("chats").onchange = () => {
  if (page || pending) {
    $("chats").value = active;
    notice(t("draft"));
    return;
  }
  notice();
  status();
  active = $("chats").value;
  $("question").value = "";
  last = "";
  $("history").replaceChildren();
  chooseAgent();
  recall();
  const draft = drafts.get(active);
  if (!draft?.reattach && !draft?.uncertain) remember();
  read().catch(error);
};
function render(messages) {
  const history = $("history");
  const signature = JSON.stringify(messages);
  if (last === signature) return;
  const bottom =
    !last ||
    history.scrollHeight - history.clientHeight - history.scrollTop < 60;
  last = signature;
  const rows = messages.map((m) => {
    const article = document.createElement("article");
    const speaker = document.createElement("b");
    const mine = m.sender.device_id === session.device;
    if (mine) article.className = "mine";
    speaker.textContent = mine
      ? t("you")
      : m.sender.kind === "agent"
        ? agents.find((a) => a.id === m.sender.agent_id)?.name || "Chausar"
        : t("member");
    const body = m.parts
      .map((p) =>
        p.type === "text" ? p.text : p.type === "file" ? "📎 " + p.name : "",
      )
      .filter(Boolean)
      .join("\n");
    article.append(
      speaker,
      document.createTextNode(
        body || (m.state === "writing" ? t("writing") : ""),
      ),
    );
    for (const part of m.parts) {
      if (part.type !== "web_excerpt") continue;
      const text = document.createElement("blockquote");
      text.textContent = part.text;
      article.append(text);
    }
    if (m.state === "failed")
      article.append(document.createTextNode(t("problem")));
    return article;
  });
  history.replaceChildren(...rows.reverse());
  if (!rows.length) history.textContent = t("empty");
  if (bottom) history.scrollTop = history.scrollHeight;
}
async function read() {
  clearTimeout(poll);
  const sequence = ++epoch,
    chat = active;
  if (!chat) {
    render([]);
    poll = setTimeout(async () => {
      try {
        const spaces = await call("workspaces.list");
        if (
          sequence === epoch &&
          (spaces.length !== 1 || spaces[0].id !== session.ws)
        ) {
          await forget();
          notice(t("lost"));
        }
      } catch (e) {
        error(e);
      }
      if (sequence === epoch && session) void read().catch(error);
    }, 5000);
    return;
  }
  try {
    const rows = await call("messages.list", {
      conversation_id: chat,
      limit: 50,
    });
    if (sequence !== epoch) return;
    render(rows);
    if ($("notice").textContent === t("offline")) notice();
    if (!pending && rows[0]?.sender.kind === "agent")
      status(rows[0].state === "writing" ? t("writing") : "");
  } finally {
    if (sequence === epoch && session)
      poll = setTimeout(() => read().catch(error), 2500);
  }
}
// Executes in Chrome's isolated world, on a single explicit click. Do not read
// cookies, session state, form fields, hidden text, query strings or fragment IDs.
function selection() {
  if (!["https:", "http:"].includes(location.protocol)) return;
  const sensitive =
    "input,textarea,select,form,[contenteditable],[role=textbox]";
  const selected = window.getSelection();
  if (
    document.activeElement?.closest(sensitive) ||
    selected?.anchorNode?.parentElement?.closest(sensitive)
  )
    return;
  const root =
    document.querySelector("article,main,[role=main]") || document.body;
  const range =
    selected?.rangeCount && !selected.isCollapsed
      ? selected.getRangeAt(0)
      : null;
  if (
    range &&
    Array.from(document.querySelectorAll(sensitive)).some((n) =>
      range.intersectsNode(n),
    )
  )
    return;
  if (!range && root.querySelector("input[type=password]")) return;
  let text = range ? selected.toString() : "";
  if (!range) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (
      let node = walker.nextNode();
      node && text.length <= 12000;
      node = walker.nextNode()
    ) {
      const p = node.parentElement;
      if (
        !p ||
        p.closest(
          sensitive +
            ",script,style,noscript,template,[hidden],[aria-hidden=true],nav,footer,header",
        )
      )
        continue;
      if (
        !p.getClientRects().length ||
        getComputedStyle(p).visibility !== "visible"
      )
        continue;
      const line = node.textContent.trim();
      if (line) text += line + "\n";
    }
  }
  text = text.trim();
  if (!text) return;
  return {
    site: location.hostname,
    text: text.slice(0, 12000),
    cut: text.length > 12000,
  };
}
// A cached pairing or Chrome's activeTab permission alone is insufficient.
// Check with the host before reading and again before displaying an excerpt.
async function stillPaired(current) {
  if (!current || current !== session) return false;
  try {
    const spaces = await call("workspaces.list");
    if (spaces.length === 1 && spaces[0].id === current.ws) return true;
    await forget();
    notice(t("lost"));
  } catch (e) {
    error(e);
  }
  return false;
}
$("attach").onclick = async () => {
  if (pending || !session) return;
  notice();
  const chat = active,
    current = session;
  try {
    const [tab] = await chrome.tabs.query({
      active: true,
      currentWindow: true,
    });
    if (!tab?.id || tab.incognito) throw new Error();
    if (!(await stillPaired(current)) || chat !== active || pending) return;
    const [{ result }] = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      func: selection,
    });
    if (!(await stillPaired(current))) return;
    const [now] = await chrome.tabs.query({
      active: true,
      currentWindow: true,
    });
    if (chat !== active || current !== session || pending) return;
    if (!result || tab.id !== now?.id) throw new Error();
    page = result;
    $("source").textContent = result.site;
    $("excerpt").value = result.text;
    $("limit").textContent = t(result.cut ? "cut" : "limit");
    $("clip").hidden = false;
    $("attach").hidden = true;
    remember();
  } catch {
    notice(t("grant"));
  }
};
$("remove").onclick = () => {
  clearPage();
  notice();
  remember();
};
$("compose").onsubmit = async (event) => {
  event.preventDefault();
  if (pending || !session) return;
  const text = $("question").value.trim(),
    agent = $("agents").value;
  if (!text) {
    notice(t("blank"));
    return;
  }
  if (!agent) {
    notice(t("noAgent"));
    return;
  }
  const current = session;
  busy(true);
  notice();
  status(t("sending"));
  let sent = false;
  try {
    if (!active) {
      const room = await call("conversations.create", {
        title: text.slice(0, 64),
        agent_ids: [agent],
      });
      drafts.delete("");
      active = room.id;
      chats.unshift(room);
      last = "";
      $("chats").add(new Option(room.title, room.id), 1);
      $("chats").value = active;
    }
    const excerpt = $("excerpt").value.trim();
    remember(true);
    const receipt = await call("messages.send", {
      conversation_id: active,
      text,
      to: [agent],
      ...(page && excerpt ? { page_excerpt: page.site + "\n" + excerpt } : {}),
    });
    sent = true;
    $("question").value = "";
    clearPage();
    remember();
    status(t(receipt.delivery === "queued" ? "queued" : "writing"));
    await read();
  } catch (e) {
    if (current === session) {
      status();
      notice(sent ? e.message : t("unknown") + " " + e.message);
    }
  } finally {
    if (current === session) busy(false);
  }
};
reset();
const { paired } = await chrome.storage.session.get("paired");
if (paired) connect(paired).catch(error);
