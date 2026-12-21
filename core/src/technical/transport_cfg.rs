//! The CONFIG half of the daemon transport of plan item 3.6 — the module
//! the row of the plan puts under `core/src/technical/`: the names
//! `127.0.0.1:47623` (the DEFAULT of `core-protocol.md`, "Transport", the address row),
//! the `phin.toml` READING that names the endpoint, the idle timeout and the two
//! plugin lists (`basic_toml` over the DOTTED spelling of `data-files.md`
//! ("Configuration (TOML)"), the
//! `state/core.lock` file (path, read, atomic write, removal), and the nonce
//! the DAEMON MINTS for its lock file.

//! Sub-row 3.6b of the USER's split of plan item 3.6 into 3.6a/3.6b/3.6c
//! (decision 38): this module holds the CONFIG/LOCK/ENDPOINT/NONCE half and
//! its own tests; the connection gate, the daemon side, the spawn seam and
//! `connect_or_spawn` live in the sibling `transport.rs` (sub-row 3.6c
//! owns rewiring the callers that name these types through `transport::`,
//! which is why `transport.rs` re-exports this module's public names —
//! see the block there, NOT this one).

//! # What the interface docs fix (the halves this module implements)

//! * **Address** (`core-protocol.md`, "Transport", the address row): `core.address` and
//! `core.port`
//!   in the TOML configuration, default `127.0.0.1:47623`; only the address
//!   is configurable, and THE CONFIG NAMES THE ENDPOINT — `endpoint_from_config`
//!   APPLIES the port parsed out of `core.address` (this was the production
//!   bug of cycle 3: the endpoint always fell back to 47623); a test pins
//!   the applied port.
//! * **Lock file** (`core-protocol.md`, "Lock file and discovery",
//! `data-files.md` ("`state/`")):
//!   `state/core.lock` inside the data directory, holding the address the
//!   daemon listens on plus its nonce, WRITTEN at daemon start-up and
//!   REMOVED on exit. Reading it answers with the typed [`LockReading`]:
//!   ABSENT (only `NotFound` reads as absent), UNREADABLE (the file EXISTS
//!   but `std::io` refused it — NEVER folded into ABSENT:
//!   `architecture.md` ("Interface start-up (connect or spawn)") forbids the
//!   SECOND daemon an absent reading would start), MALFORMED
//!   (`proto` refused the text; the partial record survives) and READ.
//!   The TEXT itself is encoded and parsed by
//!   `proto/src/handshake.rs` (`render_lock`/`parse_lock`), which is
//!   `proto`'s half of this row; every WRITE of the file goes through
//!   plan 2.5's `core::technical::fs_atomic::write_atomic`.
//! * **The nonce** (`architecture.md`, "Interface start-up (connect or
//!   spawn)"): the DAEMON writes the lock,
//!   the interface READS it — so the daemon MINTS its own nonce from its
//!   own identity with this package's `technical/id.rs` helpers
//!   (decision 33, which dropped `proto`'s digest-to-nonce route for
//!   implying an undocumented interface -> child channel; decision 37
//!   moved the minting onto `id::sha256_hex`). The 16-lowercase-hex-char
//!   SHAPE rule itself stays in `proto::handshake::is_wellformed_nonce`
//!   (a recorded invention matching the doc example), and the test
//!   `the_minted_nonce_has_the_shape_proto_validates` pins the two
//!   halves together.

//! # Recorded decisions of this half

//! * **The address precedence.** `core.address` may be written as the
//!   `host:port` text the lock file uses (`core-protocol.md`, "Lock file and
//!   discovery", the `address=` line);
//!   `core.port` then OVERRIDES the port inside it, because two keys
//!   cannot both be "the address" of `core-protocol.md`'s "Transport" address row.
//! * **A configuration is READ, never guessed.** An ABSENT `phin.toml`
//!   is not a complaint — the endpoint is the documented default;
//!   `basic_toml`'s parse failure, a file that EXISTS but CANNOT BE READ
//!   (`ConfigIssue.NotReadable`, "the OS's own message") and a key that
//!   is PRESENT with the wrong type are typed `ConfigIssue`s and NEVER
//!   fall back to a default endpoint. The other readings of `phin.toml` below
//!   — [`idle_timeout_or_default`], [`plugins_from_config`] and
//!   [`analysis_plugins_from_config`] — carry the SAME rule for the keys they
//!   read, so this bullet's endpoint-default sentence speaks about the ENDPOINT
//!   default only.
//! * **The handshake-request contract (3.6a review finding 4; the OBLIGATION
//!   ON THE CALLER that `proto::handshake::version_request_frame` states in
//!   its own doc):** `version_request_frame` SWALLOWS a codec refusal into
//!   `String::new`, so a builder of a handshake request MUST validate the
//!   nonce with `proto::handshake::is_wellformed_nonce` BEFORE asking for the
//!   frame and must treat the empty string as "no handshake request". THIS
//!   module builds NO frame — the only builder in this build is the
//!   sibling's `open_session`, which RE-CHECKS whatever a lock file
//!   handed it before writing ANYTHING; what THIS module guarantees is
//!   that the nonce IT MINTS passes that check BY CONSTRUCTION, which
//!   `the_minted_nonce_has_the_shape_proto_validates` pins.

//! # Deferred, and who owes it

//! * Everything that CONSUMES the endpoint — the connection gate, the
//!   daemon side, the spawn seam — is sub-row 3.6c in `transport.rs`.

use crate::technical::fs_atomic;
use crate::technical::id;
use proto::handshake::LockIssue;
use proto::handshake::LockRecord;
use proto::handshake::parse_lock;
use proto::handshake::render_lock;
use serde_json::Map;
use serde_json::Value;

/// The default host of the core address (`core-protocol.md`, "Transport", the address
/// default).
pub const DEFAULT_ADDRESS: &str = "127.0.0.1";

/// The default port of the core address (`core-protocol.md`, "Transport", the address
/// default). NEVER bound by
/// a test — planning decision 7 — so the tests carry a free port through the
/// configuration instead.
pub const DEFAULT_PORT: i64 = 47623;

/// The name of the lock file inside `<data dir>/state/`
/// (`data-files.md`, "`state/`").
pub const LOCK_FILE_NAME: &str = "core.lock";

/// The state directory the lock file lives in (`data-files.md`,
/// "`state/`").
pub const STATE_DIR_NAME: &str = "state";

/// The configuration file the endpoint is read from (`data-files.md`,
/// "Configuration (TOML)"): the doc fixes `phin.toml` inside the data
/// directory (plan 3.6, honoured by user decision 31=C).
pub const CONFIG_FILE_NAME: &str = "phin.toml";

/// The `core.address` key of the configuration (`data-files.md`,
/// "Configuration (TOML)").
pub const ADDRESS_KEY: &str = "core.address";

/// The `core.port` key of the configuration (`data-files.md`,
/// "Configuration (TOML)").
pub const PORT_KEY: &str = "core.port";

/// The `address` key inside the `core` table the parser builds for the dotted
/// key above.
pub const ADDRESS_TABLE_KEY: &str = "address";

/// The `port` key inside the `core` table.
pub const PORT_TABLE_KEY: &str = "port";

/// The `core.idle_timeout` key of the configuration (user decision 40
/// closed the doc gap the OPEN question of 3.6c raised, and the
/// "Configuration (TOML)" key list of `data-files.md` now NAMES this key):
/// the idle timeout of `core-protocol.md` ("Transport") as an
/// INTEGER of SECONDS.
pub const IDLE_KEY: &str = "core.idle_timeout";

/// The `idle_timeout` key inside the `core` table the parser builds for the
/// dotted key above.
pub const IDLE_TABLE_KEY: &str = "idle_timeout";

/// The `plugins` key of the configuration (plan item 4.4b, user decision G3:
/// `data-files.md` now NAMES this key — an array of executable path strings;
/// relative paths resolve against the data directory). It is read by
/// [`plugins_from_config`] and consumed by
/// `crate::technical::importer_host::exec_importers`.
pub const PLUGINS_KEY: &str = "plugins";

/// The `analysis_plugins` key of the configuration (plan item 5.5, user
/// decision D-C: `data-files.md` NAMES this key — an array of executable path
/// strings, relative ones resolving against the data directory, the SAME rule
/// as [`PLUGINS_KEY`]). It is read by [`analysis_plugins_from_config`] and
/// consumed by `crate::technical::analysis_host::analysis_plugins_from_config`.
pub const ANALYSIS_PLUGINS_KEY: &str = "analysis_plugins";

/// The `classifier.model` key of the configuration (`data-files.md`,
/// "Configuration (TOML)", fixed there by issue #16): a STRING naming one
/// entry of the built-in model registry — the decision model consulted when
/// neither an override nor any rule matched. D17: ABSENT ⇒ NO decision model,
/// classification stays rules plus overrides, exactly as before.
pub const CLASSIFIER_KEY: &str = "classifier.model";

/// The `model` key inside the `classifier` table the parser builds for the
/// dotted key above.
pub const CLASSIFIER_TABLE_KEY: &str = "model";

/// The `classifier` SECTION both classifier keys live in — the name a
/// NON-table `classifier` value is refused under, the same rule as the
/// `core` section of [`endpoint_from_config`].
pub const CLASSIFIER_SECTION: &str = "classifier";

/// The `classifier.threshold` key of the configuration (`data-files.md`,
/// "Configuration (TOML)", fixed there by issue #16): the score gate of the
/// decision model, a FLOAT in `(0,1]`. D18 fixes the default:
/// [`DEFAULT_THRESHOLD`].
pub const THRESHOLD_KEY: &str = "classifier.threshold";

/// The `threshold` key inside the `classifier` table the parser builds for
/// the dotted key above.
pub const THRESHOLD_TABLE_KEY: &str = "threshold";

/// The DEFAULT `classifier.threshold` (D18): `0.4`, the gate used when the
/// configuration names none.
pub const DEFAULT_THRESHOLD: f64 = 0.4;

/// The length of the nonce of a daemon instance, in lowercase hex characters.
/// The SHAPE rule itself lives in `proto::handshake::is_wellformed_nonce` (it
/// is pinned there to the doc's example); this constant is the SAME LENGTH
/// used when the daemon MINTS one, and the test
/// `the_minted_nonce_has_the_shape_proto_validates` pins the two together.
pub const NONCE_HEX_CHARS: usize = 16;

/// The `state/core.lock` text of `core-protocol.md` ("Lock file and discovery") as one
/// address string
/// (`host:port`), the value the lock file names and the value an error about the
/// configured address names back.
pub fn endpoint_text(host: String, port: i64) -> String {
    return format!("{host}:{port}");
}

/// An endpoint: the host and port this build binds or connects to.
#[derive(Debug, Eq, PartialEq)]
pub struct Endpoint {
    pub host: String,
    pub port: i64,
}

/// Why a host/port pair is not a usable endpoint. The port is read as an
/// [`i64`] from TOML and validated rather than narrowed by a cast, which the
/// style of this repository forbids entirely.
#[derive(Debug, Eq, PartialEq)]
pub enum EndpointIssue {
    /// The host text is empty.
    EmptyHost,
    /// The port text holds no digits, or nothing at all.
    PortNotANumber(String),
    /// The port is outside the TCP range a listener can bind.
    PortOutOfRange(i64),
}

/// Check a host/port pair.
pub fn parse_endpoint(host: String, port: i64) -> (Option<Endpoint>, Vec<EndpointIssue>) {
    let mut issues = Vec::<EndpointIssue>::new();
    if host.len() == 0 {
        issues.push(EndpointIssue::EmptyHost);
    }
    if port < 0 || port > 65_535 {
        issues.push(EndpointIssue::PortOutOfRange(port));
    }
    if issues.len() > 0 {
        return (None, issues);
    }
    return (
        Some(Endpoint {
            host: host.to_string(),
            port: port,
        }),
        issues,
    );
}

/// Read the `host:port` text of a configured `core.address`.
///
/// `core-protocol.md` ("Transport", the address row) names ONE address while
/// the key list of `data-files.md` ("Configuration (TOML)") names TWO
/// keys, and the lock file of `core-protocol.md` ("Lock file and discovery") writes the
/// address as
/// `host:port`; so the address text may carry the port, and an explicit
/// `core.port` overrides it. RECORDED precedence decision.
pub fn read_address(text: &str) -> (String, Option<i64>, Vec<EndpointIssue>) {
    let mut issues = Vec::<EndpointIssue>::new();
    match text.find(":") {
        None => {
            let host = text.trim().to_string();
            if host.len() == 0 {
                issues.push(EndpointIssue::EmptyHost);
                return (host, None, issues);
            }
            return (host, None, issues);
        }
        Some(index) => {
            let host = text[..index].trim().to_string();
            let port_text = text[index + 1..].trim().to_string();
            if host.len() == 0 {
                issues.push(EndpointIssue::EmptyHost);
            }
            match port_text.parse::<i64>() {
                Err(_) => {
                    issues.push(EndpointIssue::PortNotANumber(port_text));
                    return (host, None, issues);
                }
                Ok(port) => {
                    if port < 0 || port > 65_535 {
                        issues.push(EndpointIssue::PortOutOfRange(port));
                        return (host, None, issues);
                    }
                    if host.len() == 0 {
                        return (host, None, issues);
                    }
                    return (host, Some(port), issues);
                }
            }
        }
    }
}

// ----------------------------------------------------------------------------
// The configuration: what `phin.toml` fixes — the endpoint, the idle timeout
// and the two plugin lists — the readings of the file, the typed complaints
// they hand back, and the executable checks a plugin entry gets
// ----------------------------------------------------------------------------

