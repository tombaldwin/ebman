//! App-specific path helpers for ebman. The generic bits
//! (`parse_bool`) live in `tui-common::util` and are re-exported here
//! so existing `crate::util::*` call sites keep working unchanged.

use std::path::PathBuf;

pub(crate) use tui_common::util::parse_bool;

/// Atomic write (temp file + rename) with 0600 perms throughout.
///
/// Shadows `tui_common::util::write_atomic`, which creates both the
/// temp file and the target with `std::fs::write` — i.e. the umask
/// default, usually 0644. The three files this writes are
/// `config.toml`, `state.toml` and the cost cache, and the first of
/// those carries `notify_webhook` (a Slack webhook URL is a bearer
/// credential: anyone holding it can post as the integration) and
/// `accounts.*.external_id`. World-readable was the wrong posture for
/// them, and it disagreed with `open_append_secure` / `write_secure`,
/// which had already established 0600 for the cache artifacts.
///
/// The mode is set on the TEMP file rather than chmod'd after the
/// rename, because the temp holds the same secrets for the same
/// duration; a chmod afterwards leaves exactly the window this is
/// meant to close.
pub(crate) fn write_atomic(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "write_atomic: path has no file name",
        )
    })?;
    // Same temp-name scheme as the shared helper: pid + nanos, so two
    // processes writing the same target can't collide on the temp.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut tmp_name = name.to_owned();
    tmp_name.push(format!(".tmp.{}.{}", std::process::id(), nanos));
    let tmp = path.with_file_name(tmp_name);

    let write = || -> std::io::Result<()> {
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(contents.as_bytes())
    };
    if let Err(e) = write() {
        // Don't leave an orphan temp beside a possibly-intact target.
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // `mode()` applies only on create, and the rename carries the
    // temp's mode — but a pre-0.30 install's existing 0644 file that
    // we *replace* would have been fine while one we merely open
    // would not. Belt and braces, and it migrates nothing silently.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// XDG-style user config directory for ebman: `~/.config/ebman/`.
/// Falls back to the current working directory when `$HOME` is
/// unset (rare; mostly affects sandboxed test environments).
pub(crate) fn config_dir() -> PathBuf {
    // Same redirect as `cache_dir`, and for a worse reason: this one
    // holds `state.toml`, which `persist_state` rewrites wholesale.
    // `App::for_tests` sets `demo_mode: false`, and `persist_state`
    // guards only on demo mode, so every test that drives
    // `apply_rebuild`, `:cost off` or a `:alias` write reached the
    // operator's real file and replaced their selected env, sort,
    // pins, named filters and aliases with test-app defaults.
    // `persist_state`'s own comment names that hazard; only the demo
    // half of it was guarded.
    test_or_home(".config/ebman")
}

/// A per-process directory under `$TMPDIR` for tests, the real
/// `$HOME`-relative path otherwise.
pub(crate) fn test_or_home(suffix: &str) -> PathBuf {
    #[cfg(test)]
    {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "ebman-test-{}-{}",
            std::process::id(),
            suffix.replace('/', "-")
        ));
        // Created here, not left to callers: `write_secure` and
        // `write_atomic` don't `create_dir_all`, so an absent directory
        // makes them return ENOENT — and a test whose subject swallows
        // the write error then exercises the FAILURE branch while still
        // passing. Whether that happened depended on whether some
        // earlier test had created the directory first.
        let _ = std::fs::create_dir_all(&p);
        p
    }
    #[cfg(not(test))]
    {
        match std::env::var_os("HOME") {
            Some(home) => {
                let mut p = PathBuf::from(home);
                p.push(suffix);
                p
            }
            None => PathBuf::from("."),
        }
    }
}

/// XDG-style user cache directory for ebman: `~/.cache/ebman/`.
/// Used for the application log, audit log, crash reports, and the
/// cost-explorer cache. Same fallback shape as `config_dir`.
pub fn cache_dir() -> PathBuf {
    // Tests must never touch the developer's real cache. This is not
    // hypothetical: a test that exercised the cost handler's persist
    // branch wrote a fabricated $1.00 row for a non-existent env into
    // `~/.cache/ebman/cost-unknown-us-east-1.toml` with a fresh
    // timestamp — and because the cache is only stale after 24 hours,
    // the next real session would have rendered that fiction and
    // skipped the fetch that would have corrected it.
    test_or_home(".cache/ebman")
}

/// Convenience: `config_dir().join(name)`.
pub(crate) fn config_file(name: &str) -> PathBuf {
    config_dir().join(name)
}

/// Escape a string per the JSON string-escape spec. Returns the
/// escaped INNER content (no surrounding `"`) so callers can embed
/// the result inside a larger hand-rolled JSON body. Pair with
/// [`json_string`] when you want the value wrapped + escaped in
/// one call.
///
/// One canonical helper for the whole crate (lib + bin). Pre-0.16
/// there were six near-identical variants scattered across
/// `audit.rs` / `cli/mod.rs` / `lint.rs` / `app.rs` / `llm.rs`;
/// they're all routed through this now.
pub(crate) fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Escape + wrap in `"..."` for use as a complete JSON string
/// literal. Same escape semantics as [`json_escape`]; convenience
/// wrapper that adds the surrounding quotes.
pub(crate) fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    out.push_str(&json_escape(s));
    out.push('"');
    out
}

