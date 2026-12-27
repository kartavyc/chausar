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
  epoch = 0,
  connectionEpoch = 0,
  pendingDisconnect,
  siteReview,
  approvals = [],
  capture = 0,
  tabEpoch = 0;
const activeTab = async () =>
  (await chrome.tabs.query({ active: true, windowId }))[0];
const currentTab = (first, second) =>
  first?.id === second?.id && first?.url === second?.url && !second?.incognito;
function originFor(tab) {
  if (!Number.isInteger(tab?.id) || tab.incognito) return null;
  try {
    const url = new URL(tab.url);
    return ["https:", "http:"].includes(url.protocol) &&
      !url.username &&
      !url.password
      ? url.origin
      : null;
  } catch {
    return null;
  }
}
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
    "attach-approved",
    "chats",
    "agents",
    "excerpt",
    "remove",
    "refresh",
  ])
    $(id).disabled = value;
};
const clearPage = () => {
  capture++;
  page = null;
  $("source").textContent = "";
  $("excerpt").value = "";
  $("clip").hidden = true;
  $("attach").hidden = false;
  $("attach-approved").hidden = !approvals.length;
};
function clearSiteReview() {
  siteReview = null;
  $("site-review").hidden = true;
  $("review-origin").textContent = "";
}
function renderSites(entries) {
  approvals = entries;
  $("empty-sites").hidden = entries.length > 0;
  $("attach-approved").hidden = !!page || !entries.length;
  const rows = entries.map(({ origin }) => {
    const row = document.createElement("li");
    const name = document.createElement("bdi");
    name.textContent = origin;
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = t("remove");
    remove.setAttribute("aria-label", t("removeSite") + " " + origin);
    remove.onclick = async () => {
      const current = session;
      if (!current || remove.disabled) return;
      remove.disabled = true;
      clearSiteReview();
      if (page?.origin === origin && page.review) invalidatePage("siteRemoved");
      try {
        const result = await control("site", { expected: current, origin });
        if (current === session) renderSites(result.sites);
      } catch (e) {
        if (current === session) error(e);
      } finally {
        if (current === session) $("review-site").focus();
        remove.disabled = false;
      }
    };
    row.append(name, remove);
    return row;
  });
  $("approved-sites").replaceChildren(...rows);
}
function invalidatePage(reason) {
  const hadPage = !!page;
  clearPage();
  if (!hadPage) return;
  remember(false, true);
  notice(t(reason));
}
// Questions belong to one browser window, one device and one conversation.
// Excerpts are never cached. A lost response is not permission to send again.
const draftPrefix = (device) => "draft/" + device + "/";
const draftKey = (account) =>
  draftPrefix(account.device) + account.ws + "/" + windowId;
