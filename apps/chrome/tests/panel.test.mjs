import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const source = (name) =>
  readFileSync(new URL("../" + name, import.meta.url), "utf8");
const [workerCode, panelCode, words, html] = [
  "worker.js",
  "panel.js",
  "words.js",
  "panel.html",
].map(source);
const extension = "chrome-extension://fixture/";
const sender = { id: "fixture", url: extension + "panel.html" };
const work = { id: "workspace", name: "Fixture workspace" };
const agent = { id: "agent", name: "Test agent", state: "active" };
const room = {
  id: "room",
  state: "open",
  title: "Fixture chat",
  agent_ids: [agent.id],
};
const ok = (value) => ({ status: 200, body: { ok: value } });
const rejected = (status, code) => ({ status, body: { error: { code } } });
const submit = { preventDefault() {} };

function event() {
  const listeners = [];
  return {
    addListener: (listener) => listeners.push(listener),
    emit: (...args) => listeners.forEach((listener) => listener(...args)),
    latest: () => listeners.at(-1),
    clear: () => {
      listeners.length = 0;
    },
  };
}

class Element {
  value = "";
  children = [];
  hidden = false;
  disabled = false;
  checked = false;
  dataset = {};
  attributes = {};
  scrollHeight = 0;
  textContent = "";
  constructor(id) {
    this.id = id;
  }
  get valueAsNumber() {
    return Number(this.value);
  }
  setAttribute(name, value) {
    this.attributes[name] = value;
  }
  replaceChildren(...children) {
    this.children = children;
    this.value = children[0]?.value ?? "";
  }
  append(...children) {
    this.children.push(...children);
  }
  add(child, index) {
    this.children.splice(index, 0, child);
  }
  focus() {}
}

