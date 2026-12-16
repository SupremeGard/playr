//! VISTORA binary shim: all logic lives in `playr::vistora` (feature
//! `vistora`), keeping this binary a thin entry point like `main.rs`.

fn main() {
    playr::vistora::run();
}