/// Redaction policy shared by the MCP `get_option_settings`/`drift`/
/// `audit_log` tools, `ebman drift`, and the TUI `:drift` overlay:
/// env-var VALUES are secrets (`aws:elasticbeanstalk:application:
/// environment` carries DB URLs, API keys); keys stay visible so
/// config shape is inspectable. `DBPassword` matches the `:rds`
/// precedent. Everything else passes through.
///
/// EB echoes every env var a second time, as one comma-joined
/// `KEY=VALUE` string in `aws:cloudformation:template:parameter`
/// `EnvironmentVariables`, so that option goes too, whole. The keys
/// stay visible in the namespace above, and a value may itself hold a
/// comma, so masking pair by pair could print a value's tail as a key.
pub(crate) fn redact_option_value(
    namespace: &str,
    name: &str,
    value: &str,
    redact: bool,
) -> String {
    if !redact {
        return value.to_string();
    }
    if namespace == "aws:elasticbeanstalk:application:environment"
        || name.eq_ignore_ascii_case("DBPassword")
        || name.eq_ignore_ascii_case("EnvironmentVariables")
    {
        return "(redacted)".to_string();
    }
    value.to_string()
}

/// Rotate a log file that has grown past `max_bytes`: `name` becomes
/// `name.1`, `name.1` becomes `name.2`, and so on, keeping `keep` old
/// files and deleting the oldest. Returns whether it rotated.
///
/// Run once at startup, before the log is opened. The log used to grow
/// without bound (and the docs said it rotated). A daily rolling
/// appender would have changed its name, which `:report-bug` reads, and
/// created each new file with the umask's permissions, where this one
/// is kept at 0600: it carries env names, ARNs and error bodies.
pub fn rotate_log(path: &std::path::Path, max_bytes: u64, keep: usize) -> std::io::Result<bool> {
    let size = match std::fs::metadata(path) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if size <= max_bytes || keep == 0 {
        return Ok(false);
    }
    let numbered = |n: usize| {
        let mut p = path.as_os_str().to_owned();
        p.push(format!(".{n}"));
        std::path::PathBuf::from(p)
    };
    // Oldest first: `name.(keep-1)` replaces `name.keep`, which is how
    // the oldest goes (a rename replaces its target on the Unix
    // platforms ebman ships for).
    for n in (1..keep).rev() {
        match std::fs::rename(numbered(n), numbered(n + 1)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    std::fs::rename(path, numbered(1))?;
    Ok(true)
}

/// Open (create-if-missing) a file for appending with 0600 perms —
/// operator-only. The cache artifacts this guards (audit.log with SSM
/// command strings, ebman.log, crash reports, explain cache) were
/// previously created with the umask default (usually 0644,
/// world-readable). Unix-only mode; other platforms get the default.
pub fn open_append_secure(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let f = opts.open(path)?;
    // `mode()` applies only on CREATE — a pre-0.27 install's existing
    // 0644 file would stay world-readable forever without this
    // migration chmod (verified live on this machine's ebman.log).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(f)
}

/// `std::fs::write` with 0600 perms on create (see
/// [`open_append_secure`]).
pub fn write_secure(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    f.write_all(contents)
}

/// A character that can make one line of text show something other
/// than what it holds: a control character, a line or paragraph
/// separator, a bidi override, embedding, isolate or mark, a zero-width
/// joiner or space, a BOM, or the TAG block (invisible by design).
///
/// The one set for both rules that use it: the MCP dialog's sanitiser
/// replaces these with U+FFFD, and a freeze reason is refused if it
/// holds one. They were two sets, and a reason with a zero-width joiner
/// passed every declare to be shown raw in the status bar.
pub(crate) fn rewrites_the_line(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}' | '\u{FEFF}'
            // U+061C ARABIC LETTER MARK is a bidi control that
            // `is_control()` does not report, and it reorders visibly.
            | '\u{061C}'
            | '\u{E0000}'..='\u{E007F}')
}

#[cfg(test)]
mod rewrites_the_line_tests {
    use super::rewrites_the_line;

