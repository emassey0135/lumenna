//! Gives the readers' program the run path of the Bread SDK's runtime, where libbread-app.so is.

fn main() {
    // The Bread SDK's runtime package (bread-app-runtime) installs libbread-app.so here, out of the
    // loader's own paths.
    println!("cargo:rustc-link-arg-bins=-Wl,--enable-new-dtags,-rpath,/opt/lib/bread-app-runtime");
}
