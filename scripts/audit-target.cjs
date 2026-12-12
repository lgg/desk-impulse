"use strict";

function requireState(condition, message) {
  if (!condition) throw new Error(message);
}

function key(pkg) {
  requireState(pkg && typeof pkg.name === "string" && typeof pkg.version === "string", "Missing package identity");
  return pkg.name + "@" + pkg.version;
}

function lockedPackages(lock) {
  const result = new Set();
  for (const section of lock.split(/^\[\[package\]\]\s*$/m).slice(1)) {
    const name = section.match(/^name = "([^"]+)"$/m)?.[1];
    const version = section.match(/^version = "([^"]+)"$/m)?.[1];
    requireState(name && version, "Invalid lockfile package");
    result.add(key({name, version}));
  }
  requireState(result.size > 0, "Empty lockfile");
  return result;
}

function targetPackages(metadata, lock) {
  requireState(Array.isArray(metadata.packages) && Array.isArray(metadata.workspace_members)
    && metadata.workspace_members.length > 0 && Array.isArray(metadata.resolve?.nodes), "Incomplete Cargo metadata");
  const packages = new Map(metadata.packages.map(pkg => [pkg.id, pkg]));
  const nodes = new Map(metadata.resolve.nodes.map(node => [node.id, node]));
  requireState(packages.size === metadata.packages.length && nodes.size === metadata.resolve.nodes.length, "Duplicate Cargo package identity");
  const visited = new Set();
  const reachable = new Set();
  const queue = [...metadata.workspace_members];
  while (queue.length) {
    const id = queue.pop();
    if (visited.has(id)) continue;
    const pkg = packages.get(id);
    const node = nodes.get(id);
    requireState(pkg && node && Array.isArray(node.deps), "Unresolved Cargo package: " + id);
    const packageKey = key(pkg);
    requireState(lock.has(packageKey), "Resolved package not in tracked lockfile: " + packageKey);
    visited.add(id);
    reachable.add(packageKey);
    for (const dep of node.deps) {
      requireState(typeof dep.pkg === "string" && Array.isArray(dep.dep_kinds) && dep.dep_kinds.length > 0, "Incomplete resolved dependency");
      // Cargo filters platform edges in metadata. Keep all dependency kinds,
      // including build and dev, because CI executes the workspace tests too.
      queue.push(dep.pkg);
    }
  }
  return reachable;
}

function classify(report, exitCode, metadata, lockText) {
  const locked = lockedPackages(lockText);
  const target = targetPackages(metadata, locked);
  const vulnerabilities = report?.vulnerabilities;
  requireState(vulnerabilities && Array.isArray(vulnerabilities.list)
    && vulnerabilities.count === vulnerabilities.list.length
    && vulnerabilities.found === (vulnerabilities.count > 0), "Incomplete RustSec vulnerability report");
  requireState(report.warnings && typeof report.warnings === "object" && !Array.isArray(report.warnings), "Incomplete RustSec warning report");
  requireState(exitCode === (vulnerabilities.found ? 1 : 0), "RustSec execution failed or reported inconsistent exit status");
  const applicable = [];
  const outsideTarget = [];
  function record(kind, entry) {
    const packageKey = key(entry.package);
    requireState(locked.has(packageKey), "RustSec reported a package absent from the tracked lockfile");
    const id = entry.advisory?.id || null;
    requireState(id || kind === "yanked", "Missing advisory identity");
    const item = {kind, id, package: packageKey};
    (target.has(packageKey) ? applicable : outsideTarget).push(item);
  }
  for (const entry of vulnerabilities.list) record("vulnerability", entry);
  for (const [kind, warnings] of Object.entries(report.warnings)) {
    requireState(Array.isArray(warnings), "Invalid RustSec warning group: " + kind);
    for (const entry of warnings) record(kind, entry);
  }
  return {
    target: "x86_64-pc-windows-msvc",
    resolvedPackages: [...target].sort(),
    applicable,
    outsideTarget,
    blocking: applicable.filter(item => item.kind !== "unmaintained")
  };
}

module.exports = { classify, lockedPackages, targetPackages };

if (require.main === module) {
  const fs = require("node:fs");
  const [reportPath, metadataPath, lockPath, exit, outputPath] = process.argv.slice(2);
  const read = path => fs.readFileSync(path, "utf8").replace(/^\uFEFF/, "");
  const result = classify(JSON.parse(read(reportPath)), Number(exit), JSON.parse(read(metadataPath)), read(lockPath));
  fs.writeFileSync(outputPath, JSON.stringify(result, null, 2) + "\n");
  console.log(JSON.stringify(result, null, 2));
  if (result.blocking.length) process.exitCode = 1;
}
