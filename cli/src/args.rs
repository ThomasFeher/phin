//! The argument table of the interfaces — plan item 6.1a, the CLI half of the
//! command table of `doc/architecture/core-protocol.md` ("Commands").
//!
//! The vocabulary is planning decision D1: a CLI verb IS a protocol command
//! name, verbatim and in kebab-case, and nothing is aliased on top of it. The
//! required/optional/either rules of each verb are the rules of its row of that
//! table (`proto/src/commands.rs`), so the parser cannot hand the daemon a line
//! the daemon would refuse, and it never invents a verb the protocol does not
//! carry. [`parse_verb`] therefore answers with a typed
//! [`proto::command::Command`] — the wire frame is built by `proto`, never here.
//!
//! Every interface (the CLI, the TUI, the GUI) accepts exactly two global flags
//! ahead of the verb, and only those two (planning decision D2, and D11 for the
//! TUI and the GUI, which hand-roll the same two flags): `--data-dir=PATH` and
//! `--core-executable=PATH`. Flags are `--flag=value` — the convention the
//! daemon's own flags follow too (`core/src/technical/transport.rs`'s
//! `ADDRESS_FLAG`, `PORT_FLAG`, `DATA_DIR_FLAG`: the spelling carries the `=`),
//! and a repeated flag is LAST VALUE WINS, the recorded edge of
//! `daemon_settings`. The two defaults are pinned by D2: the data directory
//! defaults to THE CURRENT DIRECTORY (`doc/architecture/data-files.md` knows no
//! XDG convention, and `daemon_settings` defaults it the same way), and the
//! daemon executable defaults to the sibling `phin-core` next to the
//! interface's own executable, with that same name searched bare (hence PATH) as
//! the fallback when that sibling is not there.
//!
//! Nothing here runs, reads or connects: an [`Invocation`] is a value, which is
//! what makes the whole table testable without a daemon and what T2 (the CLI
//! `main`), T5 (the TUI) and T6 (the GUI) build on. A bad command line is the
//! typed [`UsageError`], never a panic and never a silent default: an unknown
//! verb, a missing required argument, an unknown flag and a broken either are
//! each named by what the user got wrong, mirroring the "missing required
//! parameter → error naming the parameter" rule of plan item 3.2. The exit code
//! a usage error maps to belongs to 6.1b (D3).

use std::path::PathBuf;

use proto::command::Command;
use proto::command::ConfirmTarget;

/// The global flag naming the data directory (D2), spelled `--data-dir=PATH`.
const DATA_DIR_FLAG: &str = "--data-dir";

/// The global flag naming the daemon executable (D2), spelled
/// `--core-executable=PATH`.
const CORE_EXECUTABLE_FLAG: &str = "--core-executable";

/// The optional `year` parameter of `analyze` and `report`, spelled
/// `--year=YEAR` on the command line.
const YEAR_FLAG: &str = "--year";

/// The `id` alternative of `confirm-annotation`, spelled `--id=TXID`.
const ID_FLAG: &str = "--id";

/// The `reject` alternative of `confirm-annotation`, spelled `--reject` and
/// carrying NO value (the wire form is `"reject":true`).
const REJECT_FLAG: &str = "--reject";

/// The fallback daemon executable name when the sibling `phin-core` of the
/// interface's own executable is not there (D2): a bare name, so the OS finds it
/// on PATH. A binary literally called `core` on PATH is a collision waiting to
/// happen, hence the qualified name (T21).
pub const FALLBACK_CORE_EXECUTABLE: &str = "phin-core";

/// The CLI verb of the D20 interactive prompt: `assign-categories`. It is NOT
/// a protocol command — the prompt is a client-side loop over the listing and
/// correction commands (issue #16, D20) — so [`parse_verb`] never answers a
/// frame for it and [`parse_invocation`] hands the marker of [`Verb::
/// AssignCategories`] to `main`, which special-cases it.
const ASSIGN_CATEGORIES_VERB: &str = "assign-categories";

/// The `reason` of every `set-category` the interfaces send (D12): the user
/// corrected the classification, which is what the worked example of
/// `doc/architecture/architecture.md` shows and what the override row records.
/// The CLI does not let the user supply one, because the reason is what the core
/// learns from, not text the user chooses.
const SET_CATEGORY_REASON: &str = "user";

/// What the verb word selects: either one protocol command to send, or one of
/// the client-side verbs the CLI carries ON TOP of the command table.
///
/// D20 adds the prompt verb: there is no wire row for `assign-categories`, so
/// the marker keeps it out of every frame — the TUI's REPL, which goes through
/// [`parse_verb`] alone, can never send it.
#[derive(Debug, Eq, PartialEq)]
pub enum Verb {
    /// A protocol command, ready to encode as one frame.
    Command(Command),
    /// The D20 prompt: the CLI asks the user for a category for every
    /// unclassified transaction (`cli::assign`), over plain commands.
    AssignCategories,
}

/// One parsed command line: the two global flags and the command itself.
///
/// T2 (the CLI `main`) consumes this: the data directory is where the daemon is
/// found or spawned and where its lock file lives, the executable is what is
/// spawned when no daemon is running, and the command is the one frame sent.
#[derive(Debug, Eq, PartialEq)]
pub struct Invocation {
    /// The data directory: the `--data-dir` value, or the current directory when
    /// the flag is absent (D2).
    pub data_dir: PathBuf,
    /// The daemon executable: the `--core-executable` value, or the sibling
    /// `phin-core` of this program, or [`FALLBACK_CORE_EXECUTABLE`] (D2).
    pub core_executable: String,
    /// What the verb word selects: a protocol command, or the CLI's own
    /// `assign-categories` prompt verb (D20).
    pub verb: Verb,
}

