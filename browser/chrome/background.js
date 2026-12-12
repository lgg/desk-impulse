let port = null;
let profile = null;
let session = null;
let reconnect = null;
let retryDelay = 1000;
let retries = 0;
let readyAt = 0;
let connecting = false;
let busy = false;
const MAX_RETRIES = 5;
const connectionGuard=Symbol("connectionGuard");
const mutationIssued=Symbol("mutationIssued");
let inventorySnapshot=null;
function issue(m) { checkDeadline(m); m[mutationIssued]=true; }
function inventoryPage(m, tabs) {
  if (m.snapshot==null) {
    if (m.offset!==0 || !Array.isArray(tabs) || tabs.length>4096) throw Error("Invalid inventory start");
    const text=JSON.stringify(tabs);
    if (new TextEncoder().encode(text).length>32*1024*1024) throw Error("Browser inventory exceeds supported byte limit");
    inventorySnapshot={id:crypto.randomUUID(),text,next:0,expires:Date.now()+30000};
  }
  const snapshot=inventorySnapshot;
  if (!snapshot || Date.now()>=snapshot.expires || (m.snapshot!=null&&m.snapshot!==snapshot.id) || m.offset!==snapshot.next) throw Error("Inventory snapshot expired or changed");
  let end=Math.min(snapshot.text.length,m.offset+65536);
  if (end<snapshot.text.length && snapshot.text.charCodeAt(end)>=0xdc00 && snapshot.text.charCodeAt(end)<=0xdfff) end--;
  const chunk=snapshot.text.slice(m.offset,end);
  const done=end===snapshot.text.length;
  const result={snapshot:snapshot.id,offset:m.offset,next:end,chunk,done};
  snapshot.next=end;
  if(done) inventorySnapshot=null;
  return result;
}

