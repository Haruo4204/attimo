/// `SHERPA_LIB` is the `lib` folder of the sherpa-onnx Windows release (see README.md).
fn main() {
    println!("cargo:rerun-if-env-changed=SHERPA_LIB");
    println!("cargo:rustc-link-search=native={}", std::env::var("SHERPA_LIB").expect("SHERPA_LIB must name sherpa-onnx's lib folder"));
}
