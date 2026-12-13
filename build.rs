fn main() {
    println!("cargo:rerun-if-changed=assets/icon/wodoo.rc");
    println!("cargo:rerun-if-changed=assets/icon/wodoo.ico");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let desktop = std::env::var_os("CARGO_FEATURE_DESKTOP").is_some();
    if windows && desktop {
        // Links into the wodoo binary only, not the library or its tests.
        embed_resource::compile(
            "assets/icon/wodoo.rc",
            embed_resource::ParamsIncludeDirs(["assets/icon"]),
        )
        .manifest_optional()
        .expect("could not compile the app icon resource");
    }
}
