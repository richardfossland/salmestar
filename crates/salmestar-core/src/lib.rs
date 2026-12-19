//! SalmeStar-kjernen. Bygger på `encore-core` (parser, tonehøyde, poeng) og legger til
//! SalmeStar sine regler. Kjør `cargo test -p salmestar-core`.

pub mod fake_singer;

pub use encore_core;
pub use salmestar_protocol as protocol;
