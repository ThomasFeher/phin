//! Delegated PDF and ODS export — plan item 5.7, the external half of
//! requirement 005 (`doc/architecture/architecture.md` "Delegated PDF and ODS
//! export": "Markdown and HTML are generated natively; PDF and LibreOffice/ODS
//! are produced by calling `pandoc` / LibreOffice").
//!
//! The module turns the ALREADY RENDERED text of plan item 5.6
//! ([`crate::technical::render::markdown_document`] and
//! [`crate::technical::render::html_document`]) into the bytes of one binary
//! document. It never touches a final target path: the caller (the `report`
//! command) writes the returned bytes through
//! [`crate::technical::fs_atomic::write_atomic_bytes`], which is what makes
//! "the export is written atomically" true (decision 18 — one atomicity owner).
//! A missing converter means a missing export format and is a warning, not an
//! error (`architecture.md`: "Missing converters mean missing export formats"),
//! which is why [`ConvertError::ConverterMissing`] carries the human
//! [`converter_hint`] text the caller logs.
//!
//! Converter precedence is the frozen decision D-E of the Phase-5 plan: PDF
//! comes from `pandoc` when it is installed and otherwise from LibreOffice
//! reading the rendered HTML; ODS comes from LibreOffice only. No converter
//! configuration key exists in this phase.
//!
//! THE VERIFIED COMMAND LINES — run by hand against LibreOffice 26.2.7.3 before
//! this file was written, and the exact arguments this module passes.
//! `<workspace>` is the canonical per-run workspace directory of decision 19
//! (`<parent-of-target>/.phin-export-<pid>`):
//!
//! ```text
//! libreoffice --headless "-env:UserInstallation=file://<workspace>/lo-profile" \
//!   --norestore "--infilter=HTML (StarCalc)" --convert-to ods \
//!   --outdir <workspace> <workspace>/report.html
//! ```
//!
//! → `convert <workspace>/report.html as a Calc document ->
//! <workspace>/report.ods using filter : calc8`, exit status 0; the produced
//! file is a real OpenDocument spreadsheet (`PK\x03\x04` ZIP magic) whose
//! `content.xml` holds an `<office:spreadsheet>` with the rendered cells. The
//! `--infilter` string is load-bearing and pinned, not guessed: WITHOUT it the
//! same LibreOffice imports the HTML as a Writer/Web document, finds no ODS
//! export filter for that document kind and exits 1 with
//! `Error: no export filter for <workspace>/report.ods found, aborting.` —
//! verified on the same machine.
//!
//! ```text
//! libreoffice --headless "-env:UserInstallation=file://<workspace>/lo-profile" \
//!   --norestore --convert-to pdf --outdir <workspace> <workspace>/report.html
//! ```
//!
//! → `convert <workspace>/report.html as a Writer/Web document ->
//! <workspace>/report.pdf using filter : writer_web_pdf_Export`, exit status 0;
//! the produced file starts with `%PDF-1.7`.
//!
//! ```text
//! pandoc <workspace>/report.md -o <workspace>/report.pdf
//! ```
//!
//! is the PDF path tried FIRST (decision D-E). `pandoc` is NOT installed on the
//! machine this phase was developed on, so the LibreOffice fallback is the
//! normal, exercised case.
//!
//! The `-env:UserInstallation=…` argument points LibreOffice at a profile
//! directory inside this run's workspace instead of the shared
//! `~/.config/libreoffice` profile (decision 19): two exports — or an export and
//! a desktop LibreOffice — then never fight over one profile lock. Because a
//! converter is started for export only (`architecture.md`: "converter
//! processes are started for export only") and is bounded by the process itself,
//! `Command::output()` is used directly, exactly like
//! [`crate::technical::pdf_text::extract_text_with`]; a converter timeout is out
//! of scope for this phase (planning decision 26).
//!
//! Presence of a converter is decided by ATTEMPTING THE SPAWN and mapping
//! `ErrorKind::NotFound` (planning decision 20, the `pdf_text` precedent): there
//! is no `which` helper and no `PATH` search anywhere here.

use std::path::Path;
use std::process::Command;

/// The document a conversion produces.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Target {
    /// A PDF document: `pandoc` from the rendered Markdown when it is
    /// installed, otherwise LibreOffice reading the rendered HTML.
    Pdf,
    /// An ODS (OpenDocument spreadsheet) document: LibreOffice only.
    Ods,
}

