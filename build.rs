fn main() -> Result<(), slint_build::CompileError> {
    // The window needs more than the 1 MB of stack Windows gives a program;
    // this is what Linux gives it.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }

    // Only when building on Windows: the tool for it comes with its compiler.
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=packaging/paddlecompare.ico");
        let mut about = winresource::WindowsResource::new();
        about.set_icon("packaging/paddlecompare.ico");
        about.set("ProductName", "PaddleCompare");
        about.set("FileDescription", "PaddleCompare");
        if let Err(e) = about.compile() {
            println!("cargo:warning=The program gets no icon: {e}");
        }
    }

    // Development builds keep the names of the interface's elements, which
    // the end-to-end test finds its buttons by.
    let named = std::env::var("PROFILE").is_ok_and(|p| p != "release");
    slint_build::compile_with_config(
        "ui/main.slint",
        slint_build::CompilerConfiguration::new().with_debug_info(named),
    )
}
