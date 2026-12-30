// Contract tests for the CI/release pipeline: parse the workflow YAML and
// pin the invariants that keep the pipeline safe — what each workflow may and
// may not do — so a refactor that breaks the wiring fails here, not on main.
import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import { parse } from "yaml";
import { join } from "node:path";
import { gitRepo } from "./gitRepo.test-support.mjs";
import { isRecord } from "./lib/guards.mjs";
import { git, TOOLS_ENV } from "./tools.test-support.mjs";

/** @typedef {{ id?: string, name?: string, uses?: string, run?: string, if?: string, env?: unknown, with?: Record<string, unknown> }} Step */
/** @typedef {{ if?: string, uses?: string, needs?: unknown, with?: Record<string, unknown>, outputs?: unknown, strategy?: unknown, "runs-on"?: unknown, "timeout-minutes"?: unknown, steps?: Step[], permissions?: unknown, secrets?: unknown, concurrency?: unknown }} Job */
/** @typedef {{ on: Record<string, unknown>, jobs: Record<string, Job>, concurrency?: unknown, permissions?: unknown }} Workflow */


/**
 * @param {Record<string, unknown>} record
 * @param {string[]} keys
 */
function stringsOrAbsent(record, keys) {
  return keys.every((key) => record[key] === undefined || typeof record[key] === "string");
}

/**
 * @param {unknown} value
 * @returns {value is Step}
 */
function isStep(value) {
  return (
    isRecord(value) &&
    stringsOrAbsent(value, ["name", "uses", "run", "if"]) &&
    (value.with === undefined || isRecord(value.with))
  );
}

/**
 * @param {unknown} value
 * @returns {value is Job}
 */
function isJob(value) {
  return (
    isRecord(value) &&
    stringsOrAbsent(value, ["if", "uses"]) &&
    (value.with === undefined || isRecord(value.with)) &&
    (value.steps === undefined || (Array.isArray(value.steps) && value.steps.every(isStep)))
  );
}

/**
 * @param {unknown} value
 * @returns {value is Workflow}
 */
function isWorkflow(value) {
  return isRecord(value) && isRecord(value.on) && isRecord(value.jobs) && Object.values(value.jobs).every(isJob);
}

/**
 * @param {string} name
 * @returns {Workflow}
 */
function workflow(name) {
  const parsed = parse(
    readFileSync(
      fileURLToPath(new URL(`../.github/workflows/${name}`, import.meta.url)),
      "utf8",
    ),
  );
  if (!isWorkflow(parsed)) throw new Error(`${name} is not a workflow of jobs and steps`);
  return parsed;
}

/**
 * @template T
 * @param {T | undefined} value
 * @param {string} what
 * @returns {T}
 */
function required(value, what) {
  if (value === undefined) throw new Error(`no ${what}`);
  return value;
}

/**
 * What a nested YAML mapping holds at `path`; absent is a failure by name.
 * @param {unknown} root
 * @param {...string} path
 * @returns {unknown}
 */
function at(root, ...path) {
  let current = root;
  for (const key of path) {
    if (!isRecord(current) || !(key in current)) throw new Error(`no ${path.join(".")}`);
    current = current[key];
  }
  return current;
}

/**
 * @param {unknown} value
 * @param {string} what
 * @returns {string}
 */
function text(value, what) {
  if (typeof value !== "string") throw new Error(`${what}: expected text`);
  return value;
}

/**
 * @param {Job} job
 * @returns {Step[]}
 */
function stepsOf(job) {
  return required(job.steps, "steps in the job");
}

/** @param {string} name @returns {Step[]} */
function composite(name) {
  const data = parse(readFileSync(new URL("../.github/actions/" + name + "/action.yml", import.meta.url), "utf8"));
  const steps = at(data, "runs", "steps");
  if (!Array.isArray(steps) || !steps.every(isStep)) throw new Error("Invalid action " + name);
  return steps;
}

/** @param {Step[]} steps @param {string} action */
function uses(steps, action) {
  return required(steps.find((s) => s.uses?.split("@")[0] === action), action);
}

/** @param {Job} job */
function commands(job) {
  return stepsOf(job).flatMap((step) => step.run?.trim().split("\n").map((line) => line.trim()) ?? []);
}

/** @param {string} path */
function output(path) {
  return "${{ " + path + " }}";
}