    #[test]
    fn every_class_is_caught_and_ordinary_text_is_not() {
        for c in [
            '\n',
            '\t',
            '\u{7f}',
            '\u{200B}',
            '\u{200D}',
            '\u{200F}',
            '\u{202A}',
            '\u{202E}',
            '\u{2066}',
            '\u{2069}',
            '\u{2028}',
            '\u{2029}',
            '\u{FEFF}',
            '\u{061C}',
            '\u{E0000}',
            '\u{E007F}',
        ] {
            assert!(rewrites_the_line(c), "{c:?}");
        }
        for c in [
            'a',
            'é',
            ' ',
            '—',
            '…',
            '漢',
            '\u{2010}',
            '\u{2070}',
            '\u{E0080}',
        ] {
            assert!(!rewrites_the_line(c), "{c:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{json_escape, json_string, rotate_log};

    #[test]
    fn a_log_past_its_size_rotates_and_keeps_only_so_many() {
        let dir =
            std::env::temp_dir().join(format!("ebman-test-{}-log-rotation", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("ebman.log");
        let at = |n: usize| dir.join(format!("ebman.log.{n}"));
        // Small: left alone. Missing: nothing to do.
        std::fs::write(&log, "x").unwrap();
        assert!(!rotate_log(&log, 10, 3).unwrap());
        assert!(!rotate_log(&dir.join("absent.log"), 10, 3).unwrap());
        // Four rotations with three kept: the oldest goes.
        for round in 1..=4 {
            std::fs::write(&log, format!("round {round} {}", "x".repeat(20))).unwrap();
            assert!(rotate_log(&log, 10, 3).unwrap());
            assert!(!log.exists(), "the live log starts afresh");
        }
        let first_word =
            |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap()[..7].to_string();
        assert_eq!(first_word(at(1)), "round 4");
        assert_eq!(first_word(at(2)), "round 3");
        assert_eq!(first_word(at(3)), "round 2");
        assert!(!at(4).exists(), "only three kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn every_file_ebman_writes_is_operator_only() {
        // `write_atomic` came from the shared crate, where it used
        // `std::fs::write` — the umask default, usually 0644. It
        // writes `config.toml`, which carries `notify_webhook` (a
        // Slack webhook URL is a bearer credential) and
        // `accounts.*.external_id`. That also disagreed with
        // `open_append_secure` / `write_secure`, which had already
        // settled on 0600 for the cache artifacts.
        use std::os::unix::fs::PermissionsExt;
        let dir = super::cache_dir().join("perm-check");
        let _ = std::fs::create_dir_all(&dir);

        let atomic = dir.join("config.toml");
        super::write_atomic(
            &atomic,
            "notify_webhook = \"https://hooks.example/secret\"\n",
        )
        .expect("write");
        let mode = std::fs::metadata(&atomic)
            .expect("stat")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "write_atomic left {mode:o}");

        // And a rewrite of an existing world-readable file tightens it
        // rather than inheriting what was there.
        std::fs::set_permissions(&atomic, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        super::write_atomic(&atomic, "x = 1\n").expect("rewrite");
        let mode = std::fs::metadata(&atomic)
            .expect("stat")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "a rewrite left {mode:o}");

        // The siblings, so the three helpers can't drift apart.
        let appended = dir.join("audit.log");
        drop(super::open_append_secure(&appended).expect("append"));
        let mode = std::fs::metadata(&appended)
            .expect("stat")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "open_append_secure left {mode:o}");

        let written = dir.join("explain-cache.json");
        super::write_secure(&written, b"{}").expect("write_secure");
        let mode = std::fs::metadata(&written)
            .expect("stat")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "write_secure left {mode:o}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_atomic_temp_file_is_never_world_readable() {
        // The temp holds the same secrets for the same duration, so a
        // chmod after the rename leaves exactly the window it's meant
        // to close. Proven by watching the directory mid-write.
        use std::os::unix::fs::PermissionsExt;
        let dir = super::cache_dir().join("temp-perm-check");
        let _ = std::fs::create_dir_all(&dir);
        let target = dir.join("config.toml");

        // A large body so the write is still open while we look.
        let body = "k = \"v\"\n".repeat(50_000);
        let watch = dir.clone();
        let seen = std::thread::spawn(move || {
            let mut worst = 0o600u32;
            for _ in 0..2_000 {
                if let Ok(entries) = std::fs::read_dir(&watch) {
                    for e in entries.flatten() {
                        let name = e.file_name();
                        if name.to_string_lossy().contains(".tmp.") {
                            if let Ok(md) = e.metadata() {
                                worst |= md.permissions().mode() & 0o777;
                            }
                        }
                    }
                }
            }
            worst
        });
        super::write_atomic(&target, &body).expect("write");
        let worst = seen.join().expect("watcher");
        assert_eq!(
            worst & 0o077,
            0,
            "a temp file was visible to group/other at {worst:o}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_escape_escapes_quotes_backslashes_newlines_tabs() {
        assert_eq!(json_escape(""), "");
        assert_eq!(json_escape("hello"), "hello");
        assert_eq!(json_escape("with \"quotes\""), "with \\\"quotes\\\"");
        assert_eq!(json_escape("a\\b"), "a\\\\b");
        assert_eq!(json_escape("a\nb"), "a\\nb");
        assert_eq!(json_escape("a\tb"), "a\\tb");
        assert_eq!(json_escape("a\rb"), "a\\rb");
        // Sub-0x20 control chars get \uXXXX escapes.
        assert_eq!(json_escape("\x01"), "\\u0001");
        assert_eq!(json_escape("\x07"), "\\u0007");
    }

    #[test]
    fn json_string_wraps_in_quotes() {
        assert_eq!(json_string(""), "\"\"");
        assert_eq!(json_string("hello"), "\"hello\"");
        assert_eq!(json_string("with \"quotes\""), "\"with \\\"quotes\\\"\"");
    }

    #[test]
    fn json_string_round_trips_via_yaml_parser() {
        // Parsed back with a JSON parser, so this asserts what it says. Useful
        // cross-check that our hand-rolled escape is spec-compliant.
        let inputs = [
            "",
            "plain",
            "with \"quotes\" and \\ backslashes",
            "line1\nline2\twith tab",
            "control \x01\x02 chars",
        ];
        for input in inputs {
            let escaped = json_string(input);
            let parsed: String = serde_json::from_str(&escaped)
                .unwrap_or_else(|e| panic!("json_string({input:?}) = {escaped} failed: {e}"));
            assert_eq!(parsed, input);
        }
    }
}

/// Split a comma-separated value into a clean `Vec<String>`: trim each
/// entry, drop the empties.
///
/// This shape was written out by hand in seventeen places — config
/// parsing, saved state, CLI flags, form input, EB option settings —
/// with identical semantics every time. One implementation means one
/// place to be sure about what happens to `"a,,b"` and `" a , b "`.
pub(crate) fn split_csv(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Every region a multi-region view covers: the configured extra
/// regions and the home region, sorted, once each. `:region all`, `ebman
/// envs --regions all` and MCP `regions: "all"` all mean this. Pure.
pub(crate) fn all_regions(extra: &[String], home: &str) -> Vec<String> {
    let mut regions = extra.to_vec();
    regions.push(home.to_string());
    regions.sort();
    regions.dedup();
    regions
}

/// The regions a `--regions` / `regions` value names: `all` (any case)
/// is [`all_regions`]; anything else a comma list, in its order, once
/// each. Empty when it names none. Pure.
pub(crate) fn regions_named(spec: &str, home: &str, extra: &[String]) -> Vec<String> {
    if spec.trim().eq_ignore_ascii_case("all") {
        return all_regions(extra, home);
    }
    let mut out: Vec<String> = Vec::new();
    for r in split_csv(spec) {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

#[cfg(test)]
mod region_list_tests {
    use super::{all_regions, regions_named};

    #[test]
    fn all_is_the_extras_plus_home_sorted_once_each() {
        assert_eq!(all_regions(&[], "us-west-1"), vec!["us-west-1"]);
        let extra = vec!["us-west-1".to_string(), "eu-west-2".to_string()];
        assert_eq!(
            all_regions(&extra, "us-west-1"),
            vec!["eu-west-2", "us-west-1"],
            "home listed in extra_regions too is listed once"
        );
        assert_eq!(
            all_regions(&extra, "ap-south-1"),
            vec!["ap-south-1", "eu-west-2", "us-west-1"]
        );
    }

    #[test]
    fn a_named_list_keeps_its_order_once_each_and_all_is_any_case() {
        let extra = vec!["eu-west-2".to_string()];
        assert_eq!(
            regions_named(" ALL ", "us-east-1", &extra),
            ["eu-west-2", "us-east-1"]
        );
        assert_eq!(
            regions_named("us-east-1, ap-south-1,us-east-1", "eu-west-2", &extra),
            ["us-east-1", "ap-south-1"]
        );
        assert!(regions_named(" , ", "us-east-1", &extra).is_empty());
    }
}

#[cfg(test)]
mod split_csv_tests {
    use super::split_csv;

    #[test]
    fn trims_entries_and_drops_empties() {
        assert_eq!(
            split_csv("subnet-a,subnet-b, subnet-c, ,subnet-d"),
            vec!["subnet-a", "subnet-b", "subnet-c", "subnet-d"]
        );
    }

    #[test]
    fn empty_and_separator_only_input_yields_nothing() {
        assert!(split_csv("").is_empty());
        assert!(split_csv(",,,").is_empty());
        assert!(split_csv("  ,  ").is_empty());
    }

    #[test]
    fn a_single_entry_needs_no_separator() {
        assert_eq!(split_csv(" solo "), vec!["solo"]);
    }

    #[test]
    fn interior_whitespace_is_preserved() {
        assert_eq!(split_csv("a b, c d"), vec!["a b", "c d"]);
    }
}

/// Compare two dotted version strings by semver precedence.
///
/// Numeric core compared component-wise; a pre-release ranks below the
/// release it precedes, and pre-release identifiers compare left to
/// right (numeric numerically, numeric below alphanumeric, fewer fields
/// below more). Returns `Ordering` so it can drive `sort_by`.
///
/// Shared on purpose: this used to exist twice, once for EB platform
/// versions and once in `update_check`, and only one of them learned
/// the pre-release rule — so a binary running `0.30.0-rc1` was never
/// told that `0.30.0` had shipped.
pub(crate) fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    // Split off any pre-release suffix at the first `-`. Solution-stack
    // versions never have one (`stack_family_version` only accepts
    // all-digit dot parts), so this only matters for operator-authored
    // custom platform versions.
    fn split(s: &str) -> (&str, Option<&str>) {
        match s.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (s, None),
        }
    }
    let (a_core, a_pre) = split(a);
    let (b_core, b_pre) = split(b);

    let parse = |s: &str| {
        s.split('.')
            .map(|p| p.parse::<u64>().ok())
            .collect::<Vec<_>>()
    };
    let av = parse(a_core);
    let bv = parse(b_core);
    for i in 0..av.len().max(bv.len()) {
        let aa = av.get(i).and_then(|x| *x);
        let bb = bv.get(i).and_then(|x| *x);
        match (aa, bb) {
            (Some(x), Some(y)) => match x.cmp(&y) {
                Ordering::Equal => continue,
                o => return o,
            },
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => break,
        }
    }
    // Cores tie. Semver: a pre-release ranks BELOW the release it
    // precedes, so `1.0.0-rc1` must not be offered as newer than
    // `1.0.0` in the platform-upgrade picker. The old code fell
    // straight through to `a.cmp(b)` here, and lexicographically
    // "1.0.0-rc1" > "1.0.0" because it's a prefix extension.
    match compare_prerelease(a_pre, b_pre) {
        Ordering::Equal => a.cmp(b),
        o => o,
    }
}

/// Semver pre-release precedence, for two versions whose cores are equal.
///
/// Absent beats present (a release outranks its own pre-release), then
/// dot-separated identifiers compare left to right: numeric ones
/// numerically, numeric below alphanumeric, alphanumeric ASCII-wise, and
/// a shorter identifier list below a longer one when all else ties.
fn compare_prerelease(a: Option<&str>, b: Option<&str>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (a, b) = match (a, b) {
        (None, None) => return Ordering::Equal,
        (None, Some(_)) => return Ordering::Greater,
        (Some(_), None) => return Ordering::Less,
        (Some(a), Some(b)) => (a, b),
    };
    let mut ai = a.split('.');
    let mut bi = b.split('.');
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return Ordering::Equal,
            // Fewer identifiers ranks below more, all else equal.
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let o = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
        }
    }
}

#[cfg(test)]
mod compare_versions_tests {
    use super::compare_versions;

    #[test]
    fn compare_versions_ranks_a_prerelease_below_its_release() {
        use std::cmp::Ordering;
        // The bug: cores tie, so the old code fell through to `a.cmp(b)`,
        // and lexicographically "1.0.0-rc1" > "1.0.0" because it's a prefix
        // extension. `:upgrade` then offered an rc as the newest.
        assert_eq!(compare_versions("1.0.0-rc1", "1.0.0"), Ordering::Less);
        assert_eq!(compare_versions("1.0.0", "1.0.0-rc1"), Ordering::Greater);
    }

    #[test]
    fn compare_versions_orders_prereleases_among_themselves() {
        use std::cmp::Ordering;
        assert_eq!(compare_versions("1.0.0-rc1", "1.0.0-rc2"), Ordering::Less);
        assert_eq!(
            compare_versions("1.0.0-alpha", "1.0.0-beta"),
            Ordering::Less
        );
        // Dot-separated identifiers compare left to right, numerically
        // where both are numeric.
        assert_eq!(
            compare_versions("1.0.0-rc.2", "1.0.0-rc.10"),
            Ordering::Less,
            "numeric identifiers compare as numbers, not strings"
        );
        // Numeric ranks below alphanumeric.
        assert_eq!(compare_versions("1.0.0-1", "1.0.0-alpha"), Ordering::Less);
        // Fewer identifiers ranks below more, all else equal.
        assert_eq!(compare_versions("1.0.0-rc", "1.0.0-rc.1"), Ordering::Less);
        assert_eq!(compare_versions("1.0.0-rc1", "1.0.0-rc1"), Ordering::Equal);
    }

    #[test]
    fn compare_versions_still_orders_release_cores() {
        use std::cmp::Ordering;
        // Regression guard: the pre-release work must not disturb the
        // ordering solution stacks rely on.
        assert_eq!(compare_versions("1.0.1", "1.0.0"), Ordering::Greater);
        assert_eq!(compare_versions("2.0.0", "1.9.9"), Ordering::Greater);
        assert_eq!(compare_versions("1.10.0", "1.9.0"), Ordering::Greater);
        assert_eq!(compare_versions("1.0", "1.0.0"), Ordering::Less);
        assert_eq!(compare_versions("4.0.1", "4.0.1"), Ordering::Equal);
    }

    #[test]
    fn platform_picker_sorts_the_release_above_its_rc() {
        // The end-to-end shape: `list_compatible_platforms` sorts
        // descending with `compare_versions(&b.version, &a.version)`.
        let mut versions = vec!["1.0.0", "1.0.0-rc1", "1.0.1", "1.0.0-rc2"];
        versions.sort_by(|a, b| compare_versions(b, a));
        assert_eq!(versions, vec!["1.0.1", "1.0.0", "1.0.0-rc2", "1.0.0-rc1"]);
    }
}

// ── AWS partitions ─────────────────────────────────────────────────
//
// Partition knowledge was scattered: `aws.rs` mapped region prefixes to
// global-service endpoints, `report_bug.rs` listed ARN prefixes to
// scrub, `parse_access_denied` string-matched `arn:aws:sts::` and so
// silently failed everywhere else, and three console URLs hardcoded the
// commercial host. One table now, so adding a partition is one edit and
// the pieces can't disagree.

/// One AWS partition: how its regions are named, how its ARNs are
/// prefixed, where its global services endpoint, and where its console
/// lives (if we can name it).
pub(crate) struct Partition {
    /// The `arn:PARTITION:...` segment.
    pub arn: &'static str,
    /// Region-name prefixes belonging to this partition. Empty for the
    /// commercial partition, which is the fallback.
    prefixes: &'static [&'static str],
    /// Where global services (IAM, Cost Explorer) endpoint. They have
    /// one endpoint per partition, not per region.
    pub global_region: &'static str,
    /// Console hostname template, `{region}` substituted. `None` where
    /// we can't name it — the ISO partitions have consoles, but on
    /// networks whose hostnames aren't ours to guess, and a link that
    /// definitely doesn't resolve is worse than an honest refusal.
    pub console_host: Option<&'static str>,
}

/// Matching is first-match over `prefixes`, so ORDER MATTERS whenever
/// one prefix is a prefix of another. It happens not to be true of the
/// current set — `us-isob-` and `us-iso-` differ before the trailing
/// `-` — but "they all end in `-`" does not guarantee it (`us-` would
/// swallow every commercial `us-*` region), so a new entry has to be
/// checked against the others rather than appended blindly. The test
/// `no_prefix_shadows_another` does that check.
///
/// The commercial entry carries no prefixes and is reached through
/// `commercial()`, not by position.
pub(crate) const PARTITIONS: &[Partition] = &[
    Partition {
        arn: "aws-us-gov",
        prefixes: &["us-gov-"],
        global_region: "us-gov-west-1",
        console_host: Some("{region}.console.amazonaws-us-gov.com"),
    },
    Partition {
        arn: "aws-cn",
        prefixes: &["cn-"],
        global_region: "cn-north-1",
        console_host: Some("{region}.console.amazonaws.cn"),
    },
    Partition {
        arn: "aws-iso-b",
        prefixes: &["us-isob-"],
        global_region: "us-isob-east-1",
        console_host: None,
    },
    Partition {
        arn: "aws-iso-f",
        prefixes: &["us-isof-"],
        global_region: "us-isof-south-1",
        console_host: None,
    },
    Partition {
        arn: "aws-iso-e",
        prefixes: &["eu-isoe-"],
        global_region: "eu-isoe-west-1",
        console_host: None,
    },
    Partition {
        arn: "aws-iso",
        prefixes: &["us-iso-"],
        global_region: "us-iso-east-1",
        console_host: None,
    },
    Partition {
        arn: "aws-eusc",
        prefixes: &["eusc-"],
        // The only region the pinned SDK's partition data lists for
        // this partition; staying inside it is the property that
        // matters. Console host deliberately unset — the European
        // Sovereign Cloud has one, but not on a hostname worth
        // guessing at.
        global_region: "eusc-de-east-1",
        console_host: None,
    },
    Partition {
        arn: "aws",
        prefixes: &[],
        global_region: "us-east-1",
        console_host: Some("{region}.console.aws.amazon.com"),
    },
];

/// The commercial partition — the fallback for regions we don't
/// recognise, and the only entry with no prefixes of its own.
// Infallible by construction: `PARTITIONS` is a static table in this
// file and `commercial_partition_is_present` pins that the entry
// exists, so this cannot be broken by an edit without a test failing
// first. That test is what makes the `expect` honest rather than
// hopeful.
#[expect(clippy::expect_used)]
fn commercial() -> &'static Partition {
    PARTITIONS
        .iter()
        .find(|p| p.arn == "aws")
        .expect("commercial partition present in PARTITIONS")
}

impl Partition {
    /// The region prefixes this partition claims.
    #[cfg(test)]
    fn prefixes(&self) -> &'static [&'static str] {
        self.prefixes
    }
}

/// The partition a region belongs to. Unknown regions fall back to the
/// commercial partition, which is both the common case and the least
/// surprising guess.
pub(crate) fn partition_for_region(region: &str) -> &'static Partition {
    // Resolved by identity, not by position. This used to fall back to
    // `PARTITIONS.last()`, so appending a new partition — the "one
    // edit" the table's own header advertises — would silently redirect
    // every unrecognised region into it, breaking `:explain`, `:cost on`
    // and every console link for ordinary commercial operators.
    PARTITIONS
        .iter()
        .find(|p| p.prefixes.iter().any(|pre| region.starts_with(pre)))
        .unwrap_or_else(commercial)
}

