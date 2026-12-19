//! Elastic Beanstalk itself — the domain this tool is built around.
//!
//! Everything here is EB-shaped: environments and their health, the
//! application/version model, option settings, saved-configuration
//! templates, platform upgrades. The other `aws/*` modules are the
//! generic AWS surface any operator TUI would want; this one is the
//! part that makes ebman specifically an Elastic Beanstalk tool.

use super::*;

#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub at: Option<jiff::Timestamp>,
    pub env: String,
    pub application: String,
    pub message: String,
    pub severity: String,
    /// Application version label this event relates to, when EB
    /// tags it (deploy events carry it). `None` for events with no
    /// associated version. Drives `:rollback`'s previous-version
    /// detection.
    pub version_label: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Instance {
    pub id: String,
    pub health: String, // Ok / Warning / Degraded / Severe / Info / NoData / Unknown / Pending
    pub color: String,  // Green / Yellow / Red / Grey
    pub causes: Vec<String>,
    pub instance_type: String,
    pub availability_zone: String,
    pub launched_at: Option<jiff::Timestamp>,
    /// Enhanced health's last window (usually 10s) for this instance.
    /// `None` without enhanced health, or before the agent reports.
    pub app_stats: Option<InstanceAppStats>,
}

/// One instance's request rate, latency, status mix and CPU, as
/// `DescribeInstancesHealth` reports them for its last window. Fetched
/// with the instance list already; read by the App tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InstanceAppStats {
    pub requests_per_sec: Option<f64>,
    pub p99_secs: Option<f64>,
    /// Percent of requests, not counts: the API reports shares.
    pub pct_4xx: Option<i32>,
    pub pct_5xx: Option<i32>,
    /// 100 minus idle.
    pub cpu_pct: Option<f64>,
}

/// Map enhanced health's `ApplicationMetrics` and `System` to
/// [`InstanceAppStats`], or `None` when neither says anything.
///
/// `request_count` is documented two ways (per second, and per window
/// alongside `duration`); the window reading is what `eb health` shows
/// as requests per second, so it is divided by `duration` when there is
/// one.
pub(crate) fn instance_app_stats(
    h: &aws_sdk_elasticbeanstalk::types::SingleInstanceHealth,
) -> Option<InstanceAppStats> {
    let app = h.application_metrics();
    let stats = InstanceAppStats {
        requests_per_sec: app.map(|a| match a.duration() {
            Some(d) if d > 0 => f64::from(a.request_count()) / f64::from(d),
            _ => f64::from(a.request_count()),
        }),
        p99_secs: app.and_then(|a| a.latency()).and_then(|l| l.p99()),
        pct_4xx: app
            .and_then(|a| a.status_codes())
            .and_then(|s| s.status4xx()),
        pct_5xx: app
            .and_then(|a| a.status_codes())
            .and_then(|s| s.status5xx()),
        cpu_pct: h
            .system()
            .and_then(|s| s.cpu_utilization())
            .and_then(|c| c.idle())
            .map(|idle| (100.0 - idle).clamp(0.0, 100.0)),
    };
    (stats != InstanceAppStats::default()).then_some(stats)
}

/// One environment's enhanced-health rollup, as the console's banner
/// shows it: `DescribeEnvironmentHealth` with every attribute. The list
/// view's four-colour `health` comes from `DescribeEnvironments` and
/// says nothing about why.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct EnvHealth {
    /// Enhanced health's own word (`Ok`, `Warning`, `Degraded`,
    /// `Severe`, `Info`, `Pending`, `Unknown`, `Suspended`), finer than
    /// the colour.
    pub health_status: String,
    pub color: String,
    /// The sentences behind the banner, e.g. "50.0 % of the requests
    /// are failing with HTTP 5xx". Empty means enhanced health named
    /// none, which is not the same as not having asked.
    pub causes: Vec<String>,
    pub refreshed_at: Option<jiff::Timestamp>,
    /// Over EB's last window, usually 10 seconds. `None` when EB
    /// reported no application metrics at all.
    pub requests_per_sec: Option<f64>,
    /// Percent of requests, as the API reports them.
    pub pct_2xx: Option<i32>,
    pub pct_3xx: Option<i32>,
    pub pct_4xx: Option<i32>,
    pub pct_5xx: Option<i32>,
    pub p50_secs: Option<f64>,
    pub p90_secs: Option<f64>,
    pub p99_secs: Option<f64>,
}

/// Map a `DescribeEnvironmentHealth` answer to [`EnvHealth`]. Requests
/// per second as [`instance_app_stats`] reads them: the count over the
/// window's `duration` when there is one.
pub(crate) fn env_health_from(
    out: &aws_sdk_elasticbeanstalk::operation::describe_environment_health::DescribeEnvironmentHealthOutput,
) -> EnvHealth {
    let app = out.application_metrics();
    let codes = app.and_then(|a| a.status_codes());
    let latency = app.and_then(|a| a.latency());
    EnvHealth {
        health_status: out.health_status().unwrap_or_default().to_string(),
        color: out.color().unwrap_or_default().to_string(),
        causes: out.causes().to_vec(),
        refreshed_at: out
            .refreshed_at()
            .and_then(|d| jiff::Timestamp::new(d.secs(), d.subsec_nanos() as i32).ok()),
        requests_per_sec: app.map(|a| match a.duration() {
            Some(d) if d > 0 => f64::from(a.request_count()) / f64::from(d),
            _ => f64::from(a.request_count()),
        }),
        pct_2xx: codes.and_then(|c| c.status2xx()),
        pct_3xx: codes.and_then(|c| c.status3xx()),
        pct_4xx: codes.and_then(|c| c.status4xx()),
        pct_5xx: codes.and_then(|c| c.status5xx()),
        p50_secs: latency.and_then(|l| l.p50()),
        p90_secs: latency.and_then(|l| l.p90()),
        p99_secs: latency.and_then(|l| l.p99()),
    }
}

/// A managed platform update EB has scheduled or is running for one
/// environment (`DescribeEnvironmentManagedActions`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ManagedAction {
    pub id: String,
    /// `PlatformUpdate`, `InstanceRefresh`, `Unknown`.
    pub action_type: String,
    pub description: String,
    /// `Scheduled`, `Pending`, `Running`, `Unknown`.
    pub status: String,
    /// When the maintenance window that will run it opens. `None` for one
    /// that is already running, or that EB gave no window for.
    pub window_start: Option<jiff::Timestamp>,
}

/// One managed update EB ran, or tried to
/// (`DescribeEnvironmentManagedActionHistory`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ManagedActionRecord {
    pub id: String,
    pub action_type: String,
    pub description: String,
    /// `Completed`, `Failed`, `Unknown`.
    pub status: String,
    /// Empty when it did not fail. `UpdateCancelled`, `CancellationFailed`,
    /// `RollbackFailed`, `RollbackSuccessful`, `InternalFailure`,
    /// `InvalidEnvironmentState`, `PermissionsError`.
    pub failure_type: String,
    pub failure_description: String,
    pub executed: Option<jiff::Timestamp>,
    pub finished: Option<jiff::Timestamp>,
}

/// Whether `env` has an update to abort: only while it is Updating.
/// The TUI, the CLI and MCP all ask this before dispatching, rather than
/// auditing a dispatch EB then refuses. Pure.
pub(crate) fn abort_allowed(env: &Environment) -> std::result::Result<(), String> {
    if env.status.eq_ignore_ascii_case("Updating") {
        return Ok(());
    }
    Err(format!(
        "'{}' is {}, not updating: there is no update to abort",
        env.name, env.status
    ))
}

/// Whether `env` and `other` can swap CNAMEs: two environments of one
/// application (EB swaps within one, and in one region, which the caller
/// has already matched). Asked by the TUI, the CLI and MCP. Pure.
pub(crate) fn swap_allowed(
    env: &Environment,
    other: &Environment,
) -> std::result::Result<(), String> {
    if env.name == other.name {
        return Err("an environment cannot swap CNAMEs with itself".into());
    }
    if env.application != other.application {
        return Err(format!(
            "'{}' is in application '{}' and '{}' in '{}': EB swaps CNAMEs \
             within one application",
            env.name, env.application, other.name, other.application
        ));
    }
    Ok(())
}

/// Whether `env` has a dead-letter queue to redrive: a worker env. Pure.
pub(crate) fn redrive_tier(env: &Environment) -> std::result::Result<(), String> {
    if env.tier.eq_ignore_ascii_case("Worker") {
        return Ok(());
    }
    Err(format!(
        "{} is not a worker env: there is no dead-letter queue to redrive",
        env.name
    ))
}

/// The `(dead-letter, source)` queue URLs a redrive moves between, or why
/// there is none; when `starting`, an empty dead-letter queue is refused
/// too (a status or cancel reads an empty one fine). The TUI and MCP both
/// decide by this. Pure.
pub(crate) fn redrive_queues(
    env_name: &str,
    queues: &WorkerQueues,
    starting: bool,
) -> std::result::Result<(String, String), String> {
    let (Some(dlq), Some(main)) = (queues.dlq_url.clone(), queues.main_url.clone()) else {
        return Err(format!(
            "'{env_name}' has no dead-letter queue and source queue to redrive between"
        ));
    };
    if starting && queues.dlq_stats.as_ref().is_some_and(|q| q.visible == 0) {
        return Err(format!(
            "the dead-letter queue of '{env_name}' is empty: nothing to redrive"
        ));
    }
    Ok((dlq, main))
}

/// An auto-scaling group's min and max, checked as the TUI, the CLI and
/// MCP take them: neither negative, min no more than max, and max within the
/// 10,000 instances EB allows. The error names what is wrong.
pub(crate) fn scale_bounds(min: i64, max: i64) -> std::result::Result<(i32, i32), String> {
    if min < 0 || max < 0 {
        return Err(format!(
            "min and max must not be negative (got {min}..{max})"
        ));
    }
    if min > max {
        return Err(format!("min {min} is more than max {max}"));
    }
    if max > 10_000 {
        return Err(format!(
            "max {max} is more than the 10000 instances EB allows"
        ));
    }
    // In range by the checks above.
    Ok((min as i32, max as i32))
}

/// An EB event severity's rank, lowest first, or `None` for a word EB
/// does not use. `DescribeEvents` returns events at or above the
/// severity asked for; this is the same order, for demo and for a
/// second check of what came back.
pub(crate) fn event_severity_rank(severity: &str) -> Option<u8> {
    ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "FATAL"]
        .iter()
        .position(|s| s.eq_ignore_ascii_case(severity))
        .and_then(|p| u8::try_from(p).ok())
}

/// Whether `e` is no older than `since` and at or above `min_severity`.
/// An event with no time passes a `since` (it cannot be shown older),
/// and one with a severity EB never uses passes nothing but `None`.
pub(crate) fn event_passes(
    e: &Event,
    since: Option<jiff::Timestamp>,
    min_severity: Option<u8>,
) -> bool {
    let recent = match (since, e.at) {
        (Some(cut), Some(at)) => at >= cut,
        _ => true,
    };
    let severe = match min_severity {
        None => true,
        Some(min) => event_severity_rank(&e.severity).is_some_and(|r| r >= min),
    };
    recent && severe
}

/// An application's version retention policy, the rules that are on.
/// EB deletes the oldest versions past `max_count`, and those older than
/// `max_age_days`, as each new version is created.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VersionLifecycle {
    pub max_count: Option<i32>,
    pub max_age_days: Option<i32>,
    /// Delete each version's source bundle from S3 along with it.
    pub delete_source: bool,
    /// The role EB deletes versions under.
    pub service_role: Option<String>,
    /// Both rules exactly as EB reported them, when this policy was read
    /// rather than built: a disabled rule's value and each rule's own
    /// source-deletion flag, which the fields above fold away. Setting a
    /// read policy back (an undo) sends these, so it restores what was
    /// there rather than an approximation of it.
    pub as_read: Option<[LifecycleRule; 2]>,
}

/// One retention rule as EB holds it: count (`[0]`) or age (`[1]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LifecycleRule {
    pub enabled: bool,
    pub value: Option<i32>,
    pub delete_source: Option<bool>,
}

impl VersionLifecycle {
    /// Whether any rule is on: an app with none keeps every version.
    pub(crate) fn retains_any(&self) -> bool {
        self.max_count.is_some() || self.max_age_days.is_some()
    }

    /// One line: `max 200 versions, delete source from S3`, `none`.
    pub(crate) fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(n) = self.max_count {
            parts.push(format!("max {n} versions"));
        }
        if let Some(d) = self.max_age_days {
            parts.push(format!("max {d} days old"));
        }
        if parts.is_empty() {
            return "none — every version is kept".into();
        }
        if self.delete_source {
            parts.push("delete source from S3".into());
        }
        parts.join(", ")
    }
}

/// One application's versions and what keeps them in check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AppRetention {
    pub app: String,
    pub versions: usize,
    pub policy: VersionLifecycle,
}

/// The two rules a policy sets, count then age: exactly as read when it
/// was read, otherwise from its fields (an unset rule off, each sharing
/// the one source-deletion flag). Pure.
pub(crate) fn policy_rules(policy: &VersionLifecycle) -> [LifecycleRule; 2] {
    if let Some(rules) = policy.as_read {
        return rules;
    }
    let rule = |value: Option<i32>| LifecycleRule {
        enabled: value.is_some(),
        value,
        delete_source: Some(policy.delete_source),
    };
    [rule(policy.max_count), rule(policy.max_age_days)]
}

