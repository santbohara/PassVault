//! Puts the icon into `passvault.exe`. Without it Explorer, the Start menu and every shortcut show the
//! blank "program" picture. On other systems this does nothing.

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/passvault.rc");
    println!("cargo:rerun-if-changed=../../packaging/windows/passvault.ico");
    // `manifest_required` fails the build rather than ship a program without its icon.
    let result =
        embed_resource::compile("../../packaging/windows/passvault.rc", embed_resource::NONE)
            .manifest_required();
    if let Err(error) = result {
        // A build script has no other way to report why it failed.
        #[allow(clippy::print_stderr)]
        {
            eprintln!("cannot embed the program icon: {error}");
        }
        std::process::exit(1);
    }
}
