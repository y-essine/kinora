use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    let builder = CxxQtBuilder::new_qml_module(
        QmlModule::new("org.kinora.spike").qml_file("qml/Main.qml"),
    )
    .qt_module("Gui")
    .qt_module("Qml")
    .qt_module("Quick")
    .qt_module("OpenGL")
    .file("src/bridge.rs")
    .cpp_file("cpp/mpv_item.h")
    .cpp_file("cpp/mpv_item.cpp");

    // SAFETY: only adds this crate's own header folder to the C++ include path.
    let builder = unsafe {
        builder.cc_builder(|cc| {
            cc.include("cpp");
        })
    };
    builder.build();

    println!("cargo:rustc-link-lib=mpv");
    println!("cargo:rerun-if-changed=qml/Main.qml");
}
