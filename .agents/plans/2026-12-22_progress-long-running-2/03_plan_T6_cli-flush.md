---
type: plan-task
title: CLI explicit per-event stdout flush
id: T6
---
Plan: [03_plan.md](./03_plan.md)
# T6 - CLI explicit per-event stdout flush

**Depends on:** -
**Provisional until:** -
**Size:** 1 file, ~5-20 LOC.
**Why:** Spec: "CLI: live progress lines, flushed per event (also when stdout is a pipe)". Research REFUTED the issue's premise that CLI stdout is block-buffered to a pipe — Rust `Stdout` is a `LineWriter`, line-buffered even to pipes (empirically verified, https://doc.rust-lang.org/std/io/struct.Stdout.html); the CLI already prints each event via `println!` as it arrives (cli/src/main.rs:92-94). The remaining gap is that no explicit flush exists (only at exit, :103-106) — D9 decides whether to make it explicit anyway.

**Current state (verified):**
- cli/src/main.rs:92-94: the single command-verb print closure `println!("{}", render::render_event(event))`; errors/Lost to stderr (:99); one explicit flush before exit (:103-106); assign path flushes at :71-75/:82-86.
- `Client::run` calls `on_event` immediately per line (cli/src/session.rs:212-247); daemon sink flushes per frame (core/src/main.rs:116-138; transport.rs:688).
- cli/Cargo.toml deps = proto, core, serde_json only; no tty detection in cli (only tui/src/main.rs:136).
- Test pins: cli/tests/cli_lifecycle.rs:604 `t10_a_piped_cli_stdout_drains_though_a_spawned_daemon_lives` (pipe must EOF when CLI exits — a flush change must not extend the pipe life); :750+/:866 events on stdout only; end_to_end.rs:842 rendered `"progress import 1/13"`; cli/src/render.rs doc-shape tests.

**Already done / do not redo:** live event printing; daemon-side per-line flush; do NOT add tty detection or flags (non-goal).

**Files:**
- Modify: cli/src/main.rs:93 — after `println!`, `use std::io::Write;` + `std::io::stdout().flush()` (ignore errors or map to today's exit behavior — pin: flush error on closed pipe keeps today's behavior: today a broken pipe panics? No — println! panics on write error; flush error: same handling as println's panic path is acceptable; pin: keep identical panic semantics).
- Test: cli/tests/cli_lifecycle.rs — new test: spawn built CLI piping stdout into a reader that consumes the FIRST progress line before the fixture command's terminal event arrives (pattern: existing interleave fixture at core/tests/transport_lifecycle.rs:990 or cli_lifecycle daemon fixture), asserting incremental delivery.

**Interfaces:**
- Consumes/Produces: none (no signature changes).

**Implementation brief (gate-finalized per D9-A):**
1. Add `use std::io::Write` if absent; in the closure at main.rs:92-94, after `println!`, call `let _ = std::io::stdout().flush();` — pin: flush failure does NOT abort the run (unlike println! panic; stdout closed → next println! panics identically to today).
2. New lifecycle test as above (bounded wait, no hang — AGENTS/repo test style).

**Pinned decisions:** D9-A (answered: flush anyway despite refuted premise); D12-A (answered: refutation recorded in spec Gate amendments).

**Edge cases:** closed pipe mid-run (SIGPIPE-like error) — panic semantics unchanged from today's println! failure; assign path untouched.

**Tests / acceptance criteria:**
- New piped-delivery test green (first line readable before process exit).
- Existing :604 drain/EOF pin green; `cargo test -p cli` green (serially).

**Success check:** `cargo test -p cli` (serially) green.

**Review focus:** flush placement cannot delay terminal-event printing; test does not hang on fixture timing.

**Out of scope:** tty-aware rendering, progress bars, flags.

**References:** 01_research.md §CLI; cli/src/main.rs:92-106; cli/tests/cli_lifecycle.rs:604.
