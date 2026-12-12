"use strict";

const ARCHIVE_NAME = "DeskImpulse-windows-x64-portable.zip";
const CHECKSUM_NAME = ARCHIVE_NAME + ".sha256";

function requireState(condition, message) {
  if (!condition) throw new Error(message);
}

function verifyRecord(record, target, version, expected, tagCommit, complete) {
  requireState(record && Number.isSafeInteger(record.id) && record.id > 0, "Invalid release identity");
  requireState(record.tag_name === version && record.prerelease === false, "Conflicting release version or prerelease");
  requireState(typeof record.draft === "boolean", "Invalid draft state");
  requireState(tagCommit === null ? record.draft && record.target_commitish === target : tagCommit === target, "Release target mismatch");
  requireState(Array.isArray(record.assets), "Release asset list missing");
  const names = new Set();
  for (const asset of record.assets) {
    requireState(!names.has(asset.name) && expected.has(asset.name), "Unexpected or duplicate release asset");
    names.add(asset.name);
    requireState(asset.state === "uploaded" && asset.digest === expected.get(asset.name).digest, "Release asset incomplete or digest mismatch: " + asset.name);
  }
  if (complete || !record.draft) requireState(names.size === expected.size, "Release assets incomplete");
  return names;
}

function reconcile(api, target, version, expected) {
  requireState(/^[a-f0-9]{40}$/.test(target), "Invalid release commit");
  requireState(/^v\d+\.\d+\.\d+$/.test(version), "Invalid stable version");
  requireState(expected.size === 2 && expected.has(ARCHIVE_NAME) && expected.has(CHECKSUM_NAME), "Stable ZIP and SHA256 asset names required");
  function checkTag() {
    const tag = api.tag(version);
    requireState(tag === null || tag === target, "Conflicting existing tag");
    return tag;
  }
  let tag = checkTag();
  let record = api.find(version);
  if (!record) {
    api.createDraft(version, target);
    record = api.find(version);
  }
  const id = record?.id;
  function refresh(complete = false) {
    tag = checkTag();
    const next = api.find(version);
    requireState(next?.id === id, "Release identity changed");
    const names = verifyRecord(next, target, version, expected, tag, complete);
    record = next;
    return names;
  }
  let names = refresh();
  if (record.draft) {
    for (const [name, asset] of expected) {
      names = refresh();
      if (!record.draft) break;
      if (!names.has(name)) api.upload(version, asset.path);
    }
    refresh(true);
    if (record.draft) api.publish(version);
  }
  refresh(true);
  requireState(record.draft === false && tag === target, "Stable release or tag not verified");
  const latest = api.latest();
  requireState(latest?.id === record.id && latest.tag_name === version && latest.draft === false && latest.prerelease === false, "Latest stable release does not match the verified release");
  verifyRecord(latest, target, version, expected, tag, true);
  return record.id;
}

module.exports = { reconcile, verifyRecord };

if (require.main === module) {
  const { execFileSync } = require("node:child_process");
  const { createHash } = require("node:crypto");
  const fs = require("node:fs");
  const path = require("node:path");
  const [target, version, ...files] = process.argv.slice(2);
  const repo = process.env.GITHUB_REPOSITORY;
  requireState(/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repo || ""), "Repository missing");
  requireState(process.env.GITHUB_EVENT_NAME === "workflow_dispatch" && process.env.GITHUB_REF === "refs/heads/master", "Explicit master publication required");
  const expected = new Map(files.map(file => {
    const absolute = path.resolve(file);
    return [path.basename(absolute), { path: absolute, digest: "sha256:" + createHash("sha256").update(fs.readFileSync(absolute)).digest("hex") }];
  }));
  function run(program, args) {
    return execFileSync(program, args, { encoding: "utf8", maxBuffer: 16 * 1024 * 1024, stdio: ["ignore", "pipe", "inherit"] }).trim();
  }
  const api = {
    tag(tag) {
      const result = run("git", ["ls-remote", "--tags", "origin", "refs/tags/" + tag, "refs/tags/" + tag + "^{}"]);
      if (!result) return null;
      const entries = result.split(/\r?\n/).map(line => line.split(/\s+/));
      requireState(entries.every(([sha, ref]) => /^[a-f0-9]{40}$/.test(sha) && ["refs/tags/" + tag, "refs/tags/" + tag + "^{}"].includes(ref)), "Invalid tag response");
      const peeled = entries.filter(([, ref]) => ref.endsWith("^{}"));
      const ordinary = entries.filter(([, ref]) => !ref.endsWith("^{}"));
      requireState(ordinary.length === 1 && peeled.length <= 1, "Ambiguous tag response");
      return (peeled[0] || ordinary[0])[0];
    },
    find(tag) {
      const pages = JSON.parse(run("gh", ["api", "--paginate", "--slurp", "repos/" + repo + "/releases?per_page=100"]));
      const matches = pages.flat().filter(record => record.tag_name === tag);
      requireState(matches.length <= 1, "Multiple releases for tag");
      if (!matches.length) return null;
      return JSON.parse(run("gh", ["api", "repos/" + repo + "/releases/" + matches[0].id]));
    },
    latest() {
      return JSON.parse(run("gh", ["api", "repos/" + repo + "/releases/latest"]));
    },
    createDraft(tag, commit) {
      run("gh", ["release", "create", tag, "--repo", repo, "--draft", "--target", commit, "--title", "DeskImpulse " + tag, "--notes-file", "CHANGELOG.md"]);
    },
    upload(tag, file) {
      run("gh", ["release", "upload", tag, "--repo", repo, file]);
    },
    publish(tag) {
      run("gh", ["release", "edit", tag, "--repo", repo, "--draft=false", "--prerelease=false", "--latest"]);
    }
  };
  const id = reconcile(api, target, version, expected);
  console.log("Verified stable release " + version + " (" + id + ") for " + target);
}
