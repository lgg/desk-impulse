const { test: registerTest } = require("node:test");
// Mock Chrome operations have no real latency contract. Advance a controlled
// clock explicitly in deadline regressions instead of depending on runner speed.
let clock;
function test(name, fn) {
  registerTest(name, async () => {
    const realNow=Date.now;
    clock=1700000000000;
    Date.now=()=>clock;
    try { await fn(); }
    finally { Date.now=realNow; }
  });
}
const assert = require("node:assert/strict");
const {execute:productionExecute,dispatch:productionDispatch,allowed}=require("./background.js");
const execute=m=>productionExecute({expires_at_ms:Date.now()+1000,...m});
const dispatch=m=>productionDispatch({expires_at_ms:Date.now()+1000,...m});
function setup(){
  let tab={id:1,windowId:3,url:"https://example.com/?x=1#one",active:true};
  let win={id:3,state:"normal",focused:false,left:10,top:20,width:800,height:600};
  const calls=[];
  global.chrome={tabs:{
    get:async(id)=>{if(id!==tab.id)throw Error("Tab not found");return {...tab};},
    query:async(options)=>((options.windowId===undefined||options.windowId===tab.windowId)&&(options.active===undefined||options.active===tab.active))?[{...tab}]:[],
    update:async(id,options)=>{calls.push(["update",id,options]);tab={...tab,...options};return {...tab}},
    create:async(options)=>{calls.push(["create",options]);tab={id:2,...options};return {...tab}}
  },windows:{
    get:async(id)=>{if(id!==win.id)throw Error("Window not found");return {...win};},
    update:async(id,options)=>{calls.push(["window",id,options]);win={...win,...options};return {...win}},
    getAll:async()=>[{...win}],
    getLastFocused:async()=>({...win}),
    create:async({url})=>{win={...win,id:4,focused:true};tab={id:9,windowId:4,url,active:true};return {...win,tabs:[{...tab}]}}
  }};
  return {calls,unfocus:()=>{chrome.windows.update=async()=>({...win})}};
}
test("exact focus validates session/window/url, activates both",async()=>{
  const {calls}=setup();
  const req={op:"focus",session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  await assert.rejects(execute({...req,url:"https://example.com/?x=2#one"}));
  await assert.rejects(execute({...req,session:"stale"}));
  assert.equal(calls.length,0);
  const out=await execute(req);
  assert.equal(out.focused,true);assert.equal(out.created_window,false);
  assert.deepEqual(calls.map(x=>x[0]),["update","window"]);
});
test("new window and new tab have distinct result identity",async()=>{
  setup();let out=await execute({op:"new_window",url:"https://example.com/"});
  assert.equal(out.created_window,true);assert.equal(out.window,4);
  setup();out=await execute({op:"new_tab",url:"https://example.com/"});
  assert.equal(out.created_window,false);assert.equal(out.tab,2);
});
test("new window uses only the returned created tab identity",async()=>{
  setup();
  chrome.tabs.query=async()=>[{id:123,windowId:4,url:"https://example.com/",active:true}];
  const out=await execute({op:"new_window",url:"https://example.com/"});
  assert.equal(out.tab,9);
  setup();
  const create=chrome.windows.create;
  chrome.windows.create=async(options)=>{const w=await create(options);delete w.tabs;return w;};
  await assert.rejects(execute({op:"new_window",url:"https://example.com/"}),/not identifiable/);
  setup();
  chrome.windows.getAll=async()=>[];
  chrome.tabs.query=async()=>[{id:123,windowId:4,url:"https://example.com/",active:true}];
  assert.equal((await execute({op:"new_tab",url:"https://example.com/"})).tab,9);
});
test("replace updates active tab and refuses false foreground success",async()=>{
  const {calls,unfocus}=setup();let out=await execute({op:"replace",url:"https://example.com/new"});
  assert.equal(out.tab,1);assert.equal(out.url,"https://example.com/new");assert.equal(calls[0][0],"update");
  const x=setup();x.unfocus();const partial=await execute({op:"new_tab",url:"https://example.com/"});assert.equal(partial.focused,false);assert.equal(partial.url,"https://example.com/");
});
test("unsafe URL schemes and credentials are rejected",async()=>{
  assert.equal(allowed("https://example.com"),true);assert.equal(allowed("file:///C:/test"),false);
  assert.equal(allowed("https://user:pass@example.com/"),false);
  setup();await assert.rejects(execute({op:"new_tab",url:"javascript:alert(1)"}));
});

test("overlapping operations fail without queuing a delayed mutation",async()=>{
  setup();
  let release;
  chrome.tabs.query=()=>new Promise(resolve=>{release=resolve;});
  const first=dispatch({op:"list"});
  await assert.rejects(dispatch({op:"new_tab",url:"https://example.com/"}),/still running/);
  release([]);
  assert.deepEqual(await first,[]);
  assert.equal(await dispatch({op:"ping"}),true);
});

const native={id:"monitor",primary:true,dpi:96,area:{x:0,y:0,w:1920,h:1080},work:{x:0,y:0,w:1920,h:1040}};
const display={isPrimary:true,bounds:{left:0,top:0,width:1920,height:1080},workArea:{left:0,top:0,width:1920,height:1040}};
test("placement addresses exact browser window and rejects ambiguous display mapping",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  await execute({op:"focus",session:null,tab:1,window:3,url:"https://example.com/?x=1#one"});
  const req={op:"place",session:null,tab:1,window:3,url:"https://example.com/?x=1#one",placement:{displays:[native],target:"monitor",cursor:[900,500],size:[800,600],center:true}};
  const result=await execute(req);
  assert.equal(result.window,3);
  assert.deepEqual(result.window_bounds,{x:500,y:200,w:800,h:600});
  assert.deepEqual(calls.at(-1),["window",3,{left:500,top:200,width:800,height:600}]);
  chrome.system.display.getInfo=async()=>[display,display];
  const count=calls.length;
  await assert.rejects(execute(req),/not unique/);
  assert.equal(calls.length,count);
  await assert.rejects(execute({...req,window:99}),/changed/);
  assert.equal(calls.length,count);
});
test("expired requests and enumeration failures never create or modify a window",async()=>{
  const {calls}=setup();
  await assert.rejects(execute({op:"new_tab",url:"https://example.com/",expires_at_ms:0}),/expired/);
  chrome.windows.getAll=async()=>{throw Error("enumeration failed")};
  await assert.rejects(execute({op:"new_tab",url:"https://example.com/"}),/enumeration failed/);
  assert.equal(calls.length,0);
});
test("mixed DPI placement requires a unique match and clamps to work area",()=>{
  const {placementBounds}=require("./background.js");
  const d={id:"scaled",primary:false,dpi:144,area:{x:1920,y:0,w:1920,h:1080},work:{x:1920,y:0,w:1920,h:1080}};
  const b={isPrimary:false,bounds:{left:1920,top:0,width:1280,height:720},workArea:{left:1920,top:0,width:1280,height:720}};
  assert.deepEqual(placementBounds({displays:[d],target:"scaled",cursor:[3800,1000],size:[900,600],center:false},[b],{x:0,y:0,w:800,h:600}),{left:2600,top:320,width:600,height:400});
});

