fn main() {
    #[cfg(windows)]
    slint_build::compile("ui/panel.slint").expect("ui/panel.slint should compile");
}