function browser() {
  const local = {},
    session = {};
  const changed = event(),
    activated = event(),
    updated = event(),
    messages = event();
  const requests = [],
    scripts = [];
  const tabs = new Map();
  const getTab = (id) =>
    tabs.get(id) ?? {
      id: id + 20,
      windowId: id,
      url: "https://docs.example.test/page",
      active: true,
    };
  const fixture = {
    local,
    session,
    requests,
    scripts,
    getTab,
    handle: null,
    inject: null,
  };
  function storage(data, area) {
    function mutate(values) {
      const changes = {};
      for (const [key, value] of Object.entries(values)) {
        const oldValue = data[key];
        if (JSON.stringify(oldValue) === JSON.stringify(value)) continue;
        if (value === undefined) delete data[key];
        else data[key] = structuredClone(value);
        changes[key] = { oldValue, newValue: value };
      }
      if (Object.keys(changes).length)
        queueMicrotask(() => changed.emit(changes, area));
    }
    return {
      get: async (keys) =>
        structuredClone(
          keys === null
            ? data
            : Object.fromEntries([keys].flat().map((key) => [key, data[key]])),
        ),
      set: async (values) => mutate(values),
      remove: async (keys) =>
        mutate(
          Object.fromEntries([keys].flat().map((key) => [key, undefined])),
        ),
    };
  }
  const chrome = {
    runtime: {
      id: sender.id,
      getURL: (path) => extension + path,
      onInstalled: event(),
      onMessage: messages,
    },
    storage: {
      local: storage(local, "local"),
      session: storage(session, "session"),
      onChanged: changed,
    },
    i18n: { getUILanguage: () => "en" },
    action: { onClicked: event() },
    contextMenus: { onClicked: event() },
    tabs: {
      query: async ({ windowId }) => [{ ...getTab(windowId) }],
      onActivated: activated,
      onUpdated: updated,
    },
    scripting: {
      async executeScript({ args, func, target }) {
        scripts.push({ args, target });
        await fixture.inject?.();
        const active =
          [...tabs.values()].find((tab) => tab.id === target.tabId) ??
          getTab(target.tabId - 20);
        const location = new URL(active.url);
        const nodes = [
          {
            textContent: "Fixture visible text",
            parentElement: { closest: () => null, getClientRects: () => [1] },
          },
          {
            textContent: "Fixture hidden text",
            parentElement: { closest: () => true },
          },
        ];
        const document = {
          querySelector: () => ({ querySelector: () => null }),
          createTreeWalker: () => ({ nextNode: () => nodes.shift() }),
        };
        return [
          {
            result: vm.runInNewContext("(" + func.toString() + ")(expected)", {
              location,
              document,
              NodeFilter: { SHOW_TEXT: 4 },
              window: { getSelection: () => null },
              getComputedStyle: () => ({ visibility: "visible" }),
              expected: args[0],
            }),
          },
        ];
      },
    },
  };
  let pairCount = 0;
  const codes = new Set(["fixture-code", "replacement-code"]);
  async function fetch(url, response) {
    const target = new URL(url);
    assert.equal(target.origin, "http://127.0.0.1:" + target.port);
    assert.equal(response.credentials, "omit");
    assert.equal(response.redirect, "error");
    const path = target.pathname.slice("/api/".length);
    const request = {
      path,
      port: +target.port,
      input: JSON.parse(response.body),
      headers: response.headers,
    };
    requests.push(request);
    const overridden = await fixture.handle?.(request, response.signal);
    const answer =
      overridden ??
      {
        pair: () =>
          codes.delete(request.input.code)
            ? ok({
                token: "fixture-bearer-" + pairCount,
                device_id: "fixture-device-" + pairCount++,
                role: "member",
              })
            : rejected(403, "denied"),
        "op/workspaces.list": () => ok([work]),
        "op/agents.list": () => ok([agent]),
        "op/conversations.list": () => ok([room]),
        "op/conversations.create": () => ok(room),
        "op/messages.list": () => ok([]),
        "op/messages.send": () => ok({ delivery: "queued" }),
        "op/devices.sign_out": () => ok({ ok: true, closed: 0 }),
      }[path]();
    return {
      status: answer.status,
      ok: answer.status === 200,
      json: async () => structuredClone(answer.body),
    };
  }
  function startWorker() {
    messages.clear();
    vm.runInNewContext(
      workerCode,
      { chrome, fetch, URL, AbortController, AbortSignal, crypto },
      { filename: "worker.js" },
    );
  }
  startWorker();

  return Object.assign(fixture, {
    chrome,
    restart() {
      for (const key of Object.keys(session)) delete session[key];
      changed.clear();
      activated.clear();
      updated.clear();
      startWorker();
    },
    navigate(url, windowId = 1) {
      const tab = { ...getTab(windowId), url };
      tabs.set(windowId, tab);
      updated.emit(tab.id, { url, status: "loading" }, tab);
    },
    message(input, from = sender) {
      return new Promise((resolve) => {
        if (
          !messages.latest()(structuredClone(input), from, (result) =>
            resolve(structuredClone(result)),
          )
        )
          resolve(undefined);
      });
    },
    async panel(windowId = 1, language = "en") {
      const elements = Object.fromEntries(
        Array.from(html.matchAll(/id="([^"]+)"/g), ([, id]) => [
          id,
          new Element(id),
        ]),
      );
      elements.port.value = "4680";
      for (const match of html.matchAll(/<[^>]+id="([^"]+)"[^>]*>/g))
        elements[match[1]].hidden = /\bhidden\b/.test(match[0]);
      const main = new Element("main");
      main.hidden = true;
      const document = {
        documentElement: {},
        getElementById: (id) => elements[id],
        querySelector: () => main,
        querySelectorAll: () => [],
        createElement: (tag) => new Element(tag),
        createTextNode: (textContent) => ({ textContent }),
      };
      const context = vm.createContext({
        document,
        URL,
        DOMException,
        Option: class {
          constructor(label, value) {
            this.label = label;
            this.value = value;
          }
        },
        setTimeout: () => 1,
        clearTimeout() {},
        chrome: {
          ...chrome,
          windows: { getCurrent: async () => ({ id: windowId }) },
          runtime: {
            ...chrome.runtime,
            sendMessage: (input) => this.message(input),
          },
          i18n: { getUILanguage: () => language },
        },
      });
      const module = new vm.SourceTextModule(panelCode, {
        context,
        identifier: "panel.js",
      });
      await module.link(
        () =>
          new vm.SourceTextModule(words, { context, identifier: "words.js" }),
      );
      await module.evaluate();
      return { ...elements, main, lang: document.documentElement.lang };
    },
    async pair(panel, code = "fixture-code") {
      panel.code.value = code;
      await panel.join.onsubmit(submit);
    },
    paths(path) {
      return requests.filter((request) => request.path === "op/" + path);
    },
    target(windowId = 1) {
      const { id, url } = getTab(windowId);
      return { id, url, windowId };
    },
  });
}

async function eventually(check) {
  for (let attempt = 0; attempt < 20; attempt++) {
    if (check()) return;
    await new Promise((resolve) => setImmediate(resolve));
  }
  assert.ok(check());
}