/// Why a conversion did not produce bytes.
///
/// Typed, never a panic: the `report` command maps
/// [`ConvertError::ConverterMissing`] to the documented `converter-missing`
/// warning, [`ConvertError::Failed`] to `plugin-failed` (an external process
/// failed, decision 26) and [`ConvertError::Io`] to `io`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConvertError {
    /// Neither converter this target can use is installed (every spawn attempt
    /// failed with `NotFound`); the string is the human [`converter_hint`] text
    /// naming the programs the user has to install.
    ConverterMissing(String),
    /// A converter ran but reported failure: a non-zero exit status (the string
    /// is the captured stderr, i.e. LibreOffice's or pandoc's own explanation) or
    /// a successful run that left no output file behind.
    Failed(String),
    /// The plumbing around the conversion failed (writing an intermediate,
    /// reaching the workspace, reading the produced file). The string is the OS
    /// error's own text.
    Io(String),
}

/// The program name tried first for PDF export (decision D-E). Named once here
/// so [`converter_hint`] and the two branches have a single place to change.
pub const PANDOC_PROGRAM: &str = "pandoc";

/// The program name used for ODS export and for the PDF fallback. Named once
/// here for the same reason `pdf_text` names `pdftotext` once.
pub const OFFICE_PROGRAM: &str = "libreoffice";

/// The intermediate Markdown file a conversion writes into the workspace.
const MARKDOWN_FILE: &str = "report.md";

/// The intermediate HTML file a conversion writes into the workspace.
const HTML_FILE: &str = "report.html";

/// The LibreOffice profile directory below the workspace (decision 19). A
/// per-run profile keeps another instance — a second export or a desktop
/// LibreOffice — from holding the only lock.
const PROFILE_DIR: &str = "lo-profile";

/// The LibreOffice HTML import filter that makes an HTML table land in a Calc
/// sheet instead of a Writer document. Verified by hand (see the module doc):
/// without it `--convert-to ods` refuses the document.
const HTML_INFILTER: &str = "HTML (StarCalc)";

/// The file a converter produces below the workspace, named after the input
/// file's stem: `report.pdf` for a PDF, `report.ods` for an ODS.
fn produced_file(target: Target) -> &'static str {
    return match target {
        Target::Pdf => "report.pdf",
        Target::Ods => "report.ods",
    };
}

/// The human text naming the programs a target needs, carried by
/// [`ConvertError::ConverterMissing`] so the caller can log it verbatim as the
/// `converter-missing` warning.
pub fn converter_hint(target: Target) -> String {
    return match target {
        Target::Pdf => {
            format!(
                "PDF export needs `{PANDOC_PROGRAM}` (tried first) or `{OFFICE_PROGRAM}`; neither is installed"
            )
        }
        Target::Ods => {
            format!("ODS export needs `{OFFICE_PROGRAM}`; it is not installed")
        }
    };
}

/// How one `Command::output()` run ended, before it is mapped into a
/// [`ConvertError`]. Telling the spawn-attempt failures apart is what makes
/// "converter missing" a spawn RESULT rather than a `PATH` search (planning
/// decision 20).
enum Run {
    /// The program started and exited with status 0.
    Ran,
    /// The spawn failed with `NotFound`: the program is not installed.
    Missing,
    /// The program exited with a non-zero status; the string is its stderr.
    Failed(String),
    /// Any other spawn/IO failure (not executable, …); the string is the OS text.
    Errored(String),
}

/// Run `<program>` with `args` and classify the outcome, reaping the child by
/// capturing its output (the recorded precedent,
/// `pdf_text::extract_text_with`: one spawn, no timeout — decision 26).
fn run(program: &str, args: &[String]) -> Run {
    let mut command = Command::new(program);
    for arg in args.iter() {
        command.arg(arg);
    }
    match command.output() {
        Err(reason) => {
            if reason.kind() == std::io::ErrorKind::NotFound {
                return Run::Missing;
            }
            return Run::Errored(format!("{reason}"));
        }
        Ok(output) => {
            if !output.status.success() {
                let complaint = String::from_utf8_lossy(&output.stderr).to_string();
                return Run::Failed(complaint);
            }
            return Run::Ran;
        }
    }
}

/// The [`ConvertError`] a converter run that did not succeed deserves. The
/// `NotFound` case becomes the hint-carrying [`ConvertError::ConverterMissing`],
/// a non-zero exit status the program's own stderr.
///
/// [`Run::Ran`] is never reached through this helper (the caller only asks after
/// a run that failed); it is mapped to a typed failure rather than a panic.
fn failure_of(outcome: Run, target: Target) -> ConvertError {
    return match outcome {
        Run::Missing => ConvertError::ConverterMissing(converter_hint(target)),
        Run::Failed(complaint) => ConvertError::Failed(complaint),
        Run::Errored(reason) => ConvertError::Io(reason),
        Run::Ran => ConvertError::Failed(format!(
            "{target:?} conversion failed: the converter exited successfully"
        )),
    };
}

