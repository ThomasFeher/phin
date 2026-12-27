# 05 — Acceptance: guided manual test of the GUI analyze graphs (T5)

Plan: [03_plan.md](./03_plan.md) · Task: [03_plan_T5_acceptance.md](./03_plan_T5_acceptance.md)
Decision: **D5=A — guided manual test.** The user executes this checklist on their own session.
Success = all 10 variant entries in the SIGN-OFF table below signed off `ok` (deviations are
logged, never silently fixed during acceptance).

Every command below is exact. Run everything **from the repository root**
(`/mnt/ssd/tom/src/phin`) unless a step says otherwise. Every expected observable is concrete:
if what you see differs from what a step says, log it in the sign-off table and move on — do
NOT fix anything during acceptance (deviations go into `04_impl.md` as a fix loop).

## What is being verified

The GUI (`target/debug/phin-gui`) analyze surface: beside each of the five known analyses'
tables, an egui_plot graph (D4=A — side-by-side), with a per-table mode toggle. 5 tables × 2
modes = 10 variants.

Facts about the GUI you need (verified against the code — do not second-guess them):

- The GUI never sends a year to `analyze` (`gui/src/model.rs:706` —
  `Command::Analyze(name, None)`), so **every table name below carries NO year suffix** and the
  analyses cover the WHOLE store (the fixtures are all 2024). Year suffixes ("cash flow 2024")
  only appear when a caller passes `--year` on the CLI — the GUI never does.