/// Why a command line is not a command. Every case maps to exit code 2 (D3);
/// the text shown to the user is [`usage_text`] plus what the variant names.
#[derive(Debug, Eq, PartialEq)]
pub enum UsageError {
    /// The verb is not in the command table: the word the user wrote.
    UnknownVerb(String),
    /// A required positional of the verb is absent: named by the parameter name
    /// of the command table row (the `path` of `import`, the `id` of
    /// `set-category`, …), and by the name the row lists FIRST when an `either`
    /// pair is missing altogether.
    MissingArgument(String),
    /// A `--flag` the verb does not take: its name, with the leading `--`.
    UnknownFlag(String),
    /// The two parameters of an `either` pair were both given, by their CLI
    /// spellings (`--id` and `--reject`).
    ConflictingArguments(String, String),
    /// The command line holds no verb, a flag that must carry a value does not
    /// carry one (the verb flags and the two global flags of D2 alike), a number
    /// is not a number, or too many arguments were given.
    Usage,
}

impl UsageError {
    /// What the user broke, in one line; the full table stays in
    /// [`usage_text`], which is printed under it.
    pub fn text(&self) -> String {
        match self {
            UsageError::UnknownVerb(verb) => {
                return format!("unknown command: {verb}");
            }
            UsageError::MissingArgument(argument) => {
                return format!("missing required parameter: {argument}");
            }
            UsageError::UnknownFlag(flag) => {
                return format!("unknown flag: {flag}");
            }
            UsageError::ConflictingArguments(one, other) => {
                return format!(
                    "the parameters {one} and {other} are alternatives: give exactly one"
                );
            }
            UsageError::Usage => {
                return "invalid command line".to_string();
            }
        }
    }
}

/// The words of one command line, sorted into positionals and flags by the
/// `--flag=value` convention.
struct Parsed {
    /// The words that are not flags, in the order given.
    positionals: Vec<String>,
    /// The flags, each as its name (`--year`) and its value, [`None`] when the
    /// word carried no `=`; every occurrence is kept, so the last one wins.
    flags: Vec<(String, Option<String>)>,
}

/// Parse the words of ONE command line, global flags excluded, into the command
/// they name (D1: the verb is the protocol command name).
///
/// `words` is the verb followed by its arguments — the global flags are NOT part
/// of this function, which is why T5 and T6 can reuse it with their own
/// hand-rolled reading of the two global flags (D11). The rules of each verb
/// are those of its row of the command table: `import` needs its `path`,
/// `analyze` and `report` take the optional `--year`, `set-category` takes `id`
/// and `category` and fixes the `reason` to [`SET_CATEGORY_REASON`],
/// `confirm-annotation` needs EXACTLY ONE of `--id=TXID` and `--reject`,
/// `list-unclassified` takes the optional `--year` and no positional, and
/// `add-category` takes the required `name` plus the optional parent PATH as its
/// second positional.
pub fn parse_verb(words: &[String]) -> Result<Command, UsageError> {
    if words.is_empty() {
        return Err(UsageError::Usage);
    }
    let verb = words[0].as_str();
    let rest = &words[1..];
    match verb {
        "import" => {
            let taken = scan(rest, &[])?;
            let path = one_positional(&taken, "path")?;
            return Ok(Command::Import(path));
        }
        "analyze" => {
            let taken = scan(rest, &[YEAR_FLAG])?;
            let name = one_positional(&taken, "name")?;
            let year = optional_year(&taken)?;
            return Ok(Command::Analyze(name, year));
        }
        "report" => {
            let taken = scan(rest, &[YEAR_FLAG])?;
            let format = one_positional(&taken, "format")?;
            let year = optional_year(&taken)?;
            return Ok(Command::Report(format, year));
        }
        "set-category" => {
            let taken = scan(rest, &[])?;
            let (id, category) = two_positionals(&taken, "id", "category")?;
            // D12: the reason is fixed, so no interface can teach the core a
            // reason the user never stated.
            return Ok(Command::SetCategory(
                id,
                category,
                SET_CATEGORY_REASON.to_string(),
            ));
        }
        "confirm-annotation" => {
            let taken = scan(rest, &[ID_FLAG, REJECT_FLAG])?;
            let annotation = one_positional(&taken, "annotation")?;
            let target = confirm_target(&taken)?;
            return Ok(Command::ConfirmAnnotation(annotation, target));
        }
        "list-pending" => {
            let taken = scan(rest, &[])?;
            no_positionals(&taken)?;
            return Ok(Command::ListPending);
        }
        // The three category verbs of the prompt flow (issue #16): the two
        // listing verbs read like the analyses they resemble, and `add-category`
        // takes the name and — optionally — the parent PATH as positionals,
        // because the wire row gives both as plain text.
        "list-categories" => {
            let taken = scan(rest, &[])?;
            no_positionals(&taken)?;
            return Ok(Command::ListCategories);
        }
        "list-unclassified" => {
            let taken = scan(rest, &[YEAR_FLAG])?;
            let year = optional_year(&taken)?;
            no_positionals(&taken)?;
            return Ok(Command::ListUnclassified(year));
        }
        "add-category" => {
            let taken = scan(rest, &[])?;
            let (name, parent) = one_or_two_positionals(&taken, "name")?;
            return Ok(Command::AddCategory(name, parent));
        }
        "shutdown" => {
            let taken = scan(rest, &[])?;
            no_positionals(&taken)?;
            return Ok(Command::Shutdown);
        }
        other => {
            return Err(UsageError::UnknownVerb(other.to_string()));
        }
    }
}

