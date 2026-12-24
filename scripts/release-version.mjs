#!/usr/bin/env node
// Calendar versions: a release is named after the UTC day it is made,
// 2026.12.24, and the day's next ones after their count, 2026.12.24.1. Nobody
// picks a number, and the repository holds none: release.yml takes the day's
// next version from the tags, and the build stamps it into the manifests.
//
// Cargo and Tauri accept only three numbers without leading zeros, so the app
// carries the same version in another form: 2026.12.24.1 is 2026.1224.1
// there. release_version.rs in src-tauri turns it back for people to read.
//
//   git tag --list | node scripts/release-version.mjs next
//   node scripts/release-version.mjs stamp 2026.12.24.1
import { readFileSync, writeFileSync } from "node:fs";
import { isEntryPoint } from "./lib/entry.mjs";

const CARGO_TOML = "src-tauri/Cargo.toml";
const CARGO_LOCK = "Cargo.lock";
const LOCK_PACKAGE = "keepdeck";
const CALENDAR = /^(\d{4})\.(\d{2})\.(\d{2})(?:\.([1-9]\d*))?$/;
/** Releases before the calendar, whose app carried the version as it is. */
const NUMBERED = /^\d{1,3}\.\d+\.\d+$/;

/** @param {string} version */
export function isReleaseVersion(version) {
  return CALENDAR.test(version);
}

/** Whether a tag names a release, of either scheme.
 * @param {string} tag
 */
export function isReleaseTag(tag) {
  return CALENDAR.test(tag) || NUMBERED.test(tag);
}

/** The version a release made at `now` gets.
 * @param {Date} now
 * @param {readonly string[]} tags every tag of the repository
 * @returns {string}
 */
export function nextVersion(now, tags) {
  const day = now.toISOString().slice(0, 10).replaceAll("-", ".");
  const counts = tags.filter((tag) => isReleaseVersion(tag) && tag.startsWith(day))
    .map((tag) => Number(tag.split(".")[3] ?? 0));
  return counts.length ? `${day}.${Math.max(...counts) + 1}` : day;
}

/** The form of a release's version the app carries.
 * @param {string} version
 * @returns {string}
 */
export function appVersion(version) {
  const [, year, month, day, count = "0"] = CALENDAR.exec(version) ?? [];
  if (year) return `${year}.${Number(month + day)}.${count}`;
  if (NUMBERED.test(version)) return version;
  throw new Error(`unsupported version format: ${version}`);
}

/** Numeric compare of two dotted versions; a missing segment is zero. Mirrors
 *  src/domain/changelog.ts's compareVersions, deliberately not shared: that
 *  one runs in the bundled app (BigInt + a non-numeric fallback), this one in
 *  a zero-build Node script on validated inputs — change both if the version
 *  ranking rules ever move.
 * @param {string} a
 * @param {string} b
 * @returns {number}
 */
export function compareVersions(a, b) {
  const aa = a.split(".");
  const bb = b.split(".");
  const last = Math.max(aa.length, bb.length);
  for (let i = 0; i < last; i++) {
    const diff = Number(aa[i] ?? "0") - Number(bb[i] ?? "0");
    if (diff !== 0) return diff;
  }
  return 0;
}

/** Only the [package] version sits at line start; dependency versions live
 *  mid-line inside tables and never match.
 * @param {string} toml
 * @param {string} version
 * @returns {string}
 */
export function setCargoVersion(toml, version) {
  const line = /^version\s*=\s*"[^"]+"/m;
  if (!line.test(toml)) throw new Error(`no package version found in ${CARGO_TOML}`);
  return toml.replace(line, `version = "${version}"`);
}

/**
 * @param {string} lock
 * @param {string} name
 * @param {string} version
 * @returns {string}
 */
export function setLockVersion(lock, name, version) {
  const entry = new RegExp(`(\\[\\[package\\]\\]\\nname = "${name}"\\nversion = ")[^"]+(")`);
  if (!entry.test(lock)) throw new Error(`package ${name} not found in ${CARGO_LOCK}`);
  return lock.replace(entry, `$1${version}$2`);
}

/** Make the checkout in the current folder build `version`.
 * @param {string} version
 */
function stamp(version) {
  if (!isReleaseVersion(version)) throw new Error(`not a release version: ${version}`);
  const carried = appVersion(version);
  writeFileSync(CARGO_TOML, setCargoVersion(readFileSync(CARGO_TOML, "utf8"), carried));
  writeFileSync(CARGO_LOCK, setLockVersion(readFileSync(CARGO_LOCK, "utf8"), LOCK_PACKAGE, carried));
  console.log(`KeepDeck ${version}, ${carried} in the app`);
}

if (isEntryPoint(import.meta.url)) {
  const [command, version] = process.argv.slice(2);
  if (command === "next") console.log(nextVersion(new Date(), readFileSync(0, "utf8").split("\n")));
  else if (command === "stamp" && version) stamp(version);
  else throw new Error("usage: release-version.mjs next | stamp <version>");
}