pub(crate) fn version_lifecycle_from(
    c: Option<&aws_sdk_elasticbeanstalk::types::ApplicationResourceLifecycleConfig>,
) -> VersionLifecycle {
    let Some(c) = c else {
        return VersionLifecycle::default();
    };
    let v = c.version_lifecycle_config();
    let as_read = [
        v.and_then(|v| v.max_count_rule())
            .map(|r| LifecycleRule {
                enabled: r.enabled(),
                value: r.max_count(),
                delete_source: r.delete_source_from_s3(),
            })
            .unwrap_or_default(),
        v.and_then(|v| v.max_age_rule())
            .map(|r| LifecycleRule {
                enabled: r.enabled(),
                value: r.max_age_in_days(),
                delete_source: r.delete_source_from_s3(),
            })
            .unwrap_or_default(),
    ];
    let count = v.and_then(|v| v.max_count_rule()).filter(|r| r.enabled());
    let age = v.and_then(|v| v.max_age_rule()).filter(|r| r.enabled());
    VersionLifecycle {
        as_read: Some(as_read),
        max_count: count.and_then(|r| r.max_count()),
        max_age_days: age.and_then(|r| r.max_age_in_days()),
        delete_source: count
            .and_then(|r| r.delete_source_from_s3())
            .unwrap_or(false)
            || age.and_then(|r| r.delete_source_from_s3()).unwrap_or(false),
        service_role: c.service_role().map(str::to_string),
    }
}

/// How many past managed updates the TUI and MCP show: enough for "what
/// happened the last few times", one page.
pub(crate) const MANAGED_HISTORY_MAX: i32 = 10;

fn smithy_time(
    d: Option<&aws_sdk_elasticbeanstalk::primitives::DateTime>,
) -> Option<jiff::Timestamp> {
    d.and_then(|d| jiff::Timestamp::new(d.secs(), d.subsec_nanos() as i32).ok())
}

pub(crate) fn managed_action_from(
    a: &aws_sdk_elasticbeanstalk::types::ManagedAction,
) -> ManagedAction {
    ManagedAction {
        id: a.action_id().unwrap_or_default().to_string(),
        action_type: a
            .action_type()
            .map(|t| t.as_str().to_string())
            .unwrap_or_default(),
        description: a.action_description().unwrap_or_default().to_string(),
        status: a
            .status()
            .map(|s| s.as_str().to_string())
            .unwrap_or_default(),
        window_start: smithy_time(a.window_start_time()),
    }
}

pub(crate) fn managed_action_record_from(
    h: &aws_sdk_elasticbeanstalk::types::ManagedActionHistoryItem,
) -> ManagedActionRecord {
    ManagedActionRecord {
        id: h.action_id().unwrap_or_default().to_string(),
        action_type: h
            .action_type()
            .map(|t| t.as_str().to_string())
            .unwrap_or_default(),
        description: h.action_description().unwrap_or_default().to_string(),
        status: h
            .status()
            .map(|s| s.as_str().to_string())
            .unwrap_or_default(),
        failure_type: h
            .failure_type()
            .map(|f| f.as_str().to_string())
            .unwrap_or_default(),
        failure_description: h.failure_description().unwrap_or_default().to_string(),
        executed: smithy_time(h.executed_time()),
        finished: smithy_time(h.finished_time()),
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Application {
    pub name: String,
    pub description: String,
    /// Surfaced in the `:apps-info` overlay (in operator timezone)
    /// alongside `date_updated`. Was orphaned briefly when the apps
    /// table dropped its CREATED column in 0.3.3.
    pub date_created: Option<jiff::Timestamp>,
    pub date_updated: Option<jiff::Timestamp>,
    pub version_count: usize,
    pub templates: Vec<String>,
    /// Newest application version's label (from `DescribeApplicationVersions`,
    /// sorted by date_created desc). Populated by a follow-up fetch after
    /// `list_applications` — `None` while still loading or if the app has
    /// no versions yet. The EB-console "latest deployed version" matches
    /// this field, not the application-level `date_updated`.
    pub latest_version_label: Option<String>,
    /// `date_created` of the newest application version.
    pub latest_version_created: Option<jiff::Timestamp>,
}

#[derive(Clone, Debug)]
pub(crate) struct CustomPlatform {
    pub arn: String,
    pub branch: String,
    pub version: String,
    pub status: String,
    pub lifecycle: String,
}

#[derive(Clone, Debug)]
pub(crate) struct AppVersion {
    pub label: String,
    pub description: String,
    pub created: Option<jiff::Timestamp>,
}

#[derive(Clone, Debug)]
pub(crate) struct Environment {
    pub name: String,
    pub application: String,
    pub status: String,
    pub health: String,
    pub platform: String, // family + version, e.g. "Java 17"
    /// Raw solution-stack name as reported by EB, e.g. `64bit Amazon Linux
    /// 2023 v6.1.0 running Node.js 18`. Empty for platform-ARN / custom-
    /// platform envs that don't report a solution stack. Drives the
    /// stale-platform comparison against `ListAvailableSolutionStacks`.
    pub solution_stack: String,
    /// EB's platform version, e.g. `6.1.0`: the `v6.1.0` token of the
    /// solution stack, or the last path segment of a platform ARN.
    /// Empty when neither carries one. See [`platform_version`].
    pub platform_version: String,
    pub tier: String, // "Web" / "Worker" / "?"
    pub cname: String,
    pub version_label: String,
    pub arn: Option<String>,
    pub updated: Option<jiff::Timestamp>,
    /// Internal EB environment ID (e.g. `e-abcdef1234`). Required by APIs
    /// that snapshot config from a live env (CreateConfigurationTemplate).
    pub id: Option<String>,
    /// Region the env was discovered in, when results were fanned out across
    /// multiple regions. `None` in single-region mode.
    pub region: Option<String>,
}

/// Per-env summary of instance health, as surfaced in the `INST` column
/// of the main env table. `healthy` is the count EB classifies as Green
/// (Ok + Info — both are "passing health checks", Info just means an
/// operation is in progress on an otherwise-healthy instance); `total`
/// is the sum across every health bucket the env reports. `total == 0`
/// is a real signal (env has no instances right now, e.g. mid-launch),
/// rendered as `0/0` in the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EnvInstanceCounts {
    pub healthy: i32,
    pub total: i32,
}

/// Parsed `DescribeEnvironmentResources` payload. The SDK returns
/// flat lists; we hold them in field-typed buckets so the
/// `:resources` renderer can format them as a hierarchical tree
/// (ASG → instances → LB → queues etc.) without re-traversing
/// the raw API shape.
#[derive(Clone, Debug, Default)]
pub(crate) struct EnvResources {
    pub asgs: Vec<String>,
    pub instances: Vec<String>,
    pub launch_configs: Vec<String>,
    pub launch_templates: Vec<String>,
    pub load_balancers: Vec<String>,
    pub triggers: Vec<String>,
    pub queues: Vec<EnvResourceQueue>,
}

#[derive(Clone, Debug)]
pub(crate) struct EnvResourceQueue {
    pub name: String,
    pub url: String,
}

/// One settable EB configuration option, as returned by
/// [`AwsClient::fetch_env_configuration_options`]. Covers both the
/// operator's currently-set value and the platform's metadata
/// (default / constraints / change severity). `:options` uses this
/// to render the full config vocabulary in one overlay.
#[derive(Clone, Debug)]
pub(crate) struct ConfigOption {
    pub namespace: String,
    pub name: String,
    /// Current value, or `None` when the operator hasn't overridden
    /// the default. EB sometimes returns `Some("")` for unset; the
    /// renderer treats both as "default" and tags accordingly.
    pub value: Option<String>,
    pub default_value: Option<String>,
    /// `"Scalar"` / `"List"` / sometimes blank. Lower-cased on
    /// the wire; we render as-is.
    pub value_type: String,
    /// Constrained value options for enum-shaped settings
    /// (e.g. `["AllAtOnce", "Rolling", "Immutable", ...]` for
    /// `DeploymentPolicy`). Empty Vec when unconstrained.
    pub value_options: Vec<String>,
    /// `"NoInterruption"` / `"RestartEnvironment"` /
    /// `"RestartApplicationServer"` / `"Unknown"`. Warns the
    /// operator that changing this option will roll instances.
    pub change_severity: Option<String>,
    /// EB exposes a "this option is operator-settable" flag —
    /// most options have this true. Currently captured but not
    /// rendered (operator-set vs default distinction is enough
    /// signal); kept on the struct because a future "hide read-only
    /// options" filter would consume it.
    #[expect(dead_code)]
    pub user_defined: Option<bool>,
    pub min_value: Option<i32>,
    pub max_value: Option<i32>,
    pub max_length: Option<i32>,
}

/// How many `DescribeEvents` pages one watermarked `:event-tail` poll
/// will follow. At `EVENT_TAIL_POLL_BATCH` (300) per page that is 1500
/// events per 5-second poll — far past any real fleet, so the cap is a
/// runaway guard rather than a limit anyone should hit. Reaching it
/// logs a warning.
const EVENT_TAIL_MAX_PAGES: usize = 5;

/// `ListPlatformVersions` summary → our `CustomPlatform` row.
///
/// Both platform listings — every custom platform, and the
/// upgrade-compatible ones for a given env — return the same shape and
/// mapped it identically.
pub(super) fn map_platform(p: aws_sdk_elasticbeanstalk::types::PlatformSummary) -> CustomPlatform {
    CustomPlatform {
        arn: p.platform_arn.unwrap_or_default(),
        branch: p.platform_branch_name.unwrap_or_default(),
        version: p.platform_version.unwrap_or_default(),
        status: p
            .platform_status
            .map(|s| s.as_str().to_string())
            .unwrap_or_default(),
        lifecycle: p.platform_lifecycle_state.unwrap_or_default(),
    }
}

/// The platform branch a managed solution stack is on, by the name
/// `ListPlatformBranches` gives it: `64bit Amazon Linux 2023 v4.0.1
/// running Python 3.9` is on `Python 3.9 running on 64bit Amazon Linux
/// 2023`. `None` for a stack without that shape (a custom platform
/// reports none, and its lifecycle is not in that listing anyway).
pub(crate) fn platform_branch_of_stack(stack: &str) -> Option<String> {
    let (os_and_version, family) = stack.split_once(" running ")?;
    let os = match os_and_version.rsplit_once(' ') {
        Some((os, v)) if v.starts_with('v') && v[1..].starts_with(|c: char| c.is_ascii_digit()) => {
            os
        }
        _ => os_and_version,
    };
    let (os, family) = (os.trim(), family.trim());
    (!os.is_empty() && !family.is_empty()).then(|| format!("{family} running on {os}"))
}

/// Where a platform branch is in its life, when that is worth saying:
/// `Deprecated` (still runs; AWS has announced its retirement) or
/// `Retired` (no more updates, and no new environments on it). `None`
/// for a supported or beta branch, and for an env whose branch is not
/// in the listing, which says nothing either way.
pub(crate) fn platform_lifecycle<'a>(
    env: &Environment,
    lifecycle: &'a std::collections::HashMap<String, String>,
) -> Option<&'a str> {
    let state = lifecycle.get(&platform_branch_of_stack(&env.solution_stack)?)?;
    (state.eq_ignore_ascii_case("deprecated") || state.eq_ignore_ascii_case("retired"))
        .then_some(state.as_str())
}

pub(super) fn map_env(e: aws_sdk_elasticbeanstalk::types::EnvironmentDescription) -> Environment {
    let solution_stack = e.solution_stack_name.clone().unwrap_or_default();
    let raw_platform = e
        .solution_stack_name
        .clone()
        .or(e.platform_arn.clone())
        .unwrap_or_default();
    let tier = e
        .tier
        .as_ref()
        .and_then(|t| t.name.as_deref())
        .map(normalize_tier)
        .unwrap_or_else(|| "?".into());
    Environment {
        name: e.environment_name.unwrap_or_default(),
        application: e.application_name.unwrap_or_default(),
        status: e
            .status
            .map(|s| s.as_str().to_string())
            .unwrap_or_else(|| "-".into()),
        health: e
            .health
            .map(|h| h.as_str().to_string())
            .unwrap_or_else(|| "-".into()),
        platform: platform_family(&raw_platform),
        platform_version: platform_version(&raw_platform),
        solution_stack,
        tier,
        cname: e.cname.unwrap_or_default(),
        version_label: e.version_label.unwrap_or_default(),
        arn: e.environment_arn,
        updated: e
            .date_updated
            .and_then(|d| jiff::Timestamp::new(d.secs(), d.subsec_nanos() as i32).ok()),
        id: e.environment_id,
        region: None,
    }
}

/// Fan-out helper: build a transient `AwsClient` for `region` (sharing the
/// caller's profile) and pull `DescribeEnvironments` from there. Each
/// returned env has `region` stamped so the table can sort / group on it.
/// Best-effort extraction of the EB platform branch name from a solution
/// stack name or platform ARN. The names look like `64bit Amazon Linux 2023
/// v4.5.2 running Tomcat 9 Corretto 17` — we keep the "running …" tail and
/// strip any leading "running " marker. ARNs follow a separate scheme and
/// already carry the branch in their path.
pub(crate) fn platform_branch_from(stack_or_arn: &str) -> String {
    // ARN first — every real platform ARN's name segment itself
    // contains " running " (e.g. ".../platform/Python 3.9 running on
    // 64bit Amazon Linux 2023/4.0.1"), so the solution-stack split
    // below would mangle it into "on 64bit …". The second-to-last
    // path segment IS the full branch name.
    if stack_or_arn.starts_with("arn:") {
        let parts: Vec<&str> = stack_or_arn.split('/').collect();
        if parts.len() >= 2 {
            return parts[parts.len() - 2].to_string();
        }
        return String::new();
    }
    // Solution stack ("64bit Amazon Linux 2023 v4.0.1 running
    // Python 3.9") yields the branch FAMILY ("Python 3.9"). Real
    // branch names are "<family> running on <os>" — which is why the
    // PlatformBranchName filter uses begins_with, not `=` (an exact
    // match against the bare family matched nothing, so `:upgrade`
    // always reported an empty compatible-platform list).
    if let Some(rest) = stack_or_arn.split(" running ").nth(1) {
        return rest.trim().to_string();
    }
    String::new()
}