/// Why the CONFIGURATION could not be taken as written: the typed complaint a
/// resolver of `<data dir>/phin.toml` hands back when what the file says
/// cannot be used. NOT endpoint-only: the SAME type carries the complaints of
/// [`idle_timeout_or_default`], [`plugins_from_config`] and
/// [`analysis_plugins_from_config`] as well as [`endpoint_from_config`]'s, and
/// the two plugin ENTRY variants come from [`plugin_program_issue`], which
/// checks a configured entry ON THE FILE SYSTEM instead of reading the file.
//
// `Eq` is NOT derived for the reason [`ConfigIssue::ThresholdOutOfRange`] gives:
// its payload is an `f64`, and an `f64` is NOT `Eq`; the SAME narrowing reaches
// [`crate::technical::transport::DaemonFlagIssue`], which carries a list of
// these complaints.
#[derive(Debug, PartialEq, Clone)]
pub enum ConfigIssue {
    /// The configuration file exists but could not be read; the text is the
    /// OS's own message.
    NotReadable(String),
    /// The configuration file is not TOML; the text is `basic_toml`'s own
    /// message, WHOLE, with NOTHING appended to it. That message already names
    /// its OWN line and column, 1-BASED, in the parser's own wording; the
    /// `line_col()` accessor answers a 0-BASED pair, so appending it would show
    /// the SAME defect at TWO contradicting locations — which is why these
    /// producers destructure NOTHING from that accessor.
    NotTOML(String),
    /// What is PRESENT in the configuration but REFUSED — the ENDPOINT keys
    /// are only ONE producer of this variant:
    ///
    /// * the `core` SECTION is not a table: pushed by [`endpoint_from_config`]
    ///   and [`idle_timeout_or_default`]; the carried text IS the section name
    ///   `core`;
    /// * an endpoint key PRESENT with the wrong JSON TYPE — `core.address` not
    ///   TEXT, `core.port` not an INTEGER — pushed by [`endpoint_from_config`]
    ///   through the private key readers it calls;
    /// * a `core.address` TEXT whose `host:port` CONTENT is refused (an empty
    ///   host, or a port that is not a number): the key's TYPE is fine there,
    ///   and the text is [`endpoint_complaint`]'s own wording;
    /// * `core.idle_timeout` of the wrong type, AND `core.idle_timeout` that
    ///   IS an INTEGER but ZERO or NEGATIVE — there the TYPE is fine and the
    ///   RANGE is not, and the text says so ("must be a POSITIVE number of
    ///   seconds"). Pushed by [`idle_timeout_or_default`].
    /// * `classifier.model` (not TEXT) and `classifier.threshold` (not a
    ///   NUMBER) of the wrong type, EACH NAMING ITS OWN DOTTED KEY, and a
    ///   `classifier` SECTION that is not a table, naming the SECTION —
    ///   pushed by [`classifier_or_default`] and by the private key readers
    ///   it calls.
    ///
    /// NONE of the shapes above ever reads as absent: [`endpoint_from_config`] hands
    /// back NO endpoint at all, and [`idle_timeout_or_default`] pairs its default
    /// WITH the complaint so its caller can refuse it —
    /// [`crate::technical::transport::DaemonFlagIssue::ConfigRejected`] of
    /// `transport::daemon_settings` then hands back NO settings at all, so the
    /// default it paired with the complaint is never used.
    WrongType(String),
    /// An unbindable port the configuration NAMED — TWO producers, both reached
    /// only through [`endpoint_from_config`]: the `core.port` KEY, where an
    /// unbindable value makes the private integer reader it calls push THIS
    /// variant, and the port parsed out of a `core.address` TEXT —
    /// [`read_address`] hands that one over as
    /// [`EndpointIssue::PortOutOfRange`] and the matching arm of
    /// [`endpoint_from_config`] routes it into THIS variant rather than into
    /// [`ConfigIssue::WrongType`]. The carried [`i64`] is THE PORT ITSELF —
    /// the offending value — not a range boundary.
    PortOutOfRange(i64),
    /// The `plugins` key is not an ARRAY, or one of its ENTRIES is not a
    /// string (`data-files.md`, plan item 4.4b): the same rule as
    /// [`ConfigIssue::WrongType`] — a key PRESENT with the wrong shape must
    /// not read as absent — but it NAMES the `plugins` key's own contract
    /// ("an array of executable path strings"). Added by plan item 4.4b,
    /// which is why the enum carries it rather than reusing `WrongType`.
    /// From plan item 5.5 (decision D-C) the SAME variant carries the
    /// `analysis_plugins` key's malformed list too; the text names which key
    /// it is about.
    PluginsNotStrings(String),
    /// A `plugins` ENTRY names an executable that is NOT THERE (plan item
    /// 4.4b, `plugin-protocol.md`: "a plugin must be executable"). The string
    /// is the CONFIGURED path. Reported at DISCOVERY because the `Importer`
    /// probe contract lets an unspawnable plugin decline every file it is
    /// handed — without this complaint a typo in `plugins` would be invisible
    /// forever. Distinct from [`ConfigIssue::WrongType`]: the SHAPE is fine
    /// here, the TARGET is missing.
    PluginNotFound(String),
    /// A `plugins` ENTRY names a program that IS THERE but CANNOT BE STARTED:
    /// the file exists, but its mode carries NO executable bit (upstream issue
    /// #2, fixed by plan item T9; `plugin-protocol.md`: "a plugin must be
    /// executable"). The string is the CONFIGURED path, verbatim, exactly as
    /// [`ConfigIssue::PluginNotFound`] carries it. Reported at DISCOVERY for
    /// the SAME reason — an unspawnable plugin would decline every file it is
    /// handed, so a `plugins` entry without the executable bit would be
    /// INVISIBLE forever. The bit check is UNIX-ONLY (planning decision 29):
    /// on a NON-UNIX target the discovery check stays existence-only and this
    /// variant is NEVER produced — documented, not silently skipped.
    PluginNotExecutable(String),
    /// A `classifier.threshold` PRESENT OUTSIDE the documented range — the
    /// TYPE is fine and the RANGE is not (`data-files.md`, "Configuration
    /// (TOML)", fixed by issue #16: a float in `(0,1]`, so `0.0` and NEGATIVE
    /// and anything ABOVE `1.0` are refused; `1.0` ITSELF is VALID).
    /// [`ConfigIssue::PortOutOfRange`]'s rule carries the payload: the carried
    /// FLOAT is THE REFUSED VALUE ITSELF. Unlike the endpoint and idle-window
    /// refusals this complaint NEVER refuses the run: [`classifier_or_default`]
    /// pairs the DEFAULT ([`DEFAULT_THRESHOLD`], D18) with it and the daemon
    /// WARNS and GOES ON — the rules-only mode every store had before the key
    /// existed (D17).
    ThresholdOutOfRange(f64),
}

