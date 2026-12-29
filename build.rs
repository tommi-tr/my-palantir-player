fn main() {
    println!("cargo:rerun-if-changed=assets");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/palantir.ico")
            .set_manifest_file("assets/palantir.manifest")
            .set("ProductName", "Palantir")
            .set("FileDescription", "Palantir")
            .set_language(0x0409);
        res.compile().expect("risorse di Windows");
    }
}
