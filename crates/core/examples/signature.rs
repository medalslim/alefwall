//! Prints what the local signature check finds for each file given.
fn main() {
    for path in std::env::args_os().skip(1) {
        let start = std::time::Instant::now();
        let found = alefwall_core::signature::check(path.as_ref());
        println!("{found:?} in {:?}", start.elapsed());
    }
}