/// The idle timeout the CONFIGURATION fixes, in SECONDS (user decision 40:
/// the idle timeout of `core-protocol.md` ("Transport") — 900 SECONDS, 15
/// minutes "without commands" — is spelled by the key `core.idle_timeout` of
/// `data-files.md` ("Configuration (TOML)"), and an ABSENT key means
/// [`crate::technical::transport::DEFAULT_IDLE_SECONDS`] of `transport.rs` = 900):
///
/// * SAME typed route as [`endpoint_from_config`]: `basic_toml` reads the
///   DOTTED spelling of `data-files.md` ("Configuration (TOML)") into a
///   `core` TABLE, so ONE lookup path
///   serves BOTH spellings.
/// * SAME `ConfigIssue` shape, and NOTHING ELSE defaults: a key PRESENT with
///   the WRONG JSON type, a ZERO or a NEGATIVE value are typed complaints
///   NAMING the key — an instant or a negative idle window would end the
///   daemon before any interface could reach it, the rule
///   `transport::DaemonFlagIssue.IdleTooSmall` already holds for the flag.
/// * Only an ABSENT key, or an absent configuration FILE, means the default;
///   an UNREADABLE file is [`ConfigIssue::NotReadable`], never a guess.
///
/// WHAT the key does NOT win: the `--idle-timeout=` flag of the daemon child
/// OVERRIDES it (`transport::daemon_settings` reads the flag FIRST and calls
/// THIS only for what the flag left unset), and
/// `transport::spawn_arguments` hands that resolved value down as the flag
/// either way, so a parent and the child it starts NEVER disagree.
pub fn idle_timeout_or_default(data_dir: &std::path::Path) -> (i64, Vec<ConfigIssue>) {
    let path = data_dir.join(CONFIG_FILE_NAME.to_string());
    match std::fs::read_to_string(path) {
        Err(reason) => {
            if reason.kind() == std::io::ErrorKind::NotFound {
                return (
                    crate::technical::transport::DEFAULT_IDLE_SECONDS,
                    Vec::<ConfigIssue>::new(),
                );
            }
            let message = format!("{reason}");
            return (
                crate::technical::transport::DEFAULT_IDLE_SECONDS,
                [ConfigIssue::NotReadable(message)].to_vec(),
            );
        }
        Ok(text) => {
            // The parse TARGET is the MAP of the root: a TOML document that parses
            // at all IS a table at its root, so the root is a map BY CONSTRUCTION
            // and is never asked whether it is one.
            match basic_toml::from_str::<Map<String, Value>>(&text) {
                Err(reason) => {
                    // The parser's OWN message, with NOTHING appended to it: it
                    // locates the refusal by itself — see [`ConfigIssue::NotTOML`].
                    let message = format!("{reason}");
                    return (
                        crate::technical::transport::DEFAULT_IDLE_SECONDS,
                        [ConfigIssue::NotTOML(message)].to_vec(),
                    );
                }
                Ok(root) => {
                    match root.get("core") {
                        None => {
                            return (
                                crate::technical::transport::DEFAULT_IDLE_SECONDS,
                                Vec::<ConfigIssue>::new(),
                            );
                        }
                        Some(held_section) => {
                            match held_section.as_object() {
                                None => {
                                    return (
                                        crate::technical::transport::DEFAULT_IDLE_SECONDS,
                                        [ConfigIssue::WrongType("core".to_string())].to_vec(),
                                    );
                                }
                                Some(section) => {
                                    match section.get(IDLE_TABLE_KEY) {
                                        None => {
                                            return (
                                                crate::technical::transport::DEFAULT_IDLE_SECONDS,
                                                Vec::<ConfigIssue>::new(),
                                            );
                                        }
                                        Some(held_value) => {
                                            match held_value.as_i64() {
                                                None => {
                                                    // A TEXT, a FLOAT or a BOOL where an INTEGER
                                                    // of SECONDS belongs: the key is PRESENT, so it
                                                    // must not read as absent.
                                                    return (crate::technical::transport::DEFAULT_IDLE_SECONDS, [ConfigIssue::WrongType(IDLE_KEY.to_string())].to_vec());
                                                }
                                                Some(value) => {
                                                    if value <= 0 {
                                                        // ZERO or NEGATIVE: typed, never defaulted.
                                                        return (crate::technical::transport::DEFAULT_IDLE_SECONDS, [ConfigIssue::WrongType(format!("{name} must be a POSITIVE number of seconds, saw {seen}", name = IDLE_KEY, seen = value.to_string()))].to_vec());
                                                    }
                                                    return (value, Vec::<ConfigIssue>::new());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The text a configuration key holds, [`None`] when the key is absent; a key
/// present with the wrong JSON type pushes [`ConfigIssue::WrongType`] naming
/// `complaint` onto the caller's list.
fn text_of(
    fields: &Map<String, Value>,
    key: &str,
    complaint: &str,
    issues: &mut Vec<ConfigIssue>,
) -> Option<String> {
    match fields.get(key) {
        None => {
            return None;
        }
        Some(held) => match held.as_str() {
            None => {
                issues.push(ConfigIssue::WrongType(complaint.to_string()));
                return None;
            }
            Some(value) => {
                return Some(value.to_string());
            }
        },
    }
}

/// The integer a configuration key holds, [`None`] when the key is absent; a
/// present-but-wrong type pushes [`ConfigIssue::WrongType`] and an unbindable
/// port pushes [`ConfigIssue::PortOutOfRange`] onto the caller's list.
fn int_of(
    fields: &Map<String, Value>,
    key: &str,
    complaint: &str,
    issues: &mut Vec<ConfigIssue>,
) -> Option<i64> {
    match fields.get(key) {
        None => {
            return None;
        }
        Some(held) => match held.as_i64() {
            None => {
                issues.push(ConfigIssue::WrongType(complaint.to_string()));
                return None;
            }
            Some(value) => {
                if value < 0 || value > 65_535 {
                    issues.push(ConfigIssue::PortOutOfRange(value));
                    return None;
                }
                return Some(value);
            }
        },
    }
}

/// The FLOAT a configuration key holds, [`None`] when the key is absent; a
/// key present with the wrong JSON type pushes [`ConfigIssue::WrongType`]
/// naming `complaint` onto the caller's list. The shape of [`int_of`], minus
/// the port-range rule: BOTH spellings of a TOML number that
/// `basic_toml` reads — a FLOAT literal AND an INTEGER literal at a
/// float place — pass through [`serde_json::Value::as_f64`], which is how
/// `threshold = 1` reads as the valid `1.0`.
fn real_of(
    fields: &Map<String, Value>,
    key: &str,
    complaint: &str,
    issues: &mut Vec<ConfigIssue>,
) -> Option<f64> {
    match fields.get(key) {
        None => {
            return None;
        }
        Some(held) => match held.as_f64() {
            None => {
                issues.push(ConfigIssue::WrongType(complaint.to_string()));
                return None;
            }
            Some(value) => {
                return Some(value);
            }
        },
    }
}

/// The CLASSIFIER keys the configuration fixes (issue #16, D16/D17/D18):
/// the OPTIONAL decision model and the score gate its best score must
/// reach to classify a transaction. `model` of [`None`] means NO decision
/// model: classification is rules plus overrides only (D17).
#[derive(Debug, PartialEq, Clone)]
pub struct ClassifierConfig {
    /// The registry id of the configured decision model, or [`None`] for
    /// OFF (D17: absent ⇒ off; an unknown id is NOT checked here, D24 — the
    /// registry resolution lives downstream).
    pub model: Option<String>,
    /// The score gate: the FLOAT in `(0.0, 1.0]` the configuration names, or
    /// the default [`DEFAULT_THRESHOLD`] (D18).
    pub threshold: f64,
}

/// Read the `classifier` keys out of `<data dir>/phin.toml` (issue #16, the
/// keys NAMED by `data-files.md` ("Configuration (TOML)", D17/D18).
///
/// * The SAME typed route as [`idle_timeout_or_default`], mirrored EXACTLY:
///   `NotFound`-ONLY defaulting (an ABSENT file is not a complaint, an
///   UNREADABLE file is [`ConfigIssue::NotReadable`] and NEVER a guess), the
///   parser's OWN message for [`ConfigIssue::NotTOML`], and ONE lookup path
///   serving BOTH the `[classifier]` TABLE spelling AND the DOTTED
///   `classifier.model`/`classifier.threshold` spellings of `data-files.md`
///   (`basic_toml` folds BOTH into the SAME nested table — the very
///   property the `core`-table pin of this module pins for the endpoint).
/// * Unlike the endpoint and the idle window, a MALFORMED classifier key
///   NEVER refuses anything: the DEFAULT comes back WITH the typed complaint,
///   and the caller WARNS and CONTINUES — the safe reading of a broken
///   classifier key is the rules-and-overrides-only mode every store had
///   before the keys existed (D17: absent ⇒ off). An unknown registry id is
///   NOT a complaint of THIS resolver (D24): it reports only what the
///   configuration's SHAPE says.
/// * A `classifier` value PRESENT but NOT a table is [`ConfigIssue::WrongType`]
///   naming the SECTION, the `core` section's rule from [`endpoint_from_config`].
/// * A `model` PRESENT, TEXT, but EMPTY reads as ABSENT: an EMPTY model id
///   names NO model, and OFF is the only safe reading.
/// * A `threshold` PRESENT but OUTSIDE `(0.0, 1.0]` (`data-files.md`: "a float
///   in `(0,1]`") is [`ConfigIssue::ThresholdOutOfRange`] carrying the REFUSED
///   value, and the default stays: `1.0` IS VALID — perfect scores only — and
///   an INTEGER spelling of it (`threshold = 1`) reads as `1.0` through
///   [`real_of`].
pub fn classifier_or_default(data_dir: &std::path::Path) -> (ClassifierConfig, Vec<ConfigIssue>) {
    let path = data_dir.join(CONFIG_FILE_NAME.to_string());
    match std::fs::read_to_string(path) {
        Err(reason) => {
            // ONLY "there is NO such file" defaults — the mirror of
            // [`idle_timeout_or_default`]: an UNREADABLE file is a typed
            // complaint, NEVER a silent default.
            if reason.kind() == std::io::ErrorKind::NotFound {
                return (
                    ClassifierConfig {
                        model: None,
                        threshold: DEFAULT_THRESHOLD,
                    },
                    Vec::<ConfigIssue>::new(),
                );
            }
            let message = format!("{reason}");
            return (
                ClassifierConfig {
                    model: None,
                    threshold: DEFAULT_THRESHOLD,
                },
                [ConfigIssue::NotReadable(message)].to_vec(),
            );
        }
        Ok(text) => {
            // The parse TARGET is the MAP of the root: a TOML document that parses
            // at all IS a table at its root, so the root is a map BY CONSTRUCTION
            // and is never asked whether it is one.
            match basic_toml::from_str::<Map<String, Value>>(&text) {
                Err(reason) => {
                    // The parser's OWN message, with NOTHING appended to it: it
                    // locates the refusal by itself — see [`ConfigIssue::NotTOML`].
                    let message = format!("{reason}");
                    return (
                        ClassifierConfig {
                            model: None,
                            threshold: DEFAULT_THRESHOLD,
                        },
                        [ConfigIssue::NotTOML(message)].to_vec(),
                    );
                }
                Ok(root) => {
                    let mut model: Option<String> = None;
                    let mut threshold = DEFAULT_THRESHOLD;
                    let mut issues = Vec::<ConfigIssue>::new();
                    match root.get(CLASSIFIER_SECTION) {
                        None => {}
                        Some(held_section) => match held_section.as_object() {
                            None => {
                                // A PRESENT `classifier` that is NO TABLE must not
                                // read as absent — the `core` section's rule.
                                issues.push(ConfigIssue::WrongType(CLASSIFIER_SECTION.to_string()));
                            }
                            Some(section) => {
                                match text_of(
                                    section,
                                    CLASSIFIER_TABLE_KEY,
                                    CLASSIFIER_KEY,
                                    &mut issues,
                                ) {
                                    None => {}
                                    Some(held_model) => {
                                        // An EMPTY model id names NO model: reads as
                                        // ABSENT (off), with no complaint of its own.
                                        if held_model.len() > 0 {
                                            model = Some(held_model);
                                        }
                                    }
                                }
                                match real_of(
                                    section,
                                    THRESHOLD_TABLE_KEY,
                                    THRESHOLD_KEY,
                                    &mut issues,
                                ) {
                                    None => {}
                                    Some(held_threshold) => {
                                        if held_threshold > 0.0 && held_threshold <= 1.0 {
                                            threshold = held_threshold;
                                        } else {
                                            // The TYPE is fine, the RANGE is not: the
                                            // REFUSED value is carried, the DEFAULT
                                            // stays.
                                            issues.push(ConfigIssue::ThresholdOutOfRange(
                                                held_threshold,
                                            ));
                                        }
                                    }
                                }
                            }
                        },
                    }
                    return (
                        ClassifierConfig {
                            model: model,
                            threshold: threshold,
                        },
                        issues,
                    );
                }
            }
        }
    }
}

/// Read `core.address`/`core.port` out of `<data dir>/phin.toml`.
///
/// * A file that is ABSENT is not a complaint: the endpoint is the documented
///   default of `core-protocol.md` ("Transport", the address default). Every test of
///   this module WRITES a
///   configuration naming a free port, so "the endpoint comes from the
///   configuration" is exercised rather than defaulted (planning decision 7:
///   the documented default port is never bound by a test).
/// * `basic_toml` read into a `serde_json::Map` of `serde_json::Value`s reads
///   the DOTTED spelling of
///   `core.address` of `data-files.md` ("Configuration (TOML)") into a
///   `core` TABLE, so ONE lookup
///   path serves both spellings, and `serde_json::Value` is already a dependency
///   of this package — which keeps the values in the same typed JSON the codec
///   of plan 3.1 reads, and the ROOT table of the file is a map of them with no
///   further CHECK. THIS is the production use of the `basic-toml`
///   dependency, which cycle 1's reviewer found unused and warned about.
/// * A file that EXISTS but CANNOT BE READ is [`ConfigIssue::NotReadable`]
///   ("the configuration file exists but could not be read; the text is the
///   OS's own message" — that variant's own doc, WHICH this reading now
///   produces); only `NotFound` defaults. An unreadable configuration is
///   NEVER guessed back into a default endpoint — the caller gets the typed
///   complaint list and no endpoint.
pub fn endpoint_from_config(data_dir: &std::path::Path) -> (Option<Endpoint>, Vec<ConfigIssue>) {
    let path = data_dir.join(CONFIG_FILE_NAME.to_string());
    match std::fs::read_to_string(path) {
        Err(reason) => {
            // ONLY "there is NO such file" defaults
            // (`core-protocol.md`, "Transport", the address default); anything else the
            // OS refused is a
            // typed [`ConfigIssue::NotReadable`] naming ITS OWN message,
            // never a guess.
            if reason.kind() == std::io::ErrorKind::NotFound {
                return (
                    Some(Endpoint {
                        host: DEFAULT_ADDRESS.to_string(),
                        port: DEFAULT_PORT,
                    }),
                    Vec::<ConfigIssue>::new(),
                );
            }
            let message = format!("{reason}");
            return (None, [ConfigIssue::NotReadable(message)].to_vec());
        }
        Ok(text) => {
            // The parse TARGET is the MAP of the root: a TOML document that parses
            // at all IS a table at its root, so the root is a map BY CONSTRUCTION
            // and is never asked whether it is one.
            match basic_toml::from_str::<Map<String, Value>>(&text) {
                Err(reason) => {
                    // The parser's OWN message, with NOTHING appended to it: it
                    // locates the refusal by itself — see [`ConfigIssue::NotTOML`].
                    let message = format!("{reason}");
                    let mut not_toml = Vec::<ConfigIssue>::new();
                    not_toml.push(ConfigIssue::NotTOML(message));
                    return (None, not_toml);
                }
                Ok(root) => {
                    let mut issues = Vec::<ConfigIssue>::new();
                    match root.get("core") {
                        None => {
                            return (
                                Some(Endpoint {
                                    host: DEFAULT_ADDRESS.to_string(),
                                    port: DEFAULT_PORT,
                                }),
                                Vec::<ConfigIssue>::new(),
                            );
                        }
                        Some(held_section) => {
                            match held_section.as_object() {
                                None => {
                                    issues.push(ConfigIssue::WrongType("core".to_string()));
                                    return (None, issues);
                                }
                                Some(section) => {
                                    let mut host = DEFAULT_ADDRESS.to_string();
                                    let mut port = DEFAULT_PORT;
                                    // `core.address` may carry the port
                                    // (`core-protocol.md` ("Lock file and
                                    // discovery") writes the address
                                    // as `host:port`); an explicit `core.port`
                                    // then OVERRIDES it, because
                                    // `core-protocol.md`'s "Transport" address row
                                    // names ONE address while the key list
                                    // of `data-files.md` ("Configuration (TOML)")
                                    // names TWO keys.
                                    match text_of(
                                        section,
                                        ADDRESS_TABLE_KEY,
                                        ADDRESS_KEY,
                                        &mut issues,
                                    ) {
                                        None => {}
                                        Some(address_text) => {
                                            // `core.address` may carry the port
                                            // (`core-protocol.md` ("Lock file
                                            // and discovery") writes the address
                                            // as `host:port`); an explicit `core.port`
                                            // below OVERRIDES it.
                                            let parsed_address = read_address(&address_text);
                                            host = parsed_address.0;
                                            match parsed_address.1 {
                                                Some(held_port) => {
                                                    port = held_port;
                                                }
                                                None => {}
                                            }
                                            for issue in &parsed_address.2 {
                                                match issue {
                                                    // The purpose-built `ConfigIssue::PortOutOfRange`
                                                    // carries the PORT itself and is what
                                                    // `core/src/main.rs` already renders
                                                    // (finding of the review of plan item 3.6b:
                                                    // mapping it to `WrongType` bypassed
                                                    // that rendering); the OTHER endpoint
                                                    // complaints keep the typed `WrongType`
                                                    // naming the KEY, which is the honest reading of a TEXT key
                                                    // holding a bad port.
                                                    EndpointIssue::PortOutOfRange(value) => {
                                                        issues.push(ConfigIssue::PortOutOfRange(
                                                            *value,
                                                        ));
                                                    }
                                                    _ => {
                                                        issues.push(ConfigIssue::WrongType(
                                                            endpoint_complaint(issue),
                                                        ));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    match int_of(section, PORT_TABLE_KEY, PORT_KEY, &mut issues) {
                                        None => {}
                                        Some(value) => {
                                            port = value;
                                        }
                                    }
                                    if issues.len() > 0 {
                                        return (None, issues);
                                    }
                                    return (
                                        Some(Endpoint {
                                            host: host,
                                            port: port,
                                        }),
                                        Vec::<ConfigIssue>::new(),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The text of an endpoint complaint, for a complaint about the configuration
/// key that produced it, OR — since sub-row 3.6c WIRES `parse_endpoint` INTO
/// THE CONNECTION GATE — about a hand-built `Endpoint` the gate refuses BEFORE
/// ANY SOCKET IS OPENED (why this is `pub`).
pub fn endpoint_complaint(issue: &EndpointIssue) -> String {
    match issue {
        EndpointIssue::EmptyHost => {
            return "core.address has an empty host".to_string();
        }
        EndpointIssue::PortNotANumber(text) => {
            return format!("core.address has a port that is not a number: [{text}]");
        }
        EndpointIssue::PortOutOfRange(port) => {
            return format!("core.address carries a port that cannot be bound: {port}");
        }
    }
}

/// Read the `plugins` key out of `<data dir>/phin.toml` (plan item 4.4b, user
/// decision G3): an ARRAY of executable path STRINGS
/// (`data-files.md`, "which plugins"; `plugin-protocol.md`'s "Process
/// lifecycle" requires that the configuration, not a scan, discovers the
/// plugin executables).
///
/// * SAME typed route as [`endpoint_from_config`]: `basic_toml` read into a
///   `serde_json::Map` of `serde_json::Value`s, `NotFound` defaults (NO
///   `plugins` key and no
///   configuration FILE both mean the plugin-less run of
///   `plugin-protocol.md`'s "Process lifecycle", with NO complaint), an
///   unreadable file is
///   [`ConfigIssue::NotReadable`], unparseable text is
///   [`ConfigIssue::NotTOML`].
/// * A `plugins` key PRESENT with the wrong SHAPE — not an array, or an entry
///   that is not a string — is the typed [`ConfigIssue::PluginsNotStrings`]
///   complaint and NOTHING on the half-read list (the [`ConfigIssue::WrongType`]
///   rule: a present key must never read as absent, and a list with a hole in
///   it is worse than no list at all).
/// * The paths are returned EXACTLY as configured (relative ones included);
///   resolving them against the data directory is the CONSUMER's job,
///   `crate::technical::importer_host::exec_importers`, because that is the
///   place that knows it is starting a process.
pub fn plugins_from_config(data_dir: &std::path::Path) -> (Vec<String>, Vec<ConfigIssue>) {
    let path = data_dir.join(CONFIG_FILE_NAME.to_string());
    match std::fs::read_to_string(path) {
        Err(reason) => {
            // ONLY "there is NO such file" means "no plugins configured".
            if reason.kind() == std::io::ErrorKind::NotFound {
                return (Vec::<String>::new(), Vec::<ConfigIssue>::new());
            }
            let message = format!("{reason}");
            return (
                Vec::<String>::new(),
                [ConfigIssue::NotReadable(message)].to_vec(),
            );
        }
        Ok(text) => {
            // The parse TARGET is the MAP of the root: a TOML document that parses
            // at all IS a table at its root, so the root is a map BY CONSTRUCTION
            // and is never asked whether it is one.
            match basic_toml::from_str::<Map<String, Value>>(&text) {
                Err(reason) => {
                    // The parser's OWN message, with NOTHING appended to it: it
                    // locates the refusal by itself — see [`ConfigIssue::NotTOML`].
                    let message = format!("{reason}");
                    return (
                        Vec::<String>::new(),
                        [ConfigIssue::NotTOML(message)].to_vec(),
                    );
                }
                Ok(root) => {
                    match root.get(PLUGINS_KEY) {
                        None => {
                            return (Vec::<String>::new(), Vec::<ConfigIssue>::new());
                        }
                        Some(held_list) => {
                            match held_list.as_array() {
                                None => {
                                    return (Vec::<String>::new(), [ConfigIssue::PluginsNotStrings(format!("{PLUGINS_KEY} is not an array of executable path strings"))].to_vec());
                                }
                                Some(entries) => {
                                    let mut plugins = Vec::<String>::new();
                                    for index in 0..entries.len() {
                                        match entries[index].as_str() {
                                            None => {
                                                return (Vec::<String>::new(), [ConfigIssue::PluginsNotStrings(format!("{PLUGINS_KEY} entry {index} is not a string"))].to_vec());
                                            }
                                            Some(one) => {
                                                plugins.push(one.to_string());
                                            }
                                        }
                                    }
                                    return (plugins, Vec::<ConfigIssue>::new());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Read the `analysis_plugins` key out of `<data dir>/phin.toml` (plan item
/// 5.5, user decision D-C).
///
/// MIRRORED from [`plugins_from_config`] in shape: the SAME typed route (no
/// file and no key means "no analysis plugins configured" with NO complaint,
/// an unreadable file is [`ConfigIssue::NotReadable`], unparseable text is
/// [`ConfigIssue::NotTOML`], and the SHAPE rule of
/// [`ConfigIssue::PluginsNotStrings`] names WHICH key is at fault), because
/// `data-files.md` fixes ONE rule for BOTH plugin keys: an array of executable
/// path STRINGS, relative paths resolving against the data directory,
/// absolute paths kept as given. The paths come back EXACTLY as configured;
/// resolving them is the CONSUMER's job
/// (`crate::technical::analysis_host::analysis_plugins_from_config`, through
/// the shared [`plugin_program_path`] and [`plugin_program_issue`] checks of
/// planning decision 29).
pub fn analysis_plugins_from_config(data_dir: &std::path::Path) -> (Vec<String>, Vec<ConfigIssue>) {
    let path = data_dir.join(CONFIG_FILE_NAME.to_string());
    match std::fs::read_to_string(path) {
        Err(reason) => {
            // ONLY "there is NO such file" means "no analysis plugins are
            // configured" — exactly like the absent `plugins` key.
            if reason.kind() == std::io::ErrorKind::NotFound {
                return (Vec::<String>::new(), Vec::<ConfigIssue>::new());
            }
            let message = format!("{reason}");
            return (
                Vec::<String>::new(),
                [ConfigIssue::NotReadable(message)].to_vec(),
            );
        }
        // The parse TARGET is the MAP of the root: a TOML document that parses
        // at all IS a table at its root, so the root is a map BY CONSTRUCTION
        // and is never asked whether it is one.
        Ok(text) => {
            match basic_toml::from_str::<Map<String, Value>>(&text) {
                Err(reason) => {
                    // The parser's OWN message, with NOTHING appended to it: it
                    // locates the refusal by itself — see [`ConfigIssue::NotTOML`].
                    let message = format!("{reason}");
                    return (
                        Vec::<String>::new(),
                        [ConfigIssue::NotTOML(message)].to_vec(),
                    );
                }
                Ok(root) => match root.get(ANALYSIS_PLUGINS_KEY) {
                    None => {
                        return (Vec::<String>::new(), Vec::<ConfigIssue>::new());
                    }
                    Some(held_list) => match held_list.as_array() {
                        None => {
                            return (Vec::<String>::new(), [ConfigIssue::PluginsNotStrings(format!("{ANALYSIS_PLUGINS_KEY} is not an array of executable path strings"))].to_vec());
                        }
                        Some(entries) => {
                            let mut plugins = Vec::<String>::new();
                            for index in 0..entries.len() {
                                match entries[index].as_str() {
                                    None => {
                                        return (Vec::<String>::new(), [ConfigIssue::PluginsNotStrings(format!("{ANALYSIS_PLUGINS_KEY} entry {index} is not a string"))].to_vec());
                                    }
                                    Some(one) => {
                                        plugins.push(one.to_string());
                                    }
                                }
                            }
                            return (plugins, Vec::<ConfigIssue>::new());
                        }
                    },
                },
            }
        }
    }
}

/// The executable path a `plugins` entry names: a RELATIVE entry resolves
/// against the DATA DIRECTORY (`data-files.md`, the anchor of every data-set
/// file), an absolute one is kept as given. This is `argv[0]` of the plugin
/// child and the path [`plugin_program_issue`] checks. The fix of upstream
/// issue #2 MOVED it here from `importer_host` (behaviour IDENTICAL) so that
/// ONE path rule serves BOTH plugin kinds — the `plugins` key of Phase 4 and
/// the `analysis_plugins` key Phase 5 introduces.
pub fn plugin_program_path(configured: &str, data_dir: &std::path::Path) -> String {
    return if std::path::Path::new(configured).is_absolute() {
        configured.to_string()
    } else {
        data_dir.join(configured).to_string_lossy().to_string()
    };
}

/// Why one configured plugin program CANNOT BE STARTED — `None` means "fine
/// to start, spawn it". ONE check shared by BOTH plugin kinds (upstream
/// issue #2, planning decision 29), so `plugins` and `analysis_plugins`
/// cannot disagree:
///
/// * The resolved path ([`plugin_program_path`]) cannot be METADATA'd at all
///   → [`ConfigIssue::PluginNotFound`]: the behaviour of plan item 4.4b,
///   UNCHANGED.
/// * The path EXISTS but is NOT A FILE — a DIRECTORY named in `plugins` —
///   → ALSO [`ConfigIssue::PluginNotFound`]: pinned here, a directory is not
///   an executable program; the metadata SUCCEEDS and the bit test below
///   would PASS on one, hence the explicit `is_file` condition.
/// * On UNIX (`#[cfg(unix)]`, planning decision 29): the file is there but
///   its mode carries no bit of `0o111` — readable, never runnable — →
///   [`ConfigIssue::PluginNotExecutable`], naming the CONFIGURED path. That
///   is upstream issue #2: `exec_importers` checked EXISTENCE ONLY, so such
///   an entry stayed invisible because the probe contract cannot fail.
/// * On a NON-UNIX target the check stays EXISTENCE-ONLY — there is no
///   executable bit to read, so this is DOCUMENTED behaviour of the
///   `#[cfg(not(unix))]` path, not a silent skip.
pub fn plugin_program_issue(configured: &str, data_dir: &std::path::Path) -> Option<ConfigIssue> {
    let program = plugin_program_path(configured, data_dir);
    let seen = match std::fs::metadata(&program) {
        Err(_reason) => {
            return Some(ConfigIssue::PluginNotFound(configured.to_string()));
        }
        Ok(seen) => seen,
    };
    if !seen.is_file() {
        // Pinned: the DIRECTORY (and every other non-file) reads as the
        // MISSING-program complaint — a directory is not an executable
        // program, and it must NOT pass for one merely because directories
        // carry executable bits.
        return Some(ConfigIssue::PluginNotFound(configured.to_string()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if seen.permissions().mode() & 0o111 == 0 {
            return Some(ConfigIssue::PluginNotExecutable(configured.to_string()));
        }
    }
    #[cfg(not(unix))]
    {
        // The documented non-unix path (planning decision 29): existence was
        // checked ABOVE and that is ALL a non-unix target can say about it.
    }
    return None;
}

// ---------------------------------------------------------------------------
// The lock file
// ---------------------------------------------------------------------------

/// The path of `state/core.lock` inside the data directory
/// (`data-files.md`, "`state/`").
pub fn lock_path(data_dir: &std::path::Path) -> std::path::PathBuf {
    return data_dir
        .join(STATE_DIR_NAME)
        .join(LOCK_FILE_NAME)
        .to_path_buf();
}

/// What reading the lock file came down to — THREE DISTINCT readings the
/// OLD tuple return merged into one `(None, [])`, which contradicted this
/// function's own doc and made an EXISTING-but-UNREADABLE lock read as
/// ABSENT, i.e. "start a SECOND daemon". `architecture.md`, "Interface
/// start-up (connect or spawn)", has the rule for both halves: "If a lock
/// file exists, the interface connects and sends the handshake", and "A lock
/// file that exists but cannot be read is neither an absent one nor a failed
/// handshake: the interface reports an error naming the configured address
/// and starts no daemon, because the daemon that wrote the lock is not known
/// to be gone." The
/// CALLER (`transport.rs`'s `connect_or_spawn`) decides from the difference:
/// ABSENT may spawn, UNREADABLE must NOT (the refusal is typed there and
/// names the CONFIGURED address), and MALFORMED is a text that was READ but
/// refused by `proto`'s parser: what the CALLER does depends on the partial
/// record it still carries, which the `Malformed` variant itself describes.
#[derive(Debug, Eq, PartialEq)]
pub enum LockReading {
    /// The file was read and `proto`'s parser accepted it WHOLE: the record
    /// (address + nonce) is exactly what `core-protocol.md` ("Lock file and
    /// discovery")
    /// describes.
    Read(LockRecord),
    /// There is NO `state/core.lock` file (`std::io`'s `NotFound`) — the
    /// reading of `architecture.md` ("Interface start-up (connect or spawn)")
    /// that answers by starting a daemon (the same section also starts a
    /// daemon on a FAILED handshake — this is the ONE case that reads as
    /// absent).
    Absent,
    /// The file EXISTS but this build could not READ it (permissions, the
    /// path going through a NON-DIRECTORY, the file being a DIRECTORY);
    /// the texts are the `std::io` kind and the OS's OWN message. The
    /// daemon that wrote it is NOT known to be gone — process-id liveness
    /// is never the test (`architecture.md`, "Daemon transport and
    /// discovery") and this module never
    /// inspects a pid — so NOTHING here may start a SECOND daemon.
    Unreadable(std::io::ErrorKind, String),
    /// The text was READ but `proto`'s parser refused it (a missing or
    /// malformed VALUE, an unknown key, a repeated key): the issues are the
    /// `LockIssue`s `proto::handshake::parse_lock` answers with, and the
    /// optional partial record is what the GOOD lines carried — `transport.rs`
    /// handshakes through it when it holds a wellformed nonce, and otherwise
    /// takes the SPAWN path of a stale lock.
    Malformed(Option<LockRecord>, Vec<LockIssue>),
}

pub fn read_lock(data_dir: &std::path::Path) -> LockReading {
    match std::fs::read_to_string(&lock_path(data_dir)) {
        Err(reason) => {
            if reason.kind() == std::io::ErrorKind::NotFound {
                return LockReading::Absent;
            }
            let message = format!("{reason}", reason = reason);
            return LockReading::Unreadable(reason.kind(), message);
        }
        Ok(text) => match parse_lock(&text) {
            (None, issues) => {
                return LockReading::Malformed(None, issues);
            }
            (Some(record), issues) => {
                if issues.len() == 0 {
                    return LockReading::Read(record);
                }
                return LockReading::Malformed(Some(record), issues);
            }
        },
    }
}

/// Write the lock file, atomically through plan 2.5's helper of `fs_atomic.rs`
/// (temporary file plus rename), with the text of `proto`'s lock writer.
pub fn write_lock(
    data_dir: &std::path::Path,
    record: &LockRecord,
) -> Result<fs_atomic::BackupOutcome, fs_atomic::WriteError> {
    return fs_atomic::write_atomic(&lock_path(data_dir), &render_lock(record));
}

/// What removing the lock file came down to.
///
/// The DAEMON takes this path on exit (`core-protocol.md`, "Shutdown", and
/// `data-files.md` ("`state/`")); an interface that REUSED a running daemon
/// never does (`architecture.md`, "Interface start-up (connect or spawn)"),
/// which is why nothing on the interface side of this
/// module removes a lock. `std::fs::remove_file` is used directly because
/// plan 2.5's `fs_atomic.rs` has no removal helper.
#[derive(Debug, Eq, PartialEq)]
pub enum Removal {
    Removed,
    WasAbsent,
    Failed(std::io::ErrorKind, String),
}

pub fn remove_lock(data_dir: &std::path::Path) -> Removal {
    match std::fs::remove_file(&lock_path(data_dir)) {
        Ok(_) => {
            return Removal::Removed;
        }
        Err(reason) => {
            if reason.kind() == std::io::ErrorKind::NotFound {
                return Removal::WasAbsent;
            }
            let message = format!("{reason}");
            return Removal::Failed(reason.kind(), message);
        }
    }
}

/// The nonce of a fresh daemon instance, minted by the DAEMON from its own
/// identity — its process id, the endpoint it was told to bind, and the path of
/// the lock file it writes (`architecture.md`, "Interface start-up (connect
/// or spawn)" puts the writing side in the
/// daemon, so the interface never has to know a nonce before the daemon exists:
/// decision 33, which dropped `proto`'s digest-to-nonce route for implying an
/// undocumented interface -> child channel).
///
/// The value is the first [`NONCE_HEX_CHARS`] lowercase hex characters of this
/// package's SHA-256 reading of the seed, i.e. the same reading `technical/id.rs`
/// uses for transaction ids; the 16-character SHAPE rule itself stays in
/// `proto::handshake::is_wellformed_nonce`, where the doc example pins it.
///
/// THE CONTRACT THIS MINT SERVES (3.6a review finding 4, stated in this
/// module's doc): whoever builds a handshake request with
/// `proto::handshake::version_request_frame` MUST validate the nonce with
/// `is_wellformed_nonce` FIRST — and a nonce THIS module minted passes that
/// check BY CONSTRUCTION, which `the_minted_nonce_has_the_shape_proto_validates`
/// pins; the sibling module's `open_session` re-checks whatever a lock file
/// handed IT before writing any frame.
pub fn mint_nonce(seed: &str) -> String {
    return id::first_chars(&id::sha256_hex(&seed), NONCE_HEX_CHARS);
}

/// The STORE IDENTITY token of a data directory (decision I5, plan 2026-12-15
/// item T12): the FULL lowercase-hex SHA-256 of the BYTES of the store
/// directory path the core works on — `std::fs::canonicalize(data_dir)` when it
/// SUCCEEDS (an existing store: the canonical path, symlinks resolved, is the
/// identity), and the ABSOLUTE path as handed to the core when it does NOT (a
/// FRESH store: there is no canonical spelling of a path that does not exist
/// yet, and a relative hand-off is made absolute against the current directory
/// of the process, which is what `--data-dir=` or the current directory of
/// `data-files.md` means for both the daemon and the interface).
///
/// This is the ONE home of the token rule: the DAEMON includes it in every
/// handshake `hello` (via `main.rs` -> `transport::serve_daemon`), and the
/// INTERFACE compares its OWN reading of the SAME rule over its own data
/// directory against the token on the answer line
/// (`transport::connect_or_spawn`/`open_session`). A SHAPE mismatch is never
/// this function's question: the token's 64-lowercase-hex shape rule lives in
/// `proto::handshake::is_wellformed_store_token`, which the tests below apply
/// to every token this function mints — and `proto` mints NO digests, so the
/// digest lives HERE (`sha2`, the same dependency `technical/id.rs` uses for
/// transaction ids), never in `proto`.
///
/// WHY it exists (the stale-lock cross-store hijack of decision I5): a
/// `state/core.lock` left by a DEAD daemon can point at an address a daemon of
/// ANOTHER STORE later takes; the nonce echo then PROVES the listener is *a*
/// phin daemon, not THIS store's, and commands would silently analyze the wrong
/// store. The token is what tells the two apart on the wire, so an interface
/// can REFUSE — never spawn — when the address holds the wrong store's daemon.
pub fn store_token(data_dir: &std::path::Path) -> String {
    use sha2::Digest;
    use sha2::Sha256;
    // The path whose BYTES are hashed. `canonicalize` folds a relative path and
    // any `.`/`..`/symlink spelling into the ONE identity of an existing
    // directory; for a path that does not exist the absolute spelling is the
    // identity, made absolute against the current directory when the hand-off
    // was relative (the same directory `data-files.md`'s default means).
    let resolved: std::path::PathBuf = match std::fs::canonicalize(data_dir) {
        Ok(canonical) => canonical,
        Err(_reason) => {
            if data_dir.is_absolute() {
                data_dir.to_path_buf()
            } else {
                match std::env::current_dir() {
                    Ok(held) => held.join(data_dir),
                    Err(_) => data_dir.to_path_buf(),
                }
            }
        }
    };
    // The path BYTES, not a string reading: a path is a byte string on this
    // platform (`std::os::unix`), and hashing the bytes is what "the path
    // BYTES" of the pinned rule means for a non-UTF-8 directory name too.
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        resolved.as_os_str().as_bytes()
    };
    let digest = Sha256::digest(bytes);
    let mut hex = String::new();
    for byte in digest.iter() {
        hex.push_str(&format!("{:02x}", byte));
    }
    return hex;
}

// ============================================================================
// Tests
// ============================================================================

/// A CWD-relative scratch directory under
/// `test-scratch-transport-cfg/<process id>/<name>`, REMOVED FIRST if left
/// behind by a FAILED run, CREATED for this run WITH A
/// BOUNDED RETRY (the race documented by the review of plan item 3.6b: a
/// SIBLING test's cleanup removes the shared scratch PARENT while this test is
/// INSIDE `create_dir_all`; AT MOST FIVE creation attempts bound the loop), and
/// REMOVED again at the end by [`cleanup_scratch`] — which also drops the
/// scratch parent of THIS MODULE ONLY (`test-scratch-transport-cfg`, NEVER the
/// the `test-scratch-fs-atomic`/`test-scratch-view` parents: this module owns its
/// OWN scratch parent), so after a test run `find . -name 'test-scratch*'`
/// reads EMPTY. Every test of this module uses a name of its OWN — `cargo test`
/// runs the tests of one binary on PARALLEL threads, so DISTINCT directories
/// (and DISTINCT FREE PORTS, see [`free_port`]) make the tests unable to collide.
///
/// THE PROCESS SEGMENT (GitHub issue #11): `cargo test` runs a test binary with
/// the PACKAGE directory as its working directory, so TWO concurrent
/// `cargo test` runs of this workspace land on the SAME
/// `test-scratch-transport-cfg/<test name>` — one run's cleanup deletes files
/// the other is still reading back. The PROCESS ID segment is what no other
/// run can name, and it sits BELOW the module's own parent, exactly as
/// `transport.rs` and `fs_atomic.rs` now do.
#[cfg(test)]
fn scratch_dir(name: String) -> std::path::PathBuf {
    let dir = scratch_root().join(name).to_path_buf();
    match std::fs::exists(&dir) {
        Ok(true) => match std::fs::remove_dir_all(&dir) {
            Err(_) => {}
            Ok(_) => {}
        },
        Ok(false) => {}
        Err(_) => {}
    }
    // The BOUNDED RETRY of the race the review of plan item 3.6b documented,
    // now with the leaf VERIFICATION after every attempt and the FAIL-LOUD the
    // cycle-2 review of GitHub issue #11 asked for — see [`create_scratch_dir`].
    create_scratch_dir(&dir);
    return dir;
}

/// The scratch ROOT of one test process: `test-scratch-transport-cfg
/// /p<process id>` — see [`scratch_dir`] for WHY the process segment exists
/// (GitHub issue #11).
#[cfg(test)]
fn scratch_root() -> std::path::PathBuf {
    return std::path::PathBuf::from("test-scratch-transport-cfg")
        .join(format!("p{}", std::process::id()));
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
#[cfg(test)]
const SCRATCH_CREATE_ATTEMPTS: u64 = 5;

/// Milliseconds [`create_scratch_dir`] waits before it retries.
#[cfg(test)]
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
#[cfg(test)]
fn sweep_dead_scratch_segments() {
    match std::fs::metadata("/proc") {
        Err(_) => return,
        Ok(_) => {}
    }
    let siblings: Vec<std::path::PathBuf> =
        match std::fs::read_dir(std::path::PathBuf::from("test-scratch-transport-cfg")) {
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
#[cfg(test)]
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
        "cannot create the transport config test scratch directory after {SCRATCH_CREATE_ATTEMPTS} attempts: {}",
        dir.display()
    );
}

#[cfg(test)]
fn cleanup_scratch(dir: &std::path::PathBuf) {
    match std::fs::remove_dir_all(dir) {
        Err(_) => {}
        Ok(_) => {}
    }
    // This run's OWN process segment of the parent, then the parent itself:
    // both EMPTY, both best effort (a sibling test of the same run is still
    // RUNNING inside the segment, so the removal is simply REFUSED).
    match std::fs::remove_dir(scratch_root()) {
        Err(_) => {}
        Ok(_) => {}
    }
    // The EMPTY parent goes too, best effort: a sibling test still RUNNING
    // keeps the directory non-empty and this removal is simply REFUSED.
    match std::fs::remove_dir(std::path::PathBuf::from("test-scratch-transport-cfg")) {
        Err(_) => {}
        Ok(_) => {}
    }
}

/// A port NO listener holds — the SAME probe route as `free_port` of
/// `transport.rs` (see its module for the toolchain facts: no port
/// accessor on a bound listener). The BASES of THIS module (401xx) never
/// touch the documented default 47623 (planning decision 7) NOR the bases
/// of `transport.rs` (402xx and up), so the two modules' parallel test
/// threads cannot collide on ONE port.
#[cfg(test)]
fn free_port(base: i64) -> i64 {
    let mut candidate = base;
    while candidate < base + 50 {
        let short: u16 = candidate.try_into().unwrap_or(0);
        match std::net::TcpListener::bind(("127.0.0.1", short)) {
            Err(_) => {}
            Ok(_) => {
                return candidate;
            }
        }
        candidate += 1;
    }
    return base;
}

#[test]
fn the_minted_nonce_has_the_shape_proto_validates() {
    // The TWO halves of the nonce decision (33/37): core MINTS via its own
    // `id::sha256_hex`, proto VALIDATES the 16-lowercase-hex-char SHAPE —
    // this pins the two together, AND pins the mint to the SAME reading
    // `technical/id.rs` uses for transaction ids: the first
    // [`NONCE_HEX_CHARS`] characters of `id::sha256_hex(seed)`, which is
    // what makes the handshake-request contract of the module doc
    // (`is_wellformed_nonce` BEFORE `version_request_frame`) satisfiable
    // BY CONSTRUCTION for every nonce this module minted.
    let seed = "the seed of this test".to_string();
    let minted = mint_nonce(&seed);
    assert!(minted.len() == NONCE_HEX_CHARS);
    assert!(proto::handshake::is_wellformed_nonce(&minted));
    let hex = id::sha256_hex(&seed);
    assert!(minted == id::first_chars(&hex, NONCE_HEX_CHARS));
    // LOWERCASE HEX: the same digit range `is_wellformed_nonce` fixes (the
    // gap between `9` and `a` holds no hex digit).
    for character in minted.chars() {
        assert!(character >= '0' && character <= '9' || character >= 'a' && character <= 'f');
    }
}

#[test]
fn the_minted_nonce_is_stable_for_a_seed_and_different_across_seeds() {
    // The mint is a function of the seed ONLY: the daemon identity
    // `transport.rs`'s `daemon_nonce_seed` builds (pid, endpoint, lock path)
    // mints ONE nonce — stable — and DISTINCT identities mint DISTINCT
    // ones, which is what `core-protocol.md` ("Lock file and discovery": the
    // nonce identifies the daemon instance; "Handshake": a nonce that does not
    // echo means the listener is not our daemon) needs across two daemon
    // generations. BOTH keep
    // `proto`'s shape.
    let a = mint_nonce(&"1234:127.0.0.1:40101:/tmp/x/state/core.lock".to_string());
    let b = mint_nonce(&"1234:127.0.0.1:40101:/tmp/x/state/core.lock".to_string());
    let c = mint_nonce(&"1235:127.0.0.1:40101:/tmp/x/state/core.lock".to_string());
    assert!(a == b);
    assert!(a != c);
    assert!(proto::handshake::is_wellformed_nonce(&a));
    assert!(proto::handshake::is_wellformed_nonce(&c));
}

#[test]
fn the_store_token_is_the_full_lowercase_hex_sha256_of_the_store_path_bytes() {
    // Decision I5 (plan 2026-12-15 item T12), THREE halves of the rule pinned
    // TOGETHER: (1) the VALUE is the FULL lowercase-hex SHA-256 of the path
    // BYTES — the recomputation below reads the SAME bytes the function hashes
    // (`canonicalize` of a SCRATCH directory that EXISTS) and keeps the full
    // 64 characters, NOT the 10-char cut `id::base_id` takes or the 16-char
    // cut `mint_nonce` takes; (2) the SHAPE is what `proto` validates
    // (`proto::handshake::is_wellformed_store_token`, the 64-lowercase-hex
    // rule of `core-protocol.md` "Handshake" — `proto` mints no digest, so the
    // digest lives HERE and the shape test lives THERE, pinned together HERE);
    // (3) `canonicalize` makes the identity ONE: the scratch directory and a
    // DIFFERENT spelling of the SAME directory (`.` spliced in, which
    // `canonicalize` folds away) share ONE token, while two DISTINCT
    // directories never do — the cross-store refusal the token drives
    // (`transport::connect_or_spawn`) turns on exactly that difference.
    let left = scratch_dir("the_store_token_two_halves_left".to_string());
    let right = scratch_dir("the_store_token_two_halves_right".to_string());
    let token = store_token(&left);
    assert!(token.len() == proto::handshake::STORE_TOKEN_HEX_CHARS);
    assert!(proto::handshake::is_wellformed_store_token(&token));
    // (1) the RECOMPUTED digest of the CANONICAL path's bytes.
    let canonical = match std::fs::canonicalize(&left) {
        Err(_) => {
            assert!(false);
            return;
        }
        Ok(held) => held,
    };
    let expected = {
        use std::os::unix::ffi::OsStrExt;
        let digest = <sha2::Sha256 as sha2::Digest>::digest(canonical.as_os_str().as_bytes());
        let mut hex = String::new();
        for byte in digest.iter() {
            hex.push_str(&format!("{:02x}", byte));
        }
        hex
    };
    assert!(token == expected);
    // (3) ONE identity for ONE directory, however it is spelled.
    assert!(store_token(&left.join(".").join(".")) == token);
    assert!(store_token(&canonical) == token);
    // ... and DISTINCT identities for DISTINCT directories: the cross-store
    // case of the I5 refusal.
    assert!(store_token(&right) != token);
    assert!(proto::handshake::is_wellformed_store_token(&store_token(
        &right
    )));
    cleanup_scratch(&left);
    cleanup_scratch(&right);
}

#[test]
fn the_store_token_of_a_fresh_store_is_the_absolute_path_as_handed() {
    // The `canonicalize` FALLBACK half of the rule: a store that does NOT
    // exist yet (the fresh-spawn case of `connect_or_spawn`) has no canonical
    // spelling, so the identity is the ABSOLUTE path as handed to the core —
    // a CWD-relative hand-off made absolute against the current directory.
    // Both spellings of the SAME not-yet-existing path hash to ONE token, and
    // the token still passes `proto`'s shape rule.
    let relative = std::path::PathBuf::from("test-scratch-transport-cfg")
        .join(format!("p{}", std::process::id()))
        .join("store_token_fresh_never_exists")
        .to_path_buf();
    // NOT created — `canonicalize` MUST fail over it (the fallback under test).
    match std::fs::metadata(&relative) {
        Ok(_) => {
            assert!(false);
            return;
        }
        Err(_) => {}
    }
    let base = match std::env::current_dir() {
        Err(_) => {
            assert!(false);
            return;
        }
        Ok(held) => held,
    };
    let absolute = base.join(&relative);
    let token = store_token(&relative);
    assert!(proto::handshake::is_wellformed_store_token(&token));
    assert!(token == store_token(&absolute));
    // A DIFFERENT fresh path never shares it.
    assert!(token != store_token(&absolute.join("deeper")));
}

#[test]
fn the_configuration_names_the_endpoint_and_a_core_port_key_overrides_it() {
    // `core-protocol.md` ("Transport", the address row) names ONE address while
    // the key list of `data-files.md` ("Configuration (TOML)") names TWO
    // keys: `core.address` carries `host:port` (the spelling of
    // the lock file, `core-protocol.md`'s "Lock file and discovery"), and `core.port`
    // then OVERRIDES
    // the port inside it — the RECORDED precedence decision of this module.
    // The FIRST assertion is the cycle 3 production bug pinned: the port
    // PARSED OUT of `core.address` is APPLIED, not dropped on the floor
    // while the endpoint falls back to the documented 47623.
    let dir = scratch_dir(
        "the_configuration_names_the_endpoint_and_a_core_port_key_overrides_it".to_string(),
    );
    let port = free_port(40101);
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        format!("core.address = \"127.0.0.1:{at}\"\n", at = port.to_string()),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match endpoint_from_config(&dir) {
        (Some(endpoint), issues) => {
            assert!(issues.len() == 0);
            assert!(endpoint.port == port);
            assert!(endpoint.host == DEFAULT_ADDRESS);
        }
        (None, issues) => {
            for held in issues {
                match held {
                    ConfigIssue::NotTOML(text) => {
                        assert!(text.len() > 0);
                    }
                    _ => {}
                }
            }
            assert!(false);
        }
    }
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        format!(
            "core.address = \"127.0.0.1:{at}\"\ncore.port = {other}\n",
            at = port.to_string(),
            other = (port + 1).to_string()
        ),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match endpoint_from_config(&dir) {
        (Some(endpoint), issues) => {
            assert!(issues.len() == 0);
            assert!(endpoint.port == port + 1);
        }
        (None, _) => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn a_configuration_that_is_not_toml_refuses_the_endpoint_rather_than_defaulting() {
    // A file that IS THERE and CANNOT BE PARSED must not read as absent and
    // fall back to the documented default (`ConfigIssue`'s own doc): the
    // endpoint comes back [`None`] with `basic_toml`'s typed complaint.
    let dir = scratch_dir(
        "a_configuration_that_is_not_toml_refuses_the_endpoint_rather_than_defaulting".to_string(),
    );
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "core.address = [\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let held = endpoint_from_config(&dir);
    assert!(held.0 == None);
    assert!(held.1.len() > 0);
    match &held.1[0] {
        ConfigIssue::NotTOML(text) => {
            assert!(text.len() > 0);
        }
        _ => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn the_not_toml_text_carries_the_parser_message_alone() {
    // The PRODUCER's OWN text, pinned here (the renderer-side pins of the four
    // refusal sites repeat the SAME string): a `phin.toml` of `bareword` yields
    // exactly [`ConfigIssue::NotTOML`] carrying `basic_toml`'s own message —
    // ONE location, the parser's own 1-based one, and NOTHING appended. The
    // 0-based `line_col()` pair the producers used to destructure would add a
    // SECOND, contradicting location (`... at line 1 column 9 at line 0 column
    // 8`) and fail this pin, which is the whole point: the user must not be
    // shown the same defect at two disagreeing places. ALL FOUR resolvers are
    // asked, because all FOUR build this complaint.
    let expected = "expected an equals, found a newline at line 1 column 9".to_string();
    let dir = scratch_dir("the_not_toml_text_carries_the_parser_message_alone".to_string());
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "bareword\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let mut readings = Vec::<Vec<ConfigIssue>>::new();
    readings.push(endpoint_from_config(&dir).1);
    readings.push(idle_timeout_or_default(&dir).1);
    readings.push(plugins_from_config(&dir).1);
    readings.push(analysis_plugins_from_config(&dir).1);
    for issues in readings {
        assert!(issues.len() == 1);
        match &issues[0] {
            ConfigIssue::NotTOML(text) => {
                assert!(
                    text == &expected,
                    "the carried text is the parser's own message, ONE 1-based location: {text}"
                );
            }
            other => {
                assert!(
                    false,
                    "the complaint must be the typed NotTOML one: {other:?}"
                );
            }
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn only_an_absent_configuration_defaults_and_an_unreadable_one_is_a_typed_complaint() {
    // The two READINGS of a missing/unreadable file: ABSENT -> the
    // documented default of `core-protocol.md` ("Transport") with NO complaint;
    // PRESENT but NOT READABLE -> [`ConfigIssue::NotReadable`] carrying the
    // OS's OWN message (that variant's doc, which this build now PRODUCES)
    // and NEVER a guessed endpoint. The unreadable form used here is a
    // `phin.toml` that is a DIRECTORY: `read_to_string` then fails with an
    // OS error that is not `NotFound`.
    let dir = scratch_dir(
        "only_an_absent_configuration_defaults_and_an_unreadable_one_is_a_typed_complaint"
            .to_string(),
    );
    match endpoint_from_config(&dir) {
        (Some(endpoint), issues) => {
            assert!(issues.len() == 0);
            assert!(endpoint.host == DEFAULT_ADDRESS);
            assert!(endpoint.port == DEFAULT_PORT);
        }
        (None, _) => {
            assert!(false);
        }
    }
    match std::fs::create_dir(&dir.join(CONFIG_FILE_NAME.to_string())) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let held = endpoint_from_config(&dir);
    assert!(held.0 == None);
    assert!(held.1.len() == 1);
    match &held.1[0] {
        ConfigIssue::NotReadable(text) => {
            assert!(text.len() > 0);
        }
        _ => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn a_configuration_key_holding_the_wrong_type_is_a_typed_issue_never_a_default() {
    // `ConfigIssue.WrongType`'s rule: a key PRESENT with the wrong type
    // must not read as absent. `core.address = 42` (an INTEGER where TEXT
    // is named) and `core.port = "47623"` (TEXT where an INTEGER is named)
    // both refuse the endpoint with the KEY NAMED, never a default.
    let dir = scratch_dir(
        "a_configuration_key_holding_the_wrong_type_is_a_typed_issue_never_a_default".to_string(),
    );
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "core.address = 42\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let held = endpoint_from_config(&dir);
    assert!(held.0 == None);
    assert!(held.1.len() == 1);
    match &held.1[0] {
        ConfigIssue::WrongType(text) => {
            assert!(text == &ADDRESS_KEY.to_string());
        }
        _ => {
            assert!(false);
        }
    }
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "core.port = \"47623\"\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let held2 = endpoint_from_config(&dir);
    assert!(held2.0 == None);
    assert!(held2.1.len() == 1);
    match &held2.1[0] {
        ConfigIssue::WrongType(text) => {
            assert!(text == &PORT_KEY.to_string());
        }
        _ => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn the_lock_file_lands_at_state_core_lock_in_the_data_dir_and_round_trips_through_the_atomic_writer()
 {
    // `data-files.md` ("`state/`"): `state/core.lock` INSIDE the data
    // directory —
    // [`lock_path`]'s composition IS the assertion — and EVERY write goes
    // through plan 2.5's [`fs_atomic::write_atomic`] (temporary file plus
    // rename): a SECOND write's text round-trips through [`read_lock`],
    // the outcome says [`fs_atomic::BackupOutcome::PreviousKept`], and the
    // PREVIOUS text sits at the `<lock>.bak` sibling `fs_atomic` promises
    // — which is what PROVES the route was the atomic writer, not
    // `std::fs::write`.
    let dir = scratch_dir("the_lock_file_lands_at_state_core_lock_in_the_data_dir_and_round_trips_through_the_atomic_writer".to_string());
    let port = free_port(40151);
    let record = LockRecord {
        address: endpoint_text(DEFAULT_ADDRESS.to_string(), port),
        nonce: "6f2c1a48e0b7d9c3".to_string(),
    };
    match write_lock(&dir, &record) {
        Err(_) => {
            assert!(false);
        }
        Ok(outcome) => {
            assert!(outcome == fs_atomic::BackupOutcome::NothingToKeep);
        }
    }
    let expected = dir
        .join(STATE_DIR_NAME.to_string())
        .join(LOCK_FILE_NAME.to_string())
        .to_path_buf();
    assert!(lock_path(&dir) == expected);
    match std::fs::exists(&expected) {
        Ok(true) => {}
        _ => {
            assert!(false);
        }
    }
    // The RAW TEXT of the file is `proto`'s rendering of the record:
    match std::fs::read_to_string(&expected) {
        Err(_) => {
            assert!(false);
        }
        Ok(text) => {
            assert!(text == render_lock(&record));
        }
    }
    // And [`read_lock`] hands the SAME record back:
    match read_lock(&dir) {
        LockReading::Read(held) => {
            assert!(held.address == record.address);
            assert!(held.nonce == record.nonce);
        }
        _ => {
            assert!(false);
        }
    }
    // The SECOND write of a fresh nonce keeps the PREVIOUS text as the
    // `.bak` sibling and the file NOW holds the NEW text:
    let fresh = LockRecord {
        address: record.address.to_string(),
        nonce: "bbbbbbbbbbbbbbbb".to_string(),
    };
    match write_lock(&dir, &fresh) {
        Err(_) => {
            assert!(false);
        }
        Ok(outcome) => {
            assert!(outcome == fs_atomic::BackupOutcome::PreviousKept);
        }
    }
    match read_lock(&dir) {
        LockReading::Read(now) => {
            assert!(now.nonce == fresh.nonce);
        }
        _ => {
            assert!(false);
        }
    }
    let bak = std::path::PathBuf::from(lock_path(&dir).display().to_string() + ".bak");
    match std::fs::exists(&bak) {
        Ok(true) => {}
        _ => {
            assert!(false);
        }
    }
    match std::fs::read_to_string(&bak) {
        Err(_) => {
            assert!(false);
        }
        Ok(text) => {
            assert!(text == render_lock(&record));
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn lock_removal_reports_absent_then_present_then_failed() {
    // [`Removal`]'s three readings IN ONE test. ABSENT -> [`WasAbsent`]
    // (`NotFound` IS how absent reads, and an interface REUSING a daemon
    // never removes anything — see the enum's doc). PRESENT ->
    // [`Removed`] and the file is GONE. FAILED -> the OS's kind AND text:
    // here `<data dir>/state` is a FILE, so `state/core.lock` is a path
    // through a NON-DIRECTORY and the OS refuses with
    // `NotADirectory` — NOT `NotFound`, which is exactly why the reading
    // is `Failed` and never a false "was absent".
    let dir = scratch_dir("lock_removal_reports_absent_then_present_then_failed".to_string());
    match remove_lock(&dir) {
        Removal::WasAbsent => {}
        _ => {
            assert!(false);
        }
    }
    let record = LockRecord {
        address: endpoint_text(DEFAULT_ADDRESS.to_string(), 40161),
        nonce: "6f2c1a48e0b7d9c3".to_string(),
    };
    match write_lock(&dir, &record) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match remove_lock(&dir) {
        Removal::Removed => {}
        _ => {
            assert!(false);
        }
    }
    assert!(remove_lock(&dir) == Removal::WasAbsent);
    // The `state` DIRECTORY the writer created is still THERE (empty):
    // replacing it with a FILE makes `state/core.lock` a path THROUGH a
    // NON-DIRECTORY, which the OS refuses with `NotADirectory`:
    match std::fs::remove_dir(&dir.join(STATE_DIR_NAME.to_string())) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match std::fs::write(
        &dir.join(STATE_DIR_NAME.to_string()),
        "not a directory".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match remove_lock(&dir) {
        Removal::Failed(kind, text) => {
            assert!(kind == std::io::ErrorKind::NotADirectory);
            assert!(text.len() > 0);
        }
        _ => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn a_core_table_configuration_names_the_same_endpoint_as_the_dotted_key_and_a_non_default_host_is_applied()
 {
    // TWO FINDINGS OF THE REVIEW OF PLAN ITEM 3.6b PINNED AT ONCE:
    // * the `[core]` TABLE spelling of the configuration had NO test at
    //   all (`grep -rn '"\[core\]' core/` was EMPTY then) although the
    //   sibling gate must accept whatever spelling the USER's config file
    //   uses — `basic_toml` folds BOTH the DOTTED `core.address` of
    //   `data-files.md` ("Configuration (TOML)") AND the `[core]` TABLE with
    //   `address`/`port`
    //   INTO the SAME nested table, and this pins ONE lookup path serves
    //   BOTH spellings, TABLE + `port` override included;
    // * the configured HOST was UNPINNED: every config test of 3.6b wrote
    //   `127.0.0.1`, EQUAL to the DEFAULT, so the mutant "discard the
    //   parsed host, ALWAYS DEFAULT_ADDRESS" SURVIVED all 166 tests. The
    //   HOST here is `localhost` (which resolves to the loopback address
    //   the CARRIER rule of `core-protocol.md` ("Transport") demands WHEN this
    //   endpoint is later bound, but NOTHING binds it in this test — the endpoint's
    //   host text IS the assertion), and the DOTTED spelling asserts the
    //   host too, so a dropped host now fails HERE.
    let dir = scratch_dir("a_core_table_configuration_names_the_same_endpoint_as_the_dotted_key_and_a_non_default_host_is_APPLIED".to_string());
    let port = free_port(40121);
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        format!(
            "[core]\naddress = \"localhost:{at}\"\n",
            at = port.to_string()
        ),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match endpoint_from_config(&dir) {
        (Some(endpoint), issues) => {
            assert!(issues.len() == 0);
            assert!(endpoint.host == "localhost".to_string());
            assert!(endpoint.port == port);
        }
        (None, issues) => {
            for held in issues {
                match held {
                    ConfigIssue::NotTOML(text) => {
                        assert!(text.len() > 0);
                    }
                    _ => {}
                }
            }
            assert!(false);
        }
    }
    // THE TABLE + explicit `port` OVERRIDE (the recorded precedence):
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        format!(
            "[core]\naddress = \"localhost:{at}\"\nport = {other}\n",
            at = port.to_string(),
            other = (port + 1).to_string()
        ),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match endpoint_from_config(&dir) {
        (Some(endpoint), issues) => {
            assert!(issues.len() == 0);
            assert!(endpoint.port == port + 1);
            assert!(endpoint.host == "localhost".to_string());
        }
        (None, _) => {
            assert!(false);
        }
    }
    // THE DOTTED spelling, NON-DEFAULT HOST too — SAME nested table,
    // SAME result, which is what "ONE lookup path serves both spellings"
    // means observable:
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        format!("core.address = \"localhost:{at}\"\n", at = port.to_string()),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match endpoint_from_config(&dir) {
        (Some(endpoint), issues) => {
            assert!(issues.len() == 0);
            assert!(endpoint.host == "localhost".to_string());
            assert!(endpoint.port == port);
        }
        (None, _) => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn no_classifier_section_yields_model_none_and_default_threshold() {
    // D17 AND D18'S ABSENT EDGE TOGETHER: NO `classifier` key at all means the
    // decision model is OFF and the gate is the DEFAULT `0.4`. BOTH spellings
    // of "absent" sit here: the configuration file ENTIRELY absent (the ONLY io
    // error that defaults — `NotFound`, the mirror of [`idle_timeout_or_default`]
    // that an UNREADABLE file is a complaint, NEVER a silent default) and a file
    // that carries NO classifier section.
    let dir =
        scratch_dir("no_classifier_section_yields_model_none_and_default_threshold".to_string());
    match classifier_or_default(&dir) {
        (config, issues) => {
            assert!(issues.len() == 0);
            assert!(config.model == None);
            assert!(config.threshold == DEFAULT_THRESHOLD);
            assert!(config.threshold == 0.4);
        }
    }
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "[core]\nport = 47623\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match classifier_or_default(&dir) {
        (config, issues) => {
            assert!(issues.len() == 0);
            assert!(config.model == None);
            assert!(config.threshold == DEFAULT_THRESHOLD);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn the_classifier_table_spelling_resolves_exactly_like_the_dotted_spelling() {
    // THE `core`-table PIN of this module, APPLIED to the CLASSIFIER keys: a
    // file spelling the keys as a `[classifier]` TABLE and a file spelling the
    // DOTTED `classifier.model`/`classifier.threshold` of `data-files.md`
    // ("Configuration (TOML)") fold into the SAME nested table through
    // `basic_toml`, so ONE lookup path serves BOTH spellings — pinned by
    // resolving the two files and comparing the results WHOLE.
    let dir = scratch_dir(
        "the_classifier_table_spelling_resolves_exactly_like_the_dotted_spelling".to_string(),
    );
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "[classifier]\nmodel = \"m-abc\"\nthreshold = 0.75\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let from_table = match classifier_or_default(&dir) {
        (config, issues) => {
            assert!(issues.len() == 0);
            config
        }
    };
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "classifier.model = \"m-abc\"\nclassifier.threshold = 0.75\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let from_dotted = match classifier_or_default(&dir) {
        (config, issues) => {
            assert!(issues.len() == 0);
            config
        }
    };
    assert!(from_table == from_dotted);
    assert!(from_table.model == Some("m-abc".to_string()));
    assert!(from_table.threshold == 0.75);
    cleanup_scratch(&dir);
}

#[test]
fn a_non_string_model_is_refused() {
    // A `model` key PRESENT with the wrong JSON type must NEVER read as absent:
    // the complaint is the `WrongType` naming the KEY, the DOTTED name
    // (`classifier.model`) like every other key complaint, and the model reads
    // OFF (D17). The EMPTY-STRING edge sits with it: an empty model id names NO
    // model, reads as ABSENT — off — with NO complaint of its own. And the
    // `classifier` SECTION that is not a table keeps the `core` section's rule:
    // `WrongType` naming the SECTION.
    let dir = scratch_dir("a_non_string_model_is_refused".to_string());
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "[classifier]\nmodel = 42\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match classifier_or_default(&dir) {
        (config, issues) => {
            assert!(
                issues == [ConfigIssue::WrongType(CLASSIFIER_KEY.to_string())],
                "the wrong-typed model key is refused as the key-naming WrongType: {issues:?}"
            );
            assert!(config.model == None);
        }
    }
    // THE EMPTY-STRING edge: off, with NO complaint.
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "[classifier]\nmodel = \"\"\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match classifier_or_default(&dir) {
        (config, issues) => {
            assert!(issues.len() == 0);
            assert!(config.model == None);
        }
    }
    // THE NON-TABLE SECTION edge:
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "classifier = 42\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match classifier_or_default(&dir) {
        (config, issues) => {
            assert!(
                issues == [ConfigIssue::WrongType(CLASSIFIER_SECTION.to_string())],
                "a non-table classifier section is refused naming the SECTION: {issues:?}"
            );
            assert!(config.model == None);
            assert!(config.threshold == DEFAULT_THRESHOLD);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn threshold_out_of_range_is_refused_and_default_applies() {
    // D18'S RANGE RULE `(0.0, 1.0]` PINNED AT ITS EDGES: `0.0`, `1.5` and a
    // NEGATIVE threshold are refused as [`ConfigIssue::ThresholdOutOfRange`]
    // carrying THE REFUSED VALUE ITSELF, and the threshold stays at the
    // DEFAULT `0.4` (the complaint WARNS, it never refuses the run — the
    // rules-only mode stays). `1.0` IS VALID — perfect scores only — in BOTH
    // the FLOAT spelling and the INTEGER spelling that [`real_of`] reads as
    // `1.0`. A TEXT threshold is a TYPE refusal, `WrongType` naming the KEY,
    // NEVER this range variant.
    let dir = scratch_dir("threshold_out_of_range_is_refused_and_default_applies".to_string());
    for refused in [0.0, 1.5, -0.25] {
        match std::fs::write(
            &dir.join(CONFIG_FILE_NAME.to_string()),
            format!(
                "[classifier]\nthreshold = {refused}\n",
                refused = refused.to_string()
            ),
        ) {
            Err(_) => {
                assert!(false);
            }
            Ok(_) => {}
        }
        match classifier_or_default(&dir) {
            (config, issues) => {
                assert!(
                    issues == [ConfigIssue::ThresholdOutOfRange(refused)],
                    "the refused threshold [{refused}] is carried WHOLE by the typed range complaint: {issues:?}"
                );
                assert!(config.threshold == DEFAULT_THRESHOLD);
                assert!(config.threshold == 0.4);
                assert!(config.model == None);
            }
        }
    }
    // `1.0` INCLUDED — float spelling AND integer spelling.
    for spelling in ["1.0", "1"] {
        match std::fs::write(
            &dir.join(CONFIG_FILE_NAME.to_string()),
            format!(
                "[classifier]\nthreshold = {spelling}\n",
                spelling = spelling
            ),
        ) {
            Err(_) => {
                assert!(false);
            }
            Ok(_) => {}
        }
        match classifier_or_default(&dir) {
            (config, issues) => {
                assert!(issues.len() == 0);
                assert!(config.threshold == 1.0);
            }
        }
    }
    // A TEXT threshold: the TYPE refusal, not the range one.
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "[classifier]\nthreshold = \"0.4\"\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match classifier_or_default(&dir) {
        (config, issues) => {
            assert!(
                issues == [ConfigIssue::WrongType(THRESHOLD_KEY.to_string())],
                "a TEXT threshold is refused as the key-naming WrongType: {issues:?}"
            );
            assert!(config.threshold == DEFAULT_THRESHOLD);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn an_unbindable_configuration_port_is_the_typed_port_issue_carrying_the_port_not_a_wrong_type() {
    // THE FINDING OF THE REVIEW OF PLAN ITEM 3.6b: port-RANGE refusals were
    // mapped to `ConfigIssue::WrongType`, BYPASSING the purpose-built
    // `ConfigIssue::PortOutOfRange(i64)` variant that `core/src/main.rs`
    // ALREADY renders ("the configured port {value} cannot be bound").
    // BOTH spellings of an unbindable port — the port INSIDE `core.address`
    // and the KEY `core.port` — come back as `PortOutOfRange` carrying
    // THE PORT ITSELF; the wrong-TYPE reading keeps naming the KEY
    // (asserted below on the OTHER edge, a non-numeric port text).
    let dir = scratch_dir("an_unbindable_configuration_port_is_the_typed_port_issue_carrying_the_port_not_a_wrong_type".to_string());
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "core.address = \"127.0.0.1:70000\"\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match endpoint_from_config(&dir) {
        (Some(_), _) => {
            assert!(false);
        }
        (None, issues) => {
            assert!(issues.len() == 1);
            match &issues[0] {
                ConfigIssue::PortOutOfRange(value) => {
                    assert!(*value == 70_000);
                }
                _ => {
                    assert!(false);
                }
            }
        }
    }
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "core.port = 99999\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match endpoint_from_config(&dir) {
        (Some(_), _) => {
            assert!(false);
        }
        (None, issues) => {
            assert!(issues.len() == 1);
            match &issues[0] {
                ConfigIssue::PortOutOfRange(value) => {
                    assert!(*value == 99_999);
                }
                _ => {
                    assert!(false);
                }
            }
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn the_lock_reading_is_typed_absent_unreadable_or_malformed_and_never_a_bare_none() {
    // THE FINDING OF THE REVIEW OF PLAN ITEM 3.6b: `read_lock` SWALLOWED
    // EVERY read failure into `(None, [])`, so an EXISTING-but-UNREADABLE
    // lock read as ABSENT — and per `architecture.md` ("Interface start-up
    // (connect or spawn)") ABSENT means
    // "start a daemon", while the same section says "If a lock file exists,
    // the interface connects and sends the handshake" and names the
    // UNREADABLE case outright: an unreadable lock is neither an absent one
    // nor a failed handshake, and it starts no daemon.
    // The THREE readings are DISTINCT here: a FRESH dir is [`LockReading::Absent`]
    // (ONLY `NotFound` reads that way); a `core.lock` that is a DIRECTORY
    // (`std::io`'s `IsADirectory`, the file EXISTS) is
    // [`LockReading::Unreadable`] carrying the kind AND the OS's OWN message
    // — NEVER Absent; readable-but-REFUSED text is
    // [`LockReading::Malformed`], and a refusal that still carried the
    // NONCE keeps the PARTIAL record (the sibling gate handshakes through
    // it), while a missing value holds NO record at all.
    let dir = scratch_dir(
        "the_lock_reading_is_typed_absent_unreadable_or_malformed_and_never_a_bare_none"
            .to_string(),
    );
    match read_lock(&dir) {
        LockReading::Absent => {}
        _ => {
            assert!(false);
        }
    }
    // The file EXISTS and CANNOT BE READ: `state/core.lock` as a DIRECTORY.
    match std::fs::create_dir(&dir.join(STATE_DIR_NAME.to_string())) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match std::fs::create_dir(
        &dir.join(STATE_DIR_NAME.to_string())
            .join(LOCK_FILE_NAME.to_string()),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match read_lock(&dir) {
        LockReading::Unreadable(kind, text) => {
            assert!(kind == std::io::ErrorKind::IsADirectory);
            assert!(text.len() > 0);
        }
        LockReading::Absent => {
            // THE EXACT BUG the finding recorded: the UNREADABLE lock read
            // as ABSENT. It must not happen NOW.
            assert!(false);
        }
        _ => {
            assert!(false);
        }
    }
    // GONE again for the MALFORMED rounds:
    match std::fs::remove_dir(
        &dir.join(STATE_DIR_NAME.to_string())
            .join(LOCK_FILE_NAME.to_string()),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    // A readable lock with NO nonce VALUE: refused, NO record.
    match std::fs::write(
        &dir.join(STATE_DIR_NAME.to_string())
            .join(LOCK_FILE_NAME.to_string()),
        "address=127.0.0.1:47623\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match read_lock(&dir) {
        LockReading::Malformed(partial, issues) => {
            assert!(issues.len() > 0);
            match partial {
                Some(_) => {
                    assert!(false);
                }
                None => {}
            }
        }
        LockReading::Read(_) => {
            assert!(false);
        }
        _ => {
            assert!(false);
        }
    }
    // A readable lock whose NONCE is fine but which carries an UNKNOWN KEY:
    // REFUSED WITH A PARTIAL RECORD — the sibling gate HANDSHAKES through
    // that nonce (`architecture.md`, "Interface start-up (connect or
    // spawn)": a lock EXISTS, so CONNECT).
    match std::fs::write(
        &dir.join(STATE_DIR_NAME.to_string())
            .join(LOCK_FILE_NAME.to_string()),
        "address=127.0.0.1:47623\nnonce=6f2c1a48e0b7d9c3\nghost=1\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match read_lock(&dir) {
        LockReading::Malformed(partial, issues) => {
            assert!(issues.len() > 0);
            match partial {
                Some(held) => {
                    assert!(held.nonce == "6f2c1a48e0b7d9c3".to_string());
                }
                None => {
                    assert!(false);
                }
            }
        }
        LockReading::Read(_) => {
            assert!(false);
        }
        _ => {
            assert!(false);
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn plugins_from_config_missing_file() {
    // Plan item 4.4b (user decision G3): NO `phin.toml` at all is NOT a
    // complaint — the plugin-less run of `plugin-protocol.md`'s "Process
    // lifecycle" is the default, exactly like the absent endpoint defaults to
    // the documented address. Empty list, empty issue list.
    let dir = scratch_dir("plugins_from_config_missing_file".to_string());
    let held = plugins_from_config(&dir);
    assert!(held.0.len() == 0, "no file means no plugins: {:?}", held.0);
    assert!(
        held.1.len() == 0,
        "no file means no complaint: {:?}",
        held.1
    );
    cleanup_scratch(&dir);
}

#[test]
fn plugins_from_config_reads_array() {
    // `data-files.md` (plan item 4.4b): `plugins = ["./importers/bank-x"]`, an
    // ARRAY of executable path STRINGS. The strings come back EXACTLY as
    // configured (a relative one and an absolute one), because resolving them
    // against the data directory is the consumer's job (`exec_importers`).
    let dir = scratch_dir("plugins_from_config_reads_array".to_string());
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "plugins = [\"./importers/bank-x\", \"/opt/phin/importers/bank-y\"]\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let held = plugins_from_config(&dir);
    assert!(
        held.1.len() == 0,
        "a well-shaped list is clean: {:?}",
        held.1
    );
    assert!(held.0.len() == 2, "both entries survive: {:?}", held.0);
    assert!(
        held.0[0] == "./importers/bank-x".to_string(),
        "the configured text is carried verbatim: {:?}",
        held.0
    );
    assert!(
        held.0[1] == "/opt/phin/importers/bank-y".to_string(),
        "absolute paths are kept: {:?}",
        held.0
    );
    cleanup_scratch(&dir);
}

#[test]
fn plugins_from_config_non_string_entry_is_typed_issue() {
    // The `WrongType` rule for the new key: a `plugins` key PRESENT with the
    // wrong shape must NOT read as absent, and a list with a hole in it is
    // worse than no list — so the half-read list is NOT returned, only the
    // typed `ConfigIssue::PluginsNotStrings` naming the shape rule. BOTH the
    // non-array value (`plugins = 3`) and the non-string entry
    // (`plugins = [3]`) take this route.
    let dir = scratch_dir("plugins_from_config_non_string_entry_is_typed_issue".to_string());
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "plugins = 3\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let held = plugins_from_config(&dir);
    assert!(
        held.0.len() == 0,
        "a malformed list reads as NOTHING, not a default: {:?}",
        held.0
    );
    assert!(
        held.1.len() == 1,
        "exactly one typed complaint: {:?}",
        held.1
    );
    match &held.1[0] {
        ConfigIssue::PluginsNotStrings(text) => {
            assert!(text.len() > 0, "the complaint carries text: {text}");
        }
        _ => {
            assert!(
                false,
                "the complaint must be PluginsNotStrings, got {:?}",
                held.1
            );
        }
    }
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "plugins = [\"./imp\", 3]\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    let held = plugins_from_config(&dir);
    assert!(
        held.0.len() == 0,
        "the good entry is NOT handed out from a malformed list: {:?}",
        held.0
    );
    assert!(
        held.1.len() == 1,
        "exactly one typed complaint: {:?}",
        held.1
    );
    match &held.1[0] {
        ConfigIssue::PluginsNotStrings(text) => {
            assert!(text.len() > 0, "the complaint carries text: {text}");
        }
        _ => {
            assert!(
                false,
                "the complaint must be PluginsNotStrings, got {:?}",
                held.1
            );
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn plugin_program_issue_reports_a_directory_as_missing() {
    // The PINNED edge case of the issue-#2 check ([`plugin_program_issue`]):
    // a DIRECTORY named in `plugins` METADATA's fine and a mode test would
    // answer "executable" for one — the extra `is_file` condition pins the
    // complaint anyway: a directory is NOT an executable program, so it is
    // the `PluginNotFound` complaint naming the configured path, NOT
    // `PluginNotExecutable` and NEVER `None`.
    let dir = scratch_dir("plugin_program_issue_reports_a_directory_as_missing".to_string());
    match std::fs::create_dir(&dir.join("subdir")) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match plugin_program_issue("./subdir", &dir) {
        Some(ConfigIssue::PluginNotFound(configured)) => {
            assert!(
                configured == "./subdir",
                "the complaint names the CONFIGURED path, got {configured}"
            );
        }
        other => {
            assert!(
                false,
                "a directory is not an executable program, so it reads as missing, got {other:?}"
            );
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn plugin_program_path_rule_is_shared() {
    // The ONE path rule BOTH plugin kinds share — moved here from
    // `importer_host` by the fix of issue #2 with behaviour IDENTICAL: a
    // RELATIVE entry resolves against the DATA DIRECTORY
    // (`data-files.md`, "Configuration (TOML)"), an ABSOLUTE one is kept as
    // given. And [`plugin_program_issue`] checks EXACTLY this path — it never
    // re-joins
    // an absolute entry under the data directory.
    let dir = scratch_dir("plugin_program_path_rule_is_shared".to_string());
    assert!(
        plugin_program_path("./x", &dir) == dir.join("./x").to_string_lossy().to_string(),
        "a RELATIVE entry resolves against the data directory"
    );
    match plugin_program_issue("./x", &dir) {
        Some(ConfigIssue::PluginNotFound(configured)) => {
            assert!(
                configured == "./x",
                "the missing relative entry complains with the configured text, got {configured}"
            );
        }
        other => {
            assert!(false, "a nowhere entry is PluginNotFound, got {other:?}");
        }
    }
    let absolute = "/opt/phin/plugin-x".to_string();
    assert!(
        plugin_program_path(&absolute, &dir) == absolute.clone(),
        "an ABSOLUTE entry is kept as given"
    );
    match plugin_program_issue(&absolute, &dir) {
        Some(ConfigIssue::PluginNotFound(configured)) => {
            assert!(
                configured == absolute,
                "the check looked at the ABSOLUTE path as given, never a re-join under the data directory"
            );
        }
        other => {
            assert!(
                false,
                "a nowhere absolute entry is PluginNotFound, got {other:?}"
            );
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn a_core_section_that_is_not_a_table_carries_the_section_name_in_both_endpoint_resolvers() {
    // The PRODUCER-side pin no rendered sentence can cover: the `core` SECTION of
    // `phin.toml` that is NOT A TABLE pushes `ConfigIssue::WrongType` whose
    // carried text IS THE SECTION NAME `core` — the NAME of the item refused, not
    // the name of a key. BOTH resolvers that read the `core` table push it
    // (`endpoint_from_config` refuses the endpoint entirely,
    // `idle_timeout_or_default` PAIRS its default with the complaint so that
    // `transport::daemon_settings` refuses the whole setting and that paired
    // default is NEVER used).
    let dir = scratch_dir(
        "a_core_section_that_is_not_a_table_carries_the_section_name_in_both_endpoint_resolvers"
            .to_string(),
    );
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "core = 3\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match endpoint_from_config(&dir) {
        (Some(endpoint), _) => {
            assert!(
                false,
                "a refused section gives NO endpoint, got {:?}",
                endpoint
            );
        }
        (None, issues) => {
            assert!(issues.len() == 1, "exactly one typed complaint: {issues:?}");
            match &issues[0] {
                ConfigIssue::WrongType(text) => {
                    assert!(
                        text == "core",
                        "the carried text NAMES THE SECTION, not a key: {text}"
                    );
                }
                other => {
                    assert!(false, "the section refusal is WrongType, got {other:?}");
                }
            }
        }
    }
    let held = idle_timeout_or_default(&dir);
    assert!(
        held.0 == crate::technical::transport::DEFAULT_IDLE_SECONDS,
        "the DEFAULT is paired with the complaint for its caller to refuse: {}",
        held.0
    );
    assert!(
        held.1.len() == 1,
        "exactly one typed complaint: {:?}",
        held.1
    );
    match &held.1[0] {
        ConfigIssue::WrongType(text) => {
            assert!(
                text == "core",
                "the carried text NAMES THE SECTION, not a key: {text}"
            );
        }
        other => {
            assert!(false, "the section refusal is WrongType, got {other:?}");
        }
    }
    cleanup_scratch(&dir);
}

#[test]
fn a_malformed_plugin_list_complaint_names_the_key_that_faulted_in_both_plugin_resolvers() {
    // The PRODUCER-side pin of the two plugin resolvers: `PluginsNotStrings` is
    // the variant, and the text it CARRIES names WHICH of the two plugin keys of
    // `data-files.md` ("Configuration (TOML)") faulted and WHICH shape rule it
    // broke — the SHAPE rule of the LIST (not an ARRAY of path strings at all) or
    // of one ENTRY (not a STRING, index counted from ZERO). The existing tests of
    // the route pin the variant and that a text exists; this one pins the text.
    let dir = scratch_dir(
        "a_malformed_plugin_list_complaint_names_the_key_that_faulted_in_both_plugin_resolvers"
            .to_string(),
    );
    // The `plugins` key: the LIST shape refusal, then the ENTRY shape refusal.
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "plugins = 3\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match &plugins_from_config(&dir).1[0] {
        ConfigIssue::PluginsNotStrings(text) => {
            assert!(
                text == "plugins is not an array of executable path strings",
                "the complaint names the KEY and its shape rule: {text}"
            );
        }
        other => {
            assert!(
                false,
                "the list-shape refusal is PluginsNotStrings, got {other:?}"
            );
        }
    }
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "plugins = [\"./importers/bank-x\", 3]\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match &plugins_from_config(&dir).1[0] {
        ConfigIssue::PluginsNotStrings(text) => {
            assert!(
                text == "plugins entry 1 is not a string",
                "the entry complaint names the KEY and the index of the entry (counted from ZERO): {text}"
            );
        }
        other => {
            assert!(
                false,
                "the entry-shape refusal is PluginsNotStrings, got {other:?}"
            );
        }
    }
    // The `analysis_plugins` key: the SAME typed route naming ITS OWN key.
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "analysis_plugins = 3\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match &analysis_plugins_from_config(&dir).1[0] {
        ConfigIssue::PluginsNotStrings(text) => {
            assert!(
                text == "analysis_plugins is not an array of executable path strings",
                "the complaint names the KEY and its shape rule: {text}"
            );
        }
        other => {
            assert!(
                false,
                "the list-shape refusal is PluginsNotStrings, got {other:?}"
            );
        }
    }
    match std::fs::write(
        &dir.join(CONFIG_FILE_NAME.to_string()),
        "analysis_plugins = [3, \"./analysers/bank-x\"]\n".to_string(),
    ) {
        Err(_) => {
            assert!(false);
        }
        Ok(_) => {}
    }
    match &analysis_plugins_from_config(&dir).1[0] {
        ConfigIssue::PluginsNotStrings(text) => {
            assert!(
                text == "analysis_plugins entry 0 is not a string",
                "the entry complaint names the KEY and the index of the entry (counted from ZERO): {text}"
            );
        }
        other => {
            assert!(
                false,
                "the entry-shape refusal is PluginsNotStrings, got {other:?}"
            );
        }
    }
    cleanup_scratch(&dir);
}