test("placement refuses a window that loses focus during display discovery",async()=>{
  const {calls}=setup();
  const url="https://example.com/?x=1#one";
  await execute({op:"focus",session:null,tab:1,window:3,url});
  chrome.system={display:{getInfo:async()=>{await chrome.windows.update(3,{focused:false});return [display];}}};
  const before=calls.length;
  await assert.rejects(execute({op:"place",session:null,tab:1,window:3,url,placement:{displays:[native],target:"monitor",cursor:[900,500],size:[800,600],center:true}}),/no longer active/);
  assert.equal(calls.length,before+1);
});

test("missing deadline is rejected by production dispatcher before mutation",async()=>{
  const {calls}=setup();
  await assert.rejects(productionDispatch({op:"new_tab",url:"https://example.com/"}),/expired/);
  assert.equal(calls.length,0);
});
test("replace never changes a tab that ceased to be active",async()=>{
  const {calls}=setup();const get=chrome.tabs.get;
  chrome.tabs.get=async id=>({...await get(id),active:false});
  await assert.rejects(execute({op:"replace",url:"https://example.com/new"}),/Active tab changed/);
  assert.equal(calls.length,0);
});

test("disconnection during discovery prevents subsequent browser mutation",async()=>{
  const {calls}=setup();let connected=true;
  chrome.windows.getAll=async()=>{connected=false;return [];};
  await assert.rejects(productionDispatch({op:"new_tab",url:"https://example.com/",expires_at_ms:Date.now()+1000},()=>connected),/connection closed/);
  assert.equal(calls.length,0);
});
test("focus result rechecks active tab after asynchronous window lookup",async()=>{
  const {calls}=setup();const get=chrome.windows.get;
  let reads=0;
  chrome.windows.get=async id=>{const w=await get(id);if(++reads===2){const current=chrome.tabs.get;chrome.tabs.get=async tabId=>({...await current(tabId),active:false});}return w;};
  const partial=await execute({op:"focus",session:null,tab:1,window:3,url:"https://example.com/?x=1#one"});assert.equal(partial.focused,false);assert.equal(partial.tab,1);
  assert.equal(calls.length,2);
});
test("selected tab ID cannot be substituted by a different returned tab",async()=>{
  const {calls}=setup();const get=chrome.tabs.get;
  chrome.tabs.get=async id=>({...await get(id),id:99});
  await assert.rejects(execute({op:"focus",session:null,tab:1,window:3,url:"https://example.com/?x=1#one"}),/changed/);
  assert.equal(calls.length,0);
});