/// The partition segment of an ARN — `aws` from `arn:aws:iam::…`.
pub(crate) fn arn_partition(arn: &str) -> Option<&str> {
    let rest = arn.strip_prefix("arn:")?;
    let seg = rest.split(':').next()?;
    (!seg.is_empty()).then_some(seg)
}

/// Every `arn:PARTITION:` prefix, for scrubbing ARNs out of text.
pub(crate) fn arn_prefixes() -> impl Iterator<Item = String> {
    PARTITIONS.iter().map(|p| format!("arn:{}:", p.arn))
}

/// The AWS console URL for a region, or `None` when the partition's
/// console host isn't one we can name.
pub(crate) fn console_base_url(region: &str) -> Option<String> {
    let host = partition_for_region(region).console_host?;
    Some(format!("https://{}", host.replace("{region}", region)))
}

#[cfg(test)]
mod partition_tests {
    use super::*;

    #[test]
    fn regions_map_to_their_partition() {
        assert_eq!(partition_for_region("eu-west-2").arn, "aws");
        assert_eq!(partition_for_region("us-gov-east-1").arn, "aws-us-gov");
        assert_eq!(partition_for_region("cn-northwest-1").arn, "aws-cn");
        assert_eq!(partition_for_region("us-iso-east-1").arn, "aws-iso");
        assert_eq!(partition_for_region("us-isob-east-1").arn, "aws-iso-b");
        assert_eq!(partition_for_region("us-isof-south-1").arn, "aws-iso-f");
        assert_eq!(partition_for_region("eu-isoe-west-1").arn, "aws-iso-e");
        // European Sovereign Cloud — carried by the pinned SDK's own
        // partition data, and missed by the first version of this table.
        assert_eq!(partition_for_region("eusc-de-east-1").arn, "aws-eusc");
        // Unknown regions fall back to commercial rather than failing.
        assert_eq!(partition_for_region("mars-central-1").arn, "aws");
        assert_eq!(partition_for_region("").arn, "aws");
    }