/// Option settings in one namespace, as `(name, value)`.
///
/// The namespace test is the whole filter: flipped to `!=`, every
/// setting EXCEPT the ones asked for comes back — so `:env` would list
/// the entire configuration vocabulary as environment variables.
///
/// `keep_empty` splits the two callers. Environment variables keep an
/// empty value (an env var set to "" is set), while the RDS panel drops
/// them, because EB returns every settable key whether or not it is
/// configured and an unset one is not part of the database's config.
pub(crate) fn settings_in_namespace<I>(
    settings: I,
    namespace: &str,
    keep_empty: bool,
) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (Option<String>, Option<String>, Option<String>)>,
{
    settings
        .into_iter()
        .filter_map(|(ns, name, value)| {
            if ns.as_deref() != Some(namespace) {
                return None;
            }
            let value = value.unwrap_or_default();
            if !keep_empty && value.is_empty() {
                return None;
            }
            Some((name.unwrap_or_default(), value))
        })
        .collect()
}

/// Tags that have both halves.
///
/// EB's `resource_tags` are `Option` on each side. A tag with a key and
/// no value is not a tag, and deleting the arm that requires both drops
/// every tag silently — the panel renders empty and looks like an env
/// with no tags rather than a fetch that lost them.
pub(crate) fn tag_pairs<I>(tags: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (Option<String>, Option<String>)>,
{
    tags.into_iter()
        .filter_map(|(k, v)| match (k, v) {
            (Some(k), Some(v)) => Some((k, v)),
            _ => None,
        })
        .collect()
}

/// The newest of a set of platform-version dates.
///
/// `>` is load-bearing: with `<` this returns the OLDEST, and
/// `:upgrade` offers a downgrade as the newest available platform.
pub(crate) fn newest_date(
    dates: impl IntoIterator<Item = jiff::Timestamp>,
) -> Option<jiff::Timestamp> {
    let mut latest: Option<jiff::Timestamp> = None;
    for d in dates {
        if latest.is_none_or(|l| d > l) {
            latest = Some(d);
        }
    }
    latest
}

/// Fold `(namespace, option_name, value)` option settings into the VPC
/// context. An empty value is not a setting — EB returns every settable
/// key whether or not it is set, so without the emptiness guards an
/// unset `Subnets` would overwrite the list with an empty vec.
///
/// Extracted from `fetch_env_vpc_context`: all four guards survived the
/// sweep, because reaching them meant calling
/// `DescribeConfigurationSettings`.
pub(crate) fn vpc_context_from_settings<I>(settings: I) -> EnvVpcContext
where
    I: IntoIterator<Item = (String, String, String)>,
{
    let mut ctx = EnvVpcContext::default();
    for (ns, name, value) in settings {
        match (ns.as_str(), name.as_str()) {
            ("aws:ec2:vpc", "VPCId") if !value.is_empty() => {
                ctx.vpc_id = Some(value);
            }
            ("aws:ec2:vpc", "Subnets") if !value.is_empty() => {
                ctx.subnets = crate::util::split_csv(&value);
            }
            ("aws:ec2:vpc", "ELBSubnets") if !value.is_empty() => {
                ctx.elb_subnets = crate::util::split_csv(&value);
            }
            ("aws:autoscaling:launchconfiguration", "SecurityGroups") if !value.is_empty() => {
                ctx.security_groups = crate::util::split_csv(&value);
            }
            _ => {}
        }
    }
    ctx
}

/// Order listener rows: `default` (port 80) first, then numeric ports
/// ascending, then alphabetically by option name within each listener.
///
/// Extracted from `fetch_env_listeners`. Both `!= "default"` rank
/// comparisons survived the sweep — flipping them puts the default
/// listener last, which nothing could see from outside an AWS call.
/// What a paginated `DescribeEvents` loop should do after a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PageStep {
    /// Fetch another page using this token.
    Continue(String),
    /// Stop, but more events exist behind the token being discarded.
    StopTruncated,
    /// Stop; the source had nothing more to give.
    StopComplete,
}

/// Decide whether to fetch another page of events.
///
/// Extracted from `list_events_inner`, where it sat between two
/// `.send().await` calls and so could not be reached from a test at
/// all. Three survivors lived here.
///
/// The distinction between `StopTruncated` and `StopComplete` is not
/// cosmetic. `list_events_since` returns it and `:event-tail` renders a
/// gap marker from it — and the tail advances its watermark past the
/// newest event received while DescribeEvents returns newest-first, so
/// the events behind a discarded token are OLDER and no later poll's
/// `start_time` can ever reach them. Get this wrong and the tail shows
/// unbroken chronology with a hole in it.
///
/// An empty-string token counts as no token. AWS has returned one, and
/// paging on it either loops on the same page or errors.
pub(crate) fn next_page_step(
    next_token: Option<String>,
    pages: usize,
    max_pages: usize,
) -> PageStep {
    match next_token {
        Some(t) if !t.is_empty() => {
            if pages < max_pages {
                PageStep::Continue(t)
            } else {
                PageStep::StopTruncated
            }
        }
        _ => PageStep::StopComplete,
    }
}

/// An empty version label means "no version", not a version named "".
///
/// EB returns `Some("")` for events not tied to an application version.
/// Left as-is it renders as a blank column the operator reads as a
/// value, and compares unequal to `None` in every filter downstream.
pub(crate) fn non_empty_label(label: Option<String>) -> Option<String> {
    label.filter(|v| !v.is_empty())
}

pub(crate) fn sort_listener_rows(rows: &mut [(String, String, String)]) {
    rows.sort_by(|a, b| {
        let rank_a = u8::from(a.0 != "default");
        let rank_b = u8::from(b.0 != "default");
        let port_a = a.0.parse::<u32>().unwrap_or(0);
        let port_b = b.0.parse::<u32>().unwrap_or(0);
        (rank_a, port_a, &a.1).cmp(&(rank_b, port_b, &b.1))
    });
}

/// Worker-queue discovery, as pure state.
///
/// EB reports the queues it created under named entries; a user who
/// manages their own queue points at it through `aws:elasticbeanstalk:sqsd`
/// option settings instead. The rules between the two are what this holds:
/// EB's answer wins, an empty URL is not an answer, and only a URL we
/// actually resolved sets `DlqOrigin::Reported` — the distinction that
/// field exists to keep is "no DLQ configured" versus "we guessed a name".
///
/// Extracted from `describe_worker_queues`, where it sat between two
/// `.send().await` calls and so could only be reached by talking to AWS.
/// The first complete mutation sweep left ten survivors in it, including
/// deletable `WorkerQueue` / `WorkerDeadLetterQueue` match arms — which is
/// to say nothing checked that EB-reported queues are recognised at all.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct QueueDiscovery {
    pub main_url: Option<String>,
    pub dlq_url: Option<String>,
    pub dlq_origin: Option<DlqOrigin>,
}

impl QueueDiscovery {
    /// From `DescribeEnvironmentResources`' named queue entries.
    pub(crate) fn from_reported<I>(queues: I) -> Self
    where
        I: IntoIterator<Item = (String, String)>,
    {
        let mut out = Self::default();
        for (name, url) in queues {
            if url.is_empty() {
                continue;
            }
            match name.as_str() {
                "WorkerQueue" => out.main_url = Some(url),
                "WorkerDeadLetterQueue" => {
                    out.dlq_url = Some(url);
                    out.dlq_origin = Some(DlqOrigin::Reported);
                }
                _ => {}
            }
        }
        out
    }

    /// Whether the option-settings fallback is worth a second API call.
    /// Either gap is enough — an env can report a main queue and leave the
    /// DLQ to an override, or the reverse.
    pub(crate) fn needs_option_fallback(&self) -> bool {
        self.main_url.is_none() || self.dlq_url.is_none()
    }

    /// Apply `aws:elasticbeanstalk:sqsd` option settings as `(namespace,
    /// option_name, value)`. Fills gaps only: anything EB already reported
    /// stays, and an empty override is ignored rather than blanking it.
    pub(crate) fn apply_sqsd_settings<I>(&mut self, settings: I)
    where
        I: IntoIterator<Item = (String, String, String)>,
    {
        for (ns, name, value) in settings {
            if ns != "aws:elasticbeanstalk:sqsd" {
                continue;
            }
            // Guards rather than an inner `if`: an empty value or an
            // already-resolved field falls through to `_` and is a no-op
            // either way, and clippy asks for the collapsed form.
            match name.as_str() {
                "WorkerQueueURL" if !value.is_empty() && self.main_url.is_none() => {
                    self.main_url = Some(value);
                }
                "DeadLetterQueueURL" if !value.is_empty() && self.dlq_url.is_none() => {
                    self.dlq_url = Some(value);
                    self.dlq_origin = Some(DlqOrigin::Reported);
                }
                _ => {}
            }
        }
    }
}

/// Pure: roll up EB's per-bucket `InstanceHealthSummary` into the
/// `(healthy, total)` shape the INST column wants. `healthy` is `ok +
/// info` (both Green per EB's docs — Info just means an operation is in
/// progress on an otherwise-healthy instance, not a problem signal).
/// `total` is the sum across every bucket including Grey buckets like
/// `no_data` / `unknown` / `pending` so an env that's mid-launch
/// reports `0/N` rather than `0/0`. Missing input (`None`) and
/// all-None buckets render as `EnvInstanceCounts::default()` (0/0).
pub(crate) fn summarise_instance_health(
    summary: Option<&aws_sdk_elasticbeanstalk::types::InstanceHealthSummary>,
) -> EnvInstanceCounts {
    let Some(s) = summary else {
        return EnvInstanceCounts::default();
    };
    let g = |v: Option<i32>| v.unwrap_or(0);
    let ok = g(s.ok);
    let info = g(s.info);
    let healthy = ok + info;
    let total = g(s.no_data)
        + g(s.unknown)
        + g(s.pending)
        + ok
        + info
        + g(s.warning)
        + g(s.degraded)
        + g(s.severe);
    EnvInstanceCounts { healthy, total }
}

/// Split a solution-stack name into `(family_key, version)`. The family key
/// is the stack name with its `vX.Y.Z` token removed and surrounding
/// whitespace collapsed, so two stacks that differ only in version share a
/// key (e.g. `64bit Amazon Linux 2023 v6.1.0 running Node.js 18` →
/// `("64bit Amazon Linux 2023 running Node.js 18", "6.1.0")`). Returns
/// `None` when no `vN.N…` token is present — platform-ARN / custom-platform
/// envs have no solution stack and so can't be version-compared.
pub(crate) fn stack_family_version(stack: &str) -> Option<(String, String)> {
    let version_token = stack.split_whitespace().find(|tok| {
        tok.strip_prefix('v')
            .map(|rest| {
                !rest.is_empty()
                    && rest
                        .split('.')
                        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            })
            .unwrap_or(false)
    })?;
    let version = version_token.trim_start_matches('v').to_string();
    let key = stack
        .split_whitespace()
        .filter(|tok| *tok != version_token)
        .collect::<Vec<_>>()
        .join(" ");
    Some((key, version))
}

/// Build a `family_key → newest version` map from a flat
/// `ListAvailableSolutionStacks` listing. Stacks with no version token are
/// skipped.
pub(crate) fn latest_stack_versions(
    stacks: &[String],
) -> std::collections::HashMap<String, String> {
    let mut out: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for s in stacks {
        if let Some((key, ver)) = stack_family_version(s) {
            match out.get(&key) {
                Some(cur)
                    if crate::util::compare_versions(&ver, cur) != std::cmp::Ordering::Greater => {}
                _ => {
                    out.insert(key, ver);
                }
            }
        }
    }
    out
}

/// If a strictly-newer version of `env_stack`'s platform family exists in
/// `latest`, return that version. `None` when the env is already current,
/// has no parseable stack, or its family isn't in the listing.
pub(crate) fn newer_stack_version(
    env_stack: &str,
    latest: &std::collections::HashMap<String, String>,
) -> Option<String> {
    let (key, ver) = stack_family_version(env_stack)?;
    let newest = latest.get(&key)?;
    if crate::util::compare_versions(newest, &ver) == std::cmp::Ordering::Greater {
        Some(newest.clone())
    } else {
        None
    }
}

pub(crate) async fn list_environments_in_region(
    profile: Option<String>,
    region: String,
) -> Result<Vec<Environment>> {
    // Every error out of this function carries its region. The
    // multi-region fan-out's whole purpose is to say WHICH region's
    // environments are missing, and neither `cached_client` nor
    // `list_environments` attaches one — so the notice read "some
    // regions failed … DescribeEnvironments: …" with no region in it.
    let client = super::cached_client(profile, region.clone())
        .await
        .wrap_err_with(|| format!("region {region}"))?;
    // Label with the region the client RESOLVED to, not the one asked
    // for. `AwsClient::with` detects and logs the case where the SDK
    // ignores an explicit region (an empty or whitespace value leaves
    // the env/profile chain to pick), and when that happens the
    // fan-out queries region B while labelling every row region A —
    // so the REGION column, `:find-env` results and any region-scoped
    // follow-up action all point at the wrong place.
    let resolved_region = client.context.region.clone();
    let mut envs = client
        .list_environments()
        .await
        .wrap_err_with(|| format!("region {region}"))?;
    stamp_region(&mut envs, &resolved_region);
    Ok(envs)
}

/// Stamp every row with the region its client actually resolved to.
///
/// Shared by both multi-region entry points on purpose: they diverged
/// once, one using the requested region and the other the resolved one,
/// and the difference was invisible until a region string failed to
/// bind. One function means they can't drift again.
pub(super) fn stamp_region(envs: &mut [Environment], resolved_region: &str) {
    for e in envs {
        e.region = Some(resolved_region.to_string());
    }
}

/// Sibling of `list_environments_in_region` for the AssumeRole path:
/// assumes into the named role, then lists envs. `region` overrides the
/// AccountSpec's region when supplied; otherwise the spec's own region
/// wins (or env default). Used by the multi-account fan-out in
/// `:org-health` / `:find-env`.
pub(crate) async fn list_environments_for_account(
    name: &str,
    spec: &crate::config::AccountSpec,
    region: Option<String>,
) -> Result<Vec<Environment>> {
    let mut spec = spec.clone();
    if region.is_some() {
        spec.region = region.clone();
    }
    // `cached_role_client`, not a bare `assume_role`: this runs once
    // per region on every 15-second refresh tick under `:account` plus
    // `:region all`, and once per account in `:org-health` / `:find-env`.
    // A fresh AssumeRole each time is an STS call storm for a session
    // that would be perfectly valid for another hour.
    let client = super::cached_role_client(name, &spec).await?;
    let resolved_region = client.context.region.clone();
    let mut envs = client.list_environments().await?;
    stamp_region(&mut envs, &resolved_region);
    Ok(envs)
}