/// Parse a whole interface command line: the two global flags of D2 ahead of the
/// verb, then the verb itself via [`parse_verb`].
///
/// `argv` is the WORDS OF THE COMMAND LINE, the program name excluded (T2, T5
/// and T6 pass `std::env::args().skip(1)`); the verb can never be a flag, and a
/// program name left in the slice would be read as the verb. The executable of
/// the interface is therefore read from the process itself, which is what D2's
/// "the sibling of the interface's own executable" means — see
/// [`own_core_executable`].
///
/// Global flags are read until the first word that is not one of them, which is
/// the verb; a repeated flag is last-value-wins, and an option-like word that is
/// not one of the two global flags is [`UsageError::UnknownFlag`] naming it (a
/// `--data-dir` with no `=value` is therefore a bad flag, because this build
/// knows only the `--flag=value` form), and the EMPTY value of one of the two
/// global flags is [`UsageError::Usage`]: an interface never receives
/// `PathBuf::from("")` or an empty executable name. A global flag AFTER the
/// verb is no global flag: the verb's own rules refuse it as an unknown flag of
/// that verb.
pub fn parse_invocation(argv: &[String]) -> Result<Invocation, UsageError> {
    let mut data_dir: Option<String> = None;
    let mut core_executable: Option<String> = None;
    let mut index = 0;
    while index < argv.len() {
        let word = argv[index].as_str();
        match global_flag(word, DATA_DIR_FLAG) {
            Some(value) => {
                data_dir = Some(global_flag_value(value)?);
                index = index + 1;
                continue;
            }
            None => {}
        }
        match global_flag(word, CORE_EXECUTABLE_FLAG) {
            Some(value) => {
                core_executable = Some(global_flag_value(value)?);
                index = index + 1;
                continue;
            }
            None => {}
        }
        if word.starts_with("--") {
            // An option that is not one of the two global flags. The verb can
            // never be a flag, so this is no misplaced verb but an unknown
            // option, and the name the user wrote is the useful complaint.
            return Err(UsageError::UnknownFlag(flag_name(word)));
        }
        break;
    }
    // D20's split: `assign-categories` is no wire command, so it does not sit
    // as an arm of [`parse_verb`] — it is split out HERE, with the argument
    // rules of a no-argument verb (scan refuses its unknown flags exactly as
    // the wire verbs do), and `main` dispatches the marker to `cli::assign`
    // before the generic command send.
    let verb_words = &argv[index..];
    let verb = match verb_words.first() {
        Some(first) if first == ASSIGN_CATEGORIES_VERB => {
            let taken = scan(&verb_words[1..], &[])?;
            no_positionals(&taken)?;
            Verb::AssignCategories
        }
        _other => Verb::Command(parse_verb(verb_words)?),
    };
    let data_dir = match data_dir {
        Some(value) => PathBuf::from(value),
        None => {
            match std::env::current_dir() {
                // No current directory means no data directory to work in, and
                // the one place this function touches the environment is
                // reported as the usage error it is in the user's face.
                Err(_reason) => {
                    return Err(UsageError::Usage);
                }
                Ok(dir) => dir,
            }
        }
    };
    let core_executable = match core_executable {
        Some(value) => value,
        // D2's default, read from the running program rather than from the
        // command line: the command line does not carry its own program name.
        None => own_core_executable(),
    };
    return Ok(Invocation {
        data_dir,
        core_executable,
        verb,
    });
}

/// The text every interface prints when a command line is wrong, or when the
/// user asks for help: every verb with its arguments, and the two global flags.
///
/// The whole table is written out, because naming only the one verb the user
/// guessed wrong hides the rest of the vocabulary.
pub fn usage_text() -> String {
    let mut text = String::new();
    text.push_str("usage: phin [GLOBAL FLAGS] COMMAND [ARGUMENTS]\n");
    text.push_str("\n");
    text.push_str("global flags (ahead of the command; --flag=value, the last occurrence wins):\n");
    text.push_str("  --data-dir=PATH          the data directory to work in (default: the current directory)\n");
    text.push_str(
        "  --core-executable=PATH   the core daemon to connect to or spawn (default: the core\n",
    );
    text.push_str(
        "                           executable next to this program, else phin-core from PATH)\n",
    );
    text.push_str("\n");
    text.push_str("commands:\n");
    text.push_str(
        "  import PATH                        import one file or one directory of files\n",
    );
    text.push_str(
        "  analyze NAME [--year=YEAR]         run one named analysis and show its tables\n",
    );
    text.push_str(
        "  report FORMAT [--year=YEAR]        render a report (markdown, html, pdf, ods)\n",
    );
    text.push_str("  set-category ID CATEGORY           override one classification (the reason is \"user\")\n");
    text.push_str("  confirm-annotation ANNOTATION (--id=TXID | --reject)\n");
    text.push_str(
        "                                     accept or reject one pending annotation link\n",
    );
    text.push_str("  list-pending                       list the pending annotation links\n");
    text.push_str(
        "  list-categories                      list the categories of the tree, in file order\n",
    );
    text.push_str(
        "  list-unclassified [--year=YEAR]      list the transactions no rule or model classified\n",
    );
    text.push_str(
        "  add-category NAME [PARENT]           append one node to the category tree (PARENT is a parent:child path)\n",
    );
    text.push_str("  assign-categories                    ask for a category for each unclassified transaction (interactive)\n");
    text.push_str("  shutdown                           exit the daemon\n");
    return text;
}

/// The value of one of the two global flags when `word` carries it, [`None`]
/// when it does not. A bare `--flag` (no `=`) is NOT the flag: it answers
/// `None`, and the caller reports it as an unknown flag.
fn global_flag(word: &str, name: &str) -> Option<String> {
    let with_equals = format!("{name}=");
    match word.strip_prefix(with_equals.as_str()) {
        None => {
            return None;
        }
        Some(value) => {
            return Some(value.to_string());
        }
    }
}

/// A global flag's value, refusing the empty one with [`UsageError::Usage`] just
/// as [`Parsed::value_of`] refuses the empty value of a verb flag: an empty
/// string is neither a directory nor an executable, and an interface must never
/// be handed `PathBuf::from("")` or the empty name of a program to connect to or
/// spawn.
fn global_flag_value(value: String) -> Result<String, UsageError> {
    if value.len() == 0 {
        return Err(UsageError::Usage);
    }
    return Ok(value);
}

