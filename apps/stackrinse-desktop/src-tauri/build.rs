fn main() {
    if std::env::var_os("CARGO_FEATURE_MANAGED_QUALIFICATION").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
    {
        println!("cargo:rerun-if-env-changed=STACKRINSE_STAGE11_BOUND_VOLUME");
        println!("cargo:rerun-if-env-changed=STACKRINSE_STAGE12_PRACTICAL");
        println!("cargo:rerun-if-changed=managed-capabilities");
        println!("cargo:rerun-if-changed=managed-permissions");
        if std::env::var_os("CARGO_FEATURE_MANAGED_PREVIEW").is_some() {
            for variable in ["STACKRINSE_PREVIEW_SOURCE", "STACKRINSE_PREVIEW_BYTECODE"] {
                println!("cargo:rerun-if-env-changed={variable}");
                let path = std::env::var(variable)
                    .expect("Generate the pinned CPython preview fixture first");
                println!("cargo:rerun-if-changed={path}");
            }
        } else {
            assert!(
                std::env::var("STACKRINSE_STAGE11_BOUND_VOLUME").is_ok_and(|guid| !guid.is_empty()),
                "managed qualification requires a build bound to the disposable NTFS volume"
            );
        }
        let shell = std::env::var_os("CARGO_FEATURE_MANAGED_SHELL_QUALIFICATION").is_some();
        let (permissions, capabilities) = if shell {
            println!("cargo:rerun-if-changed=shell-capabilities");
            println!("cargo:rerun-if-changed=shell-permissions");
            // The capability explicitly names regular inventory and the narrower shell ACL.
            ("*permissions/*.toml", "shell-capabilities/*.json")
        } else {
            ("managed-permissions/*.toml", "managed-capabilities/*.json")
        };
        tauri_build::try_build(
            tauri_build::Attributes::new()
                .app_manifest(tauri_build::AppManifest::new().permissions_path_pattern(permissions))
                .capabilities_path_pattern(capabilities),
        )
        .expect("could not build the managed qualification ACL");
    } else {
        tauri_build::build();
    }
}