/// Pulls the family + version out of either a solution_stack_name like
/// "64bit Amazon Linux 2 v3.7.0 running Tomcat 9 Corretto 17"  → "Tomcat 9 Corretto 17"
/// or a platform_arn like
/// "arn:aws:elasticbeanstalk:us-east-1::platform/Java 17 running on 64bit Amazon Linux 2/3.5.0"
///   → "Java 17"
pub(crate) fn platform_family(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    // Platform ARN form: "...platform/Family X running on 64bit Amazon Linux/3.5.0"
    // The interesting segment lives between '/' separators and contains " running on ".
    if raw.contains(" running on ") {
        for seg in raw.split('/') {
            if let Some((family, _)) = seg.split_once(" running on ") {
                return family.trim().to_string();
            }
        }
    }
    // Solution-stack form: "...64bit Amazon Linux 2 v3.5.0 running Family X"
    if let Some((_, after)) = raw.rsplit_once(" running ") {
        return after.trim().to_string();
    }
    raw.to_string()
}

/// The platform version in a solution stack name or platform ARN:
/// `64bit Amazon Linux 2023 v6.1.0 running Node.js 20` → `6.1.0`,
/// `arn:…:platform/Python 3.11 running on 64bit Amazon Linux 2023/4.3.2`
/// → `4.3.2`. Empty when there is none, rather than a guess.
pub(crate) fn platform_version(raw: &str) -> String {
    if raw.starts_with("arn:") {
        return raw
            .rsplit_once('/')
            .map(|(_, last)| last)
            .filter(|v| {
                !v.is_empty()
                    && v.split('.')
                        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            })
            .unwrap_or_default()
            .to_string();
    }
    stack_family_version(raw)
        .map(|(_, version)| version)
        .unwrap_or_default()
}

pub(crate) fn normalize_tier(name: &str) -> String {
    match name {
        "WebServer" => "Web".into(),
        "Worker" => "Worker".into(),
        other => other.to_string(),
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct WorkerQueues {
    pub main_url: Option<String>,
    pub dlq_url: Option<String>,
    pub main_stats: Option<QueueStats>,
    pub dlq_stats: Option<QueueStats>,
    /// Where `dlq_url` came from. `None` when there is no `dlq_url`.
    ///
    /// Without this, "EB told us about this queue" and "we appended
    /// `-dlq` to the main queue name and hoped" are the same value —
    /// and so are the two ways `dlq_stats` ends up `None`. A guess that
    /// missed is the ordinary case for an env with no dead-letter queue;
    /// a queue EB *reported* that then doesn't exist is a real anomaly.
    /// The operator can't act on either without being told which it is.
    pub dlq_origin: Option<DlqOrigin>,
}

/// How a `WorkerQueues::dlq_url` was arrived at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DlqOrigin {
    /// EB named it — `DescribeEnvironmentResources`'s
    /// `WorkerDeadLetterQueue`, or the `aws:elasticbeanstalk:sqsd`
    /// option settings.
    Reported,
    /// Derived by SQS naming convention (`<main>-dlq`) because EB named
    /// none. Right for the EB default; a guess for anything else.
    Derived,
}

/// Result of `fetch_env_vpc_context` — the env's VPC plus the option-
/// settings selections the `:subnets` / `:elb-subnets` / `:security-groups`
/// pickers need for their pre-fill. Each field is `None` / empty when the
/// env doesn't override that option (EB uses its account-default in that
/// case).
#[derive(Clone, Debug, Default)]
pub(crate) struct EnvVpcContext {
    pub vpc_id: Option<String>,
    pub subnets: Vec<String>,
    /// ELB subnets (`aws:ec2:vpc.ELBSubnets`). Web-tier envs typically
    /// attach the ELB to a separate subnet set than the instance subnets;
    /// worker envs leave this empty.
    pub elb_subnets: Vec<String>,
    pub security_groups: Vec<String>,
}

/// Which filters a compatible-platform listing sends, as plain data.
///
/// Extracted so the branch decision is testable: `list_compatible_platforms`
/// needs AWS to reach, so both directions of `if !branch.is_empty()`
/// survived the whole suite. Dropping the branch filter lists EVERY
/// ready platform — the `:upgrade` picker would offer targets
/// the environment cannot run — and applying it with an empty branch
/// sends `begins_with ""`, which is a filter that matches nothing in
/// some regions and everything in others.
///
/// `begins_with` rather than `=`: `branch` is the bare family when
/// derived from a solution-stack name and the full branch when derived
/// from an ARN, and both prefix the real `PlatformBranchName`.
fn compatible_platform_filters(branch: &str) -> Vec<(&'static str, &'static str, String)> {
    use aws_sdk_elasticbeanstalk::types::PlatformStatus;
    let mut filters = vec![(
        "PlatformStatus",
        "=",
        PlatformStatus::Ready.as_str().to_string(),
    )];
    if !branch.is_empty() {
        filters.push(("PlatformBranchName", "begins_with", branch.to_string()));
    }
    filters
}

/// Where `collect_env_tail` has got to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TailProgress {
    /// Waiting for a sample; the number is the poll just made (0 before
    /// the first).
    Polling(u32),
    Fetching,
}

/// One tail sample EB has on file: instance, pre-signed URL, when taken.
pub(crate) type TailSample = (String, String, Option<jiff::Timestamp>);

/// How far a sample may predate our request and still be its answer:
/// slack for a clock behind EB's, far short of an earlier request's.
const TAIL_CLOCK_SLACK_SECS: i64 = 30;

/// Whether a sample taken at `taken` answers a request made at
/// `requested`: no earlier than the request, less the clock slack. The
/// one cut-off for both keeping a sample and suspecting the clock. Pure.
fn sample_is_fresh(taken: jiff::Timestamp, requested: jiff::Timestamp) -> bool {
    taken >= requested - jiff::SignedDuration::from_secs(TAIL_CLOCK_SLACK_SECS)
}

/// This request's samples, newest per instance: one taken before
/// `requested` (less the clock slack), or with no time, is an earlier
/// request's — the pre-deploy tail, read as the newest lines. Pure.
pub(crate) fn fresh_samples(
    samples: Vec<TailSample>,
    requested: jiff::Timestamp,
) -> Vec<(String, String)> {
    let mut newest: Vec<(String, String, jiff::Timestamp)> = Vec::new();
    for (id, url, taken) in samples {
        let Some(taken) = taken.filter(|t| sample_is_fresh(*t, requested)) else {
            continue;
        };
        match newest.iter_mut().find(|(i, _, _)| *i == id) {
            Some(slot) if slot.2 < taken => *slot = (id, url, taken),
            Some(_) => {}
            None => newest.push((id, url, taken)),
        }
    }
    newest.into_iter().map(|(id, url, _)| (id, url)).collect()
}

/// Split one instance's tail bundle into `(log file, line)`. EB heads
/// each file with its path between two rules of dashes; lines before the
/// first header belong to no file (`""`), and blank lines are dropped.
/// Pure.
pub(crate) fn parse_tail_bundle(text: &str) -> Vec<(String, String)> {
    let rule = |l: &str| l.len() >= 10 && l.trim().chars().all(|c| c == '-');
    let lines: Vec<&str> = text.lines().collect();
    let mut file = String::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if rule(l) && i + 2 < lines.len() && rule(lines[i + 2]) && !lines[i + 1].trim().is_empty() {
            file = lines[i + 1].trim().to_string();
            i += 3;
            continue;
        }
        if !l.trim().is_empty() {
            out.push((file.clone(), l.to_string()));
        }
        i += 1;
    }
    out
}

impl AwsClient {
    pub(crate) async fn list_events(&self, max: i32) -> Result<Vec<Event>> {
        Ok(self.list_events_inner(None, None, None, max, 1).await?.0)
    }

    pub(crate) async fn list_events_for_env(&self, env_name: &str, max: i32) -> Result<Vec<Event>> {
        Ok(self
            .list_events_inner(Some(env_name.to_string()), None, None, max, 1)
            .await?
            .0)
    }

    /// Fleet-wide events newer than `since_ms` (epoch millis) — the
    /// `:event-tail` polling primitive. `start_time` keeps each poll's
    /// batch small so a busy fleet doesn't re-ship its whole history
    /// every cycle.
    pub(crate) async fn list_events_since(
        &self,
        since_ms: i64,
        max: i32,
    ) -> Result<(Vec<Event>, bool)> {
        self.list_events_inner(None, Some(since_ms), None, max, EVENT_TAIL_MAX_PAGES)
            .await
    }

    /// The newest `max` events, for one env or the fleet, no older than
    /// `since_ms` and at or above `min_severity` (EB's filter: `DEBUG`,
    /// `INFO`, `WARN`, `ERROR`, `FATAL`). MCP `recent_events`' cursor.
    pub(crate) async fn list_events_filtered(
        &self,
        env_name: Option<&str>,
        since_ms: Option<i64>,
        min_severity: Option<&str>,
        max: i32,
    ) -> Result<Vec<Event>> {
        Ok(self
            .list_events_inner(env_name.map(str::to_string), since_ms, min_severity, max, 1)
            .await?
            .0)
    }

    /// Shared body for the `list_events*` entry points.
    ///
    /// `max_pages` is what separates them. `DescribeEvents` returns
    /// newest-first, so a single page is exactly right for the two
    /// display callers — they want "the newest N", and following tokens
    /// would just cost API calls for events nobody renders.
    ///
    /// The watermarked caller is different: `:event-tail` advances
    /// `start_time` past the newest event it received, so anything left
    /// behind a dropped `next_token` is never returned by any later
    /// poll. During a rolling deploy that exceeds one batch, the lines
    /// the operator opened the tail to watch were the ones lost, with
    /// no error and no gap marker. It follows pages instead.
    async fn list_events_inner(
        &self,
        env_name: Option<String>,
        since_ms: Option<i64>,
        min_severity: Option<&str>,
        max: i32,
        max_pages: usize,
    ) -> Result<(Vec<Event>, bool)> {
        let mut raw = Vec::new();
        let mut next_token: Option<String> = None;
        let mut pages = 0usize;
        let mut truncated = false;
        loop {
            let mut req = self.client.describe_events().max_records(max);
            if let Some(n) = env_name.clone() {
                req = req.environment_name(n);
            }
            if let Some(ms) = since_ms {
                req = req.start_time(aws_sdk_elasticbeanstalk::primitives::DateTime::from_millis(
                    ms,
                ));
            }
            if let Some(sev) = min_severity {
                req = req.severity(aws_sdk_elasticbeanstalk::types::EventSeverity::from(sev));
            }
            if let Some(t) = next_token.take() {
                req = req.next_token(t);
            }
            let resp = req.send().await.aws_ctx("DescribeEvents failed")?;
            raw.extend(resp.events.unwrap_or_default());
            pages += 1;
            match next_page_step(resp.next_token, pages, max_pages) {
                PageStep::Continue(t) => {
                    next_token = Some(t);
                    continue;
                }
                PageStep::StopTruncated => {
                    // Stopped with more behind the token. For the
                    // display callers (`max_pages == 1`) that is the
                    // whole point — they asked for the newest N and a
                    // token is present on essentially every real
                    // account — so only the completeness-seeking caller
                    // is worth a word.
                    //
                    // The caller is told too: `list_events_since`
                    // returns this flag and `:event-tail` renders a gap
                    // marker from it. That matters because the tail
                    // advances its watermark past the newest event
                    // received, and DescribeEvents returns
                    // newest-first, so the events behind the token are
                    // OLDER — no later poll's `start_time` can reach
                    // them, and without the marker the tail would look
                    // like unbroken chronology with a hole in it.
                    truncated = true;
                    if max_pages > 1 {
                        tracing::warn!(
                            target: "ebman::aws",
                            pages,
                            collected = raw.len(),
                            "DescribeEvents page cap reached with more pages available — \
                             older events in this window were not fetched"
                        );
                    }
                    break;
                }
                PageStep::StopComplete => break,
            }
        }
        let events = raw
            .into_iter()
            .map(|e| Event {
                at: e
                    .event_date
                    .and_then(|d| jiff::Timestamp::new(d.secs(), d.subsec_nanos() as i32).ok()),
                env: e.environment_name.unwrap_or_default(),
                application: e.application_name.unwrap_or_default(),
                message: e.message.unwrap_or_default(),
                severity: e
                    .severity
                    .map(|s| s.as_str().to_string())
                    .unwrap_or_else(|| "INFO".to_string()),
                version_label: non_empty_label(e.version_label),
            })
            .collect();
        Ok((events, truncated))
    }

    /// Full `DescribeEnvironmentResources` dump for an env, formatted as a
    /// human-readable string suitable for an overlay. Covers ASGs,
    /// instances, launch configurations, launch templates, load balancers,
    /// trigger names, and SQS queues — i.e. every infra resource EB
    /// manages for the env. Useful for "what's actually under this env?".
    /// Fetch the env's underlying AWS resources (ASGs, instances,
    /// launch config/template, load balancers, triggers, queues).
    /// Returns the parsed shape so the renderer can format as a
    /// hierarchical tree rather than a flat dump.
    pub(crate) async fn describe_env_resources(&self, env_name: &str) -> Result<EnvResources> {
        let resp = self
            .client
            .describe_environment_resources()
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("DescribeEnvironmentResources failed")?;
        let res = resp
            .environment_resources
            .ok_or_else(|| eyre!("no environment_resources in response"))?;
        Ok(EnvResources {
            asgs: res
                .auto_scaling_groups
                .unwrap_or_default()
                .into_iter()
                .filter_map(|a| a.name)
                .collect(),
            instances: res
                .instances
                .unwrap_or_default()
                .into_iter()
                .filter_map(|i| i.id)
                .collect(),
            launch_configs: res
                .launch_configurations
                .unwrap_or_default()
                .into_iter()
                .filter_map(|l| l.name)
                .collect(),
            launch_templates: res
                .launch_templates
                .unwrap_or_default()
                .into_iter()
                .filter_map(|l| l.id)
                .collect(),
            load_balancers: res
                .load_balancers
                .unwrap_or_default()
                .into_iter()
                .filter_map(|l| l.name)
                .collect(),
            triggers: res
                .triggers
                .unwrap_or_default()
                .into_iter()
                .filter_map(|t| t.name)
                .collect(),
            queues: res
                .queues
                .unwrap_or_default()
                .into_iter()
                .filter_map(|q| {
                    let name = q.name?;
                    Some(EnvResourceQueue {
                        name,
                        url: q.url.unwrap_or_default(),
                    })
                })
                .collect(),
        })
    }

