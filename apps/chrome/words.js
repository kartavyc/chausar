const words = {
  leave: ["Sign out", "साइन आउट"],
  connect: ["Connect to Chausar", "Chausar से जुड़ें"],
  instructions: [
    "Open Browser in Chausar and choose Chrome panel. Turn on Chrome panel access on this computer, then create a Chrome code for your workspace.",
    "Chausar में ब्राउज़र खोलें और Chrome पैनल चुनें। इस कंप्यूटर पर Chrome पैनल की पहुँच चालू करें, फिर अपने वर्कस्पेस के लिए Chrome कोड बनाएँ।",
  ],
  privacy: [
    "Connects to the desktop app on this computer. You review page text before sending it.",
    "यह पैनल इसी कंप्यूटर के डेस्कटॉप ऐप से जुड़ता है। पेज के शब्द भेजने से पहले आप उन्हें जाँचते हैं।",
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
  attach: ["Review page text once", "एक बार के लिए पेज के शब्द जाँचें"],
  attachApproved: ["Review text from approved site", "मंज़ूर साइट के शब्द जाँचें"],
  approvedSites: ["Approved sites for page text", "पेज के शब्दों के लिए मंज़ूर साइटें"],
  emptySites: ["No sites approved.", "कोई साइट मंज़ूर नहीं है।"],
  siteScope: [
    "Approval applies to the exact HTTPS site and port shown. Each excerpt needs a new review and Send click.",
    "मंज़ूरी सिर्फ़ दिख रही HTTPS साइट और पोर्ट पर लागू होती है। हर अंश को फिर से जाँचें और भेजें पर क्लिक करें।",
  ],
  reviewSite: ["Review current site", "मौजूदा साइट जाँचें"],
  approveHelp: [
    "Allow manual page-text review for this site in this Chrome connection?",
    "इस Chrome कनेक्शन में इस साइट के पेज के शब्द खुद जाँचने की मंज़ूरी दें?",
  ],
  approveSite: ["Approve site", "साइट मंज़ूर करें"],
  cancel: ["Cancel", "रद्द करें"],
  removeSite: ["Remove approval for", "इस साइट की मंज़ूरी हटाएँ"],
  siteRequired: [
    "Approve this exact HTTPS site first, or choose a one-time review.",
    "पहले इसी HTTPS साइट को मंज़ूरी दें, या एक बार के लिए शब्द जाँचें।",
  ],
  siteRemoved: [
    "That approval ended. Review the page text again before sharing.",
    "यह मंज़ूरी खत्म हो गई। साझा करने से पहले पेज के शब्द फिर जाँचें।",
  ],
  httpsOnly: [
    "Open an HTTPS site and click the Chausar extension icon to review it.",
    "HTTPS साइट खोलें और उसे जाँचने के लिए Chausar एक्सटेंशन के आइकन पर क्लिक करें।",
  ],
  alreadyApproved: ["This site is already approved.", "यह साइट पहले से मंज़ूर है।"],
  tabChanged: [
    "The tab changed. Review the current page again.",
    "टैब बदल गया। मौजूदा पेज फिर जाँचें।",
  ],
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
  disconnectPending: ["Disconnect pending", "डिस्कनेक्ट करना बाकी है"],
  sharingPaused: ["Sharing is paused in Chrome.", "Chrome में साझा करना रुका है।"],
  retryDisconnect: ["Retry disconnect", "फिर से डिस्कनेक्ट करें"],
  disconnectFailed: [
    "Chausar could not confirm the disconnect. Open the desktop app and retry.",
    "Chausar डिस्कनेक्ट होने की पुष्टि नहीं कर सका। डेस्कटॉप ऐप खोलें और फिर कोशिश करें।",
  ],
  disconnectRecovery: [
    "Chrome cleared this panel’s connection. In the Chausar desktop app, turn Chrome panel access off to revoke the old connection. Turn it back on and create a new code.",
    "Chrome ने इस पैनल का कनेक्शन हटा दिया। पुराने कनेक्शन की पहुँच रद्द करने के लिए Chausar डेस्कटॉप ऐप में Chrome पैनल की पहुँच बंद करें। उसे फिर चालू करके नया कोड बनाएँ।",
  ],
  confirmRevoked: [
    "I revoked the old Chrome connection in Chausar.",
    "मैंने Chausar में पुराने Chrome कनेक्शन की पहुँच रद्द कर दी है।",
  ],
  paused: [
    "Sharing is paused until this disconnect is resolved.",
    "डिस्कनेक्ट पूरा होने तक साझा करना रुका है।",
  ],
  storageFailed: [
    "Chrome could not update this panel’s settings. Reopen the panel and try again.",
    "Chrome इस पैनल की सेटिंग नहीं बदल सका। पैनल फिर खोलें और कोशिश करें।",
  ],
  alreadyConnected: ["This panel is already connected.", "यह पैनल पहले से जुड़ा है।"],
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
