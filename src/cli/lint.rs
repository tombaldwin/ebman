//! `ebman lint [--env NAME] [--regions r1,r2,r3] [--json] [--severity LVL]
//! [--rules ID1,ID2] [--quiet] [--fix (--yes | --dry-run)]` —
//! rule-engine diagnostics for git hooks / CI gates / monitoring,
//! with opt-in auto-remediation via `--fix`.
//!
//! Exit codes (per the 0.13 CLI charter):
//! - 0 clean / fix applied successfully
//! - 1 AWS-layer error, a check that could not run, or a `--fix`
//!   dispatch failure (these outrank a refusal)
//! - 2 usage error
//! - 3 issues found; under `--fix --yes`, a fix refused (a pin, or a
//!   freeze up front or mid-run). Not for findings under `--fix`: the
//!   operator's intent is "see issues then fix them", so a clean apply
//!   stays exit 0. See `lint_exit_code`.
//!
//! `--fix` dispatches each rule's auto-remediation through the same
//! `update_env_option_settings` path the TUI uses. Respects
//! `safety.envs.NAME.read_only` + `safety.accounts.NAME.read_only`
//! pins (matched against `AWS_PROFILE`) so a TUI-locked env can't
//! be written from the CLI. Per-rule opt-out via `lint.fix_disable`.

use color_eyre::eyre::Result;

use crate::lint::inputs::{
    build_lint_context, fetch_env_lint_inputs, fetch_stale_platform_issues,
    fetch_version_retention_issues, run_rules_for_env, EnvLintInputs,
};
use crate::{audit, aws, config, lint, project};

/// Print `--against-baseline --json` diff body. Hand-rolled to
/// avoid pulling serde_json; uses `crate::util::json_string` for
/// the value escapes. Shape:
///
/// ```json
/// {
///   "new": [{ "rule_id": "...", "env": "...", "title": "..." }, ...],
///   "cleared": [{ "rule_id": "...", "env": "...", "title": "..." }, ...]
/// }
/// ```
fn baseline_diff_json(new: &[&lint::Issue], cleared: &[&lint::BaselineIssue]) -> String {
    let mut out = String::from("{\"new\":[");
    for (i, issue) in new.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"rule_id\":{},\"env\":{},\"title\":{}}}",
            crate::util::json_string(&issue.rule_id),
            crate::util::json_string(issue.env_name.as_deref().unwrap_or("")),
            crate::util::json_string(&issue.title),
        ));
    }
    out.push_str("],\"cleared\":[");
    for (i, b) in cleared.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"rule_id\":{},\"env\":{},\"title\":{}}}",
            crate::util::json_string(&b.rule_id),
            crate::util::json_string(b.env_name.as_deref().unwrap_or("")),
            crate::util::json_string(&b.title),
        ));
    }
    out.push_str("]}");
    out
}

/// Fully-resolved `ebman lint` arguments: flags parsed, interval and
/// region-CSV resolved, and all cross-flag validation already passed.
/// Separated from [`run`] so the whole parse+validate surface (every
/// exit-2 usage path) is unit-testable without `std::process::exit` or
/// the live config/AWS I/O that follows it.
#[derive(Debug, PartialEq, Eq)]
struct LintArgs {
    env_name: Option<String>,
    regions: Vec<Option<String>>,
    json: bool,
    quiet: bool,
    severity_filter: Option<lint::Severity>,
    rule_filter: Vec<String>,
    fix: bool,
    dry_run: bool,
    yes: bool,
    watch: bool,
    interval_secs: u64,
    baseline_write: Option<String>,
    baseline_against: Option<String>,
    probe_live: bool,
    webhook: Option<String>,
}

/// Whether `lint --fix` may dispatch option-setting writes.
///
/// Extracted because it is a WRITE gate sitting inline in a 622-line
/// async body: dropping the `yes` half dispatches
/// `update_env_option_settings` against a live account on a run the
/// operator asked to preview, and nothing could reach it to say so.
/// Verified NOT CAUGHT by mutation before this existed.
fn fix_may_dispatch(yes: bool, pending: usize) -> bool {
    yes && pending > 0
}

/// Whether the account-level EBL015 pass should run.
///
/// Skipped when the operator scoped the run to one env — the pass is
/// account-wide, so it would report platforms unrelated to what they
/// asked about — and when EBL015 is disabled, since `lint.disable` is a
/// per-env registry and this pass sits outside it. Both halves survived
/// mutation, so an ignored `lint.disable` and an unwanted extra
/// `ListPlatformVersions` call on every scoped run were equally
/// invisible.
fn should_run_account_pass(env_scoped: bool, disabled: &[String]) -> bool {
    !env_scoped && !disabled.iter().any(|d| d == "EBL015")
}

/// Pure: one-line webhook body for a lint cycle. Caps at 5 issues so
/// a noisy fleet doesn't blow out the Slack message; an empty set
/// renders the all-clear (sent on the dirty→clean transition).
fn webhook_summary(issues: &[lint::Issue]) -> String {
    if issues.is_empty() {
        return "lint: ✓ clean (previous issues cleared)".to_string();
    }
    let mut parts: Vec<String> = issues
        .iter()
        .take(5)
        .map(|i| {
            format!(
                "{} {} {}: {}",
                i.severity.as_str(),
                i.rule_id,
                i.env_name.as_deref().unwrap_or("-"),
                i.title
            )
        })
        .collect();
    if issues.len() > 5 {
        parts.push(format!("…and {} more", issues.len() - 5));
    }
    format!("lint: {} issue(s) — {}", issues.len(), parts.join("; "))
}

/// Pure parser + validator for `ebman lint`. Returns `Err(msg)` for
/// every usage error (all exit-2 here, so the code is left implicit).
/// Ordering note: validation runs here, before [`run`] loads config —
/// a usage error now exits before the (silent) config read rather than
/// after. No observable change; strictly less wasted work.
fn parse_lint_args(args: &[String]) -> Result<LintArgs, String> {
    let mut env_name: Option<String> = None;
    let mut regions_csv: Option<String> = None;
    let mut json = false;
    let mut quiet = false;
    let mut severity_filter: Option<lint::Severity> = None;
    let mut rule_filter: Vec<String> = Vec::new();
    let mut fix = false;
    let mut dry_run = false;
    let mut yes = false;
    let mut watch = false;
    let mut interval_str: Option<String> = None;
    let mut baseline_write: Option<String> = None;
    let mut baseline_against: Option<String> = None;
    let mut probe_live = false;
    let mut webhook: Option<String> = None;
    let mut iter = args.iter().skip(1);
    // Every value-taking flag rejects a missing value or a following
    // flag. Silently swallowing either was dangerous: a forgotten
    // `--env` value on `--fix --yes` widened scope to the whole
    // fleet, and `--rules --json` filtered every issue out (exit 0)
    // while eating the JSON flag.
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--env" => {
                env_name = Some(crate::cli::take_value(
                    &mut iter,
                    "ebman lint",
                    "--env",
                    "an env name",
                )?)
            }
            "--regions" => {
                regions_csv = Some(crate::cli::take_value(
                    &mut iter,
                    "ebman lint",
                    "--regions",
                    "a region list",
                )?)
            }
            "--json" => json = true,
            "--quiet" => quiet = true,
            "--fix" => fix = true,
            "--dry-run" => dry_run = true,
            "--yes" => yes = true,
            "--watch" => watch = true,
            "--interval" => {
                interval_str = Some(crate::cli::take_value(
                    &mut iter,
                    "ebman lint",
                    "--interval",
                    "a duration",
                )?)
            }
            "--probe-live" => probe_live = true,
            "--webhook" => {
                let Some(u) = iter.next() else {
                    return Err("ebman lint: --webhook expects a URL".into());
                };
                if u.starts_with("--") {
                    return Err(format!(
                        "ebman lint: --webhook expects a URL, got flag '{u}'"
                    ));
                }
                webhook = Some(u.clone());
            }
            "--baseline" => {
                let Some(p) = iter.next() else {
                    return Err("ebman lint: --baseline expects a file path".into());
                };
                if p.starts_with("--") {
                    return Err(format!(
                        "ebman lint: --baseline expects a file path, got flag '{p}'"
                    ));
                }
                baseline_write = Some(p.clone());
            }
            "--against-baseline" => {
                let Some(p) = iter.next() else {
                    return Err("ebman lint: --against-baseline expects a file path".into());
                };
                if p.starts_with("--") {
                    return Err(format!(
                        "ebman lint: --against-baseline expects a file path, got flag '{p}'"
                    ));
                }
                baseline_against = Some(p.clone());
            }
            "--severity" => {
                let Some(v) = iter.next() else {
                    return Err(
                        "ebman lint: --severity expects a value (info / warn / error)".into(),
                    );
                };
                let Some(sev) = lint::Severity::parse(v) else {
                    return Err(format!(
                        "ebman lint: unknown severity '{v}' (info / warn / error)"
                    ));
                };
                severity_filter = Some(sev);
            }
            "--rules" => {
                let v = crate::cli::take_value(
                    &mut iter,
                    "ebman lint",
                    "--rules",
                    "a comma-separated rule id list",
                )?;
                rule_filter = crate::util::split_csv(&v);
                if rule_filter.is_empty() {
                    return Err(format!("ebman lint: --rules got '{v}' — no rule ids in it"));
                }
            }
            other => {
                return Err(format!("ebman lint: unknown flag '{other}'"));
            }
        }
    }

    if watch && fix {
        return Err("ebman lint: --watch and --fix are mutually exclusive (use one)".into());
    }
    if webhook.is_some() && !watch {
        return Err(
            "ebman lint: --webhook only makes sense with --watch (one-shot runs print their findings)"
                .into(),
        );
    }
    if baseline_write.is_some() && baseline_against.is_some() {
        return Err(
            "ebman lint: --baseline (write) and --against-baseline (compare) are mutually exclusive"
                .into(),
        );
    }
    if (baseline_write.is_some() || baseline_against.is_some()) && (fix || watch) {
        return Err(
            "ebman lint: --baseline / --against-baseline are incompatible with --fix / --watch"
                .into(),
        );
    }
    if fix && !yes && !dry_run {
        return Err(
            "ebman lint --fix: requires --yes to dispatch writes (or --dry-run to preview)".into(),
        );
    }
    if fix && yes && dry_run {
        return Err("ebman lint --fix: --yes and --dry-run are mutually exclusive".into());
    }
    // Default interval = 60s. Parse the same way other deadlines
    // are parsed (`5m / 30m / 1h`); accept a bare integer as
    // seconds for monitoring-friendly shapes like `--interval 30`.
    let interval_secs: u64 = match interval_str.as_deref() {
        None => 60,
        Some(s) => {
            if let Ok(n) = s.parse::<u64>() {
                if n == 0 {
                    return Err("ebman lint: --interval must be > 0".into());
                }
                n
            } else if let Some(ms) = aws::parse_window_ms(s) {
                ((ms / 1000) as u64).max(1)
            } else {
                return Err(
                    "ebman lint: --interval expects seconds (`30`) or a duration (`5m`/`1h`)"
                        .into(),
                );
            }
        }
    };

    let regions: Vec<Option<String>> = match regions_csv {
        Some(csv) => {
            let parsed: Vec<String> = crate::util::split_csv(&csv);
            if parsed.is_empty() {
                return Err("ebman lint: --regions list is empty".into());
            }
            parsed.into_iter().map(Some).collect()
        }
        None => vec![None],
    };

    Ok(LintArgs {
        env_name,
        regions,
        json,
        quiet,
        severity_filter,
        rule_filter,
        fix,
        dry_run,
        yes,
        watch,
        interval_secs,
        baseline_write,
        baseline_against,
        probe_live,
        webhook,
    })
}

/// Everything one lint cycle produced, including what it failed to do.
///
/// ARCHITECTURE.md rule 6 as a type. The cycle reported through four
/// mutable locals and one process-global, read a page or more from
/// where they were written — and all three lint defects this file has
/// shipped lived in that wiring rather than in the pure helpers, which
/// were tested. A fetch that fails now has to put its failure
/// somewhere, instead of choosing between `degrade` and an `eprintln!`
/// that leaves the cycle looking clean. One arm chose the second, and
/// nothing noticed until an architecture review read it.
#[derive(Debug, Default)]
pub(crate) struct CycleReport {
    pub issues: Vec<lint::Issue>,
    /// WHY the cycle is incomplete, not just that it is. Printed
    /// unconditionally and carried into `--json`: gating these on
    /// `!quiet` produced a non-zero exit with an empty log, the one
    /// combination a CI step cannot act on.
    pub degrade_reasons: Vec<String>,
    /// A `--fix` dispatch failed. Distinct from degraded: the cycle
    /// saw the fleet correctly and could not change it.
    pub fix_dispatch_failed: bool,
    /// The gate refused a `--fix --yes` for an env: a pin, read-only, an
    /// unreadable safety config, or a fleet freeze declared while the run
    /// was under way. Exit 3, which is what a refused write exits.
    pub fix_refused: bool,
    /// The operator asked for something that cannot be done — today,
    /// `--env NAME` where NAME is not in the only context being
    /// linted. Returned rather than exited.
    ///
    /// `run_cycle` used to call `exit_after_drain(2)` here, inside the
    /// function extracted to make the cycle testable. No test can
    /// cover a branch that kills the test binary, so the single most
    /// likely `ebman lint --env X` mistake was the one path the seam
    /// could not reach. `lint_body` owns the exit; the cycle reports.
    pub usage_error: Option<String>,
    /// What the operator is told, in the order it happened. The cycle
    /// records; `run` renders ([`render_notes`]). It printed from inside
    /// the function extracted to be testable, nine sites of output no
    /// test could assert on; one of them was the EBL015 bug.
    pub notes: Vec<CycleNote>,
}

/// One thing a lint cycle has to tell the operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CycleNote {
    /// The cycle is incomplete; shown whatever `--quiet` says.
    Degraded(String),
    /// `--env NAME` is not in this region of a `--regions` run.
    EnvNotInRegion { env: String, region: String },
    /// `--fix` refused the env: a pin, read-only, an unreadable safety
    /// config, a fleet freeze. Shown whatever `--quiet` says: it exits
    /// 3, and a non-zero exit needs its reason in the log.
    FixRefused { reason: String },
    /// The rule is in `lint.fix_disable`.
    FixDisabled { rule: String, env: String },
    /// The rule has no remediation.
    NoFix { rule: String, env: String },
    /// A fix `--fix` will apply (or, with `--dry-run`, would).
    FixPlanned {
        rule: String,
        env: String,
        description: String,
    },
    /// A fix the operator has to make.
    FixManual {
        rule: String,
        env: String,
        instructions: String,
    },
    /// The option-settings update went through.
    FixApplied { env: String, count: usize },
    /// The option-settings update failed; shown whatever `--quiet` says.
    FixFailed {
        env: String,
        region: String,
        error: String,
    },
}

/// Write a cycle's notes: stderr for warnings and failures, stdout for
/// the fix plan. `--quiet` keeps only what must not be missed (an
/// incomplete cycle, a failed dispatch); `--json` keeps prose off stdout,
/// where it broke every piped consumer.
pub(crate) fn render_notes(
    notes: &[CycleNote],
    quiet: bool,
    json: bool,
    out: &mut dyn std::io::Write,
    err: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    let plan = !quiet && !json;
    for note in notes {
        match note {
            CycleNote::Degraded(reason) => writeln!(err, "warning: {reason}")?,
            CycleNote::EnvNotInRegion { env, region } if !quiet => writeln!(
                err,
                "warning: env '{env}' not in region '{region}' — skipping"
            )?,
            CycleNote::FixRefused { reason } => writeln!(err, "ebman lint --fix: {reason}")?,
            CycleNote::FixDisabled { rule, env } if plan => {
                writeln!(out, "skip {rule} ({env}): in lint.fix_disable")?
            }
            CycleNote::NoFix { rule, env } if plan => {
                writeln!(out, "no-fix {rule} ({env}): rule has no auto-remediation")?
            }
            CycleNote::FixPlanned {
                rule,
                env,
                description,
            } if plan => writeln!(out, "fix {rule} ({env}): {description}")?,
            CycleNote::FixManual {
                rule,
                env,
                instructions,
            } if plan => writeln!(
                out,
                "fix {rule} ({env}) MANUAL — operator action required:\n  {instructions}"
            )?,
            CycleNote::FixApplied { env, count } if plan => {
                writeln!(out, "ok ({env}): applied {count} fix(es)")?
            }
            CycleNote::FixFailed { env, region, error } => writeln!(
                err,
                "ebman lint --fix: dispatch failed for {env} in {region}: {error}"
            )?,
            _ => {}
        }
    }
    Ok(())
}

impl CycleReport {
    /// Incomplete coverage: some region, environment or account-level
    /// pass did not answer, so the issue set is not a full picture —
    /// the webhook must not page on it and `--baseline` must not adopt
    /// it.
    ///
    /// Derived, never stored. A caller cannot mark the cycle degraded
    /// without saying why, and the flag cannot drift from the reason.
    pub(crate) fn degraded(&self) -> bool {
        !self.degrade_reasons.is_empty()
    }

    /// Record a failure that makes this cycle incomplete. The only way
    /// to reach that state.
    pub(crate) fn degrade(&mut self, reason: String) {
        self.notes.push(CycleNote::Degraded(reason.clone()));
        self.degrade_reasons.push(reason);
    }
}

/// Should this `lint --watch` cycle post to the webhook?
///
/// Only a CHANGE from a known previous state, or first findings. A first
/// cycle that is already clean posts nothing: the all-clear body claims
/// issues cleared, and none did.
///
/// Extracted from `run`'s watch loop, where both halves of the condition
/// were survivable. Getting either wrong is a pager consequence — the
/// `!=` re-posts an unchanged set every interval, and dropping the
/// first-cycle-clean test pages "all clear" at someone who never had an
/// alert.
pub(crate) fn should_post_webhook(
    previous: Option<&std::collections::BTreeSet<String>>,
    current: &std::collections::BTreeSet<String>,
) -> bool {
    let first_cycle_clean = previous.is_none() && current.is_empty();
    !first_cycle_clean && previous != Some(current)
}

/// Apply the operator's `--min-severity` and `--rule` filters.
///
/// Written out twice inside `run` — once on the main path and once on
/// the `--watch` cycle path — and both copies carried the same
/// survivors. Which issues reach the operator is the whole output of
/// this subcommand, so it is worth being able to assert.
pub(crate) fn filter_issues(
    issues: &mut Vec<lint::Issue>,
    severity_filter: Option<lint::Severity>,
    rule_filter: &[String],
) {
    if let Some(min) = severity_filter {
        issues.retain(|i| i.severity >= min);
    }
    if !rule_filter.is_empty() {
        issues.retain(|i| rule_filter.contains(&i.rule_id));
    }
}