const manual = workflow("release.yml");
const ci = workflow("ci.yml");
const main = workflow("main.yml");
const bundle = workflow("build-macos.yml");
const { changes, checks, web, native, mac, publish } = ci.jobs;
const packaging = ci.jobs.package;
const build = bundle.jobs.build;
const setup = composite("setup");
const store = composite("store");
const restore = composite("restore");
const requiredJobs = [checks, web, native];

describe("workflow entry points", () => {
  it("checks every pull request and the merge queue, keeps the caches on main, and releases only by hand", () => {
    expect(Object.keys(ci.on)).toEqual(["pull_request", "merge_group", "workflow_dispatch", "workflow_call"]);
    expect(at(ci.on, "pull_request", "branches")).toEqual(["main"]);
    expect(main.on).toEqual({ push: { branches: ["main"] } });
    expect(Object.keys(bundle.on)).toEqual(["workflow_call"]);
    expect(Object.keys(manual.on)).toEqual(["workflow_dispatch"]);
  });

  it("names a release once, one run at a time, and hands the version to the build and the publication", () => {
    const { version } = manual.jobs;
    // A called job in the same group would wait for its own run.
    expect(manual.concurrency).toEqual({
      group: output("inputs.publish && 'release' || format('release-test-{0}', github.run_id)"),
      "cancel-in-progress": false,
    });
    expect(publish.concurrency).toBeUndefined();
    const checkout = uses(stepsOf(version), "actions/checkout");
    expect(checkout.with).toEqual({ "persist-credentials": false, "fetch-depth": 0 });
    expect(commands(version)).toContain('version="$(git tag --list | node scripts/release-version.mjs next)"');
    expect(version.outputs).toEqual({ version: output("steps.version.outputs.version") });
    expect(packaging.with?.version).toBe(output("inputs.version"));
    for (const job of [build, publish]) expect(at(job, "env", "RELEASE_VERSION")).toBe(output("inputs.version"));
    const stamp = stepsOf(build).findIndex((s) => s.run === 'node scripts/release-version.mjs stamp "$RELEASE_VERSION"');
    const bundling = stepsOf(build).findIndex((s) => s.run?.includes("build_keepdeck_app"));
    expect(stamp).toBeGreaterThan(-1);
    expect(stamp).toBeLessThan(bundling);
  });

  it("pins a manual ref once and leaves dry runs out of publication", () => {
    expect(at(manual.on, "workflow_dispatch", "inputs", "ref", "default")).toBe("main");
    expect(at(manual.on, "workflow_dispatch", "inputs", "publish")).toMatchObject({ type: "boolean", default: true });
    const pin = manual.jobs.pin;
    expect(uses(stepsOf(pin), "actions/checkout").with?.ref).toBe(output("inputs.ref"));
    expect(commands(pin).join("\n")).toContain("git rev-parse HEAD");
    expect(commands(pin).join("\n")).toContain("git rev-list --first-parent origin/main");
    expect(manual.jobs.ci.with).toEqual({
      sha: output("needs.pin.outputs.sha"), version: output("needs.version.outputs.version"), package: true, publish: output("inputs.publish"),
      sign: output("needs.pin.outputs.sign == 'true'"),
    });
    expect(manual.jobs.ci).toMatchObject({ needs: ["version", "pin"], uses: "./.github/workflows/ci.yml" });
  });
});

describe("what a manual run signs, its pin script on a real history", () => {
  /** @type {string} */
  let dir;
  afterEach(() => rmSync(dir, { recursive: true, force: true }));

  /** main, one merge long, as checked out from origin. */
  function checkout() {
    dir = gitRepo([{ subject: "base" }, { subject: "merge", merge: true }]);
    git(dir, "update-ref", "refs/remotes/origin/main", "main");
  }

  /** @param {boolean} publish @param {string} [ref] */
  function pin(publish, ref = "refs/heads/main") {
    const script = required(stepsOf(manual.jobs.pin).find((s) => s.run)?.run, "pin script");
    const file = join(dir, ".git", "output");
    writeFileSync(file, "");
    const result = spawnSync("bash", ["-e", "-c", script], {
      cwd: dir, env: { ...TOOLS_ENV, GITHUB_OUTPUT: file, GITHUB_REF: ref, PUBLISH: String(publish) },
    });
    return { status: result.status, output: readFileSync(file, "utf8") };
  }

  it("signs a commit of main's first-parent history, for a workflow on main only", () => {
    checkout();
    expect(pin(true)).toEqual({ status: 0, output: "sha=" + git(dir, "rev-parse", "HEAD") + "\nsign=true\n" });
    expect(pin(true, "refs/heads/side")).toEqual({ status: 1, output: "" });
  });

  it("refuses to publish a commit main only merged, and leaves its dry run unsigned", () => {
    checkout();
    git(dir, "checkout", "-q", "--detach", "side");
    expect(pin(true)).toEqual({ status: 1, output: "" });
    expect(pin(false)).toEqual({ status: 0, output: "sha=" + git(dir, "rev-parse", "HEAD") + "\nsign=false\n" });
  });
});

