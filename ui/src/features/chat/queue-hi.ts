// The engine uses these same fixed messages for a waiting row and a refused correction.
export const steeringHi = {
  "A routine is running. Leave this message in line until it finishes.":
    "एक रूटीन चल रहा है। उसके पूरा होने तक यह संदेश कतार में रहने दें।",
  "Another agent requested this work. Leave this message in line for a separate reply.":
    "यह काम किसी दूसरे एजेंट ने दिया है। अलग जवाब के लिए यह संदेश कतार में रहने दें।",
  "Only chat replies can take corrections. Leave this message in line until the work finishes.":
    "सिर्फ़ चैट के जवाब में बदलाव जोड़े जा सकते हैं। काम पूरा होने तक यह संदेश कतार में रहने दें।",
  "Someone else started this reply. Leave your message in line for a separate reply.":
    "यह जवाब किसी और के लिए है। अलग जवाब के लिए अपना संदेश कतार में रहने दें।",
  "You do not have permission to add this message. It is still in line.":
    "आपको यह संदेश जोड़ने की अनुमति नहीं है। यह अभी भी कतार में है।",
  "This message is for a different agent. It is still in line.":
    "यह संदेश किसी दूसरे एजेंट के लिए है। यह अभी भी कतार में है।",
  "A message for several agents needs a separate reply. Leave it in line.":
    "कई एजेंटों को भेजे गए संदेश का जवाब अलग से आएगा। इसे कतार में रहने दें।",
  "Only plain text can join a reply. Leave this message in line to send it as written.":
    "जवाब में सिर्फ़ सादा टेक्स्ट जोड़ा जा सकता है। यह संदेश जैसा है वैसा भेजने के लिए इसे कतार में रहने दें।",
  "This AI cannot take new messages while answering. Leave this message in line.":
    "यह AI जवाब देते समय नए संदेश नहीं ले सकता। यह संदेश कतार में रहने दें।",
  "This reply cannot take changes right now. Leave the message in line or try again later.":
    "अभी इस जवाब में बदलाव नहीं जोड़े जा सकते। संदेश कतार में रहने दें या बाद में फिर कोशिश करें।",
};

export const queueHi = {
  ...steeringHi,
  "Once current work finishes, the AI will restart with the selected copy and reply automatically.":
    "मौजूदा काम पूरा होते ही AI चुनी हुई प्रति के साथ फिर शुरू होगा और अपने आप जवाब देगा।",
  "The owner needs to check the selected program in AI settings.":
    "मालिक को AI सेटिंग में चुना हुआ प्रोग्राम जाँचना होगा।",
  "The agent will finish current work before starting a new AI session with your changes.":
    "एजेंट पहले मौजूदा काम पूरा करेगा। फिर आपकी नई सेटिंग के साथ AI का नया सत्र शुरू करेगा।",
  "This chat’s own AI change waits until work ends and the queue clears.":
    "इस चैट के लिए अलग से चुना गया AI काम पूरा होने और कतार खाली होने के बाद लागू होगा।",
  "These messages keep the current AI. The change takes effect when work ends and the queue clears.":
    "इन संदेशों के लिए मौजूदा AI ही रहेगा। काम पूरा होने और कतार खाली होने के बाद AI बदलेगा।",
  "Waiting for work in this chat to finish.": "इस चैट में चल रहे काम के पूरा होने का इंतज़ार है।",
  "Waiting for this chat to resume.": "इस चैट के फिर शुरू होने का इंतज़ार है।",
  "An earlier message is being edited. This one stays in line.":
    "पहले के एक संदेश में बदलाव हो रहे हैं। तब तक यह संदेश कतार में रहेगा।",
  "View progress for {agent}": "{agent} की प्रगति देखें",
  "Sent to the AI. Waiting for confirmation.": "AI को भेज दिया है। पुष्टि का इंतज़ार है।",
  "The AI accepted the correction.": "AI ने बदलाव स्वीकार कर लिया है।",
  "The message was saved for the next turn.": "संदेश अगली बारी के लिए सहेज लिया गया है।",
  "This reply ended before the AI read the message.": "AI के संदेश पढ़ने से पहले ही जवाब पूरा हो गया।",
  "The AI did not confirm this correction. Check the reply before sending again.":
    "AI ने इस बदलाव की पुष्टि नहीं की। दोबारा भेजने से पहले जवाब जाँच लें।",
  "In line for a separate reply.": "अलग जवाब के लिए कतार में है।",
  "Waiting for other work in this channel to finish.": "इस चैनल में चल रहे दूसरे काम के पूरा होने का इंतज़ार है।",
  "The AI for this chat needs sign-in or an updated key.": "इस चैट के AI के लिए साइन इन करें या उसकी कुंजी अपडेट करें।",
  "The AI connection was interrupted. Chausar will try again automatically.":
    "AI से कनेक्शन टूट गया। चौसर अपने आप फिर कोशिश करेगा।",
  "Ask the owner to restore access to the AI this chat uses.": "मालिक से इस चैट के AI का एक्सेस बहाल करने को कहें।",
  "Copy my edit": "मेरे बदलाव कॉपी करें",
  "Select your words and copy them with your keyboard.": "अपने शब्द चुनें और कीबोर्ड से कॉपी करें।",
  "This message left the queue. Copy your unsaved words before closing.":
    "यह संदेश अब कतार में नहीं है। बंद करने से पहले अपने बदलाव कॉपी कर लें।",
  "Unsaved words": "बिना सहेजे शब्द",
  "This message changed elsewhere. Your edit has not replaced it.":
    "यह संदेश कहीं और बदल गया है। आपका बदलाव सहेजा नहीं गया।",
  "Discard my edit": "मेरे बदलाव हटाएँ",
  "You can’t remove this message while it’s being edited here or on another device.":
    "जब तक यहाँ या किसी दूसरे डिवाइस पर इस संदेश में बदलाव हो रहे हैं, आप इसे हटा नहीं सकते।",
  "Requested skill": "चुना हुआ कौशल",
  "Use a skill": "कौशल इस्तेमाल करें",
  "Remove requested skill": "चुना हुआ कौशल हटाएँ",
  "This skill changed or is unavailable here. Remove it to continue.":
    "यह कौशल बदल गया है या यहाँ उपलब्ध नहीं है। आगे बढ़ने के लिए इसे हटाएँ।",
  "The requested skill or access changed. Check it before retrying.":
    "चुना हुआ कौशल या उसकी अनुमति बदल गई है। दोबारा कोशिश करने से पहले जाँचें।",
  "Stop and send": "रोककर भेजें",
  "You asked for it to wait.": "आपने इसे रुकने को कहा था।",
  "Waiting for this reply to finish": "यह जवाब पूरा होने का इंतज़ार है",
  "Only the intended agent can take this message.":
    "यह संदेश सिर्फ़ उसी एजेंट को दिया जा सकता है जिसके लिए यह लिखा गया है।",
  "Choose a reply": "एक जवाब चुनें",
  "Add to current reply from {name}": "{name} के मौजूदा जवाब में जोड़ें",
  "Add to current reply": "मौजूदा जवाब में जोड़ें",
  "Move to new chat": "नई चैट में ले जाएँ",
  "Move to side chat": "अलग चैट में ले जाएँ",
  "Send to the same agent without this chat’s history.": "इस बातचीत का इतिहास शामिल किए बिना उसी एजेंट को भेजें।",
  "This reply could not take the message. It was saved for the next turn.":
    "यह संदेश मौजूदा जवाब में शामिल नहीं हो पाया। इसे अगली बारी के लिए सहेज लिया गया है।",
};
