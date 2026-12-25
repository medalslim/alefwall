fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/main.slint", config)
        .expect("the interface did not compile");
    println!("cargo:rerun-if-changed=ui/icon.ico");
    embed_resource::compile("alefwall.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("the icon was not added");
    // Only the copy that reads files needs these, so the window does without them.
    for library in ["wintrust", "crypt32", "version"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{library}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
}
