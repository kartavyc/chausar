import { linqHi } from "./linq-hi";
import { pluginHi } from "./plugin-hi";
import { googleHi } from "./google-hi";
import { accessHi } from "./access-hi";
import { resourcesHi } from "./resources-hi";
import { selectionHi } from "./selection-hi";
import { offersHi } from "./offers-hi";
import { mailFoldersHi } from "./mail-folders-hi";

export const hi = {
  ...linqHi,
  "Sendblue receive webhook": "Sendblue पर संदेश पाने का वेबहुक",
  "Use your public HTTPS relay and the same webhook secret in Sendblue. Wait for the person to write first.":
    "Sendblue में अपने सार्वजनिक HTTPS रिले और इसी वेबहुक सीक्रेट का इस्तेमाल करें। पहले सामने वाले का संदेश आने दें।",
  "Setup checks the saved fields only. Sendblue checks the API credentials on the first send.":
    "सेटअप के समय सिर्फ़ भरी हुई जानकारी जाँची जाती है। पहला संदेश भेजते समय Sendblue API की कुंजियाँ जाँचता है।",
  "Sendblue number": "Sendblue नंबर",
  "Include + and the country code, without spaces.": "बिना खाली जगह छोड़े + और देश का कोड लिखें।",
  "API key ID": "API कुंजी की आईडी",
  "Copy the key ID from Sendblue.": "Sendblue से कुंजी की आईडी कॉपी करें।",
  "API secret": "API सीक्रेट",
  "Copy the API secret from Sendblue.": "Sendblue से API सीक्रेट कॉपी करें।",
  "Webhook secret": "वेबहुक सीक्रेट",
  "Use a different secret for each receive webhook.": "संदेश पाने वाले हर वेबहुक के लिए अलग सीक्रेट रखें।",
  "Set up a dedicated line in Sendblue. The service may use iMessage, SMS or RCS.":
    "Sendblue में एक अलग नंबर सेट करें। सेवा iMessage, SMS या RCS का इस्तेमाल कर सकती है।",
  "Save the credentials here, then add the HTTPS callback and matching secret to the receive webhook in Sendblue.":
    "यहाँ कुंजियाँ सहेजें। फिर Sendblue में संदेश पाने के वेबहुक पर HTTPS कॉलबैक और वही सीक्रेट डालें।",
  "Wait for the person to write first. After 140 unanswered messages, wait for another reply.":
    "पहले सामने वाले का संदेश आने दें। लगातार 140 संदेशों का जवाब न मिले तो अगले जवाब का इंतज़ार करें।",
  "Sign out, then sign in again to restore access.": "ऐक्सेस वापस पाने के लिए साइन आउट करें, फिर से साइन इन करें।",
  "Microsoft Teams has not been checked with a live account.":
    "Microsoft Teams को किसी असली खाते के साथ जाँचा नहीं गया है।",
  "Teams inbox sync": "Teams इनबॉक्स सिंक",
  "Only new one-to-one text messages from your organisation appear in {workspace}. People with Inbox access can read them.":
    "आपके संगठन के सिर्फ़ नए आमने-सामने के टेक्स्ट संदेश {workspace} में दिखेंगे। इनबॉक्स की पहुँच वाले लोग इन्हें पढ़ सकते हैं।",
  "Use a work or school account with Microsoft Teams access. Personal Microsoft accounts are unsupported.":
    "Microsoft Teams की पहुँच वाला काम या स्कूल का खाता इस्तेमाल करें। निजी Microsoft खाते समर्थित नहीं हैं।",
  "Teams inbox sync is on.": "Teams इनबॉक्स सिंक चालू है।",
  "Teams inbox sync is off.": "Teams इनबॉक्स सिंक बंद है।",
  "Switch off Teams inbox sync": "Teams इनबॉक्स सिंक बंद करें",
  "Switch on Teams inbox sync": "Teams इनबॉक्स सिंक चालू करें",
  "Connect Feishu / Lark": "Feishu / Lark जोड़ें",
  "Connect Microsoft Teams": "Microsoft Teams जोड़ें",
  "Register an app in the Microsoft Entra admin center for work or school accounts.":
    "काम या स्कूल के खातों के लिए Microsoft Entra व्यवस्थापक केंद्र में ऐप पंजीकृत करें।",
  "Under Authentication, add Mobile and desktop applications with the redirect address http://localhost.":
    "Authentication में Mobile and desktop applications जोड़ें और रीडायरेक्ट पता http://localhost रखें।",
  "Under API permissions, add delegated Microsoft Graph permissions User.Read, Chat.Read and ChatMessage.Send. Your organisation may require admin consent.":
    "API permissions में Microsoft Graph की डेलीगेटेड अनुमतियाँ User.Read, Chat.Read और ChatMessage.Send जोड़ें। आपके संगठन में व्यवस्थापक की मंज़ूरी ज़रूरी हो सकती है।",
  "Paste the Application (client) ID, sign in, then switch on Teams inbox sync.":
    "एप्लिकेशन (क्लाइंट) आईडी पेस्ट करें, साइन इन करें और Teams इनबॉक्स सिंक चालू करें।",
  "Feishu or Lark callback": "Feishu या Lark का कॉलबैक",
  Service: "सेवा",
  "App ID": "App ID",
  "Verification token": "पुष्टि टोकन",
  "Paste this URL into the app's event settings, then send the bot a direct text.":
    "यह URL ऐप की इवेंट सेटिंग में डालें, फिर बॉट को निजी चैट में संदेश भेजें।",
  "Add this path to your public HTTPS relay address, then paste the full URL into the app's event settings.":
    "इस पाथ को अपने सार्वजनिक HTTPS रिले के पते से जोड़ें, फिर पूरा URL ऐप की इवेंट सेटिंग में डालें।",
  "Enter feishu for China or lark for the international service.":
    "चीन की सेवा के लिए feishu और अंतरराष्ट्रीय सेवा के लिए lark लिखें।",
  "Copy the App ID from the custom app's credentials page.": "कस्टम ऐप के क्रेडेंशियल पेज से App ID कॉपी करें।",
  "Copy the app secret from the same page.": "उसी पेज से ऐप का सीक्रेट कॉपी करें।",
  "Copy the verification token from the app's event settings.": "ऐप की इवेंट सेटिंग से पुष्टि टोकन कॉपी करें।",
  "Your app-scoped Open ID": "इस ऐप के लिए आपकी Open ID",
  "Use your own ou_ ID for this app. Ask your workspace admin if you need help finding it.":
    "इस ऐप के लिए अपनी ou_ ID इस्तेमाल करें। इसे ढूँढने में मदद चाहिए तो अपने कार्यस्थान के व्यवस्थापक से पूछें।",
  "Create a custom app for your organization in the Feishu or Lark developer console and enable its bot.":
    "Feishu या Lark के डेवलपर कंसोल में अपने संगठन के लिए कस्टम ऐप बनाएँ और उसका बॉट चालू करें।",
  "Grant messaging permission to the bot.": "बॉट को संदेशों की अनुमति दें।",
  "Under event delivery, select a webhook and leave the Encrypt Key empty. Keep the verification token private.":
    "इवेंट भेजने के लिए वेबहुक चुनें और Encrypt Key ख़ाली छोड़ें। पुष्टि टोकन गोपनीय रखें।",
  "After connecting here, paste the callback URL into the app's event settings. Add im.message.receive_v1, publish the app for your account only, and send the bot a direct text.":
    "यहाँ जोड़ने के बाद कॉलबैक URL ऐप की इवेंट सेटिंग में डालें। im.message.receive_v1 जोड़ें, ऐप केवल अपने खाते के लिए प्रकाशित करें और बॉट को निजी चैट में संदेश भेजें।",
  "To revoke access at the service, disable the bot or rotate its app secret and verification token in the developer console.":
    "वहाँ पहुँच बंद करने के लिए डेवलपर कंसोल में बॉट बंद करें या ऐप का सीक्रेट और पुष्टि टोकन बदलें।",
  "Receive direct text and send replies as the bot.": "निजी चैट के संदेश पाएँ और बॉट से जवाब भेजें।",
  "Receive direct text": "निजी चैट के संदेश पाएँ",
  "Review and send a direct text reply": "निजी चैट का जवाब जाँचें और भेजें",
  ...mailFoldersHi,
  "Check the GitHub account and permissions before approving access for {name}.":
    "{name} के लिए अनुमति देने से पहले GitHub खाता और अनुमतियाँ जाँचें।",
  "Enter this code only on that page. It is valid for {n} seconds. Keep this panel open.":
    "यह कोड सिर्फ़ उसी पेज पर डालें। यह {n} सेकंड तक मान्य है। यह पैनल खुला रखें।",
  "Open GitHub": "GitHub खोलें",
  "GitHub will ask for read and write access to repositories, including private ones, and permission to read organization membership.":
    "GitHub निजी सहित सभी रिपॉज़िटरी पढ़ने और बदलने की अनुमति माँगेगा। यह संगठन की सदस्यता देखने की अनुमति भी माँगेगा।",
  "GitHub OAuth app client ID": "GitHub OAuth ऐप की क्लाइंट आईडी",
  "Use your own app with device flow enabled in GitHub developer settings. Never enter an app secret.":
    "अपने ऐप के लिए GitHub की डेवलपर सेटिंग में डिवाइस फ़्लो चालू करें। ऐप का सीक्रेट कभी न डालें।",
  "Could not sign in to GitHub. Check the client ID and try again.":
    "GitHub में साइन इन नहीं हो सका। क्लाइंट आईडी जाँचकर फिर कोशिश करें।",
  "GitHub access was denied.": "GitHub की अनुमति नहीं मिली।",
  "The GitHub code expired.": "GitHub कोड की अवधि खत्म हो गई।",
  "Sign-in was cancelled": "साइन इन रद्द हो गया",
  "Get a GitHub code": "GitHub कोड लें",
  "Get a new code": "नया कोड लें",
  "Recall.ai workspace name": "Recall.ai कार्यस्थान का नाम",
  "Choose a different account name.": "खाते के लिए कोई दूसरा नाम चुनें।",
  "This name appears when you approve meeting costs. Leave out keys and passwords.":
    "बैठक का खर्च मंज़ूर करते समय यह नाम दिखेगा। कुंजी और पासवर्ड न लिखें।",
  "Against WAHA documentation": "WAHA के दस्तावेज़ों के अनुसार",
  "WhatsApp linked device": "WhatsApp से जुड़ा डिवाइस",
  "Link a device": "डिवाइस जोड़ें",
  "Checked with a local test bridge only.": "केवल इस कंप्यूटर पर परीक्षण के लिए बनाए गए ब्रिज से जाँचा गया है।",
  "Local WAHA port": "इस कंप्यूटर पर WAHA का पोर्ट",
  "Use WAHA on the computer running Chausar.": "जिस कंप्यूटर पर Chausar चल रहा है, उसी पर WAHA इस्तेमाल करें।",
  "WAHA API key": "WAHA API कुंजी",
  "Use the key from your own WAHA installation.": "अपने WAHA की कुंजी इस्तेमाल करें।",
  "Only link your own number. WAHA is unofficial and WhatsApp may restrict your account.":
    "सिर्फ़ अपना नंबर जोड़ें। WAHA अनौपचारिक है और WhatsApp आपके खाते पर पाबंदी लगा सकता है।",
  "Run WAHA with GOWS, an API key and local access only. WAHA can read and store chats you don’t import.":
    "WAHA को GOWS और API कुंजी के साथ चलाएँ और पहुँच इसी कंप्यूटर तक सीमित रखें। WAHA वे चैट भी पढ़ और रख सकता है जिन्हें आप यहाँ नहीं लाते।",
  "In WhatsApp on your phone, open Linked devices, choose Link a device and scan the code.":
    "अपने फ़ोन पर WhatsApp में लिंक किए गए डिवाइस खोलें, डिवाइस लिंक करें चुनें और कोड स्कैन करें।",
  "Linked to {number}": "{number} से जुड़ गया",
  "Choose a direct chat in Connections to add messages to Inbox.":
    "इनबॉक्स में संदेश जोड़ने के लिए कनेक्शन में निजी चैट चुनें।",
  "The QR code expired. Start again to get a new code.":
    "QR कोड की मियाद खत्म हो गई। नए कोड के लिए फिर से शुरू करें।",
  "WhatsApp setup was interrupted.": "WhatsApp का सेटअप बीच में रुक गया।",
  "Clear this pairing attempt in WAHA before starting again.":
    "फिर से शुरू करने से पहले WAHA से डिवाइस जोड़ने की इस कोशिश का सत्र हटाएँ।",
  "If you can confirm this session belongs to the pairing attempt, you can remove it in WAHA and retry here.":
    "अगर आप पुष्टि कर सकें कि यह सत्र डिवाइस जोड़ने की इसी कोशिश का है, तो इसे WAHA में हटाकर यहाँ फिर कोशिश करें।",
  "Retry cleanup": "सत्र हटाने की फिर कोशिश करें",
  "Clear pairing attempt": "डिवाइस जोड़ने का सत्र हटाएँ",
  "Pairing attempt cleared. You can start again.": "इस कोशिश का सत्र हट गया। आप फिर से शुरू कर सकते हैं।",
  "Reconnect to Chausar to check the link.": "लिंक जाँचने के लिए Chausar से फिर जुड़ें।",
  "WhatsApp pairing QR code": "WhatsApp जोड़ने का QR कोड",
  "Waiting for your phone. Keep this code private.": "फ़ोन की पुष्टि का इंतज़ार है। यह कोड किसी को न दिखाएँ।",
  "Checking WhatsApp…": "WhatsApp की जाँच हो रही है…",
  "WhatsApp ID {id}": "WhatsApp आईडी {id}",
  "Refresh chats": "चैट फिर से देखें",
  "Choose a direct chat": "निजी चैट चुनें",
  "This chat list is incomplete. Older chats may be missing.": "चैट की यह सूची अधूरी है। पुरानी चैट छूट सकती हैं।",
  "No direct chats found in this check.": "इस जाँच में कोई निजी चैट नहीं मिली।",
  "Direct chat": "निजी चैट",
  "Only incoming texts since linking are added by default. People and automations with Inbox access in {workspace} can read imported texts. Unlinking keeps them in Inbox.":
    "आम तौर पर सिर्फ़ डिवाइस जोड़ने के बाद से आए टेक्स्ट जोड़े जाते हैं। {workspace} के इनबॉक्स तक पहुँच रखने वाले लोग और ऑटोमेशन इन्हें पढ़ सकते हैं। डिवाइस हटाने पर भी ये इनबॉक्स में रहेंगे।",
  "Also include texts sent from this WhatsApp account to {chat} since linking, just for this import.":
    "सिर्फ़ इस बार, डिवाइस जोड़ने के बाद से इस WhatsApp खाते से {chat} को भेजे गए टेक्स्ट भी शामिल करें।",
  "Try adding this chat again. Select sent texts again if you want to include them.":
    "इस चैट को फिर से जोड़ने की कोशिश करें। भेजे गए टेक्स्ट शामिल करने हैं तो उनका विकल्प फिर से चुनें।",
  "This chat history is incomplete. Older messages may be missing.":
    "इस चैट का इतिहास अधूरा है। पुराने संदेश छूट सकते हैं।",
  "Sent from the linked account": "जुड़े खाते से भेजा गया",
  "Quoted message": "उद्धृत संदेश",
  "Previous text from the linked account": "जुड़े खाते से भेजा गया पिछला टेक्स्ट",
  "Add to Inbox": "इनबॉक्स में जोड़ें",
  "Open Inbox": "इनबॉक्स खोलें",
  "Reply in WhatsApp on your phone.": "अपने फ़ोन पर WhatsApp में जवाब दें।",
  "Review WhatsApp reply": "WhatsApp का जवाब जाँचें",
  "Send this WhatsApp reply": "WhatsApp पर यह जवाब भेजें",
  "Edit reply": "जवाब बदलें",
  "Chausar checks this chat in WhatsApp before sending this one text.":
    "यह एक टेक्स्ट भेजने से पहले चौसर WhatsApp में इस चैट की जाँच करता है।",
  "The WhatsApp conversation changed. Check it and review the reply again.":
    "WhatsApp की बातचीत बदल गई है। बातचीत देखें और जवाब दोबारा जाँचें।",
  "Check this reply in WhatsApp before writing again.": "दोबारा लिखने से पहले WhatsApp में यह जवाब जाँचें।",
  "Reconnect to Chausar to check Gmail.": "Gmail जाँचने के लिए Chausar से फिर जुड़ें।",
  "Gmail paused checks until {time}.": "Gmail ने {time} तक जाँच रोक दी है।",
  "Check now for {account}": "{account} में अभी जाँचें",
  "Check now": "अभी जाँचें",
  "Checking Gmail…": "Gmail की जाँच हो रही है…",
  "Sign in to Gmail again to resume inbox checks.": "इनबॉक्स की जाँच जारी रखने के लिए Gmail में फिर साइन इन करें।",
  "Another check or account change interrupted this one. Check again shortly.":
    "दूसरी जाँच या खाते में बदलाव से यह जाँच रुक गई। थोड़ी देर में फिर जाँचें।",
  "Gmail asked us to wait. Check again later.": "Gmail ने इंतज़ार करने को कहा है। थोड़ी देर बाद फिर जाँचें।",
  "Couldn’t confirm this check. Review the connection and try again.":
    "इस जाँच की पुष्टि नहीं हुई। कनेक्शन जाँचकर फिर कोशिश करें।",
  "Last complete check": "पिछली पूरी जाँच",
  "One message unavailable": "एक संदेश नहीं मिला",
  "{count} messages unavailable": "{count} संदेश नहीं मिले",
  "First noticed {time}. Check Gmail for missing mail.":
    "पहली बार {time} को पता चला। छूटे हुए ईमेल के लिए Gmail देखें।",
  "Sync started. Only mail arriving from now on will be added.": "सिंक शुरू हो गया है। अब से आने वाले ईमेल ही जुड़ेंगे।",
  "No messages added in this check.": "इस जाँच में कोई संदेश नहीं जुड़ा।",
  "Added one new message.": "एक नया संदेश जुड़ा।",
  "Added {count} new messages.": "{count} नए संदेश जुड़े।",
  "Skipped one duplicate.": "पहले से मौजूद एक संदेश छोड़ दिया।",
  "Skipped {count} duplicates.": "पहले से मौजूद {count} संदेश छोड़ दिए।",
  "One message was unavailable.": "एक संदेश नहीं मिल सका।",
  "{count} messages were unavailable.": "{count} संदेश नहीं मिल सके।",
  "Checking the rest in the background.": "बाकी ईमेल की जाँच जारी है।",
  "Public results are unreviewed. Confirm the service address before connecting.":
    "सार्वजनिक नतीजों की जाँच नहीं हुई है। जोड़ने से पहले सेवा का पता जाँचें।",
  "Enter in a secure Mac field": "Mac की सुरक्षित विंडो में दर्ज करें",
  "Copy the API key from your password manager and paste it in the Mac window. Check {host} and {workspace} before connecting. Never enter your master password.":
    "अपने पासवर्ड मैनेजर से API कुंजी कॉपी करके Mac की विंडो में पेस्ट करें। जोड़ने से पहले {host} और {workspace} जाँचें। अपना मुख्य पासवर्ड कभी न डालें।",
  "End computer control or close the other key window first.":
    "पहले कंप्यूटर नियंत्रण बंद करें या कुंजी की दूसरी विंडो बंद करें।",
  "The connection changed. Close this window and check the account before trying again.":
    "कनेक्शन बदल गया। यह विंडो बंद करें और फिर से कोशिश करने से पहले खाता जाँचें।",
  "Check the sign-in details for this service and enter them again.":
    "इस सेवा का साइन इन विवरण जाँचें और फिर से दर्ज करें।",
  "Could not confirm the sign-in. Check the account in Connections before trying again.":
    "साइन इन की पुष्टि नहीं हुई। फिर से कोशिश करने से पहले कनेक्शन में खाता जाँचें।",
  "Enter private details only in the connection window. Keep them out of chat.":
    "निजी जानकारी केवल कनेक्शन की विंडो में भरें। इसे चैट में न लिखें।",
  "The workspace owner can connect this account.": "कार्यस्थल का मालिक यह खाता जोड़ सकता है।",
  "This account is unavailable. Review the task before changing accounts.":
    "यह खाता उपलब्ध नहीं है। खाता बदलने से पहले काम की जाँच करें।",
  "Direct account connected": "खाता सीधे जुड़ा है",
  "Reconnect the same account to continue.": "आगे बढ़ने के लिए वही खाता फिर जोड़ें।",
  "This task needs a direct connection.": "इस काम के लिए खाता सीधे जोड़ना होगा।",
  "Review sign-in": "साइन इन जाँचें",
  "Review account": "खाता जाँचें",
  "Signing in for chat alone won’t unlock this task. Use direct setup here.":
    "सिर्फ़ चैट में साइन इन करने से यह काम नहीं चलेगा। यहाँ खाता सीधे जोड़ें।",
  "Back to task": "काम पर लौटें",
  "Set up a direct account": "खाता सीधे जोड़ें",
  "All apps": "सभी ऐप",
  "Mail and calendar": "ईमेल और कैलेंडर",
  "Messaging and social": "संदेश और सोशल मीडिया",
  "Research and AI": "खोज और AI",
  "Photo, video and voice": "फ़ोटो, वीडियो और आवाज़",
  Payments: "भुगतान",
  "Connect your apps": "अपने ऐप जोड़ें",
  "Ready in chat": "चैट में तैयार",
  "Chat tools only": "सिर्फ़ चैट के टूल",
  "Connect {name} in your browser to use it in chat.": "चैट में इस्तेमाल करने के लिए ब्राउज़र में {name} जोड़ें।",

  "MCP tools": "MCP टूल",
  "All connections": "सभी कनेक्शन",
  "Browse MCP servers": "MCP सर्वर खोजें",
  "Add another account": "दूसरा खाता जोड़ें",
  "Set up {name}": "{name} जोड़ें",
  "Find an app": "ऐप खोजें",
  "Only a public search sends the app name to registry.modelcontextprotocol.io. Check the address before sharing access.":
    "सार्वजनिक खोज करने पर ही ऐप का नाम registry.modelcontextprotocol.io को भेजा जाता है। पहुँच देने से पहले पता जाँच लें।",
  "Search public MCP directory": "सार्वजनिक MCP सूची में खोजें",
  "Public listings": "सार्वजनिक सूची",
  "No compatible web servers on this page.": "इस पेज पर कोई संगत वेब सर्वर नहीं मिला।",
  "Next results": "अगले नतीजे",
  "Quick setup": "जल्दी जोड़ें",
  "Import MCP settings": "MCP सेटिंग लाएँ",
  "Reads settings on the computer running Chausar. Only the servers you select are added. Programs can access your files. Choose only ones you trust.":
    "जिस कंप्यूटर पर चौसर चल रहा है, उसकी सेटिंग पढ़ी जाएँगी। सिर्फ़ चुने हुए सर्वर जुड़ेंगे। प्रोग्राम आपकी फ़ाइलें पढ़ सकते हैं। भरोसेमंद प्रोग्राम ही चुनें।",
  "Read settings from": "सेटिंग कहाँ से पढ़ें",
  "A settings file": "सेटिंग की फ़ाइल",
  "Full path to the settings file": "सेटिंग की फ़ाइल का पूरा पता",
  "Preview servers": "पहले सर्वर देखें",
  "No enabled servers found in these settings.": "इन सेटिंग में कोई चालू सर्वर नहीं मिला।",
  "Already added": "पहले से जुड़ा है",
  "Private values to import: {keys}": "ये निजी जानकारी भी आएगी: {keys}",
  "Import selected": "चुने हुए सर्वर जोड़ें",
  "Added {n}. Open each server to check its tools.": "{n} सर्वर जुड़े। टूल जाँचने के लिए हर सर्वर खोलें।",
  "No new servers were added.": "कोई नया सर्वर नहीं जुड़ा।",
  "No matching tool servers": "ऐसे कोई टूल सर्वर नहीं मिले",
  "{n} tools \u00b7 {where}": "{n} टूल · {where}",
  "Working folder": "काम का फ़ोल्डर",
  "Separate with spaces or use a JSON list for arguments with spaces.":
    "हर मान के बीच जगह छोड़ें। मान में जगह हो तो JSON सूची दें।",
  "Enter a list of text values.": "टेक्स्ट की सूची दें।",
  "Adding checks this address. Sign in on the next screen if needed. Put keys in headers, never in the address.":
    "जोड़ने पर यह पता जाँचा जाएगा। ज़रूरत हो तो अगली स्क्रीन पर साइन इन करें। कुंजी हेडर में रखें, पते में नहीं।",
  "Keep keys in environment variables, never in arguments.": "कुंजी एनवायरनमेंट वेरिएबल में रखें, आर्ग्युमेंट में नहीं।",
  "Header name": "हेडर का नाम",
  "Variable name": "वेरिएबल का नाम",
  "Private value": "निजी मान",
  "Remove value": "मान हटाएँ",
  "Use a different name for each value and fill in both fields.": "हर मान का नाम अलग रखें और दोनों जगह भरें।",
  "Add a private header": "निजी हेडर जोड़ें",
  "Add an environment variable": "एनवायरनमेंट वेरिएबल जोड़ें",

  Connection: "कनेक्शन",
  "This connector no longer exists.": "यह कनेक्टर अब नहीं है।",
  Cost: "खर्च",
  Account: "खाता",
  "Needs your account": "आपका खाता चाहिए",
  "No account needed": "खाते की ज़रूरत नहीं",
  Checked: "जाँचा गया",
  "Against the official documentation": "आधिकारिक दस्तावेज़ों से मिलाकर",
  "Not tried yet": "अभी आज़माया नहीं गया",
  "Not fully checked": "पूरी तरह जाँचा नहीं गया",
  Accounts: "खाते",
  "Connect another account": "एक और खाता जोड़ें",
  "What agents may do with it": "एजेंट इससे क्या कर सकते हैं",
  "How to set it up": "इसे कैसे लगाएँ",
  "Permissions it asks for": "यह कौन-सी इजाज़तें माँगता है",
  "Last worked": "आख़िरी बार चला",
  Check: "जाँचें",
  Repair: "ठीक करें",
  Allowance: "सीमा",
  Disconnect: "अलग करें",
  "Monthly allowance": "महीने की सीमा",
  "{used} of {monthly} used in the last 30 days": "पिछले 30 दिनों में {monthly} में से {used} इस्तेमाल हुए",
  "No allowance: you are asked before each paid call": "कोई सीमा नहीं: हर पैसे वाले कॉल से पहले आपसे पूछा जाएगा",
  "This service charges for each call. Inside the allowance, agents use it without asking. Past it, or when a price is not known in advance, you are asked.":
    "यह सेवा हर कॉल पर पैसे लेती है। सीमा के अंदर एजेंट इसे बिना पूछे इस्तेमाल करते हैं। सीमा पार होने पर, या जब पहले से कीमत पता न हो, तब आपसे पूछा जाता है।",
  "Most it may spend in any 30 days": "किसी भी 30 दिन में ज़्यादा से ज़्यादा खर्च",
  "Remove allowance": "सीमा हटाएँ",
  "Not now": "अभी नहीं",
  "Connect {name}": "{name} जोड़ें",
  "Chausar will check the key saved in Settings at {host} and save a separate copy for {workspace}. Changes in Settings won’t update this copy. Disconnect to remove it.":
    "चौसर सेटिंग में सहेजी गई कुंजी को {host} पर जाँचेगा और {workspace} के लिए उसकी अलग कॉपी सहेजेगा। सेटिंग में बदलाव करने से यह कॉपी नहीं बदलेगी। इसे हटाने के लिए कनेक्शन हटाएँ।",
  "This will replace the key for this connection. Choose a key for the same account.":
    "इस कनेक्शन की कुंजी बदल जाएगी। उसी खाते की कुंजी चुनें।",
  "Use the key saved in Settings": "सेटिंग में रखी चाबी इस्तेमाल करें",
  "Open this address and enter the code.": "यह पता खोलें और कोड डालें।",
  "Connected as {who}.": "{who} के रूप में जुड़ गया।",
  "Sign in in the browser window. This page updates when you are done.":
    "ब्राउज़र की विंडो में साइन इन करें। पूरा होते ही यह पेज बदल जाएगा।",
  "Open sign-in": "साइन इन खोलें",
  Connected: "जुड़ा हुआ",
  "Sign-in did not finish.": "साइन इन पूरा नहीं हुआ।",
  "Waiting for sign-in": "साइन इन का इंतज़ार",
  "Reads, without asking": "बिना पूछे पढ़ता है",
  "Changes Chausar's own records": "Chausar के अपने रिकॉर्ड बदलता है",
  "Runs on this computer": "इसी कंप्यूटर पर चलता है",
  "Removes something, asks first": "कुछ हटाता है, पहले पूछता है",
  "Sends or changes something outside, asks first": "बाहर कुछ भेजता या बदलता है, पहले पूछता है",
  "Makes something public, asks first": "कुछ सार्वजनिक करता है, पहले पूछता है",
  "Spends money, asks first": "पैसे खर्च करता है, पहले पूछता है",
  "Changes settings, asks first": "सेटिंग बदलता है, पहले पूछता है",
  "What do you want to do?": "आप क्या करना चाहते हैं?",
  "What do you want to do? Such as: answer WhatsApp messages":
    "आप क्या करना चाहते हैं? जैसे: WhatsApp के संदेशों का जवाब देना",
  "No connector does that yet": "ऐसा करने वाला कोई कनेक्टर अभी नहीं है",
  "Best for this": "इसके लिए सबसे अच्छे",
  "Everything else": "बाकी सब",
  Available: "उपलब्ध",
  "Its client was removed. It sends nothing until you say whose it is.":
    "इसका ग्राहक हटा दिया गया। जब तक आप न बताएँ कि यह किसका है, यह कुछ नहीं भेजेगा।",
  "Belongs to {name}": "{name} का है",
  "Change whose it is": "बदलें कि यह किसका है",
  "Say whose it is": "बताएँ कि यह किसका है",
  "Whose account is it?": "यह खाता किसका है?",
  "An account that belongs to a client is never chosen on its own. A new message from it must be about that client. If the client is removed, it sends nothing until you say whose it is.":
    "किसी ग्राहक का खाता अपने आप कभी नहीं चुना जाता। उससे जाने वाला नया संदेश उसी ग्राहक के बारे में होना चाहिए। ग्राहक हटा दिया जाए तो जब तक आप न बताएँ कि यह किसका है, यह कुछ नहीं भेजेगा।",
  "Nothing found": "कुछ नहीं मिला",
  "Search records": "रिकॉर्ड खोजें",
  "Kind of record": "रिकॉर्ड की क़िस्म",
  "Belongs to nobody": "किसी का नहीं",
  "Tool server": "टूल सर्वर",
  "This tool server no longer exists.": "यह टूल सर्वर अब नहीं है।",
  "Signed in": "साइन इन है",
  "When it is off, nothing starts it and agents do not see its tools.":
    "बंद होने पर इसे कोई शुरू नहीं करता और एजेंट इसके टूल नहीं देखते।",
  "Sign out": "साइन आउट",
  "Agents lose its tools. You can add it again later.": "एजेंट इसके टूल खो देंगे। आप इसे बाद में फिर जोड़ सकते हैं।",
  "Use an app I registered": "मेरा रजिस्टर किया हुआ ऐप इस्तेमाल करें",
  "Its tools": "इसके टूल",
  "No tools yet": "अभी कोई टूल नहीं",
  "Check the server to see what it offers.": "सर्वर को जाँचें, तब दिखेगा कि वह क्या देता है।",
  "Counts as sending until you choose.": "जब तक आप न चुनें, इसे भेजना माना जाता है।",
  "What {name} may do": "{name} क्या कर सकता है",
  "An app registered by hand": "हाथ से रजिस्टर किया हुआ ऐप",
  "This server does not let Chausar sign up by itself. Register an app with it and paste its id here.":
    "यह सर्वर Chausar को अपने आप साइन अप नहीं करने देता। इसमें एक ऐप रजिस्टर करें और उसकी आईडी यहाँ चिपकाएँ।",
  "Use this only when the server does not let Chausar sign up by itself.":
    "इसे तभी इस्तेमाल करें जब सर्वर Chausar को अपने आप साइन अप न करने दे।",
  "An app is in use now. Leave the id empty to go back to signing up by itself.":
    "अभी एक ऐप इस्तेमाल में है। अपने आप साइन अप पर लौटने के लिए आईडी खाली छोड़ें।",
  "App id": "ऐप की आईडी",
  "App secret": "ऐप का सीक्रेट",
  "Kept in the vault and never shown again.": "तिजोरी में रखा जाता है और दोबारा नहीं दिखाया जाता।",
  "Add a tool server": "टूल सर्वर जोड़ें",
  "Tool servers": "टूल सर्वर",
  "A tool server gives agents more tools, such as reading a calendar or searching a database.":
    "टूल सर्वर एजेंटों को और टूल देता है, जैसे कैलेंडर पढ़ना या डेटाबेस में खोजना।",
  "No tool servers yet": "अभी कोई टूल सर्वर नहीं",
  "Add one when an agent needs a tool Chausar does not have.":
    "जब किसी एजेंट को ऐसा टूल चाहिए जो Chausar में नहीं है, तब एक जोड़ें।",
  "Where it runs": "यह कहाँ चलता है",
  "A web address": "एक वेब पता",
  "Connection type": "कनेक्शन का प्रकार",
  "Streamable HTTP": "स्ट्रीम करने वाला HTTP",
  "Legacy HTTP + SSE": "पुराना HTTP + SSE",
  "A program on this computer": "इस कंप्यूटर का एक प्रोग्राम",
  "Letters and digits. Agents see its tools under this name.": "अक्षर और अंक। एजेंट इसके टूल इसी नाम से देखते हैं।",
  "A program runs on this computer with your own access. It can read your files and use anything you are signed in to. Add only a program you trust.":
    "प्रोग्राम इस कंप्यूटर पर आपकी अपनी पहुँच से चलता है। वह आपकी फ़ाइलें पढ़ सकता है और आप जहाँ भी साइन इन हैं, वहाँ का कुछ भी इस्तेमाल कर सकता है। सिर्फ़ वही प्रोग्राम जोड़ें जिस पर आपको भरोसा हो।",
  Program: "प्रोग्राम",
  Arguments: "आर्ग्युमेंट",
  "Separated by spaces.": "स्पेस से अलग किए हुए।",
  "Add program": "प्रोग्राम जोड़ें",
  "Switched off": "बंद किया हुआ",
  "an agent": "किसी एजेंट",
  "a workflow": "किसी वर्कफ़्लो",
  "the system": "सिस्टम",
  nobody: "किसी का नहीं",
  "{record} was moved from {from} to {to} by {who}, not by a person. Nothing was sent for it.":
    "{record} को {who} ने {from} से {to} के नाम कर दिया, किसी व्यक्ति ने नहीं। इसके लिए कुछ नहीं भेजा गया।",
  "Yes, this belongs to {name}": "हाँ, यह {name} का है",
  "Put it back to {name}": "इसे वापस {name} के नाम करें",
  "Ask the owner to say whose it is.": "मालिक से कहें कि बताएँ यह किसका है।",
  "Whose record is it?": "यह रिकॉर्ड किसका है?",
  "Account label": "खाते का नाम",
  "Save account": "खाता सहेजें",
  "Browser sign-in": "ब्राउज़र में साइन इन",
  "Bearer token": "बेयरर टोकन",
  "Sign in to see this account’s tools.": "इस खाते के टूल देखने के लिए साइन इन करें।",
  "You choose the label. It does not verify who signed in or select a mailbox within a service.":
    "नाम आप चुनते हैं। इससे न तो साइन इन करने वाले की पहचान की पुष्टि होती है और न ही सेवा का कोई मेलबॉक्स चुना जाता है।",
  "To replace the token, remove this account, add it again and select its tools again in your workflows.":
    "टोकन बदलने के लिए खाता हटाकर फिर जोड़ें और अपने वर्कफ़्लो में इसके टूल फिर से चुनें।",
  "After signing out and back in, select this account’s tools again in your workflows.":
    "साइन आउट करके फिर से साइन इन करने के बाद अपने वर्कफ़्लो में इस खाते के टूल दोबारा चुनें।",
  "Only the server address is reused. Each account has its own sign-in and permissions.":
    "सिर्फ़ सर्वर का पता वही रहता है। हर खाते के लिए अलग साइन इन और अनुमतियाँ हैं।",
  "This label appears in workflows and receipts. It does not verify who signed in.":
    "यह नाम वर्कफ़्लो और रसीदों में दिखता है। इससे साइन इन करने वाले की पहचान की पुष्टि नहीं होती।",
  "For example, Client projects": "जैसे, ग्राहकों के प्रोजेक्ट",
  "On the next screen, choose Sign in and confirm the right account in your browser.":
    "अगली स्क्रीन पर साइन इन चुनें और ब्राउज़र में सही खाते की पुष्टि करें।",
  "Review question from {name}": "{name} का सवाल देखें",
  "Review question {number} from {name}": "{name} का सवाल नंबर {number} देखें",
  "Question {number} for the same request. Review these answers separately.":
    "उसी अनुरोध का सवाल नंबर {number} है। इन जवाबों को अलग से जाँचें।",
  "Tool question": "टूल का सवाल",
  "Answer by {time} or the question expires.": "{time} तक जवाब दें। इसके बाद सवाल बंद हो जाएगा।",
  "Decline question": "जवाब न दें",
  "Send these answers": "ये जवाब भेजें",
  "Send answers and continue": "जवाब भेजें और आगे बढ़ें",
  "The tool has already received this request. Your answers may change what it does. Declining cannot undo changes it has made.":
    "टूल को यह अनुरोध पहले ही मिल चुका है। आपके जवाबों से उसकी कार्रवाई बदल सकती है। जवाब न देने से पहले किए गए बदलाव वापस नहीं होंगे।",
  "Review answers": "जवाब जाँचें",
  "Choose {min} to {max}": "{min} से {max} विकल्प चुनें",
  "{min} to {max} characters": "{min} से {max} अक्षर",
  "Use empty selection": "खाली चयन इस्तेमाल करें",
  "No options selected": "कोई विकल्प नहीं चुना गया",
  "No answers to send.": "भेजने के लिए कोई जवाब नहीं है।",
  "The tool filled in some suggested answers.": "टूल ने कुछ सुझाए गए जवाब पहले से भर दिए हैं।",
  "From the tool": "टूल से",
  "This tool receives your answers and may repeat them in chat. Never enter passwords, codes, payment details or other private information.":
    "इस टूल को आपके जवाब मिलेंगे और यह उन्हें चैट में दोहरा सकता है। पासवर्ड, कोड, भुगतान का विवरण या कोई भी निजी जानकारी कभी न भरें।",
  "Restricted by team": "टीम ने रोक लगाई है",
  "Personal integrations are switched off for this team.": "इस टीम के निजी इंटीग्रेशन बंद हैं।",
  "The owner can allow personal integrations in Settings.": "मालिक सेटिंग में निजी इंटीग्रेशन की अनुमति दे सकते हैं।",
  ...pluginHi,
  ...resourcesHi,
  ...accessHi,
  ...selectionHi,
  ...offersHi,
  ...googleHi,
};
