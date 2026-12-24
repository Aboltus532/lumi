// Builds a signed installer and the `latest.json` that installed copies of Lumi read.
// Usage: npm run release -- "- First\\n- Second" (npm on Windows cuts real line breaks)
// The private key stays outside the repository, in ~/.tauri/lumi.key (or LUMI_SIGNING_KEY).
import { execSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const key = process.env.LUMI_SIGNING_KEY ?? join(homedir(), ".tauri", "lumi.key");
if (!existsSync(key)) {
  console.error(`No signing key at ${key}`);
  process.exit(1);
}
const { version } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
execSync("npx tauri build --config src-tauri/tauri.release.conf.json", {
  stdio: "inherit",
  env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: readFileSync(key, "utf8"), TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.LUMI_SIGNING_PASSWORD ?? "" },
});
const dir = "src-tauri/target/release/bundle/nsis";
const file = `Lumi_${version}_x64-setup.exe`;
const latest = {
  version,
  notes: (process.argv[2] ?? "").replaceAll("\\n", "\n"),
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64": {
      signature: readFileSync(`${dir}/${file}.sig`, "utf8"),
      url: `https://github.com/Aboltus532/lumi/releases/download/v${version}/${file}`,
    },
  },
};
writeFileSync(`${dir}/latest.json`, JSON.stringify(latest, null, 2));
console.log(`\nPublish both files in one release:\n  gh release create v${version} ${dir}/${file} ${dir}/latest.json`);