test("focus refuses a tab that changes while fetching its window",async()=>{
  const {calls}=setup();
  const get=chrome.windows.get;
  chrome.windows.get=async id=>{
    const window=await get(id);
    const getTab=chrome.tabs.get;
    chrome.tabs.get=async tabId=>({...await getTab(tabId),active:false});
    return window;
  };
  const partial=await execute({op:"focus",session:null,tab:1,window:3,url:"https://example.com/?x=1#one"});assert.equal(partial.focused,false);assert.equal(partial.tab,1);
  assert.deepEqual(calls.map(x=>x[0]),["update"]);
});
test("replace rejects a substituted active tab identity",async()=>{
  const {calls}=setup();
  const get=chrome.tabs.get;
  chrome.tabs.get=async id=>({...await get(id),id:99});
  await assert.rejects(execute({op:"replace",url:"https://example.com/new"}),/Active tab changed/);
  assert.equal(calls.length,0);
});
test("placement preserves fresh size after asynchronous display discovery",async()=>{
  setup();
  const url="https://example.com/?x=1#one";
  await execute({op:"focus",session:null,tab:1,window:3,url});
  chrome.system={display:{getInfo:async()=>{await chrome.windows.update(3,{width:500,height:400});return [display];}}};
  const result=await execute({op:"place",session:null,tab:1,window:3,url,placement:{displays:[native],target:"monitor",cursor:[900,500],size:null,center:true}});
  assert.deepEqual(result.window_bounds,{x:650,y:300,w:500,h:400});
});
test("placement rejects bounds different from the final observed window",async()=>{
  setup();
  const url="https://example.com/?x=1#one";
  await execute({op:"focus",session:null,tab:1,window:3,url});
  chrome.system={display:{getInfo:async()=>[display]}};
  const update=chrome.windows.update;
  chrome.windows.update=async(id,options)=>update(id,{...options,width:options.width+20});
  await assert.rejects(execute({op:"place",session:null,tab:1,window:3,url,placement:{displays:[native],target:"monitor",cursor:[900,500],size:[800,600],center:true}}),/rejected requested bounds/);
});
test("placement uses restored normal size rather than maximized bounds",async()=>{
  setup();
  const url="https://example.com/?x=1#one";
  await execute({op:"focus",session:null,tab:1,window:3,url});
  await chrome.windows.update(3,{state:"maximized",width:1920,height:1040});
  chrome.system={display:{getInfo:async()=>[display]}};
  const update=chrome.windows.update;
  chrome.windows.update=async(id,options)=>update(id,options.state==="normal"?{...options,width:700,height:500}:options);
  const result=await execute({op:"place",session:null,tab:1,window:3,url,placement:{displays:[native],target:"monitor",cursor:[900,500],size:null,center:true}});
  assert.deepEqual(result.window_bounds,{x:550,y:250,w:700,h:500});
});

