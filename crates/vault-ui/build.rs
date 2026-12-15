//! Compiles the Slint user interface (`ui/`) into Rust.

fn main() {
    // Without a style, the standard widgets (scroll views, list views) would depend on the platform.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".to_owned());
    if let Err(error) = slint_build::compile_with_config("ui/main.slint", config) {
        // A build script has no other way to report a broken interface.
        #[allow(clippy::print_stderr)]
        {
            eprintln!("{error}");
        }
        std::process::exit(1);
    }
}
