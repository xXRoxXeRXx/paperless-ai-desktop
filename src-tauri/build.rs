fn main() {
    // sqlx::migrate! embeds the migrations at compile time; rebuild when one is added or changed.
    println!("cargo:rerun-if-changed=migrations");
    tauri_build::build()
}