/// Remove, best effort (`let _ =`), exactly what this conversion created inside
/// `workspace`: the two intermediates, the produced file, and the profile
/// directory LibreOffice filled in. The workspace directory itself belongs to
/// the caller and stays.
fn clean_up(workspace: &Path, produced: &Path) {
    let _ = std::fs::remove_file(workspace.join(MARKDOWN_FILE));
    let _ = std::fs::remove_file(workspace.join(HTML_FILE));
    let _ = std::fs::remove_file(produced);
    let _ = std::fs::remove_dir_all(workspace.join(PROFILE_DIR));
}

/// Convert the rendered `markdown` / `html` of plan item 5.6 into the bytes of
/// `target`, working inside `workspace` (decision 19: a directory of the shape
/// `<parent-of-target>/.phin-export-<process-id>`, one per export run). The
/// returned bytes are ALL this writes out; no final target path is ever touched
/// here (review focus of plan item 5.7: atomicity belongs to the caller's
/// [`crate::technical::fs_atomic::write_atomic_bytes`]).
///
/// The convenience wrapper every caller uses; see [`convert_with`] for what
/// actually happens and for the injectable program names.
pub fn convert(
    target: Target,
    markdown: &str,
    html: &str,
    workspace: &Path,
) -> Result<Vec<u8>, ConvertError> {
    return convert_with(
        OFFICE_PROGRAM,
        PANDOC_PROGRAM,
        target,
        markdown,
        html,
        workspace,
    );
}

/// The same conversion with BOTH converter program names injected — the seam
/// `pdf_text::extract_text_with` documents for the same reason (planning
/// decision 20): the missing-converter case must be testable without touching
/// `PATH`, so a test passes program names that cannot exist.
///
/// Writes `report.md` (`markdown`) and `report.html` (`html`) into `workspace`,
/// creating that directory when it is missing, then:
///
/// - [`Target::Ods`]: LibreOffice, the HTML read in through the
///   [`HTML_INFILTER`] filter, the profile below the workspace, output
///   `report.ods`.
/// - [`Target::Pdf`]: `pandoc report.md -o report.pdf` FIRST; when that spawn
///   reports `NotFound` (pandoc absent — this machine's normal state) the
///   fallback is LibreOffice reading `report.html` into `report.pdf`. When BOTH
///   spawns report `NotFound` the result is
///   `ConverterMissing(converter_hint(target))`, and no output exists anywhere.
///
/// The produced file's bytes are then read and returned; every intermediate this
/// call created is removed best-effort, on the failure paths as well, so a
/// failed export leaves no half-baked document behind.
pub fn convert_with(
    office_program: &str,
    pandoc_program: &str,
    target: Target,
    markdown: &str,
    html: &str,
    workspace: &Path,
) -> Result<Vec<u8>, ConvertError> {
    // Both converters are handed plain path arguments, so the workspace is made
    // absolute and canonical once here (a relative path would turn LibreOffice's
    // `file://…/lo-profile` argument into nonsense).
    match std::fs::create_dir_all(workspace) {
        Err(reason) => {
            let shown = workspace.to_string_lossy().to_string();
            return Err(ConvertError::Io(format!(
                "cannot create the export workspace {shown}: {reason}"
            )));
        }
        Ok(_) => {}
    }
    let dir = match std::fs::canonicalize(workspace) {
        Err(reason) => {
            let shown = workspace.to_string_lossy().to_string();
            return Err(ConvertError::Io(format!(
                "cannot reach the export workspace {shown}: {reason}"
            )));
        }
        Ok(dir) => dir,
    };
    let markdown_path = dir.join(MARKDOWN_FILE);
    let html_path = dir.join(HTML_FILE);
    let produced = dir.join(produced_file(target));

    // The two intermediates both converters read.
    for (path, content) in [
        (markdown_path.as_path(), markdown),
        (html_path.as_path(), html),
    ] {
        match std::fs::write(path, content) {
            Err(reason) => {
                let shown = path.to_string_lossy().to_string();
                clean_up(&dir, &produced);
                return Err(ConvertError::Io(format!(
                    "cannot write the export intermediate {shown}: {reason}"
                )));
            }
            Ok(_) => {}
        }
    }

    match target {
        Target::Ods => {
            let args = office_args(&dir, "ods", true);
            match run(office_program, &args) {
                Run::Ran => {}
                outcome => {
                    clean_up(&dir, &produced);
                    return Err(failure_of(outcome, target));
                }
            }
        }
        Target::Pdf => {
            // `pandoc report.md -o report.pdf` first (decision D-E).
            let pandoc_args = vec![
                markdown_path.to_string_lossy().to_string(),
                "-o".to_string(),
                produced.to_string_lossy().to_string(),
            ];
            match run(pandoc_program, &pandoc_args) {
                Run::Ran => {}
                Run::Missing => {
                    // pandoc absent: the normal state of this machine, so the
                    // fallback is the usual path rather than an error path.
                    let args = office_args(&dir, "pdf", false);
                    match run(office_program, &args) {
                        Run::Ran => {}
                        outcome => {
                            clean_up(&dir, &produced);
                            return Err(failure_of(outcome, target));
                        }
                    }
                }
                outcome => {
                    clean_up(&dir, &produced);
                    return Err(failure_of(outcome, target));
                }
            }
        }
    }

    // The converter ran: hand back its bytes and delete this copy, never
    // writing anywhere else.
    let bytes = match std::fs::read(&produced) {
        Err(reason) => {
            clean_up(&dir, &produced);
            let shown = produced.to_string_lossy().to_string();
            if reason.kind() == std::io::ErrorKind::NotFound {
                return Err(ConvertError::Failed(format!(
                    "the converter exited successfully but wrote no {shown}"
                )));
            }
            return Err(ConvertError::Io(format!(
                "cannot read the converted file {shown}: {reason}"
            )));
        }
        Ok(bytes) => bytes,
    };
    clean_up(&dir, &produced);
    return Ok(bytes);
}

