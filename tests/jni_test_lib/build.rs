use std::env;
use std::path::PathBuf;

fn main() {
    // the demo of the variadic JNI functions is in C, and takes the JNI headers of the JDK
    println!("cargo:rerun-if-changed=src/variadic_demo.c");
    println!("cargo:rerun-if-env-changed=JAVA_HOME");
    let java_home = PathBuf::from(env::var("JAVA_HOME").expect("JAVA_HOME is not set"));
    let platform = match env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "windows" => "win32",
        "macos" => "darwin",
        _ => "linux",
    };
    cc::Build::new()
        .file("src/variadic_demo.c")
        .include(java_home.join("include"))
        .include(java_home.join("include").join(platform))
        .compile("variadic_demo");
}