- The GUI's table pane shows the wire cells verbatim: money/count cells appear as **RAW
  minor-unit integers** (e.g. `-123456`). This raw display is a known limitation that is OUT OF
  SCOPE for this feature (plan non-goals: "fixing the GUI's existing raw-minor-unit displays …
  is out of scope — graphs only"). The GRAPHS format money properly through the canonical
  printer `money::print`: `-123456` → `-1.234,56 €` (dot thousands, comma decimal, trailing
  " €"; `42000` → `420,00 €`; `0` → `0,00 €`).
- The events log (bottom of the window) shows the rendered analyze result — including the table
  with FORMATTED money — so you can cross-check a table-pane integer against its formatted form
  (e.g. `-123456` in the pane = `-1.234,56 €` in the events log and on graph axes/hovers).
- When an analyze finishes, the status line reads `done` and the table + graph appear in the
  `tables` section (below the status line, above the `import` row).
- The per-table toggle button sits ABOVE its graph (right side). It offers the label of the mode
  the click switches TO. Toggle state is session-only and POSITION-based: it carries over to the
  NEXT analysis's table if you leave it set — so the steps below say to toggle back after every
  pair.
- Next to the toggle button sits a `reset view` button (T6 fix, user item 3): scrolling/zooming
  inside a graph can move the bars/lines out of sight; clicking `reset view` returns THAT graph
  to its default framing (all bars/lines visible again). It does NOT change the mode toggle's
  state. (The built-in double-click-to-reset also still works — the button adds discoverability.)
- Graphs draw NO axis titles (the `x_label` of a graph spec is never rendered); the only axis
  label that exists anywhere is the monthly-stats right axis, labeled `transactions`.

## PREREQUISITES

### P1 — Build (from the repo root)

```sh
cargo build
```

Builds `target/debug/phin-cli`, `target/debug/phin-gui`, `target/debug/phin-core` (the daemon)
and `target/debug/analysis-rust` (the example analysis plugin). Takes a while on a cold target
directory.

### P2 — Scratch data-dir with the fixtures

The `testdata/` fixtures are STORE-FORMAT files (the columns of `doc/architecture/data-files.md`),
NOT importable statements — the CLI `import` verb does NOT apply to them (it handles PDF/mbox/
simple-csv statements; `transactions.csv` lacks the `# phin-simple-statement v1` magic first
line). The verified setup is a plain copy:

```sh
mkdir -p /tmp/phin-acceptance && cp testdata/transactions.csv testdata/categories.csv /tmp/phin-acceptance/
```

Safe to re-run: existing files are overwritten, and a previously downloaded classifier model in
`/tmp/phin-acceptance/models/` is reused (see P4).

### P3 — Enable the `expense-count` plugin (REQUIRED for variants 9/10)

Analysis plugins are loaded ONLY from the top-level `analysis_plugins` key of
`<data-dir>/phin.toml` (`doc/architecture/data-files.md`; the interface seeds `phin.toml` with
the `[classifier]` defaults ONLY — `cli/src/session.rs` `default_config_text`). Without this
step, `expense-count` never appears in the GUI drop-down and variants 9/10 cannot run. Write the
file — run from the repo root, because the unquoted heredoc expands `$PWD` to it. The
`analysis_plugins` key MUST stay ABOVE the `[classifier]` header (a TOML table owns every key
after its header):

```sh
cat > /tmp/phin-acceptance/phin.toml <<EOF
# phin configuration of this data directory — acceptance setup (T5 checklist P3).
# The [classifier] section reproduces the defaults the interface seeds
# (cli/src/session.rs default_config_text). analysis_plugins is a TOP-LEVEL key
# and MUST stay ABOVE the [classifier] header (a TOML table owns everything
# after its header). It names the in-repo example plugin so the expense-count
# analysis is available.

analysis_plugins = ["$PWD/target/debug/analysis-rust"]

[classifier]
model = "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2"
threshold = 0.4
EOF
```

### P4 — Pre-verify the wire tables via the CLI (recommended)

Five commands; each prints its table and exits 0. This verifies the data setup BEFORE the GUI
pass and warms the daemon + the one-time classifier-model download. NOTE: the FIRST analyze of
a fresh data-dir downloads the classifier model ONCE — **~456 MiB total** (`config.json`,
`tokenizer.json` ~8 MiB, `model.safetensors` ~448 MiB) — progress lines stream to stdout; it
takes seconds to minutes depending on your network. (If `/tmp/phin-acceptance/models/` already
holds the verified files — e.g. from an earlier run — no download happens.)

```sh
target/debug/phin-cli --data-dir=/tmp/phin-acceptance analyze categories
target/debug/phin-cli --data-dir=/tmp/phin-acceptance analyze cashflow
target/debug/phin-cli --data-dir=/tmp/phin-acceptance analyze monthly-stats
target/debug/phin-cli --data-dir=/tmp/phin-acceptance analyze biggest-spendings
target/debug/phin-cli --data-dir=/tmp/phin-acceptance analyze expense-count
```

Expected (fixture data: 21 distinct transactions + 1 duplicate pair across 2024-01..2024-04;
the CLI renders money FORMATTED — the GUI table pane will show the raw integers instead):

- `analyze categories` — columns `category | income | expense | net`, 7 rows in this order:
  `food`, `food:restaurant`, `finance`, `finance:expense`, `leisure`, `leisure:books`, `unknown`
  (last). First row: `food | 0,00 € | -59,90 € | -59,90 €`.
- `analyze cashflow` — columns `month | income | expense | net | balance`, 4 rows
  `2024-01`..`2024-04`. First row: `2024-01 | 420,00 € | -1.482,82 € | -1.062,82 € | -1.062,82 €`.
- `analyze monthly-stats` — columns
  `month | transactions | income | expense | average expense (truncated)`, 4 rows. First row:
  `2024-01 | 6 | 420,00 € | -1.482,82 € | -296,56 €`.
- `analyze biggest-spendings` — columns `date | description | amount`, 10 rows, largest |amount|
  first (all amounts negative — spendings are expenses only). First row:
  `2024-01-24 | MEGA MART 04 | -1.234,56 €`; last row:
  `2024-02-11 | TAXI AIRPORT; NIGHT | -25,00 €`.
- `analyze expense-count` — columns `month | count`, 4 rows: `2024-01 | 5`, `2024-02 | 3`,
  `2024-03 | 4`, `2024-04 | 4`.

(The CLI does NOT print the table NAME — the names above (`income and expenses by category`,
`cash flow`, `monthly statistics`, `biggest spendings`, `expense count`) are what the GUI shows
above each table; they are pinned by the core's unit tests and the plugin's source, and the GUI
renders the wire name verbatim.)

If `analyze expense-count` fails with `unknown analysis: expense-count` (or a warning names the
plugin), the P3 path is wrong or the binary is missing — check `ls target/debug/analysis-rust`
and re-run P3 from the repo root.

### P5 — The daemon

No manual daemon start: the first CLI/GUI session spawns `phin-core` automatically (the
`state/core.lock` discovery rule, `cli/src/session.rs`) or connects to one that is already
running. `phin.toml` (if absent), `state/` and `models/` appear in the data-dir during this.

## LAUNCH

From the repo root:

```sh
target/debug/phin-gui --data-dir=/tmp/phin-acceptance
```

- The window is titled `phin`, inner size 860×640 (`gui/src/main.rs:453`).
- The analyze drop-down is filled ONCE at startup from the daemon's `list-analyses`: click the
  combo next to `analyze` and you must see exactly two sections — `built-in analyses` →
  `categories`, `cashflow`, `monthly-stats`, `biggest-spendings` (in that order), then
  `plugin analyses` → `expense-count`. (There is NO CLI verb for this listing —
  `phin-cli list-analyses` is not a command; the drop-down is the only place to see it.)
- The `analyze` field starts EMPTY: pick a name from the drop-down, then click the `analyze`
  button.
- If a command ever hangs (a killed client can leave the daemon CPU-busy and refusing handshakes
  briefly — observed 2026-12-26): run
  `target/debug/phin-cli --data-dir=/tmp/phin-acceptance shutdown` (or kill the `phin-core`
  process), then retry.

## SCREENSHOTS (setup once)

```sh
mkdir -p .agents/plans/2026-12-26_gui-results-graphs/shots
```

Each variant check below ends with its exact capture command. The command uses `grim` (installed)
in its full-screen mode — the safest capture on this Hyprland stack (window-targeted grim capture
is UNVERIFIED on it): make sure the `phin` window is visible and not covered before capturing.

- Window-only variant (optional; `jq` + `hyprctl` are installed):
  `GEOM=$(hyprctl clients -j | jq -r '.[] | select(.title == "phin") | "\(.at[0]),\(.at[1]) \(.size[0])x\(.size[1])"'); grim -g "$GEOM" <same path>`
  — if `$GEOM` comes out empty, the title does not match: list titles with
  `hyprctl clients -j | jq -r '.[].title'`, use the phin one, or stick with full-screen.
- Fallback if grim fails: your session's PrintScreen screenshot tool, saving into the same
  `shots/` directory with the same filename.

## THE 10 VARIANT CHECKS

Shared flow per analysis (the variants come in default/alternate pairs):

1. Pick the analysis name in the drop-down, click `analyze`, wait for status `done` + the table.
2. Verify the table pane + the DEFAULT-mode graph; capture (odd variant).
3. Click the toggle button (its label is the alternate mode's); verify the ALTERNATE-mode graph;
   capture (even variant).
4. Click the toggle AGAIN (back to the default mode) before moving to the next analysis — the
   toggle state carries over to the next table (position-based, session-only) if left set.

Money format everywhere in the graphs (axes, hovers): `-1.234,56 €` style (dot thousands, comma
decimal, trailing " €") — `-123456` → `-1.234,56 €`, `42000` → `420,00 €`, `0` → `0,00 €`.
Count axes/hovers: plain integers. Every graph is 220 px tall; the plain table stays visible to
the LEFT of every graph (D4=A) in all ten variants.

### Variant 1 — categories, LINE (default)

- Drop-down: `categories` → click `analyze`.
- Table name (above the table): `income and expenses by category` (NO year suffix).
- Table pane: header row `category | income | expense | net`; 7 rows (raw minor units):
  `food | 0 | -5990 | -5990`, `food:restaurant | 0 | -5990 | -5990`,
  `finance | 97000 | 0 | 97000`, `finance:expense | 97000 | 0 | 97000`,
  `leisure | 0 | -4236 | -4236`, `leisure:books | 0 | -2646 | -2646`,
  `unknown | 48948 | -174678 | -125730`.
- Graph (beside the table): 3 LINES, legend entries `income`, `expense`, `net` — in TABLE-COLUMN
  order (T6 fix: the legend follows the series/insertion order, never alphabetical — the same
  order rule the bar variants below carry).
  x-axis: the 7 category names as tick labels, in table row order (`food`, `food:restaurant`,
  `finance`, `finance:expense`, `leisure`, `leisure:books`, `unknown`). y-axis: money-formatted
  ticks. Hover a point: `<series>: <money>` — e.g. hovering the `unknown` row's `expense` point
  reads `expense: -1.746,78 €`. No axis titles.
- Toggle button above the graph: `bar graph`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/01-categories-line.png`

### Variant 2 — categories, BAR

- Click the toggle (`bar graph`).
- Graph: grouped bars, 3 per category slot (`income`, `expense`, `net` — same legend entries and
  colors as the lines), centered on each category slot. LEGEND ORDER (T6 fix, user item 1): the
  legend entries appear in TABLE-COLUMN order (`income`, `expense`, `net`) — NOT alphabetical —
  and the bars within each slot run left→right in exactly this legend order (income bar, expense
  bar, net bar). x/y axes as in variant 1. Hover a bar: the
  money value ALONE (e.g. `-59,90 €`) — bar-mode hovers carry no series name; the
  `<series>: <money>` form is the LINE-mode hover only.
- Toggle button now reads `line graph`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/02-categories-bar.png`
- Click the toggle again (back to `line graph`) before variant 3.

### Variant 3 — cashflow, LINE (default)

- Drop-down: `cashflow` → click `analyze`.
- Table name: `cash flow`. Header `month | income | expense | net | balance`; 4 rows (raw minor
  units):
  `2024-01 | 42000 | -148282 | -106282 | -106282`,
  `2024-02 | 85000 | -14946 | 70054 | -36228`,
  `2024-03 | 0 | -11379 | -11379 | -47607`,
  `2024-04 | 18948 | -10297 | 8651 | -38956`.
- Graph: 4 LINES, legend `income`, `expense`, `net`, `balance` — in TABLE-COLUMN order (T6 fix:
  insertion order, never alphabetical; the same order rule the bar variants carry). x-axis:
  `2024-01`..`2024-04`. y-axis: money-formatted. Hover the `2024-01` row's `income` point →
  `income: 420,00 €`.
- Toggle: `bar graph`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/03-cashflow-line.png`

### Variant 4 — cashflow, BAR

- Click the toggle (`bar graph`).
- Graph: grouped bars, 4 per month slot (`income`, `expense`, `net`, `balance`), centered on each
  month slot. LEGEND ORDER (T6 fix, user item 1): legend entries in TABLE-COLUMN order
  (`income`, `expense`, `net`, `balance`) — NOT alphabetical — and the 4 bars within each slot run
  left→right in exactly this legend order. Axes as in variant 3; hover a bar → the money value alone (e.g. `420,00 €`), no series name.
- Toggle button now reads `line graph`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/04-cashflow-bar.png`
- Click the toggle again (back to `line graph`) before variant 5.

### Variant 5 — monthly-stats, LINE (default, DUAL AXES per D3=A)

- Drop-down: `monthly-stats` → click `analyze`.
- Table name: `monthly statistics`. Header
  `month | transactions | income | expense | average expense (truncated)`; 4 rows (raw minor
  units; `transactions` is a count, the rest are money):
  `2024-01 | 6 | 42000 | -148282 | -29656`,
  `2024-02 | 4 | 85000 | -14946 | -4982`,
  `2024-03 | 4 | 0 | -11379 | -2844`,
  `2024-04 | 8 | 18948 | -10297 | -2574`.
- Graph — ONE plot with TWO y-axes (D3=A): 4 LINES, legend `transactions`, `income`, `expense`,
  `average expense (truncated)` — in TABLE-COLUMN order (T6 fix: insertion order, never
  alphabetical; the same order rule the bar variants carry).
  - LEFT y-axis: money-formatted ticks (the raw minor units of the three money series).
  - RIGHT y-axis: labeled `transactions`, plain-integer tick labels (counts). The `transactions`
    series is pre-scaled into the money range (factor = max|money| / max(count,1) =
    148282/8 = 18535.25 for this data) and the right axis inverts the scale — so the
    `transactions` line sits at money-scale heights (the `2024-04` count-8 point sits at the left
    axis's `1.482,82 €` position — the same height the `2024-01` expense value reaches below
    zero), while the right axis reads the raw counts back. The right-axis integer labels are
    truncated, so they need not be round numbers.
  - x-axis: `2024-01`..`2024-04`.
  - Hover the `2024-01` row's `transactions` point → `transactions: 6` (plain integer — the
    inverse scale); hover an `income` point → `income: 420,00 €`.
- Toggle: `bar graph`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/05-monthly-stats-line.png`

### Variant 6 — monthly-stats, BAR

- Click the toggle (`bar graph`).
- Graph: grouped bars, 4 per month slot (`transactions` pre-scaled like the line, the three money
  series raw); the same dual axes (left money, right `transactions` integers). LEGEND ORDER
  (T6 fix, user item 1): legend entries in TABLE-COLUMN order (`transactions`, `income`,
  `expense`, `average expense (truncated)`) — NOT alphabetical — and the 4 bars within each slot
  run left→right in exactly this legend order. Hover a
  `transactions` bar → plain integer; a money bar → money text.
- Toggle button now reads `line graph`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/06-monthly-stats-bar.png`
- Click the toggle again (back to `line graph`) before variant 7.

### Variant 7 — biggest-spendings, HORIZONTAL bars (default)

- Drop-down: `biggest-spendings` → click `analyze`.
- Table name: `biggest spendings`. Header `date | description | amount`; 10 rows, largest
  |amount| first (raw minor units; the graph must NOT re-sort):
  `2024-01-24 | MEGA MART 04 | -123456`, `2024-01-28 | LIDL 0815 | -12990`,
  `2024-02-03 | ALDI 4711 | -8990`, `2024-03-19 | AMAZON MARKETPLACE | -6789`,
  `2024-01-09 | DINNER ZUR LEITZ | -5990`, `2024-04-12 | STEAM PURCHASE | -4500`,
  `2024-01-03 | REWE MARKT 12 | -3999`, `2024-02-24 | REWE MARKT 12 | -3456`,
  `2024-04-26 | TAXI AIRPORT; NIGHT | -2999`, `2024-02-11 | TAXI AIRPORT; NIGHT | -2500`.
- Graph: HORIZONTAL bars — one bar per row, all extending LEFT from 0 (every amount is negative).
  - y-axis tick labels = the descriptions, in TABLE ROW ORDER (the graph must NOT re-sort): row 0
    `MEGA MART 04` is the argument-axis origin — egui_plot's argument (y) axis points UP, so
    `MEGA MART 04` sits at the BOTTOM of the plot and `TAXI AIRPORT; NIGHT` (row 9) at the TOP.
    The invariant to verify: the bar order matches the table's row order exactly.
  - x-axis: money-formatted ticks.
  - DATE TEXT INSIDE each bar: each bar carries its row's date (`2024-01-24`,
    `2024-01-28`, …) centered at the bar's midpoint (T6: the date text is in BOTH modes now —
    this horizontal variant keeps its original placement).
  - Legend: single series `amount`. Hover a bar: `<description>: <money>` — e.g.
    `MEGA MART 04: -1.234,56 €`.
