const { Plugin, Modal, Notice } = require("obsidian");
const { client, pairedClient, endpoint } = require("./client");
class Chat extends Modal {
  constructor(plugin, excerpt = "") {
    super(plugin.app);
    this.plugin = plugin;
    this.excerpt = excerpt;
  }
  onOpen() {
    this.closed = false;
    this.setTitle("Chausar");
    this.start().catch((e) => this.status(e.message));
  }
  onClose() {
    this.closed = true;
    clearInterval(this.timer);
    this.plugin.window = null;
    this.contentEl.empty();
  }
  status(text) {
    if (!this.closed) this.feedback?.setText(text);
  }
  async start() {
    const p = this.plugin,
      cfg = p.cfg,
      root = this.contentEl;
    root.empty();
    this.feedback = root.createEl("p", { attr: { role: "status" } });
    const token = cfg.key && p.app.secretStorage.getSecret(cfg.key);
    if (!token) {
      this.status(
        "In Chausar, pair a device as a member for this business. Enter its one-time code here.",
      );
      const port = root.createEl("input", {
        type: "number",
        value: String(cfg.port || 4680),
        attr: { "aria-label": "Local Chausar port" },
      });
      port.value = String(cfg.port || 4680);
      const remote = root.createEl("input", {
        type: "url",
        placeholder: "https://office.example.com",
        attr: {
          "aria-label": "Optional Chausar HTTPS address",
          autocomplete: "off",
        },
      });
      root.createEl("p", {
        text: "Leave the address blank for this computer. For remote access, verify your own Chausar host before entering the code. The host will receive your questions and selected text.",
      });
      remote.oninput = () => {
        port.disabled = !!remote.value.trim();
      };
      const pin = root.createEl("input", {
        type: "password",
        placeholder: "Pairing code",
        attr: { "aria-label": "Pairing code", autocomplete: "off" },
      });
      const pair = root.createEl("button", {
        text: "Pair with Chausar",
        cls: "mod-cta",
      });
      pair.onclick = async () => {
        pair.disabled = true;
        try {
          const address = remote.value.trim() || Number(port.value);
          const dest = endpoint(address);
          if (
            typeof address === "string" &&
            !window.confirm("Pair Obsidian with " + dest.origin + "?")
          )
            return;
          const r = await client(address).pair(pin.value);
          if (!r.token || !r.device_id) throw Error("Invalid pairing reply.");
          const key =
            "chausar-" + r.device_id.toLowerCase().replace(/[^a-z0-9-]/g, "-");
          p.app.secretStorage.setSecret(
            key,
            JSON.stringify({ address, token: r.token }),
          );
          p.cfg = { key, chats: {} };
          await p.saveData(p.cfg);
          if (!this.closed) await this.start();
        } catch (e) {
          this.status(e.message);
        } finally {
          pin.value = "";
          pair.disabled = false;
        }
      };
      return;
    }

    const forget = root.createEl("button", { text: "Disconnect here" });
    forget.onclick = async () => {
      clearInterval(this.timer);
      p.app.secretStorage.setSecret(cfg.key, "");
      p.cfg = {};
      await p.saveData({});
      new Notice("Remove the Obsidian device in Chausar to revoke its access.");
      this.close();
    };
    const api = pairedClient(token, cfg.port);
    const spaces = await api.spaces();
    if (this.closed) return;
    if (!spaces.length)
      return this.status("Give this device access to a workspace in Chausar.");
    const picker = (label) => {
      const row = root.createEl("label", {
        text: label + " ",
        cls: "chausar-row",
      });
      return row.createEl("select", { attr: { "aria-label": label } });
    };
    const space = picker("Business"),
      agent = picker("Agent");
    for (const w of spaces)
      space.createEl("option", { text: w.name }).value = w.id;
    const history = root.createDiv({
      cls: "chausar-history",
      attr: { role: "log" },
    });
    const reset = root.createEl("button", { text: "New chat" });
    const question = root.createEl("textarea", {
      placeholder: "Ask Chausar",
      cls: "chausar-input",
    });
    const note = root.createEl("textarea", {
      cls: "chausar-input",
      attr: { "aria-label": "Note excerpt to share" },
    });
    note.value = this.excerpt;
    note.hidden = !this.excerpt;
    if (this.excerpt)
      root.createEl("p", {
        text: "Review or remove the excerpt before sending. It goes to the chosen chat and its AI provider.",
      });
    const send = root.createEl("button", { text: "Send", cls: "mod-cta" });
    let revision = 0,
      loading = false,
      sending = false,
      last = null,
      ready = false;
    const key = () => JSON.stringify([space.value, agent.value]);
    const sync = () => {
      space.disabled = agent.disabled = reset.disabled = sending;
      send.disabled = sending || !ready;
      question.disabled = note.disabled = sending;
      forget.disabled = sending;
    };
    const refresh = async () => {
      const id = cfg.chats[key()],
        rev = revision;
      if (!id || loading || this.closed) return;
      loading = true;
      try {
        const messages = await api.history(space.value, id);
        if (rev !== revision || this.closed) return;
        const content = messages
          .map((m) => [
            m.sender.kind === "agent" ? "Agent" : "User",
            m.parts
              .filter((x) => x.type === "text")
              .map((x) => x.text)
              .join("\n"),
          ])
          .filter((x) => x[1]);
        const value = JSON.stringify(content);
        if (value === last) return;
        const bottom =
          history.scrollHeight - history.scrollTop - history.clientHeight < 32;
        last = value;
        history.empty();
        for (const [name, text] of content) {
          history.createEl("strong", { text: name });
          history.createEl("p", { text });
        }
        if (bottom) history.scrollTop = history.scrollHeight;
        this.status(content.length ? "Recent messages" : "No messages yet");
      } catch (e) {
        if (rev === revision) this.status(e.message);
      } finally {
        loading = false;
      }
    };
    function clear() {
      revision++;
      history.empty();
      last = null;
    }
    agent.onchange = () => {
      clear();
      this.status("Ask a question");
      void refresh();
    };
    space.onchange = async () => {
      clear();
      const rev = revision;
      ready = false;
      sync();
      agent.empty();
      agent.createEl("option", { text: "Chausar" }).value = "";
      try {
        const team = await api.agents(space.value);
        if (rev !== revision || this.closed) return;
        for (const a of team)
          if (!a.archived && a.state !== "archived")
            agent.createEl("option", { text: a.name }).value = a.id;
        ready = true;
        sync();
        agent.onchange();
      } catch (e) {
        this.status(e.message);
      }
    };
    reset.onclick = async () => {
      delete cfg.chats[key()];
      clear();
      this.status(
        "Next message starts a new chat. Your old one remains in Chausar.",
      );
      await p.saveData(cfg);
    };
    send.onclick = async () => {
      if (sending || !ready || !question.value.trim()) return;
      const k = key(),
        ws = space.value;
      sending = true;
      sync();
      this.status("Sending…");
      try {
        if (!cfg.chats[k]) {
          const created = await api.create(ws, agent.value);
          cfg.chats[k] = created.id;
          await p.saveData(cfg);
        }
        if (this.closed) return;
        await api.send(ws, cfg.chats[k], question.value, note.value);
        question.value = note.value = "";
        note.hidden = true;
        this.status("Sent. Waiting for the reply.");
        await refresh();
      } catch (e) {
        this.status(e.message);
      } finally {
        sending = false;
        sync();
      }
    };
    await space.onchange();
    if (!this.closed) this.timer = setInterval(refresh, 2500);
  }
}
module.exports = class Chausar extends Plugin {
  async onload() {
    this.cfg = (await this.loadData()) || {};
    const show = (text) => {
      if (this.window) return new Notice("Close the open chat first.");
      this.window = new Chat(this, text);
      this.window.open();
    };
    this.addCommand({
      id: "chat",
      name: "Open chat",
      callback: () => show(""),
    });
    this.addCommand({
      id: "selection",
      name: "Ask about selected text",
      editorCallback: (editor) => {
        const selected = editor.getSelection();
        if (selected) show(selected);
        else new Notice("Select the passage to include.");
      },
    });
    this.addCommand({
      id: "note",
      name: "Ask about this note",
      editorCallback: (editor) => show(editor.getValue()),
    });
  }
  onunload() {
    this.window?.close();
  }
};