    /// Resolve the worker queue URL (and DLQ URL) for an env. EB autocreates
    /// queues when the user doesn't override `WorkerQueueURL`, and in that
    /// (common) case the option value comes back empty — so we ask
    /// `DescribeEnvironmentResources` first, which exposes the actual queue
    /// URLs under named entries (`WorkerQueue`, `WorkerDeadLetterQueue`).
    /// Falls back to the option-settings path for users who override the
    /// URL explicitly.
    pub(crate) async fn describe_worker_queues(
        &self,
        application_name: &str,
        env_name: &str,
    ) -> Result<WorkerQueues> {
        let mut found = QueueDiscovery::default();
        // Errors must stay distinguishable from "this env has no
        // queues": the pre-0.27 shape swallowed every failure into
        // an empty result, so an AccessDenied rendered as "no worker
        // queues" and silently blinded DLQ red-alerting.
        let mut discovery_err: Option<String> = None;

        // Primary path: ask EB for the env's resources. Includes the URLs of
        // the queues EB created automatically when WorkerQueueURL is empty.
        match self
            .client
            .describe_environment_resources()
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("DescribeEnvironmentResources failed")
        {
            Ok(resp) => {
                if let Some(res) = resp.environment_resources {
                    found = QueueDiscovery::from_reported(
                        res.queues
                            .unwrap_or_default()
                            .into_iter()
                            .map(|q| (q.name.unwrap_or_default(), q.url.unwrap_or_default())),
                    );
                }
            }
            // Plain `{e}` carries the service's own sentence since
            // `AwsErrorMeta` holds the operation too (see `aws_report`);
            // this site used `{e:#}` to reach it before that.
            Err(e) => discovery_err = Some(e.to_string()),
        }

        // Fallback / override: look at user-supplied option settings in case
        // the env explicitly points at a queue the user manages outside EB.
        if found.needs_option_fallback() {
            match self
                .client
                .describe_configuration_settings()
                .application_name(application_name)
                .environment_name(env_name)
                .send()
                .await
                .aws_ctx("DescribeConfigurationSettings failed")
            {
                Err(e) => {
                    // Record the fallback failure too — resolution
                    // below decides whether it matters.
                    let msg = e.to_string();
                    discovery_err = Some(match discovery_err.take() {
                        Some(prior) => format!("{prior} + {msg}"),
                        None => msg,
                    });
                }
                Ok(resp) => {
                    found.apply_sqsd_settings(
                        resp.configuration_settings
                            .unwrap_or_default()
                            .into_iter()
                            .flat_map(|s| s.option_settings.unwrap_or_default())
                            .map(|opt| {
                                (
                                    opt.namespace.unwrap_or_default(),
                                    opt.option_name.unwrap_or_default(),
                                    opt.value.unwrap_or_default(),
                                )
                            }),
                    );
                }
            }
        }

        // A discovery error with nothing found must surface as an
        // error: "no queues" is only trustworthy when at least one
        // discovery call succeeded AND we found nothing — a failed
        // primary may have hidden real EB-created queues (0.27
        // re-review: the first cut only errored when BOTH calls
        // failed, so AccessDenied-on-primary + empty-fallback — the
        // common autocreated-queue case — still read as "no queues"
        // and silently cleared DLQ alerting).
        if found.main_url.is_none() {
            if let Some(err) = discovery_err {
                return Err(eyre!(err));
            }
        }

        // If we still have a main queue but no DLQ URL, derive one by SQS naming convention.
        if let (Some(main), None) = (&found.main_url, &found.dlq_url) {
            found.dlq_url = derive_dlq_url(main);
            // Only a *successful* derivation is an origin. `derive_dlq_url`
            // returns None when the main queue already ends in `-dlq`, and
            // claiming a Derived origin for a url we never produced would
            // be the same conflation this field exists to remove.
            if found.dlq_url.is_some() {
                found.dlq_origin = Some(DlqOrigin::Derived);
            }
        }

        // Stats failures must stay distinguishable from "queue empty"
        // / "no DLQ": SQS permissions are separate from EB's, and an
        // AccessDenied here previously produced dlq_stats=None → the
        // depth cache treated it as "no DLQ" and cleared the alert.
        // NonExistentQueue on the DERIVED DLQ url is the one genuine
        // "no DLQ" error (the naming-convention guess missed).
        let main_stats = match &found.main_url {
            Some(u) => match self.queue_stats(u).await {
                Ok(st) => Some(st),
                Err(e) => {
                    // By CODE, not by substring on a rendered chain.
                    if super::error_code(&e).is_some_and(|c| c.contains("NonExistentQueue")) {
                        None
                    } else {
                        return Err(eyre!("main queue stats: {e}"));
                    }
                }
            },
            None => None,
        };
        let dlq_stats = match &found.dlq_url {
            Some(u) => match self.queue_stats(u).await {
                Ok(st) => Some(st),
                Err(e) => {
                    if super::error_code(&e).is_some_and(|c| c.contains("NonExistentQueue")) {
                        None
                    } else {
                        return Err(eyre!("dlq stats: {e}"));
                    }
                }
            },
            None => None,
        };

        Ok(WorkerQueues {
            main_url: found.main_url,
            dlq_url: found.dlq_url,
            main_stats,
            dlq_stats,
            dlq_origin: found.dlq_origin,
        })
    }

    /// Fetch the current env vars for an environment from
    /// `DescribeConfigurationSettings` filtered to the
    /// `aws:elasticbeanstalk:application:environment` namespace. Returns
    /// sorted `(KEY, VALUE)` pairs.
    /// Fetch every option setting for a live env. Used by the modal-form
    /// pre-fill: callers filter the result down to the `(namespace, option_name)`
    /// pairs their form cares about. Returns `(namespace, option_name, value)`
    /// triples.
    pub(crate) async fn fetch_env_option_settings(
        &self,
        application_name: &str,
        env_name: &str,
    ) -> Result<Vec<(String, String, String)>> {
        let resp = self
            .client
            .describe_configuration_settings()
            .application_name(application_name)
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("DescribeConfigurationSettings(env) failed")?;
        let out = resp
            .configuration_settings
            .unwrap_or_default()
            .into_iter()
            .flat_map(|c| c.option_settings.unwrap_or_default())
            .map(|o| {
                (
                    o.namespace.unwrap_or_default(),
                    o.option_name.unwrap_or_default(),
                    o.value.unwrap_or_default(),
                )
            })
            .collect();
        Ok(out)
    }

    /// Pull the env's VPC id plus the currently-selected subnet and
    /// security-group IDs from EB option settings in a single round-trip.
    /// `:subnets` and `:security-groups` both call this — VPC id drives
    /// the subsequent EC2 list call, the existing selections drive the
    /// MultiSelect pre-fill.
    pub(crate) async fn fetch_env_vpc_context(
        &self,
        application_name: &str,
        env_name: &str,
    ) -> Result<EnvVpcContext> {
        let resp = self
            .client
            .describe_configuration_settings()
            .application_name(application_name)
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("DescribeConfigurationSettings(env) failed")?;
        Ok(vpc_context_from_settings(
            resp.configuration_settings
                .unwrap_or_default()
                .into_iter()
                .flat_map(|s| s.option_settings.unwrap_or_default())
                .map(|opt| {
                    (
                        opt.namespace.unwrap_or_default(),
                        opt.option_name.unwrap_or_default(),
                        opt.value.unwrap_or_default(),
                    )
                }),
        ))
    }

    /// Fetch RDS dbinstance option settings for an env. EB envs
    /// optionally have an attached RDS instance (via
    /// `aws:rds:dbinstance.*` option settings + auto-managed
    /// security group); this returns the configured settings as
    /// `(option_name, value)` pairs sorted alphabetically.
    ///
    /// Empty result = no RDS attached. Caller should distinguish
    /// "no RDS" from "fetch failed" via the Result type.
    pub(crate) async fn fetch_env_rds_config(
        &self,
        application_name: &str,
        env_name: &str,
    ) -> Result<Vec<(String, String)>> {
        let resp = self
            .client
            .describe_configuration_settings()
            .application_name(application_name)
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("DescribeConfigurationSettings(rds) failed")?;
        let mut out = settings_in_namespace(
            resp.configuration_settings
                .unwrap_or_default()
                .into_iter()
                .flat_map(|c| c.option_settings.unwrap_or_default())
                .map(|o| (o.namespace, o.option_name, o.value)),
            "aws:rds:dbinstance",
            false,
        );
        out.sort();
        Ok(out)
    }

