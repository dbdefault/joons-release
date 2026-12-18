fn main() {
    let sha = std::env::var("JOONS_BUILD_SHA").unwrap_or_else(|_| "development".into());
    println!("cargo:rerun-if-env-changed=JOONS_BUILD_SHA");
    println!("cargo:rustc-env=KIT_SHA={sha}");
}