describe("runner and permission boundaries", () => {
  it("takes a Mac only for its own code and the build, and restricts writes to publish", () => {
    const macJobs = new Set(["ci.yml:mac", "build-macos.yml:build"]);
    const names = readdirSync(new URL("../.github/workflows/", import.meta.url)).filter((n) => /\.ya?ml$/.test(n));
    const steps = [...setup, ...store, ...restore, ...composite("linux-libraries")];
    for (const name of names) {
      const flow = workflow(name);
      expect(flow.permissions).toEqual({ contents: "read" });
      for (const [id, job] of Object.entries(flow.jobs)) {
        if (job.uses) {
          expect(job.secrets).toBeTypeOf("object");
          expect(Object.keys(isRecord(job.secrets) ? job.secrets : {}).sort()).toEqual([
            "TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
          ]);
          continue;
        }
        const windowsStderr = name === "git-stderr-windows.yml" && id === "inherited-stderr";
        const expectedRunner = windowsStderr ? "windows-2025"
          : macJobs.has(name + ":" + id) ? "macos-26" : "ubuntu-24.04";
        expect(job["runs-on"], name + ":" + id).toBe(expectedRunner);
        expect(job["timeout-minutes"]).toBeGreaterThan(0);
        expect(job["timeout-minutes"]).toBeLessThan(360);
        const write = name === "ci.yml" && id === "publish";
        expect(job.permissions ?? flow.permissions).toEqual({ contents: write ? "write" : "read" });
        const checkout = uses(stepsOf(job), "actions/checkout");
        if (!write) expect(checkout.with?.["persist-credentials"]).toBe(false);
        if (name === "ci.yml") expect(checkout.with?.ref).toBe(output("inputs.sha || github.sha"));
        if (name === "build-macos.yml") expect(checkout.with?.ref).toBe(output("inputs.sha"));
        expect(job).not.toHaveProperty("continue-on-error");
        steps.push(...stepsOf(job));
      }
    }
    for (const step of steps) {
      expect(step).not.toHaveProperty("continue-on-error");
      if (step.uses && !step.uses.startsWith("./")) expect(step.uses).toMatch(/@[a-f0-9]{40}$/);
    }
  });

  it("uses the frozen pnpm workspace in each consumer", () => {
    const manifest = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8"));
    expect(at(manifest, "packageManager")).toMatch(/^pnpm@10\.\d+\.\d+$/);
    expect(uses(setup, "pnpm/action-setup").with?.version).toBeUndefined();
    expect(uses(setup, "actions/setup-node").with).toEqual({ "node-version": 24, cache: "pnpm" });
    expect(setup.map((s) => s.run)).toContain("pnpm install --frozen-lockfile");
    for (const job of [...requiredJobs, mac, build]) uses(stepsOf(job), "./.github/actions/setup");
    expect(text(at(manifest, "scripts", "build"), "local build")).toMatch(/pnpm lint && pnpm typecheck && pnpm build:web/);
    expect(at(manifest, "scripts", "build:web")).toMatch(/node scripts\/check-builtin-tools\.mjs && .*vite build/);
    expect(at(manifest, "scripts", "build:web")).toMatch(/vite build && pnpm build:plugins && .*check-plugin-bundles/);
  });
});

