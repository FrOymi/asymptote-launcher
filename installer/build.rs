//! Кладёт внутрь окна готовый установщик Tauri (путь в `ASYMPTOTE_PAYLOAD`), значок, шрифты и версию лаунчера.

use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("..");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    println!("cargo:rerun-if-env-changed=ASYMPTOTE_PAYLOAD");
    let payload = match env::var("ASYMPTOTE_PAYLOAD") {
        Ok(path) => {
            println!("cargo:rerun-if-changed={path}");
            PathBuf::from(path)
        }
        // Для проверок хватает окна без начинки: установка в нём сообщит, что файл повреждён.
        Err(_) => {
            let empty = out.join("empty.bin");
            fs::write(&empty, []).unwrap();
            empty
        }
    };
    println!("cargo:rustc-env=PAYLOAD={}", payload.display());

    let config = root.join("app/src-tauri/tauri.conf.json");
    println!("cargo:rerun-if-changed={}", config.display());
    let text = fs::read_to_string(&config).unwrap();
    let version = text.split("\"version\"").nth(1).and_then(|rest| rest.split('"').nth(1)).expect("version in tauri.conf.json");
    println!("cargo:rustc-env=LAUNCHER_VERSION={version}");

    // Проверочная сборка с другим именем ставится рядом и не трогает настоящую (см. README).
    println!("cargo:rerun-if-env-changed=ASYMPTOTE_PRODUCT");
    println!("cargo:rustc-env=PRODUCT={}", env::var("ASYMPTOTE_PRODUCT").unwrap_or_else(|_| "Asymptote".into()));

    let numbers = version.split(['.', '-']).take(3).collect::<Vec<_>>().join(",");
    let icon = root.join("app/src-tauri/icons/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=setup.manifest");
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "041904B0"
    BEGIN
      VALUE "CompanyName", "Asymptote"
      VALUE "FileDescription", "Установка Asymptote"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "Asymptote"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x419, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "/"),
        manifest = root.join("installer/setup.manifest").display().to_string().replace('\\', "/"),
    );
    let file = out.join("setup.rc");
    fs::write(&file, rc).unwrap();
    embed_resource::compile(&file, embed_resource::NONE).manifest_required().unwrap();
}
