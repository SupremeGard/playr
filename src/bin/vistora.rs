//! VISTORA binary shim: all logic lives in `playr::vistora` (feature
//! `vistora`), keeping this crate's binary surface identical in shape to
//! `playr-gui`'s thin entry point.

fn main() {
    playr::vistora::run();
}