/// The LibreOffice arguments of one conversion: headless, the per-run profile
/// below `dir` (decision 19), `--norestore`, the HTML import filter when the
/// output is a spreadsheet (`to_ods`), and the `--convert-to`/`--outdir`/input
/// triple that makes LibreOffice write `<dir>/report.<kind>`. The exact strings
/// are pinned in the module doc from a hand-run of the same line.
fn office_args(dir: &Path, kind: &str, to_ods: bool) -> Vec<String> {
    let profile_url = format!(
        "-env:UserInstallation=file://{}",
        dir.join(PROFILE_DIR).display()
    );
    let mut args = vec![
        "--headless".to_string(),
        profile_url,
        "--norestore".to_string(),
    ];
    if to_ods {
        // The verified infilter; without it LibreOffice imports the HTML as a
        // Writer document and refuses the ods export filter.
        args.push(format!("--infilter={HTML_INFILTER}"));
    }
    args.push("--convert-to".to_string());
    args.push(kind.to_string());
    args.push("--outdir".to_string());
    args.push(dir.to_string_lossy().to_string());
    args.push(dir.join(HTML_FILE).to_string_lossy().to_string());
    return args;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::result;
    use crate::domain::result::Cell;
    use crate::domain::result::Kind;
    use crate::technical::{fs_atomic, render};
    use std::path::PathBuf;

    /// The SCRATCH PARENT of THIS module: MODULE-PRIVATE, following the pattern
    /// of `test-scratch-fs-atomic` and `test-scratch-pdf-text`, so no test's
    /// cleanup can ever delete another module's scratch tree.
    const SCRATCH_PARENT: &str = "test-scratch-export";

    /// The scratch ROOT of one test PROCESS: `test-scratch-export/p<process
    /// id>`. The module-private parent alone is NOT collision-proof: two
    /// concurrent `cargo test` runs of this workspace (GitHub issue #11)
    /// share even the module-private parent, so the per-process segment is
    /// what keeps two runs from colliding on one test's directory (the
    /// pattern of `fs_atomic.rs`). It sits BELOW the module's own parent, so
    /// the module-private-parent rule and the hygiene gate both hold.
    fn scratch_root() -> PathBuf {
        return PathBuf::from(SCRATCH_PARENT).join(format!("p{}", std::process::id()));
    }

    /// The scratch MACHINERY of this module — its OWN copy, like every other
    /// module's, so no module's test setup depends on another module's file: a
    /// DEAD-PID SWEEP of the scratch parent plus a creation that is ROBUST and,
    /// if it cannot be made robust, FAILS LOUD. Both exist because of the flake
    /// the cycle-2 review reproduced under genuinely concurrent
    /// `cargo test --workspace` runs of GitHub issue #11.

    /// How many times [`create_scratch_dir`] tries to build its directory, and
    /// how many milliseconds it waits between two attempts. The retry SHAPE is
    /// the one `transport_cfg.rs`'s `scratch_dir` proved against the
    /// parent-level race of the review of plan item 3.6b; the VERIFICATION of
    /// the leaf after every attempt and the fail-loud at the end are what the
    /// cycle-2 review of GitHub issue #11 added. FIVE attempts BOUND the loop
    /// so a genuine failure cannot spin, and the sleep sits ONLY between two
    /// attempts.
    const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

    /// Milliseconds [`create_scratch_dir`] waits before it retries.
    const SCRATCH_CREATE_SLEEP_MS: u64 = 20;

    /// Sweep this module's scratch PARENT down to the `p<pid>` segments of
    /// processes that are GONE (GitHub issue #11, cycle-2 review). A run that
    /// crashed or was killed never runs its own cleanup, so its whole segment
    /// stays below the parent forever and the hygiene gate (`find . -name
    /// 'test-scratch*'` reads EMPTY) remains broken until someone deletes the
    /// residue by hand. The sweep therefore runs at the entry of EVERY creation
    /// of this module. It removes NOTHING but an entry whose WHOLE name is
    /// `p<digits>` whose `/proc/<pid>` entry is gone — read IMMEDIATELY before
    /// the removal, so the segment of a LIVE process (another concurrent
    /// `cargo test` run of this workspace, or this very process's own segment)
    /// is never reachable. If `/proc` cannot be read at all, liveness cannot be
    /// told and the sweep does NOTHING rather than guess.
    fn sweep_dead_scratch_segments() {
        match std::fs::metadata("/proc") {
            Err(_) => return,
            Ok(_) => {}
        }
        let siblings: Vec<std::path::PathBuf> =
            match std::fs::read_dir(PathBuf::from(SCRATCH_PARENT)) {
                Err(_) => return,
                Ok(entries) => {
                    let mut paths = Vec::<std::path::PathBuf>::new();
                    for entry in entries {
                        match entry {
                            Err(_) => {}
                            Ok(one) => paths.push(one.path()),
                        }
                    }
                    paths
                }
            };
        for path in siblings.into_iter() {
            let name = match path.file_name() {
                None => continue,
                Some(given) => given.to_string_lossy().to_string(),
            };
            // ONLY the whole name `p<digits>` is a candidate: a stray file
            // or the name of an older layout in this parent is left exactly
            // where it is.
            let digits = match name.strip_prefix("p") {
                None => continue,
                Some(rest) => rest,
            };
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let pid = match digits.parse::<u32>() {
                Err(_) => continue,
                Ok(number) => number,
            };
            if pid == std::process::id() {
                continue;
            }
            // `/proc/<pid>` read again IMMEDIATELY before the removal: only a
            // pid with NO entry ANY MORE counts as dead. The window in
            // which the kernel hands that exact pid NUMBER to a new process
            // between this check and the removal cannot be closed from user
            // space and is inherited by any pid-based sweep on Linux — which
            // is exactly why this sweep is a HYGIENE mechanism (reclaiming
            // crash residue) and NEVER something a test's correctness
            // depends on.
            match std::fs::metadata(format!("/proc/{pid}")) {
                Ok(_) => continue,
                Err(_) => {}
            }
            match std::fs::remove_dir_all(&path) {
                Err(_) => {}
                Ok(_) => {}
            }
        }
    }

    /// Create `dir` TOGETHER WITH every missing segment above it, VERIFY the
    /// leaf after every attempt, retry BOUNDED, and FAIL LOUD if it never
    /// appears — the fix of the reproduced cycle-2 flake of GitHub issue #11. A
    /// SIBLING test's cleanup does an EMPTY-CHECK-then-remove of the
    /// TRANSIENTLY EMPTY `p<pid>` root (and then of the parent) while this test
    /// sits INSIDE `create_dir_all`, so the segment under our feet vanishes
    /// mid-call and the child creation dies with ENOENT. The swallowed
    /// `Err(_) => {}` of the creation helper turned that into the failure the
    /// reviewer saw: the test RAN WITH NO DIRECTORY AT ALL and failed its own
    /// read-back. `create_dir_all` RECREATES the missing segments, so ONE MORE
    /// ATTEMPT succeeds; at most [`SCRATCH_CREATE_ATTEMPTS`] attempts BOUND the
    /// loop, [`SCRATCH_CREATE_SLEEP_MS`] milliseconds separate them, the leaf is
    /// CHECKED after every attempt, and a leaf still missing at the end PANICS
    /// naming the directory — so no test of this module can run against a
    /// scratch directory that is not there.
    fn create_scratch_dir(dir: &std::path::Path) {
        sweep_dead_scratch_segments();
        let mut tries: u64 = 0;
        while tries < SCRATCH_CREATE_ATTEMPTS {
            match std::fs::create_dir_all(dir) {
                Err(_) => {}
                Ok(_) => {}
            }
            if dir.is_dir() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(SCRATCH_CREATE_SLEEP_MS));
            tries += 1;
        }
        panic!(
            "cannot create the export test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
            dir.display()
        );
    }

    /// The scratch directory of one test, below this process's root.
    fn make_scratch(name: &str) -> PathBuf {
        let scratch = scratch_root().join(name);
        create_scratch_dir(&scratch);
        return scratch;
    }

    /// The export workspace of one test: `<scratch>/<name>/export/`, the shape
    /// decision 19 pins (`<parent-of-target>/.phin-export-<pid>`).
    fn make_workspace(name: &str) -> PathBuf {
        return make_scratch(name).join("export");
    }

    /// Remove `dir` and everything below it, ignoring "already gone".
    fn remove_scratch(dir: PathBuf) {
        let mut pending = Vec::<PathBuf>::new();
        let mut visited = Vec::<PathBuf>::new();
        pending.push(dir);
        while !pending.is_empty() {
            let current = pending.pop().unwrap();
            visited.push(current.to_path_buf());
            match std::fs::read_dir(&current) {
                Err(_) => {}
                Ok(entries) => {
                    for entry in entries {
                        let path = entry.unwrap().path();
                        if path.is_dir() {
                            pending.push(path);
                            continue;
                        }
                        match std::fs::remove_file(&path) {
                            Err(_) => {}
                            Ok(_) => {}
                        }
                    }
                }
            }
        }
        // Deepest first: a directory can only be removed once it is empty.
        let mut index: usize = visited.len();
        while index > 0 {
            index = index - 1;
            match std::fs::remove_dir(&visited[index]) {
                Err(_) => {}
                Ok(_) => {}
            }
        }
        // The process segment FIRST, then this module's OWN scratch parent:
        // gone once the last export test of THIS PROCESS finished, still in
        // use while others run, so a failure is ignored. No OTHER module or
        // run shares them, so this can never drop their trees.
        match std::fs::remove_dir(scratch_root()) {
            Err(_) => {}
            Ok(_) => {}
        }
        match std::fs::remove_dir(PathBuf::from(SCRATCH_PARENT)) {
            Err(_) => {}
            Ok(_) => {}
        }
    }

    /// The `<path>.bak` sibling of a scratch target (the same name `fs_atomic`
    /// uses; its helper is private to that module).
    fn backup_of(path: &PathBuf) -> PathBuf {
        return PathBuf::from((path.to_string_lossy().to_string() + ".bak").to_string());
    }

    /// The `<path>.phiptmp` sibling of a scratch target.
    fn temp_of(path: &PathBuf) -> PathBuf {
        return PathBuf::from((path.to_string_lossy().to_string() + ".phiptmp").to_string());
    }

    /// A two-table rendered document: the input of every conversion. The values
    /// are hand-pinned, never read back from the code under test (decision D-I).
    fn sample_document() -> (String, String) {
        let mut categories = result::table(
            "income and expenses by category",
            &[("category", Kind::Text), ("net", Kind::Money)],
        );
        result::add_row(
            &mut categories,
            vec![
                Cell::Text("finance:expense:food".to_string()),
                Cell::Money(-3999),
            ],
        )
        .unwrap();
        result::add_row(
            &mut categories,
            vec![
                Cell::Text("finance:expense:transport".to_string()),
                Cell::Money(-1200),
            ],
        )
        .unwrap();
        let mut months = result::table(
            "monthly statistics",
            &[("month", Kind::Text), ("count", Kind::Count)],
        );
        result::add_row(
            &mut months,
            vec![Cell::Text("2024-01".to_string()), Cell::Count(2)],
        )
        .unwrap();
        let tables: [&result::Table; 2] = [&categories, &months];
        let markdown = render::markdown_document("Report <2024>", &tables);
        let html = render::html_document("Report <2024>", &tables);
        return (markdown, html);
    }

    /// A program name that cannot exist: the spawn itself fails with `NotFound`,
    /// which is `pdf_text`'s injection seam, never a `PATH` hack.
    const NO_SUCH_PROGRAM: &str = "definitely-no-such-converter-xyz";

    #[test]
    fn missing_converter_is_typed_and_names_the_program() {
        // The seam: the program names are injected as names that cannot exist,
        // so the missing-converter branch runs without touching PATH.
        let workspace = make_workspace("missing-converter");
        let (markdown, html) = sample_document();
        let outcome = convert_with(
            NO_SUCH_PROGRAM,
            NO_SUCH_PROGRAM,
            Target::Ods,
            &markdown,
            &html,
            &workspace,
        );
        match &outcome {
            Err(ConvertError::ConverterMissing(hint)) => {
                // The text names the program the user has to install, so the
                // `converter-missing` warning can be logged verbatim.
                assert!(hint.contains(OFFICE_PROGRAM), "{hint}");
                assert!(hint.contains("ODS"), "{hint}");
            }
            other => {
                panic!("a bogus converter program must be ConverterMissing, got {other:?}");
            }
        }
        remove_scratch(make_scratch("missing-converter"));
    }

    #[test]
    fn ods_conversion_of_a_fixture_table_when_libreoffice_is_present() {
        let workspace = make_workspace("ods-real");
        let (markdown, html) = sample_document();
        let outcome = convert(Target::Ods, &markdown, &html, &workspace);
        match outcome {
            Ok(bytes) => {
                // A real OpenDocument is a ZIP container: the magic pins that,
                // not some hand-written expectation about LibreOffice.
                assert!(!bytes.is_empty(), "the ODS conversion returned no bytes");
                assert!(
                    bytes.starts_with(&[b'P', b'K', 0x03, 0x04]),
                    "not a ZIP container: {bytes:?}"
                );
                // The caller's atomic byte write of the converted document: the
                // second version lands in the target, the first in `<target>.bak`.
                let target = workspace.join("out.ods");
                let first = fs_atomic::write_atomic_bytes(&target, &bytes);
                assert!(first.unwrap() == fs_atomic::BackupOutcome::NothingToKeep);
                assert!(!backup_of(&target).exists());
                let half: Vec<u8> = bytes[..bytes.len() / 2].to_vec();
                let second = fs_atomic::write_atomic_bytes(&target, &half);
                assert!(second.unwrap() == fs_atomic::BackupOutcome::PreviousKept);
                assert!(std::fs::read(&target).unwrap() == half);
                assert!(std::fs::read(backup_of(&target)).unwrap() == bytes);
            }
            Err(ConvertError::ConverterMissing(hint)) => {
                // The absent-tool branch: asserted, never skipped, never
                // `#[ignore]`d. This machine has LibreOffice, so the branch
                // above is the one taken here.
                assert!(hint.contains(OFFICE_PROGRAM), "{hint}");
            }
            Err(reason) => {
                panic!("the ODS conversion of a rendered document must not fail: {reason:?}");
            }
        }
        remove_scratch(make_scratch("ods-real"));
    }

    #[test]
    fn pdf_conversion_uses_pandoc_when_present_else_libreoffice() {
        let (markdown, html) = sample_document();

        // This machine's normal state: pandoc is NOT installed, so the
        // LibreOffice-from-HTML fallback has to carry the PDF on its own.
        let fallback = make_workspace("pdf-fallback");
        match convert_with(
            OFFICE_PROGRAM,
            NO_SUCH_PROGRAM,
            Target::Pdf,
            &markdown,
            &html,
            &fallback,
        ) {
            Ok(bytes) => {
                assert!(
                    bytes.starts_with(b"%PDF-"),
                    "not a PDF: {} bytes",
                    bytes.len()
                );
            }
            Err(reason) => {
                panic!("the LibreOffice PDF fallback must produce a PDF: {reason:?}");
            }
        }

        // The real entry point: whichever converter is installed must produce a
        // PDF. On this machine that is the fallback branch just above; a machine
        // with pandoc takes the pandoc branch instead.
        let real = make_workspace("pdf-real");
        match convert(Target::Pdf, &markdown, &html, &real) {
            Ok(bytes) => {
                assert!(
                    bytes.starts_with(b"%PDF-"),
                    "not a PDF: {} bytes",
                    bytes.len()
                );
            }
            Err(ConvertError::ConverterMissing(hint)) => {
                // Asserted, not skipped: both converters are gone.
                assert!(
                    hint.contains(OFFICE_PROGRAM) && hint.contains(PANDOC_PROGRAM),
                    "{hint}"
                );
            }
            Err(reason) => {
                panic!("the PDF conversion of a rendered document must not fail: {reason:?}");
            }
        }

        // Neither converter available: a typed warning naming both programs, and
        // this branch starts no converter at all, so it is cheap.
        let none = make_workspace("pdf-none");
        match convert_with(
            NO_SUCH_PROGRAM,
            NO_SUCH_PROGRAM,
            Target::Pdf,
            &markdown,
            &html,
            &none,
        ) {
            Err(ConvertError::ConverterMissing(hint)) => {
                assert!(
                    hint.contains(OFFICE_PROGRAM) && hint.contains(PANDOC_PROGRAM),
                    "{hint}"
                );
            }
            other => {
                panic!("two bogus converter programs must be ConverterMissing, got {other:?}");
            }
        }
        remove_scratch(make_scratch("pdf-fallback"));
        remove_scratch(make_scratch("pdf-real"));
        remove_scratch(make_scratch("pdf-none"));
    }

    #[test]
    fn no_partial_file_when_the_converter_is_missing() {
        // `convert` never writes the final target, so a missing converter can
        // never leave a half-written document where the report belongs.
        let workspace = make_workspace("no-partial");
        let target = workspace.join("2024.pdf");
        let (markdown, html) = sample_document();
        let outcome = convert_with(
            NO_SUCH_PROGRAM,
            NO_SUCH_PROGRAM,
            Target::Pdf,
            &markdown,
            &html,
            &workspace,
        );
        assert!(
            matches!(outcome, Err(ConvertError::ConverterMissing(_))),
            "{outcome:?}"
        );
        assert!(
            !std::path::Path::new(&target).exists(),
            "a partial target appeared at {target:?}"
        );
        remove_scratch(make_scratch("no-partial"));
    }

    #[test]
    fn write_atomic_bytes_round_trips_binary_and_keeps_bak() {
        let scratch = make_scratch("bytes-bak");
        let target = scratch.join("report.pdf");
        let first: Vec<u8> = vec![0u8, 0xFF, 0x00, 0x41];
        let second: Vec<u8> = vec![1, 2, 3];
        assert!(
            fs_atomic::write_atomic_bytes(&target, &first).unwrap()
                == fs_atomic::BackupOutcome::NothingToKeep
        );
        assert!(
            fs_atomic::write_atomic_bytes(&target, &second).unwrap()
                == fs_atomic::BackupOutcome::PreviousKept
        );
        assert!(std::fs::read(&target).unwrap() == second);
        // The version the second write replaced is exactly the first content,
        // every byte of the binary round trip intact.
        assert!(std::fs::read(backup_of(&target)).unwrap() == first);
        // No temporary sibling survives either write.
        assert!(!std::path::Path::new(&temp_of(&target)).exists());
        remove_scratch(scratch);
    }

    #[test]
    fn write_atomic_bytes_creates_the_directory() {
        let scratch = make_scratch("bytes-missing-dir");
        let target = scratch.join("report").join("2024.ods");
        assert!(!scratch.join("report").exists());
        let bytes: Vec<u8> = vec![b'P', b'K', 0x03, 0x04];
        let outcome = fs_atomic::write_atomic_bytes(&target, &bytes);
        assert!(outcome.unwrap() == fs_atomic::BackupOutcome::NothingToKeep);
        assert!(std::fs::read(&target).unwrap() == bytes);
        remove_scratch(scratch);
    }

    #[test]
    fn intermediates_are_named_report_md_and_report_html() {
        // DOCUMENTED CHOICE: the cleanup runs on the failure paths as well, so
        // the intermediates are gone whichever way the conversion went. The
        // pinned assertion below is therefore "gone after a successful
        // conversion"; the fallback arm pins only a typed failure and a target
        // this module never wrote.
        let workspace = make_workspace("cleanup");
        let (markdown, html) = sample_document();
        match convert(Target::Ods, &markdown, &html, &workspace) {
            Ok(bytes) => {
                assert!(!bytes.is_empty());
                assert!(
                    !workspace.join("report.md").exists(),
                    "report.md survived the cleanup"
                );
                assert!(
                    !workspace.join("report.html").exists(),
                    "report.html survived the cleanup"
                );
                assert!(
                    !workspace.join("report.ods").exists(),
                    "report.ods survived the cleanup"
                );
            }
            Err(ConvertError::ConverterMissing(_)) | Err(ConvertError::Failed(_)) => {
                // LibreOffice absent or refusing: the intermediates may remain,
                // but no target exists — this module never writes one. The arm's
                // pattern IS the assertion that the failure is typed.
            }
            Err(reason) => {
                panic!("the ODS conversion failed for an unexpected reason: {reason:?}");
            }
        }
        remove_scratch(make_scratch("cleanup"));
    }

    #[test]
    fn converter_hint_names_the_programs() {
        let pdf = converter_hint(Target::Pdf);
        assert!(pdf.contains(PANDOC_PROGRAM), "{pdf}");
        assert!(pdf.contains(OFFICE_PROGRAM), "{pdf}");
        let ods = converter_hint(Target::Ods);
        assert!(ods.contains(OFFICE_PROGRAM), "{ods}");
    }
}