/// The process exit code for a completed lint run.
///
/// This is what gates CI, and the matrix in `docs/headless.md` is the
/// contract: 0 clean, 3 issues found, 1 an AWS/degraded run. The
/// ordering matters — "issues found" beats "degraded" because exit 3 is
/// actionable, while a *clean but incomplete* run must NOT pass green,
/// since a region skipped on expired credentials would otherwise look
/// identical to a passing check.
///
/// `--fix` reports on the dispatch rather than on cleanliness: fixing
/// issues is the point, so finding them is not a failure. A refused env
/// is exit 3, as every refused write is, unless something also failed:
/// a broken run outranks a refusal, because 3 tells a script the
/// remaining work is waiting on a person, not on a retry.
///
/// Extracted from the tail of `run`, where each branch called
/// `std::process::exit` inline and none was reachable from a test.
pub(crate) fn lint_exit_code(
    fix: bool,
    fix_dispatch_failed: bool,
    fix_refused: bool,
    degraded: bool,
    clean: bool,
) -> i32 {
    if fix {
        if fix_dispatch_failed || degraded {
            1
        } else if fix_refused {
            3
        } else {
            0
        }
    } else if !clean {
        3
    } else if degraded {
        1
    } else {
        0
    }
}

/// The two sides of a `--baseline` comparison: issues present now that
/// the baseline did not record, and baseline issues that no longer
/// reproduce.
pub(crate) struct BaselineDrift<'a> {
    pub new_issues: Vec<&'a lint::Issue>,
    pub cleared: Vec<&'a lint::BaselineIssue>,
    /// Distinct baseline identities. Deduplicated, so a baseline file
    /// listing the same issue twice counts once — which is what the
    /// "N issues stable" line means.
    pub baseline_count: usize,
}

/// Compare the current findings against a recorded baseline.
///
/// `ebman lint --baseline` is a CI gate: `new_issues` is what fails the
/// build, so a bug here either lets a regression through or breaks a
/// build over an issue the operator already accepted. Both directions
/// are computed by identity (`lint::issue_identity`), not by rule id —
/// the same rule firing on a different env is a *different* issue.
///
/// Extracted from `run`'s watch loop, where it sat inline between two
/// pages of printing and no test could reach it.
pub(crate) fn baseline_drift<'a>(
    all_issues: &'a [lint::Issue],
    baseline_issues: &'a [lint::BaselineIssue],
) -> BaselineDrift<'a> {
    let baseline_set: std::collections::HashSet<&str> = baseline_issues
        .iter()
        .map(|b| b.identity.as_str())
        .collect();
    let current_identities: Vec<String> = all_issues.iter().map(lint::issue_identity).collect();
    let current_set: std::collections::HashSet<&str> =
        current_identities.iter().map(String::as_str).collect();

    let new_issues: Vec<&lint::Issue> = all_issues
        .iter()
        .zip(current_identities.iter())
        .filter(|(_, id)| !baseline_set.contains(id.as_str()))
        .map(|(i, _)| i)
        .collect();
    let cleared: Vec<&lint::BaselineIssue> = baseline_issues
        .iter()
        .filter(|b| !current_set.contains(b.identity.as_str()))
        .collect();
    BaselineDrift {
        new_issues,
        cleared,
        baseline_count: baseline_set.len(),
    }
}

/// How long `--watch` sleeps before the next cycle.
///
/// The interval is start-to-start: a cycle that took 20s of a 60s
/// interval sleeps 40s, so `--interval 60s` fires every ~60s rather
/// than every 60s-plus-however-long-the-fleet-scan-took. A cycle that
/// overran its interval sleeps zero and starts again immediately.
///
/// Takes the elapsed time as a `jiff::SignedDuration` so that the
/// clock-going-backwards case is decided here rather than by an
/// `unwrap_or_default()` at the call site: a negative elapsed means the
/// wall clock moved under us (NTP step, suspend/resume), and the safe
/// reading is "no time passed", i.e. sleep the whole interval.
pub(crate) fn watch_sleep(
    interval_secs: u64,
    cycle_elapsed: jiff::SignedDuration,
) -> std::time::Duration {
    std::time::Duration::from_secs(interval_secs)
        .saturating_sub(cycle_elapsed.try_into().unwrap_or_default())
}

/// Run one lint cycle: every region, every environment, the
/// account-level pass, and the `--fix` dispatch.
///
/// Extracted from `run`'s watch loop. The pure decision helpers here
/// were always testable — `lint_exit_code`, `should_post_webhook`,
/// `filter_issues`, `fix_may_dispatch` — and all three defects this
/// file has shipped lived in the WIRING between them, which no test
/// could reach because the loop built its own AWS clients inline.
///
/// `client_for` is that seam. Production passes
/// `AwsClient::with(None, region)`; a test passes a closure over mock
/// SDK clients and can then assert on the returned `CycleReport`
/// rather than on a process exit code. Extraction without this
/// parameter would have made the function shorter and no more
/// testable, which is a readability change wearing a defect-risk
/// argument — the two were worth separating.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_cycle<F, Fut>(
    regions: &[Option<String>],
    env_name: &Option<String>,
    disabled: &[String],
    probe_live: bool,
    fix: bool,
    yes: bool,
    severity_filter: Option<lint::Severity>,
    rule_filter: &[String],
    // Ambient and disk-derived state arrives as arguments so a test
    // touches neither the developer's config nor their environment —
    // which is what makes the wiring reachable at all.
    safety_cfg: &config::Config,
    fix_disabled: &[String],
    active_profile_for_safety: &Option<String>,
    // The fleet freeze, read before each env's fix and decided by the
    // shared gate: one declared while a long multi-region run is under
    // way stops the envs after it, as MCP re-checks after every approval
    // and a rollout between regions.
    freeze: &dyn Fn() -> Option<crate::freeze::FreezeMarker>,
    client_for: F,
    now: jiff::Timestamp,
) -> CycleReport
where
    F: Fn(Option<String>) -> Fut,
    Fut: std::future::Future<Output = color_eyre::eyre::Result<aws::AwsClient>>,
{
    let mut report = CycleReport::default();
    // Pure, so computed here rather than threaded in.
    let rules = lint::default_rules(disabled);
    let multi_region = regions.len() > 1;
    // For `--env NAME` across several regions: was NAME seen anywhere,
    // and did every region actually answer? See `env_not_found_anywhere`.
    let mut env_found = false;
    let mut every_region_answered = true;
    for region_opt in regions {
        // Through the seam, not `AwsClient::with` directly — the
        // latter is what made this loop unreachable from a test.
        let aws = match client_for(region_opt.clone()).await {
            Ok(c) => c,
            Err(e) => {
                let region_label = region_opt.as_deref().unwrap_or("default");
                report.degrade(format!(
                    "skipping region '{region_label}' — AwsClient::with: {e}"
                ));
                every_region_answered = false;
                continue;
            }
        };
        let envs = match aws.list_environments().await {
            Ok(envs) => envs,
            Err(e) => {
                let region_label = aws.context.region.as_str();
                report.degrade(format!(
                    "skipping region '{region_label}' — list_environments: {e}"
                ));
                every_region_answered = false;
                continue;
            }
        };
        // Per-region one-shot fetch for EBL008 (stale platform):
        // `ListAvailableSolutionStacks` is region-scoped + cheap
        // (single call, no pagination). On failure EBL008 is skipped
        // for the region rather than aborting lint — but the cycle is
        // DEGRADED, not clean.
        //
        // This was the twin of the EBL015 bug 0.44 fixed, 45 lines
        // apart in the same function and missed by the same pass. An
        // empty map makes `newer_stack_available` `None`, which makes
        // `StalePlatformVersion::applies` return `None` — so a run
        // whose stack listing never happened exited 0 and
        // `--baseline` snapshotted it as good. The comment here used
        // to justify it as "the same tolerance pattern the per-env
        // fetches use below"; those fetches degrade.
        //
        // The failure is carried in `Platforms`, and reported once for
        // the region below (`Platforms::report_once`) once the envs in
        // scope are known.
        let platforms =
            lint::inputs::Platforms::from_listing(aws.list_solution_stacks().await, |e| {
                e.to_string()
            });

        let targets: Vec<&aws::Environment> = match env_name.as_deref() {
            Some(name) => match envs.iter().find(|e| e.name == name) {
                Some(env) => {
                    env_found = true;
                    vec![env]
                }
                None => {
                    if multi_region {
                        report.notes.push(CycleNote::EnvNotInRegion {
                            env: name.to_string(),
                            region: aws.context.region.clone(),
                        });
                    } else {
                        report.usage_error =
                            Some(format!("env '{name}' not found in current context"));
                        return report;
                    }
                    continue;
                }
            },
            None => envs.iter().collect(),
        };
        // One failed listing is one degrade line for the region, naming
        // it — not one per env over the same cause — and only when an
        // env in scope could have had EBL008 fire.
        let platforms = platforms.report_once(
            targets
                .iter()
                .any(|e| lint::inputs::ebl008_could_fire(disabled, e)),
            |why| {
                let region_label = aws.context.region.as_str();
                report.degrade(format!("EBL008 skipped — region '{region_label}': {why}"));
            },
        );

        // EBL021 — the branch each env is on, from one listing for the
        // region. Lost coverage on failure, like EBL008 above: a run
        // whose listing never happened is not a clean one.
        if lint::inputs::ebl021_could_fire(disabled, targets.iter().copied()) {
            match lint::inputs::fetch_platform_lifecycle_issues(&aws, targets.iter().copied()).await
            {
                Ok(mut issues) => {
                    filter_issues(&mut issues, severity_filter, rule_filter);
                    if let Some(region) = region_opt {
                        for issue in &mut issues {
                            issue.fields.insert("region".into(), region.clone());
                        }
                    }
                    report.issues.extend(issues);
                }
                Err(e) => {
                    let region_label = aws.context.region.as_str();
                    report.degrade(format!("EBL021 skipped — region '{region_label}': {e}"));
                }
            }
        }

        for env in targets {
            // Fetch + build + run via the shared assembly path
            // (`fetch_env_lint_inputs` / `run_rules_for_env`) —
            // the same pair the MCP `lint` tool calls.
            let inputs = match fetch_env_lint_inputs(
                &aws,
                env,
                &platforms,
                probe_live,
                disabled,
                &safety_cfg.required_tags,
            )
            .await
            {
                Ok(inputs) => inputs,
                Err(e) => {
                    report.degrade(format!(
                        "skipping {} — fetch_env_option_settings: {e}",
                        env.name
                    ));
                    continue;
                }
            };
            // A probe that could not run is not a clean result. The
            // rule still skips — a failed probe must never become a
            // false positive — but silence here made an
            // AccessDenied on iam:SimulatePrincipalPolicy look
            // identical to a passing check, in output that gates CI.
            for w in &inputs.coverage_warnings {
                report.degrade(w.to_string());
            }
            let mut issues = run_rules_for_env(&rules, env, &inputs, &safety_cfg.required_tags);
            filter_issues(&mut issues, severity_filter, rule_filter);
            if let Some(region) = region_opt {
                for issue in &mut issues {
                    issue.fields.insert("region".into(), region.clone());
                }
            }

            if fix && !issues.is_empty() {
                // Only a real run asks: a `--dry-run` dispatches nothing
                // for a freeze to stop, and still shows its plan.
                let active_freeze = if yes { freeze() } else { None };
                match apply_fixes_for_env(
                    &aws,
                    env,
                    &inputs,
                    &issues,
                    &rules,
                    FixPolicy {
                        yes,
                        fix_disabled,
                        safety_cfg,
                        profile: active_profile_for_safety,
                        active_freeze,
                    },
                    &mut report.notes,
                )
                .await
                {
                    FixOutcome::Done => {}
                    FixOutcome::Failed => report.fix_dispatch_failed = true,
                    FixOutcome::Refused => report.fix_refused = true,
                }
            }

            report.issues.extend(issues);
        }

        // EBL015 — account-level pass (stale custom platforms) via
        // the assembly shared with the MCP lint tool. Outside the
        // per-env registry, so `lint.disable` is honoured here;
        // skipped when linting a single --env (the operator scoped
        // the run) and in the common zero-custom-platform account
        // the extra cost is one empty list call.
        if should_run_account_pass(env_name.is_some(), disabled) {
            // The cycle's clock, passed in. EBL015's staleness threshold is
            // date-dependent, so reading the wall clock here meant the
            // account-level pass could not be tested at a fixed time —
            // inside the function extracted to make the cycle testable.
            match fetch_stale_platform_issues(&aws, now).await {
                Ok((mut issues, warnings)) => {
                    // A branch whose `DescribePlatformVersion` failed
                    // is EBL015 coverage that did not happen, so it
                    // DEGRADES the cycle — the same reasoning the Err
                    // arm below carries, one level down.
                    //
                    // This printed and continued until 0.45. 0.44
                    // fixed the failure of the pass as a WHOLE; the
                    // per-branch one beside it was not, so a partial
                    // EBL015 failure still exited 0, the webhook
                    // stayed quiet, and `--baseline` snapshotted a run
                    // whose stale-platform check never ran for that
                    // branch. Gated on `!quiet`, which erased the only
                    // evidence — the exact pairing the `--quiet` bug
                    // taught, and which the Err arm's comment below
                    // already names.
                    //
                    // `every_degrade_goes_through_the_helper` cannot
                    // catch this class: it checks that sites which DO
                    // degrade use the helper, and is blind to a site
                    // that should and does not.
                    for w in warnings {
                        report.degrade(w.to_string());
                    }
                    filter_issues(&mut issues, severity_filter, rule_filter);
                    if let Some(region) = region_opt {
                        for issue in &mut issues {
                            issue.fields.insert("region".into(), region.clone());
                        }
                    }
                    report.issues.extend(issues);
                }
                Err(e) => {
                    // Through `degrade`, like every other fetch
                    // failure in this cycle. It printed and
                    // returned, so an EBL015 fetch failure left
                    // the cycle looking CLEAN: exit 0, and
                    // `--baseline` would snapshot a run whose
                    // account-level pass never happened. `--quiet`
                    // suppressed the only evidence, which is the
                    // exact pairing the `--quiet` bug taught
                    // (a non-zero exit with an empty log).
                    //
                    // `every_degrade_goes_through_the_helper`
                    // could not catch this: it checks that sites
                    // which DO degrade use the helper, and cannot
                    // see a site that should and does not.
                    report.degrade(format!("EBL015 skipped — ListPlatformVersions: {e}"));
                }
            }
        }
        // EBL022 / EBL023 — the region's version retention and quota, an
        // account pass like EBL015: skipped for a single --env, and lost
        // coverage degrades the cycle as EBL015's does.
        if env_name.is_none() {
            match fetch_version_retention_issues(&aws, disabled).await {
                None => {}
                Some(Ok((mut issues, gaps))) => {
                    for g in gaps {
                        report.degrade(g.to_string());
                    }
                    filter_issues(&mut issues, severity_filter, rule_filter);
                    if let Some(region) = region_opt {
                        for issue in &mut issues {
                            issue.fields.insert("region".into(), region.clone());
                        }
                    }
                    report.issues.extend(issues);
                }
                Some(Err(e)) => {
                    report.degrade(format!("EBL022/EBL023 skipped — DescribeApplications: {e}"))
                }
            }
        }
    }
    if let Some(msg) = env_not_found_anywhere(
        env_name.as_deref(),
        regions.len(),
        env_found,
        every_region_answered,
    ) {
        report.usage_error = Some(msg);
    }
    report
}

/// `--env NAME` across several regions, found in none of them: a usage
/// error, exactly as it is for one region.
///
/// Each region used to print "not in region X — skipping" (behind
/// `--quiet`) and move on, and nothing checked afterwards whether NAME
/// had turned up ANYWHERE. So a typo'd env in a multi-region CI gate
/// exited 0 with "No issues found".
///
/// Only when every region answered. If one could not be listed, NAME
/// may be there — the run is already degraded, and calling it a typo
/// would be a claim the evidence does not support. Single-region runs
/// return their usage error inside the loop, so this is `None` for
/// them. Shared by `lint` and `drift`, which had the same gap.
pub(crate) fn env_not_found_anywhere(
    env_name: Option<&str>,
    region_count: usize,
    found: bool,
    every_region_answered: bool,
) -> Option<String> {
    let name = env_name?;
    (region_count > 1 && !found && every_region_answered)
        .then(|| format!("env '{name}' not found in any of the {region_count} regions checked"))
}