test("missing cursor uses explicit target work-area center",()=>{
  const {placementBounds}=require("./background.js");
  assert.deepEqual(placementBounds({displays:[native],target:"monitor",cursor:null,size:[800,600],center:true},[display],{x:0,y:0,w:800,h:600}),{left:560,top:220,width:800,height:600});
});

test("workflow layout uses exact unfocused browser window and restores original bounds",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  const cell={x:960,y:0,w:960,h:1040};
  const placed=await execute({...req,op:"layout_set_v2",layout:{displays:[native],target:"monitor",expected:original.bounds,cell,restore:null}});
  assert.deepEqual(placed.bounds,cell);
  assert.deepEqual(calls.at(-1),["window",3,{left:960,top:0,width:960,height:1040}]);
  const restored=await execute({...req,op:"layout_set_v2",layout:{displays:[native],target:"monitor",expected:placed.bounds,cell:null,restore:original}});
  assert.deepEqual(restored.bounds,original.bounds);
});
test("workflow layout rejects stale session, changed geometry and ambiguous mapping before mutation",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  const layout={displays:[native],target:"monitor",expected:original.bounds,cell:{x:0,y:0,w:800,h:600},restore:null};
  await assert.rejects(execute({...req,session:"stale",op:"layout_set_v2",layout}),/session changed/);
  await assert.rejects(execute({...req,op:"layout_set_v2",layout:{...layout,expected:{...original.bounds,x:99}}}),/geometry changed/);
  chrome.system.display.getInfo=async()=>[display,display];
  await assert.rejects(execute({...req,op:"layout_set_v2",layout}),/not unique/);
  assert.equal(calls.length,0);
});
test("workflow layout refuses non-normal window and verifies rejected geometry",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  const get=chrome.windows.get;
  chrome.windows.get=async id=>({...await get(id),state:"maximized"});
  const layout={displays:[native],target:"monitor",expected:original.bounds,cell:{x:0,y:0,w:800,h:600},restore:null};
  await assert.rejects(execute({...req,op:"layout_set_v2",layout}),/normal browser window/);
  assert.equal(calls.length,0);
  chrome.windows.get=get;
  const update=chrome.windows.update;
  chrome.windows.update=async(id,p)=>update(id,{...p,width:p.width+10});
  const partial=await execute({...req,op:"layout_set_v2",layout});
  assert.equal(partial.matched,false);
  assert.deepEqual(partial.bounds,{x:0,y:0,w:810,h:600});
  chrome.windows.update=update;
  const restored=await execute({...req,op:"layout_set_v2",layout:{displays:[native],target:"monitor",expected:partial.bounds,cell:null,restore:original}});
  assert.equal(restored.matched,true);
  assert.deepEqual(restored.bounds,original.bounds);
});

test("workflow layout refuses topology changes between preflight and mutation",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  let checks=0;
  chrome.system.display.getInfo=async()=>++checks===1?[display]:[display,display];
  await assert.rejects(execute({...req,op:"layout_set_v2",layout:{displays:[native],target:"monitor",expected:original.bounds,cell:{x:0,y:0,w:800,h:600},restore:null}}),/not unique/);
  assert.equal(calls.length,0);
});
test("workflow layout maps adjacent mixed-DPI cells without overlap",async()=>{
  setup();
  const scaledNative={id:"scaled",primary:false,dpi:144,area:{x:1920,y:0,w:1920,h:1080},work:{x:1920,y:0,w:1920,h:1080}};
  const scaledBrowser={isPrimary:false,bounds:{left:1920,top:0,width:1280,height:720},workArea:{left:1920,top:0,width:1280,height:720}};
  const displays=[native,scaledNative];
  chrome.system={display:{getInfo:async()=>[display,scaledBrowser]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays}});
  const first=await execute({...req,op:"layout_set_v2",layout:{displays,target:"scaled",expected:original.bounds,cell:{x:1920,y:0,w:961,h:1080},restore:null}});
  const second=await execute({...req,op:"layout_set_v2",layout:{displays,target:"scaled",expected:first.bounds,cell:{x:2881,y:0,w:959,h:1080},restore:null}});
  assert.equal(first.bounds.x+first.bounds.w,second.bounds.x);
  assert.equal(second.bounds.x+second.bounds.w,3200);
});

