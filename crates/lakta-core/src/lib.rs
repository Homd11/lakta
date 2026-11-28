//! Platform-independent core of Lakta.
//!
//! Everything here is pure logic with no Windows calls, so it can be tested
//! anywhere with `cargo test`. Windows-specific work lives in `lakta-windows`.

pub mod bench;
pub mod files;
pub mod lang;
pub mod sample;
pub mod stats;
pub mod winver;