/// Split one `--flag=value` word into its name and its value; a word with no `=`
/// carries [`None`].
fn split_flag(word: &str) -> (String, Option<String>) {
    match word.split_once('=') {
        None => {
            return (word.to_string(), None);
        }
        Some((name, value)) => {
            return (name.to_string(), Some(value.to_string()));
        }
    }
}

/// The name of an option word, cut at the first `=`, for the complaint text.
fn flag_name(word: &str) -> String {
    return split_flag(word).0;
}

/// Sort the words of one command into positionals and flags, refusing every
/// `--flag` that `allowed` does not name with [`UsageError::UnknownFlag`].
fn scan(rest: &[String], allowed: &[&str]) -> Result<Parsed, UsageError> {
    let mut positionals = Vec::<String>::new();
    let mut flags = Vec::<(String, Option<String>)>::new();
    for word in rest.iter() {
        if !word.starts_with("--") {
            positionals.push(word.to_string());
            continue;
        }
        let (name, value) = split_flag(word.as_str());
        if !allowed.contains(&name.as_str()) {
            return Err(UsageError::UnknownFlag(name));
        }
        flags.push((name, value));
    }
    return Ok(Parsed { positionals, flags });
}

impl Parsed {
    /// The value of the LAST occurrence of `name`, refusing a word that carries
    /// no `=` and an empty value with [`UsageError::Usage`].
    fn value_of(&self, name: &str) -> Result<Option<String>, UsageError> {
        let mut found: Option<String> = None;
        for (flag, value) in self.flags.iter() {
            if flag != name {
                continue;
            }
            match value {
                None => {
                    return Err(UsageError::Usage);
                }
                Some(one) => {
                    if one.len() == 0 {
                        return Err(UsageError::Usage);
                    }
                    found = Some(one.to_string());
                }
            }
        }
        return Ok(found);
    }

    /// True when the valueless flag `name` was given at all. A valueless flag
    /// that carries a value anyway is [`UsageError::Usage`]: the word the
    /// either-rule of `confirm-annotation` checks is `--reject`, never
    /// `--reject=anything`.
    fn marker_given(&self, name: &str) -> Result<bool, UsageError> {
        let mut given = false;
        for (flag, value) in self.flags.iter() {
            if flag != name {
                continue;
            }
            match value {
                None => {
                    given = true;
                }
                Some(_one) => {
                    return Err(UsageError::Usage);
                }
            }
        }
        return Ok(given);
    }
}

/// The one required positional of a verb that takes exactly one, naming it when
/// it is absent and refusing the extra words when there is more than one.
fn one_positional(parsed: &Parsed, name: &str) -> Result<String, UsageError> {
    match parsed.positionals.len() {
        0 => {
            return Err(UsageError::MissingArgument(name.to_string()));
        }
        1 => {
            return Ok(parsed.positionals[0].to_string());
        }
        _other => {
            return Err(UsageError::Usage);
        }
    }
}

/// The two required positionals of `set-category`, in the order of the row.
fn two_positionals(
    parsed: &Parsed,
    first: &str,
    second: &str,
) -> Result<(String, String), UsageError> {
    match parsed.positionals.len() {
        0 => {
            return Err(UsageError::MissingArgument(first.to_string()));
        }
        1 => {
            return Err(UsageError::MissingArgument(second.to_string()));
        }
        2 => {
            return Ok((
                parsed.positionals[0].to_string(),
                parsed.positionals[1].to_string(),
            ));
        }
        _other => {
            return Err(UsageError::Usage);
        }
    }
}

/// The one REQUIRED positional plus the OPTIONAL positional that may follow it:
/// `add-category` names the node (`name`) and may name the parent path. The
/// optional positional is not named by this helper because no case of this shape
/// can diagnose a missing optional parameter — its absence is the ordinary case.
fn one_or_two_positionals(
    parsed: &Parsed,
    required: &str,
) -> Result<(String, Option<String>), UsageError> {
    match parsed.positionals.len() {
        0 => {
            return Err(UsageError::MissingArgument(required.to_string()));
        }
        1 => {
            return Ok((parsed.positionals[0].to_string(), None));
        }
        2 => {
            return Ok((
                parsed.positionals[0].to_string(),
                Some(parsed.positionals[1].to_string()),
            ));
        }
        _other => {
            return Err(UsageError::Usage);
        }
    }
}

/// A verb that takes no argument at all: extra words are the usage error.
fn no_positionals(parsed: &Parsed) -> Result<(), UsageError> {
    if parsed.positionals.len() != 0 {
        return Err(UsageError::Usage);
    }
    return Ok(());
}

/// The optional `--year` of `analyze` and `report`. A year that is not an
/// integer is [`UsageError::Usage`]: the wire type is an integer, so nothing
/// here can hand the core a text to find out with.
fn optional_year(parsed: &Parsed) -> Result<Option<i64>, UsageError> {
    match parsed.value_of(YEAR_FLAG)? {
        None => {
            return Ok(None);
        }
        Some(text) => match text.parse::<i64>() {
            Err(_reason) => {
                return Err(UsageError::Usage);
            }
            Ok(year) => {
                return Ok(Some(year));
            }
        },
    }
}

/// The either-rule of `confirm-annotation`: EXACTLY ONE of `--id=TXID` and
/// `--reject`. Both together are [`UsageError::ConflictingArguments`], neither
/// is [`UsageError::MissingArgument`] naming the parameter the command table
/// lists first — the same reading the wire codec of `proto` gives the same
/// shape.
fn confirm_target(parsed: &Parsed) -> Result<ConfirmTarget, UsageError> {
    let id = parsed.value_of(ID_FLAG)?;
    let reject = parsed.marker_given(REJECT_FLAG)?;
    match (&id, reject) {
        (Some(_), true) => {
            return Err(UsageError::ConflictingArguments(
                ID_FLAG.to_string(),
                REJECT_FLAG.to_string(),
            ));
        }
        (Some(link), false) => {
            return Ok(ConfirmTarget::Id(link.to_string()));
        }
        (None, true) => {
            return Ok(ConfirmTarget::Reject);
        }
        (None, false) => {
            return Err(UsageError::MissingArgument(
                ID_FLAG.trim_start_matches("--").to_string(),
            ));
        }
    }
}

