importScripts("reader.js");
const host = "sh.furin.bridge";
let port;

async function selectedTabs() {
  const {tabs = {}} = await chrome.storage.session.get("tabs");
  const result = [];
  for (const [key, origin] of Object.entries(tabs)) {
    const tab = await chrome.tabs.get(Number(key)).catch(() => null);
    if (tab?.url && new URL(tab.url).origin === origin) {
      const url = new URL(tab.url);
      result.push({id: key, url: url.origin + url.pathname, title: tab.title || ""});
    }
  }
  return result;
}
async function observe({read, target_id, origin}) {
  const tabs = await selectedTabs();
  if (read.op === "list_tabs") return {tabs};
  const tab = tabs.find(t => t.id === target_id);
  if (!tab) return {error: "target_lost"};
  const [frame] = await chrome.scripting.executeScript({target: {tabId: Number(tab.id)}, world: "ISOLATED",
    func: readPage, args: [read, origin]});
  return frame.result;
}
function connect() {
  if (port) return;
  const current = chrome.runtime.connectNative(host);
  port = current;
  current.onMessage.addListener(async message => {
    let result;
    try { result = await observe(message.params); } catch { result = {error: "read_unavailable"}; }
    try { current.postMessage({jsonrpc: "2.0", id: message.id, result}); } catch {}
  });
  current.onDisconnect.addListener(() => {
    void chrome.runtime.lastError;
    port = undefined;
    chrome.alarms.create("reconnect", {delayInMinutes: 1});
  });
}
chrome.action.onClicked.addListener(async tab => {
  if (!tab.url || !/^https?:$/.test(new URL(tab.url).protocol)) return;
  const {tabs = {}} = await chrome.storage.session.get("tabs");
  tabs[tab.id] = new URL(tab.url).origin;
  await chrome.storage.session.set({tabs});
  connect();
});
chrome.tabs.onRemoved.addListener(async id => {
  const {tabs = {}} = await chrome.storage.session.get("tabs");
  delete tabs[id];
  await chrome.storage.session.set({tabs});
});
chrome.alarms.onAlarm.addListener(async ({name}) => {
  if (name === "reconnect" && (await selectedTabs()).length) connect();
});
