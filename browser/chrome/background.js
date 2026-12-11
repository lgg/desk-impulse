let port = null;
let profile = null;
let session = null;
let reconnect = null;
async function identity() {
  const saved = await chrome.storage.local.get("profile");
  if (saved.profile) return saved.profile;
  const id = crypto.randomUUID();
  await chrome.storage.local.set({profile:id});
  return id;
}
function asTab(t) { return {profile,session,window:t.windowId,tab:t.id,url:t.pendingUrl || t.url || ""}; }
async function asResult(t, created_window = false) {
  const w = await chrome.windows.get(t.windowId);
  if (!t.active || !w.focused) throw Error("Browser did not activate requested tab and window");
  return {...asTab(t), created_window, focused: !!w.focused, window_bounds: [w.left,w.top,w.width,w.height].every(Number.isFinite) ? {x:w.left,y:w.top,w:w.width,h:w.height}:null};
}
async function focusWindow(id) {
  const w=await chrome.windows.get(id);
  await chrome.windows.update(id,w.state==="minimized"?{state:"normal",focused:true}:{focused:true});
}
function allowed(url) { const u = new URL(url); return ["http:","https:"].includes(u.protocol) && !u.username && !u.password; }
async function execute(m) {
  if (m.op === "ping") return true;
  if (m.op === "list") return (await chrome.tabs.query({})).filter(t => t.id != null && typeof t.url === "string").map(asTab);
  if (!allowed(m.url)) throw Error("Only HTTP(S) URLs without credentials are allowed");
  if (m.op === "focus") {
    if (m.session !== session) throw Error("Browser session changed");
    const t = await chrome.tabs.get(m.tab);
    if (t.windowId !== m.window || t.url !== m.url) throw Error("Tab changed or closed");
    await chrome.tabs.update(t.id,{active:true});
    await focusWindow(t.windowId);
    return asResult(await chrome.tabs.get(t.id));
  }
  if (m.op === "new_window") {
    const w=await chrome.windows.create({url:m.url,focused:true});
    const tabs=await chrome.tabs.query({windowId:w.id,active:true});
    if (tabs.length!==1) throw Error("New window tab not identifiable");
    return asResult(tabs[0], true);
  }
  let w;
  try { w=await chrome.windows.getLastFocused({windowTypes:["normal"]}); } catch {}
  if (!w || w.id == null) {
    if(m.op === "replace") throw Error("No active normal browser window");
    w=await chrome.windows.create({url:m.url,focused:true});
    const [t]=await chrome.tabs.query({windowId:w.id,active:true});
    return asResult(t, true);
  }
  let t;
  if (m.op === "new_tab") t=await chrome.tabs.create({windowId:w.id,url:m.url,active:true});
  else if (m.op === "replace") {
    const [active]=await chrome.tabs.query({windowId:w.id,active:true});
    if(!active) throw Error("No active tab");
    t=await chrome.tabs.update(active.id,{url:m.url,active:true});
  } else throw Error("Unknown operation");
  await focusWindow(w.id);
  return asResult(t);
}
let retryDelay = 1000;
let retries=0;
let readyAt=0;
const MAX_RETRIES=5;
function scheduleReconnect(){clearTimeout(reconnect);if(retries>=MAX_RETRIES){return;}retries++;reconnect=setTimeout(connect,retryDelay);retryDelay=Math.min(retryDelay*2,30000);}
function reconnectNow(){clearTimeout(reconnect);retries=0;retryDelay=1000;connect();}
let connecting=false;
let busy=false;
async function dispatch(m){if(busy)throw Error("Previous browser operation is still running");busy=true;try{return await execute(m);}finally{busy=false;}}
async function connect() {
  if (port || connecting) return;
  connecting=true;
  try {
  profile = await identity();
  const stored = await chrome.storage.session.get('session');
  session = stored.session || crypto.randomUUID();
  await chrome.storage.session.set({session});
  const p = chrome.runtime.connectNative("space.deskimpulse.bridge");
  port=p;
  p.onMessage.addListener(async m => {
    if(m.op === "ready"){readyAt=Date.now();return;}
    if(typeof m.request !== "string")return;
    try {const result=await dispatch(m);p.postMessage({request:m.request,ok:true,result});}
    catch(e){try{p.postMessage({request:m.request,ok:false,error:String(e.message||"Browser operation failed").slice(0,200)});}catch{}}
  });
  p.onDisconnect.addListener(()=>{
    void chrome.runtime.lastError;
    if(port!==p)return;
    port=null;
    if(readyAt && Date.now()-readyAt>=60000){retryDelay=1000;retries=0;}
    readyAt=0;
    scheduleReconnect();
  });
  p.postMessage({op:"hello",profile});
  } catch(e) { port=null; scheduleReconnect(); } finally { connecting=false; }
}
if (typeof module !== "undefined" && module.exports) {
  module.exports = { execute, allowed, dispatch };
} else {
  chrome.runtime.onStartup.addListener(reconnectNow);
  chrome.runtime.onInstalled.addListener(reconnectNow);
  chrome.action.onClicked.addListener(reconnectNow);
  connect();
}
