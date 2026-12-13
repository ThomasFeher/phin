---
type: plan-task
title: proto — list-analyses command on the wire
id: T1
---
Plan: [02_plan.md](./02_plan.md)
# T1 - proto: list-analyses command

**Depends on:** -
**Provisional until:** -
**Size:** 4 files, ~110-160 LOC incl. tests — one enum variant + one data row + doc table/example rows + test bookkeeping; well within budget.
**Why:** Deliverable: the core protocol gains a tenth command `list-analyses` so any client can ask which analysis names are accepted. Nothing else in the plan can compile/run until the wire vocabulary exists.

**Current state (verified):**
- `Command` enum at proto/src/command.rs:62-87 (9 variants, `Analyze(String, Option<i64>)` etc.). Position-keyed codec: `command_parameters()` :163-216 (analyze = position 3), `read_typed_command` :263-303. Module doc :24-29: a row inserted into the doc table **shifts positions** of later rows — so append at the end.
- `command_rows()` at proto/src/commands.rs:183-237, seeded with exactly nine rows; last rows: `list-pending` :234, `cancel` :235, `shutdown` :236. `PROTOCOL_VERSION: i64 = 1` :86 — no bump needed (core-protocol.md:131-141: adding a command needs no version change).
- Doc table: core-protocol.md `## Commands` :143, "All known commands" table :145-157.
- Doc-pinned tests that break when adding a row (all must be updated in this task):
  - `command_table_holds_exactly_the_commands_of_the_documented_table` (commands.rs:737) — parses doc table from header `| Command | Parameters |` via `doc_command_table` :711 and cross-checks per position.
  - `the_documented_command_rows_are_nine_now` (commands.rs:821) — asserts `rows.len() == 9`, names positional. Rename to `..._are_ten_now` and update assertions.
  - `every_command_of_the_command_table_round_trips` (codec.rs:738) and `every_test_example_of_the_core_protocol_doc_decodes_and_round_trips` (codec.rs:974) — every doc `test-example` line must `decode_line` + round-trip equal.
- Unknown command refusal today: `unknown_command_is_a_typed_error_not_a_panic` (codec.rs:561) — `frob` → `CodecError::UnknownCommand("frob")`.

**Already done / do not redo:** `analyze` itself (position 3); the nine existing rows; `list-pending` payload precedent — don't touch. No `list-analyses` exists anywhere (verified grep).

**Files:**
- Modify: proto/src/command.rs (enum + `command_parameters` arm + `read_typed_command` arm), proto/src/commands.rs (`command_rows()` append + rename/adjust :821 test), proto/src/codec.rs (round-trip asserts), doc/architecture/core-protocol.md (table row + two new test-examples).
- Read first: proto/src/command.rs:24-29 (position-shift warning), proto/src/commands.rs:183-237, doc/architecture/core-protocol.md:143-157,248-259.

**Interfaces:**
- Consumes: nothing new.
- Produces: `Command::ListAnalyses` (unit variant, no fields) in `proto::command`; wire name `"list-analyses"`, zero parameters, position 9 (0-indexed, appended last); doc example ids `core-command-list-analyses` and `core-event-result-list-analyses`.

**Implementation brief:**
1. Add variant `ListAnalyses` to `Command` (proto/src/command.rs, after `Shutdown` at the end of the enum — order the codec maps positionally, but the enum order is free; keep doc-comment style consistent).
2. `command_parameters()`: arm `Command::ListAnalyses => (9, [].to_vec())` — position 9, no parameter values. Use the existing zero-param pattern of `ListPending`/`Cancel`/`Shutdown` as the template.
3. `read_typed_command`: arm `9 => Ok(Command::ListAnalyses)` — no fields read (unknown fields are ignored already).
4. `command_rows()` (commands.rs:183-237): append `row("list-analyses", Vec::new(), None)` **after** the `shutdown` row — this is position 9 by list order.
5. core-protocol.md: append table row at the end of the table (:145-157): `| list-analyses | — | Answer one `result` whose payload names every analysis name the daemon accepts: the built-ins and the names declared by configured analysis plugins. |` — keep column style exactly like neighbors.
6. core-protocol.md: add two test-examples near the analyze section (:255-259): marker `<!-- test-example id=core-command-list-analyses -->` with fenced single line `{"v":1,"cmd":"list-analyses"}`, and marker `<!-- test-example id=core-event-result-list-analyses -->` with one JSON line: `{"v":1,"event":"result","cmd":"list-analyses","analyses":[{"name":"categories","source":"builtin"},{"name":"cashflow","source":"builtin"},{"name":"monthly-stats","source":"builtin"},{"name":"biggest-spendings","source":"builtin"},{"name":"expense-count","source":"plugin"}]}`.
7. codec.rs: in `every_command_of_the_command_table_round_trips` add `assert_frame_round_trips(Message::Inbound(Command::ListAnalyses), "list-analyses");`.
8. commands.rs: rename `the_documented_command_rows_are_nine_now` → `the_documented_command_rows_are_ten_now`, assert `rows.len() == 10`, extend the pinned name list with `"list-analyses"` at the last position (keep existing positional pins).
9. Update any comment claiming "nine commands" (e.g. commands.rs:14 doc "seeded with exactly the nine commands").

**Pinned decisions:** #6 — command is `list-analyses`, zero params, appended last, no version bump. #7 — the example payload shape is exactly `analyses: [{"name":...,"source":"builtin"|"plugin"}]`.

**Edge cases / failure modes:**
- Inserting the row anywhere but last shifts wire positions of later rows and breaks `every_typed_command_writes_the_parameters_of_the_row_it_names` (commands.rs:1173) — must be last.
- Doc marker without a following fenced single-line block → codec.rs:974 panics.
- Payload map must decode through the free-form `Result(String, Map)` path — no schema code needed in proto.
- Do NOT implement a core handler here; core falls through to `WiredNowhere` (interpret.rs:838-845) until T3 — that is fine, no test pins it.

**Tests / acceptance criteria:**
- `the_documented_command_rows_are_ten_now` passes with `names[9] == "list-analyses"`.
- `command_table_holds_exactly_the_commands_of_the_documented_table` green against the new doc row.
- Both new doc examples decode + round-trip via codec.rs:974 test.
- Frame round-trip assert for `Command::ListAnalyses` green.

**Success check:** `cargo test --workspace` green (T1 alone: only proto tests change; core/tui/cli/gui untouched and still compile).

**Review focus:** row position really is last in both `command_rows()` and the doc table; the two doc examples are single-line fenced blocks; positional test renames didn't silently drop a pin.

**Out of scope:** core handler, plugin protocol, GUI, CLI verb, refusal-text changes.

**References:** proto/src/command.rs:24-29,62-87,163-216,263-303; proto/src/commands.rs:183-237,737,821,1173; proto/src/codec.rs:738,974; doc/architecture/core-protocol.md:145-157,255-259.
