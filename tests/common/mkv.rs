//! Minimal in-memory MKV fixtures for Player integration tests.
//!
//! The builder lives in `wordbytes::test_fixtures` (shared with the
//! Matroska unit tests); this module re-exports it under the path the
//! integration tests already use.

#[allow(unused_imports)]
pub use wordbytes::test_fixtures::sample_mkv;