/// `ebman lint` — run the diagnostic rule engine over the fleet.
///
/// Exit codes are `lint_exit_code`'s: 0 clean, 3 issues found, 1 a
/// degraded run (a region, env, input fetch or probe failed — so a
/// "clean" result is not full coverage) or a failed `--fix` dispatch,
/// and 2 a usage error. `--baseline` also exits 1 rather than snapshot
/// a degraded run.
pub async fn run(args: &[String]) -> Result<()> {
    let code = lint_body(
        args,
        || {
            let mut disabled: Vec<String> = config::load_lint_disables();
            disabled.extend(project::load_lint_disables_from_cwd());
            let mut fix_disabled: Vec<String> = config::load_lint_fix_disables();
            fix_disabled.extend(project::load_lint_fix_disables_from_cwd());
            LintSetup {
                disabled,
                fix_disabled,
                safety_cfg: config::load(),
                post_webhook: Box::new(|p| {
                    audit::fire_webhook(p.url, None, p.profile, p.region, p.detail, p.when)
                }),
            }
        },
        crate::cli::WriteEnv::real(),
        |region| aws::AwsClient::with(None, region),
        // `ctrl_c` panics outside a Tokio runtime, but `run` is
        // `#[tokio::main]`-driven so we're always inside one here.
        async {
            let _ = tokio::signal::ctrl_c().await;
        },
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
    .await;
    // Drain in-flight webhook POSTs (lint --fix audit fan-out,
    // --watch --webhook cycle posts, a freeze refusal's) before the
    // process ends — fire-and-forget tasks are cancelled at runtime
    // drop.
    if code != 0 {
        crate::cli::exit_after_drain(code).await;
    }
    crate::cli::drain_before_return().await;
    Ok(())
}

/// What `ebman lint` reads from the operator's machine before it starts:
/// the disabled rules and fixes (config and project) and the safety
/// config; and where a `--watch --webhook` cycle's post goes. The profile
/// and the freeze come in its [`crate::cli::WriteEnv`], as every write
/// body's do.
pub(crate) struct LintSetup {
    pub disabled: Vec<String>,
    pub fix_disabled: Vec<String>,
    pub safety_cfg: config::Config,
    /// `audit::fire_webhook` in production, which POSTs. A seam because
    /// what decides a post (the change guard, the degraded suppression)
    /// lives in the body, and a test cannot reach it through a real POST.
    pub post_webhook: Box<dyn Fn(&WebhookPost<'_>) + Send + Sync>,
}

/// One `--watch --webhook` post: a cycle whose findings changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WebhookPost<'a> {
    pub url: &'a str,
    pub profile: Option<&'a str>,
    /// The cycle's region, `multi` across several, or `default`.
    pub region: &'a str,
    /// [`webhook_summary`] of the cycle's findings.
    pub detail: &'a str,
    pub when: &'a str,
}

/// `ebman lint`'s whole behaviour against its setup (loaded once the
/// flags parse: a usage error reads no config and prints none of its
/// warnings), its [`crate::cli::WriteEnv`] (the profile, and the freeze
/// read up front and again before each env's fix; lint decides with its
/// setup's config, not the env's gate), a region → client factory, the
/// `--watch` stop signal (Ctrl-C) and writers. Returns the exit code.
pub(crate) async fn lint_body<G, F, Fut>(
    args: &[String],
    setup: impl FnOnce() -> LintSetup,
    write_env: crate::cli::WriteEnv<G>,
    client_for: F,
    stop: impl std::future::Future<Output = ()>,
    out: &mut dyn std::io::Write,
    err: &mut dyn std::io::Write,
) -> i32
where
    F: Fn(Option<String>) -> Fut,
    Fut: std::future::Future<Output = color_eyre::eyre::Result<aws::AwsClient>>,
{
    let LintArgs {
        env_name,
        regions,
        json,
        quiet,
        severity_filter,
        rule_filter,
        fix,
        // `dry_run` is consumed entirely by the parser's validation
        // (--fix needs --yes XOR --dry-run); the apply path below keys
        // on `yes` alone, so it isn't bound here.
        dry_run: _,
        yes,
        watch,
        interval_secs,
        baseline_write,
        baseline_against,
        probe_live,
        webhook,
    } = match parse_lint_args(args) {
        Ok(parsed) => parsed,
        Err(msg) => {
            let _ = writeln!(err, "{msg}");
            return 2;
        }
    };
    let setup = setup();
    let LintSetup {
        disabled,
        fix_disabled,
        safety_cfg,
        post_webhook,
    } = &setup;
    let active_profile_for_safety = &write_env.ambient_profile;
    // Read up front, and again before each env's fix: a freeze declared
    // part-way through stops the envs after it.
    let freeze = || write_env.freeze.active();
    // `run_cycle` computes its own; this one is for the printing
    // and baseline branches below.
    let multi_region = regions.len() > 1;
    // Cross-process fleet freeze: a real fix dispatch (--fix --yes)
    // must refuse while a live TUI session holds :freeze-deploys /
    // :incident, or `ebman freeze` is in force (a --dry-run plans
    // nothing, so it stays allowed). Up front so a run frozen from the
    // start refuses without AWS; a freeze declared later is the cycle's,
    // per env.
    if fix && yes {
        if let Some(reason) = crate::cli::freeze_refuses_run(
            safety_cfg,
            active_profile_for_safety,
            freeze(),
            crate::verb::Verb::SetOption.audit_label(),
        ) {
            let _ = writeln!(err, "ebman lint --fix: refusing — {reason}");
            return 3;
        }
    }
    if webhook.is_some() {
        // CLI mode installs no tracing subscriber — route webhook
        // delivery failures to stderr so a broken URL isn't silent.
        audit::webhook_errors_to_stderr();
    }

    // `--watch` wraps the existing one-shot body in a polling loop
    // that emits each cycle's issues and sleeps `interval_secs`.
    // Ctrl-C breaks; the exit code reflects the LAST cycle's state
    // so a clean shutdown after a clean cycle exits 0, after a
    // dirty cycle exits 3.
    // Tracks the most-recent cycle's "no issues found" state.
    // Initialised here so the post-loop exit-code branch can read
    // it even if the loop somehow exits without running a full
    // cycle (currently impossible — the unconditional first
    // iteration always sets it — but the initial value keeps the
    // borrow checker honest and documents the invariant).
    let mut last_cycle_clean;
    // Tracks whether the most-recent cycle skipped any region/env on
    // a fetch failure. A degraded "clean" run must exit 1 (the
    // documented AWS-error code), not 0 — expired credentials in a
    // CI gate previously produced a silent green pass.
    let mut last_cycle_degraded;
    // Survives the watch loop the same way `last_cycle_degraded` does.
    // This was a process-global `AtomicBool` written three loops deep
    // and read once at exit — a static only because the failure had no
    // other way out of the nesting. The report carries it out, so the
    // static dissolves.
    let mut last_fix_failed = false;
    // Sticky the same way, for the same reason.
    let mut last_fix_refused = false;
    // `--webhook` change-guard: identity set of the last cycle POSTed.
    // `None` until the first cycle, so the first findings (or first
    // clean state) always fire once.
    let mut last_webhook_identities: Option<std::collections::BTreeSet<String>> = None;
    // One ctrl_c future for the whole watch loop: creating a fresh
    // stream each iteration loses a SIGINT delivered mid-cycle (the
    // first ctrl_c() call overrides SIGINT's default disposition for
    // the process lifetime, and no listener is live while a cycle's
    // AWS fetches run — the keypress was silently swallowed).
    tokio::pin!(stop);
    loop {
        let cycle_started = jiff::Timestamp::now();
        if watch && !quiet && !json {
            let _ = writeln!(out, "--- {} ---", crate::util::rfc3339(cycle_started));
        }
        let report = run_cycle(
            &regions,
            &env_name,
            disabled,
            probe_live,
            fix,
            yes,
            severity_filter,
            &rule_filter,
            safety_cfg,
            fix_disabled,
            active_profile_for_safety,
            &freeze,
            &client_for,
            cycle_started,
        )
        .await;
        // What the cycle has to say, before its findings, as when it
        // printed them itself.
        let _ = render_notes(&report.notes, quiet, json, out, err);

        // The cycle reports a usage error; the body owns the exit
        // code, 2, as it did when the cycle exited itself.
        if let Some(msg) = report.usage_error.as_deref() {
            let _ = writeln!(err, "ebman lint: {msg}");
            return 2;
        }

        // `--webhook URL` (watch mode): POST the cycle's findings when
        // the issue SET changed since the last post — a 60s interval
        // must not re-page the channel with the same three warnings
        // every minute, but a new issue (or the all-clear) should land
        // immediately. Identity comes from `lint::issue_identity`, the
        // same key the baseline machinery uses.
        if let Some(url) = webhook.as_deref() {
            if report.degraded() {
                // Incomplete data: don't page, don't move the baseline.
                // The next full cycle compares against the last GOOD
                // state, so a real change during the outage still fires.
                if !quiet {
                    let _ = writeln!(
                        err,
                        "warning: cycle degraded (fetch failures) — webhook suppressed"
                    );
                }
            } else {
                let identities: std::collections::BTreeSet<String> =
                    report.issues.iter().map(lint::issue_identity).collect();
                // A first cycle that's already clean posts nothing —
                // the all-clear body claims issues cleared, and none
                // did. Only a change from a KNOWN previous state (or
                // first findings) is worth a page.
                if should_post_webhook(last_webhook_identities.as_ref(), &identities) {
                    post_webhook(&WebhookPost {
                        url,
                        profile: active_profile_for_safety.as_deref(),
                        region: if multi_region {
                            "multi"
                        } else {
                            regions[0].as_deref().unwrap_or("default")
                        },
                        detail: &webhook_summary(&report.issues),
                        when: &crate::util::rfc3339(cycle_started),
                    });
                }
                last_webhook_identities = Some(identities);
            }
        }

        // Baseline modes (write / diff) handle their own output
        // shape; skip the standard text/json render in those paths.
        let baseline_mode = baseline_write.is_some() || baseline_against.is_some();
        if !quiet && !baseline_mode {
            if json {
                let _ = writeln!(
                    out,
                    "{}",
                    lint::render_report_json(&report.issues, &report.degrade_reasons)
                );
            } else if report.issues.is_empty() {
                let _ = writeln!(out, "✓ No issues found");
            } else {
                for issue in &report.issues {
                    let sev = issue.severity.as_str();
                    let env_str = issue.env_name.as_deref().unwrap_or("-");
                    if multi_region {
                        let region = issue
                            .fields
                            .get("region")
                            .map(String::as_str)
                            .unwrap_or("-");
                        let _ = writeln!(
                            out,
                            "{region}\t{sev}\t{}\t{env_str}\t{}",
                            issue.rule_id, issue.title
                        );
                    } else {
                        let _ =
                            writeln!(out, "{sev}\t{}\t{env_str}\t{}", issue.rule_id, issue.title);
                    }
                    if let Some(s) = &issue.suggestion {
                        let _ = writeln!(out, "\t→ {s}");
                    }
                }
            }
            let _ = out.flush();
        }

        // --baseline FILE: snapshot current issues to disk, exit 0.
        // Operators use this once when adopting `ebman lint` on a
        // fleet with existing warnings — grandfathers them so
        // subsequent runs only flag NEW issues.
        if let Some(path) = baseline_write.as_deref() {
            // A degraded run (skipped regions/envs) has an incomplete
            // issue set — snapshotting it would silently grandfather
            // whatever the outage hid, and the next --against-baseline
            // run would report the reappeared issues as NEW (or worse,
            // a fully-failed run writes an empty baseline).
            if report.degraded() {
                let _ = writeln!(
                    err,
                    "ebman lint --baseline: refusing to snapshot a degraded run \
                     (fetch failures above) — fix access and re-run"
                );
                return 1;
            }
            let body = lint::render_issues_json(&report.issues);
            if let Err(e) = std::fs::write(path, &body) {
                let _ = writeln!(err, "ebman lint --baseline: write {path}: {e}");
                return 1;
            }
            if !quiet {
                let _ = writeln!(
                    err,
                    "ebman lint --baseline: wrote {} issue(s) to {path}",
                    report.issues.len()
                );
            }
            last_cycle_clean = true; // snapshot ALWAYS exits 0
        } else if let Some(path) = baseline_against.as_deref() {
            // --against-baseline FILE: diff current issues against
            // the snapshot. NEW issues exit 3; CLEARED issues are
            // informational. Composes with --json (emits a single
            // {new:[...],cleared:[...]} blob).
            let baseline_text = match std::fs::read_to_string(path) {
                Ok(t) => t,
                Err(e) => {
                    let _ = writeln!(err, "ebman lint --against-baseline: read {path}: {e}");
                    return 1;
                }
            };
            let baseline_issues = match lint::parse_baseline(&baseline_text) {
                Ok(v) => v,
                Err(e) => {
                    let _ = writeln!(err, "ebman lint --against-baseline: {e}");
                    return 1;
                }
            };
            let BaselineDrift {
                new_issues,
                cleared,
                baseline_count,
            } = baseline_drift(&report.issues, &baseline_issues);

            if !quiet {
                if json {
                    let _ = writeln!(out, "{}", baseline_diff_json(&new_issues, &cleared));
                } else {
                    if new_issues.is_empty() && cleared.is_empty() {
                        let _ = writeln!(
                            out,
                            "✓ No drift vs baseline ({baseline_count} issues stable)"
                        );
                    }
                    for issue in &new_issues {
                        let sev = issue.severity.as_str();
                        let env_str = issue.env_name.as_deref().unwrap_or("-");
                        let _ = writeln!(
                            out,
                            "+ NEW\t{sev}\t{}\t{env_str}\t{}",
                            issue.rule_id, issue.title
                        );
                    }
                    for b in &cleared {
                        let env_str = b.env_name.as_deref().unwrap_or("-");
                        let _ = writeln!(out, "✓ CLEARED\t{}\t{env_str}\t{}", b.rule_id, b.title);
                    }
                }
                let _ = out.flush();
            }

            last_cycle_clean = new_issues.is_empty();
        } else {
            last_cycle_clean = report.issues.is_empty();
        }
        last_cycle_degraded = report.degraded();
        // Sticky across cycles: a `--watch` run whose fix failed once
        // must not exit 0 because a later cycle had nothing to fix.
        // The static behaved this way by accident of being global;
        // here it is deliberate.
        last_fix_failed |= report.fix_dispatch_failed;
        last_fix_refused |= report.fix_refused;

        if !watch {
            break;
        }
        // Sleep `interval_secs` or break on Ctrl-C — whichever
        // fires first.
        tokio::select! {
            _ = &mut stop => {
                if !quiet && !json {
                    let _ = writeln!(err, "(watch interrupted)");
                }
                break;
            }
            _ = tokio::time::sleep(
                // Interval is start-to-start: subtract the cycle's own
                // duration so `--interval 60s` fires every ~60s, not
                // 60s + however long the fleet scan took.
                watch_sleep(interval_secs, jiff::Timestamp::now() - cycle_started),
            ) => {}
        }
    }

    lint_exit_code(
        fix,
        last_fix_failed,
        last_fix_refused,
        last_cycle_degraded,
        last_cycle_clean,
    )
}

/// Plan and dispatch `--fix` for one environment. Returns whether a
/// dispatch failed or a `--yes` run was refused, which is what decides
/// `lint`'s exit code.
///
/// Extracted from `run_cycle` in 0.45. It was ~170 lines inline and
/// the seam's tests could not reach any of it: `run_with` hardcoded
/// `fix = false`, so the refusal accounting and the dispatch-failure
/// flag were exactly as untested after the extraction that was
/// supposed to expose them as before it. `fix_dispatch_failed` was
/// asserted once, as `false`.
async fn apply_fixes_for_env(
    aws: &aws::AwsClient,
    env: &aws::Environment,
    inputs: &EnvLintInputs,
    issues: &[lint::Issue],
    rules: &[Box<dyn lint::Rule>],
    policy: FixPolicy<'_>,
    notes: &mut Vec<CycleNote>,
) -> FixOutcome {
    let FixPolicy {
        yes,
        fix_disabled,
        safety_cfg,
        profile: active_profile_for_safety,
        active_freeze,
    } = policy;
    // The client's resolved region, not the `--regions` label: without
    // `--regions` the label was `None`, so every single-region fix was
    // audited as `region=default` — a region that does not exist.
    let region_label = aws.context.region.clone();
    // Rebuild the (cheap, borrowing) context for the
    // fix pass — `run_rules_for_env` consumed its own.
    let ctx = build_lint_context(env, inputs, &safety_cfg.required_tags);
    let mut to_set: Vec<(String, String, String)> = Vec::new();
    let mut planned: Vec<(String, lint::FixAction)> = Vec::new();
    let mut planned_set_indices: Vec<usize> = Vec::new();
    // Held until the gate has had its say: a refused env reports the
    // refusal alone, as it did when the gate ran first.
    let mut plan_notes: Vec<CycleNote> = Vec::new();
    for issue in issues {
        if fix_disabled.contains(&issue.rule_id) {
            plan_notes.push(CycleNote::FixDisabled {
                rule: issue.rule_id.clone(),
                env: env.name.clone(),
            });
            continue;
        }
        let Some(rule) = rules.iter().find(|r| r.id() == issue.rule_id) else {
            continue;
        };
        let Some(action) = rule.fix(&ctx) else {
            plan_notes.push(CycleNote::NoFix {
                rule: issue.rule_id.clone(),
                env: env.name.clone(),
            });
            continue;
        };
        if let lint::FixAction::SetOption {
            namespace,
            name,
            value,
            ..
        } = &action
        {
            planned_set_indices.push(planned.len());
            to_set.push((namespace.clone(), name.clone(), value.clone()));
        }
        planned.push((issue.rule_id.clone(), action));
    }
    // Asked only when something would be set: a pinned or frozen env
    // whose findings are all manual, fix-disabled or fixless was refused
    // and audited, and exited 3, every run, for a write that was never
    // going to happen.
    //
    // Through the shared gate, freeze included. It was passed `None`
    // here once, with the freeze checked only up front, so a freeze
    // declared during a long run fixed every env after it. Each env the
    // freeze stops is refused, audited and named, and the run goes on
    // linting.
    //
    // A `--dry-run` preview goes through the pure half: it dispatched
    // nothing, so filing `stage=refused` would fill the log with
    // refusals of writes that were never going to happen. Same
    // reasoning the exit-code branch below already applies.
    let refusal = if to_set.is_empty() {
        None
    } else if yes {
        crate::cli::write_refusal(
            safety_cfg,
            &env.name,
            active_profile_for_safety,
            active_freeze,
            Some(aws.context.region.as_str()),
            // The label the fix DISPATCH logs, so a
            // refusal correlates with it under `ebman
            // audit --action SetOption`.
            crate::verb::Verb::SetOption.audit_label(),
        )
    } else {
        crate::cli::write_refusal_unaudited(
            safety_cfg,
            &env.name,
            active_profile_for_safety,
            None,
            &crate::config::RoleCheck::NotAsked,
        )
        .map(|(_, message, _)| message)
    };
    if let Some(reason) = refusal {
        notes.push(CycleNote::FixRefused { reason });
        // Only a real (--yes) run counts the refusal — a --dry-run
        // preview dispatched nothing and must not exit 3. The extraction
        // first returned the refusal unconditionally, which would have
        // failed a refused preview. Caught by clippy noticing the
        // assignment it made dead.
        return if yes {
            FixOutcome::Refused
        } else {
            FixOutcome::Done
        };
    }
    notes.extend(plan_notes);
    for (rule_id, action) in &planned {
        notes.push(match action {
            lint::FixAction::SetOption { description, .. } => CycleNote::FixPlanned {
                rule: rule_id.clone(),
                env: env.name.clone(),
                description: description.clone(),
            },
            lint::FixAction::Manual { instructions } => CycleNote::FixManual {
                rule: rule_id.clone(),
                env: env.name.clone(),
                instructions: instructions.clone(),
            },
        });
    }
    if fix_may_dispatch(yes, to_set.len()) {
        match aws
            .update_env_option_settings(&env.name, &to_set, &[])
            .await
        {
            Ok(()) => {
                for &idx in &planned_set_indices {
                    let (rule_id, action) = &planned[idx];
                    if let lint::FixAction::SetOption {
                        namespace,
                        name,
                        value,
                        ..
                    } = action
                    {
                        audit::append_lint_fix(
                            &region_label,
                            &env.name,
                            rule_id,
                            namespace,
                            name,
                            value,
                            None,
                        );
                    }
                }
                notes.push(CycleNote::FixApplied {
                    env: env.name.clone(),
                    count: planned_set_indices.len(),
                });
            }
            Err(e) => {
                notes.push(CycleNote::FixFailed {
                    env: env.name.clone(),
                    region: region_label.clone(),
                    error: e.to_string(),
                });
                let err_str = e.to_string();
                for &idx in &planned_set_indices {
                    let (rule_id, action) = &planned[idx];
                    if let lint::FixAction::SetOption {
                        namespace,
                        name,
                        value,
                        ..
                    } = action
                    {
                        audit::append_lint_fix(
                            &region_label,
                            &env.name,
                            rule_id,
                            namespace,
                            name,
                            value,
                            Some(&err_str),
                        );
                    }
                }
                return FixOutcome::Failed;
            }
        }
    }
    FixOutcome::Done
}

/// What decides an env's fix pass: whether it is real (`--yes`) or a
/// preview, the rules it may not fix, and the gate's inputs — the safety
/// config, the profile the pins resolve against, and the freeze as it
/// stood just before this env.
struct FixPolicy<'a> {
    yes: bool,
    fix_disabled: &'a [String],
    safety_cfg: &'a config::Config,
    profile: &'a Option<String>,
    active_freeze: Option<crate::freeze::FreezeMarker>,
}

/// How one env's fix pass ended, for the exit code.
#[derive(Debug, PartialEq, Eq)]
enum FixOutcome {
    /// Dispatched, previewed, or nothing to do.
    Done,
    /// The dispatch failed: exit 1.
    Failed,
    /// A real run the gate refused: exit 3.
    Refused,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn bare_lint_has_sane_defaults() {
        let p = parse_lint_args(&argv(&["lint"])).unwrap();
        assert_eq!(p.regions, vec![None]);
        assert_eq!(p.interval_secs, 60);
        assert!(!p.json && !p.quiet && !p.fix && !p.watch);
        assert!(p.severity_filter.is_none() && p.rule_filter.is_empty());
        assert!(p.baseline_write.is_none() && p.baseline_against.is_none());
    }

    #[test]
    fn collects_filters_and_flags() {
        let p = parse_lint_args(&argv(&[
            "lint",
            "--env",
            "prod",
            "--json",
            "--quiet",
            "--severity",
            "warn",
            "--rules",
            "EBL001, EBL004 ,EBL019",
        ]))
        .unwrap();
        assert_eq!(p.env_name.as_deref(), Some("prod"));
        assert!(p.json && p.quiet);
        assert_eq!(p.severity_filter, Some(lint::Severity::Warn));
        // CSV split + trimmed.
        assert_eq!(p.rule_filter, vec!["EBL001", "EBL004", "EBL019"]);
    }