- Toggle: `vertical bars`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/07-biggest-spendings-horizontal.png`

### Variant 8 — biggest-spendings, VERTICAL bars

- Click the toggle (`vertical bars`).
- Graph: VERTICAL bars — x-axis tick labels = the descriptions TRUNCATED to a short form (T7 fix:
  first 3 chars + `…`, e.g. `MEG…`, `TAX…` — the FULL description stays in the bar hover; all 10
  labels paint; same row order, left→right = table order), y-axis = money-formatted, bars extend
  DOWN from 0 (negative amounts). DATE TEXT
  IS VISIBLE (T6 fix, user item 2): each bar carries its row's date as text centered at the bar's
  MIDPOINT (`amount / 2` for a bar spanning `[amount, 0]`) — e.g. the first bar (row 0, `MEGA MART
  04`) shows `2024-01-24` at its midpoint. A row without a plottable amount would get no bar and
  no text (the fixture has none). The dates are NOT legend entries (empty name + explicit id).
  Hover:
  `<description>: <money>`. Legend `amount`.
- Toggle button now reads `horizontal bars`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/08-biggest-spendings-vertical.png`
- Click the toggle again (back to `horizontal bars`) before variant 9.

### Variant 9 — expense-count, LINE (default)

- Drop-down: `expense-count` (under `plugin analyses`) → click `analyze`.
- Table name: `expense count` (SPACE, no year suffix). Header `month | count`; 4 rows:
  `2024-01 | 5`, `2024-02 | 3`, `2024-03 | 4`, `2024-04 | 4`.