describe("required checks and build reuse", () => {
  it("runs static checks alongside one frontend build", () => {
    expect(checks.needs).toBe("changes");
    expect(web.needs).toBe("changes");
    expect(commands(checks)).toEqual(expect.arrayContaining([
      "bash scripts/ci-lint-tools.sh", "actionlint -color",
      "pnpm lint:shell", "pnpm lint", "pnpm typecheck", "node scripts/ci-tests.mjs unit",
    ]));
    expect(commands(web)).toContain("pnpm build:web");
    expect([...requiredJobs, build].flatMap(commands).filter((line) => /^pnpm build/.test(line)))
      .toEqual(["pnpm build:web"]);
  });

  it("runs Rust and host checks on one Linux machine sharing the target dir", () => {
    expect(native.needs).toEqual(["changes", "web"]);
    expect(native["runs-on"]).toBe("ubuntu-24.04");
    expect(native["timeout-minutes"]).toBeGreaterThanOrEqual(60);
    expect(native.strategy).toBeUndefined();
    expect(native.outputs).toBeUndefined();
    const lines = commands(native);
    const test = "node scripts/ci-rust.mjs test";
    const verify = 'node scripts/ci-rust.mjs types "$TS_RS_EXPORT_DIR"';
    const hostBuild = "cargo build --locked -p keepdeck --features host-harness --bin kd-host";
    expect(lines).toEqual(expect.arrayContaining([
      test, verify, expect.stringContaining("TS_RS_EXPORT_DIR=$RUNNER_TEMP/"),
      "node scripts/ci-rust.mjs clippy", "node scripts/ci-rust.mjs bench", hostBuild,
      expect.stringMatching(/^cargo install diesel_cli .*2\.3\.13.*--locked$/),
    ]));
    expect(lines.indexOf(verify)).toBeGreaterThan(lines.indexOf(test));
    expect(lines.filter((line) => line === test)).toHaveLength(1);
    expect(lines.indexOf(hostBuild)).toBeGreaterThan(lines.indexOf(verify));
    const suite = required(stepsOf(native).find((s) => s.run === "node scripts/ci-tests.mjs host"), "host suite step");
    expect(lines.indexOf("node scripts/ci-tests.mjs host")).toBeGreaterThan(lines.indexOf(hostBuild));
    expect(at(suite.env, "KEEPDECK_HOST_BINARY")).toBe(output("github.workspace") + "/target/debug/kd-host");
    const keys = [native, mac, build].map((j) => uses(stepsOf(j), "Swatinem/rust-cache").with).map((w) => w?.["shared-key"] ?? w?.key);
    expect(new Set(keys).size).toBe(3);
  });

  it("checks on a Mac the crates whose code for it changed, and all of them before every release build", () => {
    const check = "node scripts/ci-mac.mjs";
    expect(mac.needs).toEqual(["changes", "web"]);
    expect(mac.if).toBe(output("!cancelled() && needs.web.result == 'success' && needs.changes.outputs.mac != 'none' && !inputs.package"));
    expect(commands(mac)).toEqual([check]);
    expect(at(stepsOf(mac).find((s) => s.run === check)?.env, "MAC_CRATES")).toBe(output("needs.changes.outputs.mac"));
    const steps = stepsOf(build);
    const checked = steps.findIndex((s) => s.run === check);
    expect(steps[checked].if).toBeUndefined();
    expect(steps[checked].env).toBeUndefined();
    expect(checked).toBeGreaterThan(-1);
    expect(checked).toBeLessThan(steps.findIndex((s) => s.run?.includes("release-version.mjs stamp")));
  });

  it("passes artifact IDs, source SHAs and checksums from producer to consumer", () => {
    for (const job of [web, build]) {
      for (const field of ["id", "sha", "digest"]) {
        expect(at(job.outputs, field)).toBe(output("steps.store.outputs." + field));
      }
    }
    /** @param {Job} job @param {string} kind @param {string} source */
    function transfer(job, kind, source) {
      const inputs = uses(stepsOf(job), "./.github/actions/restore").with;
      expect(inputs?.kind).toBe(kind);
      for (const field of ["id", "sha", "digest"]) {
        expect(inputs?.[field]).toBe(output(source + field));
      }
    }
    for (const job of [native, mac]) transfer(job, "web", "needs.web.outputs.");
    transfer(build, "web", "inputs.web-");
    transfer(publish, "assets", "needs.package.outputs.");
    for (const field of ["id", "sha", "digest"]) {
      expect(packaging.with?.["web-" + field]).toBe(output("needs.web.outputs." + field));
      expect(at(bundle.on, "workflow_call", "outputs", field, "value")).toBe(output("jobs.build.outputs." + field));
    }
    expect(uses(restore, "actions/download-artifact").with).toMatchObject({
      "artifact-ids": output("inputs.id"), "digest-mismatch": "error",
    });
    expect(restore[0].run).toContain('test "$(git rev-parse HEAD)" = "$SOURCE_SHA"');
    expect(restore.at(-1)?.run).toContain('ci-archive.sh unpack "$KIND" "$DIGEST"');
    expect(uses(store, "actions/upload-artifact").with?.["if-no-files-found"]).toBe("error");
  });
});