    #[test]
    fn unknown_flag_and_severity_are_usage_errors() {
        assert!(parse_lint_args(&argv(&["lint", "--bogus"]))
            .unwrap_err()
            .contains("unknown flag"));
        assert!(parse_lint_args(&argv(&["lint", "--severity", "loud"]))
            .unwrap_err()
            .contains("unknown severity"));
    }

    #[test]
    fn baseline_flag_requires_a_path_not_another_flag() {
        // value-flag that swallows the next token must reject a flag
        // sitting where the path should be (the `--baseline --json` trap).
        let err = parse_lint_args(&argv(&["lint", "--baseline", "--json"])).unwrap_err();
        assert!(err.contains("--baseline expects a file path"), "got: {err}");
        // ...and a totally missing value is the same class of error.
        let err2 = parse_lint_args(&argv(&["lint", "--baseline"])).unwrap_err();
        assert!(
            err2.contains("--baseline expects a file path"),
            "got: {err2}"
        );
    }

    #[test]
    fn interval_accepts_bare_seconds_and_durations_rejects_zero_and_garbage() {
        assert_eq!(
            parse_lint_args(&argv(&["lint", "--interval", "30"]))
                .unwrap()
                .interval_secs,
            30
        );
        assert_eq!(
            parse_lint_args(&argv(&["lint", "--interval", "5m"]))
                .unwrap()
                .interval_secs,
            300
        );
        assert!(parse_lint_args(&argv(&["lint", "--interval", "0"]))
            .unwrap_err()
            .contains("must be > 0"));
        assert!(parse_lint_args(&argv(&["lint", "--interval", "soon"]))
            .unwrap_err()
            .contains("expects seconds"));
        // The docs' own example form — rejected until the 0.26
        // max-review added the seconds unit to parse_window_ms.
        assert_eq!(
            parse_lint_args(&argv(&["lint", "--interval", "60s"]))
                .unwrap()
                .interval_secs,
            60
        );
    }

    #[test]
    fn value_flags_reject_missing_or_flag_values() {
        // A trailing --env on `--fix --yes` used to silently widen
        // scope to the whole fleet; --rules eating --json used to
        // filter every issue out and exit 0.
        assert!(parse_lint_args(&argv(&["lint", "--fix", "--yes", "--env"]))
            .unwrap_err()
            .contains("--env expects"));
        assert!(parse_lint_args(&argv(&["lint", "--env", "--json"]))
            .unwrap_err()
            .contains("got flag"));
        assert!(parse_lint_args(&argv(&["lint", "--rules", "--json"]))
            .unwrap_err()
            .contains("got flag"));
        assert!(parse_lint_args(&argv(&["lint", "--rules", " , "]))
            .unwrap_err()
            .contains("no rule ids"));
        assert!(parse_lint_args(&argv(&["lint", "--regions"]))
            .unwrap_err()
            .contains("--regions expects"));
        assert!(parse_lint_args(&argv(&["lint", "--interval", "--watch"]))
            .unwrap_err()
            .contains("got flag"));
    }

    #[test]
    fn fix_requires_yes_or_dry_run() {
        // --fix alone is a usage error: it must pick apply (--yes) or
        // preview (--dry-run) explicitly.
        assert!(parse_lint_args(&argv(&["lint", "--fix"]))
            .unwrap_err()
            .contains("requires --yes"));
        // --fix --yes and --fix --dry-run both parse.
        assert!(
            parse_lint_args(&argv(&["lint", "--fix", "--yes"]))
                .unwrap()
                .fix
        );
        assert!(
            parse_lint_args(&argv(&["lint", "--fix", "--dry-run"]))
                .unwrap()
                .dry_run
        );
        // ...but not both at once.
        assert!(
            parse_lint_args(&argv(&["lint", "--fix", "--yes", "--dry-run"]))
                .unwrap_err()
                .contains("mutually exclusive")
        );
    }

    #[test]
    fn mutually_exclusive_mode_combinations_are_rejected() {
        assert!(
            parse_lint_args(&argv(&["lint", "--watch", "--fix", "--yes"]))
                .unwrap_err()
                .contains("--watch and --fix")
        );
        assert!(parse_lint_args(&argv(&[
            "lint",
            "--baseline",
            "b.json",
            "--against-baseline",
            "a.json"
        ]))
        .unwrap_err()
        .contains("mutually exclusive"));
        assert!(
            parse_lint_args(&argv(&["lint", "--baseline", "b.json", "--fix", "--yes"]))
                .unwrap_err()
                .contains("incompatible with --fix")
        );
    }

    #[test]
    fn empty_regions_csv_is_usage_error() {
        let err = parse_lint_args(&argv(&["lint", "--regions", " , "])).unwrap_err();
        assert!(err.contains("--regions list is empty"), "got: {err}");
    }

    #[test]
    fn probe_live_flag_parses() {
        let p = parse_lint_args(&argv(&["lint", "--probe-live"])).unwrap();
        assert!(p.probe_live);
        let p = parse_lint_args(&argv(&["lint"])).unwrap();
        assert!(!p.probe_live);
    }

    #[test]
    fn webhook_requires_watch_and_a_real_url() {
        let p = parse_lint_args(&argv(&[
            "lint",
            "--watch",
            "--webhook",
            "https://hooks.example/x",
        ]))
        .unwrap();
        assert_eq!(p.webhook.as_deref(), Some("https://hooks.example/x"));
        // Without --watch: usage error (one-shot runs print findings).
        let err =
            parse_lint_args(&argv(&["lint", "--webhook", "https://hooks.example/x"])).unwrap_err();
        assert!(err.contains("--watch"), "got: {err}");
        // Value-flag trap: a following flag is not a URL.
        let err = parse_lint_args(&argv(&["lint", "--watch", "--webhook", "--json"])).unwrap_err();
        assert!(err.contains("expects a URL"), "got: {err}");
        let err = parse_lint_args(&argv(&["lint", "--watch", "--webhook"])).unwrap_err();
        assert!(err.contains("expects a URL"), "got: {err}");
    }

    #[test]
    fn run_rules_for_env_wires_inputs_through_the_context() {
        // EBL017 fires on a bare env (managed actions absent) —
        // proves the shared builder produces a working context.
        let env = aws::Environment {
            name: "prod".into(),
            application: "shop".into(),
            status: "Ready".into(),
            health: "Green".into(),
            platform: "Node.js 20".into(),
            solution_stack: String::new(),
            platform_version: String::new(),
            tier: "Web".into(),
            cname: "prod.example.com".into(),
            version_label: "b1".into(),
            arn: None,
            updated: Some(jiff::Timestamp::now()),
            id: None,
            region: None,
        };
        let rules = lint::default_rules(&[]);
        let bare = EnvLintInputs::bare(vec![]);
        let issues = run_rules_for_env(&rules, &env, &bare, &[]);
        assert!(issues.iter().any(|i| i.rule_id == "EBL017"));
        // Probe inputs reach EBL016 / EBL018 through the same path
        // (the env is prod-named, so the WAF signal fires).
        let probed = EnvLintInputs {
            probe_failure: Some("HTTP 503".into()),
            waf_missing: Some(true),
            ..EnvLintInputs::bare(vec![])
        };
        let issues = run_rules_for_env(&rules, &env, &probed, &[]);
        assert!(issues.iter().any(|i| i.rule_id == "EBL016"));
        assert!(issues.iter().any(|i| i.rule_id == "EBL018"));
    }

    #[test]
    fn webhook_summary_caps_and_handles_all_clear() {
        assert!(webhook_summary(&[]).contains("clean"));
        let mk = |n: usize| lint::Issue {
            rule_id: format!("EBL00{n}"),
            severity: lint::Severity::Warn,
            env_name: Some(format!("env-{n}")),
            title: format!("issue {n}"),
            detail: String::new(),
            suggestion: None,
            fields: Default::default(),
        };
        let issues: Vec<lint::Issue> = (1..=7).map(mk).collect();
        let s = webhook_summary(&issues);
        assert!(s.starts_with("lint: 7 issue(s)"), "got: {s}");
        assert!(s.contains("EBL001 env-1: issue 1"), "got: {s}");
        assert!(s.contains("…and 2 more"), "got: {s}");
        assert!(!s.contains("issue 6"), "cap at 5, got: {s}");
    }
}

/// `env_not_found_anywhere`, shared by `lint` and `drift`.
#[cfg(test)]
mod env_not_found {
    use super::env_not_found_anywhere as f;

    #[test]
    fn a_name_found_nowhere_across_answering_regions_is_an_error() {
        let msg = f(Some("typo-env"), 3, false, true).expect("usage error");
        assert!(
            msg.contains("typo-env") && msg.contains("3 regions"),
            "{msg}"
        );
    }

    #[test]
    fn found_anywhere_is_not_an_error() {
        assert!(f(Some("real"), 3, true, true).is_none());
    }

    #[test]
    fn a_region_that_did_not_answer_withholds_the_verdict() {
        assert!(f(Some("maybe"), 3, false, false).is_none());
    }

    /// One region reports its usage error inside the loop; this must not
    /// report a second one.
    #[test]
    fn a_single_region_run_is_left_to_the_loop() {
        assert!(f(Some("typo"), 1, false, true).is_none());
    }

    #[test]
    fn no_env_asked_for_is_never_an_error() {
        assert!(f(None, 3, false, true).is_none());
    }
}

#[cfg(test)]
mod degrade_guard {
    /// Every degrade must go through `degrade`, so that printing the
    /// reason, keeping it for `--json`, and setting the flag cannot come
    /// apart again.
    ///
    /// They were three separate statements and two kept getting missed:
    /// all four sites gated the message on `!quiet` while still setting
    /// the flag, giving a non-zero exit with an empty log, and none
    /// reached the JSON payload. Consolidating fixed today's four; this
    /// stops the fifth being written the old way.
    ///
    /// Two things about HOW it scans, both learned the hard way in this
    /// codebase. The needle is assembled from fragments rather than
    /// written as one literal, because a guard whose own source contains
    /// what it searches for finds itself — the first version of this
    /// test failed with three matches, all of them its own doc comment,
    /// scan line and failure message. And it stops at the test module,
    /// so a future test that quotes the pattern cannot trip it either.
    #[test]
    fn every_degrade_goes_through_the_helper() {
        // Production source only. Was `src.find("#[cfg(test)]")` and a
        // prefix slice — which truncates at the first INLINE
        // `#[cfg(test)]` item, not at the test module, and so reported
        // clean over whatever followed. `production_half` excises test
        // modules wherever they appear and keeps the rest.
        let prod = crate::tests::scan::production_source("cli/lint.rs");
        let prod = prod.as_str();
        // A fetch failure that prints and returns is invisible to the
        // check below.
        //
        // That check asks whether every site which DEGRADES uses the
        // helper. It cannot ask whether every site that SHOULD degrade
        // does — and one did not: the EBL015 account-pass arm printed
        // `warning: EBL015 skipped` behind `!quiet` and left the cycle
        // looking clean, so the run exited 0, `--baseline` would have
        // snapshotted it, and `--quiet` suppressed the only evidence.
        //
        // This looks for the shape: a `warning: ... skipped` written
        // straight to stderr rather than through `degrade`, which
        // prints that prefix itself. Crude — it cannot know which
        // failures are load-bearing — but it catches the one that
        // happened, which is this repo's standard for a guard.
        // By STATEMENT, not by line. The line version matched
        // `eprintln!("warning:` and `skipped` on one line — which is
        // how the EBL015 instance happened to be written, and is NOT
        // how rustfmt writes one. A hundred-character warning wraps,
        // the two needles land on different lines, and the guard sees
        // nothing. The EBL008 twin sat 45 lines from the fixed site,
        // in this shape, through the release that claimed to close it.
        let lines: Vec<&str> = prod.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let stripped = crate::tests::scan::strip_line_comment(line);
            if !stripped.contains("eprintln!(") {
                continue;
            }
            let mut stmt = String::new();
            for l in lines.iter().skip(i).take(6) {
                stmt.push_str(crate::tests::scan::strip_line_comment(l));
                if crate::tests::scan::strip_line_comment(l)
                    .trim_end()
                    .ends_with(';')
                {
                    break;
                }
            }
            if stmt.contains("warning:") && stmt.contains("skipped") {
                panic!(
                    "line {}: a skipped fetch is printed directly rather than passed \
                     to `degrade`, so the cycle still reports clean and --baseline \
                     will snapshot it: {}",
                    i + 1,
                    stmt.trim()
                );
            }
        }

        // The degraded state must stay DERIVED, never stored.
        //
        // This used to check that the helper set a flag, and that
        // nothing assigned that flag directly — policing a drift that
        // could still happen, because the flag and the reason were two
        // things. They are one thing now: `degraded()` reads the
        // reasons, so a cycle cannot be degraded without saying why,
        // and cannot say why without being degraded. Reintroducing a
        // stored flag is what this guards.
        // Scoped to the STRUCT. `lint_exit_code` takes a `degraded:
        // bool` parameter, which is fine — it is told the answer. What
        // must not exist is a field storing it next to the reasons.
        let decl = prod
            .split("pub(crate) struct CycleReport {")
            .nth(1)
            .and_then(|r| r.split('}').next())
            .expect("CycleReport is declared here");
        // Comments stripped: a field's own doc comment says "Distinct
        // from degraded", and a raw search reads that as the field it
        // forbids. Third time this week a source guard has matched
        // prose — `strip_line_comment` exists for exactly this and
        // handles a `//` inside a string literal, which hand-rolled
        // strippers here did not.
        let decl: String = decl
            .lines()
            .map(crate::tests::scan::strip_line_comment)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !decl.contains("degraded"),
            "the degraded state must be DERIVED from `degrade_reasons`, not stored \
             beside them — a stored flag can disagree with the reasons, which is how \
             a run exited non-zero with an empty log: {decl}"
        );
        let derived = prod
            .split("fn degraded(&self) -> bool {")
            .nth(1)
            .expect("`CycleReport::degraded` must exist");
        assert!(
            derived[..derived.find("\n    }").unwrap_or(derived.len())]
                .contains("degrade_reasons.is_empty()"),
            "`degraded()` must read the reasons, or it is a stored flag wearing a \
             method's clothes"
        );

        // And the recorder must still do both halves.
        let helper = prod
            .split("fn degrade(&mut self, reason: String) {")
            .nth(1)
            .expect("`CycleReport::degrade` must exist");
        let body = &helper[..helper.find("\n    }").unwrap_or(helper.len())];
        assert!(
            body.contains("CycleNote::Degraded"),
            "degrade must record the reason for the operator (render_notes prints it)"
        );
        assert!(
            body.contains("push(reason)"),
            "degrade must keep the reason for --json"
        );
    }
}

#[cfg(test)]
mod note_rendering {
    use super::{render_notes, CycleNote};

    fn render(notes: &[CycleNote], quiet: bool, json: bool) -> (String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        render_notes(notes, quiet, json, &mut out, &mut err).unwrap();
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    fn all() -> Vec<CycleNote> {
        let s = |x: &str| x.to_string();
        vec![
            CycleNote::Degraded(s("EBL020 skipped: AccessDenied")),
            CycleNote::EnvNotInRegion {
                env: s("api"),
                region: s("eu-west-2"),
            },
            CycleNote::FixRefused {
                reason: s("api is pinned read-only"),
            },
            CycleNote::FixDisabled {
                rule: s("EBL001"),
                env: s("api"),
            },
            CycleNote::NoFix {
                rule: s("EBL002"),
                env: s("api"),
            },
            CycleNote::FixPlanned {
                rule: s("EBL004"),
                env: s("api"),
                description: s("set X"),
            },
            CycleNote::FixManual {
                rule: s("EBL005"),
                env: s("api"),
                instructions: s("do Y"),
            },
            CycleNote::FixApplied {
                env: s("api"),
                count: 2,
            },
            CycleNote::FixFailed {
                env: s("api"),
                region: s("us-east-1"),
                error: s("Throttled"),
            },
        ]
    }

    /// Each note in the words the cycle used to print, on the stream it
    /// used: warnings and failures to stderr, the plan to stdout.
    #[test]
    fn every_note_renders_where_it_did() {
        let (out, err) = render(&all(), false, false);
        for line in [
            "warning: EBL020 skipped: AccessDenied",
            "warning: env 'api' not in region 'eu-west-2' — skipping",
            "ebman lint --fix: api is pinned read-only",
            "ebman lint --fix: dispatch failed for api in us-east-1: Throttled",
        ] {
            assert!(err.contains(line), "stderr lacks {line:?}:\n{err}");
        }
        for line in [
            "skip EBL001 (api): in lint.fix_disable",
            "no-fix EBL002 (api): rule has no auto-remediation",
            "fix EBL004 (api): set X",
            "fix EBL005 (api) MANUAL — operator action required:\n  do Y",
            "ok (api): applied 2 fix(es)",
        ] {
            assert!(out.contains(line), "stdout lacks {line:?}:\n{out}");
        }
    }

    /// The cycle and its fix pass record what to say and never print it:
    /// output from inside them is output no test can assert on, which is
    /// how a partly-failed EBL015 pass printed behind `!quiet` and exited
    /// clean. `run` renders through `render_notes`.
    #[test]
    fn the_lint_cycle_prints_nothing_itself() {
        let src = crate::tests::scan::production_source("cli/lint.rs");
        for (name, body) in crate::tests::scan::fn_bodies(&src) {
            if name != "run_cycle" && name != "apply_fixes_for_env" {
                continue;
            }
            for mac in ["println!(", "eprintln!(", "print!(", "eprint!("] {
                assert!(
                    !body.contains(mac),
                    "`{name}` calls {mac}: record a CycleNote instead"
                );
            }
        }
    }

    /// `--quiet` keeps only what must not be missed; `--json` keeps the
    /// plan's prose off stdout.
    #[test]
    fn quiet_and_json_keep_what_must_not_be_missed() {
        let (out, err) = render(&all(), true, false);
        assert!(out.is_empty(), "{out}");
        assert_eq!(
            err.lines().collect::<Vec<_>>(),
            vec![
                "warning: EBL020 skipped: AccessDenied",
                // A refusal exits 3: a quiet run without its reason
                // would be a non-zero exit with an empty log.
                "ebman lint --fix: api is pinned read-only",
                "ebman lint --fix: dispatch failed for api in us-east-1: Throttled",
            ]
        );
        let (out, err) = render(&all(), false, true);
        assert!(out.is_empty(), "nothing but the JSON on stdout: {out}");
        assert!(
            err.contains("not in region") && err.contains("pinned read-only"),
            "{err}"
        );
    }
}

#[cfg(test)]
mod run_decision_tests {
    use super::{baseline_drift, filter_issues, lint_exit_code, watch_sleep};
    use crate::lint;

    // ── mutation-sweep triage, 2026-08-26 ────────────────────────────
    //
    // `run` held 57 of this file's 87 survivors in a single 622-line
    // body, every check written inline against a `println!` or a
    // `std::process::exit`. These cover the two decisions worth pulling
    // out of it first: which issues reach the operator, and what the
    // process exits with.

    // ── baseline drift ────────────────────────────────────────────────

