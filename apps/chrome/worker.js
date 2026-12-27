// The action grants temporary access to this tab. No site script runs until the reader
// asks to include text in the panel. The context menu does not forward its selection.
chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() =>
    chrome.contextMenus.create({
      id: "ask",
      title: chrome.i18n.getUILanguage().startsWith("hi")
        ? "Chausar से पूछें"
        : "Ask Chausar",
      contexts: ["page", "selection"],
      documentUrlPatterns: ["http://*/*", "https://*/*"],
    }),
  );
});
function show(tab) {
  if (tab && !tab.incognito) chrome.sidePanel.open({ windowId: tab.windowId });
}
chrome.action.onClicked.addListener(show);
chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId === "ask") show(tab);
});

// Keep connection changes and the start of requests in order across panel windows.
// Network waits for ordinary chat calls and disconnect retries happen outside the queue.
let queue = Promise.resolve();
function ordered(run) {
  const next = queue.then(run);
  queue = next.catch(() => {});
  return next;
}

const pendingKey = "pendingDisconnect";
const sitesKey = "pageTextSites";
const draftPrefix = (device) => "draft/" + device + "/";
const validPort = (port) =>
  Number.isInteger(port) && port >= 1 && port <= 65535;
const sameDevice = (a, b) =>
  a && b && a.device === b.device && a.port === b.port;
const sameWorkspace = (a, b) => sameDevice(a, b) && a.ws === b.ws;
const publicPairing = ({ port, ws, device }) => ({ port, ws, device });
const fail = (key) => {
  throw { key };
};
const activeRequests = new Set();
const pageReviews = new Map();
let retrying, disconnectIntent;

async function state() {
  const { [pendingKey]: pending } = await chrome.storage.local.get(pendingKey);
  const { paired, [sitesKey]: saved } = await chrome.storage.session.get([
    "paired",
    sitesKey,
  ]);
  return {
    pending: pending ?? disconnectIntent,
    paired,
    sites:
      sameWorkspace(saved, paired) && Array.isArray(saved.entries)
        ? saved.entries
        : [],
  };
}

function publish({ pending, paired, sites }) {
  return pending
    ? { pending, canRetry: !!(sameDevice(pending, paired) && paired.token) }
    : { paired: paired && publicPairing(paired), sites };
}

function requirePairing(stored, expected) {
  if (stored.pending) fail("paused");
  if (!sameWorkspace(stored.paired, expected)) fail("lost");
  return stored.paired;
}

async function request(account, path, input, cancel) {
  if (!validPort(account.port)) fail("denied");
  const headers = { "Content-Type": "application/json" };
  if (account.token) headers.Authorization = "Bearer " + account.token;
  if (account.ws) headers["X-Chausar-Workspace"] = account.ws;
  try {
    const timeout = AbortSignal.timeout(12000);
    const response = await fetch(
      "http://127.0.0.1:" + account.port + "/api/" + path,
      {
        method: "POST",
        headers,
        body: JSON.stringify(input),
        credentials: "omit",
        redirect: "error",
        cache: "no-store",
        signal: cancel ? AbortSignal.any([timeout, cancel]) : timeout,
      },
    );
    return { response, data: await response.json() };
  } catch {
    fail(cancel?.aborted ? "paused" : "offline");
  }
}

async function eraseSession(account, keepPairing = false) {
  const stored = await chrome.storage.session.get(null);
  const remove = Object.keys(stored).filter((key) =>
    key.startsWith(draftPrefix(account.device)),
  );
  if (sameDevice(stored.paired, account)) {
    remove.push(sitesKey);
    if (!keepPairing) remove.push("paired");
  }
  await chrome.storage.session.remove(remove);
}

function stopRequests(account) {
  for (const request of activeRequests)
    if (sameDevice(request.account, account)) request.cancel.abort();
  for (const [windowId, review] of pageReviews)
    if (sameDevice(review.account, account)) pageReviews.delete(windowId);
}

