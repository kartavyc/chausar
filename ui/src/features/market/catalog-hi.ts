/**
 * Hindi for what comes with Chausar in the marketplace: the names and one-line summaries of its own
 * playbooks, agents, skills, workflows, dashboards and tools. They are read from the packages, so
 * they are matched here by their English words; a package from anyone else keeps its own.
 */
import { language } from "@/i18n";
import { said } from "@/i18n/said";

const hi: Record<string, string> = {
  "Use when a payment has arrived and the owner needs to identify the right invoice or determine why it remains unmatched.":
    "पैसा आ गया है तो पता करें कि वह किस बिल का है या उसका मिलान क्यों नहीं हो पाया।",
  "Use to turn a software problem into a reproducible issue for a product team.":
    "सॉफ़्टवेयर की गड़बड़ी समझाने के लिए वे कदम लिखें जिनसे टीम उसे दोबारा देख सके।",
  "Use when checking a claim before it reaches a proposal, listing, pitch or customer report.":
    "किसी दावे को प्रस्ताव, लिस्टिंग, प्रस्तुति या ग्राहक की रिपोर्ट में डालने से पहले उसकी जाँच करें।",
  "Includes Bug triage to prepare an issue for review. Choose tools separately.":
    "समस्या की समीक्षा की तैयारी के लिए गड़बड़ी की जाँच वाला कौशल साथ आता है। टूल अलग से चुनें।",
  "Includes Payment matching to check invoices against incoming payments. Choose tools separately.":
    "मिली हुई रकम का बिलों से मिलान करने के लिए भुगतान का मिलान वाला कौशल साथ आता है। टूल अलग से चुनें।",
  "Includes Evidence brief for reviewing sources across pages. Choose tools after signing in.":
    "अलग-अलग पन्नों पर दिए स्रोतों की जाँच के लिए सबूतों का सार बनाने वाला कौशल साथ आता है। साइन इन के बाद टूल चुनें।",
  "The agent is archived, not deleted: its conversations and files stay, and you can bring it back from Agents.":
    "एजेंट संग्रह में चला जाएगा। उसकी बातचीत और फ़ाइलें रहेंगी। आप उसे एजेंट वाले पन्ने से वापस ला सकते हैं।",
  "The agent is archived. Its conversations and files stay. Skills and routines installed with this template are removed.":
    "एजेंट संग्रह में चला जाएगा। उसकी बातचीत और फ़ाइलें रहेंगी। इस टेम्पलेट के साथ इंस्टॉल हुए कौशल और नियमित काम हट जाएँगे।",
  "The skill is deleted, and agents that used it no longer have it. Work they did with it stays.":
    "कौशल मिट जाएगा। एजेंट अब इसका इस्तेमाल नहीं कर पाएँगे। इससे किया हुआ काम रहेगा।",
  "The workflow is put away and stops. Its past runs stay in the history.":
    "वर्कफ़्लो रुक जाएगा और संग्रह में चला जाएगा। पहले के काम का इतिहास रहेगा।",
  "The dashboard is put away. Your records are not touched.":
    "डैशबोर्ड संग्रह में चला जाएगा। आपके रिकॉर्ड वैसे ही रहेंगे।",
  "The server and its sign-in are removed. A program it downloaded stays in that program's own cache.":
    "सर्वर और उसका साइन इन हट जाएँगे। डाउनलोड किया गया प्रोग्राम उसके अपने कैश में रहेगा।",
  "Disconnecting deletes the sign-in from Chausar. The account itself is not touched.":
    "कनेक्शन हटाने पर चौसर से साइन इन मिट जाएगा। खाते पर कोई असर नहीं होगा।",
  "The downloaded file is deleted from Chausar's tools folder.":
    "डाउनलोड की गई फ़ाइल चौसर के टूल फ़ोल्डर से मिट जाएगी।",
  "Bug triage": "गड़बड़ी की जाँच",
  "Turns a defect report into repeatable steps and an impact assessment.":
    "गड़बड़ी की रिपोर्ट से दोहराने के चरण और असर की जानकारी बनाता है।",
  "Change review": "बदलाव की समीक्षा",
  "Traces a proposed change to likely regressions and missing tests.":
    "बदलाव से प्रभावित सुविधाएँ और छूटी हुई जाँचें दिखाता है।",
  "Release notes": "रिलीज़ की जानकारी",
  "Translates shipped changes into audience-specific notes with known limits.":
    "जारी बदलावों और सीमाओं को उपयोगकर्ताओं की भाषा में समझाता है।",
  "Interface critique": "स्क्रीन की समीक्षा",
  "Reviews a screen against one user goal and proposes a clearer path.":
    "एक लक्ष्य के आधार पर स्क्रीन की समीक्षा करके आसान रास्ता सुझाता है।",
  "Accessibility review": "सुलभता की समीक्षा",
  "Builds a keyboard and screen-reader test plan for a specific task.":
    "किसी काम के लिए कीबोर्ड और स्क्रीन रीडर की जाँच की योजना बनाता है।",
  "Image descriptions": "चित्र विवरण",
  "Drafts contextual alternative text for photos, diagrams and charts.":
    "तस्वीरों, आरेखों और चार्ट के लिए संदर्भ के अनुसार वैकल्पिक पाठ लिखता है।",
  "Daily brief": "दिन का सार",
  "Sorts deadlines, waiting decisions and blockers into a short working agenda.":
    "समय सीमाएँ, लंबित फ़ैसले और रुकावटें मिलाकर दिन की सूची बनाता है।",
  "Project breakdown": "परियोजना के चरण",
  "Breaks a deliverable into dependencies, milestones and decision points.":
    "डिलीवरी के लिए निर्भरताएँ, पड़ाव और फ़ैसले अलग करता है।",
  "Team update": "टीम का अपडेट",
  "Turns mixed notes into a concise team update with explicit decisions and asks.":
    "अलग-अलग नोट्स से फ़ैसलों और सवालों वाला टीम अपडेट बनाता है।",
  "Data audit": "डेटा जाँच",
  "Identifies missing values, duplicate records and incompatible units before analysis.":
    "विश्लेषण से पहले खाली मान, दोहरी पंक्तियाँ और अलग इकाइयाँ जाँचता है।",
  "Metric definition": "माप की परिभाषा",
  "Defines the population, time window and exclusions behind a business measure.":
    "कारोबारी माप के लिए आधार, अवधि और अपवाद तय करता है।",
  "Report review": "रिपोर्ट की समीक्षा",
  "Checks a report’s conclusions against its tables, dates and source definitions.":
    "रिपोर्ट के निष्कर्षों का तालिकाओं, तारीखों और परिभाषाओं से मिलान करता है।",
  "Evidence brief": "प्रमाण सार",
  "Traces claims to their sources and separates verified facts from unanswered questions.":
    "दावों के स्रोत और अधूरे सवाल दिखाता है।",
  "Competitor comparison": "प्रतिस्पर्धियों की तुलना",
  "Compares offers for the same buyer and shows where the evidence supports a difference.":
    "एक खरीदार के लिए अलग प्रस्तावों के अंतर दिखाता है।",
  "Decision check": "फ़ैसले की जाँच",
  "Tests a proposed decision against alternatives, constraints and evidence that could change it.":
    "फ़ैसले के विकल्प, सीमाएँ और नए प्रमाण जाँचता है।",
  "Account brief": "ग्राहक का सार",
  "Maps a company’s needs and buying roles to evidence from your notes.":
    "नोट्स से कंपनी की ज़रूरतें और खरीद की भूमिकाएँ बताता है।",
  "Sales call review": "बिक्री कॉल की समीक्षा",
  "Pulls out buyer concerns, open questions and agreed next steps from a call.":
    "कॉल से खरीदार के सवाल और अगले कदम निकालता है।",
  "First contact draft": "पहले संदेश का मसौदा",
  "Drafts a personal introduction from a verified need and a relevant example.":
    "ज़रूरत और उदाहरण के आधार पर पहला संदेश बनाता है।",
  "Recurring costs": "नियमित खर्च",
  "Lists repeat charges, renewal terms and dates to check before the next bill.":
    "बार-बार लगने वाले शुल्क, नवीनीकरण और तारीखें दिखाता है।",
  "Spending review": "खर्च की समीक्षा",
  "Flags possible duplicate charges and unusual expenses for review.":
    "संभावित दोहरे खर्च और अनोखे शुल्क दिखाता है।",
  "Payment matching": "भुगतान का मिलान",
  "Compares incoming payments with open invoices and flags uncertain matches.":
    "भुगतान का खुले बिलों से मिलान करके अनिश्चित मदें दिखाता है।",
  "Role fit review": "पद से मेल की जाँच",
  "Checks each job requirement against a candidate’s own evidence and flags gaps.":
    "उम्मीदवार के प्रमाणों से नौकरी की हर ज़रूरत का मिलान करके कमियाँ दिखाता है।",
  "Evidence-backed CV edits": "प्रमाण के आधार पर सीवी सुधार",
  "Pairs tailored CV bullets with the exact project or result that supports each claim.":
    "सीवी की हर नई पंक्ति के साथ उसे सही ठहराने वाला प्रोजेक्ट या नतीजा दिखाता है।",
  "Interview practice": "इंटरव्यू का अभ्यास",
  "Builds a mock interview from a role brief and checks answers against past work.":
    "पद की जानकारी से अभ्यास के सवाल बनाता है और जवाबों का पुराने काम से मिलान करता है।",
  "Sponsor fit review": "प्रायोजक की उपयुक्तता",
  "Checks audience overlap, prior commitments and product conflicts before a creator pitch.":
    "प्रस्ताव से पहले दर्शकों का मेल, पुराने वादे और उत्पादों के टकराव जाँचता है।",
  "Creator rights checklist": "क्रिएटर के अधिकारों की सूची",
  "Separates delivery dates, revisions, paid reuse and exclusivity in a campaign brief.":
    "अभियान में डिलीवरी, संशोधन, विज्ञापन में दोबारा इस्तेमाल और विशेष अधिकार अलग दिखाता है।",
  "Campaign results report": "अभियान के नतीजों की रिपोर्ट",
  "Matches promised posts to live links and reconciles platform reports without double counting.":
    "तय पोस्ट का प्रकाशित लिंक से मिलान करता है और दोहरी गिनती से बचाता है।",
  "Property listing audit": "प्रॉपर्टी लिस्टिंग की जाँच",
  "Checks area, availability, price and amenities against supplied property records.":
    "दिए गए दस्तावेज़ों से क्षेत्रफल, उपलब्धता, कीमत और सुविधाओं का मिलान करता है।",
  "Walkthrough shot list": "वॉकथ्रू की शूटिंग सूची",
  "Plans a room-by-room shoot and identifies missing views and privacy edits.":
    "हर कमरे की शूटिंग की योजना बनाता है और छूटे दृश्य व निजी जानकारी दिखाता है।",
  "Viewing handoff": "प्रॉपर्टी विज़िट की तैयारी",
  "Turns buyer preferences into a broker brief with viewing constraints and unanswered questions.":
    "खरीदार की पसंद से ब्रोकर के लिए विज़िट की शर्तें और अधूरे सवाल बनाता है।",
  "Scope change review": "काम में बदलाव की समीक्षा",
  "Compares a new request with the agreed scope and drafts options for time, cost and trade-offs.":
    "नई माँग की तय काम से तुलना करके समय, खर्च और विकल्पों का मसौदा बनाता है।",
  "Delivery acceptance check": "डिलीवरी स्वीकृति की जाँच",
  "Maps promised deliverables to versions, test evidence, blockers and client sign-off.":
    "तय डिलीवरी से संस्करण, जाँच के प्रमाण, रुकावटों और ग्राहक की मंज़ूरी का मिलान करता है।",
  "Renewal brief": "अनुबंध नवीनीकरण का सार",
  "Connects proven results to a next engagement and separates proposals from recurring revenue.":
    "प्रमाणित नतीजों से अगला काम सुझाता है और प्रस्ताव को नियमित आय से अलग रखता है।",
  "Appointment reminder desk": "अपॉइंटमेंट याद दिलाने की डेस्क",
  "Remind a practice's booked clients two hours before their appointment from the practice's own number, and report its no-show rate each week against its own baseline.":
    "क्लिनिक या दफ़्तर के बुक किए ग्राहकों को उनकी अपॉइंटमेंट से दो घंटे पहले उसी के अपने नंबर से याद दिलाएँ, और हर हफ़्ते बताएँ कि कितने नहीं आए, उसके अपने पुराने आँकड़े के मुक़ाबले।",
  "Business lead list desk": "कारोबारी ग्राहकों की सूची डेस्क",
  "Build a small B2B seller a list of fitting companies and the business contact points they publish, with the page and the date beside every row, and say plainly what could not be found.":
    "कारोबारों को बेचने वाले छोटे विक्रेता के लिए सही कंपनियों और उनके छापे हुए कारोबारी संपर्कों की सूची बनाएँ, हर पंक्ति के साथ पेज और तारीख़, और साफ़ बताएँ कि क्या नहीं मिला।",
  "Influencer campaign desk": "इन्फ़्लुएंसर अभियान डेस्क",
  "Run a small brand's creator campaign from the brief to the final report, with every term in exact words and every figure labelled with its source and date, and with the owner paying creators.":
    "छोटे ब्रांड का क्रिएटर अभियान ब्रीफ़ से आख़िरी रिपोर्ट तक चलाएँ, हर शर्त ठीक शब्दों में और हर आँकड़ा अपने स्रोत और तारीख़ के साथ, और क्रिएटरों को भुगतान मालिक करे।",
  "Job search desk for people changing jobs": "नौकरी बदलने वालों के लिए नौकरी खोज डेस्क",
  "Help people who have a job find the next one, from the sign-up form and a profile they confirm to jobs, truthful papers, interviews and a weekly report.":
    "जिनके पास नौकरी है उन्हें अगली ढूँढने में मदद करें: साइन-अप फ़ॉर्म और उनकी पक्की की हुई प्रोफ़ाइल से नौकरियों, सच्चे काग़ज़ों, इंटरव्यू और हर हफ़्ते की रिपोर्ट तक।",
  "Marketplace settlement and margin desk": "मार्केटप्लेस सेटलमेंट और मुनाफ़ा डेस्क",
  "Match a marketplace seller's settlement, order, returns and bank files row by row in code, list what was underpaid or charged wrongly, and show the margin of each product.":
    "मार्केटप्लेस विक्रेता की सेटलमेंट, ऑर्डर, रिटर्न और बैंक फ़ाइलें पंक्ति दर पंक्ति कोड से मिलाएँ, जो कम मिला या ग़लत कटा उसकी सूची बनाएँ, और हर सामान का मुनाफ़ा दिखाएँ।",
  "Monthly competitor brief": "प्रतियोगियों पर महीने की रिपोर्ट",
  "Read a client's named competitors' public pages each month, keep a saved copy and a dated address for everything seen, and send one short brief.":
    "हर महीने ग्राहक के बताए प्रतियोगियों के सार्वजनिक पेज पढ़ें, जो भी देखा उसकी कॉपी और तारीख़ वाला पता रखें, और एक छोटी रिपोर्ट भेजें।",
  "Monthly management report": "महीने की प्रबंधन रिपोर्ट",
  "Give a small business's owner one report a month from the trial balance their accountant keeps, worked out in code, with every figure tied to a row of the file.":
    "छोटे कारोबार के मालिक को उनके अकाउंटेंट के ट्रायल बैलेंस से हर महीने एक रिपोर्ट दें, कोड से निकाली हुई, हर आँकड़ा फ़ाइल की किसी पंक्ति से जुड़ा।",
  "Monthly posts for local shops": "स्थानीय दुकानों के लिए महीने भर की पोस्ट",
  "Plan a month of Facebook and Instagram posts for a local shop from its own pictures and its one offer, get the shop's yes to every post, hand you the list to post on the day, and report in plain numbers at month end.":
    "स्थानीय दुकान के लिए उसकी अपनी तस्वीरों और उसके एक ऑफ़र से महीने भर की Facebook और Instagram पोस्ट तय करें, हर पोस्ट पर दुकान की हाँ लें, उस दिन पोस्ट करने के लिए सूची आपको दें, और महीने के अंत में सीधे आँकड़ों में बताएँ।",
  "Overdue invoice follow-up desk": "बकाया बिल वसूली डेस्क",
  "Follow up a small business's overdue invoices to other businesses with reminders the owner approves, record replies and payments, report each week, and bill the client from what was really collected.":
    "छोटे कारोबार के दूसरे कारोबारों पर बकाया बिलों के लिए मालिक की मंज़ूर की हुई याद दिलाने वाली चिट्ठियाँ भेजें, जवाब और भुगतान दर्ज करें, हर हफ़्ते बताएँ, और जितना सच में वसूल हुआ उसी पर ग्राहक को बिल दें।",
  "Property walkthroughs": "घर का कमरा-दर-कमरा दौरा",
  "A room-by-room walkthrough of one home from the broker's own photos, with its registration and floor plan, handed over as offline pages, made of flat photos rather than a 3D or 360 capture, and priced per home in two halves.":
    "ब्रोकर की अपनी तस्वीरों से एक घर का कमरा-दर-कमरा दौरा, उसके रजिस्ट्रेशन और नक़्शे के साथ, बिना इंटरनेट चलने वाले पेजों के रूप में सौंपा गया, सीधी तस्वीरों से बना, 3D या 360 से नहीं, और हर घर का दाम दो हिस्सों में।",
  "Real estate website desk": "रियल एस्टेट वेबसाइट डेस्क",
  "Rebuild a broker's or small developer's website from their own listing sheet, with each RERA registration shown, an enquiry form that sorts buyers hot, warm and cold, checks before every handover, and a monthly care plan.":
    "ब्रोकर या छोटे बिल्डर की वेबसाइट उनकी अपनी लिस्टिंग शीट से दोबारा बनाएँ: हर RERA रजिस्ट्रेशन दिखे, पूछताछ का फ़ॉर्म ख़रीदारों को पक्के, शायद और ठंडे में बाँटे, हर सौंपने से पहले जाँच हो, और हर महीने देखभाल की योजना।",
  "Renewal and filing calendar desk": "नवीनीकरण और फ़ाइलिंग कैलेंडर डेस्क",
  "Keep a small business's licence renewals and filing dates in one register, each checked against an official page, remind the owner at 30, 14, 7 and 1 days with the document to get ready, and record the acknowledgement when it is done.":
    "छोटे कारोबार के लाइसेंस नवीनीकरण और फ़ाइलिंग की तारीख़ें एक रजिस्टर में रखें, हर एक सरकारी पेज से जाँचा हुआ, मालिक को 30, 14, 7 और 1 दिन पहले तैयार रखने वाले काग़ज़ के साथ याद दिलाएँ, और हो जाने पर पावती दर्ज करें।",
  "Supplier invoice check and exception list": "सप्लायर बिल जाँच और गड़बड़ियों की सूची",
  "Check a small business's supplier invoices each month against its GSTR-2B in code, and send one report that names every exception with its row.":
    "छोटे कारोबार के सप्लायर बिल हर महीने उसके GSTR-2B से कोड में जाँचें, और एक रिपोर्ट भेजें जिसमें हर गड़बड़ी अपनी पंक्ति के साथ हो।",
  "Tender bid pack": "टेंडर बोली का पैक",
  "Prepare a small supplier's bid for a government tender, with the eligibility gaps named, every document checked, the price sheet added up and a pack handed over for the supplier to sign and upload.":
    "छोटे सप्लायर की सरकारी टेंडर के लिए बोली तैयार करें: पात्रता में कमियाँ बताई हुईं, हर काग़ज़ जाँचा हुआ, दाम की शीट जोड़ी हुई, और एक पैक जिसे सप्लायर साइन करके अपलोड करे।",
  Bookkeeper: "मुनीम",
  "Keeps invoices, payments and expenses straight and tells you who owes what.":
    "बिल, भुगतान और ख़र्च ठीक रखता है और बताता है कि किस पर कितना बाक़ी है।",
  "Front desk": "रिसेप्शन",
  "Reads new enquiries, files each as a lead and drafts a first reply for you.":
    "नई पूछताछ पढ़ता है, हर एक को संभावित ग्राहक के रूप में दर्ज करता है और आपके लिए पहला जवाब लिखता है।",
  "Project coordinator": "प्रोजेक्ट समन्वयक",
  "Keeps projects and deliverables on track and turns meeting notes into tasks.":
    "प्रोजेक्ट और देने वाले काम को समय पर रखता है और मीटिंग के नोट्स को काम में बदलता है।",
  "Sales follow-up": "बिक्री का पीछा",
  "Watches open offers and deals and drafts the follow-ups that keep them moving.":
    "खुले ऑफ़र और सौदों पर नज़र रखता है और उन्हें आगे बढ़ाने वाले संदेश लिखता है।",
  "Weekly reporter": "हफ़्ते की रिपोर्ट लिखने वाला",
  "Writes you a short weekly report on money, sales and what needs you, from your records.":
    "आपके रिकॉर्ड से पैसे, बिक्री और आपकी ज़रूरत वाली बातों पर हफ़्ते की छोटी रिपोर्ट लिखता है।",
  "Complaint reply": "शिकायत का जवाब",
  "Drafts a calm reply to a complaint that owns the problem and says what happens next.":
    "शिकायत का शांत जवाब लिखता है जो ग़लती मानता है और बताता है कि आगे क्या होगा।",
  "Enquiry reply": "पूछताछ का जवाब",
  "Writes a short, useful first reply to someone asking about your work.":
    "आपके काम के बारे में पूछने वाले को छोटा, काम का पहला जवाब लिखता है।",
  "Lead qualifying": "संभावित ग्राहक की परख",
  "Sorts a new lead into hot, warm or not a fit, with the reason, from what they actually said.":
    "नए संभावित ग्राहक को उनकी कही बात से पक्का, शायद या सही नहीं में बाँटता है, कारण के साथ।",
  "Meeting notes to tasks": "मीटिंग नोट्स से काम",
  "Turns meeting notes into tasks with an owner, a date and what done looks like.":
    "मीटिंग के नोट्स को काम में बदलता है, हर एक का ज़िम्मेदार, तारीख़ और पूरा होना कैसा दिखेगा।",
  "Payment reminder": "भुगतान की याद",
  "Writes a polite, firm reminder for a late invoice, matched to how late it is.":
    "देर से चल रहे बिल के लिए विनम्र और पक्की याद लिखता है, जितनी देर हुई उसके हिसाब से।",
  "Quote from a brief": "ब्रीफ़ से कोटेशन",
  "Turns a customer's brief into a draft offer with lines from your own services.":
    "ग्राहक के ब्रीफ़ को आपकी अपनी सेवाओं की पंक्तियों वाले ऑफ़र के मसौदे में बदलता है।",
  "Weekly summary": "हफ़्ते का सार",
  "The shape of a one-screen weekly report on money, sales and what needs attention.":
    "पैसे, बिक्री और ध्यान माँगने वाली बातों पर एक स्क्रीन की हफ़्ते की रिपोर्ट का ढाँचा।",
  "Browser by Playwright": "Playwright वाला ब्राउज़र",
  "Lets agents open web pages in a browser, click, type and fill in forms.":
    "एजेंटों को ब्राउज़र में वेब पेज खोलने, क्लिक करने, लिखने और फ़ॉर्म भरने देता है।",
  "Files on this computer": "इस कंप्यूटर की फ़ाइलें",
  "Lets agents read, search and write files in folders you choose.":
    "एजेंटों को आपके चुने फ़ोल्डरों में फ़ाइलें पढ़ने, खोजने और लिखने देता है।",
  "Git repository": "Git रिपॉज़िटरी",
  "Lets agents look at and commit to one Git repository on this computer.":
    "एजेंटों को इस कंप्यूटर की एक Git रिपॉज़िटरी देखने और उसमें कमिट करने देता है।",
  "Lets agents read and work on your GitHub repositories, issues and pull requests.":
    "एजेंटों को आपकी GitHub रिपॉज़िटरी, issues और pull requests पढ़ने और उन पर काम करने देता है।",
  "Knowledge graph memory": "जानकारी का नक़्शा",
  "Keeps facts about people, things and how they relate in one file, for agents to look up.":
    "लोगों, चीज़ों और उनके आपसी रिश्तों की बातें एक फ़ाइल में रखता है, ताकि एजेंट देख सकें।",
  "Lets agents search your Notion pages and databases, write pages and comment.":
    "एजेंटों को आपके Notion पेज और डेटाबेस खोजने, पेज लिखने और टिप्पणी करने देता है।",
  "Step by step thinking": "क़दम-दर-क़दम सोच",
  "Gives agents a place to work a hard problem out in numbered steps.":
    "एजेंटों को मुश्किल सवाल गिने हुए क़दमों में सुलझाने की जगह देता है।",
  "Lets agents look up payments and customers in Stripe, change records and move money.":
    "एजेंटों को Stripe में भुगतान और ग्राहक देखने, रिकॉर्ड बदलने और पैसे भेजने देता है।",
  "Time and time zones": "समय और समय क्षेत्र",
  "Tells agents the time anywhere and converts between time zones.":
    "एजेंटों को कहीं का भी समय बताता है और समय क्षेत्रों के बीच बदलता है।",
  "Web page reader": "वेब पेज पढ़ने वाला",
  "Lets agents read any web page as plain text.": "एजेंटों को कोई भी वेब पेज सादे पाठ में पढ़ने देता है।",
  "Answer every new lead": "हर नए संभावित ग्राहक को जवाब",
  "When a lead is added, puts a task on your board to answer them within a day.":
    "जब कोई संभावित ग्राहक जुड़ता है, आपके बोर्ड पर एक दिन में जवाब देने का काम रखता है।",
  "Friday money note": "शुक्रवार का पैसों का नोट",
  "Every Friday afternoon, an agent writes you five lines on the week's money.":
    "हर शुक्रवार दोपहर एक एजेंट हफ़्ते के पैसों पर आपको पाँच पंक्तियाँ लिखता है।",
  "Late invoices, every Monday": "देर वाले बिल, हर सोमवार",
  "Every Monday morning, puts a task on your board for each invoice two weeks or more late.":
    "हर सोमवार सुबह, दो हफ़्ते या ज़्यादा देर वाले हर बिल के लिए आपके बोर्ड पर एक काम रखता है।",
  "Month-end close": "महीने का हिसाब बंद",
  "On the first of each month, puts the month-end bookkeeping steps on your board.":
    "हर महीने की पहली तारीख़ को महीने के अंत के हिसाब-किताब के क़दम आपके बोर्ड पर रखता है।",
  "Cash collection": "पैसे की वसूली",
  "How fast customers pay: money received by week and method, and the late invoices left.":
    "ग्राहक कितनी जल्दी भुगतान करते हैं: हफ़्ते और तरीक़े के हिसाब से मिला पैसा, और बाक़ी देर वाले बिल।",
  "Spending watch": "ख़र्च पर नज़र",
  "Where money goes: spending by month, category and who was paid.":
    "पैसा कहाँ जाता है: महीने, श्रेणी और किसे दिया, उसके हिसाब से ख़र्च।",
  "Where leads come from": "संभावित ग्राहक कहाँ से आते हैं",
  "New leads by source and week, and the leads still waiting for an answer.":
    "स्रोत और हफ़्ते के हिसाब से नए संभावित ग्राहक, और जो अब भी जवाब के इंतज़ार में हैं।",
  "Background removal model (U²-Net small)": "पृष्ठभूमि हटाने का मॉडल (U²-Net small)",
  "Remove backgrounds from photos on this computer, with no per-image fee.":
    "इसी कंप्यूटर पर तस्वीरों की पृष्ठभूमि हटाएँ, हर तस्वीर का कोई शुल्क नहीं।",
  "Speech recognition model (Whisper base)": "बोली पहचानने का मॉडल (Whisper base)",
  "Write captions from speech on this computer, with whisper.cpp installed.":
    "इसी कंप्यूटर पर बोली से कैप्शन लिखें, whisper.cpp इंस्टॉल होने पर।",
};

/** A built-in package's own words in the person's language; anything else as it was written. */
export function ours(builtIn: boolean, text: string): string {
  if (!builtIn || language() !== "hi") return text;
  return hi[text] ?? said(text);
}

/** How many of Chausar's own marketplace sentences have Hindi here: for the test. */
export const known = (text: string) => text in hi;