    fn drift_issue(rule: &str, env: Option<&str>) -> lint::Issue {
        lint::Issue {
            rule_id: rule.into(),
            severity: lint::Severity::Warn,
            env_name: env.map(str::to_string),
            title: format!("{rule} fired"),
            detail: String::new(),
            suggestion: None,
            fields: Default::default(),
        }
    }

    /// Build the baseline entry that `issue` would have produced, so the
    /// test compares production identities rather than a string the test
    /// made up.
    fn as_baseline(issue: &lint::Issue) -> lint::BaselineIssue {
        lint::BaselineIssue {
            identity: lint::issue_identity(issue),
            rule_id: issue.rule_id.clone(),
            env_name: issue.env_name.clone(),
            title: issue.title.clone(),
        }
    }

    #[test]
    fn drift_splits_issues_into_new_and_cleared_and_ignores_the_stable_ones() {
        let stable = drift_issue("EBL001", Some("api-prod"));
        let appeared = drift_issue("EBL002", Some("api-prod"));
        let gone = drift_issue("EBL003", Some("api-prod"));

        let current = vec![stable.clone(), appeared.clone()];
        let baseline = vec![as_baseline(&stable), as_baseline(&gone)];

        let d = baseline_drift(&current, &baseline);

        assert_eq!(
            d.new_issues.iter().map(|i| &i.rule_id).collect::<Vec<_>>(),
            vec!["EBL002"],
            "only the issue absent from the baseline is new"
        );
        assert_eq!(
            d.cleared.iter().map(|b| &b.rule_id).collect::<Vec<_>>(),
            vec!["EBL003"],
            "only the baseline issue that stopped reproducing is cleared"
        );
    }

    #[test]
    fn drift_is_by_identity_so_the_same_rule_on_another_env_is_a_new_issue() {
        // The whole reason the comparison hashes env into the identity:
        // EBL001 on staging must not be excused by EBL001 on prod
        // sitting in the baseline. Comparing rule ids alone would let a
        // fleet-wide regression through a CI gate.
        let prod = drift_issue("EBL001", Some("api-prod"));
        let staging = drift_issue("EBL001", Some("api-staging"));

        let baseline = [as_baseline(&prod)];
        let d = baseline_drift(std::slice::from_ref(&staging), &baseline);

        assert_eq!(d.new_issues.len(), 1, "same rule, different env, is new");
        assert_eq!(d.new_issues[0].env_name.as_deref(), Some("api-staging"));
        assert_eq!(d.cleared.len(), 1, "and prod's issue reads as cleared");
    }

    #[test]
    fn drift_on_an_unchanged_fleet_is_empty_both_ways() {
        let a = drift_issue("EBL001", Some("api-prod"));
        let b = drift_issue("EBL002", None);
        let baseline = vec![as_baseline(&a), as_baseline(&b)];

        let current = [a.clone(), b.clone()];
        let d = baseline_drift(&current, &baseline);

        assert!(d.new_issues.is_empty() && d.cleared.is_empty());
        assert_eq!(d.baseline_count, 2, "both baseline issues counted stable");
    }

    #[test]
    fn drift_against_an_empty_baseline_makes_every_issue_new() {
        // The first `--baseline` run against a fresh file: everything is
        // new, nothing is cleared, and the stable count is zero.
        let issues = vec![
            drift_issue("EBL001", Some("a")),
            drift_issue("EBL002", Some("b")),
        ];
        let d = baseline_drift(&issues, &[]);
        assert_eq!(d.new_issues.len(), 2);
        assert!(d.cleared.is_empty());
        assert_eq!(d.baseline_count, 0);
    }

    #[test]
    fn drift_on_a_now_clean_fleet_clears_the_whole_baseline() {
        let was = drift_issue("EBL001", Some("api-prod"));
        let baseline = [as_baseline(&was)];
        let d = baseline_drift(&[], &baseline);
        assert!(d.new_issues.is_empty(), "nothing fires, so nothing is new");
        assert_eq!(d.cleared.len(), 1);
    }

    #[test]
    fn baseline_count_deduplicates_repeated_identities() {
        // A baseline file that lists the same issue twice describes one
        // issue; "2 issues stable" would be a lie to the operator.
        let a = drift_issue("EBL001", Some("api-prod"));
        let baseline = vec![as_baseline(&a), as_baseline(&a)];
        let d = baseline_drift(std::slice::from_ref(&a), &baseline);
        assert_eq!(d.baseline_count, 1);
    }

    // ── watch interval ────────────────────────────────────────────────

    #[test]
    fn watch_sleep_subtracts_the_cycle_so_the_interval_is_start_to_start() {
        let s = watch_sleep(60, jiff::SignedDuration::from_secs(20));
        assert_eq!(
            s,
            std::time::Duration::from_secs(40),
            "a 20s cycle in a 60s interval sleeps 40s, not 60s"
        );
    }

    #[test]
    fn watch_sleep_floors_at_zero_when_a_cycle_overruns_its_interval() {
        // A fleet scan slower than the interval must start the next
        // cycle immediately, not underflow.
        let s = watch_sleep(30, jiff::SignedDuration::from_secs(45));
        assert_eq!(s, std::time::Duration::ZERO);
    }

    #[test]
    fn watch_sleep_treats_a_backwards_clock_as_no_time_passed() {
        // NTP step or suspend/resume can make `now - started` negative.
        // `to_std()` fails on a negative duration and the fallback is a
        // full interval — the safe direction, since the alternative is a
        // hot loop hammering the AWS API.
        let s = watch_sleep(60, jiff::SignedDuration::from_secs(-5));
        assert_eq!(s, std::time::Duration::from_secs(60));
    }

    fn issue(rule: &str, sev: lint::Severity) -> lint::Issue {
        lint::Issue {
            rule_id: rule.into(),
            severity: sev,
            env_name: Some("api-prod".into()),
            title: format!("{rule} fired"),
            detail: String::new(),
            suggestion: None,
            fields: Default::default(),
        }
    }

    fn ids(issues: &[lint::Issue]) -> Vec<&str> {
        issues.iter().map(|i| i.rule_id.as_str()).collect()
    }

    #[test]
    fn min_severity_keeps_that_level_and_above() {
        let all = || {
            vec![
                issue("EBL001", lint::Severity::Info),
                issue("EBL002", lint::Severity::Warn),
                issue("EBL003", lint::Severity::Error),
            ]
        };

        // No filter → everything. Without this, "drop everything"
        // passes every case below.
        let mut v = all();
        filter_issues(&mut v, None, &[]);
        assert_eq!(ids(&v), ["EBL001", "EBL002", "EBL003"]);

        // `>= min`, so the named level is INCLUDED — the boundary is the
        // whole point of the flag, and `>` would silently drop exactly
        // the severity the operator asked for.
        let mut v = all();
        filter_issues(&mut v, Some(lint::Severity::Warn), &[]);
        assert_eq!(ids(&v), ["EBL002", "EBL003"], "warn keeps warn and error");

        let mut v = all();
        filter_issues(&mut v, Some(lint::Severity::Error), &[]);
        assert_eq!(ids(&v), ["EBL003"]);

        let mut v = all();
        filter_issues(&mut v, Some(lint::Severity::Info), &[]);
        assert_eq!(ids(&v), ["EBL001", "EBL002", "EBL003"], "info keeps all");
    }

    #[test]
    fn an_empty_rule_filter_is_no_filter_at_all() {
        let all = || {
            vec![
                issue("EBL001", lint::Severity::Warn),
                issue("EBL002", lint::Severity::Warn),
            ]
        };

        // The `!rule_filter.is_empty()` guard: without it, an empty
        // `--rule` would match nothing and report a clean fleet.
        let mut v = all();
        filter_issues(&mut v, None, &[]);
        assert_eq!(ids(&v), ["EBL001", "EBL002"], "no --rule means no filter");

        let mut v = all();
        filter_issues(&mut v, None, &["EBL002".to_string()]);
        assert_eq!(ids(&v), ["EBL002"]);

        let mut v = all();
        filter_issues(&mut v, None, &["EBL999".to_string()]);
        assert!(v.is_empty(), "an unmatched rule filter reports nothing");
    }

    #[test]
    fn the_two_filters_compose() {
        let mut v = vec![
            issue("EBL001", lint::Severity::Info),
            issue("EBL002", lint::Severity::Error),
            issue("EBL003", lint::Severity::Error),
        ];
        filter_issues(
            &mut v,
            Some(lint::Severity::Warn),
            &["EBL001".to_string(), "EBL002".to_string()],
        );
        assert_eq!(
            ids(&v),
            ["EBL002"],
            "an issue has to survive BOTH filters, not either"
        );
    }

    /// The exit-code matrix from `docs/headless.md`. This is what gates
    /// CI, so every cell is named.
    #[test]
    fn the_exit_code_matrix_holds() {
        // fix, fix_failed, fix_refused, degraded, clean → code
        let rows: [(bool, bool, bool, bool, bool, i32, &str); 10] = [
            (false, false, false, false, true, 0, "clean run passes"),
            (
                false,
                false,
                false,
                false,
                false,
                3,
                "issues found is exit 3",
            ),
            (
                false,
                false,
                false,
                true,
                true,
                1,
                "clean but degraded must NOT pass green — a region skipped on \
                 expired credentials looks identical to a passing check",
            ),
            (
                false,
                false,
                false,
                true,
                false,
                3,
                "issues found beats degraded: exit 3 is the actionable one",
            ),
            (
                true,
                false,
                false,
                false,
                false,
                0,
                "--fix that dispatched cleanly passes",
            ),
            (
                true,
                true,
                false,
                false,
                false,
                1,
                "--fix with a failed dispatch is exit 1",
            ),
            (
                true,
                false,
                false,
                true,
                false,
                1,
                "--fix on a degraded run is exit 1",
            ),
            (
                true,
                false,
                false,
                false,
                true,
                0,
                "--fix reports on the dispatch, not on cleanliness",
            ),
            (
                true,
                false,
                true,
                false,
                false,
                3,
                "--fix that a gate refused for an env is a refused write: 3",
            ),
            (
                true,
                true,
                true,
                false,
                false,
                1,
                "a failed dispatch outranks a refusal",
            ),
        ];
        for (fix, failed, refused, degraded, clean, want, why) in rows {
            assert_eq!(
                lint_exit_code(fix, failed, refused, degraded, clean),
                want,
                "fix={fix} failed={failed} refused={refused} degraded={degraded} \
                 clean={clean}: {why}"
            );
        }
    }
}

#[cfg(test)]
mod webhook_gate_tests {
    use super::{fix_may_dispatch, should_post_webhook, should_run_account_pass};
    use std::collections::BTreeSet;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// `lint --watch --webhook` posts on a CHANGE, and only on a change.
    ///
    /// Both halves of this condition survived the sweep, and each has a
    /// pager consequence: re-posting an unchanged set fires every
    /// interval until someone mutes it, and dropping the
    /// first-cycle-clean test pages "all clear" at an operator who never
    /// had an alert.
    #[test]
    fn the_watch_webhook_posts_only_on_a_change() {
        // First cycle with findings → post. This is the "first findings"
        // case the guard deliberately allows.
        assert!(should_post_webhook(None, &set(&["EBL001:api-prod"])));

        // First cycle already clean → nothing. An all-clear body claims
        // issues cleared, and none did.
        assert!(
            !should_post_webhook(None, &set(&[])),
            "a first cycle that is already clean has nothing to report"
        );

        // Unchanged between cycles → nothing, however many cycles pass.
        let seen = set(&["EBL001:api-prod"]);
        assert!(
            !should_post_webhook(Some(&seen), &seen),
            "an unchanged finding set must not re-post every interval"
        );

        // Changed → post, in both directions.
        assert!(
            should_post_webhook(Some(&seen), &set(&["EBL001:api-prod", "EBL002:worker"])),
            "a new finding is a change"
        );
        assert!(
            should_post_webhook(Some(&seen), &set(&[])),
            "going clean after findings IS worth an all-clear"
        );
        assert!(
            should_post_webhook(Some(&set(&[])), &seen),
            "and findings after a known-clean cycle"
        );

        // A different set of the same size still counts as a change.
        assert!(should_post_webhook(Some(&seen), &set(&["EBL009:other"])));
    }

    /// `lint --fix` must not dispatch without `--yes`.
    ///
    /// This is a write gate — it guards `update_env_option_settings`
    /// against a live account. It sat inline in a 622-line async body
    /// where nothing could reach it, so dropping the `yes` half made a
    /// preview run write to AWS with the whole suite green.
    #[test]
    fn fix_dispatches_only_with_yes_and_something_to_do() {
        assert!(
            !fix_may_dispatch(false, 3),
            "a preview must never dispatch, however much it planned"
        );
        assert!(
            !fix_may_dispatch(true, 0),
            "nothing planned means no call — an empty write is still a \
             round trip against someone's account"
        );
        assert!(fix_may_dispatch(true, 1), "confirmed, with work to do");
    }

    /// The account-level EBL015 pass is skipped when scoped, and when
    /// disabled.
    ///
    /// Both halves survived mutation. Ignoring `lint.disable` runs a
    /// rule the operator turned off; ignoring the scope reports
    /// account-wide platforms on a run about one environment, and costs
    /// a `ListPlatformVersions` call every time.
    #[test]
    fn the_account_pass_respects_scope_and_disables() {
        let none: Vec<String> = vec![];
        let off = vec!["EBL015".to_string()];

        assert!(
            should_run_account_pass(false, &none),
            "fleet-wide run with the rule enabled"
        );
        assert!(
            !should_run_account_pass(true, &none),
            "a run scoped to one env must not report account-wide findings"
        );
        assert!(
            !should_run_account_pass(false, &off),
            "a disabled rule must stay disabled here too"
        );
        assert!(!should_run_account_pass(true, &off), "and both together");

        // A different disabled rule must not suppress this one.
        assert!(
            should_run_account_pass(false, &["EBL001".to_string()]),
            "disabling a sibling rule must not disable EBL015"
        );
    }

    /// Both extracted gates must be WIRED into `run`.
    ///
    /// Neither call site is reachable from a test — that is why the
    /// decisions sat there unguarded in the first place — so the helper
    /// tests above prove nothing about production on their own.
    ///
    /// The scan is bounded to the code BEFORE the first `#[cfg(test)]`,
    /// following this file's own precedent. Without that bound it would
    /// match the literals in these very tests, and a textual mutation
    /// that rewrote the call site would rewrite the needle too and keep
    /// passing — which happened to a sibling guard earlier and read as
    /// a clean result.
    #[test]
    fn the_extracted_gates_are_wired_into_run() {
        let prod = crate::tests::scan::production_source("cli/lint.rs");

        assert!(
            prod.contains("fix_may_dispatch(yes, to_set.len())"),
            "the option-write dispatch must go through the tested gate, \
             or `--fix` can write without `--yes` again"
        );
        // Matched without the borrow form. The needle was
        // `(env_name.is_some(), &disabled)` and a clippy fix removing
        // the `&` broke it — a guard coupled to incidental syntax
        // fails for a reason that has nothing to do with what it
        // guards, and the next person reads that as the guard being
        // wrong rather than the code.
        assert!(
            prod.contains("should_run_account_pass(env_name.is_some(),"),
            "the EBL015 account pass must go through the tested gate"
        );
        // Canary: the production slice must be real, or both `contains`
        // above would fail loudly rather than silently — but the
        // negative below would pass on an empty string.
        assert!(
            prod.contains("pub async fn run"),
            "the production slice is not finding `run`"
        );
        assert!(
            !prod.contains("if !to_set.is_empty() && yes {"),
            "the inline gate came back alongside the helper"
        );
    }
}

/// The seam exists to be driven. This drives it.
#[cfg(test)]
pub(crate) mod cycle_wiring {
    use super::*;

    /// Which failure the mock fleet injects. Default: none — a clean
    /// fleet the cycle reads end to end, which is what lets a
    /// `degraded()` assertion discriminate at all.
    #[derive(Default, Clone, Copy)]
    pub(crate) struct MockFaults {
        /// `UpdateEnvironment` is rejected — the shape a `--fix` run
        /// hits when the role can read the fleet and not change it.
        pub(crate) update_rejected: bool,
        /// The settings EBL001 fixes, with an `UpdateEnvironment` that
        /// succeeds: a `--fix --yes` run that applies.
        pub(crate) fixable: bool,
        /// One custom platform exists and its `DescribePlatformVersion`
        /// is rejected: EBL015 coverage that PARTLY failed.
        pub(crate) platform_date_rejected: bool,
        /// `ListTagsForResource` is rejected: EBL010's input is lost.
        pub(crate) tags_rejected: bool,
        /// `DescribeEnvironmentHealth` is rejected: EBL012's input is lost.
        pub(crate) health_rejected: bool,
        /// `ListAvailableSolutionStacks` is rejected: EBL008's input is lost.
        pub(crate) stacks_rejected: bool,
        /// `DescribeEnvironments` is rejected: the region does not answer.
        pub(crate) listing_rejected: bool,
        /// `ListPlatformBranches` is rejected: EBL021's input is lost.
        pub(crate) branches_rejected: bool,
        /// The fleet's branch is listed as retired, so EBL021 fires.
        pub(crate) branch_retired: bool,
        /// The application keeps 900 versions with no retention policy,
        /// against a quota of 1000: EBL022 and EBL023 (Warn) fire.
        pub(crate) versions_piling_up: bool,
        /// `DescribeAccountAttributes` is refused: EBL023's input is lost.
        pub(crate) quota_rejected: bool,
        /// The env serves HTTPS with a certificate five days from expiry:
        /// EBL024 fires as an error.
        pub(crate) cert_expiring: bool,
    }

    /// The branch whose platform dates the mock refuses to report.
    const FAULTED_BRANCH: &str = "Node.js 20 running on 64bit Amazon Linux 2023";

    /// Like `mock_client`, but `UpdateEnvironment` is rejected — the
    /// shape a `--fix` run hits when the role can read the fleet and
    /// not change it.
    fn client_with_failing_update(envs: Vec<String>) -> aws::AwsClient {
        mock_client_inner(
            envs,
            MockFaults {
                update_rejected: true,
                ..MockFaults::default()
            },
        )
    }

    /// A fleet with one custom platform whose `DescribePlatformVersion`
    /// fails. Everything else answers, so a degraded cycle here can
    /// only have come from the EBL015 probe.
    fn client_with_failing_platform_date(envs: Vec<String>) -> aws::AwsClient {
        mock_client_inner(
            envs,
            MockFaults {
                platform_date_rejected: true,
                ..MockFaults::default()
            },
        )
    }

    fn mock_client(envs: Vec<String>) -> aws::AwsClient {
        mock_client_inner(envs, MockFaults::default())
    }

    pub(crate) fn mock_client_inner(envs: Vec<String>, faults: MockFaults) -> aws::AwsClient {
        mock_client_on_fix(envs, faults, std::sync::Arc::new(|| {}))
    }

