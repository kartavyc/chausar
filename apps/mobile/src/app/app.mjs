import { MobileSessionController } from "./session-controller.mjs";
const session = new MobileSessionController({ baseUrl: location.origin });
const incoming = document.getElementById("incoming-share");
let shared = incoming?.textContent || "";
if (incoming) {
  incoming.replaceChildren();
  incoming.remove();
  history.replaceState(null, "", "/phone/");
}
const focusCode = location.hash === "#join";
let codeHint =
  /^#code=([a-z0-9]{4}-?[a-z0-9]{4})$/i.exec(location.hash)?.[1] || "";
if (location.hash) history.replaceState(null, "", location.pathname);
let offer = null;
const root = document.getElementById("app");
let hi = navigator.language.startsWith("hi"),
  busy = false,
  notice = "",
  draft = "",
  epoch = 0;
const say = (en, hindi) => (hi ? hindi : en);
function tag(parent, type, text = "") {
  const child = document.createElement(type);
  child.textContent = text;
  parent.append(child);
  return child;
}
function button(parent, text, action, style = "") {
  const b = tag(parent, "button", text);
  b.type = action ? "button" : "submit";
  b.className = style;
  b.disabled = busy;
  if (action) b.onclick = action;
  return b;
}
function teardown() {
  epoch++;
  codeHint = "";
  offer = null;
  shared = "";
  session.disconnectLocal();
  root.replaceChildren();
  busy = false;
  draft = "";
  notice = "";
}
function hide() {
  shared = "";
  if (!session.hasSession) {
    teardown();
    return;
  }
  epoch++;
  busy = false;
  draft = "";
  notice = "";
  session.lock();
  render();
}
window.addEventListener("pagehide", teardown);
window.addEventListener("beforeunload", teardown);
window.addEventListener("pageshow", () => {
  if (!root.hasChildNodes()) render();
});
document.addEventListener("visibilitychange", () => {
  if (document.hidden) hide();
  else if (!root.hasChildNodes()) render();
});
async function perform(task, message) {
  if (busy) return;
  const current = epoch;
  busy = true;
  notice = "";
  for (const el of root.querySelectorAll("button, input, textarea"))
    if (el.id !== "hide") el.disabled = true;
  try {
    await task();
  } catch {
    if (epoch === current)
      notice =
        message ||
        say(
          "Could not refresh. Check the connection and try again.",
          "जानकारी नहीं मिली। कनेक्शन जाँचकर फिर कोशिश करें।",
        );
  } finally {
    if (epoch === current) {
      busy = false;
      render();
    }
  }
}
function lockForm(setting) {
  const form = tag(root, "form");
  const field = tag(
    tag(form, "label", say("Session passphrase", "इस सत्र का पासफ़्रेज़")),
    "input",
  );
  field.type = "password";
  field.autocomplete = "off";
  field.required = true;
  field.minLength = 12;
  field.maxLength = 256;
  tag(
    form,
    "p",
    say(
      "Use 12 or more characters. If you forget it, reload and ask the owner to remove this device and send a fresh code.",
      "कम से कम 12 अक्षर रखें। भूलने पर पेज दोबारा लोड करें और मालिक से यह डिवाइस हटाकर नया कोड भेजने को कहें।",
    ),
  );
  button(
    form,
    setting ? say("Set and lock", "तय करके लॉक करें") : say("Unlock", "लॉक खोलें"),
    null,
    "primary",
  );
  form.onsubmit = (e) => {
    e.preventDefault();
    const phrase = field.value;
    field.value = "";
    perform(
      async () => {
        if (setting) {
          await session.protect(phrase);
          hide();
        } else {
          await session.unlock(phrase);
          await session.syncWorkspaces();
        }
      },
      say(
        "Check the passphrase and connection, then try again.",
        "पासफ़्रेज़ और कनेक्शन जाँचकर फिर कोशिश करें।",
      ),
    );
  };
  if (setting) button(form, say("Cancel", "रद्द करें"), render);
}
function render() {
  document.documentElement.lang = hi ? "hi" : "en";
  root.replaceChildren();
  const head = tag(root, "header");
  const logo = tag(head, "img");
  logo.width = 26;
  logo.height = 26;
  logo.src = "./icon.svg";
  logo.alt = "";
  tag(head, "strong", "Chausar");
  button(head, hi ? "English" : "हिन्दी", () => {
    hi = !hi;
    render();
  });
  if (session.hasSession && !session.locked)
    button(head, say("Hide", "छिपाएँ"), hide).id = "hide";
  if (notice) tag(root, "p", notice).setAttribute("role", "alert");
  if (shared) {
    const panel = tag(root, "aside");
    tag(
      panel,
      "strong",
      say("Shared text · not sent", "साझा टेक्स्ट · भेजा नहीं गया"),
    );
    tag(
      panel,
      "p",
      say(
        "Check the source and the recipient. This text is cleared if you switch apps.",
        "स्रोत और प्राप्तकर्ता जाँचें। ऐप बदलने पर यह टेक्स्ट मिट जाएगा।",
      ),
    );
    const details = tag(panel, "details");
    tag(details, "summary", say("Review text", "टेक्स्ट जाँचें"));
    tag(details, "p", shared);
    if (session.activeConversationId) {
      button(details, say("Add to this draft", "इस ड्राफ़्ट में जोड़ें"), () => {
        draft = [draft, shared].filter(Boolean).join("\n");
        shared = "";
        render();
      });
    }
    button(panel, say("Discard text", "टेक्स्ट हटाएँ"), () => {
      shared = "";
      render();
    });
  }
  if (!session.hasSession) {
    draft = "";
    tag(root, "h1", say("Join a business", "कारोबार से जुड़ें"));
    tag(
      root,
      "p",
      say(
        "Use a one-time member code from the owner. Access on this phone lasts until you close or reload this page. Sign out to remove this device from the server.",
        "मालिक से एक बार इस्तेमाल होने वाला सदस्य कोड लें। पेज बंद करने या दोबारा लोड करने पर फिर कोड चाहिए। सर्वर से डिवाइस हटाने के लिए साइन आउट करें।",
      ),
    );
    if (offer) {
      const { review, value, deviceName } = offer;
      tag(root, "h2", say("Member access", "सदस्य की पहुँच"));
      tag(root, "strong", review.name || deviceName);
      tag(
        root,
        "p",
        review.every
          ? say(
              "All current and future workspaces",
              "अभी के और बाद में बनने वाले सभी कार्यक्षेत्र",
            )
          : review.rooms.map((room) => room.name).join(" · "),
      );
      button(
        root,
        say("Join", "जुड़ें"),
        () =>
          perform(
            async () => {
              offer = null;
              await session.pairWithCode({
                code: value,
                revision: review.revision,
                deviceName,
              });
              await session.syncWorkspaces();
            },
            say(
              "This invitation may have changed. Review again or ask the owner for a new code.",
              "यह निमंत्रण बदल गया हो सकता है। फिर जाँचें या मालिक से नया कोड लें।",
            ),
          ),
        "primary",
      );
      button(root, say("Cancel", "रद्द करें"), () => {
        offer = null;
        render();
      });
      return;
    }
    const form = tag(root, "form");
    const code = tag(
      tag(form, "label", say("Member code", "सदस्य कोड")),
      "input",
    );
    code.value = codeHint;
    code.id = "pair-code";
    code.type = "password";
    code.autocomplete = "off";
    code.required = true;
    if (focusCode) code.focus();
    const name = tag(
      tag(form, "label", say("Phone name", "फ़ोन का नाम")),
      "input",
    );
    name.value = say("Phone", "फ़ोन");
    name.required = true;
    name.maxLength = 40;
    button(form, say("Review access", "पहुँच जाँचें"), null, "primary");
    form.onsubmit = (e) => {
      e.preventDefault();
      const value = code.value.trim();
      codeHint = "";
      code.value = "";
      perform(
        async () => {
          const review = await session.preview(value);
          offer = { value, review, deviceName: name.value };
        },
        say(
          "Check the member code and connection. If this phone was added, refresh the list.",
          "सदस्य कोड और कनेक्शन जाँचें। फ़ोन जुड़ गया हो तो सूची फिर लोड करें।",
        ),
      );
    };
    return;
  }
  const signOut = () =>
    perform(
      () => session.signOutAndDisconnect(),
      say(
        "Local access ended. Ask the owner to check device access on the server.",
        "इस फ़ोन की पहुँच हट गई। मालिक से सर्वर पर डिवाइस की पहुँच जाँचने के लिए कहें।",
      ),
    );
  if (session.locked) {
    tag(root, "h1", say("Chats hidden", "चैट छिपी हैं"));
    if (session.protected) {
      lockForm(false);
      return;
    }
    tag(
      root,
      "p",
      say(
        "Anyone holding this phone can show them. Use your phone lock for privacy.",
        "फ़ोन हाथ में होने पर कोई भी चैट खोल सकता है। गोपनीयता के लिए फ़ोन लॉक करें।",
      ),
    );
    button(
      root,
      say("Show chats", "चैट दिखाएँ"),
      () =>
        perform(async () => {
          await session.unlock();
          await session.syncWorkspaces();
        }),
      "primary",
    );
    button(root, say("Sign out", "साइन आउट करें"), signOut);
    return;
  }
  const nav = tag(root, "nav");
  const workspace = session.workspaces.find(
    (w) => w.id === session.activeWorkspaceId,
  );
  const chat = session.conversations.find(
    (c) => c.id === session.activeConversationId,
  );
  if (workspace)
    button(nav, say("Businesses", "कारोबार"), () =>
      perform(async () => {
        draft = "";
        session.back();
        await session.syncWorkspaces();
      }),
    );
  if (chat)
    button(nav, say("All chats", "सभी चैट"), () =>
      perform(async () => {
        draft = "";
        await session.openWorkspace(workspace.id);
      }),
    );
  button(nav, say("Refresh", "फिर लोड करें"), () =>
    perform(async () => {
      await session.syncWorkspaces();
      if (session.activeConversationId)
        await session.openConversation(session.activeConversationId);
      else if (session.activeWorkspaceId)
        await session.openWorkspace(session.activeWorkspaceId);
    }),
  );
  button(nav, say("Sign out", "साइन आउट करें"), signOut);
  if (!workspace && !session.protected) {
    button(nav, say("Lock when hidden", "छिपाने पर लॉक करें"), () => {
      root.replaceChildren();
      tag(root, "h1", say("Lock when hidden", "छिपाने पर लॉक करें"));
      tag(
        root,
        "p",
        say(
          "This protects chats when you switch apps or hide them. The passphrase lasts until you close or reload this page.",
          "ऐप बदलने या चैट छिपाने पर लॉक लगेगा। पेज बंद करने या दोबारा लोड करने तक पासफ़्रेज़ काम करेगा।",
        ),
      );
      lockForm(true);
    });
  }
  tag(
    root,
    "h1",
    chat?.title || workspace?.name || say("Your businesses", "आपके कारोबार"),
  );
  if (!workspace) {
    draft = "";
    for (const w of session.workspaces)
      button(
        root,
        w.name,
        () => perform(() => session.openWorkspace(w.id)),
        "item",
      );
    if (!session.workspaces.length)
      tag(
        root,
        "p",
        say(
          "Ask the owner to share a business with this phone.",
          "मालिक से इस फ़ोन को कारोबार की पहुँच देने को कहें।",
        ),
      );
    return;
  }
  if (!chat) {
    for (const c of session.conversations)
      button(
        root,
        c.title || say("Untitled chat", "बिना नाम की चैट"),
        () => perform(() => session.openConversation(c.id)),
        "item",
      );
    if (!session.conversations.length)
      tag(root, "p", say("No shared chats yet.", "अभी कोई साझा चैट नहीं है।"));
    return;
  }
  const list = tag(root, "ul");
  for (const message of session.messages) {
    const text =
      message.parts
        ?.filter((part) => part.type === "text")
        .map((part) => part.text)
        .join("\n") || "";
    const row = tag(list, "li");
    tag(
      row,
      "strong",
      message.sender?.kind === "agent"
        ? say("Assistant", "सहायक")
        : say("Team", "टीम"),
    );
    row.append(
      document.createTextNode(
        text ||
          say("Open Chausar to review this item.", "इसे देखने के लिए चौसर खोलें।"),
      ),
    );
  }
  const form = tag(root, "form");
  const field = tag(form, "textarea");
  field.setAttribute("aria-label", say("Message", "संदेश"));
  field.required = true;
  field.value = draft;
  field.oninput = () => {
    draft = field.value;
  };
  button(form, say("Send", "भेजें"), null, "primary");
  form.onsubmit = (e) => {
    e.preventDefault();
    if (busy || !field.value.trim()) return;
    const text = field.value;
    draft = "";
    perform(
      () => session.sendMessage(text),
      say(
        "Delivery is unclear. Refresh this chat before sending again.",
        "संदेश पहुँचा या नहीं, इसकी पुष्टि नहीं हुई। फिर भेजने से पहले चैट दोबारा लोड करें।",
      ),
    );
  };
}
render();
