fn main() {
    // Без этого смена id приложения Microsoft не пересобрала бы программу.
    println!("cargo:rerun-if-env-changed=ASYMPTOTE_MS_CLIENT_ID");
    tauri_build::build()
}