    /// [`mock_client_inner`], calling `on_fix` as each `fixable`
    /// `UpdateEnvironment` succeeds: what an operator does between two
    /// envs' fixes, such as declaring a freeze.
    pub(crate) fn mock_client_on_fix(
        envs: Vec<String>,
        faults: MockFaults,
        on_fix: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> aws::AwsClient {
        let failing_update = faults.update_rejected;
        let fixable = failing_update || faults.fixable;
        use aws_sdk_elasticbeanstalk::operation::describe_environments::DescribeEnvironmentsOutput;
        use aws_sdk_elasticbeanstalk::types::EnvironmentDescription;
        let listing_rejected = faults.listing_rejected;
        let listing =
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environments)
                .match_requests(move |_| !listing_rejected)
                .then_output(move || {
                    let mut b = DescribeEnvironmentsOutput::builder();
                    for e in &envs {
                        b = b.environments(
                            EnvironmentDescription::builder()
                                .environment_name(e)
                                .environment_arn(format!(
                            "arn:aws:elasticbeanstalk:us-west-1:123456789012:environment/poly/{e}"
                        ))
                                .application_name("poly")
                                // A versioned platform, so EBL008 applies
                                // and a failed stack listing costs it.
                                .solution_stack_name(
                                    "64bit Amazon Linux 2023 v4.1.0 running Corretto 17",
                                )
                                .status("Ready".into())
                                .health("Green".into())
                                .build(),
                        );
                    }
                    b.build()
                });
        // The per-region solution-stack fetch is allowed to fail: the
        // cycle skips EBL008 for the region rather than aborting, and
        // that tolerance is part of what this test pins.
        let stacks = if faults.stacks_rejected {
            aws_smithy_mocks::mock!(
                aws_sdk_elasticbeanstalk::Client::list_available_solution_stacks
            )
            .then_error(|| {
                aws_sdk_elasticbeanstalk::operation::list_available_solution_stacks::ListAvailableSolutionStacksError::generic(
                    aws_smithy_types::error::ErrorMetadata::builder()
                        .code("AccessDeniedException")
                        .message("not authorized")
                        .build(),
                )
            })
        } else {
            aws_smithy_mocks::mock!(
                aws_sdk_elasticbeanstalk::Client::list_available_solution_stacks
            )
            .then_output(|| {
                aws_sdk_elasticbeanstalk::operation::list_available_solution_stacks::ListAvailableSolutionStacksOutput::builder().build()
            })
        };
        // With `fixable`, hand back the option settings EBL001
        // fires on — `AllAtOnce` on a multi-instance env — so the fix
        // pass has something to PLAN and therefore something to
        // dispatch. An empty settings response yields issues with no
        // `SetOption` fix, which reaches the planner and stops there.
        let cert_expiring = faults.cert_expiring;
        let cfgsettings = aws_smithy_mocks::mock!(
            aws_sdk_elasticbeanstalk::Client::describe_configuration_settings
        )
        .then_output(move || {
            use aws_sdk_elasticbeanstalk::types::{
                ConfigurationOptionSetting, ConfigurationSettingsDescription,
            };
            let mut out = aws_sdk_elasticbeanstalk::operation::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder();
            if cert_expiring {
                out = out.configuration_settings(
                    ConfigurationSettingsDescription::builder()
                        .option_settings(
                            ConfigurationOptionSetting::builder()
                                .namespace("aws:elbv2:listener:443")
                                .option_name("SSLCertificateArns")
                                .value("arn:aws:acm:us-west-1:123456789012:certificate/expiring")
                                .build(),
                        )
                        .build(),
                );
            }
            if fixable {
                let opt = |ns: &str, name: &str, value: &str| {
                    ConfigurationOptionSetting::builder()
                        .namespace(ns)
                        .option_name(name)
                        .value(value)
                        .build()
                };
                out = out.configuration_settings(
                    ConfigurationSettingsDescription::builder()
                        .option_settings(opt(
                            "aws:elasticbeanstalk:command",
                            "DeploymentPolicy",
                            "AllAtOnce",
                        ))
                        .option_settings(opt("aws:autoscaling:asg", "MaxSize", "4"))
                        .build(),
                );
            }
            out.build()
        });
        let denied = |what: &str| {
            aws_smithy_types::error::ErrorMetadata::builder()
                .code("AccessDeniedException")
                .message(format!("User is not authorized to perform {what}"))
                .build()
        };
        let tags = if faults.tags_rejected {
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::list_tags_for_resource)
                .then_error(move || {
                    aws_sdk_elasticbeanstalk::operation::list_tags_for_resource::ListTagsForResourceError::generic(
                        denied("elasticbeanstalk:ListTagsForResource"),
                    )
                })
        } else {
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::list_tags_for_resource)
                .then_output(|| {
                    aws_sdk_elasticbeanstalk::operation::list_tags_for_resource::ListTagsForResourceOutput::builder().build()
                })
        };
        let health = if faults.health_rejected {
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environment_health)
                .then_error(move || {
                    aws_sdk_elasticbeanstalk::operation::describe_environment_health::DescribeEnvironmentHealthError::generic(
                        denied("elasticbeanstalk:DescribeEnvironmentHealth"),
                    )
                })
        } else {
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environment_health)
                .then_output(|| {
                    aws_sdk_elasticbeanstalk::operation::describe_environment_health::DescribeEnvironmentHealthOutput::builder().build()
                })
        };
        let resources = aws_smithy_mocks::mock!(
            aws_sdk_elasticbeanstalk::Client::describe_environment_resources
        )
        .then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput::builder().build()
        });
        // The EBL015 account-level pass. An EMPTY list by default, not
        // an error: the error path is the one 0.44 fixed, and a test
        // that always degrades could not tell a degraded cycle from a
        // clean one. Under `platform_date_rejected` it lists one
        // custom platform, so the per-branch date probe below is
        // reached.
        let platform_date_rejected = faults.platform_date_rejected;
        let platforms = aws_smithy_mocks::mock!(
            aws_sdk_elasticbeanstalk::Client::list_platform_versions
        )
        .then_output(move || {
            use aws_sdk_elasticbeanstalk::types::PlatformSummary;
            let mut b = aws_sdk_elasticbeanstalk::operation::list_platform_versions::ListPlatformVersionsOutput::builder();
            if platform_date_rejected {
                b = b.platform_summary_list(
                    PlatformSummary::builder()
                        .platform_arn("arn:aws:elasticbeanstalk:us-west-1:123456789012:platform/custom-node/1.0.0")
                        .platform_branch_name(FAULTED_BRANCH)
                        .platform_version("1.0.0")
                        .build(),
                );
            }
            b.build()
        });
        // EBL015's only source of dates. Rejected, it yields a WARNING
        // rather than an error: the branch is skipped and the rest of
        // the pass continues — which is exactly the partial-coverage
        // case that must still degrade the cycle.
        let platform_date = aws_smithy_mocks::mock!(
            aws_sdk_elasticbeanstalk::Client::describe_platform_version
        )
        .then_error(|| {
            aws_sdk_elasticbeanstalk::operation::describe_platform_version::DescribePlatformVersionError::generic(
                aws_smithy_types::error::ErrorMetadata::builder()
                    .code("AccessDeniedException")
                    .message(
                        "User is not authorized to perform \
                         elasticbeanstalk:DescribePlatformVersion",
                    )
                    .build(),
            )
        });
        let update_ok = aws_smithy_mocks::mock!(
            aws_sdk_elasticbeanstalk::Client::update_environment
        )
        .then_output(move || {
            on_fix();
            aws_sdk_elasticbeanstalk::operation::update_environment::UpdateEnvironmentOutput::builder().build()
        });
        let update = aws_smithy_mocks::mock!(
            aws_sdk_elasticbeanstalk::Client::update_environment
        )
        .then_error(|| {
            aws_sdk_elasticbeanstalk::operation::update_environment::UpdateEnvironmentError::generic(
                aws_smithy_types::error::ErrorMetadata::builder()
                    .code("AccessDeniedException")
                    .message("User is not authorized to perform elasticbeanstalk:UpdateEnvironment")
                    .build(),
            )
        });
        let listing_denied =
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environments)
                .then_error(|| {
                    aws_sdk_elasticbeanstalk::operation::describe_environments::DescribeEnvironmentsError::generic(
                        aws_smithy_types::error::ErrorMetadata::builder()
                            .code("AccessDeniedException")
                            .message("not authorized")
                            .build(),
                    )
                });
        // EBL021's branch listing: the fleet's branch is supported by
        // default, so a clean cycle stays clean.
        let branch_retired = faults.branch_retired;
        let branches = if faults.branches_rejected {
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::list_platform_branches)
                .then_error(move || {
                    aws_sdk_elasticbeanstalk::operation::list_platform_branches::ListPlatformBranchesError::generic(
                        denied("elasticbeanstalk:ListPlatformBranches"),
                    )
                })
        } else {
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::list_platform_branches)
                .then_output(move || {
                    use aws_sdk_elasticbeanstalk::types::PlatformBranchSummary;
                    aws_sdk_elasticbeanstalk::operation::list_platform_branches::ListPlatformBranchesOutput::builder()
                        .platform_branch_summary_list(
                            PlatformBranchSummary::builder()
                                .branch_name("Corretto 17 running on 64bit Amazon Linux 2023")
                                .lifecycle_state(if branch_retired { "Retired" } else { "Supported" })
                                .build(),
                        )
                        .build()
                })
        };
        // EBL022 / EBL023's inputs: one app, and the region's quota.
        let piling = faults.versions_piling_up;
        let applications =
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_applications)
                .then_output(move || {
                    let versions: Vec<String> = (0..if piling { 900 } else { 3 })
                        .map(|n| format!("build-{n}"))
                        .collect();
                    aws_sdk_elasticbeanstalk::operation::describe_applications::DescribeApplicationsOutput::builder()
                        .applications(
                            aws_sdk_elasticbeanstalk::types::ApplicationDescription::builder()
                                .application_name("poly")
                                .set_versions(Some(versions))
                                .build(),
                        )
                        .build()
                });
        let quota = if faults.quota_rejected {
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_account_attributes)
                .then_error(move || {
                    aws_sdk_elasticbeanstalk::operation::describe_account_attributes::DescribeAccountAttributesError::generic(
                        denied("elasticbeanstalk:DescribeAccountAttributes"),
                    )
                })
        } else {
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_account_attributes)
                .then_output(|| {
                    use aws_sdk_elasticbeanstalk::types::{ResourceQuota, ResourceQuotas};
                    aws_sdk_elasticbeanstalk::operation::describe_account_attributes::DescribeAccountAttributesOutput::builder()
                        .resource_quotas(
                            ResourceQuotas::builder()
                                .application_version_quota(ResourceQuota::builder().maximum(1000).build())
                                .build(),
                        )
                        .build()
                })
        };
        let mut rules: Vec<&aws_smithy_mocks::Rule> = vec![
            &listing,
            &stacks,
            &cfgsettings,
            &tags,
            &health,
            &resources,
            &platforms,
            &branches,
            &applications,
            &quota,
        ];
        if failing_update {
            rules.push(&update);
        } else if faults.fixable {
            rules.push(&update_ok);
        }
        if faults.platform_date_rejected {
            rules.push(&platform_date);
        }
        if faults.listing_rejected {
            rules.push(&listing_denied);
        }
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            rules
        );
        let cfg = aws_config::SdkConfig::builder()
            .region(aws_config::Region::new("us-west-1"))
            .behavior_version(aws_config::BehaviorVersion::latest())
            .build();
        // EBL024's certificate, five days from expiry.
        let cert =
            aws_smithy_mocks::mock!(aws_sdk_acm::Client::describe_certificate).then_output(|| {
                let in_5 = jiff::Timestamp::now()
                    + jiff::SignedDuration::from_hours(24 * 5)
                    + jiff::SignedDuration::from_hours(1);
                aws_sdk_acm::operation::describe_certificate::DescribeCertificateOutput::builder()
                    .certificate(
                        aws_sdk_acm::types::CertificateDetail::builder()
                            .domain_name("poly.example.com")
                            .status(aws_sdk_acm::types::CertificateStatus::Issued)
                            .not_after(aws_smithy_types::DateTime::from_secs(in_5.as_second()))
                            .build(),
                    )
                    .build()
            });
        let acm = aws_smithy_mocks::mock_client!(aws_sdk_acm, [&cert]);
        aws::AwsClient::for_tests(
            eb,
            aws_sdk_sqs::Client::new(&cfg),
            aws_sdk_cloudwatch::Client::new(&cfg),
            aws_sdk_cloudwatchlogs::Client::new(&cfg),
            aws_sdk_s3::Client::new(&cfg),
            aws_sdk_ec2::Client::new(&cfg),
        )
        .with_acm_for_tests(acm)
    }

    /// The knobs `run_cycle` takes, so a test can set the one it
    /// cares about and leave the rest.
    ///
    /// `run_with` used to hardcode all fourteen arguments — `fix`
    /// false, `env_name` none, default safety config — which meant the
    /// seam's tests drove the region loop and nothing else. The
    /// ~165-line `--fix` block, holding the refusal accounting and the
    /// dispatch-failure flag, was exactly as unreachable as it had
    /// been before the extraction. Named by the pre-0.44 architecture
    /// review.
    #[derive(Default)]
    struct CycleOpts {
        env_name: Option<String>,
        fix: bool,
        yes: bool,
        safety_cfg: config::Config,
        fix_disabled: Vec<String>,
        /// `lint.disable` / `--rules` exclusions.
        disabled: Vec<String>,
    }

    /// A fixed clock, so EBL015's date-dependent staleness threshold
    /// is deterministic.
    fn test_clock() -> jiff::Timestamp {
        "2026-09-22T12:00:00Z".parse().expect("a valid instant")
    }

    async fn run_with<F, Fut>(regions: Vec<Option<String>>, client_for: F) -> CycleReport
    where
        F: Fn(Option<String>) -> Fut,
        Fut: std::future::Future<Output = color_eyre::eyre::Result<aws::AwsClient>>,
    {
        run_with_opts(regions, CycleOpts::default(), client_for).await
    }

    async fn run_with_opts<F, Fut>(
        regions: Vec<Option<String>>,
        opts: CycleOpts,
        client_for: F,
    ) -> CycleReport
    where
        F: Fn(Option<String>) -> Fut,
        Fut: std::future::Future<Output = color_eyre::eyre::Result<aws::AwsClient>>,
    {
        run_cycle(
            &regions,
            &opts.env_name,
            &opts.disabled,
            false,
            opts.fix,
            opts.yes,
            None,
            &[],
            &opts.safety_cfg,
            &opts.fix_disabled,
            &None,
            &|| None,
            client_for,
            test_clock(),
        )
        .await
    }

    /// A `--fix` dispatch that AWS rejects sets `fix_dispatch_failed`,
    /// which is what makes `lint --fix` exit 1.
    ///
    /// The flag existed before 0.45 and was asserted exactly once, as
    /// `false`. `run_with` hardcoded `fix = false`, so the ~170 lines
    /// holding the refusal accounting and this flag were as unreachable
    /// after the extraction meant to expose them as before it. Named by
    /// the pre-0.44 architecture review; this is the test it asked for.
    #[tokio::test]
    async fn a_rejected_fix_dispatch_fails_the_cycle() {
        let report = run_with_opts(
            vec![None],
            CycleOpts {
                fix: true,
                yes: true,
                ..CycleOpts::default()
            },
            |_| async { Ok(client_with_failing_update(vec!["poly-prod-web".into()])) },
        )
        .await;

        assert!(
            report.fix_dispatch_failed,
            "a rejected UpdateEnvironment must fail the cycle, or `lint --fix` \
             exits 0 having changed nothing ({} issues seen)",
            report.issues.len()
        );
        assert!(
            !report.degraded(),
            "the fleet WAS seen — a rejected write is not incomplete coverage: {:?}",
            report.degrade_reasons
        );
        assert!(
            report
                .notes
                .iter()
                .any(|n| matches!(n, CycleNote::FixFailed { env, .. } if env == "poly-prod-web")),
            "the failure is reported to the operator: {:?}",
            report.notes
        );
    }

    fn with_required_tag() -> config::Config {
        config::Config {
            required_tags: vec!["owner".into()],
            ..config::Config::default()
        }
    }

    /// A rejected tag fetch DEGRADES the cycle when EBL010 could have
    /// fired. `.ok()` used to turn it into a silent skip: exit 0, and
    /// `--baseline` adopted a run whose tag check never happened.
    #[tokio::test]
    async fn a_rejected_tag_fetch_degrades_the_cycle() {
        let report = run_with_opts(
            vec![None],
            CycleOpts {
                safety_cfg: with_required_tag(),
                ..CycleOpts::default()
            },
            |_| async {
                Ok(mock_client_inner(
                    vec!["poly-prod-web".into()],
                    MockFaults {
                        tags_rejected: true,
                        ..MockFaults::default()
                    },
                ))
            },
        )
        .await;
        assert!(
            report
                .degrade_reasons
                .iter()
                .any(|r| r.contains("EBL010") && r.contains("ListTagsForResource")),
            "{:?}",
            report.degrade_reasons
        );
    }

    /// The same for EBL012 and the health fetch, on a Ready/Green env.
    #[tokio::test]
    async fn a_rejected_health_fetch_degrades_the_cycle() {
        let report = run_with(vec![None], |_| async {
            Ok(mock_client_inner(
                vec!["poly-prod-web".into()],
                MockFaults {
                    health_rejected: true,
                    ..MockFaults::default()
                },
            ))
        })
        .await;
        assert!(
            report
                .degrade_reasons
                .iter()
                .any(|r| r.contains("EBL012") && r.contains("DescribeEnvironmentHealth")),
            "{:?}",
            report.degrade_reasons
        );
    }

    fn stacks_rejected() -> aws::AwsClient {
        mock_client_inner(
            // Two envs: one failed listing must still be one line.
            vec!["poly-prod-web".into(), "poly-prod-api".into()],
            MockFaults {
                stacks_rejected: true,
                ..MockFaults::default()
            },
        )
    }

    /// A failed stack listing degrades the cycle — EBL008 did not run.
    #[tokio::test]
    async fn a_failed_stack_listing_degrades_the_cycle() {
        let report = run_with(vec![None], |_| async { Ok(stacks_rejected()) }).await;
        let ebl008: Vec<_> = report
            .degrade_reasons
            .iter()
            .filter(|r| r.contains("EBL008"))
            .collect();
        // Once for the region, naming it — not once per env over the
        // same cause.
        assert_eq!(ebl008.len(), 1, "{:?}", report.degrade_reasons);
        assert!(
            ebl008[0].contains("ListAvailableSolutionStacks") && ebl008[0].contains("region '"),
            "{}",
            ebl008[0]
        );
    }

    /// ...unless EBL008 is disabled, when nothing was lost. A disabled
    /// rule must never redden a run: the operator's documented escape
    /// hatch has to be one.
    #[tokio::test]
    async fn a_failed_stack_listing_does_not_degrade_when_ebl008_is_disabled() {
        let report = run_with_opts(
            vec![None],
            CycleOpts {
                disabled: vec!["EBL008".into()],
                ..CycleOpts::default()
            },
            |_| async { Ok(stacks_rejected()) },
        )
        .await;
        assert!(!report.degraded(), "{:?}", report.degrade_reasons);
    }

    /// A refused branch listing is lost EBL021 coverage: one degrade
    /// line for the region, and none when EBL021 is switched off.
    #[tokio::test]
    async fn a_failed_branch_listing_degrades_the_cycle_unless_ebl021_is_off() {
        let rejected = || {
            mock_client_inner(
                vec!["poly-prod-web".into(), "poly-prod-api".into()],
                MockFaults {
                    branches_rejected: true,
                    ..MockFaults::default()
                },
            )
        };
        let report = run_with(vec![None], move |_| async move { Ok(rejected()) }).await;
        let ebl021: Vec<_> = report
            .degrade_reasons
            .iter()
            .filter(|r| r.contains("EBL021"))
            .collect();
        assert_eq!(ebl021.len(), 1, "{:?}", report.degrade_reasons);
        assert!(ebl021[0].contains("ListPlatformBranches"), "{}", ebl021[0]);
        let report = run_with_opts(
            vec![None],
            CycleOpts {
                disabled: vec!["EBL021".into()],
                ..CycleOpts::default()
            },
            move |_| async move { Ok(rejected()) },
        )
        .await;
        assert!(!report.degraded(), "{:?}", report.degrade_reasons);
    }

    /// An env on a retired branch is an EBL021 error, once per env.
    #[tokio::test]
    async fn an_env_on_a_retired_branch_is_an_ebl021_error() {
        let report = run_with(vec![None], |_| async {
            Ok(mock_client_inner(
                vec!["poly-prod-web".into()],
                MockFaults {
                    branch_retired: true,
                    ..MockFaults::default()
                },
            ))
        })
        .await;
        let found: Vec<_> = report
            .issues
            .iter()
            .filter(|i| i.rule_id == "EBL021")
            .collect();
        assert_eq!(found.len(), 1, "{:?}", report.issues);
        assert_eq!(found[0].severity, crate::lint::Severity::Error);
        assert_eq!(found[0].env_name.as_deref(), Some("poly-prod-web"));
        assert!(!report.degraded(), "{:?}", report.degrade_reasons);
    }

    /// EBL024 runs from the shared assembly: an HTTPS listener's
    /// certificate five days out is an error on the env.
    #[tokio::test]
    async fn an_expiring_listener_certificate_is_an_ebl024_error() {
        let report = run_with(vec![None], |_| async {
            Ok(mock_client_inner(
                vec!["poly-prod-web".into()],
                MockFaults {
                    cert_expiring: true,
                    ..MockFaults::default()
                },
            ))
        })
        .await;
        let found: Vec<_> = report
            .issues
            .iter()
            .filter(|i| i.rule_id == "EBL024")
            .collect();
        assert_eq!(found.len(), 1, "{:?}", report.issues);
        assert_eq!(found[0].severity, crate::lint::Severity::Error);
        assert_eq!(found[0].env_name.as_deref(), Some("poly-prod-web"));
        assert!(!report.degraded(), "{:?}", report.degrade_reasons);
    }

    /// The retention pass: a kept pile and a nearly spent quota fire,
    /// a refused quota read degrades for EBL023 alone, and a single
    /// `--env` skips the account pass.
    #[tokio::test]
    async fn the_retention_pass_fires_degrades_and_skips_a_scoped_run() {
        let client = |faults: MockFaults| {
            move |_| async move { Ok(mock_client_inner(vec!["poly-prod-web".into()], faults)) }
        };
        let report = run_with(
            vec![None],
            client(MockFaults {
                versions_piling_up: true,
                ..MockFaults::default()
            }),
        )
        .await;
        let ids: Vec<&str> = report.issues.iter().map(|i| i.rule_id.as_str()).collect();
        assert!(
            ids.contains(&"EBL022") && ids.contains(&"EBL023"),
            "{ids:?}"
        );
        assert!(!report.degraded(), "{:?}", report.degrade_reasons);

        let report = run_with(
            vec![None],
            client(MockFaults {
                quota_rejected: true,
                ..MockFaults::default()
            }),
        )
        .await;
        assert!(
            report
                .degrade_reasons
                .iter()
                .any(|r| r.contains("EBL023") && r.contains("DescribeAccountAttributes")),
            "{:?}",
            report.degrade_reasons
        );

        // Switched off, a rule is not run however the fleet looks.
        let report = run_with_opts(
            vec![None],
            CycleOpts {
                disabled: vec!["EBL022".into()],
                ..CycleOpts::default()
            },
            client(MockFaults {
                versions_piling_up: true,
                ..MockFaults::default()
            }),
        )
        .await;
        let ids: Vec<&str> = report.issues.iter().map(|i| i.rule_id.as_str()).collect();
        assert!(
            !ids.contains(&"EBL022") && ids.contains(&"EBL023"),
            "{ids:?}"
        );

        let report = run_with_opts(
            vec![None],
            CycleOpts {
                env_name: Some("poly-prod-web".into()),
                ..CycleOpts::default()
            },
            client(MockFaults {
                versions_piling_up: true,
                ..MockFaults::default()
            }),
        )
        .await;
        assert!(
            report.issues.iter().all(|i| i.rule_id != "EBL022"),
            "an account pass is not run for one env"
        );
    }

    /// EBL015 coverage that PARTLY failed degrades the cycle.
    ///
    /// `fetch_stale_platform_issues` returns per-branch warnings when
    /// `DescribePlatformVersion` fails for a branch: the branch is
    /// skipped, the rest of the pass continues, and the issue set is
    /// therefore not a full picture. Until 0.45 those warnings were
    /// `eprintln!`ed behind `!quiet` and dropped — so a partial EBL015
    /// failure exited 0, the webhook did not page, and `--baseline`
    /// adopted a snapshot whose stale-platform check never ran for
    /// that branch.
    ///
    /// The whole-pass version of this was 0.44's silent-green fix, 20
    /// lines below. The per-branch one beside it was left, with a
    /// comment on the Err arm naming `--quiet` erasing the evidence as
    /// a lesson already learned. Nothing in the suite could see it:
    /// `run_with_opts` passes `quiet: true`, so the print this
    /// replaced never even ran under test.
    ///
    /// The discriminating case is
    /// `a_cycle_where_every_region_answers_is_not_degraded`: the same
    /// `mock_client` with no fault injected, asserting NOT degraded.
    /// Without it this assertion would be satisfied by a `degrade`
    /// that fired unconditionally.
    #[tokio::test]
    async fn a_partly_failed_platform_pass_degrades_the_cycle() {
        let report = run_with(vec![None], |_| async {
            Ok(client_with_failing_platform_date(vec![
                "poly-prod-web".into()
            ]))
        })
        .await;

        assert!(
            report.degraded(),
            "a branch whose DescribePlatformVersion failed is EBL015 coverage that \
             did not happen — a clean exit here lets `--baseline` snapshot it as good"
        );
        assert!(
            report.degrade_reasons.iter().any(|r| {
                r.contains("EBL015 skipped for")
                    && r.contains(FAULTED_BRANCH)
                    && r.contains("DescribePlatformVersion")
            }),
            "the reason must NAME the branch and the call that failed, or the \
             operator cannot tell which coverage is missing: {:?}",
            report.degrade_reasons
        );
    }

    /// A single-region `--fix` is audited under the region it ran in.
    ///
    /// The audit took the `--regions` label, which is `None` without
    /// `--regions`, so every ordinary fix was recorded as
    /// `region=default` — a region that does not exist, on the line an
    /// operator filters by afterwards.
    #[tokio::test]
    async fn a_fix_is_audited_under_the_region_it_ran_in() {
        let env = "lint-fix-region-probe-env";
        let path = crate::util::cache_dir().join("audit.log");
        let before = std::fs::read_to_string(&path).unwrap_or_default();
        run_with_opts(
            vec![None],
            CycleOpts {
                fix: true,
                yes: true,
                ..CycleOpts::default()
            },
            |_| async { Ok(client_with_failing_update(vec![env.into()])) },
        )
        .await;
        let delta = crate::audit::delta::since(&before);
        let lines: Vec<&str> = delta.lines().filter(|l| l.contains(env)).collect();
        assert!(!lines.is_empty(), "the fix attempt is audited");
        // The client's own resolved region, whatever the fixture sets.
        let region = client_with_failing_update(vec![]).context.region.clone();
        for l in &lines {
            assert!(l.contains(&format!("region={region}")), "{l}");
            assert!(!l.contains("region=default"), "{l}");
        }
    }

    /// The same rejection under a preview (no `--yes`) must NOT fail
    /// the cycle: nothing was dispatched.
    #[tokio::test]
    async fn a_preview_never_fails_the_cycle() {
        let report = run_with_opts(
            vec![None],
            CycleOpts {
                fix: true,
                yes: false,
                ..CycleOpts::default()
            },
            |_| async { Ok(client_with_failing_update(vec!["poly-prod-web".into()])) },
        )
        .await;
        assert!(
            !report.fix_dispatch_failed,
            "a preview dispatched nothing and must not exit 1"
        );
        assert!(
            report
                .notes
                .iter()
                .any(|n| matches!(n, CycleNote::FixPlanned { .. })),
            "the preview shows its plan: {:?}",
            report.notes
        );
        assert!(
            !report.notes.iter().any(|n| matches!(
                n,
                CycleNote::FixApplied { .. } | CycleNote::FixFailed { .. }
            )),
            "and claims no dispatch: {:?}",
            report.notes
        );
    }

    /// Each issue's fix comes from its own rule: the plan for EBL001
    /// is EBL001's change, and EBL012 / EBL017 get their own manual
    /// instructions, not another rule's.
    #[tokio::test]
    async fn each_fix_comes_from_the_issue_s_own_rule() {
        let report = run_with_opts(
            vec![None],
            CycleOpts {
                fix: true,
                yes: false,
                ..CycleOpts::default()
            },
            |_| async { Ok(client_with_failing_update(vec!["poly-prod-web".into()])) },
        )
        .await;
        let mut seen = Vec::new();
        for n in &report.notes {
            match n {
                CycleNote::FixPlanned {
                    rule, description, ..
                } => seen.push((rule.as_str(), description.as_str())),
                CycleNote::FixManual {
                    rule, instructions, ..
                } => seen.push((rule.as_str(), instructions.as_str())),
                _ => {}
            }
        }
        let says =
            |rule: &str, text: &str| seen.iter().any(|(r, t)| *r == rule && t.contains(text));
        assert!(says("EBL001", "DeploymentPolicy"), "{seen:#?}");
        assert!(says("EBL012", "no instances are healthy"), "{seen:#?}");
        assert!(says("EBL017", "Managed Platform Updates"), "{seen:#?}");
    }

    fn read_only_cfg(env: &str) -> config::Config {
        let mut cfg = config::Config::default();
        cfg.safety_envs.insert(env.to_string(), true);
        cfg
    }

    /// A safety-pinned env REFUSES the fix, and the refusal counts
    /// (exit 3) only on a real run — and as a refusal, not a failed
    /// dispatch (exit 1).
    ///
    /// The pair matters, and one arm alone would not have caught the
    /// bug that prompted it: extracting the fix block turned
    /// `if yes { failed = true }` into an unconditional `return true`,
    /// which would have made a refused PREVIEW exit 1. Clippy noticed
    /// the assignment it made dead; nothing in the suite did, because
    /// no test reached the refusal branch at all.
    #[tokio::test]
    async fn a_refused_fix_fails_the_cycle_only_on_a_real_run() {
        let env = "poly-prod-web";
        for (yes, expect_failed) in [(true, true), (false, false)] {
            let report = run_with_opts(
                vec![None],
                CycleOpts {
                    fix: true,
                    yes,
                    safety_cfg: read_only_cfg(env),
                    ..CycleOpts::default()
                },
                |_| async { Ok(client_with_failing_update(vec![env.to_string()])) },
            )
            .await;
            assert_eq!(
                report.fix_refused,
                expect_failed,
                "a refusal with --yes={yes} must {} the cycle",
                if expect_failed { "fail" } else { "not fail" }
            );
            assert!(!report.fix_dispatch_failed, "nothing was dispatched");
            assert!(
                report
                    .notes
                    .iter()
                    .any(|n| matches!(n, CycleNote::FixRefused { reason } if reason.contains(env))),
                "the refusal is reported, naming the env: {:?}",
                report.notes
            );
        }
    }

    /// `--env NAME` where NAME is not in the only context being
    /// linted is a USAGE error, reported rather than exited.
    ///
    /// Unreachable from a test until 0.45: `run_cycle` called
    /// `exit_after_drain(2)` here, inside the function extracted to
    /// make the cycle testable, so the single most likely
    /// `ebman lint --env X` mistake was the one branch the seam could
    /// not reach. A test that covers a `process::exit` kills the test
    /// binary; there is no version of this assertion that works
    /// without moving the exit out.
    #[tokio::test]
    async fn an_unknown_env_is_a_usage_error_not_an_exit() {
        let report = run_with_opts(
            vec![None],
            CycleOpts {
                env_name: Some("no-such-env".into()),
                ..CycleOpts::default()
            },
            |_| async { Ok(mock_client(vec!["real-env".into()])) },
        )
        .await;

        let msg = report
            .usage_error
            .as_deref()
            .expect("an unknown env must be reported as a usage error");
        assert!(msg.contains("no-such-env"), "{msg}");
        assert!(
            !report.degraded(),
            "a typo is not a degraded cycle — degraded means the fleet was not \
             seen, and it was: {:?}",
            report.degrade_reasons
        );
        assert!(report.issues.is_empty(), "{:?}", report.issues);
    }

    /// Under multi-region, NAME missing from one region is not a usage
    /// error when it lives in another — the sweep keeps looking. This is
    /// what the test it replaces meant to protect; its fixture put the
    /// env in NO region, and so pinned the typo-passes-CI defect instead.
    #[tokio::test]
    async fn an_env_in_another_region_is_not_a_usage_error() {
        let report = run_with_opts(
            vec![Some("eu-west-1".into()), Some("eu-west-2".into())],
            CycleOpts {
                env_name: Some("target-env".into()),
                ..CycleOpts::default()
            },
            |region| async move {
                Ok(match region.as_deref() {
                    Some("eu-west-2") => mock_client(vec!["target-env".into()]),
                    _ => mock_client(vec!["other-env".into()]),
                })
            },
        )
        .await;
        assert!(report.usage_error.is_none(), "{:?}", report.usage_error);
    }

    /// NAME in NO region, with every region answering, is a usage error
    /// — exactly as it is for one region. It used to exit 0 with "No
    /// issues found", so a typo'd env passed a multi-region CI gate.
    #[tokio::test]
    async fn an_env_in_no_region_is_a_usage_error() {
        let report = run_with_opts(
            vec![Some("eu-west-1".into()), Some("eu-west-2".into())],
            CycleOpts {
                env_name: Some("no-such-env".into()),
                ..CycleOpts::default()
            },
            |_| async { Ok(mock_client(vec!["real-env".into()])) },
        )
        .await;
        let missed = report
            .notes
            .iter()
            .filter(|n| matches!(n, CycleNote::EnvNotInRegion { env, .. } if env == "no-such-env"))
            .count();
        assert_eq!(
            missed, 2,
            "each region says it lacked the env: {:?}",
            report.notes
        );
        let msg = report.usage_error.expect("a typo is a usage error");
        assert!(
            msg.contains("no-such-env") && msg.contains("2 regions"),
            "{msg}"
        );
    }

    /// The other way a region fails to answer: its client builds, but
    /// listing its environments is refused. Same verdict.
    #[tokio::test]
    async fn an_env_missing_where_a_region_would_not_list_is_not_a_usage_error() {
        let report = run_with_opts(
            vec![Some("eu-west-1".into()), Some("eu-west-2".into())],
            CycleOpts {
                env_name: Some("maybe-env".into()),
                ..CycleOpts::default()
            },
            |region| async move {
                Ok(match region.as_deref() {
                    Some("eu-west-2") => mock_client_inner(
                        vec![],
                        MockFaults {
                            listing_rejected: true,
                            ..MockFaults::default()
                        },
                    ),
                    _ => mock_client(vec!["other-env".into()]),
                })
            },
        )
        .await;
        assert!(report.usage_error.is_none(), "{:?}", report.usage_error);
        assert!(
            report.degraded(),
            "the region that would not list degrades the run"
        );
    }

    /// ...but not when a region could not be listed: NAME may be there.
    /// The cycle is degraded instead, which already fails the run —
    /// calling it a typo would claim more than was seen.
    #[tokio::test]
    async fn an_env_missing_where_a_region_did_not_answer_is_not_a_usage_error() {
        let report = run_with_opts(
            vec![Some("eu-west-1".into()), Some("eu-west-2".into())],
            CycleOpts {
                env_name: Some("maybe-env".into()),
                ..CycleOpts::default()
            },
            |region| async move {
                match region.as_deref() {
                    Some("eu-west-2") => Err(color_eyre::eyre::eyre!("no credentials")),
                    _ => Ok(mock_client(vec!["other-env".into()])),
                }
            },
        )
        .await;
        assert!(report.usage_error.is_none(), "{:?}", report.usage_error);
        assert!(report.degraded(), "the unanswered region degrades the run");
    }

    /// A region whose client cannot be built degrades the cycle, and
    /// says which region and why.
    ///
    /// This is the wiring the refactor exists to expose. Before it,
    /// the only way to reach this path was to run the binary against
    /// real AWS with broken credentials and read an exit code.
    #[tokio::test]
    async fn a_region_that_will_not_connect_degrades_the_cycle() {
        let report = run_with(vec![Some("eu-west-2".into())], |_| async {
            Err(color_eyre::eyre::eyre!("no credentials"))
        })
        .await;

        assert!(
            report.degraded(),
            "a region that never answered means the issue set is not a full picture"
        );
        assert_eq!(
            report.degrade_reasons.len(),
            1,
            "{:?}",
            report.degrade_reasons
        );
        let reason = &report.degrade_reasons[0];
        assert!(
            reason.contains("eu-west-2"),
            "the reason must name WHICH region: {reason}"
        );
        assert!(
            reason.contains("no credentials"),
            "and carry the cause, or an operator cannot act on it: {reason}"
        );
        assert!(report.issues.is_empty());
        assert!(!report.fix_dispatch_failed, "nothing was dispatched");
    }

    /// One region failing does not abandon the others, and the report
    /// carries both halves.
    #[tokio::test]
    async fn a_partial_outage_reports_both_what_worked_and_what_did_not() {
        let report = run_with(
            vec![Some("eu-west-2".into()), Some("us-east-1".into())],
            |region| async move {
                if region.as_deref() == Some("eu-west-2") {
                    Err(color_eyre::eyre::eyre!("no credentials"))
                } else {
                    Ok(mock_client(vec!["poly-prod".to_string()]))
                }
            },
        )
        .await;

        assert!(
            report.degraded(),
            "a cycle that skipped a region is incomplete even though the other \
             region answered — this is the distinction the whole type exists for"
        );
        assert_eq!(
            report.degrade_reasons.len(),
            1,
            "{:?}",
            report.degrade_reasons
        );
        assert!(report.degrade_reasons[0].contains("eu-west-2"));
        assert!(
            !report.degrade_reasons[0].contains("us-east-1"),
            "the region that worked must not appear as a failure"
        );
    }

    /// A clean cycle is not degraded — or `degraded()` is satisfied by
    /// returning true always.
    #[tokio::test]
    async fn a_cycle_where_every_region_answers_is_not_degraded() {
        let report = run_with(vec![Some("us-east-1".into())], |_| async {
            Ok(mock_client(vec!["poly-prod".to_string()]))
        })
        .await;
        assert!(
            !report.degraded(),
            "every region answered: {:?}",
            report.degrade_reasons
        );
    }
}

