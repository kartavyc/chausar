// The action grants temporary access to this tab. No site script runs until the reader
// asks to include text in the panel. The context menu does not forward its selection.
chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() =>
    chrome.contextMenus.create({
      id: "ask",
      title: chrome.i18n.getUILanguage().startsWith("hi")
        ? "Chausar से पूछें"
        : "Ask Chausar",
      contexts: ["page", "selection"],
      documentUrlPatterns: ["http://*/*", "https://*/*"],
    }),
  );
});
function show(tab) {
  if (tab && !tab.incognito) chrome.sidePanel.open({ windowId: tab.windowId });
}
chrome.action.onClicked.addListener(show);
chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId === "ask") show(tab);
});
