//! small, document-local EPS interpreter for scientific figures.
#![cfg(target_arch = "wasm32")]

mod control;
mod drawing;
mod font;
mod geometry;
mod graphics;
mod image;
mod input;
mod labels;
mod machine;
mod objects;

use machine::{number, Value, Vm};
type Result<T> = std::result::Result<T, String>;

wasm_minimal_protocol::initiate_protocol!();

/// convert one EPS page into SVG, leaving labels editable for direct imports.
#[wasm_minimal_protocol::wasm_func]
pub fn read_eps(data: &[u8], mode: &[u8]) -> std::result::Result<Vec<u8>, String> {
    // bound the bytes retained by strings and unexecuted procedure literals.
    if data.len() > 32 << 20 {
        return Err("EPS input size limit".into());
    }
    let (program, rect) = input::page(data)?;
    Vm::new(program, rect, mode == b"text")
        .run()
        .map_err(|err| format!("EPS: {err}"))
}