#[cfg(test)]
mod body {
    use super::cycle_wiring::{mock_client_inner, mock_client_on_fix, MockFaults};
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Outcome {
        code: i32,
        out: String,
        err: String,
        clients: usize,
    }

    /// A write environment with no profile and a store of its own,
    /// holding an `ebman freeze` for `reason` if one is given.
    fn write_env(frozen: Option<&str>) -> crate::cli::WriteEnv<()> {
        let env = crate::cli::WriteEnv::for_tests(None, ());
        if let Some(reason) = frozen {
            env.freeze
                .declare_persistent(reason, true)
                .expect("declared");
        }
        env
    }

    fn setup() -> LintSetup {
        LintSetup {
            disabled: vec![],
            fix_disabled: vec![],
            safety_cfg: config::Config::default(),
            post_webhook: Box::new(|_| {}),
        }
    }

    /// One lint run over the mock fleet `api` with `faults`, `frozen`
    /// standing in for the freeze, and a `--watch` stop that is already
    /// pressed.
    async fn lint(args: &[&str], faults: MockFaults, frozen: Option<&str>) -> Outcome {
        let argv: Vec<String> = std::iter::once("lint")
            .chain(args.iter().copied())
            .map(String::from)
            .collect();
        let clients = AtomicUsize::new(0);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = lint_body(
            &argv,
            setup,
            write_env(frozen),
            |_region| {
                clients.fetch_add(1, Ordering::SeqCst);
                async move { Ok(mock_client_inner(vec!["api".into()], faults)) }
            },
            async {},
            &mut out,
            &mut err,
        )
        .await;
        Outcome {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
            clients: clients.into_inner(),
        }
    }

