fn main() {
    // The Bread SDK's runtime package (bread-app-runtime) installs libbread-app.so here, out of the
    // loader's own paths.
    println!("cargo:rustc-link-arg-bins=-Wl,--enable-new-dtags,-rpath,/opt/lib/bread-app-runtime");
}
