//! Platform-independent core of Lakta.
//!
//! Everything here is pure logic with no Windows calls, so it can be tested
//! anywhere with `cargo test`. Windows-specific work lives in `lakta-windows`.

pub mod bench;
pub mod engine;
pub mod files;
pub mod lang;
pub mod normalize;
pub mod ocr_merge;
pub mod pool;
pub mod query;
pub mod sample;
pub mod script;
pub mod stats;
pub mod tiles;
pub mod winver;