    #[test]
    fn arn_partition_reads_the_segment() {
        assert_eq!(arn_partition("arn:aws:iam::1:role/r"), Some("aws"));
        assert_eq!(
            arn_partition("arn:aws-us-gov:sts::1:assumed-role/R/S"),
            Some("aws-us-gov")
        );
        assert_eq!(arn_partition("arn:aws-cn:s3:::bucket"), Some("aws-cn"));
        assert_eq!(arn_partition("not-an-arn"), None);
        assert_eq!(arn_partition("arn:"), None);
    }

    #[test]
    fn console_urls_follow_the_partition() {
        assert_eq!(
            console_base_url("eu-west-2").as_deref(),
            Some("https://eu-west-2.console.aws.amazon.com")
        );
        assert_eq!(
            console_base_url("us-gov-west-1").as_deref(),
            Some("https://us-gov-west-1.console.amazonaws-us-gov.com")
        );
        assert_eq!(
            console_base_url("cn-north-1").as_deref(),
            Some("https://cn-north-1.console.amazonaws.cn")
        );
        // ISO consoles exist, but not on hostnames we can assert — a
        // link that definitely doesn't resolve is worse than saying so.
        assert!(console_base_url("us-iso-east-1").is_none());
    }

    #[test]
    fn arn_prefixes_covers_every_partition() {
        let prefixes: Vec<String> = arn_prefixes().collect();
        assert_eq!(prefixes.len(), PARTITIONS.len());
        assert!(prefixes.contains(&"arn:aws:".to_string()));
        assert!(prefixes.contains(&"arn:aws-us-gov:".to_string()));
        assert!(prefixes.contains(&"arn:aws-iso-b:".to_string()));
        assert!(
            prefixes.contains(&"arn:aws-eusc:".to_string()),
            "report_bug scrubs ARNs from this list — a missing partition \
             leaks account IDs into a public issue"
        );
    }
}