async function connect(fixture) {
  const panel = await fixture.panel();
  await fixture.pair(panel);
  await eventually(
    () => panel.workspace.textContent === work.name && !panel.send.disabled,
  );
  return panel;
}

async function approve(panel) {
  await panel["review-site"].onclick();
  assert.equal(panel["site-review"].hidden, false);
  await panel["approve-site"].onclick();
}

async function send(panel, text) {
  panel.question.value = text;
  await panel.compose.onsubmit(submit);
}

test("approval needs an explicit review and click, never reads by itself, and matches only the exact HTTPS origin", async () => {
  const fixture = browser();
  const panel = await connect(fixture);
  assert.equal(panel["empty-sites"].hidden, false);
  assert.equal(panel["attach-approved"].hidden, true);
  assert.equal(
    await fixture.message(
      { type: "state" },
      { ...sender, url: extension + "other.html" },
    ),
    undefined,
  );
  fixture.navigate("https://docs.example.test:8443/report?ignored=fixture");
  await panel["review-site"].onclick();
  assert.equal(
    panel["review-origin"].textContent,
    "https://docs.example.test:8443",
  );
  assert.equal(panel["empty-sites"].hidden, false);
  await panel["approve-site"].onclick();
  assert.equal(panel["approved-sites"].children.length, 1);
  assert.equal(fixture.scripts.length, 0);
  for (const url of [
    "https://docs.example.test/",
    "https://child.docs.example.test:8443/",
    "https://docs.example.test.attacker.test:8443/",
    "http://docs.example.test:8443/",
  ]) {
    fixture.navigate(url);
    await panel["attach-approved"].onclick();
    assert.equal(panel.clip.hidden, true);
  }
  assert.equal(fixture.scripts.length, 0);
  fixture.navigate("https://docs.example.test:8443/another?ignored=fixture");
  await panel["attach-approved"].onclick();
  assert.equal(panel.excerpt.value, "Fixture visible text");
  assert.equal(fixture.paths("messages.send").length, 0);
  panel.excerpt.value = "Reviewed excerpt";
  await send(panel, "Check the fixture");
  assert.equal(
    fixture.paths("messages.send")[0].input.page_excerpt,
    "docs.example.test\nReviewed excerpt",
  );
  assert.equal(panel.clip.hidden, true);
  assert.equal(panel.excerpt.value, "");
  await send(panel, "Follow-up without an excerpt");
  assert.equal(fixture.paths("messages.send")[1].input.page_excerpt, undefined);
  await panel["attach-approved"].onclick();
  assert.equal(fixture.scripts.length, 2);
  assert.equal(panel.excerpt.value, "Fixture visible text");
  assert.doesNotMatch(
    JSON.stringify(fixture.session),
    /Fixture visible text|Reviewed excerpt|ignored=fixture/,
  );
});

test("one-time HTTP text review and edited sending still work with zero approvals", async () => {
  const fixture = browser();
  const panel = await connect(fixture);
  fixture.navigate("http://docs.example.test/fixture");
  await panel["review-site"].onclick();
  assert.equal(panel["site-review"].hidden, true);
  assert.match(panel.notice.textContent, /HTTPS/);
  await panel.attach.onclick();
  assert.equal(panel.excerpt.value, "Fixture visible text");
  panel.excerpt.value = "Reviewed once";
  await send(panel, "Question");
  assert.equal(
    fixture.paths("messages.send")[0].input.page_excerpt,
    "docs.example.test\nReviewed once",
  );
  assert.deepEqual((await fixture.message({ type: "state" })).value.sites, []);
});

test("removal invalidates other windows and remove/reapprove does not restore old reviews", async () => {
  const fixture = browser();
  const first = await connect(fixture);
  await approve(first);
  const second = await fixture.panel(2);
  await eventually(() => !second.send.disabled);
  await second["attach-approved"].onclick();
  assert.equal(second.clip.hidden, false);
  const old = (await fixture.message({ type: "state" })).value;
  const stale = await fixture.message({
    type: "capture",
    expected: old.paired,
    source: { target: fixture.target(2), review: old.sites[0] },
  });
  assert.ok(stale.value.ticket);
  await first["approved-sites"].children[0].children[1].onclick();
  await eventually(() => second.clip.hidden);
  assert.equal(second.excerpt.value, "");
  await approve(first);
  const response = await fixture.message({
    type: "call",
    expected: old.paired,
    op: "messages.send",
    input: { page_excerpt: "docs.example.test\nold review" },
    ticket: stale.value.ticket,
  });
  assert.equal(response.key, "siteRemoved");
  assert.equal(fixture.paths("messages.send").length, 0);
  await second["attach-approved"].onclick();
  assert.equal(second.excerpt.value, "Fixture visible text");
});

