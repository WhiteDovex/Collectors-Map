fn main() {
    println!("cargo:rerun-if-changed=bridge/present.h");
    println!("cargo:rustc-link-lib=d3d12");
    println!("cargo:rustc-link-lib=d3dcompiler");
    println!("cargo:rerun-if-changed=bridge/minimap.h");
    println!("cargo:rerun-if-changed=bridge/hover_card.h");
    println!("cargo:rerun-if-changed=bridge/icons.cpp");
    for lib in ["gdiplus", "shlwapi", "user32", "gdi32"] {
        println!("cargo:rustc-link-lib={lib}");
    }
    println!("cargo:rerun-if-changed=bridge/collectors_map_shvi.cpp");
    let mut build = cc::Build::new();
    if std::env::var("PROFILE").as_deref() == Ok("debug") {
        println!("cargo:rerun-if-changed=bridge/present_test.h");
        println!("cargo:rustc-link-lib=dxgi");
        build.define("TEST_WARP", None);
    }
    build
        .cpp(true)
        .file("bridge/collectors_map_shvi.cpp")
        .file("bridge/icons.cpp")
        .std("c++17")
        .flag_if_supported("/EHsc")
        .compile("collectors_markers");
}
