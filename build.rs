fn main() -> Result<(), slint_build::CompileError> {
    // Development builds keep the names of the interface's elements, which
    // the end-to-end test finds its buttons by.
    let named = std::env::var("PROFILE").is_ok_and(|p| p != "release");
    slint_build::compile_with_config(
        "ui/main.slint",
        slint_build::CompilerConfiguration::new().with_debug_info(named),
    )
}
