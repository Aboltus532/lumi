// Builds signed installers of Lumi and Lumi Lite and the files that installed copies read to update.
// Usage: npm run release -- "- First\\n- Second" (npm on Windows cuts real line breaks)
// The private key stays outside the repository, in ~/.tauri/lumi.key (or LUMI_SIGNING_KEY).
import { execSync } from "node:child_process";
import { copyFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const key = process.env.LUMI_SIGNING_KEY ?? join(homedir(), ".tauri", "lumi.key");
if (!existsSync(key)) {
  console.error(`No signing key at ${key}`);
  process.exit(1);
}
const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY: readFileSync(key, "utf8"), TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.LUMI_SIGNING_PASSWORD ?? "" };
const { version } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
const dir = "src-tauri/target/release/bundle/nsis";
const files = [];

for (const [product, config, manifest] of [
  ["Lumi", "", "latest.json"],
  ["Lumi Lite", "--config src-tauri/tauri.lite.conf.json", "latest-lite.json"],
]) {
  execSync(`npx tauri build ${config} --config src-tauri/tauri.release.conf.json`, { stdio: "inherit", env });
  const built = `${dir}/${product}_${version}_x64-setup.exe`;
  // GitHub changes spaces in file names, and the address below has to match.
  const file = `${product.replace(" ", "-")}_${version}_x64-setup.exe`;
  if (built !== `${dir}/${file}`) copyFileSync(built, `${dir}/${file}`);
  const latest = {
    version,
    notes: (process.argv[2] ?? "").replaceAll("\\n", "\n"),
    pub_date: new Date().toISOString(),
    platforms: {
      "windows-x86_64": {
        signature: readFileSync(`${built}.sig`, "utf8"),
        url: `https://github.com/Aboltus532/lumi/releases/download/v${version}/${file}`,
      },
    },
  };
  writeFileSync(`${dir}/${manifest}`, JSON.stringify(latest, null, 2));
  files.push(`${dir}/${file}`, `${dir}/${manifest}`);
}
console.log(`\nPublish all four files in one release:\n  gh release create v${version} ${files.join(" ")}`);