/// The daemon executable of D2, computed from the interface's OWN executable:
/// the process' `argv[0]` (`std::env::args_os`, the same text the core's own
/// spawn-arguments helper reads) and, if the OS hands out no argv at all, its
/// own executable path.
fn own_core_executable() -> String {
    let mut words = std::env::args_os();
    match words.next() {
        None => {
            // A process without an argv — the case a container or an exotic
            // exec makes — has no sibling to look for.
            match std::env::current_exe() {
                Err(_reason) => {
                    return FALLBACK_CORE_EXECUTABLE.to_string();
                }
                Ok(own) => {
                    return default_core_executable(own.to_string_lossy().as_ref());
                }
            }
        }
        Some(own) => {
            return default_core_executable(own.to_string_lossy().as_ref());
        }
    }
}

/// The daemon executable this interface would spawn, by D2: the `phin-core`
/// sibling of the executable named by `argv0` when it is there, otherwise the
/// bare name [`FALLBACK_CORE_EXECUTABLE`] so the OS searches PATH.
fn default_core_executable(argv0: &str) -> String {
    let own = PathBuf::from(argv0);
    let sibling = match own.parent() {
        None => {
            return FALLBACK_CORE_EXECUTABLE.to_string();
        }
        Some(dir) => dir.join(FALLBACK_CORE_EXECUTABLE),
    };
    if sibling.exists() {
        return sibling.to_string_lossy().to_string();
    }
    return FALLBACK_CORE_EXECUTABLE.to_string();
}

