fn main() {
    // Every library comes from Windows' own folder, never from beside the program.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    println!("cargo:rerun-if-changed=tray.rc");
    embed_resource::compile("tray.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("the file details were not added");
}
