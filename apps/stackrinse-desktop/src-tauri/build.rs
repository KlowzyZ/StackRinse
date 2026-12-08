fn main() {
    if std::env::var_os("CARGO_FEATURE_MANAGED_QUALIFICATION").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
    {
        println!("cargo:rerun-if-env-changed=STACKRINSE_STAGE11_BOUND_VOLUME");
        println!("cargo:rerun-if-changed=managed-capabilities");
        println!("cargo:rerun-if-changed=managed-permissions");
        assert!(
            std::env::var("STACKRINSE_STAGE11_BOUND_VOLUME").is_ok_and(|guid| !guid.is_empty()),
            "managed qualification requires a build bound to the disposable NTFS volume"
        );
        tauri_build::try_build(
            tauri_build::Attributes::new()
                .app_manifest(
                    tauri_build::AppManifest::new()
                        .permissions_path_pattern("managed-permissions/*.toml"),
                )
                .capabilities_path_pattern("managed-capabilities/*.json"),
        )
        .expect("could not build the managed qualification ACL");
    } else {
        tauri_build::build();
    }
}