- Graph: ONE LINE, legend `count`. x-axis: `2024-01`..`2024-04`. y-axis: PLAIN INTEGER count
  ticks (no `€` — e.g. `3`, `4`, `5`). Hover the `2024-01` point → `count: 5`.
- Toggle: `bar graph`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/09-expense-count-line.png`

### Variant 10 — expense-count, BAR

- Click the toggle (`bar graph`).
- Graph: ONE bar per month, y = integer counts; axes as in variant 9. LEGEND ORDER (T6 fix, user
  item 1): single series `count`, so the order is trivial — but the legend follows the insertion
  order like every other variant. Hover a bar → the integer count alone (e.g. `5`), no series name.
- Toggle button now reads `line graph`.
- Capture: `grim .agents/plans/2026-12-26_gui-results-graphs/shots/10-expense-count-bar.png`

## CROSS-CUTTING CHECKS

- **C1 — Tables stay visible:** in ALL ten variants the plain table (name row, column row, data
  rows) is visible to the LEFT of the graph (side-by-side, D4=A). Every variant above states its
  table-pane expectation — tick this if any variant lost its table.
- **C2 — Overflow cells skipped (CONDITIONAL):** the fixture produces NO overflow rows — verified:
  none of the five P4 CLI outputs contains the `overflow` marker. This check is therefore
  VACUOUS for this acceptance (note it as such in the sign-off). For the record, the implemented
  behavior if a future fixture ever produced one: an overflow money cell becomes a line GAP or a
  MISSING bar — never a 0 point; count cells never carry the marker.
- **C3 — Unknown-shape tables stay plain (SKIP with note):** none of the five known analyses
  produces a table outside the five known column shapes, and no third-party plugin is configured,
  so this acceptance has no unknown-shape table to show. The implemented behavior (`gui/src/graph.rs`
  `graph_spec_for` → `None` for unmatched shapes): an unknown table gets NO graph and NO toggle —
  plain rows only. Note this skip in the sign-off table.
- **C4 — Reset-view button (T6 fix, user item 3):** every known table's graph column carries a
  `reset view` button next to the mode toggle. Pick any analysis, scroll-wheel INSIDE its graph to
  zoom/pan until the bars/lines are (partly) out of sight, then click `reset view` — the graph
  returns to its DEFAULT framing (everything visible again, as right after the analyze). Verify
  for at least one line/bar variant AND the biggest-spendings graph; also verify clicking
  `reset view` does NOT flip the mode toggle (the toggle button's label stays as it was). The
  built-in double-click reset still works too.
- **C5 — Fresh view on analysis switch (T6 fix, user item 4):** analyze `cashflow`, zoom/pan its
  graph out of default framing, then pick a DIFFERENT analysis (e.g. `categories`) in the drop-down
  and click `analyze` — the new graph shows DEFAULT framing (no stale position from the previous
  analysis; it can never look empty because of the previous view). Note: the mode toggle still
  preserves the view WITHIN a table (same plot id across line ↔ bar), and switching BACK to a
  previous analysis may restore that table's OWN previous view (per-id memory) — acceptable; the
  C4 reset button covers manual recovery.

## SIGN-OFF

Fill in one row per entry: `ok` or `deviation` (what differed — describe it and reference the
screenshot; do NOT fix anything during acceptance).

| # | variant | screenshot | ok / deviation | notes |
|---|---|---|---|---|
| 1 | categories, line | `shots/01-categories-line.png` | | |
| 2 | categories, bar | `shots/02-categories-bar.png` | | |
| 3 | cashflow, line | `shots/03-cashflow-line.png` | | |
| 4 | cashflow, bar | `shots/04-cashflow-bar.png` | | |
| 5 | monthly-stats, line (dual axes) | `shots/05-monthly-stats-line.png` | | |
| 6 | monthly-stats, bar | `shots/06-monthly-stats-bar.png` | | |
| 7 | biggest-spendings, horizontal (date-in-bar) | `shots/07-biggest-spendings-horizontal.png` | | |
| 8 | biggest-spendings, vertical | `shots/08-biggest-spendings-vertical.png` | | |
| 9 | expense-count, line | `shots/09-expense-count-line.png` | | |
| 10 | expense-count, bar | `shots/10-expense-count-bar.png` | | |
| C1 | tables visible beside every graph | (any) | | |
| C2 | overflow cells skipped | vacuous (no overflow in the fixture) | | |
| C3 | unknown tables plain | skipped (none producible with the five analyses) | | |
| C4 | reset view returns default framing | (any) | | |
| C5 | fresh default framing after analysis switch | (any) | | |

## TEARDOWN

```sh
target/debug/phin-cli --data-dir=/tmp/phin-acceptance shutdown
```

Stops the daemon cleanly and removes `state/core.lock`. Closing the GUI window ends the GUI run
but does NOT shut the daemon down (it idles out after 900 s). The scratch data-dir under
`/tmp/phin-acceptance` may be kept (the model cache saves the next run the ~456 MiB download) or
deleted: `rm -rf /tmp/phin-acceptance`.
