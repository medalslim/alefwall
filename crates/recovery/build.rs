fn main() {
    // Every library comes from Windows' own folder, never from beside the program.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
}
