//! Tauri commands: the backend side of the frontend's desktop adapter.

/// The version of the running app, taken from the Rust package.
#[tauri::command]
pub fn get_app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_is_the_package_version() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("valid tauri.conf.json");
        assert_eq!(get_app_version(), env!("CARGO_PKG_VERSION"));
        assert_eq!(config["version"], get_app_version());
    }
}
