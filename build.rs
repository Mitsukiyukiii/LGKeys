fn main() {
    // Each Windows file version component is an unsigned 16-bit number.
    let version = env!("CARGO_PKG_VERSION");
    let parts = version.split('.').collect::<Vec<_>>();
    assert!(
        parts.len() == 3 && parts.iter().all(|part| part.parse::<u16>().is_ok()),
        "Use major.minor.patch with each number at most 65535"
    );

    #[cfg(windows)]
    {
        slint_build::compile("ui/panel.slint").expect("ui/panel.slint should compile");
        // FileVersion and ProductVersion both come from Cargo.
        winresource::WindowsResource::new()
            .set("OriginalFilename", "LGKeys.exe")
            .compile()
            .expect("could not embed the Windows version resource");
    }
}
