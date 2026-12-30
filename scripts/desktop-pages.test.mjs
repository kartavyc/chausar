import assert from "node:assert/strict";
import { webcrypto } from "node:crypto";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const root = new URL(
  "../apps/desktop/src-tauri/src/page_apps/",
  import.meta.url,
);
const read = (name) => readFileSync(new URL(name, root), "utf8");

function windowFixture(initial) {
  const map = new Map();
  const element = () => ({
    dataset: {},
    value: "",
    textContent: "",
    attributes: {},
    children: [],
    setAttribute(name, value) {
      this.attributes[name] = value;
    },
    removeAttribute(name) {
      delete this[name];
    },
    replaceChildren(...children) {
      this.children = children;
    },
  });
  const el = (id) => {
    if (!map.has(id)) map.set(id, element());
    return map.get(id);
  };
  const calls = [];
  const replies = [];
  let tick;
  const document = {
    documentElement: {},
    getElementById: el,
    createElement: element,
  };
  const context = {
    crypto: webcrypto,
    document,
    navigator: { language: "en" },
    setInterval(fn) {
      tick = fn;
    },
    window: {
      addEventListener() {},
      __TAURI__: {
        core: {
          invoke(command, { request }) {
            const cloned = JSON.parse(JSON.stringify(request));
            calls.push({ command, request: cloned });
            return Promise.resolve().then(() => {
              const reply = replies.shift();
              if (typeof reply === "string") throw reply;
              return reply;
            });
          },
        },
      },
    },
  };
  const state = {
    title: "<untrusted title>",
    html: "<p>Page only</p>",
    ask: "undecided",
    notify: "undecided",
  };
  replies.push({ ...state, ...initial });
  runInNewContext(read("window.js"), context);
  return { el, state, document, calls, replies, tick: () => tick() };
}

const settle = () => new Promise((resolve) => setImmediate(resolve));

test("a fresh window shows an inert page and independent, trusted permission decisions", async () => {
  assert.match(
    read("window.html"),
    /<iframe[^>]+sandbox=""[^>]+referrerpolicy="no-referrer"/,
  );
  const { el, state, document, calls, replies } = windowFixture();
  await settle();
  assert.equal(el("page").srcdoc, state.html);
  assert.equal(el("title").textContent, "<untrusted title>");
  assert.equal(el("ask").hidden, true);
  assert.equal(el("notify-permission").hidden, false);

  el("ask-permission").children[1].onclick({ isTrusted: false });
  assert.deepEqual(
    calls.map((entry) => entry.request),
    [{ kind: "view" }],
  );

  replies.push({ ...state, hindi: true, html: null, ask: "deferred" });
  el("ask-permission").children[2].onclick({ isTrusted: true });
  await settle();
  assert.deepEqual(calls.at(-1).request, {
    kind: "decide",
    ability: "ask",
    allow: false,
  });
  assert.equal(document.documentElement.lang, "hi");
  assert.equal(el("ask-permission").hidden, true);
  assert.equal(el("notify-permission").hidden, false);

  replies.push({
    ...state,
    hindi: true,
    html: null,
    notify: "allowed",
    ask: "deferred",
  });
  el("notify-permission").children[1].onclick({ isTrusted: true });
  await settle();
  assert.deepEqual(calls.at(-1).request, {
    kind: "decide",
    ability: "notify",
    allow: true,
  });
  assert.equal(el("ask").hidden, true);
  assert.ok(calls.every((entry) => entry.command === "desktop_page_window"));
});

test("a refused recheck clears the document, answer, title and ability controls", async () => {
  const { el, replies, state, tick } = windowFixture();
  await settle();
  replies.push({
    ...state,
    html: null,
    ask: "allowed",
    answer: { text: "Earlier answer" },
  });
  tick();
  await settle();
  assert.equal(el("answer").textContent, "Earlier answer");

  replies.push("unavailable");
  tick();
  await settle();
  assert.equal(el("page").srcdoc, undefined);
  assert.equal(el("page").hidden, true);
  assert.equal(el("people").hidden, true);
  assert.equal(el("title").textContent, "Chausar");
  assert.equal(el("answer").textContent, "");
});

test("an uncertain question can be retried under the same request ID", async () => {
  const { el, calls, replies, state, tick } = windowFixture();
  await settle();
  replies.push({ ...state, html: null, ask: "allowed" });
  tick();
  await settle();

  const submit = () =>
    el("ask").onsubmit({ isTrusted: true, preventDefault() {} });
  el("question").value = "What changed?";
  replies.push("failed");
  submit();
  await settle();
  const first = calls.at(-1).request;
  assert.match(first.request_id, /^[0-9a-f]{32}$/);

  replies.push({ ...state, html: null, ask: "allowed", pending: true });
  submit();
  await settle();
  assert.deepEqual(calls.at(-1).request, first);
  assert.equal(el("question").value, "");
  assert.equal(el("question").disabled, true);
});

test("a reopened window follows its existing question without asking again", async () => {
  const { el, calls, replies, state, tick } = windowFixture({
    ask: "allowed",
    notify: "allowed",
    pending: true,
  });
  await settle();
  assert.equal(el("question").disabled, true);
  assert.equal(el("answer").textContent, "Waiting for an answer…");
  replies.push({ ...state, ask: "allowed", notify: "allowed", answer: { text: "Recovered answer" } });
  tick();
  await settle();
  assert.equal(el("answer").textContent, "Recovered answer");
  assert.deepEqual(calls.map(({ request }) => request.kind), ["view", "status"]);

  replies.push(state);
  tick();
  await settle();
  assert.equal(el("answer").textContent, "");
  assert.equal(el("answer").hidden, true);
});

test("reviewed refusals stay quiet on reopen and a chat audience is text only", async () => {
  const refused = windowFixture({ ask: "denied", notify: "denied" });
  await settle();
  assert.equal(refused.el("permissions").hidden, true);
  assert.equal(refused.el("ask").hidden, true);
  assert.equal(refused.el("ask-permission").children.length, 0);
  assert.equal(refused.el("notify-permission").children.length, 0);
  assert.deepEqual(refused.calls.map(({ request }) => request.kind), ["view"]);

  const { el, replies, tick } = windowFixture({
    hindi: true, ask: "allowed", notify: "denied",
    audience: { agent: "Ira", group: true, chat: "<script>Orders</script>" },
  });
  await settle();
  assert.match(el("audience").textContent, /सभी लोग/);
  assert.match(el("audience").textContent, /<script>Orders<\/script>/);
  assert.equal(el("audience").children.length, 0);
  replies.push("unavailable");
  tick();
  await settle();
  assert.equal(el("audience").textContent, "");
  assert.equal(el("page").srcdoc, undefined);
});
