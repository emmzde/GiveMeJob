// Keep a local RC on its own Windows identity across upgrades. The release
// build is never rewritten: only a new, ignored RC staging tree is changed.
import { strict as assert } from "node:assert";
import { createHash } from "node:crypto";
import {
  copyFileSync, cpSync, existsSync, lstatSync, mkdirSync, readFileSync,
  readdirSync, realpathSync, symlinkSync, writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const web = "apps/desktop";
const native = web + "/src-tauri";
const target = native + "/target";
const json = (path) => JSON.parse(readFileSync(join(root, path), "utf8"));
const version = json("package.json").version;
assert.match(version, /^\d+\.\d+\.\d+(?:-rc\.[1-9]\d*)?$/);
const stage = join(root, ".tmp", "rc-" + version);
const proof = target + "/verified-build.json";

function files(folder, allowed) {
  const found = [];
  for (const entry of readdirSync(join(root, folder), { withFileTypes: true })) {
    const path = folder + "/" + entry.name;
    if (entry.isDirectory()) found.push(...files(path, allowed));
    else {
      assert(entry.isFile() && allowed.test(entry.name), "Unexpected packaging input: " + path);
      found.push(path);
    }
  }
  return found;
}

function digest(paths) {
  return Object.fromEntries(paths.sort().map((path) => {
    const full = join(root, path);
    assert.equal(realpathSync(full), full, "Input must not be a link: " + path);
    return [path, createHash("sha256").update(readFileSync(full)).digest("hex")];
  }));
}

function capture() {
  const frontend = digest(files(web + "/dist", /\.(?:html|css|js|svg|ico|png|webp|woff2)$/));
  assert(frontend[web + "/dist/index.html"], "Missing production index");
  const backend = digest([
    "package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml",
    "tools/catalog_export/schema.sql", "tools/windows-rc.mjs", web + "/package.json",
    ...["Cargo.toml", "Cargo.lock", "build.rs", "tauri.conf.json", "resources/THIRD-PARTY-NOTICES.txt"]
      .map((file) => native + "/" + file),
    ...files(native + "/src", /\.rs$/), ...files(native + "/icons", /\.(?:ico|png)$/),
    ...files(native + "/capabilities", /\.json$/),
    "config/catalog-manifest.json", "config/search/benchmark-v1.json", "config/skills/taxonomy.json",
    "config/search/role_aliases.json", "config/search/skill_aliases.json", "config/search/typo_dictionary.json",
  ]);
  return { version, frontend, backend };
}

function transform(path, before, after, count = 1) {
  const file = join(stage, native, path);
  const content = readFileSync(file, "utf8");
  assert.equal(content.split(before).length - 1, count, "Unexpected profile layout: " + path);
  writeFileSync(file, content.replaceAll(before, after));
}

function stageRc(build) {
  assert(!existsSync(stage), "Use a fresh checkout; do not overwrite an earlier RC.");
  mkdirSync(dirname(stage), { recursive: true });
  assert.equal(realpathSync(dirname(stage)), dirname(stage));
  mkdirSync(stage);
  for (const path of [...Object.keys(build.backend), ...Object.keys(build.frontend)]) {
    const to = join(stage, path);
    mkdirSync(dirname(to), { recursive: true });
    copyFileSync(join(root, path), to);
  }
  const config = json(native + "/tauri.conf.json");
  config.productName = "GiveMeJob! RC";
  config.mainBinaryName = "GiveMeJob-RC";
  config.identifier = "com.emmzde.givemejob.rc200";
  config.app.windows[0].title = config.productName;
  writeFileSync(join(stage, native, "tauri.conf.json"), JSON.stringify(config, null, 2) + "\n");

  for (const file of ["src/catalog.rs", "src/user.rs"]) {
    transform(file, '.join("GiveMeJob!")', '.join("GiveMeJob! RC")');
  }
  transform("src/emmy/credentials.rs", "GiveMeJob!/Emmy/", "GiveMeJob! RC/Emmy/", 3);
  transform("src/emmy/credentials.rs", 'wide("GiveMeJob!")', 'wide("GiveMeJob! RC")');
  for (const key of Object.keys(build.backend).filter((key) => key.endsWith(".rs"))) {
    const src = readFileSync(join(stage, key), "utf8");
    assert(!src.includes('GiveMeJob!/Emmy/') && !src.includes('.join("GiveMeJob!")'),
      "Unisolated profile or provider access: " + key);
  }

  // Reuse dependency intermediates only. The main binary, metadata, resources
  // and installer are rebuilt from the RC stage, never taken from a profile.
  for (const cache of [".tauri", "release"]) {
    cpSync(join(root, target, cache), join(stage, target, cache), {
      recursive: true, preserveTimestamps: true, force: false, errorOnExist: true,
      filter(path) {
        const name = basename(path);
        return !lstatSync(path).isSymbolicLink() &&
          !/^(?:givemejob|libgivemejob|\.cargo-)/i.test(name) &&
          !["bundle", "nsis", "package-check"].includes(name);
      },
    });
  }
  symlinkSync(join(root, web, "node_modules"), join(stage, web, "node_modules"), "junction");
  writeFileSync(join(stage, proof), JSON.stringify(build));
}

switch (process.argv[2]) {
  case "record": {
    const build = capture();
    writeFileSync(join(root, proof), JSON.stringify(build));
    console.log("Recorded production files:", Object.keys(build.frontend).length);
    break;
  }
  case "check":
  case "stage": {
    assert(!version.includes("-"), "Standard prereleases cannot replace a side-by-side local RC.");
    const build = capture();
    const publicDir = ".artifacts/windows-public-v" + version;
    assert(existsSync(join(root, publicDir, "SHA256SUMS.txt")), "Package the public build first.");
    assert.deepEqual(build, json(proof), "Inputs changed after packaging. Build a new public candidate.");
    if (process.argv[2] === "stage") stageRc(build);
    break;
  }
  case "verify": {
    const expected = json(proof);
    const actual = capture();
    assert.deepEqual(actual.frontend, expected.frontend, "RC frontend differs from public assets.");
    for (const path of ["tauri.conf.json", "src/catalog.rs", "src/user.rs", "src/emmy/credentials.rs"]) {
      delete expected.backend[native + "/" + path];
      delete actual.backend[native + "/" + path];
    }
    assert.deepEqual(actual.backend, expected.backend, "Unexpected RC native differences.");
    console.log("Frozen production frontend verified:", Object.keys(actual.frontend).length, "files");
    break;
  }
  default:
    throw new Error("Expected record, check, stage or verify");
}
