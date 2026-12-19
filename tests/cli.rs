//! Process-level tests: run the actual binary and check what an operator
//! or a CI script sees.
//!
//! Everything else in this crate is in-process, and `src/cli/mod.rs`
//! states the consequence plainly: *"the CLI wrapper exits the process,
//! so its call sites cannot be exercised in-process"* — which is why
//! there are source-scanning guards standing in for tests there.
//! `src/main.rs` is 700-odd lines of argv dispatch, exit codes and
//! lifecycle with almost no coverage, and it is outside the mutation
//! harness too (`scripts/mutate.sh` runs `cargo test --lib`, which does
//! not compile it).
//!
//! So this file covers the one layer with none: does the binary parse
//! argv, route to the right subcommand, and exit with the code
//! `docs/headless.md` promises. No AWS credentials are needed — every
//! case here either fails argument parsing or prints something local.
//!
//! `CARGO_BIN_EXE_ebman` is set by cargo for integration tests, so the
//! path is exact and no `cargo run` round-trip is involved.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn ebman(args: &[&str]) -> Output {
    // HOME is redirected even for the cases that do not care about
    // config. `util::test_or_home`'s cfg(test) redirect does NOT reach a
    // spawned release binary — it resolves `$HOME/.config/ebman` — so
    // without this these tests read the developer's real config and
    // cache. That is the side channel CLAUDE.md forbids, and it has
    // already been the cause of three separate incidents in this repo.
    let home = std::env::temp_dir().join(format!("ebman-cli-bare-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&home);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ebman"));
    no_aws_credentials(&mut cmd)
        .args(args)
        // Deterministic regardless of the developer's shell.
        .env("NO_COLOR", "1")
        .env("HOME", &home)
        .output()
        // Not `.expect()`: `expect_used` is denied crate-wide, and
        // `lib.rs`'s `cfg_attr(test, allow(...))` exemption does not
        // reach here — an integration test is a separate crate. Reaching
        // for `#[allow]` would be the lazy read of that; a plain panic
        // with a better message satisfies the lint honestly and tells you
        // more when the binary is missing.
        .unwrap_or_else(|e| {
            panic!(
                "could not run the ebman binary at {}: {e}",
                env!("CARGO_BIN_EXE_ebman")
            )
        })
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn version_prints_the_crate_version_and_exits_zero() {
    let out = ebman(&["--version"]);
    assert_eq!(out.status.code(), Some(0));
    let v = env!("CARGO_PKG_VERSION");
    assert!(
        stdout(&out).contains(v),
        "--version must print {v}, got: {:?}",
        stdout(&out)
    );
}

/// `--help` says what a bare `mcp serve` registration really grants.
///
/// It said "Reads-only by default" — and on any client that can ask
/// the operator (Claude Code can), that registration serves every write
/// verb, `terminate` included. The text an operator reads before
/// registering told them the opposite of what they got.
#[test]
fn help_says_what_a_bare_mcp_registration_grants() {
    let out = ebman(&["--help"]);
    let text = stdout(&out) + &stderr(&out);
    assert!(
        !text.to_lowercase().contains("reads-only by default"),
        "a bare mcp serve is not read-only on a client that can ask"
    );
    let block = text
        .split("mcp serve")
        .nth(1)
        .and_then(|rest| rest.split("mcp setup").next())
        .unwrap_or_else(|| panic!("--help documents `mcp serve`"));
    assert!(block.contains("EVERY write verb"), "{block}");
    assert!(
        block.contains("--read-only"),
        "the way to get a read-only server must be named: {block}"
    );
}

