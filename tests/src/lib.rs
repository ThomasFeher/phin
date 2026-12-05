#![doc = "Workspace-level end-to-end tests: the whole CLI journey on fixtures."]

// A Cargo package needs a target, and the `tests/` member directory holds
// only integration-test files, so this library is the package's own target.
// The trivial test below is the Phase-0.1 convention of "one test per
// package" that keeps a workspace member visible to `cargo test --workspace`.
#[cfg(test)]
mod tests {
    #[test]
    fn package_is_part_of_the_workspace() {
        assert!(true);
    }
}
