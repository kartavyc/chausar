const words = {
  leave: ["Sign out", "साइन आउट"],
  connect: ["Connect to Chausar", "Chausar से जुड़ें"],
  instructions: [
    "Open Browser in Chausar and choose Chrome panel. Allow access to signed-in Chrome on this computer, then create a Chrome code for your workspace.",
    "Chausar में ब्राउज़र खोलें और Chrome पैनल चुनें। इस कंप्यूटर पर साइन इन किए हुए Chrome तक पहुँच दें, फिर अपने वर्कस्पेस के लिए Chrome कोड बनाएँ।",
  ],
  privacy: [
    "Only this computer. Access ends when you sign out or quit Chrome. No site cookies are copied.",
    "केवल इस कंप्यूटर पर। साइन आउट करने या Chrome बंद करने पर पहुँच खत्म होती है। साइट की कुकी कॉपी नहीं होती।",
  ],
  code: ["One-time code", "एक बार का कोड"],
  advanced: ["Connection details", "कनेक्शन का विवरण"],
  port: ["Local port", "लोकल पोर्ट"],
  audience: [
    "Everyone in this workspace and its owner can read these chats.",
    "इस वर्कस्पेस के सभी सदस्य और मालिक ये चैट पढ़ सकते हैं।",
  ],
  chat: ["Conversation", "बातचीत"],
  new: ["＋ New chat", "＋ नई चैट"],
  refresh: ["Refresh", "रीफ़्रेश करें"],
  agent: ["Agent", "एजेंट"],
  ask: ["Ask Chausar", "Chausar से पूछें"],
  send: ["Send", "भेजें"],
  remove: ["Remove", "हटाएँ"],
  clip: ["Review text to share", "भेजे जाने वाले शब्द जाँचें"],
  limit: [
    "Edit before sending. Only this excerpt and the site name will be shared with your question.",
    "भेजने से पहले बदलें। सवाल के साथ बस यह हिस्सा और साइट का नाम जाएगा।",
  ],
  cut: [
    "First 12,000 characters only. Review before sending.",
    "सिर्फ़ पहले 12,000 अक्षर। भेजने से पहले जाँचें।",
  ],
  attach: ["＋ Include selection or page text", "＋ चयन या पेज के शब्द जोड़ें"],
  grant: [
    "Click the Chausar extension icon on a web page, then include text. Sign-in forms and private tabs are excluded.",
    "वेब पेज पर Chausar एक्सटेंशन पर क्लिक करें और फिर शब्द जोड़ें। साइन-इन फ़ॉर्म और निजी टैब शामिल नहीं होंगे।",
  ],
  empty: [
    "Ask about the current tab by including the part you need. Nothing on the page is sent automatically.",
    "ज़रूरी हिस्सा जोड़कर इस टैब के बारे में पूछें। पेज से अपने आप कुछ नहीं भेजा जाएगा।",
  ],
  lost: [
    "Access ended. Connect again from Chausar.",
    "पहुँच खत्म हुई। Chausar से फिर जुड़ें।",
  ],
  offline: [
    "Cannot reach Chausar on this computer. Open the desktop app and check the port.",
    "इस कंप्यूटर पर Chausar नहीं मिल रहा। डेस्कटॉप ऐप खोलकर पोर्ट जाँचें।",
  ],
  denied: [
    "Check Chrome access in Chausar and create a new Chrome code.",
    "Chausar में Chrome की पहुँच जाँचें और नया Chrome कोड बनाएँ।",
  ],
  unknown: [
    "The reply was lost. Check the chat before sending again.",
    "जवाब नहीं मिला। दोबारा भेजने से पहले चैट जाँचें।",
  ],
  writing: ["Working…", "काम जारी है…"],
  queued: ["Queued", "कतार में"],
  problem: [
    "Could not finish this reply. Open the chat in Chausar.",
    "जवाब पूरा नहीं हुआ। Chausar में चैट खोलें।",
  ],
  noAgent: ["Choose a chat with an active agent.", "सक्रिय एजेंट वाली चैट चुनें।"],
  you: ["You", "आप"],
  member: ["Teammate", "सदस्य"],
  more: ["Earlier messages", "पुराने संदेश"],
  blank: ["Write a question first.", "पहले एक सवाल लिखें।"],
  localOut: [
    "Signed out here. Remove this device in Chausar to revoke its access.",
    "यहाँ से साइन आउट हुआ। पहुँच रद्द करने के लिए Chausar से यह डिवाइस हटाएँ।",
  ],
  unsaved: [
    "Chrome could not save this draft. Copy it before closing.",
    "Chrome यह ड्राफ़्ट सहेज नहीं सका। बंद करने से पहले कॉपी करें।",
  ],
  reattach: [
    "For privacy, include the page text again before sending.",
    "गोपनीयता के लिए भेजने से पहले पेज के शब्द फिर जोड़ें।",
  ],
  chooseAgain: [
    "That agent is unavailable. Choose another agent.",
    "वह एजेंट उपलब्ध नहीं है। दूसरा चुनें।",
  ],
  sending: ["Sending…", "भेज रहे हैं…"],
  draft: [
    "Remove or send the excerpt before changing chats.",
    "चैट बदलने से पहले चुने हुए शब्द भेजें या हटाएँ।",
  ],
};
const hi = chrome.i18n.getUILanguage().startsWith("hi");
document.documentElement.lang = hi ? "hi" : "en";
export const t = (key) => words[key][hi ? 1 : 0];