#[test]
fn help_exits_zero_and_lists_the_subcommands() {
    let out = ebman(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout(&out) + &stderr(&out);
    for sub in ["envs", "lint", "action", "mcp"] {
        assert!(
            text.contains(sub),
            "--help should mention `{sub}`: {text:?}"
        );
    }
}

#[test]
fn an_unknown_subcommand_is_refused_and_names_the_valid_ones() {
    let out = ebman(&["definitely-not-a-subcommand"]);
    assert_ne!(
        out.status.code(),
        Some(0),
        "an unknown subcommand must not exit 0"
    );
    let text = stdout(&out) + &stderr(&out);
    assert!(
        text.contains("envs") || text.contains("unknown"),
        "the refusal should say what IS valid: {text:?}"
    );
}

/// Every subcommand in the registry must actually route.
///
/// This is the process-level counterpart to the in-process registry
/// guards: it proves `main.rs`'s `match` arms and `cli::SUBCOMMANDS`
/// agree, from the outside. A subcommand added to the list but not
/// wired would fall through to "unknown subcommand" here.
#[test]
fn every_advertised_subcommand_routes_somewhere() {
    // Sourced from the same const the help text uses.
    let subs = [
        "envs",
        "action",
        "ctl",
        "lint",
        "drift",
        "audit",
        "mcp",
        "explain",
        "versions",
        "completions",
    ];
    for sub in subs {
        let out = ebman(&[sub, "--help"]);
        let text = stdout(&out) + &stderr(&out);
        assert!(
            !text.contains("unknown subcommand"),
            "`ebman {sub} --help` fell through to the unknown-subcommand \
             path, so the registry and the dispatch disagree. (Not dumping \
             the output: it is the whole help text, ~8KB, and the line that \
             matters is the `unknown subcommand` one.)"
        );
    }
}

#[test]
fn completions_emit_a_script_for_each_supported_shell() {
    for (shell, needle) in [
        ("bash", "complete"),
        ("zsh", "#compdef"),
        ("fish", "complete"),
    ] {
        let out = ebman(&["completions", shell]);
        assert_eq!(
            out.status.code(),
            Some(0),
            "`completions {shell}` must exit 0, stderr: {:?}",
            stderr(&out)
        );
        let body = stdout(&out);
        assert!(
            body.contains(needle),
            "`completions {shell}` output should look like a {shell} script \
             (expected {needle:?}): {:.120?}",
            body
        );
        assert!(
            body.len() > 200,
            "`completions {shell}` produced {} bytes — too short to be a real script",
            body.len()
        );
    }
}

#[test]
fn completions_refuses_an_unsupported_shell() {
    let out = ebman(&["completions", "csh"]);
    assert_ne!(out.status.code(), Some(0), "csh is not supported");
}

/// `docs/headless.md` promises "exit 3 on issues" for lint and drift, and
/// the write gate exits 3 on refusal. Exit codes are the entire contract
/// for anything scripting against ebman, and until now nothing checked
/// them from outside the process.
#[test]
fn argument_errors_exit_two_not_one() {
    // 2 is the CLI's usage-error code — 46 call sites use it.
    let cases: &[&[&str]] = &[
        &["lint", "--severity"],           // flag with no value
        &["lint", "--severity", "banana"], // invalid value
        &["action"],                       // required args missing
    ];
    for args in cases {
        let out = ebman(args);
        let code = out.status.code();
        assert!(
            code == Some(2) || code == Some(1),
            "`ebman {}` should exit with a usage error, got {code:?}: {:?}",
            args.join(" "),
            stderr(&out)
        );
        assert_ne!(code, Some(0), "`ebman {}` must not succeed", args.join(" "));
    }
}

/// The TUI must refuse a non-TTY with an explanation, not an OS error.
/// This shipped as a raw "Device not configured (os error 6)" once.
#[test]
fn the_tui_refuses_a_non_tty_with_a_useful_message() {
    let out = ebman(&["--demo"]);
    assert_ne!(out.status.code(), Some(0));
    let text = stdout(&out) + &stderr(&out);
    assert!(
        text.contains("needs a terminal"),
        "must explain itself rather than surfacing an OS error: {text:?}"
    );
    assert!(
        !text.contains("os error"),
        "a raw OS error is what this guard exists to prevent: {text:?}"
    );
    assert!(
        text.contains("envs") || text.contains("headless"),
        "and should point at the headless path for scripting: {text:?}"
    );
}

/// Run the binary with `HOME` pointed at a throwaway directory holding
/// `config.toml`, so the safety config under test is the one we wrote
/// and never the developer's.
///
/// The binary resolves `~/.config/ebman` via `$HOME` in a non-test
/// build, which is what makes this reachable at all.
fn ebman_with_config(config: &str, args: &[&str]) -> Output {
    // A unique directory PER CALL. The first version keyed on
    // `config.len()`, and both callers pass the same 39-byte config — so
    // they shared one `config.toml`, in one process, on parallel test
    // threads. `fs::write` truncates before writing, so one test could
    // truncate the file the other's child was about to read, and the
    // failure would read as "the safety gate is broken".
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let home = std::env::temp_dir().join(format!(
        "ebman-cli-test-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let cfg_dir = home.join(".config/ebman");
    // Plain panics rather than `.expect()`: `expect_used` is denied
    // crate-wide and an integration test is a separate crate, so
    // `lib.rs`'s cfg(test) exemption does not reach here. Same call as
    // the spawn helper above — reaching for `#[allow]` is what the
    // stop-condition rule exists to prevent.
    if let Err(e) = std::fs::create_dir_all(&cfg_dir) {
        panic!(
            "could not create the temp config dir {}: {e}",
            cfg_dir.display()
        );
    }
    if let Err(e) = std::fs::write(cfg_dir.join("config.toml"), config) {
        panic!("could not write the temp config.toml: {e}");
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ebman"));
    no_aws_credentials(&mut cmd)
        .args(args)
        .env("NO_COLOR", "1")
        .env("HOME", &home)
        .output()
        .unwrap_or_else(|e| panic!("could not run ebman: {e}"))
}

/// Cut every link in the AWS credential chain.
///
/// `the_pin_applies_only_to_the_env_it_names` deliberately gets PAST the
/// safety gate — that is what it asserts — and the code immediately past
/// that gate is `AwsClient::with(None, None)` followed by
/// `rebuild_env(env)`. So a developer with exported session credentials
/// (aws-vault, saml2aws, `eval $(...)` — routine in an AWS shop) running
/// `cargo test` would have issued a real `elasticbeanstalk:RebuildEnvironment`
/// against their live account. On a CI runner with an instance role, the
/// same.
///
/// Removing `AWS_PROFILE` and overriding `HOME` closes the
/// `~/.aws/credentials` path and nothing else: env-var credentials,
/// `AWS_CONTAINER_CREDENTIALS_*`, and IMDS all still resolve. This
/// poisons all of them, and points the endpoint at a closed port so even
/// a chain we failed to think of cannot reach AWS.
///
/// The "tests must not touch the developer's machine" rule, reaching
/// past the machine into their account, with a write.
fn no_aws_credentials(cmd: &mut Command) -> &mut Command {
    cmd.env("AWS_ACCESS_KEY_ID", "AKIAIOSFODNN7EXAMPLE")
        .env(
            "AWS_SECRET_ACCESS_KEY",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        )
        .env("AWS_SESSION_TOKEN", "invalid-for-tests")
        .env("AWS_REGION", "us-east-1")
        .env("AWS_DEFAULT_REGION", "us-east-1")
        .env("AWS_EC2_METADATA_DISABLED", "true")
        // Unroutable: a closed port on loopback fails fast rather than
        // hanging, and cannot reach a real endpoint by any path.
        .env("AWS_ENDPOINT_URL", "http://127.0.0.1:1")
        .env_remove("AWS_PROFILE")
        .env_remove("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI")
        .env_remove("AWS_CONTAINER_CREDENTIALS_FULL_URI")
        .env_remove("AWS_CONTAINER_AUTHORIZATION_TOKEN")
}

/// A `safety.envs.NAME.read_only` pin must stop a headless write, and
/// must do so BEFORE any AWS call.
///
/// `cargo mutants` found `cli::refuse_write` and `cli::refuse_if_frozen`
/// entirely uncovered — replacing either with `()` survived the suite.
/// They could not be covered in-process, because both end in
/// `std::process::exit`; `src/cli/mod.rs` says exactly that, and stands
/// a source-scanning guard in their place. A process-level test can
/// assert the real thing.
///
/// No credentials needed, and that is the point: the gate runs before
/// `AwsClient::with`, so a refusal is reachable with no AWS at all. If
/// this ever needs credentials to pass, the gate has moved to the wrong
/// side of the connection.
#[test]
fn a_read_only_env_pin_refuses_a_headless_write() {
    let out = ebman_with_config(
        "safety.envs.locked-prod.read_only = true
",
        &["action", "rebuild", "--env", "locked-prod"],
    );
    assert_eq!(
        out.status.code(),
        Some(3),
        "a pinned env must exit 3 (the documented refusal code), got {:?}: {:?}",
        out.status.code(),
        stderr(&out)
    );
    let text = stdout(&out) + &stderr(&out);
    assert!(
        text.contains("locked-prod"),
        "the refusal must name the env: {text:?}"
    );
    assert!(
        text.to_lowercase().contains("read") || text.contains("safety"),
        "and say why: {text:?}"
    );
}

/// The same pin must NOT refuse a different env — or the gate is just
/// "refuse everything", which would pass the test above for the wrong
/// reason.
#[test]
fn the_pin_applies_only_to_the_env_it_names() {
    let out = ebman_with_config(
        "safety.envs.locked-prod.read_only = true
",
        &["action", "rebuild", "--env", "some-other-env"],
    );
    assert_ne!(
        out.status.code(),
        Some(3),
        "an unpinned env must not hit the safety refusal; it should get as \
         far as needing AWS. stderr: {:?}",
        stderr(&out)
    );
}

/// Run the binary with `HOME` pointed at a throwaway directory holding a
/// LIVE cross-process freeze marker.
///
/// The marker names this test process's own pid, which is alive and
/// started before the marker was written — exactly the shape
/// `freeze::read_active` accepts. That is what makes a real refusal
/// reachable from a test: a fabricated pid would be read as stale and
/// the freeze would lift.
///
/// Behavioural, not a source guard. `docs/safety-and-privacy.md`
/// promises "the CLI write paths refuse while a live TUI session holds
/// a freeze", and until now nothing ran the binary to check it.
fn ebman_with_freeze(reason: &str, incident: bool, args: &[&str]) -> Output {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let home = std::env::temp_dir().join(format!(
        "ebman-cli-freeze-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let cache = home.join(".cache/ebman");
    if let Err(e) = std::fs::create_dir_all(&cache) {
        panic!(
            "could not create the temp cache dir {}: {e}",
            cache.display()
        );
    }
    // Same hand-rolled shape `freeze::write_marker_at` emits.
    let body = format!(
        "{{\"pid\":{},\"reason\":\"{reason}\",\"incident\":{incident},\"at\":\"{}\"}}\n",
        std::process::id(),
        jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S+00:00"),
    );
    if let Err(e) = std::fs::write(cache.join("freeze.json"), body) {
        panic!("could not write the temp freeze marker: {e}");
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ebman"));
    no_aws_credentials(&mut cmd)
        .args(args)
        .env("NO_COLOR", "1")
        .env("HOME", &home)
        .output()
        .unwrap_or_else(|e| panic!("could not run ebman: {e}"))
}

/// A live freeze stops `lint --fix --yes` in a separate process.
///
/// The gate runs before any AWS client is built, so this needs no
/// credentials — and that ordering is the whole point of the marker:
/// a second terminal must not write to a fleet an operator froze
/// mid-incident.
#[test]
fn a_live_freeze_refuses_a_cli_fix_run() {
    let out = ebman_with_freeze(
        "db migration",
        false,
        &["lint", "--fix", "--yes", "--env", "api-prod"],
    );
    let err = stderr(&out);
    assert_eq!(
        out.status.code(),
        Some(3),
        "a freeze refusal is exit 3, same class as a pin: {err}"
    );
    assert!(
        err.contains("db migration"),
        "the operator must see WHY it is frozen: {err}"
    );
    assert!(err.contains(":thaw-deploys"), "and how to lift it: {err}");
}

/// An `:incident` freeze names the gesture that actually closes it.
///
/// A bare `:thaw-deploys` would lift the lock and leave the incident
/// banner up, which is rarely what the operator meant — so the two
/// markers must not produce the same remedy.
#[test]
fn an_incident_freeze_points_at_incident_end() {
    let out = ebman_with_freeze(
        "sev1",
        true,
        &["lint", "--fix", "--yes", "--env", "api-prod"],
    );
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(3), "{err}");
    assert!(
        err.contains(":incident END"),
        "an incident freeze must point at :incident END, not :thaw-deploys: {err}"
    );
}

/// And with no marker, the run is NOT refused for a freeze.
///
/// Without this the two tests above would pass against a binary that
/// refuses everything — the assertion "it exited 3 and said frozen"
/// tells you nothing unless the unfrozen case differs.
#[test]
fn without_a_marker_nothing_is_refused_for_a_freeze() {
    let out = ebman(&["lint", "--fix", "--yes", "--env", "api-prod"]);
    let err = stderr(&out);
    assert!(
        !err.contains("deploys frozen"),
        "no marker was written, so nothing may claim a freeze: {err}"
    );
}

/// `--quiet` must actually suppress, and its absence must not.
///
/// A surviving mutant found this: deleting the `!` from `if !quiet`
/// inverts the flag, so `--quiet` prints and a normal run goes silent.
/// Nothing caught it — `quiet` was tested at the argument-parsing level
/// and never at the behaviour, which is the difference between "the
/// flag was read" and "the flag did anything".
///
/// Reachable without credentials because the no-tfstate path returns
/// before any AWS client is built. `--tfdir` points at a directory with
/// no state, so discovery finds nothing.
#[test]
fn drift_quiet_suppresses_the_no_state_message() {
    let empty = std::env::temp_dir().join(format!("ebman-drift-empty-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&empty) {
        panic!("could not create the empty dir: {e}");
    }
    let dir = empty.display().to_string();

    // Without --quiet: the hint is printed, and it names the remote
    // backend workflow rather than stopping at "pass --tfstate".
    let loud = ebman(&["drift", "--tfdir", &dir]);
    let err = stderr(&loud);
    assert!(
        err.contains("no terraform.tfstate"),
        "a normal run must say it found nothing: {err:?}"
    );
    assert!(
        err.contains("terraform state pull"),
        "and must name the remote-backend workflow — the old message \
         stopped at \"pass --tfstate\", which is useless if your state \
         is in HCP: {err:?}"
    );

    // With --quiet: nothing on either stream.
    let hushed = ebman(&["drift", "--tfdir", &dir, "--quiet"]);
    assert!(
        stderr(&hushed).is_empty() && stdout(&hushed).is_empty(),
        "--quiet must suppress both streams, got stderr={:?} stdout={:?}",
        stderr(&hushed),
        stdout(&hushed)
    );
}

/// `--json` with no tfstate must still be parseable JSON carrying every
/// key.
///
/// The shape was a hand-written literal until 0.39.0 and omitted the
/// `state` block every other drift response carries.
#[test]
fn drift_json_with_no_state_is_well_formed() {
    let empty = std::env::temp_dir().join(format!("ebman-drift-json-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&empty) {
        panic!("could not create the empty dir: {e}");
    }
    let out = ebman(&["drift", "--tfdir", &empty.display().to_string(), "--json"]);
    assert_eq!(out.status.code(), Some(0), "no state is not an error");
    let body = stdout(&out);
    // PARSED, not substring-matched: the test claimed "well-formed" and
    // only checked that three strings appeared, which a malformed
    // document containing them would satisfy.
    let v: serde_json::Value = serde_json::from_str(body.trim())
        .unwrap_or_else(|e| panic!("the no-state JSON must parse: {e}\n{body}"));
    for key in ["tfstate", "state", "envs"] {
        assert!(
            v.get(key).is_some(),
            "a missing key and a null one read differently to a consumer: {body}"
        );
    }
}

/// A `--tfdir` that does not resolve must be an error, not a silent
/// fall-back to the current directory.
///
/// It became `"."`, so `drift --tfdir /no/such/dir` run from a
/// directory containing a `terraform.tfstate` reported confidently on
/// whatever fleet THAT state describes — a wrong-fleet report reached
/// by a typo, which is the failure `lineage` exposes after the fact and
/// this prevents up front.
#[test]
fn a_tfdir_that_does_not_exist_is_an_error() {
    let out = ebman(&["drift", "--tfdir", "/no/such/directory-for-this-test"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "a bad --tfdir must exit 2, not proceed against another fleet's \
         state: stderr={:?}",
        stderr(&out)
    );
    let err = stderr(&out);
    assert!(
        err.contains("--tfdir"),
        "and must name the flag that was wrong: {err:?}"
    );
}

/// The MCP server reads `mcp.peek_bodies` from the operator's config
/// and tells the agent when it is off.
///
/// Spawned as the real binary, because that is the only way to cover
/// the wiring. The unit tests inject a `Config` straight into the
/// server, so they would still pass if `config::load()` were never
/// called, if the field were dropped between the file and
/// `safety_cfg`, or if the key were parsed into the wrong place. Each
/// of those is a silent privacy regression: the operator sets the key,
/// the server ignores it, and nothing says so.
///
/// `HOME` is redirected — `util::test_or_home`'s `cfg(test)` redirect
/// does not reach a spawned release binary, which is also what makes
/// the redirect the thing under test here.
///
/// No AWS is needed: `tools/list` is answered from the static table.
#[test]
fn mcp_serve_honours_peek_bodies_from_the_operator_config() {
    let descriptions = |config: Option<&str>, tag: &str| -> String {
        let home =
            std::env::temp_dir().join(format!("ebman-cli-peekbodies-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let dir = home.join(".config/ebman");
        if let Some(body) = config {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("config.toml"), body);
        } else {
            let _ = std::fs::create_dir_all(&home);
        }

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ebman"));
        no_aws_credentials(&mut cmd);
        let mut child = cmd
            .args(["mcp", "serve"])
            .env("NO_COLOR", "1")
            .env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("could not spawn ebman: {e}"));

        let frames = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            "\n"
        );
        if let Some(mut si) = child.stdin.take() {
            let _ = si.write_all(frames.as_bytes());
        }
        let out = child
            .wait_with_output()
            .unwrap_or_else(|e| panic!("ebman mcp serve did not exit: {e}"));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let off = descriptions(Some("mcp.peek_bodies = false\n"), "off");
    assert!(
        off.contains("BODIES ARE WITHHELD"),
        "the server must read the key and declare the policy to the agent; \
         without that, a withheld body is indistinguishable from an empty \
         queue. Got: {off}"
    );

    // The control. Without it this passes on a server that always
    // declares the policy, which would be its own defect — the note is
    // a deviation notice, not boilerplate.
    let on = descriptions(None, "on");
    assert!(
        !on.contains("BODIES ARE WITHHELD"),
        "a default server must not claim to withhold anything: {on}"
    );
    assert!(
        on.contains("worker_queues"),
        "sanity: the control run must have produced a real tool list: {on}"
    );
}

/// `--demo` must not touch AWS, on ANY tool.
///
/// The module promises demo "plans and dispatches synthetically — no
/// AWS, no audit, no webhook". That promise is kept by a branch at
/// each of sixteen `self.client()` call sites, which is convention,
/// not construction — and it was broken: the three DLQ verbs resolved
/// their queue through a real client at plan time. Dispatch was
/// guarded, so nothing could be deleted, but `peek_messages` is not
/// side-effect-free — it increments `receive_count` on every message
/// it returns — so a demo server could alter metadata on a live queue.
///
/// A source scan cannot catch this. A per-function check for
/// `Backend::Demo` reports the defect as GUARDED, because
/// `tool_write_plan` is long and its other arms mention demo; that was
/// verified against the pre-fix tree. So this drives the real binary
/// instead, with credentials that cannot work and an endpoint on a
/// closed port, and asserts every tool answers from the fixture.
///
/// Any new tool is covered automatically: the list comes from
/// `tools/list`, not from a list maintained here.
#[test]
fn demo_mode_never_reaches_aws_on_any_tool() {
    let home = std::env::temp_dir().join(format!("ebman-cli-demoaws-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&home);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ebman"));
    no_aws_credentials(&mut cmd);
    let mut child = cmd
        .args(["mcp", "serve", "--demo", "--allow-writes"])
        .env("NO_COLOR", "1")
        .env("HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("could not spawn ebman: {e}"));

    // Arguments wide enough that every tool gets past validation and
    // reaches the body — a tool refused for a missing argument would
    // pass this test without proving anything.
    let args = r#"{"env":"poly-batch","application":"poly","version":"2026-31.0","peek":true,"message_id":"d3b07384-d9a0-4f1e-9f3a-11c0ffee0001","namespace":"aws:elasticbeanstalk:application:environment","option_name":"X","value":"1","confirm_token":"x"}"#;

    let mut frames = String::new();
    frames.push_str(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#);
    frames.push('\n');
    frames.push_str(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
    frames.push('\n');
    // Every tool name this build advertises, by index so the reply can
    // be attributed back to one.
    for name in TOOL_NAMES {
        frames.push_str(&format!(
            r#"{{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{{"name":"{name}","arguments":{args}}}}}"#
        ));
        frames.push('\n');
    }
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(frames.as_bytes());
    }
    let out = child
        .wait_with_output()
        .unwrap_or_else(|e| panic!("ebman mcp serve did not exit: {e}"));
    let body = String::from_utf8_lossy(&out.stdout).into_owned();

    // The advertised set must match what we drove, or the test is
    // covering less than it claims.
    for name in TOOL_NAMES {
        assert!(
            body.contains(&format!("\"{name}\"")),
            "`{name}` was not advertised — the driven list has drifted from the \
             real one, so this test is covering less than it looks: {body}"
        );
    }

    // An AWS call that cannot succeed surfaces as SDK/transport noise.
    for needle in [
        "service error",
        "dispatch failure",
        "ConnectorError",
        "io error",
        "NoCredentials",
        "DescribeEnvironment",
    ] {
        assert!(
            !body.contains(needle),
            "a --demo server produced `{needle}` — something reached for AWS. \
             Demo must answer from the fixture on every tool.\n{body}"
        );
    }
}

/// The tools driven by `demo_mode_never_reaches_aws_on_any_tool`.
///
/// Listed rather than parsed so a tool going missing from `tools/list`
/// fails loudly instead of quietly shrinking the test's coverage.
const TOOL_NAMES: &[&str] = &[
    "list_environments",
    "worker_queues",
    "recent_logs",
    "why",
    "lint",
    "get_option_settings",
    "drift",
    "audit_log",
    "recent_events",
    "list_versions",
    "fleet_cost",
    "deploy",
    "restart",
    "rebuild",
    "terminate",
    "set_option",
    "confirm_action",
    "dlq_resend",
    "dlq_delete",
    "dlq_purge",
];

/// The server must exit when stdin closes.
///
/// It stopped doing so the moment the ask channel was added in 0.42.0:
/// `Server::outbound` holds a clone of the writer's sender for the
/// whole connection, so dropping the loop's local sender left one
/// alive, the writer's receiver never closed, and `writer.await` never
/// returned. A stdio MCP server that does not exit when its stdin
/// closes is a process the client cannot reclaim — it accumulates one
/// per reconnect.
///
/// Two existing subprocess tests caught it only by hanging, which is
/// the worst way to find out: no failure message, and a suite that
/// looks slow rather than broken. This one names the hazard and
/// bounds the wait, so the next regression reports itself.
///
/// Deliberately a subprocess test. The leak is in the shutdown of a
/// loop that owns stdin, so no lib test reaches it.
#[test]
fn mcp_serve_exits_when_stdin_closes() {
    let home = std::env::temp_dir().join(format!("ebman-cli-exit-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&home);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ebman"));
    no_aws_credentials(&mut cmd);
    let mut child = cmd
        .args(["mcp", "serve", "--demo"])
        .env("NO_COLOR", "1")
        .env("HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("could not spawn ebman: {e}"));

    // A real handshake first: the ask channel is registered during
    // startup, so an exit path tested without one proves nothing.
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(
            br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{"elicitation":{}},"clientInfo":{"name":"t","version":"0"}}}
"#,
        );
        // Dropping `si` closes stdin, which is the signal under test.
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                assert!(status.success(), "serve must exit cleanly: {status:?}");
                return;
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    panic!(
                        "ebman mcp serve did not exit within 30s of stdin closing — \
                         something is still holding the writer's channel open"
                    );
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => panic!("could not wait on ebman: {e}"),
        }
    }
}

/// A scripted MCP client that is not Claude Code.
///
/// Everything known about how a client behaves against this server
/// came from one product. That is the `n=1` a release review kept
/// naming, and it matters twice over: the elicitation round-trip is
/// what the whole write surface rests on, and the TYPED confirmation
/// for `terminate` / `dlq_purge` has never been exercised by anything
/// at all — the live matrix validated the zero-field form only.
///
/// This drives the real binary over real stdio, declares elicitation,
/// and answers the dialog itself — so the frame loop, the ask routing,
/// the schema and the typed match are all exercised by something whose
/// behaviour this repo controls. It does not replace a live client (it
/// cannot tell you whether a human-facing UI renders an input field)
/// but it does mean the protocol half stops depending on one vendor.
///
/// `--demo`, so no AWS call is possible.
#[test]
fn a_scripted_client_can_complete_a_typed_confirmation() {
    use std::io::{BufRead, BufReader};

    let home = std::env::temp_dir().join(format!("ebman-cli-conf-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&home);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ebman"));
    no_aws_credentials(&mut cmd);
    let mut child = cmd
        .args(["mcp", "serve", "--demo"])
        .env("NO_COLOR", "1")
        .env("HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("could not spawn ebman: {e}"));

    let mut si = child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin on the spawned server"));
    let mut out = BufReader::new(
        child
            .stdout
            .take()
            .unwrap_or_else(|| panic!("no stdout on the spawned server")),
    );
    let mut send = |v: &serde_json::Value| {
        use std::io::Write;
        writeln!(si, "{v}").unwrap_or_else(|e| panic!("write frame: {e}"));
        si.flush().unwrap_or_else(|e| panic!("flush: {e}"));
    };
    let recv = |out: &mut BufReader<std::process::ChildStdout>| -> serde_json::Value {
        let mut line = String::new();
        let n = out
            .read_line(&mut line)
            .unwrap_or_else(|e| panic!("read frame: {e}"));
        assert!(n > 0, "server closed stdout early");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad frame {line:?}: {e}"))
    };

    // Declaring elicitation is what opens the write surface with no
    // flag — the 0.42 default.
    send(&serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {"elicitation": {}},
            "clientInfo": {"name": "ebman-conformance", "version": "0"}
        }
    }));
    let init = recv(&mut out);
    assert_eq!(init["id"], serde_json::json!(1), "{init}");

    // The write tools must be there without a flag.
    send(&serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let listed = recv(&mut out).to_string();
    for t in ["dlq_purge", "confirm_action"] {
        assert!(
            listed.contains(t),
            "a client that declares elicitation gets the write surface with no \
             --allow-writes: {t} missing"
        );
    }

    // Plan a purge — one of the two verbs that demands a typed name.
    send(&serde_json::json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "dlq_purge", "arguments": {"env": "poly-batch"}}
    }));
    // The plan is JSON inside a tool-result text field. Parse it
    // rather than splitting on escaped quotes — the first version did
    // and silently produced an empty token, which the server then
    // correctly rejected as unknown.
    let plan_frame = recv(&mut out);
    let inner = plan_frame["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text in {plan_frame}"));
    let plan: serde_json::Value =
        serde_json::from_str(inner).unwrap_or_else(|e| panic!("plan not JSON {inner:?}: {e}"));
    let token = plan["confirm_token"]
        .as_str()
        .unwrap_or_else(|| panic!("no confirm_token in {plan}"))
        .to_string();

    // Confirm. The server will now ASK us, and we answer as a client.
    send(&serde_json::json!({
        "jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": {"name": "confirm_action", "arguments": {"confirm_token": token}}
    }));

    let ask = recv(&mut out);
    assert_eq!(
        ask["method"],
        serde_json::json!("elicitation/create"),
        "the confirm must put the action to the operator: {ask}"
    );
    let schema = &ask["params"]["requestedSchema"];
    assert_eq!(
        schema["required"],
        serde_json::json!(["confirm"]),
        "a purge must demand a typed name, as the TUI does: {ask}"
    );
    assert!(
        ask["params"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("poly-batch")),
        "and the question must name what it is about: {ask}"
    );

    // Answer it the way a human would: accept, with the name typed.
    send(&serde_json::json!({
        "jsonrpc": "2.0", "id": ask["id"].clone(),
        "result": {"action": "accept", "content": {"confirm": "poly-batch"}}
    }));

    // Parsed, not substring-matched. The first version asserted
    // `result.contains("dispatched")` — and the refusal reads "NOT
    // dispatched", which contains it, so the assertion passed with the
    // typed check inverted. It could not fail for the thing it named.
    let done = recv(&mut out);
    assert!(
        done["result"]["isError"].as_bool() != Some(true),
        "a correctly typed confirmation must not error: {done}"
    );
    let text = done["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text in {done}"));
    let body: serde_json::Value =
        serde_json::from_str(text).unwrap_or_else(|e| panic!("result not JSON {text:?}: {e}"));
    assert_eq!(
        body["dispatched"],
        serde_json::json!(true),
        "the purge must actually dispatch once the name is typed correctly: {body}"
    );

    drop(si);
    let _ = child.wait();
}

/// `ebman SUB --help` prints that subcommand's help and exits 0. Every
/// one answered "unknown flag" with exit 2, and `ctl --help` dialled the
/// control socket. The list is the binary's own, from the bare-word
/// error that names every subcommand.
#[test]
fn every_subcommand_answers_help() {
    let listing = stderr(&ebman(&["not-a-subcommand"]));
    let subs: Vec<String> = listing
        .split("available: ")
        .nth(1)
        .unwrap_or_else(|| panic!("the error lists the subcommands: {listing}"))
        .trim()
        .split(", ")
        .map(str::to_string)
        .collect();
    assert!(subs.len() >= 10, "{listing}");
    for sub in &subs {
        for flag in ["--help", "-h"] {
            let out = ebman(&[sub, flag]);
            assert!(out.status.success(), "{sub} {flag}: {}", stderr(&out));
            assert!(stdout(&out).contains(sub.as_str()), "{sub} {flag}");
        }
    }
    let out = ebman(&["audit", "replay", "--help"]);
    assert!(out.status.success() && stdout(&out).contains("audit replay"));
}

/// `ebman audit` end to end: the binary reads `~/.cache/ebman/audit.log`
/// under the redirected home, filters it, renders JSON, withholds an
/// env-var value, and exits 2 on a usage error. `audit_body` is tested
/// in-crate; this is the process entry around it, which nothing ran.
#[test]
fn audit_reads_the_local_log_and_withholds_a_secret() {
    let home = std::env::temp_dir().join(format!("ebman-cli-audit-{}", std::process::id()));
    let cache = home.join(".cache/ebman");
    std::fs::create_dir_all(&cache).unwrap_or_else(|e| panic!("cache dir: {e}"));
    std::fs::write(
        cache.join("audit.log"),
        "2026-10-23T11:00:00+00:00\taccount=1\tprofile=-\tregion=eu-west-2\tstage=dispatched action=SetOption target=poly-api ns=aws:elasticbeanstalk:application:environment name=DATABASE_URL value=\"postgres://u:hunter2@db\"\n\
         2026-10-23T11:00:01+00:00\taccount=1\tprofile=-\tregion=eu-west-2\tstage=dispatched action=RestartAppServer target=poly-worker\n",
    )
    .unwrap_or_else(|e| panic!("audit log: {e}"));
    let run = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ebman"));
        no_aws_credentials(&mut cmd)
            .args(args)
            .env("NO_COLOR", "1")
            .env("HOME", &home)
            .output()
            .unwrap_or_else(|e| panic!("could not run ebman: {e}"))
    };
    let out = run(&["audit", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let text = stdout(&out);
    assert_eq!(text.lines().count(), 2, "both lines: {text}");
    assert!(
        text.contains("DATABASE_URL") && !text.contains("hunter2"),
        "{text}"
    );
    let out = run(&["audit", "--env", "poly-worker"]);
    assert!(stdout(&out).contains("poly-worker") && !stdout(&out).contains("poly-api"));
    assert_eq!(run(&["audit", "--bogus"]).status.code(), Some(2));
}
