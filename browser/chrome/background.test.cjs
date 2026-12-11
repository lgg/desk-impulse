const { test } = require("node:test");
const assert = require("node:assert/strict");
const {execute,allowed}=require("./background.js");
function setup(){
  let tab={id:1,windowId:3,url:"https://example.com/?x=1#one",active:false};
  let win={id:3,state:"normal",focused:false,left:10,top:20,width:800,height:600};
  const calls=[];
  global.chrome={tabs:{
    get:async()=>({...tab}),
    query:async()=>[{...tab}],
    update:async(id,options)=>{calls.push(["update",id,options]);tab={...tab,...options};return {...tab}},
    create:async(options)=>{calls.push(["create",options]);tab={id:2,...options};return {...tab}}
  },windows:{
    get:async()=>({...win}),
    update:async(id,options)=>{calls.push(["window",id,options]);win={...win,...options};return {...win}},
    getLastFocused:async()=>({...win}),
    create:async({url})=>{win={...win,id:4,focused:true};tab={id:9,windowId:4,url,active:true};return {...win}}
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
test("replace updates active tab and refuses false foreground success",async()=>{
  const {calls,unfocus}=setup();let out=await execute({op:"replace",url:"https://example.com/new"});
  assert.equal(out.tab,1);assert.equal(out.url,"https://example.com/new");assert.equal(calls[0][0],"update");
  const x=setup();x.unfocus();await assert.rejects(execute({op:"new_tab",url:"https://example.com/"}),/did not activate/);
});
test("unsafe URL schemes and credentials are rejected",async()=>{
  assert.equal(allowed("https://example.com"),true);assert.equal(allowed("file:///C:/test"),false);
  assert.equal(allowed("https://user:pass@example.com/"),false);
  setup();await assert.rejects(execute({op:"new_tab",url:"javascript:alert(1)"}));
});

test("overlapping operations fail without queuing a delayed mutation",async()=>{
  setup();
  const {dispatch}=require("./background.js");
  let release;
  chrome.tabs.query=()=>new Promise(resolve=>{release=resolve;});
  const first=dispatch({op:"list"});
  await assert.rejects(dispatch({op:"new_tab",url:"https://example.com/"}),/still running/);
  release([]);
  assert.deepEqual(await first,[]);
  assert.equal(await dispatch({op:"ping"}),true);
});