// ============================================================================
// Tests — T1-argtable and T1-invocation
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The SCRATCH PARENT of this module: MODULE-PRIVATE, like every store and
    /// transport module's, so no test's cleanup can delete another module's
    /// scratch tree. Never the shared `test-scratch` parent.
    const SCRATCH_PARENT: &str = "test-scratch-cli-args";

    /// The scratch ROOT of one test PROCESS: `test-scratch-cli-args/p<pid>`.
    /// The module-private parent alone is NOT collision-proof: two concurrent
    /// `cargo test` runs of this workspace (GitHub issue #11) share even the
    /// parent, so the per-process segment below it — the pattern of
    /// `core/src/technical/fs_atomic.rs` — is what keeps two runs from
    /// colliding on one test's directory.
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
            "cannot create the cli args test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
            dir.display()
        );
    }

    /// A scratch directory below `test-scratch-cli-args/p<pid>/<name>`,
    /// removed first if a failed run left it behind.
    fn scratch(name: &str) -> PathBuf {
        let dir = scratch_root().join(name);
        match std::fs::remove_dir_all(&dir) {
            Err(_reason) => {}
            Ok(_) => {}
        }
        create_scratch_dir(&dir);
        return dir;
    }

    /// Remove a scratch directory, then this process's segment and — best
    /// effort, once the last test of this module is done — the module's
    /// parent (a sibling test still running keeps them non-empty, so the
    /// removal is simply refused).
    fn remove_scratch(dir: PathBuf) {
        match std::fs::remove_dir_all(&dir) {
            Err(_reason) => {}
            Ok(_) => {}
        }
        match std::fs::remove_dir(scratch_root()) {
            Err(_reason) => {}
            Ok(_) => {}
        }
        match std::fs::remove_dir(SCRATCH_PARENT) {
            Err(_reason) => {}
            Ok(_) => {}
        }
    }

    /// One test command line as the words of argv (without argv[0]).
    fn words(line: &str) -> Vec<String> {
        return line.split_whitespace().map(|one| one.to_string()).collect();
    }

    #[test]
    fn t1_argtable_import() {
        // The row `import path!`.
        assert_eq!(
            parse_verb(&words("import /data/bank_a.pdf")),
            Ok(Command::Import("/data/bank_a.pdf".to_string()))
        );
    }

    #[test]
    fn t1_argtable_analyze_with_and_without_year() {
        assert_eq!(
            parse_verb(&words("analyze biggest-spendings")),
            Ok(Command::Analyze("biggest-spendings".to_string(), None))
        );
        assert_eq!(
            parse_verb(&words("analyze biggest-spendings --year=2024")),
            Ok(Command::Analyze(
                "biggest-spendings".to_string(),
                Some(2024)
            ))
        );
        // A repeated optional parameter is last-value-wins, as everywhere.
        assert_eq!(
            parse_verb(&words("analyze x --year=2024 --year=2025")),
            Ok(Command::Analyze("x".to_string(), Some(2025)))
        );
    }

    #[test]
    fn t1_argtable_report_format_is_opaque() {
        // D16: the format is opaque to the interface, which never lists the
        // formats it knows — the core answers an unknown one with an error.
        assert_eq!(
            parse_verb(&words("report html --year=2024")),
            Ok(Command::Report("html".to_string(), Some(2024)))
        );
        assert_eq!(
            parse_verb(&words("report pdf")),
            Ok(Command::Report("pdf".to_string(), None))
        );
    }

    #[test]
    fn t1_argtable_set_category_reason_is_fixed() {
        // D12: the reason is always "user", whatever the user writes.
        assert_eq!(
            parse_verb(&words("set-category 3f9a1c7e food:supermarket")),
            Ok(Command::SetCategory(
                "3f9a1c7e".to_string(),
                "food:supermarket".to_string(),
                "user".to_string()
            ))
        );
    }

    #[test]
    fn t1_argtable_confirm_annotation_either_side() {
        assert_eq!(
            parse_verb(&words("confirm-annotation ann00000001 --id=39945b2fed")),
            Ok(Command::ConfirmAnnotation(
                "ann00000001".to_string(),
                ConfirmTarget::Id("39945b2fed".to_string())
            ))
        );
        assert_eq!(
            parse_verb(&words("confirm-annotation ann00000001 --reject")),
            Ok(Command::ConfirmAnnotation(
                "ann00000001".to_string(),
                ConfirmTarget::Reject
            ))
        );
    }

    #[test]
    fn t1_argtable_list_pending_and_shutdown() {
        assert_eq!(parse_verb(&words("list-pending")), Ok(Command::ListPending));
        assert_eq!(parse_verb(&words("shutdown")), Ok(Command::Shutdown));
    }

    #[test]
    fn t1_argtable_verb_vocabulary_is_exactly_ten_verbs() {
        // D1: the verbs of the CLI are exactly the ten protocol commands an
        // interface sends on its own. `version` is the handshake, not a user
        // command, and `cancel` has no CLI verb in this phase (6.1 sends ONE
        // command per run, so there is nothing to cancel).
        for verb in [
            "import x",
            "analyze a",
            "report r",
            "set-category id category",
            "confirm-annotation ann --reject",
            "list-pending",
            "shutdown",
            "list-categories",
            "list-unclassified",
            "add-category name",
        ] {
            assert!(
                parse_verb(&words(verb)).is_ok(),
                "the verb table must read {verb}: {:?}",
                parse_verb(&words(verb))
            );
        }
        // And NOTHING else: no invented alias, no `ping`, no `quit`.
        for invented in [
            "ping",
            "quit",
            "exit",
            "cancel",
            "version",
            "status",
            "list-category",
            "list-analysis",
            "add_categories",
        ] {
            assert_eq!(
                parse_verb(&words(invented)),
                Err(UsageError::UnknownVerb(invented.to_string())),
                "{invented} is not a CLI verb"
            );
        }
    }

    #[test]
    fn t1_argtable_category_verbs_are_the_wire_rows() {
        // The three verbs of the prompt flow (issue #16) name their rows
        // verbatim: `list-categories` takes nothing, `list-unclassified` the
        // optional `--year`, `add-category` the `name` and the optional parent
        // PATH as positionals (the wire row gives both as plain text).
        assert_eq!(
            parse_verb(&words("list-categories")),
            Ok(Command::ListCategories)
        );
        assert_eq!(
            parse_verb(&words("list-unclassified")),
            Ok(Command::ListUnclassified(None))
        );
        assert_eq!(
            parse_verb(&words("list-unclassified --year=2024")),
            Ok(Command::ListUnclassified(Some(2024)))
        );
        // A repeated optional flag is last-value-wins, as everywhere.
        assert_eq!(
            parse_verb(&words("list-unclassified --year=2024 --year=2025")),
            Ok(Command::ListUnclassified(Some(2025)))
        );
        assert_eq!(
            parse_verb(&words("add-category chores")),
            Ok(Command::AddCategory("chores".to_string(), None,))
        );
        assert_eq!(
            parse_verb(&words("add-category chores leisure:books")),
            Ok(Command::AddCategory(
                "chores".to_string(),
                Some("leisure:books".to_string()),
            ))
        );
    }

    #[test]
    fn t1_verb_category_verbs_refuse_what_their_rows_do_not_take() {
        // The `name` of `add-category` is required, so the row's first
        // parameter is named; the listing verbs take no positional at all.
        assert_eq!(
            parse_verb(&words("add-category")),
            Err(UsageError::MissingArgument("name".to_string()))
        );
        assert_eq!(
            parse_verb(&words("add-category a b c")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_verb(&words("list-categories extra")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_verb(&words("list-unclassified 2024")),
            Err(UsageError::Usage)
        );
        // The optional year keeps the wire type: not an integer is usage, and a
        // flag the row does not name is named as such.
        assert_eq!(
            parse_verb(&words("list-unclassified --year=last-year")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_verb(&words("add-category name --year=2024")),
            Err(UsageError::UnknownFlag("--year".to_string()))
        );
        assert_eq!(
            parse_verb(&words("list-categories --year=2024")),
            Err(UsageError::UnknownFlag("--year".to_string()))
        );
    }

    #[test]
    fn t1_verb_unknown_verb_is_named() {
        assert_eq!(
            parse_verb(&words("frobnicate --data-dir=/x")),
            Err(UsageError::UnknownVerb("frobnicate".to_string()))
        );
    }

    #[test]
    fn t1_verb_missing_argument_names_the_parameter() {
        assert_eq!(
            parse_verb(&words("import")),
            Err(UsageError::MissingArgument("path".to_string()))
        );
        assert_eq!(
            parse_verb(&words("analyze")),
            Err(UsageError::MissingArgument("name".to_string()))
        );
        assert_eq!(
            parse_verb(&words("report")),
            Err(UsageError::MissingArgument("format".to_string()))
        );
        assert_eq!(
            parse_verb(&words("set-category")),
            Err(UsageError::MissingArgument("id".to_string()))
        );
        assert_eq!(
            parse_verb(&words("set-category 3f9a1c7e")),
            Err(UsageError::MissingArgument("category".to_string()))
        );
        assert_eq!(
            parse_verb(&words("confirm-annotation")),
            Err(UsageError::MissingArgument("annotation".to_string()))
        );
    }

    #[test]
    fn t1_verb_unknown_flag_is_named() {
        assert_eq!(
            parse_verb(&words("import /tmp/x --yes=5")),
            Err(UsageError::UnknownFlag("--yes".to_string()))
        );
        // A flag that belongs to ANOTHER verb is unknown here too.
        assert_eq!(
            parse_verb(&words("set-category a b --year=2024")),
            Err(UsageError::UnknownFlag("--year".to_string()))
        );
        assert_eq!(
            parse_verb(&words("list-pending --reject")),
            Err(UsageError::UnknownFlag("--reject".to_string()))
        );
    }

    #[test]
    fn t1_verb_confirm_annotation_either_pair_is_checked() {
        assert_eq!(
            parse_verb(&words("confirm-annotation ann --id=1 --reject")),
            Err(UsageError::ConflictingArguments(
                "--id".to_string(),
                "--reject".to_string()
            ))
        );
        assert_eq!(
            parse_verb(&words("confirm-annotation ann")),
            Err(UsageError::MissingArgument("id".to_string()))
        );
        // The reject marker carries no value, and `--id` must carry one.
        assert_eq!(
            parse_verb(&words("confirm-annotation ann --reject=now")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_verb(&words("confirm-annotation ann --id")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_verb(&words("confirm-annotation ann --id=")),
            Err(UsageError::Usage)
        );
    }

    #[test]
    fn t1_verb_empty_argv_and_stray_arguments_are_usage() {
        assert_eq!(parse_verb(&Vec::<String>::new()), Err(UsageError::Usage));
        assert_eq!(parse_verb(&words("import one two")), Err(UsageError::Usage));
        assert_eq!(parse_verb(&words("shutdown now")), Err(UsageError::Usage));
        assert_eq!(
            parse_verb(&words("list-pending extra")),
            Err(UsageError::Usage)
        );
    }

    #[test]
    fn t1_verb_non_integer_year_is_usage() {
        assert_eq!(
            parse_verb(&words("analyze x --year=2024")),
            Ok(Command::Analyze("x".to_string(), Some(2024)))
        );
        assert_eq!(
            parse_verb(&words("analyze x --year=last-year")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_verb(&words("analyze x --year")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_verb(&words("analyze x --year=")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_verb(&words("report x --year=x")),
            Err(UsageError::Usage)
        );
    }

    #[test]
    fn t1_invocation_global_flags_and_verb() {
        let argv = words("--data-dir=/x --core-executable=/y import p");
        match parse_invocation(&argv) {
            Err(reason) => {
                panic!("the whole line must parse: {reason:?}");
            }
            Ok(invocation) => {
                assert_eq!(invocation.data_dir, PathBuf::from("/x"));
                assert_eq!(invocation.core_executable, "/y".to_string());
                assert_eq!(
                    invocation.verb,
                    Verb::Command(Command::Import("p".to_string()))
                );
            }
        }
    }

    #[test]
    fn t1_invocation_global_flag_last_occurrence_wins() {
        let argv = words("--data-dir=/first --data-dir=/second import p");
        match parse_invocation(&argv) {
            Err(reason) => {
                panic!("the whole line must parse: {reason:?}");
            }
            Ok(invocation) => {
                assert_eq!(invocation.data_dir, PathBuf::from("/second"));
            }
        }
    }

    #[test]
    fn t1_invocation_global_flags_are_the_only_global_ones() {
        // D11: the interfaces know exactly two global flags; every other
        // option-like word at the front of the line is named as such.
        assert_eq!(
            parse_invocation(&words("--yes=5 import p")),
            Err(UsageError::UnknownFlag("--yes".to_string()))
        );
        assert_eq!(
            parse_invocation(&words("--data-dir import p")),
            Err(UsageError::UnknownFlag("--data-dir".to_string()))
        );
        // A global flag AFTER the verb is not a global flag: the verb's own
        // rules refuse it as an unknown flag of that verb.
        assert_eq!(
            parse_invocation(&words("shutdown --data-dir=/x")),
            Err(UsageError::UnknownFlag("--data-dir".to_string()))
        );
    }

    #[test]
    fn t1_invocation_empty_argv_is_usage() {
        assert_eq!(
            parse_invocation(&Vec::<String>::new()),
            Err(UsageError::Usage)
        );
        // Global flags and no verb at all.
        assert_eq!(
            parse_invocation(&words("--data-dir=/x --core-executable=/y")),
            Err(UsageError::Usage)
        );
    }

    #[test]
    fn t1_invocation_empty_global_flag_values_are_usage() {
        // Cycle-2 review finding 2: an empty value is refused, not accepted as
        // `PathBuf("")` resp. the empty executable name — the same reading the
        // verb flags give (`Parsed::value_of`).
        assert_eq!(
            parse_invocation(&words("--data-dir= import p")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_invocation(&words("--core-executable= shutdown")),
            Err(UsageError::Usage)
        );
        // An empty value of a LATER occurrence is refused even when an earlier
        // occurrence carried a real one: last-value-wins never selects "".
        assert_eq!(
            parse_invocation(&words("--data-dir=/x --data-dir= shutdown")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_invocation(&words("--core-executable=/y --core-executable= shutdown")),
            Err(UsageError::Usage)
        );
        // And the refusal comes before any verb rule is read: no verb needed.
        assert_eq!(
            parse_invocation(&words("--data-dir=")),
            Err(UsageError::Usage)
        );
    }

    #[test]
    fn t1_invocation_global_flag_with_a_value_of_dashes_is_not_usage() {
        // The refusal of the empty value is exactly the empty string: `--` and a
        // value that merely looks odd is still a value, so a caller can name the
        // odd path it wants.
        let argv = words("--data-dir=-- --core-executable=0 shutdown");
        match parse_invocation(&argv) {
            Err(reason) => {
                panic!("a non-empty value must be accepted: {reason:?}");
            }
            Ok(invocation) => {
                assert_eq!(invocation.data_dir, PathBuf::from("--"));
                assert_eq!(invocation.core_executable, "0".to_string());
            }
        }
    }

    #[test]
    fn t1_invocation_defaults_data_dir_to_the_current_directory() {
        let argv = words("shutdown");
        match parse_invocation(&argv) {
            Err(reason) => {
                panic!("a bare verb must parse: {reason:?}");
            }
            Ok(invocation) => match std::env::current_dir() {
                Err(_reason) => {
                    panic!("the test cannot read the current directory");
                }
                Ok(dir) => {
                    assert_eq!(invocation.data_dir, dir);
                }
            },
        }
    }

    #[test]
    fn t1_default_core_executable_is_the_sibling_of_the_program() {
        // D2, the half that can be pinned without a PATH lookup: the sibling
        // `phin-core` of the program named by the process' argv[0] wins when it
        // is there — the interface executable and its daemon sit side by side in
        // the same build directory (`target/debug/phin-cli` and
        // `target/debug/phin-core`).
        let dir = scratch("sibling");
        match std::fs::write(dir.join("phin-core"), "not really an executable") {
            Err(reason) => {
                panic!("cannot write the sibling core: {reason}");
            }
            Ok(_) => {}
        }
        let own = dir.join("phin-cli").to_string_lossy().to_string();
        assert_eq!(
            default_core_executable(own.as_str()),
            dir.join("phin-core").to_string_lossy().to_string()
        );
        remove_scratch(dir);
    }

    #[test]
    fn t1_default_core_executable_falls_back_when_the_sibling_is_not_there() {
        // The documented fallback string, and the case the plan pins by name.
        assert_eq!(FALLBACK_CORE_EXECUTABLE, "phin-core");
        let dir = scratch("no-sibling");
        let own = dir.join("phin-cli").to_string_lossy().to_string();
        assert_eq!(
            default_core_executable(own.as_str()),
            FALLBACK_CORE_EXECUTABLE.to_string()
        );
        // A bare program name with no directory at all has no sibling either.
        assert_eq!(
            default_core_executable("phin-cli"),
            FALLBACK_CORE_EXECUTABLE.to_string()
        );
        remove_scratch(dir);

        // The rule read through THIS test executable: the sibling of its parent
        // joined "phin-core" when that sibling exists, the fallback when it does
        // not
        // (a test binary lives in `deps/`, where no daemon is ever built).
        let own_exe = match std::env::current_exe() {
            Err(_reason) => {
                panic!("the test cannot name its own executable");
            }
            Ok(exe) => exe,
        };
        let parent = match own_exe.parent() {
            None => {
                panic!("the test executable has no directory: {own_exe:?}");
            }
            Some(dir) => dir,
        };
        let sibling = parent.join(FALLBACK_CORE_EXECUTABLE);
        let own = own_exe.to_string_lossy().to_string();
        if sibling.exists() {
            assert_eq!(
                default_core_executable(own.as_str()),
                sibling.to_string_lossy().to_string(),
                "an interface sitting next to a core finds it by name: {sibling:?}"
            );
        } else {
            assert_eq!(
                default_core_executable(own.as_str()),
                FALLBACK_CORE_EXECUTABLE,
                "no core sibling next to the test executable, so the PATH name: {sibling:?}"
            );
        }
    }

    #[test]
    fn t1_invocation_without_the_flag_uses_the_program_default() {
        // The command line carries no program name (T2 passes the words after
        // it), so the executable default comes from the running process. The
        // test binary's directory holds no `phin-core` sibling, so this run reads
        // the documented fallback; the sibling branch is pinned by the test
        // above, which injects the sibling.
        let argv = words("shutdown");
        match parse_invocation(&argv) {
            Err(reason) => {
                panic!("a bare verb must parse: {reason:?}");
            }
            Ok(invocation) => {
                assert_eq!(invocation.core_executable, FALLBACK_CORE_EXECUTABLE);
            }
        }
    }

    #[test]
    fn t1_usage_text_names_every_verb_and_flag() {
        let text = usage_text();
        for verb in [
            "import",
            "analyze",
            "report",
            "set-category",
            "confirm-annotation",
            "list-pending",
            "shutdown",
            "list-categories",
            "list-unclassified",
            "add-category",
            "assign-categories",
        ] {
            assert!(text.contains(verb), "the usage text names {verb}: {text}");
        }
        assert!(
            text.contains("--data-dir="),
            "the usage text names the data directory flag: {text}"
        );
        assert!(
            text.contains("--core-executable="),
            "the usage text names the executable flag: {text}"
        );
        assert!(
            text.contains("--year="),
            "the usage text names the optional year: {text}"
        );
    }

    #[test]
    fn t8_assign_categories_is_an_invocation_verb_and_never_a_wire_command() {
        // D20: `assign-categories` is the CLI's own verb. `parse_invocation`
        // names the marker; `parse_verb` — the table the TUI's REPL reuses —
        // NEVER answers a frame for it, so no interface can put the prompt on
        // the wire.
        match parse_invocation(&words("assign-categories")) {
            Err(reason) => {
                panic!("the bare verb must parse: {reason:?}");
            }
            Ok(invocation) => {
                assert_eq!(invocation.verb, Verb::AssignCategories);
            }
        }
        // The argument rules of a no-argument verb: an extra word is usage, an
        // unknown flag is named — exactly as `shutdown` behaves.
        assert_eq!(
            parse_invocation(&words("assign-categories now")),
            Err(UsageError::Usage)
        );
        assert_eq!(
            parse_invocation(&words("assign-categories --year=2024")),
            Err(UsageError::UnknownFlag("--year".to_string()))
        );
        // And the pin that it is NO protocol command.
        assert_eq!(
            parse_verb(&words("assign-categories")),
            Err(UsageError::UnknownVerb("assign-categories".to_string()))
        );
    }

    #[test]
    fn t1_usage_error_texts_name_what_was_wrong() {
        assert!(
            UsageError::UnknownVerb("frob".to_string())
                .text()
                .contains("frob")
        );
        assert!(
            UsageError::MissingArgument("path".to_string())
                .text()
                .contains("path")
        );
        assert!(
            UsageError::UnknownFlag("--yes".to_string())
                .text()
                .contains("--yes")
        );
        assert!(
            UsageError::ConflictingArguments("--id".to_string(), "--reject".to_string())
                .text()
                .contains("--reject")
        );
        assert!(UsageError::Usage.text().len() > 0);
    }
}
