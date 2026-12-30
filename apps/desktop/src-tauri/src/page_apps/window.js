// This script runs only in the native page shell. The rendered report has an empty sandbox.
const words = {
  en: {
    refresh: "Refresh", page: "Dashboard page", loading: "Opening your page…",
    unavailable: "This page is unavailable. If the page or account changed, review the launcher in the dashboard.",
    failed: "That action could not be completed.", permissions: "Page permissions",
    group: (agent, chat) => `Everyone in the group chat “${chat}” may see your question and ${agent}’s answer.`,
    direct: (agent, chat) => `${agent} will answer in the private chat “${chat}”.`,
    ask: "Ask Chausar’s AI. It receives your question and the page title.",
    notify: "Show a desktop notification when an answer is ready.",
    allowAsk: "Allow AI questions", allowNotify: "Allow notifications",
    later: "Not now", question: "Ask about this page", send: "Ask",
    pending: "Waiting for an answer…", noAnswer: "No answer was returned.",
    waiting: "The question is waiting. Check the run in Chausar for details.",
    records: "Open the dashboard in Chausar to see its live record tables.",
  },
  hi: {
    refresh: "रीफ़्रेश करें", page: "डैशबोर्ड का पेज", loading: "आपका पेज खुल रहा है…",
    unavailable: "यह पेज उपलब्ध नहीं है। अगर पेज या खाता बदल गया है, तो डैशबोर्ड में शॉर्टकट की समीक्षा करें।",
    failed: "यह काम पूरा नहीं हो सका।", permissions: "पेज की अनुमतियाँ",
    group: (agent, chat) => `ग्रुप चैट “${chat}” में सभी लोग आपका सवाल और ${agent} का जवाब देख सकते हैं।`,
    direct: (agent, chat) => `${agent} निजी चैट “${chat}” में जवाब देगा।`,
    ask: "Chausar के AI से पूछें। उसे आपका सवाल और पेज का शीर्षक मिलेगा।",
    notify: "जवाब तैयार होने पर डेस्कटॉप सूचना दिखाएँ।",
    allowAsk: "AI से सवाल पूछने दें", allowNotify: "सूचनाएँ दिखाने दें",
    later: "अभी नहीं", question: "इस पेज के बारे में पूछें", send: "पूछें",
    pending: "जवाब का इंतज़ार है…", noAnswer: "कोई जवाब नहीं मिला।",
    waiting: "सवाल अभी इंतज़ार में है। जानकारी के लिए Chausar में उसका रन देखें।",
    records: "लाइव रिकॉर्ड टेबल देखने के लिए Chausar में डैशबोर्ड खोलें।",
  },
};

const el = (id) => document.getElementById(id);
const text = (id, value) => { el(id).textContent = value; };
let locale = navigator.language.startsWith("hi") ? "hi" : "en";
let available = false;
let busy = false;
let shownAnswer = "";
let error = "";
let attempt;

function refreshLabels() {
  const t = words[locale];
  document.documentElement.lang = locale;
  text("refresh", t.refresh);
  text("permission-title", t.permissions);
  text("question-label", t.question);
  text("send", t.send);
  el("page").title = t.page;
}

function showPermission(ability, state) {
  const row = el(ability + "-permission");
  row.hidden = state !== "undecided";
  if (row.hidden) return;
  const t = words[locale];
  if (row.dataset.locale === locale) return;
  row.dataset.locale = locale;
  const description = document.createElement("p");
  description.textContent = t[ability];
  const allow = document.createElement("button");
  allow.type = "button";
  allow.textContent = ability === "ask" ? t.allowAsk : t.allowNotify;
  allow.onclick = (e) => { if (e.isTrusted) void request({ kind: "decide", ability, allow: true }); };
  const later = document.createElement("button");
  later.type = "button";
  later.textContent = t.later;
  later.setAttribute("aria-label", t.later + " · " + t[ability]);
  later.onclick = (e) => { if (e.isTrusted) void request({ kind: "decide", ability, allow: false }); };
  row.replaceChildren(description, allow, later);
}

function show(result) {
  if (!result || typeof result.title !== "string") throw "unavailable";
  locale = result.hindi ? "hi" : "en";
  refreshLabels();
  const t = words[locale];
  text("title", result.title);
  if (typeof result.html === "string") {
    el("page").srcdoc = result.html;
    available = true;
  }
  const audience = result.audience;
  const showChat = audience && (result.ask === "undecided" || result.ask === "allowed");
  text("audience", showChat ? (audience.group ? t.group : t.direct)(audience.agent, audience.chat) : "");
  el("audience").hidden = !showChat;
  showPermission("ask", result.ask);
  showPermission("notify", result.notify);
  el("permissions").hidden = result.ask !== "undecided" && result.notify !== "undecided";
  el("ask").hidden = result.ask !== "allowed";
  el("people").hidden = !available;
  el("page").hidden = !available;
  el("question").disabled = result.pending;
  el("send").disabled = result.pending;
  if (result.ask !== "allowed") shownAnswer = "";
  else if (result.answer) shownAnswer = result.answer.failed ? t.failed : (result.answer.text || t.noAnswer);
  text("answer", result.waiting ? t.waiting : result.pending ? t.pending : shownAnswer);
  text("records", t.records);
  el("records").hidden = !available || !result.recordsOmitted;
  el("answer").hidden = !result.pending && !shownAnswer;
  text("status", error ? t[error] : "");
}

function clear() {
  available = false;
  shownAnswer = "";
  text("title", "Chausar");
  text("audience", "");
  text("answer", "");
  el("question").value = "";
  attempt = undefined;
  el("page").removeAttribute("srcdoc");
  el("page").hidden = true;
  el("people").hidden = true;
  el("records").hidden = true;
  text("status", words[locale].unavailable);
}

async function request(input) {
  if (busy) return;
  busy = true;
  el("refresh").disabled = true;
  try {
    const result = await window.__TAURI__.core.invoke("desktop_page_window", { request: input });
    if (input.kind === "ask") {
      el("question").value = "";
      shownAnswer = "";
      attempt = undefined;
    }
    if (input.kind !== "status") error = "";
    show(result);
  } catch (e) {
    if (e === "failed" && available) {
      error = "failed";
      text("status", words[locale].failed);
    } else {
      clear();
    }
  } finally {
    busy = false;
    el("refresh").disabled = false;
  }
}

el("refresh").onclick = () => void request({ kind: "view" });
el("ask").onsubmit = (event) => {
  event.preventDefault();
  const question = el("question").value.trim();
  if (!event.isTrusted || !question || busy) return;
  if (attempt?.question !== question) {
    const bytes = crypto.getRandomValues(new Uint8Array(16));
    const request_id = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
    attempt = { kind: "ask", question, request_id };
  }
  void request(attempt);
};
window.addEventListener("focus", () => {
  if (available) void request({ kind: "status" });
});
setInterval(() => {
  if (available) void request({ kind: "status" });
}, 4000);
refreshLabels();
text("status", words[locale].loading);
void request({ kind: "view" });
