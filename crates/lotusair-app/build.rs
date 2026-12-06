fn main() {
    println!("cargo:rerun-if-changed=assets/earbuds.png");
    println!("cargo:rerun-if-changed=assets/case.png");
    slint_build::compile_with_config(
        "ui/app.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent".into()),
    )
    .expect("Compile Slint UI");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/app.ico")
            .compile()
            .expect("Windows resources");
    }
}
