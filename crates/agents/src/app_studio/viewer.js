// Fixed, hash-pinned controls. The document supplies plain values, never DOM names or handlers.
(() => {
  "use strict";
  const root = document.querySelector("main");
  const app = JSON.parse(document.getElementById("data").textContent);
  const words = (en, hi) => navigator.language.startsWith("hi") ? hi : en;
  document.documentElement.lang = words("en", "hi");
  document.title = app.title;
  let state = structuredClone(app.initialState);
  const refresh = [];
  function element(parent, name, text) {
    const node = document.createElement(name);
    if (text !== undefined) node.textContent = text;
    parent.append(node);
    return node;
  }
  function button(parent, label, run, name) {
    const b = element(parent, "button", label);
    b.type = "button";
    if (name) b.setAttribute("aria-label", name);
    b.addEventListener("click", run);
    return b;
  }
  function update() {
    for (const render of refresh) render();
  }
  function reset() {
    state = structuredClone(app.initialState);
    update();
  }
  function metric(b, v) {
    const list = Array.isArray(v) ? v : [];
    let result = Array.isArray(v) ? v.length : String(v);
    const quantity = typeof v === "number" ? v : 0;
    switch (b.aggregation) {
      case "list_open": result = list.filter(item => !item.done).length; break;
      case "list_done": result = list.filter(item => item.done).length; break;
      case "list_total": result = list.length; break;
      case "multiply": result = Math.round(quantity * (state[b.factorKey] ?? 1)); break;
      case "quote_total": {
        const subtotal = quantity * (state[b.factorKey] ?? 0) + (state[b.rushKey] ? b.rushBonus ?? 0 : 0);
        const discount = state[b.discountKey];
        result = Math.max(0, Math.round(subtotal * (discount === "repeat" ? 0.9 : discount === "bulk" ? 0.85 : 1)));
        break;
      }
    }
    return (b.prefix ?? "") + result + (b.suffix ?? "");
  }
  function change(key, value) {
    const control = app.blocks.find(b => b.type === "counter" && b.stateKey === key);
    if (control) {
      value = Math.min(control.max ?? Number.MAX_VALUE, Math.max(control.min ?? -Number.MAX_VALUE, value));
    }
    state[key] = value;
    update();
  }
  function checklist(section, b) {
    const list = element(section, "div");
    const empty = element(section, "p", b.emptyText || words("No items yet.", "अभी कोई आइटम नहीं है।"));
    const rows = new Map();
    return () => {
      const filter = state[b.filterKey];
      const visible = state[b.stateKey].filter(item => filter === "open" ? !item.done : filter === "done" ? item.done : true);
      empty.hidden = visible.length > 0;
      for (const [item, row] of rows) {
        if (!visible.includes(item)) {
          if (row.contains(document.activeElement)) section.focus();
          row.remove();
          rows.delete(item);
        }
      }
      visible.forEach((item, index) => {
        if (!rows.has(item)) {
          const row = document.createElement("label");
          const input = element(row, "input");
          input.type = "checkbox";
          input.onchange = () => { item.done = input.checked; update(); };
          element(row, "span", item.label);
          list.insertBefore(row, list.children[index] ?? null);
          rows.set(item, row);
        }
        rows.get(item).firstChild.checked = item.done;
      });
    };
  }
  element(root, "p", words("Shared app · Changes stay in this tab. Never enter passwords.", "साझा ऐप · बदलाव इसी टैब तक सीमित हैं। पासवर्ड न डालें।"));
  element(root, "h1", app.title);
  if (app.subtitle) element(root, "p", app.subtitle);
  button(root, words("Start over", "फिर शुरू करें"), reset);
  for (const b of app.blocks) {
    const section = element(root, "section");
    const key = b.stateKey;
    const label = b.label;
    switch (b.type) {
      case "metric": {
        element(section, "h2", label);
        const output = element(section, "output");
        refresh.push(() => { output.textContent = metric(b, state[key]); });
        break;
      }
      case "counter": {
        element(section, "h2", label);
        const step = b.step ?? 1;
        const minus = button(section, "−", () => change(key, state[key] - step), words("Decrease ", "घटाएँ ") + label);
        const output = element(section, "output");
        output.setAttribute("aria-label", label);
        const plus = button(section, "+", () => change(key, state[key] + step), words("Increase ", "बढ़ाएँ ") + label);
        refresh.push(() => {
          output.textContent = state[key];
          minus.disabled = state[key] <= b.min;
          plus.disabled = state[key] >= b.max;
        });
        break;
      }
      case "toggle": {
        const row = element(section, "label");
        const input = element(row, "input");
        input.type = "checkbox";
        element(row, "span", label);
        if (b.hint) element(section, "p", b.hint);
        input.onchange = () => change(key, input.checked);
        refresh.push(() => { input.checked = state[key]; });
        break;
      }
      case "choice": {
        const row = element(section, "label", label);
        const select = element(row, "select");
        for (const o of b.options) element(select, "option", o.label).value = o.value;
        select.onchange = () => change(key, select.value);
        refresh.push(() => { select.value = state[key]; });
        break;
      }
      case "text_input": {
        const row = element(section, "label", label);
        const input = element(row, "input");
        input.autocomplete = "off";
        input.spellcheck = false;
        input.placeholder = b.placeholder || "";
        input.maxLength = 200;
        input.oninput = () => change(key, input.value);
        refresh.push(() => { if (input.value !== state[key]) input.value = state[key]; });
        if (!b.addToListKey) break;
        const full = element(section, "p", words("List full. Clear finished items first.", "सूची भर गई है। पहले पूरे हुए आइटम हटाएँ।"));
        const add = button(section, b.addLabel || words("Add", "जोड़ें"), () => {
          const items = state[b.addToListKey];
          if (items.length >= 100 || !input.value.trim()) return;
          items.push({label: input.value.trim(), done: false});
          change(key, "");
          input.focus();
        });
        input.onkeydown = e => { if (e.key === "Enter" && !e.isComposing) add.click(); };
        refresh.push(() => {
          full.hidden = state[b.addToListKey].length < 100;
          add.disabled = !full.hidden || !input.value.trim();
        });
        break;
      }
      case "checklist":
        section.tabIndex = -1;
        section.setAttribute("aria-label", label);
        element(section, "h2", label);
        refresh.push(checklist(section, b));
        break;
      case "action_button":
        button(section, label, () => {
          switch (b.action) {
            case "reset_state": reset(); break;
            case "clear_done": change(key, state[key].filter(item => !item.done)); break;
            case "increment": change(key, state[key] + (b.delta ?? 1)); break;
            case "set_state": change(key, b.value); break;
          }
        });
        break;
      case "note": {
        if (label) element(section, "h2", label);
        const note = element(section, "p");
        refresh.push(() => {
          note.textContent = b.text.replace(/\{\{(f\d+)\}\}/g, (_, field) => {
            const v = state[field];
            if (Array.isArray(v)) return v.length;
            if (typeof v === "boolean") return v ? words("Yes", "हाँ") : words("No", "नहीं");
            const choice = app.blocks.find(c => c.type === "choice" && c.stateKey === field);
            return choice?.options.find(o => o.value === v)?.label ?? v;
          });
        });
        break;
      }
    }
  }
  update();
})();
