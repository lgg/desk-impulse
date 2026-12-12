"use strict";
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { classify } = require("./audit-target.cjs");

const lock = ["app", "windows-build", "windows-dev", "linux-only"].map(name =>
  '[[package]]\nname = "' + name + '"\nversion = "1.0.0"\n').join("\n");
function fixture() {
  const packages = ["app", "windows-build", "windows-dev", "linux-only"].map(name => ({id:name,name,version:"1.0.0"}));
  return {
    packages,
    workspace_members:["app"],
    resolve:{nodes:[
      {id:"app",deps:[
        {pkg:"windows-build",dep_kinds:[{kind:"build",target:null}]},
        {pkg:"windows-dev",dep_kinds:[{kind:"dev",target:null}]}
      ]},
      {id:"windows-build",deps:[]},
      {id:"windows-dev",deps:[]},
      {id:"linux-only",deps:[]}
    ]}
  };
}
function entry(name, id="RUSTSEC-test") {
  return {package:{name,version:"1.0.0"},advisory:{id}};
}
function report(vulnerabilities, warnings={}) {
  return {vulnerabilities:{found:vulnerabilities.length>0,count:vulnerabilities.length,list:vulnerabilities},warnings};
}

test("all reachable build and dev dependencies remain in the Windows gate",()=>{
  const result = classify(report([entry("windows-build"),entry("windows-dev"),entry("linux-only")]),1,fixture(),lock);
  assert.deepEqual(result.blocking.map(x=>x.package),["windows-build@1.0.0","windows-dev@1.0.0"]);
  assert.deepEqual(result.outsideTarget.map(x=>x.package),["linux-only@1.0.0"]);
});

test("non-target vulnerability is recorded, not silently discarded",()=>{
  const result = classify(report([entry("linux-only")]),1,fixture(),lock);
  assert.equal(result.blocking.length,0);
  assert.equal(result.outsideTarget.length,1);
});

test("maintenance warnings are retained; unsound and yanked dependencies block",()=>{
  const result = classify(report([],{
    unmaintained:[entry("windows-build")],
    unsound:[entry("windows-dev")],
    yanked:[{package:{name:"windows-build",version:"1.0.0"}}]
  }),0,fixture(),lock);
  assert.equal(result.applicable.length,3);
  assert.deepEqual(result.blocking.map(x=>x.kind),["unsound","yanked"]);
});

test("malformed report, failed scanner or unresolved graph fails closed",()=>{
  assert.throws(()=>classify({},1,fixture(),lock),/Incomplete/);
  assert.throws(()=>classify(report([]),1,fixture(),lock),/inconsistent/);
  assert.throws(()=>classify(report([entry("unknown")]),1,fixture(),lock),/absent/);
  const meta=fixture();
  meta.resolve.nodes.pop();
  meta.resolve.nodes[0].deps.push({pkg:"linux-only",dep_kinds:[{kind:null,target:null}]});
  assert.throws(()=>classify(report([]),0,meta,lock),/Unresolved/);
});
