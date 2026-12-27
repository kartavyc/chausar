(() => {
  "use strict";

  // A preview or a saved copy cannot load or change private reader state.
  if (!/^\/p\/[^/]+$/.test(location.pathname)) return;

  const words = {
    en: {
      title: "Your private notes and checkmarks",
      private:
        "Only you can see these. They sync on devices connected as the same reader.",
      connect: "Connect this browser to Chausar",
      page: "Page",
      overview: "Dashboard overview",
      check: "Mark as checked",
      note: "Private note",
      save: "Save note",
      retry: "Try again",
      loading: "Loading your notes and checkmarks…",
      saving: "Saving…",
      saved: "Saved",
      offline: "Could not sync. Your unsaved changes are still here.",
      gone: "This shared link is no longer available.",
      secure:
        "Open this link over HTTPS or on the computer hosting Chausar to use your private notes.",
      conflict: "This changed on another device. Here is the saved value.",
      useOther: "Use saved value",
      keep: "Keep my edit",
      checked: "Checked",
      unchecked: "Unchecked",
      empty: "Empty note",
    },
    hi: {
      title: "आपके निजी नोट और सही के निशान",
      private:
        "इन्हें सिर्फ़ आप देख सकते हैं। ये उन डिवाइस पर सिंक होते हैं जो उसी पाठक के रूप में जुड़े हैं।",
      connect: "इस ब्राउज़र को चौसर से जोड़ें",
      page: "पेज",
      overview: "डैशबोर्ड का अवलोकन",
      check: "सही का निशान लगाएँ",
      note: "निजी नोट",
      save: "नोट सहेजें",
      retry: "फिर कोशिश करें",
      loading: "आपके नोट और सही के निशान लोड हो रहे हैं…",
      saving: "सहेज रहे हैं…",
      saved: "सहेज दिया",
      offline: "सिंक नहीं हो पाया। आपके बिना सहेजे बदलाव यहाँ मौजूद हैं।",
      gone: "यह साझा लिंक अब उपलब्ध नहीं है।",
      secure:
        "अपने निजी नोट देखने के लिए इस लिंक को HTTPS से या चौसर चलाने वाले कंप्यूटर पर खोलें।",
      conflict: "यह किसी दूसरे डिवाइस पर बदल गया है। सहेजी गई जानकारी नीचे है।",
      useOther: "सहेजी गई जानकारी रखें",
      keep: "मेरा बदलाव रखें",
      checked: "सही का निशान लगा है",
      unchecked: "सही का निशान नहीं लगा है",
      empty: "खाली नोट",
    },
  };

  function stored(key) {
    try {
      return JSON.parse(localStorage.getItem(key) ?? "null");
    } catch {
      return null;
    }
  }

  const find = (name) => document.getElementById("reader-" + name);
  const panel = document.getElementById("reader-state");
  const select = find("page");
  const note = find("note");
  const check = find("check");
  const token = location.pathname.split("/").pop();
  const proof = panel.dataset.proof || null;
  panel.removeAttribute("data-proof");

  const pages = new Map();
  let credential;
  let binding;
  let request;
  let writing = false;
  let epoch = 0;
  let unavailable = false;

  function copy() {
    const language =
      stored("chausar.prefs")?.language ?? navigator.language.split("-")[0];
    panel.lang = language === "hi" ? "hi" : "en";
    return words[panel.lang];
  }

  function translate() {
    const text = copy();
    for (const node of panel.querySelectorAll("[data-word]"))
      node.textContent = text[node.dataset.word];
  }

  function connectedToken() {
    const servers = stored("chausar.servers")?.servers;
    if (!Array.isArray(servers)) return undefined;
    const current = servers.find((entry) => entry?.url === location.origin);
    return typeof current?.token === "string" ? current.token : undefined;
  }

  function clear() {
    epoch++;
    request?.abort();
    request = undefined;
    writing = false;
    pages.clear();
    binding = undefined;
    note.value = "";
    check.checked = false;
    find("other").textContent = "";
  }

  function getPage() {
    let page = pages.get(select.value);
    if (!page) {
      page = {};
      pages.set(select.value, page);
    }
    return page;
  }

  function paint() {
    const text = copy();
    const page = getPage();
    const loaded = Boolean(page.state);
    find("connect").hidden =
      !isSecureContext || unavailable || (Boolean(credential) && !page.signIn);
    find("fields").hidden = unavailable || !loaded;
    find("page-label").hidden = select.options.length <= 1;
    select.hidden = select.options.length <= 1;
    select.disabled = Boolean(page.saving);
    find("edit").disabled = Boolean(
      page.saving || page.conflict || page.retryCheck,
    );
    find("save").disabled = page.draft === undefined;
    find("retry").hidden = !page.retry;
    find("conflict").hidden = !page.conflict;
    if (loaded) {
      const next = page.draft ?? page.state.note;
      if (note.value !== next) note.value = next;
      const checkEdit = page.conflict ?? page.saving ?? page.retryCheck;
      check.checked =
        checkEdit?.field === "check" ? checkEdit.checked : page.state.checked;
    }
    if (page.conflict?.field === "note") {
      find("other").textContent = page.state.note || text.empty;
    } else if (page.conflict) {
      find("other").textContent = page.state.checked
        ? text.checked
        : text.unchecked;
    } else {
      find("other").textContent = "";
    }
    const message = unavailable
      ? "gone"
      : !isSecureContext
        ? "secure"
        : page.message;
    find("status").textContent = message ? text[message] : "";
  }

  function updateCredential() {
    const next = isSecureContext ? connectedToken() : undefined;
    if (next !== credential) {
      clear();
      credential = next;
    }
  }

  async function sync(change) {
    updateCredential();
    const page = getPage();
    if (
      (request && (!change || writing)) ||
      unavailable ||
      !credential ||
      (change && (!page.state || !binding))
    ) {
      paint();
      return;
    }

    request?.abort();
    const currentEpoch = epoch;
    const selected = select.value;
    const share = { token, proof, page: selected };
    const controller = new AbortController();
    const timeout = window.setTimeout(() => controller.abort(), 6000);
    request = controller;
    writing = Boolean(change);
    const name = change ? "reader_save" : "reader_state";
    if (change) {
      page.saving = change;
      page.message = "saving";
      page.retry = false;
      page.retryCheck = undefined;
    } else if (!page.state && !page.retry) {
      page.message = "loading";
    }
    paint();

    try {
      const response = await fetch("/api/op/dashboards." + name, {
        method: "POST",
        headers: {
          "content-type": "application/json",
          authorization: "Bearer " + credential,
        },
        body: JSON.stringify(change ? { share, binding, change } : share),
        cache: "no-store",
        credentials: "omit",
        redirect: "error",
        signal: controller.signal,
      });
      if (currentEpoch !== epoch || request !== controller) return;
      if (
        response.status === 404 ||
        response.status === 403 ||
        response.status === 401
      ) {
        clear();
        unavailable = response.status === 404;
        if (!unavailable) getPage().signIn = true;
        return;
      }
      if (!response.ok) throw new Error("Reader state request failed");
      const { ok } = await response.json();
      if (currentEpoch !== epoch || request !== controller) return;
      if (binding && binding !== ok.binding) {
        clear();
        if (select.value !== selected) return;
      }
      binding = ok.binding;
      const loaded = pages.get(selected) ?? {};
      pages.set(selected, loaded);
      loaded.state = ok.state;
      loaded.signIn = false;
      loaded.message = loaded.retryCheck
        ? "offline"
        : change && !ok.conflict
          ? "saved"
          : undefined;
      if (loaded.retryCheck?.checked === loaded.state.checked) {
        loaded.retryCheck = undefined;
        loaded.message = "saved";
      }
      loaded.retry = Boolean(loaded.retryCheck);
      if (change) loaded.conflict = ok.conflict ? change : undefined;
      if (loaded.draft === ok.state.note) loaded.draft = undefined;
    } catch {
      if (currentEpoch !== epoch || request !== controller) return;
      page.message = "offline";
      if (change?.field === "check") page.retryCheck = change;
      page.retry = !page.state || Boolean(page.retryCheck);
    } finally {
      window.clearTimeout(timeout);
      if (change) page.saving = undefined;
      if (request === controller) {
        request = undefined;
        writing = false;
      }
      paint();
      if (select.value !== selected && !getPage().state && !unavailable)
        void sync();
    }
  }

  note.addEventListener("input", () => {
    const page = getPage();
    if (page.draft === undefined) page.noteBase = page.state.note_revision;
    page.draft = note.value === page.state.note ? undefined : note.value;
    page.message = undefined;
    paint();
  });

  check.addEventListener("change", () => {
    const page = getPage();
    void sync({
      field: "check",
      checked: check.checked,
      revision: page.state.check_revision,
    });
  });

  find("save").addEventListener("click", () => {
    const page = getPage();
    void sync({ field: "note", note: page.draft, revision: page.noteBase });
  });

  find("retry").addEventListener(
    "click",
    () => void sync(getPage().retryCheck),
  );
  find("use-other").addEventListener("click", () => {
    const page = getPage();
    if (page.conflict.field === "note") page.draft = undefined;
    page.conflict = undefined;
    paint();
  });

  find("keep").addEventListener("click", () => {
    const page = getPage();
    const conflict = page.conflict;
    const revision =
      conflict.field === "note"
        ? page.state.note_revision
        : page.state.check_revision;
    void sync({ ...conflict, revision });
  });

  select.addEventListener("change", () => {
    paint();
    void sync();
  });
  window.addEventListener("storage", (event) => {
    if (event.key === null || event.key === "chausar.prefs") {
      translate();
      paint();
    }
    if (event.key === null || event.key === "chausar.servers") void sync();
  });
  window.addEventListener("pagehide", (event) => {
    if (event.persisted) {
      clear();
      paint();
    }
  });
  window.addEventListener("pageshow", () => void sync());
  window.addEventListener("focus", () => void sync());
  window.addEventListener("online", () => void sync());
  window.setInterval(() => {
    if (!document.hidden) void sync();
  }, 3000);

  translate();
  panel.hidden = false;
  void sync();
})();