    /// Fetch every settable EB option for an env — namespace, name,
    /// current value (when set), default, type, constraints.
    ///
    /// Two SDK calls correlated by (namespace, name):
    ///
    ///   - `describe_configuration_options` is the canonical
    ///     "what's the full config vocabulary for this env's
    ///     platform?" API. Returns ~hundreds of option metadata
    ///     rows (default value, value type, change severity,
    ///     constraints) — but no current values.
    ///   - `describe_configuration_settings` returns the current
    ///     values for *every* option, including ones still at
    ///     their default.
    ///
    /// Merged on namespace+name so each row carries both the
    /// metadata and the live value. This is what closes the
    /// operator's "how do I know what I can set?" question.
    /// Caller should treat as on-demand (run via `:options`), not
    /// part of the background refresh — both calls are slow for
    /// platforms with deep option trees.
    pub(crate) async fn fetch_env_configuration_options(
        &self,
        application_name: &str,
        env_name: &str,
    ) -> Result<Vec<ConfigOption>> {
        // Parallel fetch of both shapes. The vocabulary call is
        // the slower of the two, so kicking them off together
        // shaves a round-trip off the total latency.
        let vocab_fut = self
            .client
            .describe_configuration_options()
            .environment_name(env_name)
            .send();
        let settings_fut = self
            .client
            .describe_configuration_settings()
            .application_name(application_name)
            .environment_name(env_name)
            .send();
        let (vocab_resp, settings_resp) = tokio::try_join!(
            async {
                vocab_fut
                    .await
                    .aws_ctx("DescribeConfigurationOptions failed")
            },
            async {
                settings_fut
                    .await
                    .aws_ctx("DescribeConfigurationSettings(options) failed")
            },
        )?;

        // Index current values by (namespace, name).
        let mut current: std::collections::HashMap<(String, String), String> =
            std::collections::HashMap::new();
        for c in settings_resp.configuration_settings.unwrap_or_default() {
            for o in c.option_settings.unwrap_or_default() {
                if let (Some(ns), Some(name)) = (o.namespace, o.option_name) {
                    if let Some(v) = o.value {
                        if !v.is_empty() {
                            current.insert((ns, name), v);
                        }
                    }
                }
            }
        }

        let mut out: Vec<ConfigOption> = vocab_resp
            .options
            .unwrap_or_default()
            .into_iter()
            .filter_map(|o| {
                let namespace = o.namespace?;
                let name = o.name?;
                let value = current.get(&(namespace.clone(), name.clone())).cloned();
                Some(ConfigOption {
                    namespace,
                    name,
                    value,
                    default_value: o.default_value,
                    value_type: o
                        .value_type
                        .map(|v| v.as_str().to_string())
                        .unwrap_or_default(),
                    value_options: o.value_options.unwrap_or_default(),
                    change_severity: o.change_severity,
                    user_defined: o.user_defined,
                    min_value: o.min_value,
                    max_value: o.max_value,
                    max_length: o.max_length,
                })
            })
            .collect();
        // Sort: namespace asc, user-set first within each namespace,
        // then alpha by name. Puts the operator's mutations at the
        // top of each group where they catch the eye.
        out.sort_by(|a, b| {
            let a_set = a.value.is_some();
            let b_set = b.value.is_some();
            a.namespace
                .cmp(&b.namespace)
                .then_with(|| b_set.cmp(&a_set))
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(out)
    }

    /// Fetch ALB listener option settings for an env. EB stores
    /// listener config in `aws:elbv2:listener:<PORT>` namespaces (one
    /// per listener; `default` is the port-80 HTTP listener, `443`
    /// is the typical HTTPS one). Returns a Vec of
    /// `(port_or_default, option_name, value)` rows so the renderer
    /// can group by port.
    ///
    /// Result is empty when the env doesn't use an ALB (Classic LB
    /// or worker tier) — caller should distinguish from "no config"
    /// by checking the env's tier first.
    pub(crate) async fn fetch_env_listeners(
        &self,
        application_name: &str,
        env_name: &str,
    ) -> Result<Vec<(String, String, String)>> {
        let resp = self
            .client
            .describe_configuration_settings()
            .application_name(application_name)
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("DescribeConfigurationSettings(listeners) failed")?;
        let mut out: Vec<(String, String, String)> = resp
            .configuration_settings
            .unwrap_or_default()
            .into_iter()
            .flat_map(|c| c.option_settings.unwrap_or_default())
            .filter_map(|o| {
                let ns = o.namespace?;
                // Listener namespaces look like
                // `aws:elbv2:listener:default` / `aws:elbv2:listener:443`.
                // Strip the prefix to get the port (or "default").
                let port = ns.strip_prefix("aws:elbv2:listener:")?.to_string();
                let opt = o.option_name?;
                let value = o.value.unwrap_or_default();
                // Skip empty values — EB returns every settable key
                // even when unset, and an empty cert ARN / rule
                // list isn't worth showing.
                if value.is_empty() {
                    return None;
                }
                Some((port, opt, value))
            })
            .collect();
        sort_listener_rows(&mut out);
        Ok(out)
    }

    pub(crate) async fn fetch_env_vars(
        &self,
        application_name: &str,
        env_name: &str,
    ) -> Result<Vec<(String, String)>> {
        let resp = self
            .client
            .describe_configuration_settings()
            .application_name(application_name)
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("DescribeConfigurationSettings(env) failed")?;
        let mut out = settings_in_namespace(
            resp.configuration_settings
                .unwrap_or_default()
                .into_iter()
                .flat_map(|c| c.option_settings.unwrap_or_default())
                .map(|o| (o.namespace, o.option_name, o.value)),
            "aws:elasticbeanstalk:application:environment",
            true,
        );
        out.sort();
        Ok(out)
    }

    /// Update an env's option settings — `to_set` is `(namespace, option_name,
    /// value)` triples to add or overwrite; `to_remove` is `(namespace,
    /// option_name)` pairs to clear back to defaults. EB applies the change
    /// as a rolling update (or instantly for non-disruptive options).
    pub(crate) async fn update_env_option_settings(
        &self,
        env_name: &str,
        to_set: &[(String, String, String)],
        to_remove: &[(String, String)],
    ) -> Result<()> {
        use aws_sdk_elasticbeanstalk::types::{ConfigurationOptionSetting, OptionSpecification};
        if to_set.is_empty() && to_remove.is_empty() {
            return Err(eyre!("update_env_option_settings: nothing to do"));
        }
        let mut req = self.client.update_environment().environment_name(env_name);
        for (ns, name, value) in to_set {
            req = req.option_settings(
                ConfigurationOptionSetting::builder()
                    .namespace(ns)
                    .option_name(name)
                    .value(value)
                    .build(),
            );
        }
        for (ns, name) in to_remove {
            req = req.options_to_remove(
                OptionSpecification::builder()
                    .namespace(ns)
                    .option_name(name)
                    .build(),
            );
        }
        req.send()
            .await
            .aws_ctx("UpdateEnvironment(option_settings) failed")?;
        Ok(())
    }

    pub(crate) async fn list_tags(&self, resource_arn: &str) -> Result<Vec<(String, String)>> {
        let resp = self
            .client
            .list_tags_for_resource()
            .resource_arn(resource_arn)
            .send()
            .await
            .aws_ctx("ListTagsForResource failed")?;
        let tags = tag_pairs(
            resp.resource_tags
                .unwrap_or_default()
                .into_iter()
                .map(|t| (t.key, t.value)),
        );
        Ok(tags)
    }

    /// UpdateTagsForResource — add/update tags listed in `to_add` and remove
    /// keys listed in `to_remove`. Empty lists are allowed but at least one
    /// side must be non-empty (the API rejects no-op calls).
    pub(crate) async fn update_tags(
        &self,
        resource_arn: &str,
        to_add: &[(String, String)],
        to_remove: &[String],
    ) -> Result<()> {
        use aws_sdk_elasticbeanstalk::types::Tag;
        let mut req = self
            .client
            .update_tags_for_resource()
            .resource_arn(resource_arn);
        for (k, v) in to_add {
            req = req.tags_to_add(Tag::builder().key(k).value(v).build());
        }
        for k in to_remove {
            req = req.tags_to_remove(k);
        }
        req.send().await.aws_ctx("UpdateTagsForResource failed")?;
        Ok(())
    }

    pub(crate) async fn rebuild_env(&self, env_name: &str) -> Result<()> {
        self.client
            .rebuild_environment()
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("RebuildEnvironment failed")?;
        Ok(())
    }

    pub(crate) async fn restart_app_server(&self, env_name: &str) -> Result<()> {
        self.client
            .restart_app_server()
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("RestartAppServer failed")?;
        Ok(())
    }

    pub(crate) async fn swap_cnames(&self, source: &str, dest: &str) -> Result<()> {
        self.client
            .swap_environment_cnames()
            .source_environment_name(source)
            .destination_environment_name(dest)
            .send()
            .await
            .aws_ctx("SwapEnvironmentCNAMEs failed")?;
        Ok(())
    }

    /// Snapshot an env's current configuration as a named template under the
    /// same application. Idempotent for the user — if a template with the
    /// same name already exists, the API returns an error which we surface.
    pub(crate) async fn create_config_template(
        &self,
        application_name: &str,
        template_name: &str,
        source_env_name: &str,
    ) -> Result<()> {
        self.client
            .create_configuration_template()
            .application_name(application_name)
            .template_name(template_name)
            .environment_id(source_env_name)
            .send()
            .await
            .aws_ctx("CreateConfigurationTemplate failed")?;
        Ok(())
    }

    /// Delete a configuration template by name. AWS will refuse if the
    /// template is currently in use; we pass the error back unchanged.
    pub(crate) async fn delete_config_template(
        &self,
        application_name: &str,
        template_name: &str,
    ) -> Result<()> {
        self.client
            .delete_configuration_template()
            .application_name(application_name)
            .template_name(template_name)
            .send()
            .await
            .aws_ctx("DeleteConfigurationTemplate failed")?;
        Ok(())
    }

    /// List the newer platform versions in the same branch family as the
    /// env's current platform. Filtered server-side to `Ready` platforms;
    /// branch matching is best-effort using the current ARN's branch suffix
    /// (e.g. `Tomcat 9 with Corretto 17`). Sorted newest version first.
    pub(crate) async fn list_compatible_platforms(
        &self,
        env_name: &str,
    ) -> Result<Vec<CustomPlatform>> {
        use aws_sdk_elasticbeanstalk::types::PlatformFilter;
        // Read the env's current platform ARN.
        let desc = self
            .client
            .describe_environments()
            .environment_names(env_name)
            .send()
            .await
            .aws_ctx("DescribeEnvironments failed")?;
        let env = desc
            .environments
            .unwrap_or_default()
            .into_iter()
            .next()
            .ok_or_else(|| eyre!("env '{env_name}' not found"))?;
        let current_arn = env.platform_arn.clone().unwrap_or_default();
        let stack_or_arn = env
            .solution_stack_name
            .clone()
            .unwrap_or_else(|| current_arn.clone());
        let branch = platform_branch_from(&stack_or_arn);
        let filters: Vec<PlatformFilter> = compatible_platform_filters(&branch)
            .into_iter()
            .map(|(ty, op, value)| {
                PlatformFilter::builder()
                    .r#type(ty)
                    .operator(op)
                    .values(value)
                    .build()
            })
            .collect();
        let (this, fs) = (self, &filters);
        let raw = super::paginate("ListPlatformVersions", move |token| async move {
            let mut req = this.client.list_platform_versions();
            for f in fs {
                req = req.filters(f.clone());
            }
            if let Some(t) = token {
                req = req.next_token(t);
            }
            let resp = req.send().await.aws_ctx("ListPlatformVersions failed")?;
            Ok((
                resp.platform_summary_list.unwrap_or_default(),
                resp.next_token,
            ))
        })
        .await?
        // Feeds the platform-upgrade picker: a short list reads as
        // "that platform version isn't available for this env".
        .complete("ListPlatformVersions")?;
        let mut out: Vec<CustomPlatform> = raw.into_iter().map(map_platform).collect();
        // Sort newest-first by semver-ish version.
        out.sort_by(|a, b| crate::util::compare_versions(&b.version, &a.version));
        Ok(out)
    }

    /// Migrate the env to a new platform ARN via UpdateEnvironment. EB
    /// performs this as a rolling update; the API returns immediately and
    /// the event log carries progress.
    pub(crate) async fn upgrade_platform(&self, env_name: &str, platform_arn: &str) -> Result<()> {
        self.client
            .update_environment()
            .environment_name(env_name)
            .platform_arn(platform_arn)
            .send()
            .await
            .aws_ctx("UpdateEnvironment(platform_arn) failed")?;
        Ok(())
    }

    /// Clone an env: snapshot the source's settings into a transient
    /// configuration template, spin up a new env from it, then clean the
    /// template up. The new env starts the usual EB launch process — the
    /// caller can monitor via DescribeEvents.
    pub(crate) async fn clone_env(
        &self,
        source_env_name: &str,
        target_env_name: &str,
    ) -> Result<()> {
        // Snapshot the source env's application + ID.
        let desc = self
            .client
            .describe_environments()
            .environment_names(source_env_name)
            .send()
            .await
            .aws_ctx("DescribeEnvironments failed")?;
        let env = desc
            .environments
            .unwrap_or_default()
            .into_iter()
            .next()
            .ok_or_else(|| eyre!("source env '{source_env_name}' not found"))?;
        let application = env
            .application_name
            .ok_or_else(|| eyre!("source env has no application_name"))?;
        let env_id = env
            .environment_id
            .ok_or_else(|| eyre!("source env has no environment_id"))?;
        // Use a transient template name so we can clean it up even if the
        // create fails partway.
        let template = format!(
            "__ebman-clone-{}-{}",
            target_env_name,
            jiff::Timestamp::now().as_second()
        );
        self.client
            .create_configuration_template()
            .application_name(&application)
            .template_name(&template)
            .environment_id(&env_id)
            .send()
            .await
            .aws_ctx("CreateConfigurationTemplate failed")?;
        // Best-effort cleanup even if create_environment fails — we don't
        // want to leave debris.
        let create_result = self
            .client
            .create_environment()
            .application_name(&application)
            .environment_name(target_env_name)
            .template_name(&template)
            .send()
            .await;
        let _ = self
            .client
            .delete_configuration_template()
            .application_name(&application)
            .template_name(&template)
            .send()
            .await;
        create_result.aws_ctx("CreateEnvironment failed")?;
        Ok(())
    }

    /// Set the env's `aws:autoscaling:asg:{MinSize,MaxSize}` so the ASG
    /// reaches `count` instances. Passing `Some(0)` is the "stop" pattern
    /// (no instances, env keeps its config). The API returns immediately;
    /// EB performs the scale as a rolling change.
    pub(crate) async fn scale_env(&self, env_name: &str, min: i32, max: i32) -> Result<()> {
        let (min, max) =
            scale_bounds(i64::from(min), i64::from(max)).map_err(|e| color_eyre::eyre::eyre!(e))?;
        use aws_sdk_elasticbeanstalk::types::ConfigurationOptionSetting;
        let opts = vec![
            ConfigurationOptionSetting::builder()
                .namespace("aws:autoscaling:asg")
                .option_name("MinSize")
                .value(min.to_string())
                .build(),
            ConfigurationOptionSetting::builder()
                .namespace("aws:autoscaling:asg")
                .option_name("MaxSize")
                .value(max.to_string())
                .build(),
        ];
        self.client
            .update_environment()
            .environment_name(env_name)
            .set_option_settings(Some(opts))
            .send()
            .await
            .aws_ctx("UpdateEnvironment(asg) failed")?;
        Ok(())
    }

    /// Stop an in-flight environment update. Useful to bail out of a hung
    /// deploy. No-op if EB sees no operation in progress.
    pub(crate) async fn abort_environment_update(&self, env_name: &str) -> Result<()> {
        self.client
            .abort_environment_update()
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("AbortEnvironmentUpdate failed")?;
        Ok(())
    }

    /// List custom EB platforms in this account. Filters server-side via
    /// `PlatformOwner=self` so we only show platforms the caller built, not
    /// the AWS-managed ones. Returns the ARN, platform branch name, and
    /// lifecycle state per entry.
    /// Every managed platform branch's lifecycle state, by branch name
    /// (`Supported`, `Beta`, `Deprecated`, `Retired`). One region's
    /// listing; the state, not a retirement date, which the API does not
    /// carry. Complete or an error: a branch missing from a short listing
    /// would read as "nothing to say" about an env on it.
    pub(crate) async fn list_platform_lifecycle(
        &self,
    ) -> Result<std::collections::HashMap<String, String>> {
        let raw = super::paginate("ListPlatformBranches", move |token| async move {
            let mut req = self.client.list_platform_branches();
            if let Some(t) = token {
                req = req.next_token(t);
            }
            let resp = req.send().await.aws_ctx("ListPlatformBranches failed")?;
            Ok((
                resp.platform_branch_summary_list.unwrap_or_default(),
                resp.next_token,
            ))
        })
        .await?
        .complete("ListPlatformBranches")?;
        Ok(raw
            .into_iter()
            .filter_map(|b| Some((b.branch_name?, b.lifecycle_state?)))
            .collect())
    }

    /// The managed updates EB has scheduled or is running for `env_name`.
    pub(crate) async fn list_managed_actions(&self, env_name: &str) -> Result<Vec<ManagedAction>> {
        let resp = self
            .client
            .describe_environment_managed_actions()
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("DescribeEnvironmentManagedActions failed")?;
        Ok(resp
            .managed_actions()
            .iter()
            .map(managed_action_from)
            .collect())
    }

    /// The newest `max` managed updates EB ran for `env_name`, newest
    /// first as EB returns them. One page: history is for "what
    /// happened last time", not an archive.
    pub(crate) async fn managed_action_history(
        &self,
        env_name: &str,
        max: i32,
    ) -> Result<Vec<ManagedActionRecord>> {
        let resp = self
            .client
            .describe_environment_managed_action_history()
            .environment_name(env_name)
            .max_items(max)
            .send()
            .await
            .aws_ctx("DescribeEnvironmentManagedActionHistory failed")?;
        Ok(resp
            .managed_action_history_items()
            .iter()
            .map(managed_action_record_from)
            .collect())
    }

    /// Run a scheduled managed update now rather than in its window.
    pub(crate) async fn apply_managed_action(&self, env_name: &str, action_id: &str) -> Result<()> {
        self.client
            .apply_environment_managed_action()
            .environment_name(env_name)
            .action_id(action_id)
            .send()
            .await
            .aws_ctx("ApplyEnvironmentManagedAction failed")?;
        Ok(())
    }

    pub(crate) async fn list_custom_platforms(&self) -> Result<Vec<CustomPlatform>> {
        use aws_sdk_elasticbeanstalk::types::PlatformFilter;
        let filter = PlatformFilter::builder()
            .r#type("PlatformOwner")
            .operator("=")
            .values("self")
            .build();
        let (this, f) = (self, &filter);
        let raw = super::paginate("ListPlatformVersions", move |token| async move {
            let mut req = this.client.list_platform_versions().filters(f.clone());
            if let Some(t) = token {
                req = req.next_token(t);
            }
            let resp = req.send().await.aws_ctx("ListPlatformVersions failed")?;
            Ok((
                resp.platform_summary_list.unwrap_or_default(),
                resp.next_token,
            ))
        })
        .await?
        // `:custom-platform-delete` takes an ARN the operator copies
        // out of this list, so a short one reads as "not there".
        .complete("ListPlatformVersions")?;
        let out: Vec<CustomPlatform> = raw.into_iter().map(map_platform).collect();
        Ok(out)
    }

    /// The newest version-publish date across a custom platform's
    /// version ARNs, via per-version `DescribePlatformVersion` (the
    /// only API that carries dates — `ListPlatformVersions` doesn't).
    /// `None` when no version reported a date. Feeds EBL015.
    pub(crate) async fn latest_platform_version_date(
        &self,
        version_arns: &[String],
    ) -> Result<Option<jiff::Timestamp>> {
        let mut dates: Vec<jiff::Timestamp> = Vec::with_capacity(version_arns.len());
        for arn in version_arns {
            let resp = self
                .client
                .describe_platform_version()
                .platform_arn(arn)
                .send()
                .await
                .aws_ctx("DescribePlatformVersion failed")?;
            if let Some(d) = resp
                .platform_description
                .and_then(|d| d.date_created)
                .and_then(|t| jiff::Timestamp::new(t.secs(), t.subsec_nanos() as i32).ok())
            {
                dates.push(d);
            }
        }
        Ok(newest_date(dates))
    }

    /// Delete a custom platform by ARN. EB returns success immediately even
    /// though the underlying AMI / EBS cleanup runs async. Will fail if any
    /// envs are still using the platform.
    pub(crate) async fn delete_custom_platform(&self, platform_arn: &str) -> Result<()> {
        self.client
            .delete_platform_version()
            .platform_arn(platform_arn)
            .send()
            .await
            .aws_ctx("DeletePlatformVersion failed")?;
        Ok(())
    }

    /// List application versions for `application_name`, sorted newest-first
    /// by `date_created`. Each entry carries the version label and the
    /// optional description text shown in the EB console. Pages through
    /// `next_token` so orgs with hundreds of historical versions see
    /// everything in `:versions` and `:rollback` can find labels that
    /// fall past the first page.
    pub(crate) async fn list_application_versions(
        &self,
        application_name: &str,
    ) -> Result<Vec<AppVersion>> {
        let (this, app) = (self, application_name);
        let raw = super::paginate("DescribeApplicationVersions", move |token| async move {
            let mut req = this
                .client
                .describe_application_versions()
                .application_name(app);
            if let Some(t) = token {
                req = req.next_token(t);
            }
            let resp = req
                .send()
                .await
                .aws_ctx("DescribeApplicationVersions failed")?;
            Ok((
                resp.application_versions.unwrap_or_default(),
                resp.next_token,
            ))
        })
        .await?
        // The MCP `deploy` write gates on `.any(|v| v.label == label)`
        // and otherwise tells the caller the version doesn't exist.
        .complete("DescribeApplicationVersions")?;
        let mut out: Vec<AppVersion> = Vec::new();
        for v in raw {
            out.push(AppVersion {
                label: v.version_label.unwrap_or_default(),
                description: v.description.unwrap_or_default(),
                created: v
                    .date_created
                    .and_then(|d| jiff::Timestamp::new(d.secs(), d.subsec_nanos() as i32).ok()),
            });
        }
        out.sort_by_key(|v| std::cmp::Reverse(v.created));
        Ok(out)
    }

    /// Delete an application version by label. `delete_source_bundle = true`
    /// also removes the underlying `.zip` from S3 so the storage cost goes
    /// away. EB rejects the call if the version is currently deployed to any
    /// env — surfaced as `SourceBundleDeletionException` /
    /// `OperationInProgressException` in the error chain.
    pub(crate) async fn delete_application_version(
        &self,
        application_name: &str,
        version_label: &str,
        delete_source_bundle: bool,
    ) -> Result<()> {
        self.client
            .delete_application_version()
            .application_name(application_name)
            .version_label(version_label)
            .delete_source_bundle(delete_source_bundle)
            .send()
            .await
            .aws_ctx("DeleteApplicationVersion failed")?;
        Ok(())
    }

    /// Deploy a specific application-version label to an existing env via
    /// Ask EB for its managed S3 bucket — same bucket EB uses for its own
    /// uploads. We push application bundles into a known prefix here so
    /// `CreateApplicationVersion` can reference an `S3Location`. EB
    /// auto-creates the bucket on first call; subsequent calls return the
    /// same name.
    pub(crate) async fn create_storage_location(&self) -> Result<String> {
        let resp = self
            .client
            .create_storage_location()
            .send()
            .await
            .aws_ctx("CreateStorageLocation failed")?;
        resp.s3_bucket
            .ok_or_else(|| eyre!("CreateStorageLocation returned no S3Bucket"))
    }

    /// Register a new application version pointing at an S3 source bundle.
    /// `auto_create_app` is `false` because we only create versions for
    /// existing applications; the env's application is the source of truth.
    pub(crate) async fn create_app_version(
        &self,
        application_name: &str,
        version_label: &str,
        description: Option<&str>,
        s3_bucket: &str,
        s3_key: &str,
    ) -> Result<()> {
        use aws_sdk_elasticbeanstalk::types::S3Location;
        let source = S3Location::builder()
            .s3_bucket(s3_bucket)
            .s3_key(s3_key)
            .build();
        let mut req = self
            .client
            .create_application_version()
            .application_name(application_name)
            .version_label(version_label)
            .source_bundle(source)
            .auto_create_application(false);
        if let Some(d) = description {
            req = req.description(d);
        }
        req.send()
            .await
            .aws_ctx("CreateApplicationVersion failed")?;
        Ok(())
    }

    /// `UpdateEnvironment(version_label)`. Returns immediately — the env
    /// will mutate in the background.
    pub(crate) async fn deploy_version(&self, env_name: &str, version_label: &str) -> Result<()> {
        self.client
            .update_environment()
            .environment_name(env_name)
            .version_label(version_label)
            .send()
            .await
            .aws_ctx("UpdateEnvironment(version_label) failed")?;
        Ok(())
    }

    /// Fetch the option settings stored in a saved configuration template.
    /// Returns a sorted `(namespace, option_name, value)` vector — sort makes
    /// the overlay output stable and diffable across runs. Empty values are
    /// preserved (operators sometimes care that a setting is explicitly
    /// empty vs. unset; the call only returns settings the template actually
    /// defines, so "missing" already means "use platform default").
    pub(crate) async fn describe_template_settings(
        &self,
        application_name: &str,
        template_name: &str,
    ) -> Result<Vec<(String, String, String)>> {
        let resp = self
            .client
            .describe_configuration_settings()
            .application_name(application_name)
            .template_name(template_name)
            .send()
            .await
            .aws_ctx("DescribeConfigurationSettings(template) failed")?;
        let mut out: Vec<(String, String, String)> = resp
            .configuration_settings
            .unwrap_or_default()
            .into_iter()
            .flat_map(|c| c.option_settings.unwrap_or_default())
            .map(|o| {
                (
                    o.namespace.unwrap_or_default(),
                    o.option_name.unwrap_or_default(),
                    o.value.unwrap_or_default(),
                )
            })
            .collect();
        out.sort();
        Ok(out)
    }

    /// Apply a saved configuration template to an existing env via
    /// `UpdateEnvironment(template_name)`. The env will start mutating in
    /// the background; surface the launch via the events panel.
    pub(crate) async fn apply_config_template(
        &self,
        env_name: &str,
        template_name: &str,
    ) -> Result<()> {
        self.client
            .update_environment()
            .environment_name(env_name)
            .template_name(template_name)
            .send()
            .await
            .aws_ctx("UpdateEnvironment(template_name) failed")?;
        Ok(())
    }

    pub(crate) async fn terminate_env(&self, env_name: &str) -> Result<()> {
        self.client
            .terminate_environment()
            .environment_name(env_name)
            .send()
            .await
            .aws_ctx("TerminateEnvironment failed")?;
        Ok(())
    }

    /// Ask EB to start collecting the tail log for an env. Per-instance log
    /// snapshots become available via `retrieve_env_info` once each instance
    /// has uploaded its sample to S3 (usually 5-15 seconds).
    pub(crate) async fn request_env_info_tail(&self, env_name: &str) -> Result<()> {
        use aws_sdk_elasticbeanstalk::types::EnvironmentInfoType;
        self.client
            .request_environment_info()
            .environment_name(env_name)
            .info_type(EnvironmentInfoType::Tail)
            .send()
            .await
            .aws_ctx("RequestEnvironmentInfo failed")?;
        Ok(())
    }

    /// Read whatever tail-log samples EB has on file for the env, mapped to
    /// pre-signed S3 URLs. Empty vec means no samples have been uploaded yet —
    /// poll again. Each entry is `(ec2_instance_id, pre_signed_url, taken)`:
    /// EB keeps earlier requests' samples too, so `taken` is what tells
    /// this request's from a stale one.
    pub(crate) async fn retrieve_env_info_tail(&self, env_name: &str) -> Result<Vec<TailSample>> {
        use aws_sdk_elasticbeanstalk::types::EnvironmentInfoType;
        let resp = self
            .client
            .retrieve_environment_info()
            .environment_name(env_name)
            .info_type(EnvironmentInfoType::Tail)
            .send()
            .await
            .aws_ctx("RetrieveEnvironmentInfo failed")?;
        let mut out = Vec::new();
        for info in resp.environment_info.unwrap_or_default() {
            let taken = info
                .sample_timestamp
                .and_then(|t| jiff::Timestamp::new(t.secs(), t.subsec_nanos() as i32).ok());
            if let (Some(id), Some(url)) = (info.ec2_instance_id, info.message) {
                out.push((id, url, taken));
            }
        }
        Ok(out)
    }

    /// EB's own tail of each instance's logs, for an env that streams
    /// none to CloudWatch: `RequestEnvironmentInfo`, then
    /// `RetrieveEnvironmentInfo` every `interval` up to `attempts` times
    /// until a sample is on file, then each pre-signed URL through
    /// `fetch`, together. `(instance_id, text)`; a fetch that failed
    /// keeps its instance, with the failure as its text. An error when no
    /// instance uploaded in time. `progress` hears each poll and the start
    /// of the fetch. Shared by the TUI's Logs tab and MCP `recent_logs`.
    pub(crate) async fn collect_env_tail<F, Fut>(
        &self,
        env_name: &str,
        attempts: u32,
        interval: std::time::Duration,
        mut progress: impl FnMut(TailProgress),
        fetch: F,
    ) -> Result<Vec<(String, String)>>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<String>>,
    {
        let requested = jiff::Timestamp::now();
        self.request_env_info_tail(env_name).await?;
        progress(TailProgress::Polling(0));
        // Instances upload at their own pace: once one has, keep polling
        // until a poll brings no new instance (or attempts run out), so
        // the answer is not the first instance alone.
        let mut urls: Vec<(String, String)> = Vec::new();
        // EB keeps earlier requests' samples, so old ones on file are the
        // ordinary case. A clock running ahead shows differently: a sample
        // that arrives AFTER the first poll yet is dated before the
        // request.
        let mut on_file: Option<Vec<String>> = None;
        let mut skewed = false;
        for attempt in 1..=attempts {
            tokio::time::sleep(interval).await;
            let all = self.retrieve_env_info_tail(env_name).await?;
            match &on_file {
                None => on_file = Some(all.iter().map(|(_, url, _)| url.clone()).collect()),
                Some(first) => {
                    // Only read when nothing fresh came: then a dated
                    // sample new since the first poll was dated too early.
                    skewed |= all
                        .iter()
                        .any(|(_, url, taken)| !first.contains(url) && taken.is_some())
                }
            }
            let fresh = fresh_samples(all, requested);
            if !urls.is_empty() && fresh.len() <= urls.len() {
                break;
            }
            // Nothing yet, or more instances than last time.
            urls = fresh;
            progress(TailProgress::Polling(attempt));
        }
        if urls.is_empty() && skewed {
            return Err(eyre!(
                "EB had tail samples on file, but all taken before this request — is this \
                 machine's clock more than {TAIL_CLOCK_SLACK_SECS}s ahead of AWS's?"
            ));
        }
        if urls.is_empty() {
            return Err(eyre!(
                "no tail samples uploaded after {}s — instance role may lack s3:PutObject on the EB info bucket",
                u64::from(attempts) * interval.as_secs()
            ));
        }
        progress(TailProgress::Fetching);
        let texts = futures::future::join_all(urls.iter().map(|(_, url)| fetch(url.clone()))).await;
        Ok(urls
            .into_iter()
            .zip(texts)
            .map(|((id, _), text)| (id, text.unwrap_or_else(|e| format!("(fetch failed: {e})"))))
            .collect())
    }

    /// `DescribeEnvironmentHealth` summarised down to a `(healthy, total)`
    /// pair for the INST column on the main table. Lightweight compared to
    /// `DescribeInstancesHealth` (one call returns aggregated counts; no
    /// per-instance attributes). Fanned across every env on each refresh
    /// tick — typical accounts have ≤ 50 envs which is well under the
    /// EB API's per-second budget.
    pub(crate) async fn fetch_env_instance_counts(
        &self,
        env_name: &str,
    ) -> Result<EnvInstanceCounts> {
        let resp = self
            .client
            .describe_environment_health()
            .environment_name(env_name)
            .attribute_names(
                aws_sdk_elasticbeanstalk::types::EnvironmentHealthAttribute::InstancesHealth,
            )
            .send()
            .await
            .aws_ctx("DescribeEnvironmentHealth failed")?;
        Ok(summarise_instance_health(resp.instances_health.as_ref()))
    }

    /// The environment's enhanced-health rollup (`:why`, MCP `why`).
    /// Basic health has none: EB refuses the call, and the error says so
    /// in its own words rather than as an empty rollup.
    pub(crate) async fn fetch_env_health(&self, env_name: &str) -> Result<EnvHealth> {
        let resp = self
            .client
            .describe_environment_health()
            .environment_name(env_name)
            .attribute_names(aws_sdk_elasticbeanstalk::types::EnvironmentHealthAttribute::All)
            .send()
            .await
            .aws_ctx("DescribeEnvironmentHealth failed")?;
        Ok(env_health_from(&resp))
    }

    pub(crate) async fn list_instances(&self, env_name: &str) -> Result<Vec<Instance>> {
        // Paginated: this list is `:ssm-run`'s target set and
        // `spawn_dry_run`'s blast-radius count, so a truncated one means
        // the shell command silently never reaches the missing
        // instances while the overlay reports N/N success.
        let (this, env) = (self, env_name);
        let raw = super::paginate("DescribeInstancesHealth", move |token| async move {
            let mut req = this
                .client
                .describe_instances_health()
                .environment_name(env)
                .attribute_names(aws_sdk_elasticbeanstalk::types::InstancesHealthAttribute::All);
            if let Some(t) = token {
                req = req.next_token(t);
            }
            let resp = req.send().await.aws_ctx("DescribeInstancesHealth failed")?;
            Ok((
                resp.instance_health_list.unwrap_or_default(),
                resp.next_token,
            ))
        })
        .await?
        // This function's own comment says a truncated list means
        // `:ssm-run` silently misses instances while reporting N/N
        // success — so it must not hand one back.
        .complete("DescribeInstancesHealth")?;
        let instances = raw
            .into_iter()
            .map(|i| Instance {
                app_stats: instance_app_stats(&i),
                id: i.instance_id.unwrap_or_default(),
                health: i.health_status.unwrap_or_default(),
                color: i.color.unwrap_or_default(),
                causes: i.causes.unwrap_or_default(),
                instance_type: i.instance_type.unwrap_or_default(),
                availability_zone: i.availability_zone.unwrap_or_default(),
                launched_at: i
                    .launched_at
                    .and_then(|d| jiff::Timestamp::new(d.secs(), d.subsec_nanos() as i32).ok()),
            })
            .collect();
        Ok(instances)
    }

    /// Every application's version count and retention policy, one
    /// `DescribeApplications`.
    pub(crate) async fn list_version_retention(&self) -> Result<Vec<AppRetention>> {
        let resp = self
            .client
            .describe_applications()
            .send()
            .await
            .aws_ctx("DescribeApplications failed")?;
        Ok(resp
            .applications()
            .iter()
            .map(|a| AppRetention {
                app: a.application_name().unwrap_or_default().to_string(),
                versions: a.versions().len(),
                policy: version_lifecycle_from(a.resource_lifecycle_config()),
            })
            .collect())
    }

    /// The account's application-version quota in this region; `None`
    /// when EB does not say.
    pub(crate) async fn version_quota(&self) -> Result<Option<i32>> {
        let resp = self
            .client
            .describe_account_attributes()
            .send()
            .await
            .aws_ctx("DescribeAccountAttributes failed")?;
        Ok(resp
            .resource_quotas()
            .and_then(|q| q.application_version_quota())
            .and_then(|q| q.maximum()))
    }

    /// Set an application's version retention policy. Both rules are
    /// sent, the unset one disabled, so the result is exactly `policy`.
    pub(crate) async fn set_version_lifecycle(
        &self,
        app: &str,
        policy: &VersionLifecycle,
    ) -> Result<()> {
        use aws_sdk_elasticbeanstalk::types::{
            ApplicationResourceLifecycleConfig, ApplicationVersionLifecycleConfig, MaxAgeRule,
            MaxCountRule,
        };
        let [count, age] = policy_rules(policy);
        let count = MaxCountRule::builder()
            .enabled(count.enabled)
            .set_max_count(count.value)
            .set_delete_source_from_s3(count.delete_source)
            .build()
            .map_err(|e| color_eyre::eyre::eyre!("MaxCountRule: {e}"))?;
        let age = MaxAgeRule::builder()
            .enabled(age.enabled)
            .set_max_age_in_days(age.value)
            .set_delete_source_from_s3(age.delete_source)
            .build()
            .map_err(|e| color_eyre::eyre::eyre!("MaxAgeRule: {e}"))?;
        let config = ApplicationResourceLifecycleConfig::builder()
            .set_service_role(policy.service_role.clone())
            .version_lifecycle_config(
                ApplicationVersionLifecycleConfig::builder()
                    .max_count_rule(count)
                    .max_age_rule(age)
                    .build(),
            )
            .build();
        self.client
            .update_application_resource_lifecycle()
            .application_name(app)
            .resource_lifecycle_config(config)
            .send()
            .await
            .aws_ctx("UpdateApplicationResourceLifecycle failed")?;
        Ok(())
    }

    pub(crate) async fn list_applications(&self) -> Result<Vec<Application>> {
        let resp = self
            .client
            .describe_applications()
            .send()
            .await
            .aws_ctx("DescribeApplications failed")?;
        let apps = resp
            .applications
            .unwrap_or_default()
            .into_iter()
            .map(|a| Application {
                name: a.application_name.unwrap_or_default(),
                description: a.description.unwrap_or_default(),
                date_created: a
                    .date_created
                    .and_then(|d| jiff::Timestamp::new(d.secs(), d.subsec_nanos() as i32).ok()),
                date_updated: a
                    .date_updated
                    .and_then(|d| jiff::Timestamp::new(d.secs(), d.subsec_nanos() as i32).ok()),
                version_count: a.versions.map(|v| v.len()).unwrap_or(0),
                templates: a.configuration_templates.unwrap_or_default(),
                // Filled in by a follow-up `list_application_versions` fan-out.
                latest_version_label: None,
                latest_version_created: None,
            })
            .collect();
        Ok(apps)
    }

    pub(crate) async fn list_environments(&self) -> Result<Vec<Environment>> {
        let this = self;
        let raw = super::paginate("DescribeEnvironments", move |token| async move {
            let mut req = this.client.describe_environments().include_deleted(false);
            if let Some(t) = token {
                req = req.next_token(t);
            }
            // This is the call whose failure arms the refresh
            // back-off, so a real error code rather than a substring
            // match on a `Debug` dump matters most here. It was the
            // only site that had one; the comment used to explain why
            // it was special, and it no longer is.
            let resp = req.send().await.aws_ctx("DescribeEnvironments failed")?;
            Ok((resp.environments.unwrap_or_default(), resp.next_token))
        })
        .await?
        // Callers `.find()` by name and turn a miss into "env not found
        // in region X" — `spawn_rollout_preflight` halts a rollout on
        // it, the MCP tools refuse a write on it. A short list there is
        // a wrong answer, not a shorter one.
        .complete("DescribeEnvironments")?;
        let mut envs: Vec<Environment> = raw.into_iter().map(map_env).collect();
        // Stamp here, not only in the multi-region fan-out helpers.
        // `map_env` sets `region: None` because DescribeEnvironments
        // does not return one, and `stamp_region` was called only by
        // `list_environments_in_region` / `_for_account` — so every
        // caller of this method got `region: null`, including the MCP
        // `list_environments` tool that advertises the field. Found
        // against a live fleet: the field was added and never
        // populated.
        //
        // `self.context.region` is what this client RESOLVED to, which
        // is the same value the fan-out stamps and the one a
        // region-scoped follow-up action must use.
        stamp_region(&mut envs, &self.context.region);
        Ok(envs)
    }

    /// Flat list of every solution-stack name available in this region
    /// (`ListAvailableSolutionStacks`). Drives the stale-platform check:
    /// an env whose stack has a lower version than the newest stack in
    /// the same family is flagged in the table.
    pub(crate) async fn list_solution_stacks(&self) -> Result<Vec<String>> {
        let resp = self
            .client
            .list_available_solution_stacks()
            .send()
            .await
            .aws_ctx("ListAvailableSolutionStacks failed")?;
        Ok(resp.solution_stacks.unwrap_or_default())
    }
}

#[cfg(test)]
mod paging_tests {
    use super::{compatible_platform_filters, next_page_step, non_empty_label, PageStep};

    #[test]
    fn a_token_within_the_page_budget_fetches_another_page() {
        assert_eq!(
            next_page_step(Some("tok".into()), 1, 5),
            PageStep::Continue("tok".into())
        );
    }

    #[test]
    fn no_token_means_the_source_is_exhausted_not_truncated() {
        // StopComplete, not StopTruncated. `:event-tail` renders a gap
        // marker from this, and a marker on a complete fetch tells the
        // operator events are missing when none are.
        assert_eq!(next_page_step(None, 1, 5), PageStep::StopComplete);
    }

    #[test]
    fn an_empty_token_counts_as_no_token() {
        // AWS has returned `Some("")`. Paging on it either re-fetches
        // the same page forever or errors — and treating it as a real
        // token would also report truncation that did not happen.
        assert_eq!(
            next_page_step(Some(String::new()), 1, 5),
            PageStep::StopComplete
        );
    }

    #[test]
    fn hitting_the_page_cap_with_a_token_left_reports_truncation() {
        // The case the flag exists for: events remain behind a token we
        // are about to discard, and because DescribeEvents returns
        // newest-first they are OLDER than anything fetched — so no
        // later poll's `start_time` can reach them.
        assert_eq!(
            next_page_step(Some("tok".into()), 5, 5),
            PageStep::StopTruncated
        );
        assert_eq!(
            next_page_step(Some("tok".into()), 9, 5),
            PageStep::StopTruncated
        );
    }

    #[test]
    fn the_single_page_display_callers_stop_after_one_page() {
        // `max_pages == 1` is the fleet/detail display path: newest N,
        // and a token is present on essentially every real account.
        assert_eq!(
            next_page_step(Some("tok".into()), 1, 1),
            PageStep::StopTruncated
        );
    }

    #[test]
    fn the_boundary_is_pages_less_than_max_not_less_than_or_equal() {
        // Off by one here either fetches one page too many or reports
        // truncation a page early. After page 1 of a 2-page budget
        // there is still a page to fetch; after page 2 there is not.
        assert_eq!(
            next_page_step(Some("tok".into()), 1, 2),
            PageStep::Continue("tok".into())
        );
        assert_eq!(
            next_page_step(Some("tok".into()), 2, 2),
            PageStep::StopTruncated
        );
    }

    #[test]
    fn an_empty_version_label_reads_as_no_version() {
        assert_eq!(non_empty_label(Some(String::new())), None);
        assert_eq!(non_empty_label(None), None);
        assert_eq!(non_empty_label(Some("v1.2".into())), Some("v1.2".into()));
    }

    /// Both directions of the branch filter, which survived the whole
    /// suite because `list_compatible_platforms` needs AWS to reach.
    ///
    /// Dropping the filter lists EVERY ready platform, so the
    /// `:upgrade` picker offers targets the environment cannot
    /// run. Applying it with an empty branch sends `begins_with ""`,
    /// which is not a filter anyone meant to send.
    #[test]
    fn the_platform_branch_filter_is_applied_only_when_there_is_a_branch() {
        let with = compatible_platform_filters("Python 3.11 running on 64bit Amazon Linux 2023");
        assert_eq!(with.len(), 2, "status + branch: {with:?}");
        assert!(
            with.iter().any(|(ty, op, v)| *ty == "PlatformBranchName"
                && *op == "begins_with"
                && v.starts_with("Python 3.11")),
            "the branch must be sent as a begins_with prefix: {with:?}"
        );

        let without = compatible_platform_filters("");
        assert_eq!(
            without.len(),
            1,
            "an empty branch must send NO branch filter, not an empty \
             one — `begins_with \"\"` is not a filter anyone meant: \
             {without:?}"
        );
        assert_eq!(without[0].0, "PlatformStatus");

        // The status filter is present either way — without it the
        // picker offers platforms that are still building or deleted.
        for f in [&with, &without] {
            assert!(
                f.iter()
                    .any(|(ty, op, v)| *ty == "PlatformStatus" && *op == "=" && v == "Ready"),
                "every listing must filter to Ready platforms: {f:?}"
            );
        }
    }

    /// The extraction must be WIRED.
    ///
    /// `list_compatible_platforms` needs AWS to reach, so nothing
    /// behavioural covers the call. Without this, the body could go
    /// back to building filters inline and every test above would still
    /// pass — pinning a helper while production drifts, which is the
    /// failure mode the extraction was meant to end.
    #[test]
    fn the_platform_listing_uses_the_extracted_filters() {
        let src = crate::tests::scan::production_source("aws/eb.rs");
        // Bounded at BOTH the next function and the test module. A
        // slice that ran to EOF would swallow this test's own string
        // literals, so the guard would be matching itself — and a
        // textual mutation that rewrote the call site would rewrite the
        // needle here too and keep passing. That is not hypothetical:
        // mutating this file with `sed` did exactly that, and the run
        // came back NOT CAUGHT for a reason that had nothing to do with
        // the code.
        let body = src
            .split("pub(crate) async fn list_compatible_platforms(")
            .nth(1)
            .expect("the function moved or was renamed")
            // No `#[cfg(test)]` split: `production_source` has already
            // excised every test module, and the split that used to sit
            // here truncated at an INLINE `#[cfg(test)]` item too.
            .split("\n    pub(crate) async fn ")
            .next()
            .expect("has a body");
        assert!(
            body.contains("compatible_platform_filters(&branch)"),
            "the listing must build its filters through the tested \
             helper: {body}"
        );
        // Canary: prove the slice found the real body rather than an
        // empty string, which would satisfy the negative below.
        assert!(
            body.contains("ListPlatformVersions"),
            "the body extraction is not finding the function: {body}"
        );
        assert!(
            !body.contains(
                "PlatformFilter::builder()\n                    .r#type(\"PlatformBranchName\")"
            ),
            "the inline branch filter came back alongside the helper: {body}"
        );
    }
}
