import { transferTeamHi } from "./transfer-team-hi";
import { teamAdminHi } from "./team-admin-hi";
import { googleAppsHi } from "./google-apps-hi";
import { aiRecipientsHi } from "./ai-recipients-hi";
import { aiParityPanelHi } from "./ai-parity-panel-hi";
import { workspacePauseHi } from "./workspace-pause-hi";
import { teamAuditHi } from "./team-audit-hi";
import { teamAgentLimitsHi } from "./team-agent-limits-hi";
import { teamOwnerAccessHi } from "./team-owner-access-hi";
import { deviceCustomRolesHi } from "./device-custom-roles-hi";
import { learningHi } from "./learning-hi";
import { memoryReviewAiHi } from "./memory-review-ai-hi";
import { usageHi } from "./usage-hi";
import { paletteHi } from "./palette-hi";
import { clientKeysHi } from "./client-keys-hi";
import { legacyErasureHi } from "./legacy-erasure-hi";
import { instanceTransferHi } from "./instance-transfer-hi";
import { serverProvisioningHi } from "./server-provisioning-hi";
import { localEnginesHi } from "./local-engines-hi";
export const hi = {
  ...localEnginesHi,
  ...googleAppsHi,
  ...aiRecipientsHi,
  ...aiParityPanelHi,
  ...serverProvisioningHi,
  ...workspacePauseHi,
  ...teamAdminHi,
  ...teamAuditHi,
  ...teamOwnerAccessHi,
  ...teamAgentLimitsHi,
  ...instanceTransferHi,
  ...transferTeamHi,
  "Saved sign-ins and contacts": "सहेजे गए साइन-इन और संपर्क",
  "Current server": "मौजूदा सर्वर",
  "Workspace name": "कार्यक्षेत्र का नाम",
  "Messages while an agent is working": "एजेंट के काम के दौरान नए संदेश",
  "Let agents read new messages right away": "एजेंटों को नए संदेश तुरंत पढ़ने दें",
  "Applies to all workspaces on this server. If an agent is set to wait or can’t take changes, your message waits for the next reply. You can choose when you send.":
    "यह इस सर्वर के सभी कार्यक्षेत्रों पर लागू होता है। अगर एजेंट को इंतज़ार करने के लिए कहा गया है या वह बीच में बदलाव नहीं ले सकता, तो आपका संदेश अगले जवाब के लिए कतार में रहेगा। भेजते समय आप भी चुन सकते हैं।",
  "Server storage": "सर्वर स्टोरेज",
  "Your chat colour": "आपकी चैट का रंग",
  "People in this workspace will see this colour on your messages.":
    "इस कार्यक्षेत्र में लोगों को आपके संदेश इसी रंग में दिखेंगे।",
  "I’ll bring the notes to our next meeting.": "मैं अगली बैठक में नोट्स लाऊँगा।",
  "Your chat colour changed. Open it again before saving.":
    "आपकी चैट का रंग बदल गया है। सहेजने से पहले इसे दोबारा खोलें।",
  "Agents on this server": "इस सर्वर पर एजेंट",
  "Maximum agents": "एजेंटों की अधिकतम संख्या",
  "{count} of {limit} agent places in use": "एजेंटों के लिए {limit} में से {count} जगह इस्तेमाल में हैं",
  "The limit includes leads and archived agents in every workspace. Lowering it keeps existing agents and stops new ones when the server is full.":
    "इस सीमा में सभी कार्यक्षेत्रों के मुख्य और संग्रह में रखे गए एजेंट शामिल हैं। सीमा घटाने पर मौजूदा एजेंट बने रहते हैं। सर्वर भर जाने पर नए एजेंट नहीं जुड़ते।",
  "Reset to default ({limit})": "डिफ़ॉल्ट सीमा ({limit}) फिर से लागू करें",
  "Save limit": "सीमा सहेजें",
  "Show agent steps": "एजेंट के चरण दिखाएँ",
  "Expand the steps and tool calls in agent replies by default.":
    "एजेंट के जवाबों में चरणों और टूल कॉल की सूची अपने आप खोलें।",
  "Compact message actions": "संदेश की कार्रवाइयाँ मेनू में रखें",
  "Put actions such as Copy and Reply in the message menu.":
    "कॉपी करने और जवाब देने जैसी कार्रवाइयाँ संदेश के मेनू में रखें।",
  "Open external chat links in": "चैट के बाहरी लिंक कहाँ खोलें",
  "These choices apply to this login on this device.": "ये विकल्प इस डिवाइस पर इसी लॉगिन के लिए लागू होते हैं।",
  "Saving chat choices is unavailable for this login.":
    "इस लॉगिन के लिए चैट के विकल्प सहेजने की सुविधा उपलब्ध नहीं है।",
  "Could not save this choice on this device.": "इस डिवाइस पर यह विकल्प सहेजा नहीं जा सका।",
  "A Chausar private tab starts without saved sign-ins.": "Chausar का निजी टैब बिना सहेजे गए साइन-इन के खुलता है।",
  "Chausar private tabs require the desktop app on the host computer with private browsing available.":
    "Chausar के निजी टैब के लिए होस्ट कंप्यूटर पर डेस्कटॉप ऐप और निजी ब्राउज़िंग की सुविधा चाहिए।",
  "Default browser": "डिफ़ॉल्ट ब्राउज़र",
  "Chausar private tab": "Chausar का निजी टैब",
  ...deviceCustomRolesHi,
  ...legacyErasureHi,
  ...clientKeysHi,
  "Choose a computer, then reopen Settings.": "कोई कंप्यूटर चुनें, फिर सेटिंग्स दोबारा खोलें।",
  "Shared workspace naming": "साझा कार्यक्षेत्र का नाम",
  "Offer shared workspace naming?": "साझा कार्यक्षेत्र का नाम बदलने की ज़िम्मेदारी दें?",
  "{email} can rename {workspace} from {device} after accepting.":
    "स्वीकार करने के बाद {email}, {device} से {workspace} का नाम बदल सकते हैं।",
  "The offer expires after 24 hours. You can cancel it or take back naming control from this computer.":
    "प्रस्ताव 24 घंटे बाद समाप्त होगा। इस कंप्यूटर से आप प्रस्ताव रद्द कर सकते हैं या नाम बदलने का अधिकार वापस ले सकते हैं।",
  "Make offer": "प्रस्ताव दें",
  "This handoff grants permission to rename this shared workspace. The host owner keeps server and device administration.":
    "इससे इस साझा कार्यक्षेत्र का नाम बदलने की अनुमति मिलती है। सर्वर और डिवाइस का प्रशासन होस्ट के मालिक के पास रहता है।",
  "Naming control is assigned to {email} on {device}.": "{device} पर {email} को नाम बदलने का अधिकार मिला है।",
  "Take back naming control?": "नाम बदलने का अधिकार वापस लें?",
  "This ends the previous naming grant and cancels any open offer.":
    "इससे नाम बदलने की पिछली अनुमति समाप्त होगी और कोई भी खुला प्रस्ताव रद्द हो जाएगा।",
  "Take back naming control": "नाम बदलने का अधिकार वापस लें",
  "Waiting for {email} on {device}. The offer expires on {date}.":
    "{device} पर {email} के जवाब का इंतज़ार है। प्रस्ताव {date} को समाप्त होगा।",
  "Cancel naming offer": "नाम बदलने का प्रस्ताव रद्द करें",
  "Decline naming offer": "नाम बदलने का प्रस्ताव ठुकराएँ",
  "Decline naming offer?": "नाम बदलने का प्रस्ताव ठुकराएँ?",
  "This closes the offer to rename {workspace}.": "इससे {workspace} का नाम बदलने का प्रस्ताव बंद हो जाएगा।",
  "Decline offer": "प्रस्ताव ठुकराएँ",
  "Team member device": "टीम सदस्य का डिवाइस",
  "Review removal of {name} from this workspace": "{name} को इस कार्यक्षेत्र से हटाने की समीक्षा करें",
  "Remove {name} from this workspace?": "{name} को इस कार्यक्षेत्र से हटाएँ?",
  "Remove teammate from workspace": "टीम सदस्य को कार्यक्षेत्र से हटाएँ",
  "Retry reviewed removal": "समीक्षा की गई कार्रवाई फिर से आज़माएँ",
  "Checking team access…": "टीम की पहुँच जाँची जा रही है…",
  "{name} was removed from {workspace}.": "{name} को {workspace} से हटा दिया गया।",
  "Team access changed. Review the current devices and invitations.":
    "टीम की पहुँच बदल गई है। मौजूदा डिवाइस और निमंत्रण की फिर से समीक्षा करें।",
  "Chausar did not receive a reply. You can retry this same reviewed removal.":
    "Chausar को जवाब नहीं मिला। आप समीक्षा की गई वही कार्रवाई फिर से आज़मा सकते हैं।",
  "Could not check the team removal. Review again to continue.":
    "टीम सदस्य को हटाने की कार्रवाई की पुष्टि नहीं हो पाई। आगे बढ़ने के लिए फिर से समीक्षा करें।",
  "All listed devices will lose access to this workspace. Their open connections will close, and they can reconnect to their other workspaces.":
    "सूची में दिए गए सभी डिवाइस इस कार्यक्षेत्र की पहुँच खो देंगे। उनके खुले कनेक्शन बंद हो जाएँगे और वे अपने दूसरे कार्यक्षेत्रों से फिर जुड़ सकेंगे।",
  "Confirmed devices losing access": "पुष्टि किए गए डिवाइस जिनकी पहुँच हटेगी",
  "This teammate has no confirmed devices with access to this workspace.":
    "इस टीम सदस्य के किसी पुष्टि किए गए डिवाइस के पास इस कार्यक्षेत्र की पहुँच नहीं है।",
  "Unused invitations to cancel": "इस्तेमाल न किए गए निमंत्रण जो रद्द होंगे",
  "Unnamed invitation": "बिना नाम का निमंत्रण",
  Expires: "समाप्ति",
  "No unused invitations for this teammate in this workspace.":
    "इस कार्यक्षेत्र में इस टीम सदस्य का कोई इस्तेमाल न किया गया निमंत्रण नहीं है।",
  "Verified email account": "सत्यापित ईमेल खाता",
  "Review naming offer": "नाम बदलने के प्रस्ताव की समीक्षा करें",
  "Connect a confirmed team member device before offering naming control.":
    "नाम बदलने की ज़िम्मेदारी देने से पहले किसी पुष्टि किए गए टीम सदस्य का डिवाइस जोड़ें।",
  "Sign in to the email account on this computer before offering a handoff.":
    "ज़िम्मेदारी देने से पहले इस कंप्यूटर पर ईमेल खाते में साइन इन करें।",
  "The owner offered you naming control for {workspace}.":
    "मालिक ने आपको {workspace} का नाम बदलने की ज़िम्मेदारी देने का प्रस्ताव दिया है।",
  "Verify {email} to accept on this device.": "इस डिवाइस पर स्वीकार करने के लिए {email} सत्यापित करें।",
  "Accept naming control": "नाम बदलने की ज़िम्मेदारी स्वीकार करें",
  "Custom roles": "कस्टम भूमिकाएँ",
  "Set agent access for linked members in one workspace. Each device keeps its own access limits.":
    "एक कार्यक्षेत्र में जुड़े सदस्यों के लिए एजेंट की पहुँच तय करें। हर डिवाइस की अपनी पहुँच सीमाएँ लागू रहती हैं।",
  "Role workspace": "भूमिका का कार्यक्षेत्र",
  "No custom roles in this workspace.": "इस कार्यक्षेत्र में कोई कस्टम भूमिका नहीं है।",
  "Create custom role": "कस्टम भूमिका बनाएँ",
  "Edit role {name}": "{name} भूमिका बदलें",
  "Linked member devices": "सदस्यों के जुड़े डिवाइस",
  "Role revoked": "भूमिका वापस ली गई",
  "No custom role": "कोई कस्टम भूमिका नहीं",
  "Change custom role for {name}": "{name} की कस्टम भूमिका बदलें",
  "Review custom role": "कस्टम भूमिका की समीक्षा करें",
  "Edit custom role": "कस्टम भूमिका बदलें",
  "Save custom role": "कस्टम भूमिका सहेजें",
  "Review role": "भूमिका की समीक्षा करें",
  "Devices using this role will receive the new limits.":
    "इस भूमिका का इस्तेमाल करने वाले डिवाइस पर नई सीमाएँ लागू होंगी।",
  "You can assign this role after saving it.": "इस भूमिका को सहेजने के बाद आप इसे किसी डिवाइस को दे सकते हैं।",
  "Role name": "भूमिका का नाम",
  "Review role change": "भूमिका में बदलाव की समीक्षा करें",
  "Apply custom role": "कस्टम भूमिका लागू करें",
  "Revoke custom role": "कस्टम भूमिका वापस लें",
  "Custom role": "कस्टम भूमिका",
  "Choose a custom role": "कस्टम भूमिका चुनें",
  "All other agents stay hidden, including new agents.": "नए एजेंट समेत बाकी सभी एजेंट छिपे रहेंगे।",
  "Agent access in this workspace will be closed.": "इस कार्यक्षेत्र में एजेंट की पहुँच बंद हो जाएगी।",
  "Custom roles can further limit this access.": "कस्टम भूमिकाएँ इस पहुँच को और सीमित कर सकती हैं।",
  "Automatic approval review": "अपने आप होने वाले कामों की समीक्षा",
  "Adds a review before permitted file writes and folder creation by agents and workflows on this engine. Models see the kind of change and basic safety flags. Existing permissions still apply.":
    "इस इंजन पर एजेंट और वर्कफ़्लो जब अनुमति के तहत फ़ाइल लिखते हैं या फ़ोल्डर बनाते हैं, तो पहले समीक्षा होती है। मॉडल बदलाव का प्रकार और सुरक्षा के कुछ संकेत देखते हैं। मौजूदा अनुमतियाँ लागू रहती हैं।",
  "Backups are tried in order when a model is unavailable. A request for your approval ends the review.":
    "कोई मॉडल उपलब्ध न हो तो बारी से अगले मॉडल आज़माए जाते हैं। आपसे मंज़ूरी माँगे जाने पर समीक्षा वहीं रुक जाती है।",
  "Automatic approval review is on.": "अपने आप होने वाले कामों की समीक्षा चालू है।",
  "Automatic approval review is off.": "अपने आप होने वाले कामों की समीक्षा बंद है।",
  "Review settings need attention.": "समीक्षा की सेटिंग जाँचें।",
  "Connect a supported AI model to set up reviews.": "समीक्षा सेट करने के लिए ऐसा AI मॉडल जोड़ें जो यह काम कर सके।",
  "Primary review model": "समीक्षा का मुख्य मॉडल",
  "Backup review model {n}": "समीक्षा का बैकअप मॉडल {n}",
  "{model} (unavailable)": "{model} (उपलब्ध नहीं)",
  "Move review model {n} up": "समीक्षा के मॉडल {n} को ऊपर ले जाएँ",
  "Remove backup review model {n}": "समीक्षा का बैकअप मॉडल {n} हटाएँ",
  "Add backup review model": "समीक्षा का बैकअप मॉडल जोड़ें",
  "From $0.01 to $10.00. The limit resets at midnight UTC.":
    "$0.01 से $10.00 तक। सीमा हर दिन आधी रात UTC पर फिर से शुरू होती है।",
  "Save automatic review": "अपने आप होने वाली समीक्षा की सेटिंग सेव करें",
  "Turn off automatic review": "अपने आप होने वाली समीक्षा बंद करें",
  "Team integration settings": "टीम के इंटीग्रेशन की सेटिंग",
  "Allow personal integrations": "निजी इंटीग्रेशन की अनुमति दें",
  "Open a workspace in a saved team to change its integration settings.":
    "इंटीग्रेशन की सेटिंग बदलने के लिए सहेजी हुई टीम का कोई कार्यक्षेत्र खोलें।",
  "Applies to personal tool servers, plugin connections and custom API tools in every workspace of this team. Turning it off keeps their saved settings. Shared offers still work.":
    "यह इस टीम के हर कार्यक्षेत्र के निजी टूल सर्वर, प्लगइन कनेक्शन और कस्टम API टूल पर लागू होता है। इसे बंद करने पर उनकी सेटिंग सहेजी रहती हैं। साझा ऑफ़र काम करते रहते हैं।",
  "Integration inventory": "इंटीग्रेशन का ब्योरा",
  "Open a workspace in a saved team to see its integration counts.":
    "इंटीग्रेशन की गिनती देखने के लिए किसी सहेजी गई टीम का कार्यक्षेत्र खोलें।",
  "Counts use saved app connections and enabled tool servers in this team’s workspaces. Each member counts once per row.":
    "गिनती में इस टीम के कार्यक्षेत्रों के सहेजे गए ऐप कनेक्शन और चालू टूल सर्वर शामिल हैं। हर पंक्ति में एक सदस्य को एक बार गिना जाता है।",
  "Workspaces counted": "गिने गए कार्यक्षेत्र",
  "Members with personal integrations": "निजी इंटीग्रेशन वाले सदस्य",
  "Shared integrations": "साझा इंटीग्रेशन",
  "This team has no integrations to count.": "इस टीम में गिनने के लिए कोई इंटीग्रेशन नहीं है।",
  "Integrations by provider": "सेवा के हिसाब से इंटीग्रेशन",
  Integration: "इंटीग्रेशन",
  "Connected members": "इंटीग्रेशन वाले सदस्य",
  "Tool servers (MCP)": "टूल सर्वर (MCP)",
  "Other apps": "अन्य ऐप",
  "Trusted chat sites": "चैट की भरोसेमंद साइटें",
  "These sites open from chat without a prompt for this login in {name} on this device.":
    "इस डिवाइस पर इस लॉगिन से {name} की चैट में ये साइटें बिना पूछे खुलती हैं।",
  "Saved sites are unavailable for this login.": "इस लॉगिन में सहेजी गई साइटें उपलब्ध नहीं हैं।",
  "Remove trust for {site}": "{site} से भरोसा हटाएँ",
  "Remove trust": "भरोसा हटाएँ",
  "No trusted chat sites.": "चैट की कोई भरोसेमंद साइट नहीं है।",
  "Removed trust for {site}.": "{site} से भरोसा हटा दिया गया।",
  "Could not remove trust. Try again.": "भरोसा हटाया नहीं जा सका। फिर से कोशिश करें।",
  "Chausar browser language": "Chausar ब्राउज़र की भाषा",
  "Applies across workspaces the next time each Chausar browser starts. Websites and Chrome menus use this language where available.":
    "हर Chausar ब्राउज़र के अगली बार शुरू होने पर यह भाषा सभी वर्कस्पेस में लागू होगी। वेबसाइटें और Chrome के मेनू उपलब्ध होने पर यह भाषा इस्तेमाल करेंगे।",
  "Background reviews": "बैकग्राउंड में समीक्षा",
  "The primary review agent can summarize idle chats and review finished replies for learning or follow-ups in this workspace. This can send private chat text to the selected AI account.":
    "मुख्य समीक्षा एजेंट इस कार्यक्षेत्र में रुकी हुई चैट का सारांश बना सकता है और सीखने या आगे के सवाल सुझाने के लिए पूरे हो चुके जवाबों की समीक्षा कर सकता है। इससे निजी चैट का पाठ चुने हुए AI खाते को भेजा जा सकता है।",
  "Reviews are paused. Check the agent, model and account, then agree again.":
    "समीक्षाएँ रुकी हुई हैं। एजेंट, मॉडल और खाता जाँचकर फिर अनुमति दें।",
  "Background reviews are on.": "बैकग्राउंड में समीक्षा चालू है।",
  "Background reviews are off.": "बैकग्राउंड में समीक्षा बंद है।",
  "Primary agent for background reviews": "बैकग्राउंड में समीक्षा करने वाला मुख्य एजेंट",
  "Account and model · {account} · {model}": "खाता और मॉडल · {account} · {model}",
  "Assign this agent a connected OpenAI API account and a supported model in the agent’s AI settings.":
    "एजेंट की AI सेटिंग में जुड़ा हुआ OpenAI API खाता और समर्थित मॉडल चुनें।",
  "Daily spending cap in US dollars": "अमेरिकी डॉलर में रोज़ के खर्च की सीमा",
  "{amount} used or reserved today. The cap resets at midnight UTC.":
    "आज {amount} खर्च हुए हैं या अलग रखे गए हैं। सीमा हर दिन आधी रात UTC पर फिर से शुरू होती है।",
  "Plan capacity to keep free (%)": "प्लान की क्षमता जो खाली रखनी है (%)",
  "Enter a whole number from 0 to 100. With a reserve above 0, reviews are skipped if current plan usage is unavailable or capacity is at or below the reserve.":
    "0 से 100 तक की पूरी संख्या डालें। अगर आपने 0 से ज़्यादा क्षमता अलग रखी है, तो प्लान का मौजूदा इस्तेमाल पता न होने या बची क्षमता तय सीमा के बराबर या उससे कम होने पर समीक्षा नहीं होगी।",
  "Current plan usage is unavailable for this account.": "इस खाते के प्लान का मौजूदा इस्तेमाल उपलब्ध नहीं है।",
  "{percent} remaining in the tightest reported plan window.":
    "रिपोर्ट की गई प्लान अवधियों में सबसे कम बची क्षमता {percent} है।",
  "I allow background reviews with this account, model and budget.":
    "मैं इस खाते, मॉडल और बजट के साथ बैकग्राउंड में समीक्षा की अनुमति देता हूँ।",
  "I allow background reviews with this account, model and spending cap.":
    "मैं इस खाते, मॉडल और खर्च की सीमा के साथ बैकग्राउंड में समीक्षा करने की अनुमति देता हूँ।",
  "Send me an in-app notice when a follow-up suggestion is ready.": "आगे का सवाल सुझाया जाए तो मुझे ऐप में सूचना दें।",
  "Post review suggestions as agent messages in chats where automatic suggestions are on.":
    "जिन चैट में अपने आप सुझाव चालू हैं, उनमें समीक्षा के सुझाव एजेंट के संदेश के रूप में दिखाएँ।",
  "People who can read the chat can see these messages.": "जिन लोगों को चैट पढ़ने की अनुमति है, वे ये संदेश देख सकते हैं।",
  "Allow background reviews": "बैकग्राउंड में समीक्षा की अनुमति दें",
  "Turn off background reviews": "बैकग्राउंड में समीक्षा बंद करें",
  "Company directories": "कंपनी की डायरेक्टरियाँ",
  "Connect a directory": "डायरेक्टरी जोड़ें",
  "Disconnect {name}?": "क्या {name} को अलग करें?",
  "This deletes the directory list, cancels unused codes and signs out every device paired through this directory.":
    "इससे डायरेक्टरी की सूची मिट जाएगी, बचे हुए कोड रद्द होंगे और इस डायरेक्टरी के ज़रिए जुड़े सभी डिवाइस साइन आउट हो जाएँगे।",
  "Use SCIM to manage a list of members. Verify each person before giving them a pairing code. Turning off a member signs out their directory devices.":
    "सदस्यों की सूची SCIM से सँभालें। जोड़ने का कोड देने से पहले हर व्यक्ति की पहचान जाँचें। किसी सदस्य को बंद करने पर डायरेक्टरी से जुड़े उनके डिवाइस साइन आउट हो जाएँगे।",
  "Replace token": "टोकन बदलें",
  "Waiting for the directory to send members.": "डायरेक्टरी से सदस्यों की सूची आने का इंतज़ार है।",
  Inactive: "निष्क्रिय",
  "Replace the token for {name}": "{name} का टोकन बदलें",
  "Create token": "टोकन बनाएँ",
  "Use this server’s HTTPS address with /scim/v2 as the base path. Copy this bearer token to your directory now. It will only appear once.":
    "इस सर्वर के HTTPS पते के बाद /scim/v2 लगाकर मूल पता बनाएँ। यह बेयरर टोकन अभी अपनी डायरेक्टरी में कॉपी करें। यह सिर्फ़ एक बार दिखेगा।",
  "Copy token": "टोकन कॉपी करें",
  "Directory name": "डायरेक्टरी का नाम",
  "Business workspace": "कारोबार का कार्यक्षेत्र",
  "Paired members can work only in this workspace. This does not set up company sign-in.":
    "जुड़े हुए सदस्य सिर्फ़ इसी कार्यक्षेत्र में काम कर सकते हैं। इससे कंपनी का साइन इन चालू नहीं होता।",
  "Create a business workspace first.": "पहले कारोबार का कार्यक्षेत्र बनाएँ।",
  "The old token will stop working immediately. Paired devices will stay connected.":
    "पुराना टोकन तुरंत काम करना बंद कर देगा। जुड़े हुए डिवाइस जुड़े रहेंगे।",
  "Pair a device": "डिवाइस जोड़ें",
  "Member access to {workspace} only. Verify the person independently and share the code privately.":
    "सदस्य को सिर्फ़ {workspace} की पहुँच मिलेगी। व्यक्ति की पहचान अलग से जाँचें और कोड सिर्फ़ उन्हें दें।",
  "Device name shown in the workspace": "कार्यक्षेत्र में दिखने वाला डिवाइस का नाम",
  "Directory device": "डायरेक्टरी का डिवाइस",
  "Directory connected": "डायरेक्टरी जुड़ी",
  "Directory disconnected": "डायरेक्टरी अलग हुई",
  "Directory token replaced": "डायरेक्टरी का टोकन बदला",
  "Directory pairing code issued": "डायरेक्टरी का डिवाइस जोड़ने का कोड बना",
  "Directory member enabled": "डायरेक्टरी का सदस्य सक्रिय हुआ",
  "Directory member disabled": "डायरेक्टरी का सदस्य निष्क्रिय हुआ",
  "Directory member deleted": "डायरेक्टरी का सदस्य हटाया गया",
  "Directory device signed out": "डायरेक्टरी का डिवाइस साइन आउट हुआ",
  "Experimental features": "प्रयोग के लिए उपलब्ध सुविधाएँ",
  "Changes apply to every workspace on the server you are using now.":
    "बदलाव इस समय इस्तेमाल हो रहे सर्वर के सभी कार्यस्थलों पर लागू होंगे।",
  "Background chat summaries": "बैकग्राउंड में चैट का सारांश",
  "After a minute of inactivity, prepare a summary for the next reply. This uses each workspace’s summary timing and only works in one-to-one text chats where the AI does not keep a session.":
    "चैट में एक मिनट तक कोई गतिविधि न होने पर अगले जवाब के लिए सारांश बनाएँ। हर कार्यस्थल में सारांश बनाने की अपनी सीमा लागू होगी। यह सिर्फ़ एक एजेंट के साथ ऐसी टेक्स्ट चैट में काम करता है जिनका सेशन AI सेव नहीं करता।",
  "Allow AI charges for background summaries?": "बैकग्राउंड में सारांश बनाने के लिए AI शुल्क की अनुमति दें?",
  "In every workspace on this server, each eligible reply to you can send older messages and the previous summary to the same AI once. You may be charged even if you never return to the chat. Turning this off stops future requests. Requests already sent may still cost money.":
    "इस सर्वर के हर कार्यस्थल में शर्तें पूरी होने पर आपको मिले हर जवाब के बाद पुराने संदेश और पिछला सारांश उसी AI को एक बार भेजे जा सकते हैं। चैट में वापस न आने पर भी शुल्क लग सकता है। इसे बंद करने पर आगे के अनुरोध रुक जाएँगे। पहले भेजे गए अनुरोधों का शुल्क लग सकता है।",
  "Allow charges and turn on": "शुल्क की अनुमति देकर चालू करें",
  "Summaries can use AI credits. Your original messages stay in the chat.":
    "सारांश बनाने में AI क्रेडिट लग सकते हैं। आपके मूल संदेश चैट में बने रहेंगे।",
  "These versions of Chausar cannot connect. Update the app and server.":
    "चौसर के ये संस्करण आपस में जुड़ नहीं सकते। ऐप और सर्वर को अपडेट करें।",
  "Access history": "ऐक्सेस का इतिहास",
  "Device joined": "डिवाइस जुड़ा",
  "Role changed": "भूमिका बदली",
  "Workspace access changed": "कार्यस्थल का ऐक्सेस बदला",
  "No access": "कोई ऐक्सेस नहीं",
  "Device limits changed": "डिवाइस की सीमाएँ बदलीं",
  "Agent access changed": "एजेंट का ऐक्सेस बदला",
  "Agents it can use": "इस डिवाइस के लिए उपलब्ध एजेंट",
  "Agents {name} can use": "{name} के लिए उपलब्ध एजेंट",
  "Agent access": "एजेंट का ऐक्सेस",
  "All agents its role allows": "इसकी भूमिका के अनुसार सभी एजेंट",
  "Only selected agents": "केवल चुने हुए एजेंट",
  "Read chats": "चैट पढ़ें",
  "Read and chat": "पढ़ें और चैट करें",
  "Manage agent": "एजेंट संभालें",
  "Give this device access to an active workspace first.": "पहले इस डिवाइस को किसी सक्रिय कार्यस्थल का ऐक्सेस दें।",
  "New agents stay hidden until you give this device access.":
    "जब तक आप इस डिवाइस को ऐक्सेस नहीं देते, नए एजेंट इसे नहीं दिखेंगे।",
  "There are no agents in this workspace.": "इस कार्यस्थल में कोई एजेंट नहीं है।",
  "This device reconnects with the access you save.": "यह डिवाइस आपके सहेजे हुए ऐक्सेस के साथ फिर जुड़ेगा।",

  "Team member confirmed": "टीम सदस्य की पुष्टि हुई",
  "Signed out": "साइन आउट किया",
  "Access removed": "ऐक्सेस हटाया",
  "Chrome access ended": "Chrome का ऐक्सेस समाप्त हुआ",
  "The latest 500 changes on this server, newest first.": "इस सर्वर के पिछले 500 बदलाव, नए बदलाव पहले।",
  "Search access history": "ऐक्सेस का इतिहास खोजें",
  "Search people, devices, roles and agents": "लोग, डिवाइस, भूमिकाएँ और एजेंट खोजें",
  "Could not confirm access to this history.": "इस इतिहास तक पहुँच की पुष्टि नहीं हो सकी।",
  "Custom roles · {before} → {after}": "कस्टम भूमिकाएँ · {before} → {after}",
  "Custom roles changed": "कस्टम भूमिकाएँ बदलीं",
  "Access changed": "ऐक्सेस बदला",
  "Shared workspace access granted": "साझा कार्यक्षेत्र की पहुँच दी गई",
  "Shared workspace access removed": "साझा कार्यक्षेत्र की पहुँच हटाई गई",
  "No workspace access": "किसी कार्यक्षेत्र की पहुँच नहीं",
  "Show all devices": "सभी डिवाइस दिखाएँ",
  "Device details": "डिवाइस की जानकारी",
  "Now · {name} · {role}": "अभी · {name} · {role}",
  "This device is no longer paired.": "यह डिवाइस अब जुड़ा नहीं है।",
  "Only this device": "सिर्फ़ यह डिवाइस",
  "Find this device": "यह डिवाइस ढूँढें",
  "The workspace and individual agent permissions weren’t recorded.":
    "इस बदलाव में कार्यक्षेत्र और हर एजेंट की अनुमति दर्ज नहीं हुई थी।",
  "{name} · {after} (previously {before})": "{name} · {after} (पहले {before})",
  "Access to future agents was restored.": "बाद में जुड़ने वाले एजेंटों की पहुँच फिर से दी गई।",
  "Agents added later would be hidden.": "बाद में जोड़े जाने वाले एजेंट छिपे रहेंगे।",
  "This change set limits that apply even if a role allows more.":
    "इस बदलाव ने ऐसी सीमाएँ लगाईं जो भूमिका में ज़्यादा अनुमति मिलने पर भी लागू रहेंगी।",
  "The owner removed this device’s extra limits.": "मालिक ने इस डिवाइस की अतिरिक्त सीमाएँ हटा दीं।",
  "Access to existing agents stayed the same.": "मौजूदा एजेंटों की पहुँच में कोई बदलाव नहीं हुआ।",
  "Type of change": "बदलाव का प्रकार",
  "All changes": "सभी बदलाव",
  "Changed by {name}": "बदलाव करने वाले: {name}",
  "No changes match this search.": "इस खोज से कोई बदलाव मेल नहीं खाता।",
  "No changes to access yet.": "ऐक्सेस में अभी तक कोई बदलाव नहीं हुआ।",
  "Show exact tool names": "टूल के सही नाम दिखाएँ",
  "Show the names recorded for each step in chat and in How this was made. Applies across workspaces on this device.":
    "चैट और ‘यह कैसे बना’ में हर चरण के लिए दर्ज टूल का नाम दिखाएँ। यह विकल्प इस डिवाइस के सभी कार्यस्थानों पर लागू होता है।",
  "Choose connected tools again for queued messages. Previous approvals for those tools won’t carry over.":
    "कतार में रखे संदेशों के लिए जुड़े टूल फिर से चुनें। इन टूल के लिए पुरानी मंज़ूरियाँ लागू नहीं होंगी।",
  ...learningHi,
  ...memoryReviewAiHi,
  General: "सामान्य",
  "AI and plans": "एआई और प्लान",
  "Privacy and access": "गोपनीयता और ऐक्सेस",
  "Work and apps": "काम और ऐप",
  Advanced: "उन्नत",
  "Language and appearance": "भाषा और रूप",
  "Text and colours": "अक्षर और रंग",
  "Search settings": "सेटिंग्स खोजें",
  "Matching settings": "मिलती-जुलती सेटिंग्स",
  "No matching settings": "कोई मिलती-जुलती सेटिंग नहीं मिली",
  "This setting is unavailable here.": "यह सेटिंग यहाँ उपलब्ध नहीं है।",
  "This setting is unavailable here. Search for another setting.":
    "यह सेटिंग यहाँ उपलब्ध नहीं है। कोई दूसरी सेटिंग खोजें।",
  "No default AI is available here. Review your connections first.":
    "यहाँ कोई डिफ़ॉल्ट AI उपलब्ध नहीं है। पहले अपने कनेक्शन जाँचें।",
  "Chat previews": "चैट की झलकियाँ",
  "Reset previews": "झलकियाँ रीसेट करें",
  "These display choices apply across workspaces in this app or browser profile. Reset turns both previews on.":
    "ये विकल्प इस ऐप या ब्राउज़र प्रोफ़ाइल के सभी कार्यस्थलों पर लागू होते हैं। रीसेट करने से दोनों झलकियाँ चालू हो जाएँगी।",
  "Show chat excerpts": "चैट के अंश दिखाएँ",
  "Show message text in the chat list and recent work on Home. Titles, searches and open chats can still reveal details.":
    "चैट सूची और होम पर हाल के काम में संदेश दिखाएँ। शीर्षकों, खोज और खुली चैट में जानकारी फिर भी दिख सकती है।",
  "Show attached pictures automatically": "संलग्न तस्वीरें अपने आप दिखाएँ",
  "When off, picture attachments in chat messages show a file name. Open one to see it.":
    "बंद होने पर चैट में संलग्न तस्वीर की जगह फ़ाइल का नाम दिखेगा। देखने के लिए उसे खोलें।",
  "Only this window changed. Check your browser’s storage settings before relying on this choice.":
    "यह बदलाव केवल इसी विंडो में हुआ है। इस पर भरोसा करने से पहले अपने ब्राउज़र की स्टोरेज सेटिंग जाँचें।",
  "Notice previews": "सूचनाओं की झलकियाँ",
  "Refresh counts": "गिनती अपडेट करें",
  "For this login in {name}. Clearing app or browser data can remove local work. Copies you shared or downloaded are separate.":
    "{name} में इस लॉगिन के लिए। ऐप या ब्राउज़र का डेटा साफ़ करने से यहाँ का काम मिट सकता है। साझा या डाउनलोड की हुई प्रतियाँ अलग हैं।",
  "Local counts are unavailable for this login.": "इस लॉगिन के लिए स्थानीय गिनती उपलब्ध नहीं है।",
  "Saved chat drafts": "सेव किए चैट ड्राफ़्ट",
  "Includes Home and new conversations.": "होम और नई बातचीत भी शामिल हैं।",
  "Saved meetings": "सेव की गई मीटिंग",
  "Download or delete local recordings.": "इस डिवाइस की रिकॉर्डिंग डाउनलोड करें या मिटाएँ।",
  "Meeting recordings": "मीटिंग की रिकॉर्डिंग",
  "Recordings saved by this login in this workspace on this device.":
    "इस लॉगिन से इस कार्यक्षेत्र में इसी डिवाइस पर सहेजी गई रिकॉर्डिंग।",
  "No recordings on this device.": "इस डिवाइस पर कोई रिकॉर्डिंग नहीं है।",
  "Some recording details are damaged and could not be read.":
    "कुछ रिकॉर्डिंग की जानकारी खराब है और पढ़ी नहीं जा सकी।",
  "Download a WAV copy of the saved audio.": "सहेजे गए ऑडियो की WAV फ़ाइल डाउनलोड करें।",
  "Download WAV": "WAV डाउनलोड करें",
  "Delete recording": "रिकॉर्डिंग मिटाएँ",
  "Permanently delete this recording and its local notes?":
    "इस रिकॉर्डिंग और इसके स्थानीय नोट्स को हमेशा के लिए मिटाएँ?",
  "Recording deleted from this device.": "रिकॉर्डिंग इस डिवाइस से मिटा दी गई।",
  "This recording changed or is missing. Check the list again.":
    "यह रिकॉर्डिंग बदल गई है या मौजूद नहीं है। सूची फिर से देखें।",
  "The saved audio is incomplete or damaged. You can still delete the recording.":
    "सहेजा गया ऑडियो अधूरा या खराब है। आप फिर भी रिकॉर्डिंग मिटा सकते हैं।",
  "Could not finish. Check this device’s storage and try again.":
    "कार्रवाई पूरी नहीं हुई। इस डिवाइस की स्टोरेज जाँचें और फिर कोशिश करें।",
  "Reconnect to confirm this login before opening its local recordings.":
    "इस लॉगिन की रिकॉर्डिंग खोलने से पहले दोबारा जुड़ें और लॉगिन की पुष्टि करें।",
  "Review, export or delete local notes.": "इस डिवाइस के नोट्स देखें, निर्यात करें या मिटाएँ।",
  ...usageHi,
  "Check the activity strip setting again. It may have changed in another window.":
    "गतिविधि पट्टी की सेटिंग फिर जाँचें। हो सकता है कि किसी दूसरी विंडो में इसे बदला गया हो।",
  "Could not save the activity strip setting on this Mac.": "इस Mac पर गतिविधि पट्टी की सेटिंग सहेजी नहीं जा सकी।",
  "Show activity above other windows": "दूसरी विंडो के ऊपर गतिविधि दिखाएँ",
  "Counts work and approvals across workspaces. No names or messages. Hide it before sharing your screen, since some apps can still capture it.":
    "सभी कार्यस्थलों के काम और मंज़ूरी की संख्या दिखती है। कोई नाम या संदेश नहीं दिखता। स्क्रीन साझा करने से पहले इसे छिपाएँ क्योंकि कुछ ऐप इसे रिकॉर्ड कर सकते हैं।",
  "Count activity from": "कहाँ की गतिविधि गिनें",
  "This Mac only": "सिर्फ़ यह Mac",
  "All computers": "सभी कंप्यूटर",
  "Only computers where you’re an owner can share counts. Alerts from this Mac always stay on the strip.":
    "सिर्फ़ उन कंप्यूटरों के आँकड़े दिखेंगे जिनके आप मालिक हैं। इस Mac की चेतावनियाँ पट्टी पर हमेशा दिखेंगी।",
  "That computer is unavailable. Choose this Mac or all computers.":
    "वह कंप्यूटर उपलब्ध नहीं है। यह Mac या सभी कंप्यूटर चुनें।",
  "Feel a tap on the trackpad": "ट्रैकपैड पर हल्की थाप महसूस करें",
  "On supported Macs, feel a light tap when you press a button on the activity strip.":
    "अगर आपके Mac में यह सुविधा है, तो गतिविधि पट्टी का बटन दबाने पर ट्रैकपैड पर हल्की थाप महसूस होगी।",
  "Activity strip size": "गतिविधि पट्टी का आकार",
  Compact: "सघन",
  "Counts work and approvals across all workspaces on this Mac. No names or messages. Hide it before sharing your screen, since some apps can still capture it.":
    "इस Mac के सभी कार्यस्थलों के काम और मंज़ूरी की संख्या दिखती है। कोई नाम या संदेश नहीं दिखता। स्क्रीन साझा करने से पहले इसे छिपाएँ क्योंकि कुछ ऐप इसे रिकॉर्ड कर सकते हैं।",
  "Drag the strip to move it. Open brings Chausar forward. Hide turns the strip off.":
    "पट्टी को खींचकर हिलाएँ। खोलें से Chausar सामने आता है। छिपाएँ से पट्टी बंद हो जाती है।",
  "Review this workspace on Home": "होम पर इस कार्यस्थल की समीक्षा करें",
  Power: "ऊर्जा",
  "Normal sleep settings apply.": "स्लीप की सामान्य सेटिंग लागू हैं।",
  "Power source unavailable. Chausar is letting this Mac sleep.":
    "बिजली के स्रोत का पता नहीं चला। यह Mac स्लीप में जा सकता है।",
  "Paused on battery. Plug in to resume.": "बैटरी पर यह सुविधा रुकी हुई है। फिर से चलाने के लिए चार्जर लगाएँ।",
  "The Mac sleep control is unavailable. Normal sleep settings apply.":
    "Mac का स्लीप नियंत्रण उपलब्ध नहीं है। स्लीप की सामान्य सेटिंग लागू हैं।",
  "Keeping this Mac awake on battery.": "बैटरी पर भी यह Mac जागता रहेगा।",
  "Keeping this Mac awake while plugged in.": "बिजली से जुड़ा रहने पर यह Mac जागता रहेगा।",
  "Another window changed this setting. Review it before trying again.":
    "दूसरी विंडो में यह सेटिंग बदल गई। दोबारा कोशिश करने से पहले जाँचें।",
  "Chausar could not change the sleep setting. Try again from this Mac.":
    "Chausar स्लीप सेटिंग नहीं बदल पाया। इस Mac से दोबारा कोशिश करें।",
  "Keep this Mac awake": "इस Mac को जागता रखें",
  "Keep agents and routines running when the Mac is idle. Chausar keeps the display on only while an agent controls this Mac. Closing the lid may still put it to sleep.":
    "Mac इस्तेमाल न करने पर भी एजेंट और नियमित काम चलते रहें। Chausar स्क्रीन तभी चालू रखता है जब कोई एजेंट इस Mac को नियंत्रित कर रहा हो। ढक्कन बंद करने पर Mac स्लीप में जा सकता है।",
  "The display can sleep again when you take control or the last session ends.":
    "जब आप नियंत्रण वापस लेते हैं या आखिरी सत्र खत्म होता है, तब स्क्रीन फिर से बंद हो सकती है।",
  "Chausar could not keep the display on. It may go to sleep during computer control.":
    "Chausar स्क्रीन चालू नहीं रख पाया। कंप्यूटर नियंत्रण के दौरान स्क्रीन बंद हो सकती है।",
  "Also on battery": "बैटरी पर भी",
  "Uses more power. Leave off to pause when unplugged.":
    "इसमें ज़्यादा बिजली लगती है। चार्जर हटाने पर इस सुविधा को रोकने के लिए इसे बंद रखें।",
  "Closing the window keeps Chausar in the menu bar. Quitting the app releases the sleep control.":
    "विंडो बंद करने पर Chausar मेन्यू बार में रहता है। ऐप से बाहर निकलने पर Mac फिर स्लीप में जा सकता है।",
  "This change lasts only until you quit. Check this setting next time you open Chausar.":
    "यह बदलाव ऐप बंद होने तक ही रहेगा। अगली बार Chausar खोलते समय यह सेटिंग जाँचें।",
  "Use the saved team to add a personal device. Owners always have full access.":
    "निजी डिवाइस जोड़ने के लिए सहेजी गई टीम खोलें। मालिकों की पहुँच हमेशा पूरी रहती है।",
  "Add another device for {name}": "{name} के लिए एक और डिवाइस जोड़ें",
  "Share this code only with {name}. Both devices will keep access.":
    "यह कोड सिर्फ़ {name} को दें। दोनों डिवाइस की पहुँच बनी रहेगी।",
  "Personal workspace access": "निजी वर्कस्पेस की पहुँच",
  "Owners can read all chats. Give an extra device only to the same person. It can read their earlier work.":
    "मालिक सभी चैट पढ़ सकते हैं। दूसरा डिवाइस केवल उसी व्यक्ति को दें। उससे उनका पिछला काम पढ़ा जा सकता है।",
  "An earlier login can read this personal workspace. Access has not changed. Check the device with {name} or remove access.":
    "एक पुराने लॉगिन को इस निजी वर्कस्पेस की पहुँच है। पहुँच नहीं बदली है। {name} से डिवाइस की पुष्टि करें या पहुँच हटाएँ।",
  "An old invitation cannot be used here. Cancel it under Unused codes.":
    "एक पुराना निमंत्रण यहाँ नहीं चलेगा। उसे अप्रयुक्त कोड में रद्द करें।",
  "Is {device} used by {name}?": "क्या {name} इस डिवाइस का इस्तेमाल करते हैं, {device}?",
  "This login can already read {personal} and {shared}. Confirm only after checking the device with the person.":
    "यह लॉगिन {personal} और {shared} पढ़ सकता है। व्यक्ति के साथ डिवाइस जाँचने के बाद ही पुष्टि करें।",
  "Confirm device": "डिवाइस की पुष्टि करें",
  Confirmed: "पुष्टि हुई",
  "Limit access": "पहुँच सीमित करें",
  "Several starter chats match. Check the chats in {name} before continuing.":
    "कई शुरुआती चैट मिलीं। आगे बढ़ने से पहले {name} में चैट जाँचें।",
  "Restore the archived starter chat in {name} before continuing.":
    "आगे बढ़ने से पहले {name} में शुरुआती चैट को संग्रह से वापस लाएँ।",
  "Check team chats": "टीम की चैट जाँचें",
  "Missing starter chats will be created. Only people who have not joined get a new five-minute code.":
    "अगर शुरुआती चैट नहीं है तो बना दी जाएगी। केवल नहीं जुड़े लोगों को पाँच मिनट का नया कोड मिलेगा।",
  ...paletteHi,
  "Review app update": "ऐप का अपडेट देखें",
  "Update ready": "अपडेट तैयार है",
  "Update installed": "अपडेट इंस्टॉल हो गया है",
  "App updates": "ऐप के अपडेट",
  "Chausar {version}": "Chausar {version}",
  "This build uses manual updates.": "इस संस्करण को आपको ख़ुद अपडेट करना होगा।",
  "Nix manages this copy. Update Chausar in the Nix profile or system configuration that installed it. Then quit and reopen Chausar to check the version here.":
    "इस ऐप के अपडेट Nix से मिलते हैं। जिस Nix प्रोफ़ाइल या सिस्टम कॉन्फ़िगरेशन से Chausar इंस्टॉल किया था, वहीं इसे अपडेट करें। फिर Chausar बंद करके दोबारा खोलें और यहाँ संस्करण देखें।",
  "Check for Chausar in your system’s package manager. After updating, quit and reopen Chausar to check the version here.":
    "अपने सिस्टम के पैकेज मैनेजर में Chausar खोजें। अपडेट के बाद Chausar बंद करके दोबारा खोलें और यहाँ संस्करण देखें।",
  "Chausar can’t update this copy in its current location. Get an updated copy from the same source or ask your administrator.":
    "Chausar को इस जगह पर अपडेट नहीं किया जा सकता। जहाँ से ऐप मिला था, वहीं से नया संस्करण लें या अपने एडमिन से पूछें।",
  "Get the latest version from the same place you got Chausar. Quit and reopen it to check the version here.":
    "जहाँ से Chausar मिला था, वहीं से नया संस्करण लें। ऐप बंद करके दोबारा खोलें और यहाँ संस्करण देखें।",
  "This download stays here until you quit Chausar. If you quit before installing, check for updates again when you reopen it.":
    "यह डाउनलोड Chausar खुला रहने तक ही रहता है। अगर आप इंस्टॉल करने से पहले ऐप बंद करते हैं, तो उसे दोबारा खोलकर फिर से अपडेट खोजें।",
  "Chausar could not download or verify the update. Check your connection and check for updates again.":
    "Chausar अपडेट डाउनलोड नहीं कर पाया या उसकी पुष्टि नहीं हुई। अपना इंटरनेट कनेक्शन जाँचें और फिर से अपडेट खोजें।",
  "Check for updates at launch": "ऐप खोलते समय अपडेट खोजें",
  "Starting next time you open Chausar, this device can check the signed release channel once a day. You choose when to download and install.":
    "अगली बार Chausar खोलने से यह डिवाइस दिन में एक बार हस्ताक्षरित रिलीज़ चैनल पर अपडेट खोज सकता है। डाउनलोड और इंस्टॉल कब करना है, यह आप तय करते हैं।",
  "Starting next time you open Chausar, this device can check the signed release channel once a day. You choose when to install.":
    "अगली बार Chausar खोलने से यह डिवाइस दिन में एक बार हस्ताक्षरित रिलीज़ चैनल पर अपडेट खोज सकता है। इंस्टॉल कब करना है, यह आप तय करते हैं।",
  "Download updates in the background": "बैकग्राउंड में अपडेट डाउनलोड करें",
  "Downloads signed updates up to 256 MiB during the daily launch check. They stay in memory while Chausar is open. You review and install them yourself. Turn this off to stop a download. Manual downloads remain available.":
    "रोज़ ऐप खोलने की जाँच में 256 MiB तक के हस्ताक्षरित अपडेट डाउनलोड होते हैं। Chausar खुला रहने तक वे मेमोरी में रहते हैं। आप खुद देखकर इंस्टॉल करते हैं। डाउनलोड रोकने के लिए इसे बंद करें। आप खुद भी डाउनलोड कर सकते हैं।",
  "Downloading and verifying the update in the background…": "बैकग्राउंड में अपडेट डाउनलोड करके जाँच रहे हैं…",
  "The last automatic check failed. Check your connection and try again here.":
    "पिछली बार अपने आप अपडेट नहीं खोज सके। अपना इंटरनेट कनेक्शन जाँचें और यहाँ फिर से कोशिश करें।",
  "Automatic update checks are on.": "अपडेट की अपने आप जाँच चालू है।",
  "The update preference changed in another window. Review it and try again.":
    "अपडेट की सेटिंग दूसरी विंडो में बदली गई है। उसे देखकर फिर कोशिश करें।",
  "Chausar could not read or save the update preference.": "Chausar अपडेट की सेटिंग पढ़ या सहेज नहीं पाया।",
  "Chausar checks only when you ask.": "Chausar आपके कहने पर ही अपडेट खोजता है।",
  "Checking for updates…": "अपडेट खोज रहे हैं…",
  "Chausar is up to date.": "आपके पास Chausar का सबसे नया संस्करण है।",
  "Version {version} is available.": "संस्करण {version} उपलब्ध है।",
  "Install update": "अपडेट इंस्टॉल करें",
  "Install Chausar {version}?": "Chausar {version} इंस्टॉल करें?",
  "Close other windows and save your work. Chausar checks for active work before it installs and restarts.":
    "बाकी विंडो बंद करें और काम सहेजें। इंस्टॉल करके फिर शुरू होने से पहले Chausar जाँचता है कि कोई काम चल तो नहीं रहा।",
  "Close the other Chausar windows and keep this one open.": "Chausar की बाकी विंडो बंद करें और इसे खुला रखें।",
  "Finish computer control before restarting.": "फिर शुरू करने से पहले कंप्यूटर का नियंत्रण छोड़ें।",
  "Finish or cancel sign-in before restarting.": "फिर शुरू करने से पहले साइन इन पूरा करें या रद्द करें।",
  "Chausar is still working. Your update is ready when the work finishes.":
    "Chausar में अभी काम चल रहा है। काम पूरा होते ही आप अपडेट इंस्टॉल कर सकते हैं।",
  "Chausar could not check for active work. Try again when the engine is available.":
    "Chausar चालू काम की जाँच नहीं कर पाया। इंजन उपलब्ध होने पर फिर कोशिश करें।",
  "A chat has a local file, an unsaved draft or a message awaiting confirmation. Review it before restarting.":
    "किसी चैट में इस डिवाइस की फ़ाइल है, ड्राफ़्ट सहेजा नहीं गया है या संदेश की पुष्टि बाकी है। फिर शुरू करने से पहले उसे देख लें।",
  "Finish recording or listening before restarting.": "फिर शुरू करने से पहले रिकॉर्डिंग या सुनना पूरा कर लें।",
  "Update installed. Quit and reopen Chausar when you finish working.":
    "अपडेट इंस्टॉल हो गया। काम पूरा होने पर Chausar बंद करके फिर खोलें।",
  "Waiting for work to finish. Chausar will install and restart while this screen stays open.":
    "काम पूरा होने का इंतज़ार है। यह स्क्रीन खुली रही तो Chausar अपडेट इंस्टॉल करके फिर शुरू होगा।",
  "Checking for active work before installation…": "इंस्टॉल करने से पहले चालू काम की जाँच हो रही है…",
  "Removing the download…": "डाउनलोड हटा रहे हैं…",
  "Version {version} is verified and ready.": "संस्करण {version} की जाँच हो गई है और वह तैयार है।",
  "Stop waiting": "इंतज़ार रोकें",
  "Remove download": "डाउनलोड हटाएँ",
  "Restart when work finishes": "काम पूरा होने पर फिर शुरू करें",
  "Download update": "अपडेट डाउनलोड करें",
  "Install and restart": "इंस्टॉल करके फिर शुरू करें",
  "Downloading and verifying the update…": "अपडेट डाउनलोड करके जाँच रहे हैं…",
  "Restarting Chausar…": "Chausar फिर से शुरू हो रहा है…",
  "An update check, download or installation is already in progress. Try again shortly.":
    "अपडेट की जाँच, डाउनलोड या इंस्टॉल पहले से चल रहा है। थोड़ी देर में फिर कोशिश करें।",
  "The update changed. Check again to review the new version.":
    "अपडेट बदल गया है। नया संस्करण देखने के लिए फिर से खोजें।",
  "The update details could not be verified. Nothing was installed.":
    "अपडेट की जानकारी की पुष्टि नहीं हुई। कुछ इंस्टॉल नहीं किया गया।",
  "Chausar could not verify or install this update. Check again before retrying.":
    "Chausar इस अपडेट की पुष्टि या इसे इंस्टॉल नहीं कर सका। फिर कोशिश करने से पहले अपडेट खोजें।",
  "Could not check for updates. Check your connection and try again.":
    "अपडेट नहीं खोज सके। अपना इंटरनेट कनेक्शन जाँचकर फिर कोशिश करें।",
  "This code is no longer active.": "यह कोड अब काम नहीं करता।",
  "Forget this login?": "सहेजा हुआ लॉगिन हटाएँ?",
  "Sign out of this device?": "इस डिवाइस से साइन आउट करें?",
  "This removes the saved login here. Ask the owner to remove the device too, so copies of the login stop working.":
    "यहाँ से सहेजा गया लॉगिन हट जाएगा। इसकी दूसरी कॉपी भी न चल सके, इसके लिए मालिक से डिवाइस हटाने को कहें।",
  "This signs you out of all tabs using this login. Ask the owner for a new code to come back.":
    "इस लॉगिन वाले सभी टैब से आप साइन आउट हो जाएँगे। लौटने के लिए मालिक से नया कोड माँगें।",
  "Forget login": "लॉगिन हटाएँ",
  "Sign-out was not confirmed. Try again, or forget the login here.":
    "साइन आउट की पुष्टि नहीं हुई। दोबारा कोशिश करें या यहाँ से लॉगिन हटाएँ।",
  "Your access": "आपकी पहुँच",
  "You can manage access and read every workspace, including personal spaces.":
    "आप सबकी पहुँच तय कर सकते हैं और निजी कार्यक्षेत्रों सहित हर कार्यक्षेत्र पढ़ सकते हैं।",
  "You can work with agents. Only an owner can change access or limits.":
    "आप एजेंटों के साथ काम कर सकते हैं। सिर्फ़ मालिक पहुँच या सीमाएँ बदल सकते हैं।",
  "You can read shared work. Ask the owner for member access to make changes.":
    "आप साझा काम पढ़ सकते हैं। बदलाव करने के लिए मालिक से सदस्य बनने की अनुमति माँगें।",
  "Who else can see {name}?": "{name} को और कौन देख सकता है?",
  "Owners can read all chats and files. Other devices with access are listed below.":
    "मालिक सभी बातचीत और फ़ाइलें पढ़ सकते हैं। पहुँच वाले दूसरे डिवाइस नीचे दिए हैं।",
  "Other devices with access": "पहुँच वाले दूसरे डिवाइस",
  "No other members or viewers here.": "यहाँ कोई और सदस्य या दर्शक नहीं है।",
  "Workspaces shared with you": "आपके साथ साझा किए गए कार्यक्षेत्र",
  "Every workspace, including new ones": "सभी कार्यक्षेत्र, नए भी",
  "Your workspaces": "आपके कार्यक्षेत्र",
  "Open now": "अभी खुला है",
  "Unused codes": "बचे हुए कोड",
  "Codes can only be seen when created. Cancel one here to stop it working.":
    "कोड सिर्फ़ बनाते समय दिखाई देते हैं। कोई कोड रोकने के लिए उसे यहाँ रद्द करें।",
  "Unknown workspace": "अनजान कार्यक्षेत्र",
  "New device": "नया डिवाइस",
  "Cancel code": "कोड रद्द करें",
  "Saved teams": "सहेजी हुई टीमें",
  "Restore the workspace first": "पहले कार्यक्षेत्र वापस लाएँ",
  "Both connected": "दोनों जुड़ गए",
  "Cancel unused codes first": "पहले बचे हुए कोड रद्द करें",
  "Create new": "नया बनाएं",
  "Choose only spaces from a previous setup. A selected space includes all its existing chats, dashboards and files.":
    "सिर्फ़ पिछली तैयारी के कार्यक्षेत्र चुनें। इनमें सभी पुरानी बातचीत, डैशबोर्ड और फ़ाइलें शामिल हैं।",
  "Shared with both people": "दोनों के साथ साझा",
  "Personal space for {name}": "{name} का निजी कार्यक्षेत्र",
  "Choose a different personal workspace for each member.": "हर सदस्य के लिए अलग निजी कार्यक्षेत्र चुनें।",
  "I checked who will see the existing work in these spaces.":
    "मैंने जाँच लिया है कि इन कार्यक्षेत्रों का पुराना काम किसे दिखेगा।",
  "Update Chausar to set up two people and review unused codes.":
    "दो लोगों की टीम बनाने और बचे हुए कोड जाँचने के लिए चौसर अपडेट करें।",
  "Recover an earlier setup": "पिछली तैयारी जारी रखें",
  "Confirm access and continue": "पहुँच की पुष्टि करके आगे बढ़ें",
  "Only members who have not joined need a new code. Each code works once for five minutes.":
    "सिर्फ़ बचे हुए सदस्यों के लिए नया कोड चाहिए। हर कोड पाँच मिनट में एक बार चलता है।",
  "Cancel any unused codes for every workspace before starting.":
    "शुरू करने से पहले हर कार्यक्षेत्र की पहुँच देने वाले बचे हुए कोड रद्द करें।",
  "Resume here or reopen your saved team in Phones and computers. Cancel any unused codes first.":
    "यहीं से जारी रखें या फ़ोन और कंप्यूटर में अपनी सहेजी टीम फिर खोलें। पहले बचे हुए कोड रद्द करें।",
  "{name} · Setting up {id}": "{name} · तैयारी जारी है {id}",
  "Other codes for every workspace also give access here. Let those codes expire first.":
    "सभी कार्यक्षेत्रों के दूसरे कोड से भी यहाँ पहुँच मिलेगी। पहले उन कोड की अवधि ख़त्म होने दें।",
  "Enter both names and a shared workspace name.": "दोनों लोगों के नाम और साझा कार्यक्षेत्र का नाम लिखें।",
  "Use up to 40 visible characters per name.": "हर नाम में ज़्यादा से ज़्यादा 40 दिखने वाले अक्षर रखें।",
  "Choose two different names.": "दो अलग नाम चुनें।",
  "Use a different name for the shared workspace.": "साझा कार्यक्षेत्र के लिए कोई और नाम चुनें।",
  "{name} · Personal": "{name} · निजी",
  "{name}’s notes": "{name} के नोट",
  "A member or viewer can see every workspace. Limit their access in Phones and computers before starting.":
    "कोई सदस्य या दर्शक सारे कार्यक्षेत्र देख सकता है। शुरू करने से पहले फ़ोन और कंप्यूटर में उनकी पहुँच सीमित करें।",
  "A workspace changed during setup. Check the workspaces before continuing.":
    "तैयारी के दौरान एक कार्यक्षेत्र बदल गया। आगे बढ़ने से पहले कार्यक्षेत्र जाँचें।",
  "A workspace named {name} already exists. Choose a new name. Existing work is never shared here.":
    "{name} नाम का कार्यक्षेत्र पहले से है। कोई नया नाम चुनें। यहाँ पुराना काम साझा नहीं होता।",
  "Check the workspaces before making codes.": "कोड बनाने से पहले कार्यक्षेत्र जाँचें।",
  "The last code may still be valid. Wait five minutes before trying again.":
    "पिछला कोड अभी भी चल सकता है। पाँच मिनट बाद फिर कोशिश करें।",
  "Chausar could not verify who would have access. No code was shared.":
    "चौसर पुष्टि नहीं कर पाया कि किसे पहुँच मिलेगी। कोई कोड साझा नहीं हुआ।",
  "A team of two": "दो लोगों की टीम",
  "Start with one shared workspace, two separate personal workspaces and a chat in each.":
    "एक साझा और दो अलग निजी कार्यक्षेत्र बनाएं। हर एक में एक बातचीत होगी।",
  "Set up two people": "दो लोगों के लिए तैयार करें",
  "Shared office": "साझा दफ़्तर",
  "Each member can work in the shared space and their own personal space. Owners can read all three, including the chats.":
    "हर सदस्य साझा और अपने निजी कार्यक्षेत्र में काम कर सकता है। मालिक तीनों कार्यक्षेत्र और उनमें हुई बातचीत पढ़ सकते हैं।",
  "Leave codes to expire": "कोड अपने आप ख़त्म होने दें",
  "Cancel unused codes": "बचे हुए कोड रद्द करें",
  "Resume setup": "तैयारी जारी रखें",
  "Renew expired codes": "ख़त्म हो चुके कोड फिर बनाएं",
  "Create spaces and codes": "कार्यक्षेत्र और कोड बनाएं",
  "First person": "पहला व्यक्ति",
  "Second person": "दूसरा व्यक्ति",
  "Only new workspaces are included. Both codes work once for five minutes. No messages will be sent.":
    "सिर्फ़ नए कार्यक्षेत्र शामिल हैं। हर कोड पाँच मिनट में एक बार चल सकता है। कोई संदेश नहीं भेजा जाएगा।",
  "Preparing chat": "बातचीत तैयार हो रही है",
  "Checking access and preparing your team…": "पहुँच जाँचकर टीम तैयार कर रहे हैं…",
  "Keep this window open until both join. Closing cancels unused codes and keeps the workspaces.":
    "दोनों के जुड़ने तक यह विंडो खुली रखें। बंद करने से बचे हुए कोड रद्द होंगे। कार्यक्षेत्र बने रहेंगे।",
  "Resume here to keep finished steps. Closing keeps workspaces already made.":
    "पूरे हो चुके कदम बचाने के लिए यहीं से जारी रखें। बंद करने पर बने हुए कार्यक्षेत्र रहेंगे।",
  "Some unused codes may still work until they expire.": "कुछ बचे हुए कोड समय ख़त्म होने तक चल सकते हैं।",
  "Give each code only to the named person. Open {address} in a separate browser profile or on their own device and enter the code.":
    "हर कोड उसी व्यक्ति को दें जिसका नाम है। अलग ब्राउज़र प्रोफ़ाइल या उनके डिवाइस पर {address} खोलकर कोड लिखें।",
  "This address only works on this computer. Use separate browser profiles here.":
    "यह पता इसी कंप्यूटर पर चलता है। यहाँ अलग ब्राउज़र प्रोफ़ाइल इस्तेमाल करें।",
  "Copy code for {name}": "{name} का कोड कॉपी करें",
  "Could not finish setup. Try again.": "तैयारी पूरी नहीं हो पाई। फिर कोशिश करें।",
  "This page will open when Chausar reconnects": "चौसर से फिर जुड़ने पर यह पन्ना खुलेगा",
  "Return to the open page": "पिछले पन्ने पर वापस जाएँ",
  "Installation requested. Check your device to finish.":
    "इंस्टॉल करने का अनुरोध किया गया। प्रक्रिया पूरी करने के लिए अपना डिवाइस जाँचें।",
  "No connection. This action was not sent.": "कनेक्शन नहीं है। यह अनुरोध नहीं भेजा गया।",
  "Check that the computer running Chausar is awake. If you use a private network, reconnect to it.":
    "जिस कंप्यूटर पर चौसर चल रहा है, उसे चालू रखें। निजी नेटवर्क इस्तेमाल करते हैं तो उससे फिर जुड़ें।",
  "Check Wi-Fi or mobile data, then try again.": "वाई-फ़ाई या मोबाइल डेटा जाँचकर फिर कोशिश करें।",
  "Automatic retries paused": "अपने आप फिर कोशिश करना रोक दिया गया है",
  "Next try in {n}s": "{n} सेकंड बाद फिर कोशिश होगी",
  "Connecting, try {n}": "जुड़ रहे हैं, कोशिश {n}",
  "Chausar is not responding": "चौसर से जवाब नहीं मिल रहा है",
  "This device is offline": "यह डिवाइस ऑफ़लाइन है",
  "Disconnected {time} ago. You can still read the open page. New actions wait for you to try again.":
    "{time} पहले कनेक्शन टूटा। खुला पन्ना अभी पढ़ सकते हैं। नए अनुरोध फिर से भेजने होंगे।",
  "No workspaces available": "कोई कार्यक्षेत्र उपलब्ध नहीं है",
  "Ask the owner to share a workspace with this device, then try again.":
    "मालिक से इस डिवाइस के साथ कार्यक्षेत्र साझा करने को कहें और फिर कोशिश करें।",
  "Chausar is installed on this device.": "चौसर इस डिवाइस पर इंस्टॉल है।",
  "Open Chausar over HTTPS to install it and get the offline recovery screen.":
    "चौसर इंस्टॉल करने और ऑफ़लाइन मदद पाने के लिए इसे HTTPS पर खोलें।",
  "In Safari, tap Share, then Add to Home Screen. Open the new icon and pair there if asked.":
    "Safari में शेयर दबाएँ, फिर होम स्क्रीन पर जोड़ें। नया आइकन खोलें और ज़रूरत हो तो वहाँ से डिवाइस जोड़ें।",
  "Open the browser menu and choose Install Chausar or Add to Home Screen. If neither is available, bookmark this page.":
    "ब्राउज़र के मेन्यू से चौसर इंस्टॉल करें या होम स्क्रीन पर जोड़ें चुनें। दोनों विकल्प न मिलें तो पन्ना बुकमार्क करें।",
  "Install Chausar": "चौसर इंस्टॉल करें",
  "How to install Chausar": "चौसर कैसे इंस्टॉल करें",
  "Connection on this device": "इस डिवाइस का कनेक्शन",
  "Connected to {name}": "{name} से जुड़े हैं",
  "Waiting for {name}": "{name} का इंतज़ार है",
  "Check connection": "कनेक्शन जाँचें",
  "Chausar answered in {n} ms": "चौसर ने {n} मिलीसेकंड में जवाब दिया",
  "If you lose the connection, keep this page open to read it. Reopening private work requires a connection.":
    "कनेक्शन टूटने पर पढ़ने के लिए पन्ना खुला रखें। निजी काम दोबारा खोलने के लिए कनेक्शन ज़रूरी है।",
  "Ask about screen from any app": "किसी भी ऐप से स्क्रीन के बारे में पूछें",
  "Read selected text": "चुना हुआ पाठ पढ़कर सुनाएँ",
  "Drag to select an area. Esc cancels. Review and cover private details before sending.":
    "हिस्सा चुनने के लिए खींचें। रद्द करने के लिए Esc दबाएँ। भेजने से पहले निजी जानकारी जाँचें और ढकें।",
  "This shortcut is unavailable. Check other apps or try a different combination.":
    "यह शॉर्टकट उपलब्ध नहीं है। दूसरे ऐप जाँचें या कुंजियों का दूसरा मेल आज़माएँ।",
  "Quit Chausar to release this shortcut.": "शॉर्टकट को खाली करने के लिए Chausar बंद करें।",
  "The shortcut setting could not be saved on this computer.": "इस कंप्यूटर पर शॉर्टकट की सेटिंग सहेजी नहीं जा सकी।",
  "Unlock this computer and drag over a smaller area on one screen.":
    "कंप्यूटर का लॉक खोलें और एक स्क्रीन पर खींचकर छोटा हिस्सा चुनें।",
  "On Windows, press Tab to switch screens before dragging. Press Esc to cancel. Selection needs Windows PowerShell and an unlocked desktop.":
    "Windows पर खींचने से पहले स्क्रीन बदलने के लिए Tab दबाएँ। रद्द करने के लिए Esc दबाएँ। इसके लिए Windows PowerShell ज़रूरी है और डेस्कटॉप का लॉक खुला होना चाहिए।",
  "On Linux, selection needs an unlocked local X11 session with loginctl, slop and maim. Wayland is not supported.":
    "Linux पर हिस्सा चुनने के लिए स्थानीय X11 सत्र का लॉक खुला होना चाहिए और loginctl, slop और maim ज़रूरी हैं। यह सुविधा Wayland पर उपलब्ध नहीं है।",

  // AI
  "In use": "इस्तेमाल में",
  "Add your own": "अपना जोड़ें",
  "What agents use": "एजेंट क्या इस्तेमाल करें",
  "If that does not answer": "अगर वह जवाब न दे",
  "Work may then be sent to it as well.": "तब काम उसे भी भेजा जा सकता है।",
  "Wait until it does": "जवाब आने तक रुकें",
  "Use {name}": "{name} इस्तेमाल करें",
  "Last 30 days": "पिछले 30 दिन",
  "Show by": "इसके अनुसार दिखाएँ",
  "{n} tokens": "{n} टोकन",
  "No price given": "कीमत नहीं बताई गई",
  "{name} answered": "{name} ने जवाब दिया",
  "Add your own AI": "अपना AI जोड़ें",
  "Fill in both first": "पहले दोनों भरें",
  "Add and test": "जोड़ें और परखें",
  "A server": "सर्वर",
  "A program": "प्रोग्राम",
  Command: "कमांड",
  "It must speak OpenAI’s Chat Completions.": "यह OpenAI के Chat Completions पर चलता हो।",
  "It must speak the Agent Client Protocol.": "यह Agent Client Protocol पर चलता हो।",
  "1 piece of work": "1 काम",
  "{n} pieces of work": "{n} काम",
  // Backup and data
  "Backup and data": "बैकअप और डेटा",
  "Back up the data": "डेटा का बैकअप लें",
  "A copy of the data of every workspace, kept where Chausar runs. The files are not in it.":
    "हर वर्कस्पेस के डेटा की कॉपी, वहीं रखी जाती है जहाँ Chausar चलता है। फ़ाइलें इसमें नहीं हैं।",
  "Back up now": "अभी बैकअप लें",
  "Saved {size} to": "{size} यहाँ सहेजा गया",
  "Take one workspace with you": "एक कार्यक्षेत्र साथ ले जाएँ",
  "Export it": "फ़ाइल बनाएँ",
  "One file with everything in {name}, files and pictures included, to bring in on another Chausar. Keys and passwords never go along.":
    "{name} की हर चीज़, फ़ाइलों और तस्वीरों समेत, एक फ़ाइल में, किसी दूसरे Chausar में लाने के लिए। कुंजियाँ और पासवर्ड कभी साथ नहीं जाते।",
  "What stays here:": "जो यहीं रहता है:",
  "Making the file. A large workspace takes a while.": "फ़ाइल बन रही है। बड़े कार्यक्षेत्र में कुछ समय लगता है।",
  "{size} with {n} records and {files} files. If it did not download, ":
    "{size}, {n} रिकॉर्ड और {files} फ़ाइलें। अगर डाउनलोड नहीं हुई, तो ",
  "download it here": "यहाँ से डाउनलोड करें",
  "1 file was already missing here and is not in it.": "1 फ़ाइल यहाँ पहले से नहीं थी, इसलिए उसमें नहीं है।",
  "{n} files were already missing here and are not in it.": "{n} फ़ाइलें यहाँ पहले से नहीं थीं, इसलिए उसमें नहीं हैं।",
  "Bring in a workspace": "कार्यक्षेत्र लाएँ",
  "A file exported from another Chausar. It arrives asleep: nothing in it acts until you have seen what would start and switched it on.":
    "किसी दूसरे Chausar से बनी फ़ाइल। यह सोई हुई आती है: जब तक आप देखकर चालू न करें कि क्या शुरू होगा, इसमें कुछ नहीं चलता।",
  "Choose the file": "फ़ाइल चुनें",
  "Sending {name}": "{name} भेजी जा रही है",
  "Checking the whole file": "पूरी फ़ाइल जाँची जा रही है",
  Made: "बनी",
  Records: "रिकॉर्ड",
  "Files and pictures": "फ़ाइलें और तस्वीरें",
  "1, {size}": "1, {size}",
  "{n}, {size}": "{n}, {size}",
  "This workspace is here already, so it cannot be brought in again.":
    "यह कार्यक्षेत्र यहाँ पहले से है, इसलिए दोबारा नहीं लाया जा सकता।",
  "Bring it in": "इसे लाएँ",
  "{name} is here, asleep until you switch it on": "{name} आ गया है, आपके चालू करने तक सोया रहेगा",
  // Arrival
  "Switched off unless you keep it": "बंद रहेगा, जब तक आप इसे रखें नहीं",
  "Asks you first unless you keep it": "पहले आपसे पूछेगा, जब तक आप इसे रखें नहीं",
  "No longer counts unless you keep it": "अब मान्य नहीं, जब तक आप इसे रखें नहीं",
  "Goes on as shown": "जैसा दिखाया, वैसा चलेगा",
  "{name} is switched on": "{name} चालू हो गया",
  "{name} is asleep": "{name} सोया हुआ है",
  "It came from another engine. Nothing in it runs, sends or answers until you switch it on.":
    "यह दूसरे इंजन से आया है। जब तक आप चालू न करें, इसमें कुछ नहीं चलता, भेजा जाता या जवाब देता।",
  "Its data is from before an update of Chausar, or was put back from an older copy. Nothing in it runs, sends or answers until you switch it on.":
    "इसका डेटा Chausar के अपडेट से पहले का है, या किसी पुरानी कॉपी से वापस लाया गया है। जब तक आप इसे चालू नहीं करते, इसमें न कुछ चलेगा, न कुछ भेजा जाएगा, न कोई जवाब आएगा।",
  // Put back from an older copy
  "This data was put back from an older copy": "यह डेटा किसी पुरानी कॉपी से वापस रखा गया है",
  "This data was opened in another place": "यह डेटा किसी दूसरी जगह खोला गया है",
  "It last ran in another place: another computer, or another folder on this one. Only one of the two may work with it, or messages could go out twice. If Chausar still runs there, stop it and remove the data there before you switch anything on here. Switching on here makes this place its own.":
    "यह पिछली बार किसी दूसरी जगह चला था: किसी दूसरे कंप्यूटर पर, या इसी कंप्यूटर के किसी दूसरे फ़ोल्डर में। दोनों में से केवल एक ही इसके साथ काम कर सकता है, नहीं तो संदेश दो बार जा सकते हैं। अगर वहाँ Chausar अब भी चल रहा है, तो यहाँ कुछ भी चालू करने से पहले उसे वहाँ बंद करें और वहाँ का डेटा हटा दें। यहाँ चालू करने से यह जगह इसकी अपनी हो जाती है।",
  "The newest change in it is from {when}.": "इसमें सबसे नया बदलाव {when} का है।",
  "It holds no changes at all.": "इसमें कोई बदलाव नहीं है।",
  "This computer had come as far as {when}.": "यह कंप्यूटर {when} तक पहुँच चुका था।",
  "This computer had no note of how far its data had come, so it cannot tell how old this copy is.":
    "इस कंप्यूटर के पास यह नोट नहीं था कि इसका डेटा कहाँ तक पहुँचा था, इसलिए यह नहीं बता सकता कि यह कॉपी कितनी पुरानी है।",
  "It is not the data this computer had before.": "यह वह डेटा नहीं है जो इस कंप्यूटर पर पहले था।",
  "Messages, payments and anything else that left after that may or may not have gone out. The receipts are not in this copy, so before you send something again, check whether it already arrived.":
    "उसके बाद निकले संदेश, भुगतान और बाकी सब शायद गए हों, शायद नहीं। उनकी रसीदें इस कॉपी में नहीं हैं, इसलिए कुछ दोबारा भेजने से पहले देख लें कि वह पहले ही पहुँच तो नहीं गया।",
  "Kept as they were most recently: people forgotten, do-not-contact entries, consents, devices and their access, rules and their limits, saved sign-ins, invoice numbers.":
    "जैसे सबसे हाल में थे वैसे रखे गए: भुलाए गए लोग, संपर्क न करने की सूची, सहमतियाँ, डिवाइस और उनकी पहुँच, नियम और उनकी सीमाएँ, सहेजे गए साइन-इन, इनवॉइस नंबर।",
  "Some later decisions could not be put back over this copy:": "बाद के कुछ फ़ैसले इस कॉपी पर वापस नहीं रखे जा सके:",
  "1 row of {table}": "{table} की 1 पंक्ति",
  "{n} rows of {table}": "{table} की {n} पंक्तियाँ",
  "These may include people who asked not to be contacted, consents taken back or people forgotten. Check them before you switch it on, because nothing here stops a message to them.":
    "इनमें वे लोग हो सकते हैं जिन्होंने संपर्क न करने को कहा, वापस ली गई सहमतियाँ या भुलाए गए लोग। चालू करने से पहले इन्हें जाँच लें, क्योंकि यहाँ कुछ भी उन्हें संदेश जाने से नहीं रोकता।",
  "Earlier approvals no longer count unless you keep them below.":
    "पहले की मंज़ूरियाँ अब मान्य नहीं, जब तक आप नीचे उन्हें रखें नहीं।",
  "Nothing in it would start by itself.": "इसमें अपने-आप कुछ शुरू नहीं होगा।",
  "1 thing would start": "1 चीज़ शुरू होगी",
  "{n} things would start": "{n} चीज़ें शुरू होंगी",
  "Next on {when}": "अगली बार {when}",
  "Keep as it was": "जैसा था वैसा रखें",
  "Keep everything as it was": "सब कुछ जैसा था वैसा रखें",
  "Not checked, so it may also start things: {parts}": "जाँचा नहीं गया, इसलिए ये भी कुछ शुरू कर सकते हैं: {parts}",
  "Something changed since you looked.": "आपके देखने के बाद कुछ बदल गया।",
  "Look at the list again.": "सूची फिर से देखें।",
  "Switch it on": "चालू करें",
  "This Chausar": "यह Chausar",
  Version: "संस्करण",
  "Its data": "इसका डेटा",
  "Free space": "खाली जगह",
  Memory: "मेमोरी",
  "Hide the log": "लॉग छिपाएँ",
  "Show the log": "लॉग दिखाएँ",
  "Back up or export": "बैकअप लें या फ़ाइल बनाएँ",
  "Connect a phone or another computer": "फ़ोन या दूसरा कंप्यूटर जोड़ें",
  // Phones and computers
  "Phones and computers": "फ़ोन और कंप्यूटर",
  "Paired with this Chausar": "इस Chausar से जुड़े",
  "Only this computer so far. Add your phone to answer from anywhere.":
    "अभी सिर्फ़ यह कंप्यूटर। कहीं से भी जवाब देने के लिए अपना फ़ोन जोड़ें।",
  "{name} was removed": "{name} हटा दिया गया",
  "It is signed out at once. It can only come back with a new code.":
    "यह तुरंत साइन आउट हो जाएगा। फिर सिर्फ़ नए कोड से जुड़ सकेगा।",
  "Change {name}": "{name} बदलें",
  "It can": "यह कर सकता है",
  "{name} is connected": "{name} जुड़ गया",
  "It can: {what}.": "यह कर सकता है: {what}।",
  "Make a code": "कोड बनाएँ",
  "What it can do": "यह क्या कर सकता है",
  "That code has run out.": "उस कोड का समय खत्म हो गया।",
  "Make a new one": "नया बनाएँ",
  "Right now only this computer can open Chausar. To use a phone, start it like this on a network you trust:":
    "अभी सिर्फ़ यह कंप्यूटर Chausar खोल सकता है। फ़ोन के लिए, भरोसे वाले नेटवर्क पर इसे ऐसे चलाएँ:",
  "For another browser on this computer, use this code.": "इसी कंप्यूटर के दूसरे ब्राउज़र के लिए यह कोड इस्तेमाल करें।",
  "Code to scan with the camera": "कैमरे से स्कैन करने का कोड",
  "Scan it with the phone’s camera, or open {address} and type": "फ़ोन के कैमरे से स्कैन करें, या {address} खोलकर लिखें",
  "Copy the link": "लिंक कॉपी करें",
  "Waiting. The code works for {n} more minutes.": "इंतज़ार है। कोड {n} मिनट और चलेगा।",
  "Other Chausars this device can open": "दूसरे Chausar जो यह डिवाइस खोल सकता है",
  Forget: "भूल जाएँ",
  "Sees every workspace and can do all you can, including pairing others.":
    "हर कार्यक्षेत्र देखता है और जो आप कर सकते हैं वह सब, दूसरे डिवाइस जोड़ना भी।",
  "Work with it": "इसके साथ काम करना",
  "Sees the workspaces you choose, talks to agents and does the work there. Deletes nothing for good: moving to the trash, archiving and pausing still work. Changes no limits, answers no requests, adds no agents and changes no settings.":
    "आपके चुने कार्यक्षेत्र देखता है, वहाँ एजेंटों से बात और काम करता है। कुछ हमेशा के लिए नहीं मिटाता: ट्रैश में डालना, संग्रह करना और रोकना चलता है। सीमाएँ नहीं बदलता, अनुरोधों का जवाब नहीं देता, एजेंट नहीं जोड़ता और सेटिंग नहीं बदलता।",
  "Look only": "सिर्फ़ देखना",
  "Sees the workspaces you choose and only looks.": "आपके चुने कार्यक्षेत्र देखता है, और सिर्फ़ देखता है।",
  "Which workspaces they see": "वे कौन-से कार्यक्षेत्र देखें",
  "Every workspace, also ones you make later": "हर कार्यक्षेत्र, बाद में बनने वाले भी",
  "They will see every workspace and can do all you can.":
    "वे हर कार्यक्षेत्र देखेंगे और जो आप कर सकते हैं वह सब कर सकेंगे।",
  "They will see every workspace, also the ones you make later.": "वे हर कार्यक्षेत्र देखेंगे, बाद में बनने वाले भी।",
  "Choose at least one workspace.": "कम से कम एक कार्यक्षेत्र चुनें।",
  "They will see {names} and nothing of your other {n} workspaces.":
    "वे {names} देखेंगे, और आपके बाकी {n} कार्यक्षेत्रों का कुछ नहीं।",
  "They will see {names}.": "वे {names} देखेंगे।",
  "Every workspace": "हर कार्यक्षेत्र",
  "Every workspace, as paired before you could choose": "हर कार्यक्षेत्र, क्योंकि यह चुनने की सुविधा से पहले जुड़ा था",
  "No workspace": "कोई कार्यक्षेत्र नहीं",
  "Workspaces it sees": "यह कौन-से कार्यक्षेत्र देखे",
  "What {name} sees": "{name} क्या देखता है",
  "It reconnects at once and sees only what you chose.": "यह तुरंत दोबारा जुड़ेगा और सिर्फ़ वही देखेगा जो आपने चुना।",
  "It sees: {what}.": "यह देखता है: {what}।",
  "Connected now": "अभी जुड़ा है",
  // This device
  "This device": "यह डिवाइस",
  Look: "रूप",
  Appearance: "रंग",
  "Same as computer": "कंप्यूटर जैसा",
  "Each connected computer keeps its own choice.": "हर जुड़े कंप्यूटर की अपनी पसंद रहती है।",
  Light: "हल्का",
  Dark: "गहरा",
  "Text size": "अक्षरों का आकार",
  Small: "छोटा",
  Large: "बड़ा",
  Largest: "सबसे बड़ा",
  Writing: "लिखना",
  "Enter sends the message": "Enter दबाने पर संदेश भेजें",
  "Sort chats": "चैट का क्रम",
  "Oldest created first": "पहले बनी चैट सबसे ऊपर",
  "Separate unread group": "अपठित चैट का अलग समूह",
  "Unread first": "अपठित चैट पहले",
  "Pinned chats stay first. This choice applies across workspaces in this app or browser profile.":
    "पिन की गई चैट सबसे पहले रहती हैं। यह विकल्प इस ऐप या ब्राउज़र प्रोफ़ाइल के सभी कार्यस्थलों पर लागू होता है।",
  "This computer uses Recent activity until its engine supports the selected order.":
    "जब तक इस कंप्यूटर का इंजन चुना हुआ क्रम नहीं अपना सकता, चैट हाल की गतिविधि के क्रम में दिखेंगी।",
  "Shift and Enter makes a new line.": "Shift और Enter से नई पंक्ति बनती है।",
  "Enter makes a new line.": "Enter से नई पंक्ति बनती है।",
  Notices: "सूचनाएँ",
  "Applies to notices on this computer.": "यह सेटिंग इस कंप्यूटर की सूचनाओं पर लागू होती है।",
  "Allow notifications on this device and try again.": "इस डिवाइस पर सूचनाओं को अनुमति दें और फिर कोशिश करें।",
  "The test failed. Check this device’s notification settings and try again.":
    "नमूना नहीं भेज सके। इस डिवाइस की सूचना सेटिंग जाँचें और फिर कोशिश करें।",
  "The browser reports that it showed the test notice.": "ब्राउज़र के अनुसार नमूना सूचना दिखाई गई।",
  "Chausar could not confirm the test. Check this device’s notifications.":
    "नमूने की पुष्टि नहीं हो सकी। इस डिवाइस की सूचनाएँ देखें।",
  "Test requested on this device. If no test appears, allow Chausar notifications in system settings.":
    "इस डिवाइस पर नमूना दिखाने का अनुरोध किया है। अगर नहीं दिखा तो सिस्टम सेटिंग में Chausar की सूचनाओं को अनुमति दें।",
  "Sample notice": "नमूना सूचना",
  "Preview size": "झलक का आकार",
  Desktop: "डेस्कटॉप",
  "Work finished · Sample shop": "काम पूरा हुआ · नमूना दुकान",
  "Friday’s stock list": "शुक्रवार के स्टॉक की सूची",
  "This is only a size preview. Nothing goes to a phone.": "यह सिर्फ़ आकार की झलक है। फ़ोन पर कुछ नहीं भेजा जाता।",
  "This example uses made-up work. Your device controls how notices look.":
    "यह काल्पनिक उदाहरण है। सूचना कैसी दिखेगी, यह आपके डिवाइस पर निर्भर है।",
  "Notices are blocked. Allow Chausar notifications in system settings.":
    "सूचनाएँ बंद हैं। सिस्टम सेटिंग में Chausar की सूचनाओं को अनुमति दें।",
  "System notification permission is unavailable. Reopen the installed app and try again.":
    "सूचनाओं की अनुमति नहीं जाँच सके। इंस्टॉल किया गया ऐप फिर खोलकर कोशिश करें।",
  "Allow notices on this computer": "इस कंप्यूटर पर सूचनाओं को अनुमति दें",
  "Sound when work finishes": "काम पूरा होने पर आवाज़ बजाएँ",
  "Only for finished work your agent and chat settings allow.":
    "सिर्फ़ तब जब एजेंट और चैट की सेटिंग में काम पूरा होने की सूचना चालू हो।",
  "Sound for other notices": "दूसरी सूचनाओं पर आवाज़ बजाएँ",
  "Includes questions, approvals and reminders.": "इसमें सवाल, मंज़ूरी के अनुरोध और याद दिलाने वाली सूचनाएँ शामिल हैं।",
  "System sounds are off for Chausar. Allow sounds in notification settings.":
    "सिस्टम में Chausar की आवाज़ बंद है। सूचना सेटिंग में आवाज़ की अनुमति दें।",
  "Quiet hours apply to workspace notices. Your device controls the sound and volume.":
    "शांत समय में कार्यक्षेत्र की सूचनाएँ रुकी रहती हैं। आवाज़ और उसकी तीव्रता डिवाइस की सेटिंग पर निर्भर हैं।",
  "Test on this device only": "सिर्फ़ इस डिवाइस पर जाँचें",
  "Notice to test": "जाँच के लिए सूचना",
  "Work finished": "काम पूरा हुआ",
  "Other notices": "दूसरी सूचनाएँ",
  "This test asks your device to play a sound.": "इस जाँच में डिवाइस से आवाज़ बजाने का अनुरोध किया जाएगा।",
  "This test requests a silent notice.": "इस जाँच में बिना आवाज़ की सूचना का अनुरोध किया जाएगा।",
  "Chausar could not confirm your notice settings. Focus this window and try again.":
    "सूचनाओं की सेटिंग की पुष्टि नहीं हो सकी। इस विंडो पर वापस आकर फिर कोशिश करें।",
  "Checking this device…": "इस डिवाइस की जाँच हो रही है…",
  "Show notice previews": "सूचना की झलक दिखाएँ",
  "Previews may reveal workspace names, requests and messages on your lock screen.":
    "लॉक स्क्रीन पर कार्यक्षेत्र के नाम, अनुरोध और संदेश दिख सकते हैं।",
  "Pause notices": "सूचनाएँ रोकें",
  "Paused until {time}": "{time} तक रुकी हैं",
  "Resume notices": "सूचनाएँ फिर चालू करें",
  "8 hours": "8 घंटे",
  "15 minutes": "15 मिनट",
  "Open Chausar to see the update.": "अपडेट देखने के लिए Chausar खोलें।",
  "Tell me when something needs me": "जब मेरी ज़रूरत हो तो बताएँ",
  "This browser cannot show notices.": "यह ब्राउज़र सूचनाएँ नहीं दिखा सकता।",
  "Notices are blocked for this site. Allow them in the browser’s settings first.":
    "इस साइट की सूचनाएँ बंद हैं। पहले ब्राउज़र की सेटिंग में अनुमति दें।",
  "Only while Chausar is open in the background.": "सिर्फ़ तब जब Chausar पीछे खुला हो।",
  "Send a test notice": "परीक्षण सूचना भेजें",
  "This is a test": "यह एक परीक्षण है",
  "A notice from Chausar looks like this.": "Chausar की सूचना ऐसी दिखती है।",
  "Each agent says when it may tell you, on its page under Details.":
    "हर एजेंट के पेज पर “विवरण” में तय होता है कि वह आपको कब बताए।",
  // Workspace
  Workspace: "कार्यक्षेत्र",
  "Archive {name}?": "{name} को संग्रह में रखें?",
  "Its agents stop and it leaves the list. Nothing is deleted, and you can bring it back here.":
    "इसके एजेंट रुक जाएँगे और यह सूची से हट जाएगा। कुछ मिटेगा नहीं, और आप इसे यहीं से वापस ला सकते हैं।",
  Currency: "मुद्रा",
  "Time zone": "समय क्षेत्र",
  "Archive this workspace": "यह कार्यक्षेत्र संग्रह में रखें",
  // Shortcuts
  Shortcuts: "शॉर्टकट",
  "Reset all shortcuts": "सभी शॉर्टकट रीसेट करें",
  "Reset the shortcut for {name}": "{name} का शॉर्टकट रीसेट करें",
  "Fixed shortcuts": "तय शॉर्टकट",
  "Stop everything agents are doing": "एजेंटों के सभी काम रोकें",
  "Choose a shortcut, then press the new keys. Press Esc to cancel. Changes apply on this device.":
    "शॉर्टकट चुनें, फिर नई कुंजियाँ दबाएँ। रद्द करने के लिए Esc दबाएँ। बदलाव इसी डिवाइस पर लागू होंगे।",
  "Use Cmd, Ctrl or Alt with another key, or press a function key.":
    "किसी दूसरी कुंजी के साथ Cmd, Ctrl या Alt दबाएँ, या कोई फ़ंक्शन कुंजी दबाएँ।",
  "This shortcut is reserved. Try another combination.": "यह शॉर्टकट आरक्षित है। दूसरी कुंजियाँ आज़माएँ।",
  "Already used by “{name}”.": "“{name}” में पहले से इस्तेमाल है।",
  "Change the shortcut for {name}": "{name} का शॉर्टकट बदलें",
  "Press keys": "कुंजियाँ दबाएँ",
  Set: "तय करें",
  "No shortcut for {name}": "{name} का शॉर्टकट हटाएँ",
  "Only the owner can change these.": "इन्हें सिर्फ़ मालिक बदल सकते हैं।",
  "Only people who may work here can back up.": "बैकअप सिर्फ़ वही ले सकते हैं जो यहाँ काम कर सकते हैं।",
  "Backed up and checked": "बैकअप बन गया और जाँच लिया",
  Backups: "बैकअप",
  "A copy of the data and the files of every workspace, kept where Chausar runs. One is made every day and the last seven are kept. Passwords stay locked with this computer's key, and sign-ins are not copied.":
    "हर वर्कस्पेस के डेटा और फ़ाइलों की कॉपी, वहीं रखी जाती है जहाँ Chausar चलता है। हर दिन एक बनती है और आख़िरी सात रखी जाती हैं। पासवर्ड इस कंप्यूटर की चाबी से बंद रहते हैं, और साइन-इन कॉपी नहीं होते।",
  "Data only, without files": "सिर्फ़ डेटा, फ़ाइलों के बिना",
  Holds: "इसमें है",
  "The data only. The files stay as they are when it is brought back.":
    "सिर्फ़ डेटा। इसे वापस लाने पर फ़ाइलें जैसी हैं वैसी ही रहती हैं।",
  "The data and one file": "डेटा और एक फ़ाइल",
  "The data and {n} files": "डेटा और {n} फ़ाइलें",
  "This backup was made before files were part of backups: it brings back the data only, and the files stay as they are now.":
    "यह बैकअप तब बना था जब फ़ाइलें बैकअप में नहीं आती थीं: यह सिर्फ़ डेटा वापस लाता है, और फ़ाइलें अभी जैसी हैं वैसी ही रहती हैं।",
  "Only the owner can see and bring back backups.": "बैकअप सिर्फ़ मालिक देख और वापस ला सकते हैं।",
  "Made just before a backup was brought back": "एक बैकअप वापस लाने से ठीक पहले बना",
  "No backups yet": "अभी कोई बैकअप नहीं",
  "Backup from {when}": "{when} का बैकअप",
  "Check it": "जाँचें",
  "Bring back the backup from {when}?": "{when} का बैकअप वापस लाएँ?",
  "A backup of your current data and files is made first, so you can go back to it.":
    "पहले आपके मौजूदा डेटा और फ़ाइलों का बैकअप बनेगा, ताकि आप उन्हें वापस ला सकें।",
  "This permanently deletes saved browser sign-ins across all workspaces on the computer running Chausar. Backups cannot recover them. You will need to enter the usernames and passwords again.":
    "जिस कंप्यूटर पर Chausar चलता है, उसके सभी कार्यस्थानों से सहेजे गए ब्राउज़र साइन-इन हमेशा के लिए मिट जाएँगे। उन्हें बैकअप से वापस नहीं लाया जा सकता। आपको उपयोगकर्ता नाम और पासवर्ड फिर से भरने होंगे।",
  "Bring this back": "इसे वापस लाएँ",
  Size: "आकार",
  "Damaged: it cannot be brought back.": "ख़राब है: इसे वापस नहीं लाया जा सकता।",
  "Whole and unchanged, checked {when}": "पूरा और बिना बदलाव के, {when} जाँचा",
  "Not checked yet. It is checked again before it is brought back.":
    "अभी जाँचा नहीं। वापस लाने से पहले यह फिर जाँचा जाता है।",
  "What would be lost": "क्या खो जाएगा",
  "The last one {when}.": "आख़िरी {when}।",
  "Nothing was changed after this backup.": "इस बैकअप के बाद कुछ नहीं बदला।",
  "Chausar is stopping to bring it back. It starts again by itself.":
    "इसे वापस लाने के लिए Chausar रुक रहा है। यह अपने आप फिर शुरू होगा।",
  "Bringing the backup back. Chausar stops and starts again; this takes a moment.":
    "बैकअप वापस आ रहा है। Chausar रुककर फिर शुरू होता है; इसमें थोड़ा समय लगता है।",
  "Your data is as it was on {when}.": "आपका डेटा वैसा है जैसा {when} को था।",
  "Your data and files from just before the restore are kept in a backup.":
    "बैकअप वापस लाने से ठीक पहले का आपका डेटा और फ़ाइलें एक बैकअप में रखी गई हैं।",
  "The backup was not brought back": "बैकअप वापस नहीं आया",
  "Nothing was changed.": "कुछ नहीं बदला।",
  "Go back to how it was just before?": "ठीक पहले जैसा था, वैसा कर दें?",
  "This brings back the backup made just before the last restore.":
    "इससे वह बैकअप वापस आएगा जो पिछला बैकअप वापस लाने से ठीक पहले बना था।",
  "Go back to how it was": "पहले जैसा कर दें",
  "Go back": "वापस जाएँ",
  "One change made since then will be gone.": "तब से हुआ एक बदलाव चला जाएगा।",
  "{n} changes made since then will be gone.": "तब से हुए {n} बदलाव चले जाएँगे।",
  "One change was made after this backup.": "इस बैकअप के बाद एक बदलाव हुआ।",
  "{n} changes were made after this backup.": "इस बैकअप के बाद {n} बदलाव हुए।",
  "One other change": "एक और बदलाव",
  "{n} other changes": "{n} और बदलाव",
  Checked: "जाँचा हुआ",
  "Not checked yet": "अभी जाँचा नहीं",
  Damaged: "ख़राब",
  Done: "हो गया",
  "One message": "एक संदेश",
  "{n} messages": "{n} संदेश",
  "One conversation": "एक बातचीत",
  "{n} conversations": "{n} बातचीत",
  "One customer record": "एक ग्राहक रिकॉर्ड",
  "{n} customer records": "{n} ग्राहक रिकॉर्ड",
  "One file": "एक फ़ाइल",
  "{n} files": "{n} फ़ाइलें",
  "One task": "एक काम",
  "{n} tasks": "{n} काम",
  "One change to agents": "एजेंटों में एक बदलाव",
  "{n} changes to agents": "एजेंटों में {n} बदलाव",
  "One thing an agent noted": "एक बात जो एजेंट ने नोट की",
  "{n} things agents noted": "{n} बातें जो एजेंटों ने नोट कीं",
  "One change to workflows": "वर्कफ़्लो में एक बदलाव",
  "{n} changes to workflows": "वर्कफ़्लो में {n} बदलाव",
  "One invoice": "एक इनवॉइस",
  "{n} invoices": "{n} इनवॉइस",
  "The first one is made today, or now with Back up now.": 'पहला आज बनेगा, या अभी "अभी बैकअप लें" से।',
  "For this workspace, on every device. Times are in {zone}.":
    "इस वर्कस्पेस के लिए, हर डिवाइस पर। समय {zone} में हैं।",
  "Morning briefing": "सुबह की ब्रीफ़िंग",
  "What is planned, due and waiting today. Not sent on a day with nothing to say.":
    "आज क्या तय, देय और इंतज़ार में है। जिस दिन बताने को कुछ न हो, नहीं भेजी जाती।",
  "Morning time": "सुबह का समय",
  "End of the day": "दिन का अंत",
  "What came in today and what is due tomorrow.": "आज क्या आया और कल क्या देय है।",
  "Evening time": "शाम का समय",
  "Quiet hours": "शांत घंटे",
  "Nothing is sent in these hours. A briefing that falls in them waits for their end, if that is soon.":
    "इन घंटों में कुछ नहीं भेजा जाता। इनमें पड़ने वाली ब्रीफ़िंग इनके ख़त्म होने तक रुकती है, अगर वह जल्दी हो।",
  "Watched for you": "आपके लिए नज़र में",
  "Watch something": "किसी चीज़ पर नज़र रखें",
  "Looked at once a day. You hear only when something really changed, with where it was seen. A competitor or a market uses a search service, within its monthly allowance.":
    "दिन में एक बार देखा जाता है। आपको तभी बताया जाता है जब सच में कुछ बदला हो, और कहाँ दिखा। प्रतियोगी या बाज़ार के लिए खोज सेवा इस्तेमाल होती है, उसकी महीने की सीमा के भीतर।",
  "Nothing is watched yet": "अभी किसी पर नज़र नहीं रखी जा रही",
  "Name a page, a competitor or a market, and Chausar tells you when it changes.":
    "कोई पेज, प्रतियोगी या बाज़ार बताएँ, और बदलने पर Chausar आपको बताएगा।",
  "Something changed. It is on Home.": "कुछ बदला है। यह होम पर है।",
  "Looked.": "देख लिया।",
  "Not looked at yet": "अभी तक नहीं देखा",
  "Look now": "अभी देखें",
  "Watch again": "फिर से नज़र रखें",
  "Stop watching for now": "अभी के लिए देखना रोकें",
  "Stop watching": "देखना बंद करें",
  "A page": "कोई पेज",
  "A product variant": "उत्पाद का कोई विकल्प",
  "Choose what to watch, including a product variant you want back in stock.":
    "चुनें कि किस पर नज़र रखनी है, जैसे किसी उत्पाद का विकल्प जिसका स्टॉक लौटने का आपको इंतज़ार है।",
  "Back in stock. See Home for the update.": "फिर स्टॉक में है। अपडेट होम पर देखें।",
  "Variant {variant}": "विकल्प {variant}",
  "Watching stock every hour": "हर घंटे स्टॉक की जाँच",
  "Fill in every field first": "पहले सभी जानकारी भरें",
  "Use a public product page you can open without signing in.":
    "ऐसा सार्वजनिक उत्पाद पेज इस्तेमाल करें जिसे आप बिना साइन इन किए खोल सकते हैं।",
  "Exact variant": "सटीक विकल्प",
  "Enter the SKU, ID or full variant name as shown on the page. Chausar checks every hour and alerts you when it is back in stock.":
    "पेज पर दिया गया SKU, ID या विकल्प का पूरा नाम भरें। Chausar हर घंटे जाँचता है और स्टॉक लौटने पर आपको बताता है।",
  "A competitor": "कोई प्रतियोगी",
  "A market": "कोई बाज़ार",
  "Words to search for": "खोजने के लिए शब्द",
  "Chausar reads the page once a day and compares it with the day before.":
    "Chausar दिन में एक बार पेज पढ़ता है और उसे पिछले दिन से मिलाता है।",
  "Needs Exa or Firecrawl in Connections, with a monthly allowance.":
    "कनेक्शन में Exa या Firecrawl चाहिए, महीने की सीमा के साथ।",
  "Daily briefing": "रोज़ की ब्रीफ़िंग",
  Looked: "देखा",
  Servers: "सर्वर",
  "Add a server": "सर्वर जोड़ें",
  "No server yet.": "अभी कोई सर्वर नहीं।",
  Answering: "जवाब दे रहा है",
  "Not answering": "जवाब नहीं दे रहा",
  "Another version": "दूसरा संस्करण",
  "No longer accepts this computer": "अब इस कंप्यूटर को नहीं मानता",
  "Moving there": "वहाँ जा रहा है",
  "Works there": "वहाँ काम करता है",
  "Being taken back": "वापस लिया जा रहा है",
  "Coming back": "वापस आ रहा है",
  "Checked here": "यहाँ जाँचा गया",
  "Being switched on here": "यहाँ चालू किया जा रहा है",
  "Back here": "यहाँ वापस",
  "Stayed here": "यहीं रहा",
  "{name} answers": "{name} जवाब दे रहा है",
  "Not known yet": "अभी पता नहीं",
  "Last seen": "आख़िरी बार दिखा",
  Never: "कभी नहीं",
  "Check now": "अभी जाँचें",
  "Give work to it": "उसे काम दें",
  "What runs there": "वहाँ क्या चल रहा है",
  "No workspace there yet.": "वहाँ अभी कोई वर्कस्पेस नहीं।",
  "given from here": "यहाँ से दिया गया",
  "1 agent": "1 एजेंट",
  "{n} agents": "{n} एजेंट",
  "1 workflow": "1 वर्कफ़्लो",
  "{n} workflows": "{n} वर्कफ़्लो",
  "1 at work now": "1 अभी काम पर",
  "{n} at work now": "{n} अभी काम पर",
  "nothing at work now": "अभी कुछ काम पर नहीं",
  "{name} is added": "{name} जोड़ा गया",
  Address: "पता",
  "Pairing code": "जोड़ने का कोड",
  "{name} works on {server} now": "{name} अब {server} पर काम करता है",
  "Give work to {server}": "{server} को काम दें",
  "Give it": "दे दें",
  "{name} works here again": "{name} फिर से यहाँ काम करता है",
  "Take {name} back from {server}": "{name} को {server} से वापस लें",
  "A server of your own keeps work going while this computer is off. Set one up with chausar deploy, then add it here with the code it printed.":
    "आपका अपना सर्वर तब भी काम चलाता रहता है जब यह कंप्यूटर बंद हो। उसे chausar deploy से तैयार करें, फिर जो कोड उसने दिखाया उससे उसे यहाँ जोड़ें।",
  "This computer forgets it and its key. Chausar on it keeps running.":
    "यह कंप्यूटर उसे और उसकी कुंजी भूल जाता है। उस पर Chausar चलता रहता है।",
  "Such as http://127.0.0.1:4690 through an ssh tunnel, or your own https address.":
    "जैसे ssh टनल से http://127.0.0.1:4690, या आपका अपना https पता।",
  "The code chausar deploy printed, or a new one from chausar pair on the server.":
    "chausar deploy ने जो कोड दिखाया, या सर्वर पर chausar pair से नया कोड।",
  "Otherwise rules that allow without asking are off, agents ask first and earlier yeses no longer count.":
    "वरना बिना पूछे इजाज़त देने वाले नियम बंद रहेंगे, एजेंट पहले पूछेंगे और पहले की हाँ नहीं गिनी जाएगी।",
  "Its agents, workflows and routines then work there, also while this computer is off. Here it is put away until you take it back. It is never awake in both places.":
    "तब उसके एजेंट, वर्कफ़्लो और रूटीन वहाँ काम करेंगे, तब भी जब यह कंप्यूटर बंद हो। यहाँ वह तब तक रखा रहेगा जब तक आप उसे वापस न लें। वह कभी दोनों जगह एक साथ जागा नहीं रहता।",
  "It is put asleep there, comes here, is checked and switched on here, and only then put away there. Work running there ends first.":
    "वहाँ उसे सुला दिया जाता है, वह यहाँ आता है, जाँचा जाता है और यहाँ चालू होता है, और तभी वहाँ रखा जाता है। वहाँ चल रहा काम पहले पूरा होता है।",
  "A conversation": "एक बातचीत",
  Conversation: "बातचीत",
  "Chausar looks every hour and tells you once when a message comes in or a reply goes out.":
    "Chausar हर घंटे देखता है और कोई संदेश आने या जवाब जाने पर एक बार बताता है।",
  "A record, every hour": "एक रिकॉर्ड, हर घंटे",
  "A date, every hour": "एक तारीख, हर घंटे",
  "A conversation, every hour": "एक बातचीत, हर घंटे",
  "Pages are looked at once a day, records, dates and conversations every hour. You hear once when something really changed, with what it was and what it is now. A competitor or a market uses a search service, within its monthly allowance.":
    "पेज दिन में एक बार देखे जाते हैं, रिकॉर्ड, तारीखें और बातचीत हर घंटे। सच में कुछ बदलने पर आपको एक बार बताया जाता है, पहले क्या था और अब क्या है। किसी प्रतियोगी या बाज़ार के लिए खोज सेवा इस्तेमाल होती है, उसके महीने के बजट के अंदर।",
  "Your business": "आपका कारोबार",
  "Printed on every invoice you make. Leave the GSTIN empty if you are not registered for GST.":
    "आपके हर बिल पर छपता है। अगर आप GST में पंजीकृत नहीं हैं तो GSTIN खाली छोड़ दें।",
  "Name on papers": "कागज़ों पर नाम",
  "If it differs from the workspace name.": "अगर वह कार्यक्षेत्र के नाम से अलग है।",
  "Your state": "आपका राज्य",
  "This is not a valid GSTIN. Check each character.": "यह सही GSTIN नहीं है। हर अक्षर जाँचिए।",
  "Any phone or browser paired since then has to be paired again.":
    "तब से जोड़े गए हर फ़ोन या ब्राउज़र को फिर से जोड़ना होगा।",
  "It was stopped part way.": "यह बीच में रुक गया।",
};