function remember(uncertain = false, reattach = !!page) {
  const current = session;
  if (!current?.ws) return;
  const question = $("question").value;
  if (question || reattach)
    drafts.set(active, {
      question,
      agent: $("agents").value,
      reattach,
      uncertain,
    });
  else drafts.delete(active);
  control("saveDraft", {
    expected: current,
    windowId,
    draft: { active, entries: [...drafts] },
  }).catch(() => {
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
  clearSiteReview();
  renderSites([]);
  busy(false);
  notice();
  status();
  $("question").value = "";
  $("code").value = "";
  $("revoked").checked = false;
  $("workspace").textContent = "";
  for (const id of ["history", "agents", "chats"]) $(id).replaceChildren();
  $("leave").hidden = main.hidden = true;
  $("join").hidden = true;
  $("site-controls").open = false;
}
async function control(type, input = {}) {
  const result = await chrome.runtime.sendMessage({ type, ...input });
  if (!result || result.key) {
    const key = result?.key || "storageFailed";
    const failure = new Error(result?.message || t(key));
    failure.key = key;
    throw failure;
  }
  return result.value;
}
async function call(op, input = {}, ticket) {
  const current = session;
  if (!current) throw new DOMException("", "AbortError");
  const result = await control("call", {
    expected: current,
    op,
    input,
    ticket,
  });
  if (session !== current) throw new DOMException("", "AbortError");
  return result;
}
async function forget() {
  const previous = session;
  reset();
  if (previous) await control("forget", { expected: previous });
  await updateConnection();
}
function showPending(pending, canRetry) {
  pendingDisconnect = pending;
  $("disconnect").hidden = false;
  $("retry").hidden = !canRetry;
  $("recovery").hidden = canRetry;
  $("revocation").hidden = canRetry;
  $("revoked").required = !canRetry;
  $("port").value = pending.port;
  $("port").readOnly = true;
  $("join").hidden = canRetry;
}
async function updateConnection() {
  const sequence = ++connectionEpoch;
  const result = await control("state");
  if (sequence !== connectionEpoch) return;
  if (result.pending) {
    if (session) reset();
    showPending(result.pending, result.canRetry);
    return;
  }
  pendingDisconnect = null;
  $("disconnect").hidden = true;
  $("revocation").hidden = true;
  $("revoked").required = false;
  $("revoked").checked = false;
  $("port").readOnly = false;
  if (!result.paired) {
    if (session) {
      reset();
      notice(t("lost"));
    }
    $("join").hidden = false;
    return;
  }
  const current = session;
  renderSites(result.sites);
  if (page?.review && !hasApproval(page.review)) invalidatePage("siteRemoved");
  if (
    current?.device !== result.paired.device ||
    current?.ws !== result.paired.ws
  )
    await connect(result.paired);
}
async function disconnect(type, expected) {
  notice();
  try {
    await control(type, { expected });
    await updateConnection();
  } catch (e) {
    try {
      await updateConnection();
    } catch {
      // Keep the paused view when Chrome cannot read extension state.
    }
    error(e);
  }
}
$("leave").onclick = async () => {
  if (!session) return;
  const previous = session;
  reset();
  showPending(previous, true);
  $("retry").disabled = true;
  await disconnect("disconnect", previous);
  $("retry").disabled = false;
  if (!$("retry").hidden && !$("disconnect").hidden) $("retry").focus();
  else if (!$("join").hidden) $("code").focus();
};
$("retry").onclick = async () => {
  if (!pendingDisconnect || $("retry").disabled) return;
  $("retry").disabled = true;
  await disconnect("retry", pendingDisconnect);
  $("retry").disabled = false;
  if (!$("retry").hidden && !$("disconnect").hidden) $("retry").focus();
  else if (!$("join").hidden) $("code").focus();
};
chrome.storage.onChanged.addListener((changes, area) => {
  if (area === "local" && changes.pendingDisconnect?.newValue && session) {
    reset();
    showPending(changes.pendingDisconnect.newValue, true);
  }
  if (
    (area === "local" && changes.pendingDisconnect) ||
    (area === "session" && (changes.paired || changes.pageTextSites))
  )
    updateConnection().catch(error);
});
$("join").onsubmit = async (e) => {
  e.preventDefault();
  const button = $("join-button");
  if (
    button.disabled ||
    session ||
    (pendingDisconnect && !$("revoked").checked)
  )
    return;
  button.disabled = true;
  notice();
  try {
    await control("pair", {
      port: $("port").valueAsNumber,
      code: $("code").value.trim(),
      recovered: !!pendingDisconnect && $("revoked").checked,
    });
    await updateConnection();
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
    if (initial) {
      const key = draftKey(current);
      const saved = (await chrome.storage.session.get(key))[key];
      if (current !== session) return;
      active = saved?.active || "";
      drafts = new Map(saved?.entries);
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
// Check live workspace access before offering or changing an approval.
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
const hasApproval = (review) =>
  approvals.some(
    ({ origin, grant }) => origin === review.origin && grant === review.grant,
  );
function tabChanged() {
  tabEpoch++;
  clearSiteReview();
  if (page) invalidatePage("tabChanged");
}
chrome.tabs.onActivated.addListener((info) => {
  if (info.windowId === windowId) tabChanged();
});
chrome.tabs.onUpdated.addListener((tabId, change, tab) => {
  if (
    tab.windowId === windowId &&
    (tab.active || tabId === page?.tab.id) &&
    (change.url !== undefined || change.status === "loading")
  )
    tabChanged();
});
$("review-site").onclick = async () => {
  clearSiteReview();
  notice();
  const current = session,
    revision = tabEpoch;
  try {
    if (!current || !(await stillPaired(current))) return;
    const tab = await activeTab();
    if (current !== session || revision !== tabEpoch) return;
    const origin = originFor(tab);
    if (!origin?.startsWith("https://")) throw new Error(t("httpsOnly"));
    if (approvals.some((site) => site.origin === origin))
      throw new Error(t("alreadyApproved"));
    siteReview = { tab, origin, current, revision };
    $("review-origin").textContent = origin;
    $("site-review").hidden = false;
    $("approve-site").focus();
  } catch (e) {
    if (current === session) error(e);
  }
};
$("cancel-site").onclick = () => {
  clearSiteReview();
  $("review-site").focus();
};
$("approve-site").onclick = async () => {
  const reviewed = siteReview;
  if (!reviewed) return;
  clearSiteReview();
  try {
    if (!(await stillPaired(reviewed.current))) return;
    const tab = await activeTab();
    if (
      reviewed.current !== session ||
      reviewed.revision !== tabEpoch ||
      !currentTab(reviewed.tab, tab)
    )
      throw new Error(t("tabChanged"));
    const result = await control("site", {
      expected: reviewed.current,
      origin: reviewed.origin,
      target: { id: tab.id, url: tab.url, windowId },
    });
    if (reviewed.current === session) renderSites(result.sites);
  } catch (e) {
    if (reviewed.current === session) error(e);
  } finally {
    if (reviewed.current === session) $("review-site").focus();
  }
};
async function attach(approvedOnly) {
  if (pending || !session || page) return;
  notice();
  const chat = active,
    current = session,
    revision = tabEpoch;
  const attempt = ++capture;
  const matches = () =>
    chat === active &&
    current === session &&
    !pending &&
    attempt === capture &&
    revision === tabEpoch;
  try {
    const tab = await activeTab();
    const origin = originFor(tab);
    if (!origin) throw new Error(t("grant"));
    const review = approvedOnly
      ? approvals.find((site) => site.origin === origin)
      : null;
    if (approvedOnly && !review) throw new Error(t("siteRequired"));
    if (!matches()) return;
    const result = await control("capture", {
      expected: current,
      source: { target: { id: tab.id, url: tab.url, windowId }, review },
    });
    if (!currentTab(tab, await activeTab()) || !matches()) return;
    if (review && !hasApproval(review)) throw new Error(t("siteRemoved"));
    if (!result) throw new Error(t("grant"));
    page = { site: result.site, origin, tab, review, ticket: result.ticket };
    $("source").textContent = origin;
    $("excerpt").value = result.text;
    $("limit").textContent = t(result.cut ? "cut" : "limit");
    $("clip").hidden = false;
    $("attach").hidden = $("attach-approved").hidden = true;
    $("excerpt").focus();
    remember();
  } catch (e) {
    if (matches()) notice(e.message || t("grant"));
  }
}
$("attach").onclick = () => attach(false);
$("attach-approved").onclick = () => attach(true);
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
  const current = session,
    reviewed = page,
    revision = tabEpoch;
  const excerpt = $("excerpt").value.trim().slice(0, 12000);
  async function verifyReview() {
    if (!reviewed) return;
    const tab = await activeTab();
    if (
      reviewed !== page ||
      revision !== tabEpoch ||
      !currentTab(reviewed.tab, tab)
    )
      throw new Error(t("tabChanged"));
    if (reviewed.review && !hasApproval(reviewed.review))
      throw new Error(t("siteRemoved"));
  }
  busy(true);
  notice();
  status(t("sending"));
  let attempted = false,
    sent = false;
  try {
    await verifyReview();
    if (current !== session) return;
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
    await verifyReview();
    if (current !== session) return;
    remember(true);
    attempted = true;
    clearPage();
    const receipt = await call(
      "messages.send",
      {
        conversation_id: active,
        text,
        to: [agent],
        ...(reviewed && excerpt
          ? { page_excerpt: reviewed.site + "\n" + excerpt }
          : {}),
      },
      reviewed && excerpt ? reviewed.ticket : undefined,
    );
    sent = true;
    $("question").value = "";
    clearPage();
    remember();
    status(t(receipt.delivery === "queued" ? "queued" : "writing"));
    await read();
  } catch (e) {
    if (current === session) {
      status();
      const rejected = [
        "reattach",
        "siteRemoved",
        "tabChanged",
        "grant",
      ].includes(e.key);
      if (attempted && rejected) remember(false, !!reviewed);
      notice(
        attempted && !sent && !rejected
          ? t("unknown") + " " + e.message
          : e.message,
      );
    }
  } finally {
    if (current === session) busy(false);
  }
};
reset();
await updateConnection().catch(error);
