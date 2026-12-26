// Собирает установщик для Windows: лаунчер → установщик Tauri → наше окно вокруг него.
import { execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

if (process.platform !== "win32") throw new Error("Установщик собирается только в Windows.");

const app = resolve(import.meta.dirname, "..");
const installer = resolve(app, "../installer");
const target = resolve(process.env.CARGO_TARGET_DIR ?? join(app, "src-tauri/target"));
const { version, productName, plugins } = JSON.parse(readFileSync(join(app, "src-tauri/tauri.conf.json"), "utf8"));

// Rust вписывает в программу полные пути к исходникам, а в них имя пользователя компьютера. Заменяем начало путей.
const hidden = [[homedir(), "home"], [resolve(app, ".."), "asymptote"]];
const flags = hidden.map(([path, name]) => `--remap-path-prefix=${path}=${name}`).join("\x1f");
const run = (command, cwd, env = {}) =>
  execSync(command, { cwd, stdio: "inherit", env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags, ...env } });

run("npx tauri build --bundles nsis", app);

const bundle = join(target, "release/bundle");
const payload = join(bundle, `nsis/${productName}_${version}_x64-setup.exe`);
const own = join(installer, "target");
run("cargo build --release", installer, { ASYMPTOTE_PAYLOAD: payload, CARGO_TARGET_DIR: own });

const result = join(bundle, `${productName}-${version}-setup.exe`);
copyFileSync(join(own, "release/asymptote-setup.exe"), result);
console.log(`\nГотово: ${result} (${(statSync(result).size / 1024 / 1024).toFixed(1)} МБ)`);

// Файлы для релиза на GitHub (метка v<версия>): установщик, который качают с сайта и сам лаунчер, и описание обновления.
// Подпись ставится закрытым ключом автора: без неё лаунчер обновление не примет. Ключ хранится вне проекта.
const key = process.env.ASYMPTOTE_SIGNING_KEY ?? join(homedir(), ".tauri/asymptote.key");
if (!existsSync(key) || !plugins.updater.pubkey) {
  console.log("Файлы для релиза не собраны: нет ключа подписи обновлений (README, «Выпуск новой версии»).");
} else {
  const release = join(bundle, `release-${version}`);
  rmSync(release, { recursive: true, force: true });
  mkdirSync(release);
  const file = join(release, "Asymptote-setup.exe");
  copyFileSync(result, file);
  run(`npx tauri signer sign --private-key-path "${key}" --app-version ${version} "${file}"`, app, { TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "" });
  const signature = readFileSync(`${file}.sig`, "utf8");
  rmSync(`${file}.sig`);
  const url = `${new URL(plugins.updater.endpoints[0]).href.replace(/latest\/download\/.*/, "download")}/v${version}/Asymptote-setup.exe`;
  writeFileSync(join(release, "latest.json"), JSON.stringify({ version, platforms: { "windows-x86_64": { signature, url } } }, null, 2));
  console.log(`Для релиза v${version}: ${release}`);
}
