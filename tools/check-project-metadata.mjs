import { readFileSync } from "node:fs";

function readJson(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}

function readTomlVersion(path, packageHeader) {
  const source = readFileSync(path, "utf8");
  const sectionPattern = packageHeader
    ? /\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m
    : /\[project\][\s\S]*?^version\s*=\s*"([^"]+)"/m;
  const match = source.match(sectionPattern);
  if (match === null) throw new Error(`Cannot read project version from ${path}`);
  return match[1];
}

const versions = new Map([
  ["package.json", readJson("package.json").version],
  ["apps/desktop/package.json", readJson("apps/desktop/package.json").version],
  ["apps/desktop/src-tauri/tauri.conf.json", readJson("apps/desktop/src-tauri/tauri.conf.json").version],
  ["apps/desktop/src-tauri/Cargo.toml", readTomlVersion("apps/desktop/src-tauri/Cargo.toml", true)],
]);

const uniqueVersions = new Set(versions.values());
if (uniqueVersions.size !== 1) {
  const details = [...versions].map(([path, version]) => `${path}: ${version}`).join("\n");
  throw new Error(`Project versions are not aligned:\n${details}`);
}

const [version] = uniqueVersions;
// Windows VERSIONINFO uses unsigned 16-bit numbers. Keep the complete SemVer
// in all user-visible/ordering fields; the fixed binary fields alone are lossy.
const match = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-rc\.([1-9]\d*))?$/.exec(version);
if (!match || match.slice(1, 4).some((part) => Number(part) > 65535)) {
  throw new Error("Expected Windows-compatible major.minor.patch or major.minor.patch-rc.N");
}
const pythonVersion = version.replace("-rc.", "rc");
const uvVersion = readFileSync("uv.lock", "utf8")
  .match(/^name = "givemejob"\r?\nversion = "([^"]+)"/m)?.[1];
if (readTomlVersion("pyproject.toml", false) !== pythonVersion || uvVersion !== pythonVersion) {
  throw new Error("Use the equivalent PEP 440 version in pyproject.toml and uv.lock: " + pythonVersion);
}

const tauri = readJson("apps/desktop/src-tauri/tauri.conf.json");
const desktop = readJson("apps/desktop/package.json");
const api = desktop.dependencies["@tauri-apps/api"];
const locked = readFileSync("apps/desktop/src-tauri/Cargo.lock", "utf8");
const jsLock = readFileSync("pnpm-lock.yaml", "utf8").replaceAll("\r\n", "\n");
const crate = locked.match(/^name = "tauri"\r?\nversion = "([^"]+)"/m)?.[1];
const app = locked.match(/^name = "givemejob-desktop"\r?\nversion = "([^"]+)"/m)?.[1];
const minor = (v) => v?.match(/^(\d+\.\d+)\.\d+$/)?.[1];
if (!minor(api) || minor(api) !== minor(crate) || app !== version ||
    !jsLock.includes(`'@tauri-apps/api':\n        specifier: ${api}\n        version: ${api}\n`) ||
    !jsLock.includes(`'@tauri-apps/api@${api}':`)) {
  throw new Error(`Check desktop lockfiles and Tauri minor versions (JS ${api}, Rust ${crate}).`);
}
if (tauri.identifier !== "com.emmzde.givemejob" || tauri.productName !== "GiveMeJob!" ||
    tauri.mainBinaryName != null || JSON.stringify(tauri.bundle.targets) !== '["nsis"]' ||
    tauri.bundle.createUpdaterArtifacts || tauri.bundle.windows?.certificateThumbprint != null ||
    tauri.bundle.windows?.signCommand != null || tauri.bundle.windows?.nsis?.template != null ||
    tauri.bundle.windows?.nsis?.installerHooks != null ||
    tauri.bundle.windows?.nsis?.installMode !== "currentUser" || tauri.bundle.windows?.allowDowngrades !== false ||
    tauri.bundle.windows?.nsis?.compression !== "zlib" ||
    JSON.stringify(tauri.bundle.resources) !== '["resources/THIRD-PARTY-NOTICES.txt"]' ||
    tauri.bundle.externalBin != null || tauri.bundle.useLocalToolsDir !== true) {
  throw new Error("Expected the source-free, per-user Windows bundle. Do not ship catalogs, profiles or sidecars.");
}
if (!readFileSync("apps/desktop/src-tauri/resources/THIRD-PARTY-NOTICES.txt", "utf8").trim()) {
  throw new Error("The Windows installation and portable package must include third-party notices.");
}

const tag = process.env.GITHUB_REF_TYPE === "tag" ? process.env.GITHUB_REF_NAME : undefined;
if (tag !== undefined && tag !== `v${version}`) {
  throw new Error(`Release tag ${tag} does not match project version v${version}`);
}

console.log(`Project v${version}: Tauri API ${api}, Rust ${crate}; public bundle metadata verified.`);