test("a navigation before approval or during capture requires another visible review", async () => {
  const fixture = browser();
  const panel = await connect(fixture);
  await panel["review-site"].onclick();
  fixture.navigate("https://docs.example.test/moved");
  await panel["approve-site"].onclick();
  assert.equal(panel["approved-sites"].children.length, 0);
  await approve(panel);
  fixture.inject = () =>
    fixture.navigate("https://docs.example.test/moved-again");
  await panel["attach-approved"].onclick();
  assert.equal(panel.clip.hidden, true);
  assert.equal(panel.excerpt.value, "");
  assert.equal(fixture.paths("messages.send").length, 0);
});

test("offline disconnect pauses both windows, guards pending requests, and retries only on click", async () => {
  const fixture = browser();
  const first = await connect(fixture);
  await approve(first);
  const second = await fixture.panel(2);
  await eventually(() => !second.send.disabled);
  await second["attach-approved"].onclick();
  const old = (await fixture.message({ type: "state" })).value;
  let enterRequest, cancelRequest;
  const entered = new Promise((resolve) => {
    enterRequest = resolve;
  });
  fixture.handle = ({ path }, signal) => {
    if (path === "op/agents.list") {
      enterRequest();
      return new Promise((_, reject) => {
        cancelRequest = () => reject(new Error("cancelled"));
        signal.addEventListener("abort", cancelRequest, { once: true });
      });
    }
    if (path === "op/devices.sign_out") throw new Error("offline");
  };
  const oldRequest = fixture.message({
    type: "call",
    expected: old.paired,
    op: "agents.list",
    input: {},
  });
  await entered;
  await first.leave.onclick();
  assert.equal((await oldRequest).key, "paused");
  assert.ok(cancelRequest);
  await eventually(() => !second.disconnect.hidden);
  assert.equal(second.main.hidden, true);
  assert.equal(second.excerpt.value, "");
  assert.equal(first.join.hidden, true);
  assert.equal(first.retry.hidden, false);
  assert.match(first.notice.textContent, /could not confirm/);
  assert.deepEqual(fixture.local.pendingDisconnect, {
    port: 4680,
    device: old.paired.device,
  });
  assert.doesNotMatch(
    JSON.stringify(fixture.local),
    /fixture-bearer|example.test/,
  );
  assert.equal(fixture.session.pageTextSites, undefined);
  assert.equal(
    (
      await fixture.message({
        type: "pair",
        port: 4680,
        code: "fixture-code",
        recovered: true,
      })
    ).key,
    "paused",
  );
  assert.equal(
    (
      await fixture.message({
        type: "call",
        expected: old.paired,
        op: "messages.send",
        input: { text: "Stale window" },
      })
    ).key,
    "paused",
  );
  const reopened = await fixture.panel();
  assert.equal(reopened.join.hidden, true);
  assert.equal(fixture.paths("devices.sign_out").length, 1);
  fixture.handle = ({ path }) =>
    path === "op/devices.sign_out" ? rejected(403, "denied") : undefined;
  await reopened.retry.onclick();
  assert.equal(reopened.disconnect.hidden, false);
  fixture.handle = ({ path }) =>
    path === "op/devices.sign_out" ? rejected(401, "auth_required") : undefined;
  await reopened.retry.onclick();
  await eventually(() => !reopened.join.hidden && reopened.disconnect.hidden);
  assert.equal(fixture.local.pendingDisconnect, undefined);
  assert.equal(fixture.session.paired, undefined);
  assert.equal(fixture.paths("devices.sign_out").length, 3);
  assert.ok(
    fixture
      .paths("devices.sign_out")
      .every(
        (request) =>
          request.port === 4680 &&
          request.headers.Authorization === "Bearer fixture-bearer-0",
      ),
  );
});