test("post-update topology failure retains exact observed geometry for safe retry",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  let checks=0;
  chrome.system.display.getInfo=async()=>++checks<3?[display]:[display,display];
  const partial=await execute({...req,op:"layout_set_v2",layout:{displays:[native],target:"monitor",expected:original.bounds,cell:{x:200,y:100,w:800,h:600},restore:null}});
  assert.equal(partial.matched,false);
  assert.deepEqual(partial.bounds,{x:200,y:100,w:800,h:600});
  assert.equal(calls.length,1);
  chrome.system.display.getInfo=async()=>[display];
  const undo={displays:[native],target:"monitor",expected:partial.bounds,cell:null,restore:original};
  await chrome.windows.update(3,{left:300});
  await assert.rejects(execute({...req,op:"layout_set_v2",layout:undo}),/geometry changed/);
  assert.equal(calls.length,2);
});

test("legacy layout mutation is rejected before touching a window",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  await assert.rejects(execute({...req,op:"layout_set",layout:{displays:[native],target:"monitor",expected:original.bounds,cell:{x:200,y:100,w:800,h:600},restore:null}}),/Unknown operation/);
  assert.equal(calls.length,0);
});
test("partial restoration reports new guard geometry for a second undo attempt",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  const moved=await execute({...req,op:"layout_set_v2",layout:{displays:[native],target:"monitor",expected:original.bounds,cell:{x:200,y:100,w:800,h:600},restore:null}});
  const update=chrome.windows.update;
  chrome.windows.update=async(id,p)=>update(id,{...p,width:p.width+10});
  const restore={displays:[native],target:"monitor",expected:moved.bounds,cell:null,restore:original};
  const partial=await execute({...req,op:"layout_set_v2",layout:restore});
  assert.equal(partial.matched,false);
  assert.deepEqual(partial.bounds,{...original.bounds,w:original.bounds.w+10});
  chrome.windows.update=update;
  const before=calls.length;
  await assert.rejects(execute({...req,op:"layout_set_v2",layout:restore}),/geometry changed/);
  assert.equal(calls.length,before);
  const completed=await execute({...req,op:"layout_set_v2",layout:{...restore,expected:partial.bounds}});
  assert.equal(completed.matched,true);
  assert.deepEqual(completed.bounds,original.bounds);
});