describe("what a pull request leaves out", () => {
  const skipsRust = "steps.plan.outputs.rust != 'false'";

  it("asks the change script on the merge and its parents", () => {
    expect(changes.needs).toBeUndefined();
    expect(changes.if).toBeUndefined();
    expect(uses(stepsOf(changes), "actions/checkout").with?.["fetch-depth"]).toBe(2);
    const step = required(stepsOf(changes).find((s) => s.run), "change script step");
    expect(step).toMatchObject({ id: "changes", run: 'node scripts/ci-changes.mjs >> "$GITHUB_OUTPUT"' });
    for (const check of ["checks", "web", "native", "mac"]) {
      expect(at(changes.outputs, check)).toBe(output("steps.changes.outputs." + check));
    }
  });

  it("compares the merge with its parents wherever it picks tests", () => {
    for (const job of [checks, native]) {
      expect(commands(job).some((line) => line.startsWith("node scripts/ci-tests.mjs"))).toBe(true);
      expect(uses(stepsOf(job), "actions/checkout").with?.["fetch-depth"]).toBe(2);
    }
  });

  it("runs a job unless told not to, so a failed answer skips nothing", () => {
    expect(checks.if).toBe(output("!cancelled() && needs.changes.outputs.checks != 'false'"));
    expect(web.if).toBe(output("!cancelled() && needs.changes.outputs.web != 'false'"));
    expect(native.if).toBe(output("!cancelled() && needs.web.result == 'success' && needs.changes.outputs.native != 'false'"));
  });

  it("plans the native job's steps first, and leaves a step out only when the plan says so", () => {
    const steps = stepsOf(native);
    const plan = required(steps.find((s) => s.id === "plan"), "plan step");
    expect(plan.if).toBeUndefined();
    expect(plan.run?.trim().split("\n")).toEqual([
      'node scripts/ci-rust.mjs plan >> "$GITHUB_OUTPUT"', 'node scripts/ci-tests.mjs plan >> "$GITHUB_OUTPUT"',
    ]);
    expect(steps.findIndex((s) => s.if)).toBeGreaterThan(steps.indexOf(plan));
    /** @param {string} condition */
    const under = (condition) => steps.filter((s) => s.if === condition).map((s) => s.run?.trim().split("\n").at(-1) ?? s.uses?.split("@")[0]);
    const skipsHost = "steps.plan.outputs.host != 'false'";
    expect(under([skipsRust, "steps.plan.outputs.commands != 'false'", skipsHost].join(" || "))).toEqual([
      "./.github/actions/linux-libraries", "Swatinem/rust-cache",
    ]);
    expect(under(skipsHost)).toEqual([
      "cargo build --locked -p keepdeck --features host-harness --bin kd-host", "node scripts/ci-tests.mjs host",
    ]);
    const page = required(steps.find((s) => s.if === "steps.plan.outputs.rust == 'false' && steps.plan.outputs.commands != 'false'"), "page commands step");
    const rest = steps.filter((s) => s.if && s !== page && !s.if.includes(skipsHost));
    for (const step of rest) expect(step.if?.startsWith(skipsRust)).toBe(true);
    // A filter that names no test passes with nothing run.
    const test = required(page.run?.split(" ").at(-1), "test name");
    expect(page.run).toBe("cargo test --locked -p keepdeck --lib " + test);
    expect(readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8")).toContain(`fn ${test}()`);
    expect(uses(steps, "Swatinem/rust-cache").with?.["save-if"]).toBe(output(skipsRust + " && github.event_name != 'merge_group'"));
  });

  it("fills on main the very caches the native job reads", () => {
    const steps = stepsOf(main.jobs.cache);
    const [look, fill, ...more] = steps.filter((s) => s.uses?.startsWith("Swatinem/rust-cache@"));
    const read = uses(stepsOf(native), "Swatinem/rust-cache");
    const { "save-if": _, ...key } = read.with ?? {};
    expect(more).toEqual([]);
    expect(look).toMatchObject({ id: "kept", uses: read.uses, with: { ...key, "lookup-only": true, "save-if": false } });
    expect(fill).toMatchObject({ uses: read.uses, with: key });
    expect(uses(steps, "actions/cache").with).toEqual(uses(stepsOf(native), "actions/cache").with);
    const missing = "steps.kept.outputs.cache-hit != 'true'";
    for (const step of steps.slice(steps.indexOf(look) + 1)) expect(step.if).toBe(missing);
  });
});

describe("release gates", () => {
  it("requires all checks, an explicit build request and a separate publication switch", () => {
    for (const job of [checks, web]) {
      for (const step of stepsOf(job)) expect(step.if).toBeUndefined();
    }
    expect(packaging.needs).toEqual(["checks", "web", "native"]);
    expect(packaging.if).toBe("inputs.package");
    expect(packaging.uses).toBe("./.github/workflows/build-macos.yml");
    expect(packaging.with).toMatchObject({ sha: output("inputs.sha"), sign: output("inputs.sign") });
    expect(publish.needs).toBe("package");
    expect(publish.if).toBe("inputs.publish && inputs.sign");
    expect(commands(publish)).toContain("node scripts/ci-release.mjs publish");
  });

  it("cancels superseded check-only runs and keeps package gates tied to workflow_call inputs", () => {
    expect(ci.concurrency).toEqual({
      group: "${{ inputs.package && format('ci-package-{0}-{1}', inputs.sha, inputs.publish) || format('ci-checks-{0}', github.ref) }}",
      "cancel-in-progress": "${{ !inputs.package }}",
    });
    // Inside a called workflow github.event_name is the caller's event, not
    // workflow_call. The package gates rely on `inputs` existing only for
    // workflow_call: the other events declare none here.
    expect(ci.on.pull_request).toEqual({ branches: ["main"] });
    expect(ci.on.workflow_dispatch ?? null).toBeNull();
    expect(at(ci.on, "workflow_call", "inputs")).toMatchObject({ package: { type: "boolean" }, publish: { type: "boolean" }, sign: { type: "boolean" } });
  });

  it("pins cross-platform lint binaries with a sha256 check for each supported OS", () => {
    const script = readFileSync(new URL("./ci-lint-tools.sh", import.meta.url), "utf8");
    expect(script).toContain("actionlint_1.7.12_darwin_arm64.tar.gz");
    expect(script).toContain("actionlint_1.7.12_linux_amd64.tar.gz");
    expect(script).toContain("shellcheck-v0.11.0.darwin.aarch64.tar.gz");
    expect(script).toContain("shellcheck-v0.11.0.linux.x86_64.tar.gz");
    expect(script).toContain("8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8");
    expect(script).toContain("b7af85e41cc99489dcc21d66c6d5f3685138f06d34651e6d34b42ec6d54fe6f6");
    expect(script).toContain("sha256sum -c -");
    expect(script).toContain("shasum -a 256 -c -");
  });

  it("restricts the signing key to trusted packaging and disables the second frontend build", () => {
    expect(build.strategy).toBeUndefined();
    for (const job of [build, publish]) {
      expect(uses(stepsOf(job), "actions/checkout").with?.["fetch-depth"]).toBe(0);
      expect(commands(job)).toContain("git merge-base --is-ancestor HEAD origin/main");
    }
    const sign = stepsOf(build).filter((s) => JSON.stringify(s.env ?? {}).includes("secrets."));
    expect(sign).toHaveLength(1);
    expect(at(sign[0].env, "TAURI_SIGNING_PRIVATE_KEY")).toBe(output("inputs.sign && secrets.TAURI_SIGNING_PRIVATE_KEY || ''"));
    expect(sign[0].run).toContain('"beforeBuildCommand":null');
    expect(sign[0].run).toContain("-- --locked");
    const preflight = required(stepsOf(build).find((s) => s.run === "node scripts/ci-release.mjs check"), "preflight");
    expect(preflight.if).toBe("inputs.sign");
    expect(stepsOf(build).indexOf(preflight)).toBeLessThan(stepsOf(build).indexOf(sign[0]));
    expect(commands(build)).toContain('bash scripts/ci-archive.sh compare web "$WEB_DIGEST"');
    for (const asset of [".zip", ".app.tar.gz", ".app.tar.gz.sig"]) {
      expect(commands(build).some((line) => line.endsWith("assets/KeepDeck-macos-arm64" + asset))).toBe(true);
    }
  });
});
