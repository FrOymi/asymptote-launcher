fn main() {
    // Без этого смена id приложения Microsoft не пересобрала бы программу.
    println!("cargo:rerun-if-env-changed=ASYMPTOTE_MS_CLIENT_ID");
    // Иначе новая иконка не попала бы в программу. Все размеры делает `npx tauri icon src-tauri/icons/icon.svg`.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