test("layout state identifies minimized browser without moving it",async()=>{
  const {calls}=setup();
  const get=chrome.windows.get;
  chrome.windows.get=async id=>({...await get(id),state:"minimized"});
  const req={op:"layout_state_v1",session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  assert.equal((await execute(req)).state,"minimized");
  assert.equal(calls.length,0);
  await assert.rejects(execute({...req,window:4}),/changed/);
});
test("smart placement rejects changed display mapping and post-mutation state",async()=>{
  const url="https://example.com/?x=1#one";
  const req={op:"place",session:null,tab:1,window:3,url,placement:{displays:[native],target:"monitor",cursor:[900,500],size:[800,600],center:true}};
  setup();
  await execute({op:"focus",session:null,tab:1,window:3,url});
  let reads=0;
  chrome.system={display:{getInfo:async()=>++reads===1?[display]:[{...display,workArea:{...display.workArea,height:1000}}]}};
  await assert.rejects(execute(req),/mapping|display/i);
  setup();
  await execute({op:"focus",session:null,tab:1,window:3,url});
  chrome.system={display:{getInfo:async()=>[display]}};
  const update=chrome.windows.update;
  chrome.windows.update=async(id,options)=>update(id,{...options,state:"maximized"});
  await assert.rejects(execute(req),/state changed/);
});

test("deadline expires exactly during asynchronous discovery without mutation",async()=>{
  const {calls}=setup();
  const getAll=chrome.windows.getAll;
  chrome.windows.getAll=async options=>{
    const windows=await getAll(options);
    clock+=1000;
    return windows;
  };
  await assert.rejects(execute({op:"new_tab",url:"https://example.com/"}),/expired/);
  assert.equal(calls.length,0);
});
test("deadline expires after a browser mutation without reporting success",async()=>{
  const {calls}=setup();
  const create=chrome.windows.create;
  chrome.windows.create=async options=>{
    const result=await create(options);
    clock+=1000;
    calls.push(["created",result.id]);
    return result;
  };
  await assert.rejects(execute({op:"new_window",url:"https://example.com/"}),/expired/);
  assert.deepEqual(calls,[["created",4]]);
});

test("tracked layout retries observation without issuing a second mutation",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  const get=chrome.windows.get;
  let failed=false;
  chrome.windows.get=async id=>{if(calls.length&&!failed){failed=true;throw Error("transient read");}return get(id);};
  const cell={x:200,y:100,w:800,h:600};
  const result=await execute({...req,op:"layout_set_v2",layout:{tracked:true,displays:[native],target:"monitor",expected:original.bounds,cell,restore:null}});
  assert.equal(result.phase,"observed");
  assert.deepEqual(result.bounds,cell);
  assert.equal(calls.length,1);
});
test("tracked layout distinguishes preflight rejection and unobservable issued mutation",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  const cell={x:200,y:100,w:800,h:600};
  const layout={tracked:true,displays:[native],target:"monitor",expected:original.bounds,cell,restore:null};
  assert.deepEqual(await execute({...req,op:"layout_set_v2",layout:{...layout,expected:{...original.bounds,x:99}}}),{phase:"rejected"});
  assert.equal(calls.length,0);
  const get=chrome.windows.get;
  chrome.windows.get=async id=>{if(calls.length)throw Error("post update read failed");return get(id);};
  const result=await execute({...req,op:"layout_set_v2",layout});
  assert.equal(result.phase,"unknown");
  assert.deepEqual(result.desired,cell);
  assert.equal(calls.length,1);
  chrome.windows.get=get;
  const observed=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  assert.deepEqual(observed.bounds,cell);
});
test("tracked layout never claims geometry after exact tab identity changes",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  const get=chrome.tabs.get;
  chrome.tabs.get=async id=>calls.length?{...await get(id),url:"https://example.org/"}:get(id);
  const result=await execute({...req,op:"layout_set_v2",layout:{tracked:true,displays:[native],target:"monitor",expected:original.bounds,cell:{x:200,y:100,w:800,h:600},restore:null}});
  assert.equal(result.phase,"unknown");
  assert.equal(result.bounds,undefined);
  assert.equal(calls.length,1);
});

test("lost connection after tracked layout never repeats mutation",async()=>{
  const {calls}=setup();
  chrome.system={display:{getInfo:async()=>[display]}};
  const req={session:null,tab:1,window:3,url:"https://example.com/?x=1#one"};
  const original=await execute({...req,op:"layout_snapshot",layout:{displays:[native]}});
  const update=chrome.windows.update;
  let connected=true;
  chrome.windows.update=async(...args)=>{const result=await update(...args);connected=false;return result;};
  const cell={x:200,y:100,w:800,h:600};
  await assert.rejects(productionDispatch({...req,op:"layout_set_v2",expires_at_ms:Date.now()+1000,layout:{tracked:true,displays:[native],target:"monitor",expected:original.bounds,cell,restore:null}},()=>connected));
  assert.equal(calls.length,1);
  assert.deepEqual((await execute({...req,op:"layout_snapshot",layout:{displays:[native]}})).bounds,cell);
});