async function identity() {
  const saved = await chrome.storage.local.get("profile");
  if (saved.profile) return saved.profile;
  const id = crypto.randomUUID();
  await chrome.storage.local.set({profile: id});
  return id;
}
function asTab(t) {
  return {profile, session, window: t.windowId, tab: t.id, url: t.pendingUrl || t.url || ""};
}
function activeBounds(w) {
  if (![w.left,w.top,w.width,w.height].every(Number.isFinite) || w.width <= 0 || w.height <= 0) {
    throw Error("Browser window bounds unavailable");
  }
  return {x:w.left,y:w.top,w:w.width,h:w.height};
}
async function asResult(t, created_window = false) {
  if (!t) throw Error("Browser tab not identifiable");
  const w = await chrome.windows.get(t.windowId);
  const latest=await chrome.tabs.get(t.id);
  if (latest.id!==t.id || latest.windowId!==t.windowId || (latest.pendingUrl||latest.url)!==(t.pendingUrl||t.url) || !latest.active || !w.focused || w.state!=="normal") throw Error("Browser did not activate requested tab and window");
  return {...asTab(latest), created_window, focused: !!w.focused, window_bounds: activeBounds(w)};
}
async function mutationResult(t, m, created_window = false, focus = false) {
  if (!t || !Number.isInteger(t.id) || !Number.isInteger(t.windowId)) throw Error("Browser tab not identifiable");
  if (focus) {
    try { await focusWindow(t.windowId,m,t); }
    catch (_) { checkDeadline(m); } // Re-observe the exact tab before returning a partial result.
  }
  checkDeadline(m);
  const w=await chrome.windows.get(t.windowId);
  const latest=await chrome.tabs.get(t.id);
  if (w.id!==t.windowId || latest.id!==t.id || latest.windowId!==t.windowId ||
      (latest.pendingUrl||latest.url)!==(t.pendingUrl||t.url)) throw Error("Tab changed or closed");
  checkDeadline(m);
  let window_bounds=null;
  try { window_bounds=activeBounds(w); } catch (_) { /* Bounds are optional for a verified tab. */ }
  return {...asTab(latest),created_window,focused:!!(latest.active&&w.focused&&w.state!=="minimized"),window_bounds};
}
function checkDeadline(m) {
  if (m[connectionGuard] && !m[connectionGuard]()) throw Error("Browser connection closed");
  if (!Number.isSafeInteger(m.expires_at_ms) || Date.now() >= m.expires_at_ms) {
    throw Error("Browser request expired");
  }
}
function allowed(url) {
  const u = new URL(url);
  return ["http:","https:"].includes(u.protocol) && !u.username && !u.password;
}
async function focusWindow(id, m, expectedTab) {
  const w = await chrome.windows.get(id);
  const latest=await chrome.tabs.get(expectedTab.id);
  if (latest.id!==expectedTab.id || latest.windowId!==id || !latest.active ||
      (latest.pendingUrl||latest.url)!==(expectedTab.pendingUrl||expectedTab.url)) {
    throw Error("Browser tab changed before window focus");
  }
  checkDeadline(m);
  if (w.focused && w.state!=="minimized") return;
  issue(m);
  await chrome.windows.update(id, w.state === "minimized" ? {state:"normal",focused:true} : {focused:true});
}
async function exactTab(m) {
  if (m.session !== session) throw Error("Browser session changed");
  const t = await chrome.tabs.get(m.tab);
  if (t.id !== m.tab || t.windowId !== m.window || (t.pendingUrl || t.url) !== m.url) throw Error("Tab changed or closed");
  return t;
}
function unique(items, error) {
  if (items.length !== 1) throw Error(error);
  return items[0];
}
function rect(b) {
  if (!b || ![b.left,b.top,b.width,b.height].every(Number.isFinite) || b.width <= 0 || b.height <= 0) {
    throw Error("Display geometry unavailable");
  }
  return {x:b.left,y:b.top,w:b.width,h:b.height};
}
function contains(r,x,y) {
  return x >= r.x && x < r.x+r.w && y >= r.y && y < r.y+r.h;
}
function matchesDisplay(native, display) {
  if (!native || native.primary !== display.isPrimary || !Number.isFinite(native.dpi) || native.dpi <= 0) return false;
  const a=rect(display.bounds), w=rect(display.workArea), n=native.area, nw=native.work;
  if (!n || !nw || ![n.x,n.y,n.w,n.h,nw.x,nw.y,nw.w,nw.h].every(Number.isFinite) || n.w<=0 || n.h<=0 || nw.w<=0 || nw.h<=0) return false;
  const scale=native.dpi/96, close=(x,y)=>Math.abs(x-y)<=1;
  return close(a.w,n.w/scale) && close(a.h,n.h/scale) &&
    ((close(a.x,n.x) && close(a.y,n.y)) || (close(a.x,n.x/scale) && close(a.y,n.y/scale))) &&
    close(w.x-a.x,(nw.x-n.x)/scale) && close(w.y-a.y,(nw.y-n.y)/scale) &&
    close(w.w,nw.w/scale) && close(w.h,nw.h/scale);
}
function placementBounds(p, browserDisplays, current) {
  if (!p || !Array.isArray(p.displays) || (p.cursor!==null &&
      (!Array.isArray(p.cursor) || p.cursor.length!==2 || !p.cursor.every(Number.isFinite)))) throw Error("Invalid placement");
  let native, display;
  if (p.target !== null) {
    native=unique(p.displays.filter(d=>d.id===p.target),"Target display is missing or ambiguous");
    display=unique(browserDisplays.filter(d=>matchesDisplay(native,d)),"Display coordinate mapping is not unique");
    unique(p.displays.filter(d=>matchesDisplay(d,display)),"Display coordinate mapping is not unique");
  } else {
    display=unique(browserDisplays.filter(d=>contains(rect(d.bounds),current.x+current.w/2,current.y+current.h/2)),"Current browser display is ambiguous");
    native=unique(p.displays.filter(d=>matchesDisplay(d,display)),"Display coordinate mapping is not unique");
  }
  const area=rect(display.workArea), scale=native.dpi/96;
  if (p.size!==null && (!Array.isArray(p.size) || p.size.length!==2 || !p.size.every(n=>Number.isFinite(n)&&n>0))) throw Error("Invalid window size");
  const w=Math.min(area.w,Math.max(1,Math.round(p.size ? p.size[0]/scale : current.w)));
  const h=Math.min(area.h,Math.max(1,Math.round(p.size ? p.size[1]/scale : current.h)));
  const inWork=p.cursor!==null && contains(native.work,p.cursor[0],p.cursor[1]);
  const x=inWork ? area.x+(p.cursor[0]-native.work.x)/scale : area.x+area.w/2;
  const y=inWork ? area.y+(p.cursor[1]-native.work.y)/scale : area.y+area.h/2;
  const clamp=(v,lo,hi)=>Math.max(lo,Math.min(hi,Math.round(v)));
  return {left:clamp(x-(p.center?w/2:0),area.x,area.x+area.w-w),top:clamp(y-(p.center?h/2:0),area.y,area.y+area.h-h),width:w,height:h};
}
async function place(m) {
  const t=await exactTab(m);
  const w=await chrome.windows.get(t.windowId);
  if (!t.active || !w.focused || w.type && w.type!=="normal") throw Error("Browser window no longer active");
  let displays=await chrome.system.display.getInfo();
  let latestWindow=await chrome.windows.get(m.window);
  let latest=await exactTab(m);
  if (!latest.active || !latestWindow.focused || latestWindow.type && latestWindow.type!=="normal") throw Error("Browser tab no longer active");
  let bounds=placementBounds(m.placement,displays,activeBounds(latestWindow));
  if (latestWindow.state!=="normal") {
    issue(m);
    await chrome.windows.update(m.window,{state:"normal"});
    displays=await chrome.system.display.getInfo();
    latestWindow=await chrome.windows.get(m.window);
    latest=await exactTab(m);
    if (!latest.active || !latestWindow.focused || latestWindow.state!=="normal" || latestWindow.type && latestWindow.type!=="normal") throw Error("Browser window changed during restore");
    bounds=placementBounds(m.placement,displays,activeBounds(latestWindow));
  }
  const requested={x:bounds.left,y:bounds.top,w:bounds.width,h:bounds.height};
  const planned=unique(displays.filter(d=>inside(requested,rect(d.workArea))),"Placement work area not unique");
  const plannedNative=unique(m.placement.displays.filter(d=>matchesDisplay(d,planned)),"Display coordinate mapping is not unique");
  const plannedWork=rect(planned.workArea);
  issue(m);
  await chrome.windows.update(m.window,bounds);
  const afterDisplays=await chrome.system.display.getInfo();
  const confirmed=mappedDisplay(m.placement.displays,afterDisplays,plannedNative.id);
  if (!sameRect(confirmed.work,plannedWork)) throw Error("Placement display changed");
  const afterWindow=await chrome.windows.get(m.window);
  if (afterWindow.id!==m.window || afterWindow.state!=="normal") throw Error("Placement window state changed");
  const result=await asResult(await exactTab(m));
  if (!inside(result.window_bounds,confirmed.work)) throw Error("Placement outside confirmed work area");
  const actual=result.window_bounds;
  if (![["left","x"],["top","y"],["width","w"],["height","h"]].every(([key,field])=>Math.abs(actual[field]-bounds[key])<=1)) {
    throw Error("Browser rejected requested bounds");
  }
  checkDeadline(m);
  return result;
}
function sameRect(a,b) {
  return a && b && ["x","y","w","h"].every(k=>Number.isSafeInteger(a[k])&&a[k]===b[k]);
}
function inside(r,a) {
  return r && ["x","y","w","h"].every(k=>Number.isSafeInteger(r[k])) &&
    r.w>0 && r.h>0 && r.x>=a.x && r.y>=a.y && r.x+r.w<=a.x+a.w && r.y+r.h<=a.y+a.h;
}
function mappedDisplay(displays,browserDisplays,id) {
  const native=unique(displays.filter(d=>d.id===id),"Layout display missing or ambiguous");
  const browser=unique(browserDisplays.filter(d=>matchesDisplay(native,d)),"Layout display mapping not unique");
  unique(displays.filter(d=>matchesDisplay(d,browser)),"Layout display mapping not unique");
  return {native,work:rect(browser.workArea)};
}
async function normalLayoutWindow(m) {
  await exactTab(m);
  const w=await chrome.windows.get(m.window);
  const t=await exactTab(m);
  checkDeadline(m);
  if (w.id!==m.window || w.state!=="normal" || (w.type&&w.type!=="normal")) throw Error("Layout requires exact normal browser window");
  return {tab:asTab(t),bounds:activeBounds(w)};
}
async function layoutOperation(m) {
  const p=m.layout;
  if (!p || !Array.isArray(p.displays)) throw Error("Missing layout displays");
  const browserDisplays=await chrome.system.display.getInfo();
  const observed=await normalLayoutWindow(m);
  const current=observed.bounds;
  if (m.op==="layout_snapshot") {
    const browser=unique(browserDisplays.filter(d=>inside(current,rect(d.workArea))),"Browser window not contained in a unique work area");
    const native=unique(p.displays.filter(d=>matchesDisplay(d,browser)),"Layout display mapping not unique");
    const mapped=mappedDisplay(p.displays,browserDisplays,native.id);
    return {tab:observed.tab,bounds:current,display:mapped.native.id,work:mapped.work};
  }
  if (!sameRect(current,p.expected)) throw Error("Browser window geometry changed before layout");
  const {native,work}=mappedDisplay(p.displays,browserDisplays,p.target);
  let desired;
  if (p.restore!==null) {
    if (!sameRect(work,p.restore.work)) throw Error("Original browser work area changed");
    desired=p.restore.bounds;
  } else {
    if (!inside(p.cell,native.work)) throw Error("Layout cell outside target work area");
    const scale=native.dpi/96;
    const x=work.x+Math.round((p.cell.x-native.work.x)/scale);
    const y=work.y+Math.round((p.cell.y-native.work.y)/scale);
    desired={x,y,w:work.x+Math.round((p.cell.x+p.cell.w-native.work.x)/scale)-x,
      h:work.y+Math.round((p.cell.y+p.cell.h-native.work.y)/scale)-y};
  }
  if (!inside(desired,work)) throw Error("Mapped layout cell outside target work area");
  const refreshed=mappedDisplay(p.displays,await chrome.system.display.getInfo(),p.target);
  if (!sameRect(refreshed.work,work)) throw Error("Layout display changed before mutation");
  if (!sameRect((await normalLayoutWindow(m)).bounds,current)) throw Error("Browser window geometry changed before layout");
  checkDeadline(m);
  let updateConfirmed=false;
  try {
    await chrome.windows.update(m.window,{left:desired.x,top:desired.y,width:desired.w,height:desired.h});
    updateConfirmed=true;
  } catch (error) {
    if (!p.tracked) throw error;
    // The browser may have received the update before reporting an error.
  }
  let mappingConfirmed=false;
  try {
    const confirmed=mappedDisplay(p.displays,await chrome.system.display.getInfo(),p.target);
    mappingConfirmed=sameRect(confirmed.work,work);
  } catch (error) {
    // The update returned; preserve independently observed geometry even if display verification fails.
    console.warn("DeskImpulse post-layout display verification failed",error.name);
  }
  if (!p.tracked) {
    const actual=await normalLayoutWindow(m);
    return {tab:actual.tab,bounds:actual.bounds,matched:mappingConfirmed&&sameRect(actual.bounds,desired)};
  }
  // Retry only read-only exact-identity observation; never repeat the mutation.
  for (let attempt=0;attempt<2;attempt++) {
    try {
      const actual=await normalLayoutWindow(m);
      return {phase:"observed",tab:actual.tab,bounds:actual.bounds,matched:updateConfirmed&&mappingConfirmed&&sameRect(actual.bounds,desired)};
    } catch (error) {
      // A stale tab, expired request or unavailable window is not evidence of geometry.
    }
  }
  return {phase:"unknown",tab:observed.tab,desired:updateConfirmed?desired:null};
}
async function createdWindowResult(w, m) {
  const url=m.url;
  if (!w || !Number.isInteger(w.id) || !Array.isArray(w.tabs)) throw Error("New window tab not identifiable");
  const t=unique(w.tabs.filter(t=>Number.isInteger(t.id)&&t.windowId===w.id&&
    typeof (t.pendingUrl||t.url)==="string"&&new URL(t.pendingUrl||t.url).href===new URL(url).href),
    "New window tab not identifiable");
  return mutationResult(t,m,true);
}
async function execute(m) {
  checkDeadline(m);
  if (m.op === "ping") return true;
  if (m.op === "list") return (await chrome.tabs.query({})).filter(t=>t.id!=null&&typeof (t.pendingUrl||t.url)==="string").map(asTab);
  if (m.op === "list_page") {
    const tabs=m.snapshot==null?(await chrome.tabs.query({})).filter(t=>t.id!=null&&typeof (t.pendingUrl||t.url)==="string").map(asTab):null;
    checkDeadline(m);
    return inventoryPage(m,tabs);
  }
  if (!allowed(m.url)) throw Error("Only HTTP(S) URLs without credentials are allowed");
  if (m.op === "place") return place(m);
  if (m.op==="layout_state_v1") {
    const t=await exactTab(m);
    const w=await chrome.windows.get(t.windowId);
    const current=await exactTab(m);
    checkDeadline(m);
    if(w.id!==m.window || (w.type&&w.type!=="normal") || !["normal","minimized","maximized","fullscreen","locked-fullscreen"].includes(w.state)) throw Error("Browser layout window state unavailable");
    return {tab:asTab(current),state:w.state};
  }
  if (m.op==="layout_set_v2" && m.layout?.tracked===true) {
    try { return await layoutOperation(m); }
    catch (error) { return {phase:"rejected"}; }
  }
  if (m.op==="layout_snapshot" || m.op==="layout_set_v2") return layoutOperation(m);
  if (m.op === "focus") {
    const t=await exactTab(m);
    checkDeadline(m);
    issue(m);
    await chrome.tabs.update(t.id,{active:true});
    const activated=await exactTab(m);
    return mutationResult(activated,m,false,!!activated.active);
  }
  if (m.op === "new_window") {
    checkDeadline(m);
    issue(m);
    const w=await chrome.windows.create({url:m.url,focused:true});
    return createdWindowResult(w,m);
  }
  if (m.op!=="new_tab"&&m.op!=="replace") throw Error("Unknown operation");
  const windows=await chrome.windows.getAll({windowTypes:["normal"]});
  let w;
  if (windows.length) {
    w=await chrome.windows.getLastFocused({windowTypes:["normal"]});
    if (!w || !windows.some(candidate=>candidate.id===w.id)) throw Error("Last focused window changed");
  }
  if (!w) {
    if (m.op==="replace") throw Error("No active normal browser window");
    checkDeadline(m);
    issue(m);
    w=await chrome.windows.create({url:m.url,focused:true});
    return createdWindowResult(w,m);
  }
  let t;
  if (m.op==="new_tab") {
    checkDeadline(m);
    issue(m);
    t=await chrome.tabs.create({windowId:w.id,url:m.url,active:true});
  } else {
    const active=unique(await chrome.tabs.query({windowId:w.id,active:true}),"No unique active tab");
    const current=await chrome.tabs.get(active.id);
    if (current.id!==active.id || !current.active || current.windowId!==w.id) throw Error("Active tab changed before replacement");
    checkDeadline(m);
    issue(m);
    t=await chrome.tabs.update(active.id,{url:m.url,active:true});
    if (!t || t.id!==active.id) throw Error("Tab mutation identity changed");
  }
  if (!t || t.windowId!==w.id) throw Error("Tab mutation identity changed");
  return mutationResult(t,m,false,true);
}
function scheduleReconnect() {
  clearTimeout(reconnect);
  if (retries>=MAX_RETRIES) return;
  retries++;
  reconnect=setTimeout(connect,retryDelay);
  retryDelay=Math.min(retryDelay*2,30000);
}
function reconnectNow() {
  clearTimeout(reconnect);
  retries=0;
  retryDelay=1000;
  void connect();
}
async function dispatch(m,isCurrent=()=>true) {
  if (busy) {
    if (m.tracked_mutation===true) return {phase:"rejected"};
    throw Error("Previous browser operation is still running");
  }
  busy=true;
  const request={...m,[connectionGuard]:isCurrent};
  try {
    const result=await execute(request);
    checkDeadline(request);
    return request.tracked_mutation===true?{phase:"observed",tab:result}:result;
  } catch (error) {
    if(request.tracked_mutation===true) return {phase:request[mutationIssued]?"unknown":"rejected"};
    throw error;
  } finally {busy=false;}
}
function disconnect(p) {
  if (port!==p) return;
  port=null;
  inventorySnapshot=null;
  if (readyAt && Date.now()-readyAt>=60000) {retryDelay=1000;retries=0;}
  readyAt=0;
  try {p.disconnect();}
  catch (error) {console.warn("DeskImpulse native port cleanup failed",error.name);}
  scheduleReconnect();
}
async function connect() {
  if (port || connecting) return;
  connecting=true;
  try {
    profile=await identity();
    const stored=await chrome.storage.session.get("session");
    session=stored.session||crypto.randomUUID();
    await chrome.storage.session.set({session});
    const p=chrome.runtime.connectNative("space.deskimpulse.bridge");
    port=p;
    let activeRequest=null;
    p.onMessage.addListener(async m=>{
      if (port!==p) return;
      if (m.op==="ready") {readyAt=Date.now();return;}
      if (typeof m.request!=="string") return;
      if (m.op==="cancel") {
        if(activeRequest?.id===m.request) activeRequest.cancelled=true;
        return;
      }
      const current={id:m.request,cancelled:false};
      if (!activeRequest) activeRequest=current;
      let reply;
      try {reply={request:m.request,ok:true,result:await dispatch(m,()=>port===p&&!current.cancelled)};}
      catch (error) {reply={request:m.request,ok:false,error:String(error.message||"Browser operation failed").slice(0,200)};}
      if (activeRequest===current) activeRequest=null;
      if (port!==p) return;
      try {p.postMessage(reply);}
      catch (error) {console.warn("DeskImpulse native reply failed",error.name);disconnect(p);}
    });
    p.onDisconnect.addListener(()=>{
      void chrome.runtime.lastError;
      disconnect(p);
    });
    p.postMessage({op:"hello",profile,paged_inventory:true});
  } catch (error) {
    console.warn("DeskImpulse connection failed",error.name);
    if (port) disconnect(port);else scheduleReconnect();
  } finally {connecting=false;}
}
if (typeof module!=="undefined"&&module.exports) {
  module.exports={execute,allowed,dispatch,placementBounds};
} else {
  chrome.runtime.onStartup.addListener(reconnectNow);
  chrome.runtime.onInstalled.addListener(reconnectNow);
  chrome.action.onClicked.addListener(reconnectNow);
  void connect();
}