#[cfg(test)]
mod partition_ordering_tests {
    use super::PARTITIONS;

    #[test]
    fn no_prefix_shadows_another() {
        // Matching is first-match, so a prefix that is itself a prefix
        // of a later entry's would swallow it. The header used to claim
        // this was impossible because every prefix ends in `-`; it
        // isn't ("us-" would capture every commercial us-* region), so
        // check the cross-product rather than assert a rule of thumb.
        for (i, a) in PARTITIONS.iter().enumerate() {
            for pa in a.prefixes() {
                for (j, b) in PARTITIONS.iter().enumerate() {
                    if i >= j {
                        continue;
                    }
                    for pb in b.prefixes() {
                        assert!(
                            !pb.starts_with(pa),
                            "{} (entry {i}, prefix {pa:?}) shadows {} (entry {j}, prefix {pb:?}) \
                             — reorder so the more specific prefix comes first",
                            a.arn,
                            b.arn
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod dir_redirect_tests {
    use super::{cache_dir, config_dir};

    #[test]
    fn test_runs_never_resolve_a_path_under_home() {
        // `persist_state` rewrites `state.toml` wholesale and guards
        // only on demo mode, so before this redirect every test that
        // drove `apply_rebuild`, `:cost off` or an alias write replaced
        // the developer's real selected env, sort, pins, named filters
        // and aliases with test-app defaults. The cost handler did the
        // same to `~/.cache/ebman`.
        //
        // Asserted for BOTH directories: the redirect was added to one
        // and not the other, and the miss was invisible because the
        // suite still passed.
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        for dir in [config_dir(), cache_dir()] {
            if let Some(home) = home.as_ref() {
                assert!(
                    !dir.starts_with(home),
                    "{dir:?} resolves under $HOME during tests"
                );
            }
            assert!(
                dir.starts_with(std::env::temp_dir()),
                "{dir:?} should be under the temp dir during tests"
            );
            assert!(dir.is_dir(), "{dir:?} must exist — writers don't create it");
        }
    }

    #[test]
    fn the_two_directories_are_distinct() {
        // Sharing one would let a cache write clobber `state.toml`.
        assert_ne!(config_dir(), cache_dir());
    }
}

#[cfg(test)]
mod partition_guard {
    #[test]
    fn commercial_partition_is_present() {
        // `commercial()` unwraps this lookup with an `expect`, which is
        // only honest while the table actually contains the entry. This
        // is what makes it so, rather than trusting a reading of the
        // file — the `#[expect(clippy::expect_used)]` there points here.
        assert!(
            super::PARTITIONS.iter().any(|p| p.arn == "aws"),
            "the commercial partition is the fallback for every \
             unrecognised region; without it `commercial()` panics"
        );
    }
}

/// Move a cursor by `delta` within a list of `len`, wrapping at both
/// ends.
///
/// One helper because the tree had **six** implementations of this
/// across eleven modules — `(cur + delta).rem_euclid(n)`,
/// `((x % n) + n) % n`, `(cur + 1) % n` paired with
/// `(cur + n - 1) % n`, and variants in `usize`, `i32` and `isize`.
/// Every one of them showed the same survivor pattern in the 2026-08-26
/// mutation sweep, and each was tested separately, which is coverage of
/// six copies rather than of one rule.
///
/// `rem_euclid` is the reason this is a rewrite and not just a dedupe:
/// it is the correct idiom and it is what most sites already used, while
/// the hand-rolled double-modulo forms are the ones that are easy to get
/// subtly wrong.
///
/// An empty list has no index to move to, so `len == 0` yields 0 rather
/// than panicking — `rem_euclid(0)` and `% 0` both divide by zero, which
/// is how three `if n == 0` guards in `detail_scroll` came to be
/// load-bearing.
pub(crate) fn wrap_index(cur: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let len_i = len as isize;
    ((cur as isize).saturating_add(delta)).rem_euclid(len_i) as usize
}

/// Move a cursor by `delta` within `len`, stopping at the ends.
///
/// The counterpart to [`wrap_index`], and a deliberate difference rather
/// than an inconsistency: Detail's Config tab clamps because the list of
/// editable rows can be long, and wrapping past the bottom of a long
/// list is disorienting. Short, fixed lists — the action menu, the
/// queue's two rows, form fields — wrap.
pub(crate) fn clamp_index(cur: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (cur as isize)
        .saturating_add(delta)
        .clamp(0, len as isize - 1) as usize
}

#[cfg(test)]
mod cursor_tests {
    use super::{clamp_index, wrap_index};

    #[test]
    fn wrap_index_moves_and_wraps_both_ways() {
        // Ordinary movement.
        assert_eq!(wrap_index(0, 1, 3), 1);
        assert_eq!(wrap_index(1, 1, 3), 2);
        assert_eq!(wrap_index(2, -1, 3), 1);

        // Both ends wrap — the whole point, and the half that the
        // direction-specific `(cur + 1) % n` copies each only did once.
        assert_eq!(wrap_index(2, 1, 3), 0, "off the end wraps to the start");
        assert_eq!(wrap_index(0, -1, 3), 2, "off the start wraps to the end");

        // Deltas larger than the list, in both directions.
        assert_eq!(wrap_index(0, 7, 3), 1);
        assert_eq!(wrap_index(0, -7, 3), 2);

        // A single-item list is its own neighbour.
        assert_eq!(wrap_index(0, 1, 1), 0);
        assert_eq!(wrap_index(0, -1, 1), 0);

        // An empty list has no index. `rem_euclid(0)` panics, so this
        // guard is what keeps the callers' own `if n == 0` checks from
        // being the only thing between a keypress and a crash.
        assert_eq!(wrap_index(0, 1, 0), 0);
        assert_eq!(wrap_index(5, -3, 0), 0);

        // A cursor already past the end still lands in range rather
        // than panicking or staying out of bounds.
        assert!(wrap_index(99, 1, 3) < 3);

        // No overflow at the extremes.
        assert!(wrap_index(0, isize::MIN, 4) < 4);
        assert!(wrap_index(usize::MAX, isize::MAX, 4) < 4);
    }

    #[test]
    fn clamp_index_stops_at_the_ends() {
        assert_eq!(clamp_index(0, 1, 3), 1);
        assert_eq!(clamp_index(2, -1, 3), 1);

        // Stops rather than wrapping — the difference from wrap_index,
        // and the reason both exist.
        assert_eq!(clamp_index(2, 1, 3), 2, "clamps at the bottom");
        assert_eq!(clamp_index(0, -1, 3), 0, "clamps at the top");
        assert_eq!(clamp_index(0, 99, 3), 2);
        assert_eq!(clamp_index(2, -99, 3), 0);

        assert_eq!(clamp_index(0, 1, 0), 0, "an empty list has no index");
        assert!(clamp_index(0, isize::MIN, 4) < 4);
        assert!(clamp_index(usize::MAX, isize::MAX, 4) < 4);
    }

    /// The two must actually differ, or one of them is redundant.
    #[test]
    fn wrap_and_clamp_disagree_at_the_ends() {
        assert_ne!(wrap_index(2, 1, 3), clamp_index(2, 1, 3));
        assert_ne!(wrap_index(0, -1, 3), clamp_index(0, -1, 3));
        // And agree in the middle, so they are the same operation
        // elsewhere.
        assert_eq!(wrap_index(1, 1, 3), clamp_index(1, 1, 3));
    }
}

/// A timestamp as RFC 3339, in the exact shape ebman has always
/// written: `+00:00` rather than `Z`, and a fraction only when there is
/// one, in 3, 6 or 9 digits.
///
/// That shape was chrono's `to_rfc3339`, which ebman used until 0.51,
/// and it is in every audit line, freeze record, cost cache and JSON
/// answer already on disk or in a consumer's parser. jiff's own
/// `Display` writes `Z` and trims the fraction differently, so it is
/// not a drop-in.
pub(crate) fn rfc3339(t: jiff::Timestamp) -> String {
    // Through the civil time, whose sub-second part is never negative;
    // a pre-1970 Timestamp's own is.
    let utc = t.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let ns = utc.subsec_nanosecond();
    let frac = if ns == 0 {
        String::new()
    } else if ns % 1_000_000 == 0 {
        format!(".{:03}", ns / 1_000_000)
    } else if ns % 1_000 == 0 {
        format!(".{:06}", ns / 1_000)
    } else {
        format!(".{ns:09}")
    };
    format!("{}{frac}+00:00", utc.strftime("%Y-%m-%dT%H:%M:%S"))
}

#[cfg(test)]
mod rfc3339_tests {
    use super::rfc3339;

    /// Each expected string is what chrono's `to_rfc3339` wrote for the
    /// same instant, checked against chrono itself while both were in
    /// the build. Each case is a different branch of the fraction.
    #[test]
    fn rfc3339_writes_what_chrono_wrote() {
        for (secs, nanos, want) in [
            (1_700_000_000, 0, "2023-11-14T22:13:20+00:00"),
            (1_700_000_000, 120_000_000, "2023-11-14T22:13:20.120+00:00"),
            (
                1_700_000_000,
                123_456_000,
                "2023-11-14T22:13:20.123456+00:00",
            ),
            (
                1_700_000_000,
                123_456_789,
                "2023-11-14T22:13:20.123456789+00:00",
            ),
            (1_700_000_000, 5, "2023-11-14T22:13:20.000000005+00:00"),
            (0, 0, "1970-01-01T00:00:00+00:00"),
            (-1, 500_000_000, "1969-12-31T23:59:59.500+00:00"),
        ] {
            let ours = rfc3339(jiff::Timestamp::new(secs, nanos).unwrap());
            assert_eq!(ours, want, "{secs}s {nanos}ns");
        }
    }

    /// What ebman wrote must still parse, to the same instant: audit
    /// lines, freeze records and the cost cache are read back after an
    /// upgrade. Includes the `Z` form other tools (and the SSO cache)
    /// write. The instants were checked against chrono's parser while
    /// both were in the build.
    #[test]
    fn jiff_reads_every_timestamp_chrono_read() {
        // 2026-05-27T10:00:00Z.
        const AT: i128 = 1_779_876_000_000_000_000;
        for (s, want) in [
            ("2026-05-27T10:00:00+00:00", AT),
            ("2026-05-27T10:00:00.123+00:00", AT + 123_000_000),
            ("2026-05-27T10:00:00.123456789+00:00", AT + 123_456_789),
            ("2026-05-27T10:00:00Z", AT),
            ("2026-05-27T11:00:00+01:00", AT),
            ("2026-05-27T10:00:00.5Z", AT + 500_000_000),
        ] {
            let ours: jiff::Timestamp = s.parse().unwrap_or_else(|e| panic!("{s}: {e}"));
            assert_eq!(ours.as_nanosecond(), want, "{s}");
        }
    }
}
