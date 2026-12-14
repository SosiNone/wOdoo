fn main() {
    println!("cargo:rerun-if-changed=assets/icon/wodoo.rc");
    println!("cargo:rerun-if-changed=assets/icon/wodoo.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let out_dir = std::env::var("OUT_DIR").expect("Cargo sets OUT_DIR");
    write_notices(&out_dir);
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let desktop = std::env::var_os("CARGO_FEATURE_DESKTOP").is_some();
    if windows && desktop {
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

/// Settings → About opens the third-party notices built into the exe, so the
/// portable exe carries them. `task build-release` generates them with
/// cargo-about and names the file in WODOO_NOTICES. Other builds get a stub.
fn write_notices(out_dir: &str) {
    println!("cargo:rerun-if-env-changed=WODOO_NOTICES");
    let notices = match std::env::var_os("WODOO_NOTICES") {
        Some(path) => {
            let path = std::path::PathBuf::from(path);
            println!("cargo:rerun-if-changed={}", path.display());
            std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()))
        }
        None => "<!doctype html>\n<meta charset=\"utf-8\">\n<title>Third-party notices</title>\n\
                 <p>This build of wOdoo does not include the third-party notices. \
                 Release builds do: run <code>task build-release</code>.</p>\n"
            .into(),
    };
    std::fs::write(
        std::path::Path::new(out_dir).join("THIRD-PARTY-NOTICES.html"),
        notices,
    )
    .expect("could not write the third-party notices");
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