async function pair({ port, code, recovered }) {
  const stored = await state();
  if (stored.pending) {
    if (
      sameDevice(stored.pending, stored.paired) ||
      recovered !== true ||
      port !== stored.pending.port
    )
      fail("paused");
  } else if (stored.paired) fail("alreadyConnected");

  const { response, data } = await request({ port }, "pair", {
    code,
    platform: "Chrome panel",
    panel_protocol: 1,
  });
  const { token, role, device_id: device } = data?.ok ?? {};
  if (
    !response.ok ||
    role !== "member" ||
    typeof token !== "string" ||
    !token ||
    typeof device !== "string" ||
    !device
  )
    fail("denied");
  const account = { port, token, device };
  // A fresh code has been used. Keep the new bearer available for local sign-out
  // if workspace verification fails after the exchange.
  await chrome.storage.local.set({ [pendingKey]: { port, device } });
  await chrome.storage.session.set({ paired: account });
  const verification = await request(account, "op/workspaces.list", {});
  const work = verification.data?.ok;
  if (
    !verification.response.ok ||
    !Array.isArray(work) ||
    work.length !== 1 ||
    !work[0]?.id
  )
    fail("lost");
  account.ws = work[0].id;
  await chrome.storage.session.set({ paired: account });
  await chrome.storage.local.remove(pendingKey);
  return publish(await state());
}

const panelOps = new Set([
  "workspaces.list",
  "conversations.list",
  "conversations.create",
  "agents.list",
  "messages.list",
  "messages.send",
]);

function approved(sites, review) {
  return sites.some(
    ({ origin, grant }) => origin === review?.origin && grant === review.grant,
  );
}

async function call({ expected, op, input, ticket }) {
  if (!panelOps.has(op)) fail("denied");
  const started = await ordered(async () => {
    const stored = await state();
    const account = requirePairing(stored, expected);
    if (op === "messages.send" && input.page_excerpt) {
      const review = pageReviews.get(ticket?.windowId);
      if (
        !review ||
        !sameWorkspace(review.account, account) ||
        review.id !== ticket.id
      )
        fail("reattach");
      pageReviews.delete(ticket.windowId);
      const site = await checkSource(stored, review.source);
      if (!input.page_excerpt.startsWith(site + "\n")) fail("grant");
    }
    const operation = { account, cancel: new AbortController() };
    activeRequests.add(operation);
    const result = request(account, "op/" + op, input, operation.cancel.signal)
      .then(
        (reply) => ({ reply }),
        (error) => ({ error }),
      )
      .finally(() => activeRequests.delete(operation));
    return { account, result };
  });
  const { reply, error } = await started.result;
  if (error) throw error;
  const { response, data } = reply;
  return ordered(async () => {
    const stored = await state();
    requirePairing(stored, expected);
    if (
      response.status === 401 ||
      ["auth_required", "denied"].includes(data?.error?.code)
    ) {
      stopRequests(started.account);
      await eraseSession(started.account);
      fail("lost");
    }
    if (!response.ok || data?.error || !Object.hasOwn(data ?? {}, "ok"))
      throw { key: "offline", message: data?.error?.message };
    return data.ok;
  });
}

async function beginDisconnect(expected) {
  const account = requirePairing(await state(), expected);
  const pending = { device: account.device, port: account.port };
  disconnectIntent = pending;
  stopRequests(account);
  await chrome.storage.local.set({ [pendingKey]: pending });
  disconnectIntent = undefined;
  return pending;
}

async function finishDisconnect(pending, account) {
  try {
    const { response, data } = await request(
      account,
      "op/devices.sign_out",
      {},
    );
    const signedOut = response.ok && data?.ok?.ok === true;
    const ended =
      response.status === 401 && data?.error?.code === "auth_required";
    if (!signedOut && !ended) fail("disconnectFailed");
  } catch {
    fail("disconnectFailed");
  }
  await ordered(async () => {
    if (!sameDevice((await state()).pending, pending)) return;
    await eraseSession(account);
    await chrome.storage.local.remove(pendingKey);
  });
}

async function retryDisconnect(expected) {
  const { result } = await ordered(async () => {
    const { pending, paired } = await state();
    if (
      !sameDevice(pending, expected) ||
      !sameDevice(pending, paired) ||
      !paired.token
    )
      fail("paused");
    if (!retrying) {
      if (sameDevice(disconnectIntent, pending)) {
        await chrome.storage.local.set({ [pendingKey]: pending });
        disconnectIntent = undefined;
      }
      await eraseSession(paired, true);
      retrying = finishDisconnect(pending, paired)
        .then(
          () => ({}),
          (error) => ({ error }),
        )
        .finally(() => {
          retrying = undefined;
        });
    }
    return { result: retrying };
  });
  const { error } = await result;
  if (error) throw error;
  return publish(await state());
}

function httpsOrigin(value) {
  try {
    const url = new URL(value);
    return url.protocol === "https:" &&
      !url.username &&
      !url.password &&
      !url.hostname.includes("*")
      ? url.origin
      : null;
  } catch {
    return null;
  }
}

async function checkTab(target) {
  const [tab] = await chrome.tabs.query({
    active: true,
    windowId: target.windowId,
  });
  if (!tab || tab.incognito || tab.id !== target.id || tab.url !== target.url)
    fail("tabChanged");
  return tab;
}

