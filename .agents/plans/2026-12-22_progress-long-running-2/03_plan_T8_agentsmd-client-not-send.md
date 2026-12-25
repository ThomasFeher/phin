---
type: plan-task
title: "AGENTS.md: pin the Client-not-Send fact"
id: T8
---
Plan: [03_plan.md](./03_plan.md)
# T8 - AGENTS.md: pin the Client-not-Send fact

**Depends on:** T4, T5 (pattern proven there)
**Provisional until:** -
**Size:** 1 file, ~3 LOC (documentation only).
**Why:** Persistence-reflection candidate C3, accepted by the user (amendment A4). The fact recurred twice in this plan (T4: the brief's "move the Client onto a thread" premise was provably impossible and forced the persistent-worker deviation; T5: the dispatch had to pre-warn the developer) and is verified by checks + reviews. Pinning it in `AGENTS.md` prevents future plans/agents from re-deciding it.

**Verified fact (from T4/T5 reviews):** `cli::session::Client` is NOT `Send`: its `Connection` (cli/src/session.rs, field `conn: transport::Connection`) holds `SharedClock = Rc<RefCell<CommandClock>>` (core/src/technical/transport.rs, `CommandClock`/`SharedClock` definitions; the reviewer traced the Rc path at transport.rs:337-era code). Consequence: no thread boundary can carry a Client; a thread that uses one must CREATE/own it on itself and communicate via channels — the committed pattern is the persistent worker in `tui/src/main.rs` (`Daemon`) and `gui/src/main.rs` (`Gui` worker), issue #21.

**Files:**
- Modify: `AGENTS.md` — add a new section `# Concurrency` after `# Formatting` with exactly one bullet:
  - `cli::session::Client` is not `Send` (its `transport::Connection` holds an `Rc` clock). Any thread that uses a client must create/own it on itself and communicate via channels — see the tui/gui worker pattern (issue #21).

**Success check:** `cargo fmt --all -- --check` clean (unchanged), `cargo test --workspace` (single serial invocation) green (docs-only, no code touched).

**Review focus:** the bullet's technical claim matches the code (`Connection` field of `Client`; `SharedClock` is `Rc<RefCell<...>>`); wording follows AGENTS.md style (short imperative bullets); nothing else in AGENTS.md changes.

**Out of scope:** code changes, architecture docs, other AGENTS.md sections.

**References:** 04_impl.md findings log (T4/T5 entries); commits 78d4ef2, 8c8e65a.
