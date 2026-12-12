"use strict";
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { reconcile } = require("./release-reconcile.cjs");

const target = "a".repeat(40);
const version = "v0.1.14";
const expected = new Map([
  ["DeskImpulse-windows-x64-portable.zip", {path:"DeskImpulse-windows-x64-portable.zip",digest:"sha256:"+"b".repeat(64)}],
  ["DeskImpulse-windows-x64-portable.zip.sha256", {path:"DeskImpulse-windows-x64-portable.zip.sha256",digest:"sha256:"+"c".repeat(64)}]
]);

function fixture() {
  let tag = null, record = null, failUpload = false, failPublishResponse = false;
  const calls = [];
  const api = {
    tag: () => tag,
    find: () => record ? JSON.parse(JSON.stringify(record)) : null,
    latest: () => record && !record.draft ? JSON.parse(JSON.stringify(record)) : null,
    createDraft(v,t) {
      calls.push("create");
      record = {id:1,tag_name:v,target_commitish:t,draft:true,prerelease:false,assets:[]};
    },
    upload(v,file) {
      calls.push("upload:"+file);
      if (failUpload && file.endsWith(".sha256")) throw Error("upload interrupted");
      record.assets.push({name:file,state:"uploaded",digest:expected.get(file).digest});
    },
    publish() {
      calls.push("publish");
      record.draft = false;
      tag = target;
      if (failPublishResponse) throw Error("publication response lost");
    }
  };
  return {api,calls,record:()=>record,setTag:v=>{tag=v;},failUpload:v=>{failUpload=v;},failPublishResponse:v=>{failPublishResponse=v;}};
}

test("resume incomplete draft without repeating verified upload", () => {
  const f = fixture();
  f.failUpload(true);
  assert.throws(()=>reconcile(f.api,target,version,expected),/interrupted/);
  assert.equal(f.record().draft,true);
  assert.equal(f.record().assets.length,1);
  f.failUpload(false);
  assert.equal(reconcile(f.api,target,version,expected),1);
  assert.equal(f.calls.filter(c=>c==="create").length,1);
  assert.equal(f.calls.filter(c=>c==="upload:DeskImpulse-windows-x64-portable.zip").length,1);
  assert.equal(f.calls.filter(c=>c==="publish").length,1);
});

test("lost publication response is recovered read-only", () => {
  const f = fixture();
  f.failPublishResponse(true);
  assert.throws(()=>reconcile(f.api,target,version,expected),/response lost/);
  const calls = f.calls.slice();
  assert.equal(reconcile(f.api,target,version,expected),1);
  assert.deepEqual(f.calls,calls);
});

test("conflicting tag, target or digest cannot publish or overwrite", () => {
  const f = fixture();
  f.setTag("d".repeat(40));
  assert.throws(()=>reconcile(f.api,target,version,expected),/Conflicting existing tag/);
  assert.deepEqual(f.calls,[]);
  f.setTag(null);
  f.api.createDraft(version,"d".repeat(40));
  assert.throws(()=>reconcile(f.api,target,version,expected),/target mismatch/);
  f.record().target_commitish=target;
  f.record().assets.push({name:"DeskImpulse-windows-x64-portable.zip",state:"uploaded",digest:"sha256:wrong"});
  assert.throws(()=>reconcile(f.api,target,version,expected),/digest mismatch/);
  assert.deepEqual(f.calls,["create"]);
});

test("a stable but incomplete release is not modified", () => {
  const f = fixture();
  f.api.createDraft(version,target);
  f.record().draft=false;
  f.setTag(target);
  assert.throws(()=>reconcile(f.api,target,version,expected),/incomplete/);
  assert.deepEqual(f.calls,["create"]);
});

test("lookup failure does not turn into release creation", () => {
  const f = fixture();
  f.api.find=()=>{throw Error("network error");};
  assert.throws(()=>reconcile(f.api,target,version,expected),/network error/);
  assert.deepEqual(f.calls,[]);
});

test("versioned asset names are rejected before creating a release", () => {
  const f = fixture();
  const versioned = new Map([
    ["DeskImpulse-v0.1.14-windows-x64-portable.zip", {path:"old.zip",digest:"sha256:"+"b".repeat(64)}],
    ["DeskImpulse-v0.1.14-windows-x64-portable.zip.sha256", {path:"old.zip.sha256",digest:"sha256:"+"c".repeat(64)}]
  ]);
  assert.throws(()=>reconcile(f.api,target,version,versioned),/Stable ZIP/);
  assert.deepEqual(f.calls,[]);
});

test("successful publication requires the latest endpoint to identify the exact stable release", () => {
  const f = fixture();
  f.api.latest=()=>({id:99,tag_name:"v0.1.10",draft:false,prerelease:false});
  assert.throws(()=>reconcile(f.api,target,version,expected),/Latest stable release/);
  assert.equal(f.calls.filter(c=>c==="publish").length,1);
});
