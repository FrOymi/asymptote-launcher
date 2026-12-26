// Собирает установщик для Windows: лаунчер → установщик Tauri → наше окно вокруг него.
import { execSync } from "node:child_process";
import { copyFileSync, readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

if (process.platform !== "win32") throw new Error("Установщик собирается только в Windows.");

const app = resolve(import.meta.dirname, "..");
const installer = resolve(app, "../installer");
const target = resolve(process.env.CARGO_TARGET_DIR ?? join(app, "src-tauri/target"));
const { version, productName } = JSON.parse(readFileSync(join(app, "src-tauri/tauri.conf.json"), "utf8"));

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
