//! The pure domain model of phin: transactions, categories, annotations, the
//! learned and static rules that derive a category from data alone, and the
//! typed analysis table every analysis shares.
//!
//! Everything under this module is a pure function over data. It never touches
//! the file system, the network, child processes or the wire protocol; those
//! live in [`crate::technical`]. Phase 1 grew `money`, `date`, `transaction`,
//! `category`, `rule`, `classify` and `learn` (the rule a correction learns,
//! plan 1.8); the later plans added `annotation` (the mail-side annotation
//! record) and `result` (plan 5.1's typed analysis table).
//!
//! The rule is enforced, not just documented: the test
//! `core/src/technical/mod.rs::domain_sources_are_pure` greps every source file
//! in this subtree for forbidden module paths and fails if it finds one.

pub mod annotation;
pub mod category;
pub mod classify;
pub mod date;
pub mod learn;
pub mod money;
pub mod result;
pub mod rule;
pub mod transaction;

#[test]
fn domain_module_compiles() {}