async function checkSource(stored, { target, review }) {
  const tab = await checkTab(target);
  try {
    const url = new URL(tab.url);
    if (
      !["https:", "http:"].includes(url.protocol) ||
      url.username ||
      url.password
    )
      fail("grant");
    if (
      review &&
      (httpsOrigin(tab.url) !== review.origin ||
        !approved(stored.sites, review))
    )
      fail("siteRemoved");
    return url.hostname;
  } catch (error) {
    fail(error?.key || "grant");
  }
}

// Executes in the top frame's isolated world. The address is checked locally
// against the initiating tab and only the hostname and visible text are returned.
function selection(expectedUrl) {
  if (
    location.href !== expectedUrl ||
    !["https:", "http:"].includes(location.protocol)
  )
    return;
  const sensitive =
    "input,textarea,select,form,[contenteditable],[role=textbox]";
  const hidden = "script,style,noscript,template,[hidden],[aria-hidden=true]";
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
    Array.from(document.querySelectorAll(sensitive + "," + hidden)).some(
      (node) => range.intersectsNode(node),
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
      if (!p || p.closest(sensitive + "," + hidden + ",nav,footer,header"))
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

async function capturePage({ expected, source }) {
  const verifyWorkspace = async () => {
    const spaces = await call({ expected, op: "workspaces.list", input: {} });
    if (spaces.length !== 1 || spaces[0].id !== expected.ws) fail("lost");
  };
  await verifyWorkspace();
  const { execution, hostname, attempt } = await ordered(async () => {
    const stored = await state();
    requirePairing(stored, expected);
    const hostname = await checkSource(stored, source);
    const attempt = {};
    pageReviews.set(source.target.windowId, attempt);
    const execution = chrome.scripting
      .executeScript({
        target: { tabId: source.target.id },
        func: selection,
        args: [source.target.url],
      })
      .then(
        (frames) => frames[0]?.result,
        () => null,
      );
    return { execution, hostname, attempt };
  });
  const result = await execution;
  if (!result || result.site !== hostname) fail("grant");
  await verifyWorkspace();
  return ordered(async () => {
    const stored = await state();
    const account = requirePairing(stored, expected);
    await checkSource(stored, source);
    const { windowId } = source.target;
    if (pageReviews.get(windowId) !== attempt) fail("reattach");
    const id = crypto.randomUUID();
    pageReviews.set(windowId, { id, account: publicPairing(account), source });
    return { ...result, ticket: { id, windowId } };
  });
}

async function changeSite({ expected, origin, target }) {
  const stored = await state();
  const account = requirePairing(stored, expected);
  if (!origin || httpsOrigin(origin) !== origin) fail("httpsOnly");
  let entries = stored.sites;
  if (target) {
    const tab = await checkTab(target);
    if (httpsOrigin(tab.url) !== origin) fail("tabChanged");
    if (!entries.some((site) => site.origin === origin))
      entries = [...entries, { origin, grant: crypto.randomUUID() }];
  } else entries = entries.filter((site) => site.origin !== origin);
  await chrome.storage.session.set({
    [sitesKey]: { ...publicPairing(account), entries },
  });
  return publish({ ...stored, sites: entries });
}

async function handle(message) {
  switch (message.type) {
    case "state":
      return ordered(async () => publish(await state()));
    case "pair":
      return ordered(() => pair(message));
    case "call":
      return call(message);
    case "capture":
      return capturePage(message);
    case "saveDraft":
      return ordered(async () => {
        const account = requirePairing(await state(), message.expected);
        const key =
          draftPrefix(account.device) + account.ws + "/" + message.windowId;
        await chrome.storage.session.set({ [key]: message.draft });
      });
    case "forget":
      return ordered(async () => {
        const account = requirePairing(await state(), message.expected);
        stopRequests(account);
        await eraseSession(account);
      });
    case "disconnect": {
      const pending = await ordered(() => beginDisconnect(message.expected));
      return retryDisconnect(pending);
    }
    case "retry":
      return retryDisconnect(message.expected);
    case "site":
      return ordered(() => changeSite(message));
    default:
      fail("denied");
  }
}

chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (
    sender.id !== chrome.runtime.id ||
    sender.url !== chrome.runtime.getURL("panel.html")
  )
    return;
  handle(message).then(
    (value) => respond({ value }),
    (error) =>
      respond({
        key: error?.key || "storageFailed",
        message: error?.message && error.key ? error.message : undefined,
      }),
  );
  return true;
});