test("Chrome restart keeps sharing paused until desktop revocation is confirmed and a fresh code succeeds", async () => {
  const fixture = browser();
  const panel = await connect(fixture);
  await approve(panel);
  const old = (await fixture.message({ type: "state" })).value.paired;
  fixture.handle = ({ path }) => {
    if (path === "op/devices.sign_out") throw new Error("offline");
  };
  await panel.leave.onclick();
  fixture.restart();
  const recovered = await fixture.panel(1, "hi");
  assert.equal(recovered.lang, "hi");
  assert.equal(recovered.main.hidden, true);
  assert.equal(recovered.disconnect.hidden, false);
  assert.equal(recovered.retry.hidden, true);
  assert.equal(recovered.revocation.hidden, false);
  assert.equal(recovered.port.readOnly, true);
  await fixture.pair(recovered);
  assert.equal(
    fixture.requests.filter((request) => request.path === "pair").length,
    1,
  );
  recovered.revoked.checked = true;
  recovered.port.value = "4681";
  await fixture.pair(recovered);
  assert.equal(
    fixture.requests.filter((request) => request.path === "pair").length,
    1,
  );
  recovered.port.value = "4680";
  await fixture.pair(recovered, "fixture-code");
  assert.ok(fixture.local.pendingDisconnect);
  assert.equal(recovered.main.hidden, true);
  await fixture.pair(recovered, "replacement-code");
  await eventually(
    () =>
      recovered.workspace.textContent === work.name && !recovered.send.disabled,
  );
  assert.equal(recovered.disconnect.hidden, true);
  assert.equal(recovered["empty-sites"].hidden, false);
  assert.notEqual(fixture.session.paired.device, old.device);
  assert.equal(fixture.local.pendingDisconnect, undefined);
  assert.equal(fixture.paths("devices.sign_out").length, 1);
  assert.equal(
    (await fixture.message({ type: "retry", expected: old })).key,
    "paused",
  );
  assert.equal(
    (
      await fixture.message({
        type: "call",
        expected: old,
        op: "agents.list",
        input: {},
      })
    ).key,
    "lost",
  );
  assert.equal(recovered.main.hidden, false);
});

test("a lost send response consumes the review and does not replay page text", async () => {
  const fixture = browser();
  const panel = await connect(fixture);
  await approve(panel);
  await panel["attach-approved"].onclick();
  fixture.handle = ({ path }) => {
    if (path === "op/messages.send") throw new Error("response lost");
  };
  await send(panel, "Question with excerpt");
  assert.match(panel.notice.textContent, /Check the chat before sending again/);
  assert.equal(panel.clip.hidden, true);
  assert.equal(panel.excerpt.value, "");
  assert.equal(fixture.paths("messages.send").length, 1);
  fixture.handle = null;
  await send(panel, "Follow-up");
  assert.equal(fixture.paths("messages.send")[1].input.page_excerpt, undefined);
  await panel["attach-approved"].onclick();
  await send(panel, "Fresh review");
  assert.equal(
    fixture.paths("messages.send")[2].input.page_excerpt,
    "docs.example.test\nFixture visible text",
  );
});

test("an unverifiable pairing cannot even read a local excerpt", async () => {
  const fixture = browser();
  const panel = await connect(fixture);
  fixture.handle = ({ path }) => {
    if (path === "op/workspaces.list") throw new Error("offline");
  };
  await panel.attach.onclick();
  assert.equal(panel.clip.hidden, true);
  assert.match(panel.notice.textContent, /Cannot reach Chausar/);
  assert.equal(fixture.scripts.length, 0);
  fixture.handle = ({ path }) =>
    path === "op/workspaces.list" ? rejected(401, "auth_required") : undefined;
  await panel.attach.onclick();
  await eventually(() => !panel.join.hidden);
  assert.equal(fixture.scripts.length, 0);
  assert.equal(fixture.session.paired, undefined);
});

test("confirmed sign-out clears the marker and duplicate clicks issue one request", async () => {
  const fixture = browser();
  const first = await connect(fixture);
  const second = await fixture.panel(2);
  let arrived, finish;
  const started = new Promise((resolve) => {
    arrived = resolve;
  });
  fixture.handle = ({ path }) => {
    if (path === "op/devices.sign_out") {
      arrived();
      return new Promise((resolve) => {
        finish = resolve;
      });
    }
  };
  const disconnect = first.leave.onclick();
  await started;
  await eventually(() => !second.disconnect.hidden && !second.retry.hidden);
  const retry = second.retry.onclick();
  await eventually(() => second.retry.disabled);
  finish(ok({ ok: true, closed: 0 }));
  await Promise.all([disconnect, retry]);
  assert.equal(fixture.paths("devices.sign_out").length, 1);
  assert.equal(fixture.local.pendingDisconnect, undefined);
  assert.equal(fixture.session.paired, undefined);
  assert.equal(first.join.hidden, false);
  assert.equal(second.join.hidden, false);
});
