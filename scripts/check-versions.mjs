import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const readJson = (rel) => JSON.parse(fs.readFileSync(path.join(root, rel), "utf8"));
const readText = (rel) => fs.readFileSync(path.join(root, rel), "utf8");

const pkgVersion = readJson("package.json").version;
const tauriVersion = readJson("src-tauri/tauri.conf.json").version;
const mobileWebVersion = readJson("mobile-web/package.json").version;
const cargoMatch = readText("src-tauri/Cargo.toml").match(/^version\s*=\s*"([^"]+)"/m);
const cargoVersion = cargoMatch ? cargoMatch[1] : null;

const errors = [];

const desktopSet = new Set([pkgVersion, tauriVersion, mobileWebVersion, cargoVersion]);
if (desktopSet.size !== 1 || !cargoVersion) {
  errors.push(
    `Desktop/Web version mismatch: package.json=${pkgVersion}, Cargo.toml=${cargoVersion}, tauri.conf.json=${tauriVersion}, mobile-web/package.json=${mobileWebVersion}`
  );
}

const gradleText = readText("mobile-android/app/build.gradle");
const gradleCode = Number(gradleText.match(/versionCode\s+(\d+)/)?.[1]);
const gradleName = gradleText.match(/versionName\s+"([^"]+)"/)?.[1];
const apkManifest = readJson("website/public/downloads/version.json");

if (gradleCode !== apkManifest.versionCode || gradleName !== apkManifest.versionName) {
  errors.push(
    `Android APK version mismatch: build.gradle=(code:${gradleCode}, name:${gradleName}) vs website/public/downloads/version.json=(code:${apkManifest.versionCode}, name:${apkManifest.versionName})`
  );
}

if (errors.length > 0) {
  console.error("Version consistency check failed:\n- " + errors.join("\n- "));
  process.exit(1);
}

console.log(
  `Version check passed: Desktop/Web=${pkgVersion}, Android APK=${gradleName} (code ${gradleCode})`
);