    /// `update_rejected` also serves `AllAtOnce` on four instances, so
    /// EBL001 fires.
    fn findings() -> MockFaults {
        MockFaults {
            update_rejected: true,
            ..Default::default()
        }
    }

    fn degraded() -> MockFaults {
        MockFaults {
            health_rejected: true,
            ..Default::default()
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ebman-lint-body-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("baseline.json")
    }

    #[tokio::test]
    async fn exit_codes_follow_the_table() {
        let r = lint(&["--rules", "EBL001"], MockFaults::default(), None).await;
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert!(r.out.contains("✓ No issues found"), "{}", r.out);

        let r = lint(&[], findings(), None).await;
        assert_eq!(r.code, 3, "{}", r.err);
        assert!(r.out.contains("EBL001\tapi\t"), "{}", r.out);

        let r = lint(&["--rules", "EBL001"], degraded(), None).await;
        assert_eq!(r.code, 1, "clean but incomplete is not clean: {}", r.err);

        let r = lint(&["--fix"], MockFaults::default(), None).await;
        assert_eq!(r.code, 2, "--fix needs --yes or --dry-run");
        assert_eq!(r.clients, 0);
    }

    /// A usage error is decided before any config is read, so a broken
    /// project config's warnings do not bury it.
    #[tokio::test]
    async fn a_usage_error_reads_no_config() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = lint_body(
            &["lint".to_string(), "--bogus".to_string()],
            || panic!("config read for a usage error"),
            write_env(None),
            |_| async { Err(color_eyre::eyre::eyre!("no client")) },
            async {},
            &mut out,
            &mut err,
        )
        .await;
        assert_eq!(code, 2);
    }

    /// `--fix --yes` honours the env and account pins it was set up
    /// with: the refusal, not an `UpdateEnvironment` failure, is what
    /// stops it. Pins the setup's safety config and ambient profile
    /// reaching the cycle, which every other test leaves at defaults.
    #[tokio::test]
    async fn a_pinned_fix_is_refused_by_its_pin() {
        async fn fix(cfg: config::Config, profile: Option<&str>) -> (i32, String) {
            let profile = profile.map(String::from);
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = lint_body(
                &["lint".to_string(), "--fix".to_string(), "--yes".to_string()],
                || LintSetup {
                    disabled: vec![],
                    fix_disabled: vec![],
                    safety_cfg: cfg,
                    ..setup()
                },
                crate::cli::WriteEnv::for_tests(profile.as_deref(), ()),
                |_| async { Ok(mock_client_inner(vec!["api".into()], findings())) },
                async {},
                &mut out,
                &mut err,
            )
            .await;
            (code, String::from_utf8(err).unwrap())
        }
        let mut cfg = config::Config::default();
        cfg.safety_envs.insert("api".into(), true);
        let (code, err) = fix(cfg, None).await;
        assert_eq!(code, 3, "a refused write exits 3: {err}");
        assert!(
            err.contains("refusing api — pinned by safety.envs.api.read_only"),
            "{err}"
        );

        let mut cfg = config::Config::default();
        cfg.safety_accounts.insert("ops".into(), true);
        let (code, err) = fix(cfg, Some("ops")).await;
        assert_eq!(code, 3, "{err}");
        assert!(
            err.contains("refusing api — pinned by safety.accounts.ops"),
            "{err}"
        );
    }

    /// A pinned env with nothing to set is not refused: the gate is asked
    /// only when a fix would dispatch. The default mock fleet's findings
    /// have manual fixes only, and `--fix --yes` over a permanently pinned
    /// env exited 3 and wrote a refusal every run, for a write that was
    /// never going to happen. With an auto-fixable finding it still is.
    #[tokio::test]
    async fn a_pin_refuses_only_what_would_be_set() {
        async fn fix(env: &'static str, faults: MockFaults) -> (i32, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = lint_body(
                &["lint".to_string(), "--fix".to_string(), "--yes".to_string()],
                || {
                    let mut safety_cfg = config::Config::default();
                    safety_cfg.safety_envs.insert(env.into(), true);
                    LintSetup {
                        safety_cfg,
                        ..setup()
                    }
                },
                write_env(None),
                |_| async move { Ok(mock_client_inner(vec![env.into()], faults)) },
                async {},
                &mut out,
                &mut err,
            )
            .await;
            (code, String::from_utf8(err).unwrap())
        }
        let before = crate::audit::delta::mark();
        let (code, err) = fix("poly-manual-only", MockFaults::default()).await;
        assert_eq!(
            code, 0,
            "nothing would be set, so nothing was refused: {err}"
        );
        assert!(!err.contains("refusing"), "{err}");
        assert!(
            crate::audit::delta::lines_for(&before, "poly-manual-only").is_empty(),
            "no refusal of a write that would not happen"
        );

        let (code, err) = fix(
            "poly-fixable",
            MockFaults {
                fixable: true,
                ..MockFaults::default()
            },
        )
        .await;
        assert_eq!(code, 3, "{err}");
        assert!(err.contains("refusing poly-fixable — pinned"), "{err}");
    }

    #[tokio::test]
    async fn quiet_prints_nothing_and_still_exits_with_the_finding() {
        let r = lint(&["--quiet"], findings(), None).await;
        assert_eq!(r.code, 3, "{}", r.err);
        assert!(r.out.is_empty(), "{}", r.out);
    }

    #[tokio::test]
    async fn a_freeze_stops_a_fix_but_not_a_read() {
        let before = crate::audit::delta::mark();
        let r = lint(&["--fix", "--yes"], findings(), Some("incident #4321")).await;
        assert_eq!(r.code, 3, "{}", r.err);
        assert_eq!(r.clients, 0, "refused before any client: it needs no AWS");
        assert!(
            r.err
                .contains("ebman lint --fix: refusing — fleet freeze active (incident #4321)"),
            "{}",
            r.err
        );
        // Audited under the label the fix dispatch logs.
        let refused = crate::audit::delta::lines_matching(&before, |l| {
            l.contains("stage=refused")
                && l.contains("action=SetOption")
                && l.contains("target=-")
                && l.contains("rule=frozen")
        });
        assert_eq!(refused.len(), 1, "{refused:?}");

        let r = lint(&["--fix", "--dry-run"], findings(), Some("deploys frozen")).await;
        assert_ne!(r.code, 3, "a dry run plans nothing: {}", r.err);
        let r = lint(&[], findings(), Some("deploys frozen")).await;
        assert!(r.clients > 0, "a read is not a write");
    }

    /// An unreadable safety config outranks a freeze, as the gate ranks
    /// them: the operator is told the rules could not be read, not only
    /// that the fleet is frozen. The up-front check used to hard-code
    /// "frozen".
    #[tokio::test]
    async fn an_unreadable_safety_config_outranks_a_freeze() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = lint_body(
            &["lint".to_string(), "--fix".to_string(), "--yes".to_string()],
            || {
                let mut safety_cfg = config::Config::default();
                safety_cfg
                    .safety_parse_errors
                    .push("safety.envs.api: no read_only field".into());
                LintSetup {
                    safety_cfg,
                    ..setup()
                }
            },
            write_env(Some("incident #5")),
            |_| async { Ok(mock_client_inner(vec!["api".into()], findings())) },
            async {},
            &mut out,
            &mut err,
        )
        .await;
        let err = String::from_utf8(err).unwrap();
        assert_eq!(code, 3, "{err}");
        assert!(
            err.contains("refusing api — safety config unreadable: safety.envs.api"),
            "{err}"
        );
        assert!(!err.contains("fleet freeze active"), "{err}");
    }

    /// A freeze declared while `--fix --yes` is part-way through stops
    /// the envs after it: each is refused, named and audited, the envs
    /// before it stay fixed, and the run exits 3 as a refused write.
    ///
    /// The freeze used to be read once, up front, so a long multi-region
    /// run fixed every env after an incident was declared.
    #[tokio::test]
    async fn a_freeze_declared_mid_run_stops_the_envs_after_it() {
        let (first, second) = ("poly-midrun-api", "poly-midrun-web");
        let env = write_env(None);
        // The operator declares it once the first env's fix has landed.
        let store = env.freeze.clone();
        let declare: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(move || {
            store
                .declare_persistent("incident #77", true)
                .expect("declared");
        });
        let before = crate::audit::delta::mark();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = lint_body(
            &["lint".to_string(), "--fix".to_string(), "--yes".to_string()],
            setup,
            env,
            |_| {
                let declare = declare.clone();
                async move {
                    Ok(mock_client_on_fix(
                        vec![first.into(), second.into()],
                        MockFaults {
                            fixable: true,
                            ..MockFaults::default()
                        },
                        declare,
                    ))
                }
            },
            async {},
            &mut out,
            &mut err,
        )
        .await;
        let (out, err) = (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        );
        assert_eq!(code, 3, "out: {out}\nerr: {err}");
        assert!(out.contains(&format!("ok ({first}): applied")), "{out}");
        assert!(!out.contains(&format!("ok ({second})")), "{out}");
        assert!(
            err.contains(&format!(
                "ebman lint --fix: refusing {second} — fleet freeze active (incident #77)"
            )),
            "{err}"
        );
        let refused = crate::audit::delta::lines_for(&before, second);
        assert!(
            refused
                .iter()
                .any(|l| l.contains("stage=refused") && l.contains("rule=frozen")),
            "{refused:?}"
        );
        assert!(
            crate::audit::delta::lines_for(&before, first)
                .iter()
                .all(|l| !l.contains("stage=refused")),
            "the env fixed before the freeze was not refused"
        );
    }

    #[tokio::test]
    async fn a_baseline_grandfathers_findings_and_refuses_a_degraded_snapshot() {
        let path = temp("snap");
        let p = path.to_str().unwrap();
        let r = lint(&["--baseline", p], findings(), None).await;
        assert_eq!(r.code, 0, "a snapshot always exits 0: {}", r.err);
        assert!(std::fs::read_to_string(&path).unwrap().contains("EBL001"));

        let r = lint(&["--against-baseline", p], findings(), None).await;
        assert_eq!(r.code, 0, "{}", r.err);
        assert!(r.out.contains("No drift vs baseline"), "{}", r.out);

        let fresh = temp("fresh");
        let r = lint(
            &["--against-baseline", fresh.to_str().unwrap()],
            findings(),
            None,
        )
        .await;
        assert_eq!(r.code, 1, "no baseline to read: {}", r.err);
        std::fs::write(&fresh, r#"{"issues":[]}"#).unwrap();
        let r = lint(
            &["--against-baseline", fresh.to_str().unwrap(), "--json"],
            findings(),
            None,
        )
        .await;
        assert_eq!(r.code, 3, "a finding the baseline lacks is new: {}", r.err);
        let v: serde_json::Value = serde_json::from_str(r.out.trim()).unwrap();
        let new: Vec<&str> = v["new"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["rule_id"].as_str().unwrap())
            .collect();
        assert!(new.contains(&"EBL001"), "{new:?}");

        let degraded_path = temp("degraded");
        let r = lint(
            &["--baseline", degraded_path.to_str().unwrap()],
            degraded(),
            None,
        )
        .await;
        assert_eq!(r.code, 1, "{}", r.err);
        assert!(!degraded_path.exists(), "nothing snapshotted");
        for f in [path, fresh, degraded_path] {
            let _ = std::fs::remove_dir_all(f.parent().unwrap());
        }
    }

    /// A snapshot that cannot be written exits 1 and says where, rather
    /// than reporting the baseline adopted. The degraded refusal above
    /// exits 1 too, so this one is told apart by its message.
    #[tokio::test]
    async fn a_baseline_that_cannot_be_written_exits_1() {
        let scratch = temp("unwritable");
        let path = scratch.with_file_name("no-such-dir").join("baseline.json");
        let r = lint(&["--baseline", path.to_str().unwrap()], findings(), None).await;
        assert_eq!(r.code, 1, "{}", r.err);
        assert!(
            r.err.contains("ebman lint --baseline: write ") && r.err.contains("no-such-dir"),
            "{}",
            r.err
        );
        assert!(!r.err.contains("wrote"), "{}", r.err);
        let _ = std::fs::remove_dir_all(scratch.parent().unwrap());
    }

    /// `run` hands the body the real POST. Every webhook test above
    /// records through the seam, so a `run` passing a no-op would leave
    /// them all green while no channel ever heard from a watch.
    #[test]
    fn run_posts_the_webhook_through_fire_webhook() {
        let src = crate::tests::scan::production_source("cli/lint.rs");
        let body = crate::tests::scan::fn_bodies(&src)
            .into_iter()
            .find(|(name, _)| name == "run")
            .expect("`run` is defined")
            .1;
        let seam = &body[body
            .find("post_webhook:")
            .expect("`run` sets the webhook seam")..];
        let seam = &seam[..seam.find("}),").expect("the seam closure ends")];
        let call = &seam[seam
            .find("audit::fire_webhook(")
            .unwrap_or_else(|| panic!("`run` must post through `audit::fire_webhook`: {seam}"))..];
        // The arguments in order: `detail` and `when` are both `&str`,
        // so a swap compiles. Joined here, so this is not a match of the
        // production line.
        let args: String = call["audit::fire_webhook(".len()..]
            .split(')')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        let expected = [
            "p.url",
            "None",
            "p.profile",
            "p.region",
            "p.detail",
            "p.when",
        ]
        .join(",");
        assert_eq!(
            args, expected,
            "`run` must pass every field, in order: {call}"
        );
    }

    /// The stop signal ends a watch after the cycle in flight, and the
    /// exit is that cycle's. Bounded: a watch that ignores its stop
    /// otherwise never returns, and a hung test reports nothing.
    #[tokio::test(start_paused = true)]
    async fn a_watch_stops_on_the_signal_with_the_last_cycles_code() {
        let r = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            lint(&["--watch", "--interval", "60s"], findings(), None),
        )
        .await
        .expect("the watch stopped on the signal");
        assert_eq!(r.code, 3, "{}", r.err);
        assert_eq!(r.clients, 1, "one cycle");
        assert!(r.err.contains("(watch interrupted)"), "{}", r.err);
    }

    /// A `--watch` run over a scripted fleet: cycle `i` reads the fleet
    /// with `script[i]`, and the stop is pressed once every cycle has
    /// run. Returns the outcome and every webhook post, by detail.
    async fn watch(args: &[&str], script: &[MockFaults]) -> (Outcome, Vec<String>) {
        let argv: Vec<String> = ["lint", "--watch", "--interval", "1"]
            .into_iter()
            .chain(args.iter().copied())
            .map(String::from)
            .collect();
        let posts = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = posts.clone();
        let cycles = AtomicUsize::new(0);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = lint_body(
            &argv,
            move || LintSetup {
                post_webhook: Box::new(move |p| {
                    assert_eq!(p.url, "https://hooks.example/lint");
                    assert_eq!(p.region, "default", "one region, none named");
                    recorded.lock().unwrap().push(p.detail.to_string());
                }),
                ..setup()
            },
            write_env(None),
            |_region| {
                let faults = script[cycles.fetch_add(1, Ordering::SeqCst).min(script.len() - 1)];
                async move { Ok(mock_client_inner(vec!["api".into()], faults)) }
            },
            async {
                // The interval is a second and this polls every
                // millisecond, so the stop wins the race only once the
                // last cycle has run. A run that never gets there stops
                // too, for its asserts to fail rather than this to hang.
                let give_up = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
                while cycles.load(Ordering::SeqCst) < script.len()
                    && tokio::time::Instant::now() < give_up
                {
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                }
            },
            &mut out,
            &mut err,
        )
        .await;
        let outcome = Outcome {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
            clients: cycles.into_inner(),
        };
        let posts = posts.lock().unwrap().clone();
        (outcome, posts)
    }

    /// `--webhook` posts when the cycle's findings change, and only
    /// then: the first findings, not the same findings a minute later,
    /// the all-clear, nothing for a degraded cycle (whose findings are
    /// incomplete), and a change measured against the last full cycle.
    #[tokio::test(start_paused = true)]
    async fn the_webhook_posts_a_change_and_suppresses_a_degraded_cycle() {
        let hook = [
            "--rules",
            "EBL001",
            "--webhook",
            "https://hooks.example/lint",
        ];
        let (r, posts) = watch(
            &hook,
            &[
                findings(),
                findings(),
                MockFaults::default(),
                degraded(),
                findings(),
            ],
        )
        .await;
        assert_eq!(r.clients, 5, "five cycles: {}", r.err);
        assert_eq!(posts.len(), 3, "{posts:#?}");
        assert!(
            posts[0].contains("EBL001 api"),
            "first findings: {}",
            posts[0]
        );
        assert_eq!(posts[1], "lint: ✓ clean (previous issues cleared)");
        assert!(posts[2].contains("EBL001 api"), "found again: {}", posts[2]);
        assert_eq!(
            r.err.matches("webhook suppressed").count(),
            1,
            "the degraded cycle says why it did not post: {}",
            r.err
        );

        // A fleet clean from the first cycle has cleared nothing.
        let (_, posts) = watch(&hook, &[MockFaults::default(), MockFaults::default()]).await;
        assert!(posts.is_empty(), "{posts:#?}");
    }

    /// A multi-cycle `--watch` exits with its last cycle's state, not
    /// its first's or its worst's.
    #[tokio::test(start_paused = true)]
    async fn a_watch_exits_with_its_last_cycles_state() {
        let rules = ["--rules", "EBL001"];
        let (r, _) = watch(&rules, &[findings(), MockFaults::default()]).await;
        assert_eq!(r.code, 0, "cleared by the last cycle: {}", r.err);
        let (r, _) = watch(&rules, &[MockFaults::default(), findings()]).await;
        assert_eq!(r.code, 3, "found in the last cycle: {}", r.err);
        let (r, _) = watch(&rules, &[findings(), degraded()]).await;
        assert_eq!(r.code, 1, "the last cycle was incomplete: {}", r.err);
        assert_eq!(r.clients, 2);
        // Findings outrank an incomplete run, so only a clean cycle can
        // show the outage before it was forgotten.
        let (r, _) = watch(&rules, &[degraded(), MockFaults::default()]).await;
        assert_eq!(r.code, 0, "a full, clean cycle after an outage: {}", r.err);
    }
}
