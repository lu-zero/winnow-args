//! Compiles the `WINNOW_ARGS_SPEC` emitter only when the variable asks for it.
//!
//! The variable is the whole switch: a documentation build sets it and gets
//! the fragments, every other build leaves the emitter out. Cargo reruns this
//! when the variable changes, so the derived code that reads it is rebuilt
//! too.

fn main() {
    println!("cargo:rerun-if-env-changed=WINNOW_ARGS_SPEC");
    println!("cargo:rustc-check-cfg=cfg(doc_fragments)");
    if std::env::var_os("WINNOW_ARGS_SPEC").is_some_and(|dir| !dir.is_empty()) {
        println!("cargo:rustc-cfg=doc_fragments");
    }
}