test("tracked tab mutation reports rejection before issuance and uncertainty afterwards",async()=>{
  const {calls}=setup();
  chrome.windows.getAll=async()=>{throw Error("preflight failed");};
  const request={op:"new_tab",url:"https://example.com/",tracked_mutation:true};
  assert.deepEqual(await dispatch(request),{phase:"rejected"});
  assert.equal(calls.length,0);
  const x=setup();
  chrome.tabs.get=async()=>{throw Error("post-create observation failed");};
  assert.deepEqual(await dispatch(request),{phase:"unknown"});
  assert.equal(x.calls.filter(c=>c[0]==="create").length,1);
});
test("request cancellation during async preflight prevents a subsequent mutation",async()=>{
  const {calls}=setup();
  let active=true;
  const getAll=chrome.windows.getAll;
  chrome.windows.getAll=async()=>{const result=await getAll();active=false;return result;};
  const result=await productionDispatch({op:"new_tab",url:"https://example.com/",tracked_mutation:true,expires_at_ms:Date.now()+1000},()=>active);
  assert.deepEqual(result,{phase:"rejected"});
  assert.equal(calls.length,0);
});
test("paged browser inventory preserves large Unicode snapshots",async()=>{
  setup();
  const tabs=Array.from({length:400},(_,i)=>({id:i,windowId:3,url:"https://example.com/?q="+"🦀".repeat(1400)}));
  chrome.tabs.query=async()=>tabs;
  let snapshot=null, offset=0, rebuilt="", pages=0;
  do {
    const page=await execute({op:"list_page",snapshot,offset});
    assert.equal(page.offset,offset);
    assert.ok(Buffer.byteLength(JSON.stringify({request:"a".repeat(64),ok:true,result:page}))<1024*1024);
    rebuilt+=page.chunk;
    snapshot=page.snapshot;
    offset=page.next;
    pages++;
    if(page.done)break;
    chrome.tabs.query=async()=>{throw Error("snapshot must not be rescanned");};
  } while(pages<100);
  assert.ok(pages>1&&pages<100);
  assert.deepEqual(JSON.parse(rebuilt),tabs.map(t=>({profile:null,session:null,window:t.windowId,tab:t.id,url:t.url})));
});

test("tracked busy request is rejected without a delayed mutation",async()=>{
  const {calls}=setup();
  let release;
  chrome.tabs.query=()=>new Promise(resolve=>{release=resolve;});
  const first=dispatch({op:"list"});
  assert.deepEqual(await dispatch({op:"new_tab",url:"https://example.com/",tracked_mutation:true}),{phase:"rejected"});
  release([]);
  assert.deepEqual(await first,[]);
  assert.equal(calls.length,0);
});
test("inventory continuation refuses wrong offset or superseded snapshot",async()=>{
  setup();
  chrome.tabs.query=async()=>[{id:1,windowId:3,url:"https://example.com/?q="+"a".repeat(200000)}];
  const first=await execute({op:"list_page",snapshot:null,offset:0});
  assert.equal(first.done,false);
  await assert.rejects(execute({op:"list_page",snapshot:first.snapshot,offset:first.next+1}),/expired or changed/);
  const next=await execute({op:"list_page",snapshot:first.snapshot,offset:first.next});
  assert.equal(next.offset,first.next);
  const replacement=await execute({op:"list_page",snapshot:null,offset:0});
  assert.ok(replacement.snapshot!==first.snapshot);
  await assert.rejects(execute({op:"list_page",snapshot:first.snapshot,offset:next.next}),/expired or changed/);
});
test("cancel after issued mutation returns unknown and does not issue focus",async()=>{
  const {calls}=setup();
  let connected=true;
  const create=chrome.tabs.create;
  chrome.tabs.create=async options=>{
    const result=await create(options);
    connected=false;
    return result;
  };
  const out=await productionDispatch({op:"new_tab",url:"https://example.com/",tracked_mutation:true,expires_at_ms:Date.now()+1000},()=>connected);
  assert.deepEqual(out,{phase:"unknown"});
  assert.equal(calls.length,1);
  assert.equal(await dispatch({op:"ping"}),true);
});
