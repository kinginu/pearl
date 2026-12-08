//! Tenstorrent Tensix (`MatMul_TENSIX`) FP8 matrix-multiplication AIR.
//!
//! Each row proves two `MVMUL` steps (32 products, four 8-product lanes) and chains the FP32
//! accumulator; cell-final rows emit the FP32 cell result. Design, constraint list (MT1..MT16)
//! and remaining work: `DESIGN.md` next to this module's canonical copy.

pub mod columns;
pub mod ctl;
#[cfg(test)]
pub(crate) mod forgery;
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod prove_tests;
#[cfg(test)]
mod review_tests;
pub mod stark;
#[cfg(test)]
mod tests;
pub mod witness;

pub use columns::{MATMUL_TENSIX_COL_MAP, MatmulTensixColumnsView, NUM_MATMUL_TENSIX_COLUMNS, NUM_MATMUL_TENSIX_KNOWN_COLUMNS};
pub use stark::MatmulStarkTensix;
pub use witness::{TensixCensus, TensixFill, TensixLookupCounts, TensixWitness};
