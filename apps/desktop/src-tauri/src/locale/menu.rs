//! Keep handles to the actual menu items. Changing a title in place preserves
//! AppKit selectors, checkmarks, accelerators, IDs and the order of submenus.
use std::cell::RefCell;
use tauri::Wry;
use tauri::menu::{IsMenuItem, MenuItemKind};

pub const STOP: &str = "Stop computer control and window sharing in all workspaces";
pub const DOCK: &str = "Agent dock";
pub const QUIT: &str = "Quit Chausar";

pub fn t(hindi: bool, english: &'static str) -> &'static str {
    if !hindi {
        return english;
    }
    match english {
        "File" => "फ़ाइल",
        "Edit" => "संपादन",
        "View" => "दृश्य",
        "Go" => "जाएँ",
        "Window" => "विंडो",
        "Help" => "सहायता",
        "About Chausar" => "Chausar के बारे में",
        "Check for updates…" => "अपडेट जाँचें…",
        "App updates…" => "ऐप अपडेट…",
        "Settings…" => "सेटिंग…",
        "Stop everything agents are doing…" => "एजेंटों के सभी काम रोकें…",
        STOP => "हर कार्यस्थल में कंप्यूटर नियंत्रण और विंडो साझा करना रोकें",
        "Services" => "सेवाएँ",
        "Hide Chausar" => "Chausar छिपाएँ",
        "Hide others" => "बाकी ऐप छिपाएँ",
        "Show all" => "सभी दिखाएँ",
        QUIT => "Chausar बंद करें",
        "New conversation" => "नई बातचीत",
        "New window" => "नई विंडो",
        "Close window" => "विंडो बंद करें",
        "Undo" => "पूर्ववत करें",
        "Redo" => "फिर से करें",
        "Cut" => "काटें",
        "Copy" => "कॉपी करें",
        "Paste" => "पेस्ट करें",
        "Select all" => "सभी चुनें",
        "Zoom in" => "बड़ा करें",
        "Zoom out" => "छोटा करें",
        "Actual size" => "वास्तविक आकार",
        "Ask about screen…" => "स्क्रीन के बारे में पूछें…",
        "Toggle developer tools" => "डेवलपर टूल दिखाएँ या छिपाएँ",
        "Toggle full screen" => "पूरी स्क्रीन चालू या बंद करें",
        "Back" => "पीछे",
        "Forward" => "आगे",
        "Home" => "होम",
        "Minimize" => "छोटा करके डॉक में रखें",
        "Zoom" => "विंडो का आकार बदलें",
        "Show Chausar" => "Chausar दिखाएँ",
        "Bring all to front" => "सभी विंडो सामने लाएँ",
        "Keyboard shortcuts…" => "कीबोर्ड शॉर्टकट…",
        "Open Chausar" => "Chausar खोलें",
        DOCK => "एजेंट डॉक",
        "Start at login" => "लॉग इन करते ही शुरू करें",
        "Starting" => "शुरू हो रहा है",
        "Activity unavailable" => "गतिविधि उपलब्ध नहीं है",
        "Database check" => "डेटाबेस जाँच",
        "Check database…" => "डेटाबेस जाँचें…",
        "Could not open the engine." => "स्थानीय सर्वर खुल नहीं सका।",
        "Could not start the engine." => "स्थानीय सर्वर शुरू नहीं हो सका।",
        "Waiting for the previous version of Chausar to finish." => {
            "Chausar का पिछला संस्करण बंद होने की प्रतीक्षा है।"
        }
        "Could not verify that the running version matches this app." => {
            "चल रहे सर्वर का संस्करण इस ऐप से मेल खाता है या नहीं, इसकी पुष्टि नहीं हुई।"
        }
        "Computer status unavailable" => "कंप्यूटर की स्थिति उपलब्ध नहीं है",
        "Live view on" => "लाइव दृश्य चालू",
        "Live view request" => "लाइव दृश्य का अनुरोध",
        "Window request" => "विंडो देखने का अनुरोध",
        "Window sharing on" => "विंडो साझा की जा रही है",
        "You have control" => "नियंत्रण आपके पास है",
        "Computer in use" => "कंप्यूटर उपयोग में है",
        "A paired device received a window picture" => "जुड़े डिवाइस को विंडो की तस्वीर मिली",
        "A paired device requested a 15-second live view" => "जुड़े डिवाइस ने 15 सेकंड के लिए लाइव दृश्य माँगा",
        "A paired device requested a window picture" => "जुड़े डिवाइस ने विंडो की तस्वीर माँगी",
        _ => english,
    }
}

type Binding = (MenuItemKind<Wry>, &'static str);

#[derive(Default)]
pub struct Builder(RefCell<Vec<Binding>>);

impl Builder {
    pub fn bind<T: IsMenuItem<Wry>>(&self, item: T, english: &'static str) -> T {
        self.0.borrow_mut().push((item.kind(), english));
        item
    }

    pub fn finish(self) -> Labels {
        Labels(self.0.into_inner())
    }
}

pub struct Labels(Vec<Binding>);

impl Labels {
    pub fn show(&self, hindi: bool) {
        for (item, en) in &self.0 {
            let label = t(hindi, en);
            let _ = match item {
                MenuItemKind::MenuItem(row) => row.set_text(label),
                MenuItemKind::Submenu(row) => row.set_text(label),
                MenuItemKind::Predefined(row) => row.set_text(label),
                MenuItemKind::Check(row) => row.set_text(label),
                MenuItemKind::Icon(row) => row.set_text(label),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_actions_are_short_and_reversible_without_mnemonics() {
        for en in
            [STOP, QUIT, DOCK, "New window", "Ask about screen…", "Start at login", "Copy", "File", "Help"]
        {
            let hi = t(true, en);
            assert_ne!(hi, en);
            assert!(hi.chars().any(|c| ('\u{0900}'..='\u{097f}').contains(&c)));
            assert!(!hi.contains(['&', '\t', '\n']));
            assert!(hi.chars().count() <= 60);
            assert_eq!(t(false, en), en);
        }
        assert_eq!(t(true, "Chausar"), "Chausar");
    }
}
