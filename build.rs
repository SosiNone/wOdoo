fn main() {
    println!("cargo:rerun-if-changed=assets/icon/wodoo.rc");
    println!("cargo:rerun-if-changed=assets/icon/wodoo.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let desktop = std::env::var_os("CARGO_FEATURE_DESKTOP").is_some();
    if windows && desktop {
        let out_dir = std::env::var("OUT_DIR").expect("Cargo sets OUT_DIR");
        write_version_header(&out_dir);
        // Links into the wodoo binary only, not the library or its tests.
        embed_resource::compile(
            "assets/icon/wodoo.rc",
            embed_resource::ParamsIncludeDirs(["assets/icon", out_dir.as_str()]),
        )
        .manifest_optional()
        .expect("could not compile the app resources");
    }
}

/// Explorer, the installer and the release check read the version from the
/// executable's VERSIONINFO, so it always matches Cargo.toml.
fn write_version_header(out_dir: &str) {
    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo sets the package version");
    let part = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .expect("version parts fit in 16 bits")
    };
    let binary = format!(
        "{},{},{},0",
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH")
    );
    let header = format!(
        "#define WODOO_VERSION_BINARY {binary}\n#define WODOO_VERSION_STRING \"{version}\"\n"
    );
    std::fs::write(
        std::path::Path::new(out_dir).join("wodoo-version.h"),
        header,
    )
    .expect("could not write the version header");
}
