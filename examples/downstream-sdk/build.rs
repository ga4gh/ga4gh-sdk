fn main() {
    println!(
        "cargo:rustc-env=DOWNSTREAM_NATIVE_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
}
