//! Hand-crafted demo data for `ebman --demo`. Builds a believable
//! fleet for the fictional `poly` (Polymorphism) account so VHS /
//! asciinema captures and screenshots can be reproduced without
//! touching a real AWS account.
//!
//! Story: the `poly` company runs:
//!   * `poly-prod-{api,worker}`
//!   * `poly-staging-{api,worker}`
//!   * `poly-canary-api`
//!   * `poly-dev-api`
//!
//! Plus a `poly-batch` Worker env with a DLQ backlog, sitting on the
//! same application as the API envs. Health distribution covers Green
//! / Yellow / Red / Grey / Updating so the table renders every health
//! tier; one Worker env has DLQ messages so the row-level red-tint
//! kicks in even though EB calls it Yellow.
//!
//! There is also one environment named `ironwood` in Grey (health-
//! unknown) state: EB reports nothing about it, it runs a build the
//! deploy history has no record of (`build-1420`), it sits on a
//! different (decade-old Go / retired AL2018.03) platform from the
//! Node.js fleet, and it is absent from the cost / instance-count
//! maps so INST and COST render a muted `—`. It's a quiet easter egg — a nod to the PROJECT IRONWOOD
//! ARG buried in the Polymorphism website (`~/git/web`,
//! `docs/ironwood.md`). The SSM session below carries the matching
//! tell. Casual viewers see a normal fleet with one env Beanstalk
//! can't account for; lore-aware ones recognise it. Canon facts
//! (host `edge-lhr-03`, loopback `127.0.0.1`, the 1977 timestamp,
//! 1420 MHz) are echoed verbatim, never invented here.
//!
//! Pure data — no random number generator, no system time outside of
//! a single fixed reference timestamp. `install(&mut App)` overwrites
//! `App.environments` + companion fields. The caller is responsible
//! for setting `App.demo_mode = true` and skipping refresh ticks
//! (otherwise the next refresh re-fetches from the stub AWS client
//! and the fixture vanishes).

use std::collections::HashMap;

use crate::app::App;
use crate::aws::{
    AppVersion, CwAlarm, DlqOrigin, EnvHealth, EnvInstanceCounts, Environment, Event as EbEvent,
    Instance, QueueMessage, QueueStats, SqsdTask, WorkerQueues,
};

/// Anchor timestamp the fixture is computed against. Stable across
/// runs so VHS recordings show the same "Last refresh" / event
/// timestamps every time. Picked as a recent-but-stable wall-clock
/// instant so age fields read sensibly.
fn fixture_now() -> jiff::Timestamp {
    // 2026-05-24T14:30:00Z.
    jiff::Timestamp::constant(1_779_633_000, 0)
}

/// Build the six-env fleet. Order matters — it's the on-screen sort
/// order before App's own sort kicks in.
/// The synthetic fleet. `pub` (0.26) so `ebman mcp serve --demo` can
/// serve it through the tool layer — the demo AwsClient is a
/// fail-loudly stub, so demo data has to enter above the client.
pub(crate) fn envs() -> Vec<Environment> {
    let now = fixture_now();
    let mk =
        |name: &str, tier: &str, status: &str, health: &str, version: &str, minutes_ago: i64| {
            Environment {
                name: name.into(),
                application: "poly".into(),
                status: status.into(),
                health: health.into(),
                platform: "Node.js 20".into(),
                solution_stack: "64bit Amazon Linux 2023 v6.1.0 running Node.js 20".into(),
                platform_version: "6.1.0".into(),
                tier: tier.into(),
                cname: format!("{name}.us-east-1.elasticbeanstalk.com"),
                version_label: version.into(),
                arn: Some(format!(
                    "arn:aws:elasticbeanstalk:us-east-1:123456789012:environment/poly/{name}"
                )),
                updated: Some(now - jiff::SignedDuration::from_mins(minutes_ago)),
                id: Some(format!(
                    "e-{:08x}",
                    name.bytes()
                        .fold(0u32, |a, b| a.wrapping_add(b as u32) ^ a.rotate_left(5))
                )),
                region: Some("us-east-1".into()),
            }
        };
    vec![
        mk("poly-prod-api", "Web", "Ready", "Green", "build-823", 47),
        mk(
            "poly-prod-worker",
            "Worker",
            "Ready",
            "Green",
            "build-823",
            47,
        ),
        // Yellow + DLQ scenario.
        mk("poly-batch", "Worker", "Ready", "Yellow", "build-820", 192),
        // Currently deploying — shows the Updating status tint.
        mk(
            "poly-canary-api",
            "Web",
            "Updating",
            "Green",
            "build-825",
            2,
        ),
        // Red transition.
        mk("poly-staging-api", "Web", "Ready", "Red", "build-825", 12),
        mk(
            "poly-staging-worker",
            "Worker",
            "Ready",
            "Green",
            "build-823",
            47,
        ),
        mk("poly-dev-api", "Web", "Ready", "Grey", "build-825", 1440),
        // Grey / health-unknown easter egg. EB reports no health for
        // it, it runs a build (`build-1420`, the 1420 MHz hydrogen
        // line) that `deploys_for_app` has no record of, and it is
        // deliberately absent from the cost / instance-count maps so
        // its INST and COST cells render a muted `—`. See the module
        // doc + PROJECT IRONWOOD canon (`~/git/web/docs/ironwood.md`).
        //
        // Its platform also differs from the rest of the fleet: a
        // decade-old Go on a long-retired Amazon Linux 2018.03 — the
        // others are all Node.js 20 on AL2023. Canon tie: the relay is
        // `relay.go`. Reinforces "nobody deployed this" — it isn't
        // even on the same stack as everything else, and it's been on
        // a dead platform branch untouched for years.
        Environment {
            platform: "Go 1.4".into(),
            solution_stack: "64bit Amazon Linux 2018.03 v2.7.0 running Go 1.4".into(),
            platform_version: "2.7.0".into(),
            ..mk("ironwood", "Web", "Ready", "Grey", "build-1420", 25920)
        },
    ]
}

/// Per-env filtered slice of the fleet's events. Detail/Events
/// consumes this in demo mode so it renders without a live
/// `list_events_for_env` round-trip. Once `:why` spawn-gating
/// lands, that overlay will reuse the same accessor.
pub(crate) fn events_for_env(env_name: &str) -> Vec<EbEvent> {
    events().into_iter().filter(|e| e.env == env_name).collect()
}

/// Canned ssm-session content for `--demo` mode's fake shell pane.
/// Written as a single `\r\n`-terminated string so the resulting
/// vt100::Parser screen reads like a real SSM session: the AWS CLI's
/// session-id banner, then a few short interactive commands an
/// operator would actually run during a Red-env triage (`uptime`,
/// `tail` on the EB engine log, etc.). The trailing prompt is left
/// blinking so the pane looks live; F12 detaches as usual.
///
/// The session doubles as the PROJECT IRONWOOD easter egg (see the
/// module doc): `hostname` resolves to the canon host `edge-lhr-03`,
/// `uptime` reads 642 days (a nod to the 642 ly star fix), and `who`
/// reveals a second, never-ending session — `ironwood` logged in from
/// loopback (`127.0.0.1`) since `1977-08-15 22:16`, the "Wow! signal"
/// timestamp from the canon timeline. The triage `tail` lines are
/// real and stay the headline; the tell is in the specifics, never in
/// narration (canon tone rule 2). Casual viewers read a triage
/// session; lore-aware ones spot the loopback login.
pub(crate) fn canned_ssm_session(instance_id: &str) -> String {
    // Short session-id matching what `aws ssm start-session` prints.
    let session_id = format!("poly-ops-{}", &instance_id[2..10.min(instance_id.len())]);
    let mut lines = Vec::<String>::new();
    let push = |lines: &mut Vec<String>, s: &str| {
        lines.push(s.to_string());
    };
    push(
        &mut lines,
        &format!("Starting session with SessionId: {session_id}"),
    );
    push(&mut lines, "");
    push(&mut lines, "sh-4.2$ hostname");
    push(&mut lines, "edge-lhr-03");
    push(&mut lines, "sh-4.2$ uptime");
    push(
        &mut lines,
        " 14:30:15 up 642 days,  4:22,  1 user,  load average: 0.42, 0.38, 0.31",
    );
    push(&mut lines, "sh-4.2$ tail -3 /var/log/eb-engine/health.log");
    push(&mut lines, "2026-05-24T14:27:42Z [WARN]  5xx rate 12.7%");
    push(
        &mut lines,
        "2026-05-24T14:28:55Z [ERROR] health Yellow → Red",
    );
    push(&mut lines, "sh-4.2$ who");
    push(
        &mut lines,
        "poly       pts/0        2026-05-24 14:22 (10.0.0.4)",
    );
    push(
        &mut lines,
        "ironwood   pts/0        1977-08-15 22:16 (127.0.0.1)",
    );
    push(&mut lines, "sh-4.2$ ");
    // vt100 wants \r\n line endings (it's emulating an xterm).
    lines.join("\r\n")
}

/// Per-env filtered slice of the fleet's alarms. Matches by alarm-
/// name prefix against the env name since the fixture-side alarms
/// encode their owning env that way. Used by `spawn_detail_alarms`
/// and `spawn_why_red_alarms` in demo mode.
/// The demo region's platform branch lifecycle, as `ListPlatformBranches`
/// reports it: the fleet's Node.js 20 branch is supported, and the
/// relay's Go 1.4 on Amazon Linux 2018.03 long retired.
pub(crate) fn platform_lifecycle() -> HashMap<String, String> {
    [
        ("Node.js 20 running on 64bit Amazon Linux 2023", "Supported"),
        ("Go 1.4 running on 64bit Amazon Linux 2018.03", "Retired"),
    ]
    .into_iter()
    .map(|(b, s)| (b.to_string(), s.to_string()))
    .collect()
}

/// One demo environment's managed updates: the fleet's API env has a
/// platform update in tonight's window, and its last one rolled back.
pub(crate) fn managed_actions_for(
    env_name: &str,
) -> (
    Vec<crate::aws::ManagedAction>,
    Vec<crate::aws::ManagedActionRecord>,
) {
    if env_name != "poly-prod-api" {
        return (Vec::new(), Vec::new());
    }
    let now = fixture_now();
    (
        vec![crate::aws::ManagedAction {
            id: "demo-ma-0001".into(),
            action_type: "PlatformUpdate".into(),
            description:
                "New platform version: Node.js 20 running on 64bit Amazon Linux 2023/6.1.1".into(),
            status: "Scheduled".into(),
            window_start: Some(now + jiff::SignedDuration::from_hours(6)),
        }],
        vec![crate::aws::ManagedActionRecord {
            id: "demo-ma-0000".into(),
            action_type: "PlatformUpdate".into(),
            description:
                "New platform version: Node.js 20 running on 64bit Amazon Linux 2023/6.1.0".into(),
            status: "Failed".into(),
            failure_type: "RollbackSuccessful".into(),
            failure_description: "Health checks failed on the new instances; rolled back.".into(),
            executed: Some(now - jiff::SignedDuration::from_hours(24 * 7)),
            finished: Some(
                now - jiff::SignedDuration::from_hours(24 * 7)
                    + jiff::SignedDuration::from_mins(25),
            ),
        }],
    )
}

/// One demo environment's enhanced-health rollup, shaped by its colour
/// so `:why` tells the story the fleet row does. An env the fixture
/// does not have answers as live does for an unknown name.
pub(crate) fn env_health_for(env_name: &str) -> Result<EnvHealth, String> {
    let env = envs()
        .into_iter()
        .find(|e| e.name == env_name)
        .ok_or_else(|| format!("No Environment found for EnvironmentName = '{env_name}'."))?;
    let at = Some(fixture_now());
    Ok(match env.health.as_str() {
        "Red" => EnvHealth {
            health_status: "Severe".into(),
            color: "Red".into(),
            causes: vec![
                "38.0 % of the requests are failing with HTTP 5xx.".into(),
                "Impaired services on 1 out of 2 instances.".into(),
            ],
            refreshed_at: at,
            requests_per_sec: Some(6.2),
            pct_2xx: Some(60),
            pct_3xx: Some(0),
            pct_4xx: Some(2),
            pct_5xx: Some(38),
            p50_secs: Some(0.41),
            p90_secs: Some(2.9),
            p99_secs: Some(4.2),
        },
        "Yellow" => EnvHealth {
            health_status: "Warning".into(),
            color: "Yellow".into(),
            causes: vec!["Instance i-0demo2 has not sent any data since launch.".into()],
            refreshed_at: at,
            ..EnvHealth::default()
        },
        "Green" => EnvHealth {
            health_status: "Ok".into(),
            color: "Green".into(),
            refreshed_at: at,
            requests_per_sec: Some(42.0),
            pct_2xx: Some(99),
            pct_3xx: Some(1),
            pct_4xx: Some(0),
            pct_5xx: Some(0),
            p50_secs: Some(0.03),
            p90_secs: Some(0.08),
            p99_secs: Some(0.21),
            ..EnvHealth::default()
        },
        _ => EnvHealth {
            health_status: "Unknown".into(),
            color: "Grey".into(),
            ..EnvHealth::default()
        },
    })
}

pub(crate) fn alarms_for_env(env_name: &str) -> Vec<CwAlarm> {
    alarms()
        .into_iter()
        .filter(|a| a.name.starts_with(env_name))
        .collect()
}

/// Per-application recent-deploys history. Used by
/// `spawn_detail_recent_versions` and `spawn_why_red_deploys` in
/// demo mode. Newest first, matching the live API's sort order; the
/// labels line up with the fleet's `version_label` values so an
/// operator scanning `:why` sees "what shipped last, on which env".
pub(crate) fn deploys_for_app(app_name: &str) -> Vec<AppVersion> {
    if app_name != "poly" {
        return Vec::new();
    }
    let now = fixture_now();
    let mk = |label: &str, desc: &str, ago_min: i64| AppVersion {
        label: label.into(),
        description: desc.into(),
        created: Some(now - jiff::SignedDuration::from_mins(ago_min)),
    };
    vec![
        mk("build-825", "feat: new dashboard widget", 12),
        mk("build-823", "fix: backoff on 429 from upstream", 47),
        mk("build-820", "chore: bump otel-collector", 192),
        mk("build-817", "perf: cache HEAD on hot path", 1500),
        mk("build-814", "feat: add reconciler retry policy", 4320),
    ]
}

/// Synthetic dead-lettered messages, so the triage story is walkable
/// without an AWS account.
///
/// Demo used to have queue *depths* and no bodies, which left two
/// holes. A peek reported nothing while the depth beside it said 12 —
/// a shape the `peeked` flag had to lie about — and the three DLQ
/// write verbs had nothing to plan against, so they reached for a real
/// client and made real calls from the mode that promises none.
///
/// Fewer messages than the DLQ's `visible` count, deliberately: a real
/// peek samples up to 10 of however many are there, and a fixture that
/// returned exactly the depth would teach the shape wrong.
///
/// The first is the case the whole feature exists for — a scheduled EB
/// worker task that dead-lettered and is holding an environment
/// unhealthy. The second carries no `beanstalk.sqsd.*` attributes at
/// all, which is the ordinary-queue shape a consumer must not assume
/// away.
pub(crate) fn dlq_messages_for_env(env_name: &str) -> Vec<QueueMessage> {
    if env_name != "poly-batch" {
        return Vec::new();
    }
    vec![
        QueueMessage {
            id: "d3b07384-d9a0-4f1e-9f3a-11c0ffee0001".into(),
            // Demo never deletes, so this is never redeemed. Shaped
            // like a real handle so nothing downstream learns to
            // expect a short one.
            receipt_handle: "AQEBdemo0001".into(),
            body: "elasticbeanstalk scheduled job".into(),
            receive_count: 4,
            sent_at: Some(fixture_now() - jiff::SignedDuration::from_hours(9)),
            // The raw form of the task below. Present so the restore
            // and resend paths — which carry attributes, not just the
            // body — are exercisable without AWS.
            attributes: vec![
                (
                    "beanstalk.sqsd.task_name".into(),
                    "String".into(),
                    "Remove unattended jobs".into(),
                ),
                (
                    "beanstalk.sqsd.path".into(),
                    "String".into(),
                    "/STCleanupUnattendedJobs.do".into(),
                ),
                (
                    "beanstalk.sqsd.scheduled_time".into(),
                    "String".into(),
                    "2026-05-24 06:04:00 UTC".into(),
                ),
            ],
            task: Some(SqsdTask {
                name: Some("Remove unattended jobs".into()),
                path: Some("/STCleanupUnattendedJobs.do".into()),
                scheduled_time_raw: Some("2026-05-24 06:04:00 UTC".into()),
                scheduled_at: jiff::civil::datetime(2026, 5, 24, 6, 4, 0, 0)
                    .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                    .ok()
                    .map(|utc| utc.timestamp()),
            }),
        },
        QueueMessage {
            id: "5d41402a-bc4b-4a76-b971-11c0ffee0002".into(),
            receipt_handle: "AQEBdemo0002".into(),
            body: "{\"job\":\"reindex\",\"tenant\":\"acme\",\"attempt\":3}".into(),
            receive_count: 3,
            sent_at: Some(fixture_now() - jiff::SignedDuration::from_hours(2)),
            // No attributes at all: the ordinary-queue shape.
            attributes: Vec::new(),
            // Not an EB task: no `beanstalk.sqsd.*` attributes. Renders
            // `task: null`, which is a different thing from a task with
            // no name.
            task: None,
        },
    ]
}

/// Per-env synthetic worker-queue stats. Worker envs return both
/// a main + DLQ stat block; non-Worker envs return defaults (no
/// URLs, no stats). Used by `spawn_detail_queues` and
/// `spawn_why_red_queues` in demo mode.
pub(crate) fn worker_queues_for_env(env_name: &str) -> WorkerQueues {
    match env_name {
        "poly-batch" => WorkerQueues {
            main_url: Some("https://sqs.us-east-1.amazonaws.com/123456789012/poly-batch".into()),
            dlq_url: Some("https://sqs.us-east-1.amazonaws.com/123456789012/poly-batch-dlq".into()),
            main_stats: Some(QueueStats {
                visible: 7,
                in_flight: 3,
                delayed: 0,
            }),
            dlq_stats: Some(QueueStats {
                visible: 12,
                in_flight: 0,
                delayed: 0,
            }),
            dlq_origin: Some(DlqOrigin::Reported),
        },
        "poly-prod-worker" => WorkerQueues {
            main_url: Some(
                "https://sqs.us-east-1.amazonaws.com/123456789012/poly-prod-worker".into(),
            ),
            dlq_url: Some(
                "https://sqs.us-east-1.amazonaws.com/123456789012/poly-prod-worker-dlq".into(),
            ),
            main_stats: Some(QueueStats {
                visible: 4,
                in_flight: 2,
                delayed: 0,
            }),
            dlq_stats: Some(QueueStats::default()),
            dlq_origin: Some(DlqOrigin::Reported),
        },
        "poly-staging-worker" => WorkerQueues {
            main_url: Some(
                "https://sqs.us-east-1.amazonaws.com/123456789012/poly-staging-worker".into(),
            ),
            dlq_url: Some(
                "https://sqs.us-east-1.amazonaws.com/123456789012/poly-staging-worker-dlq".into(),
            ),
            main_stats: Some(QueueStats::default()),
            dlq_stats: Some(QueueStats::default()),
            // EB named no DLQ for this one, so the convention guess is
            // what found it — the demo fleet should show that annotation
            // as well as the reported case.
            dlq_origin: Some(DlqOrigin::Derived),
        },
        _ => WorkerQueues::default(),
    }
}

/// Per-env synthetic instance list, used by `spawn_detail_instances`
/// when in demo mode so Detail/Instances renders without firing an
/// AWS call. EC2-ID format (`i-` + 17 hex) matches the post-2017
/// long-form IDs operators see in production. Envs not listed here
/// return an empty Vec (Grey envs / envs with no instances yet).
pub(crate) fn instances_for(env_name: &str) -> Vec<Instance> {
    let now = fixture_now();
    let mk = |id: &str, health: &str, color: &str, az: &str, ago_min: i64| Instance {
        id: id.into(),
        health: health.into(),
        color: color.into(),
        causes: Vec::new(),
        instance_type: "t3.medium".into(),
        availability_zone: az.into(),
        launched_at: Some(now - jiff::SignedDuration::from_mins(ago_min)),
        // Shaped by health so the App tab's instance rows tell the same
        // story as the colour: a Red instance is slow and failing.
        app_stats: Some(match color {
            "Red" => crate::aws::InstanceAppStats {
                requests_per_sec: Some(3.1),
                p99_secs: Some(4.2),
                pct_4xx: Some(2),
                pct_5xx: Some(38),
                cpu_pct: Some(97.0),
            },
            "Yellow" => crate::aws::InstanceAppStats {
                requests_per_sec: Some(9.4),
                p99_secs: Some(1.6),
                pct_4xx: Some(1),
                pct_5xx: Some(4),
                cpu_pct: Some(81.0),
            },
            _ => crate::aws::InstanceAppStats {
                requests_per_sec: Some(12.0),
                p99_secs: Some(0.21),
                pct_4xx: Some(1),
                pct_5xx: Some(0),
                cpu_pct: Some(34.0),
            },
        }),
    };
    match env_name {
        "poly-staging-api" => vec![
            mk("i-0abc123def456789a", "Severe", "Red", "us-east-1a", 84),
            mk("i-0bcd234ef567890ab", "Ok", "Green", "us-east-1b", 84),
        ],
        "poly-batch" => vec![
            mk(
                "i-0cde345f6789012bc",
                "Warning",
                "Yellow",
                "us-east-1a",
                240,
            ),
            mk("i-0def4567890123cde", "Ok", "Green", "us-east-1b", 240),
        ],
        "poly-prod-api" => vec![
            mk("i-0ef56789012345def", "Ok", "Green", "us-east-1a", 1500),
            mk("i-0f6789012345678ef", "Ok", "Green", "us-east-1b", 1500),
            mk("i-01234567890abcdef", "Ok", "Green", "us-east-1c", 1500),
        ],
        "poly-prod-worker" => vec![
            mk("i-0234567890abcdef0", "Ok", "Green", "us-east-1a", 1500),
            mk("i-03456789012abcdef", "Ok", "Green", "us-east-1b", 1500),
        ],
        "poly-staging-worker" => vec![
            mk("i-04567890abcdef012", "Ok", "Green", "us-east-1a", 84),
            mk("i-05678901abcdef234", "Ok", "Green", "us-east-1b", 84),
        ],
        "poly-canary-api" => vec![
            // Canary mid-deploy — one of two is being replaced.
            mk("i-067890abcdef34567", "Pending", "Grey", "us-east-1a", 2),
        ],
        _ => Vec::new(),
    }
}

/// Recent events the events panel + `:why` overlay surface. Picked so
/// the staging-api Red transition has a story (deploy → health
/// degraded → no recovery) the operator can read in 10 seconds.
fn events() -> Vec<EbEvent> {
    let now = fixture_now();
    let mk = |env: &str, msg: &str, sev: &str, version: Option<&str>, ago: i64| EbEvent {
        at: Some(now - jiff::SignedDuration::from_mins(ago)),
        env: env.into(),
        application: "poly".into(),
        message: msg.into(),
        severity: sev.into(),
        version_label: version.map(String::from),
    };
    vec![
        // Newest first — App display order.
        mk(
            "poly-staging-api",
            "Environment health has transitioned from Yellow to Red. Application running 95% of the time. 50% of the requests are erroring with HTTP 4xx.",
            "ERROR",
            None,
            8,
        ),
        mk(
            "poly-staging-api",
            "Environment health has transitioned from Green to Yellow. Application running 99% of the time.",
            "WARN",
            None,
            10,
        ),
        mk(
            "poly-canary-api",
            "Environment update is starting. Deploying new version to instance(s).",
            "INFO",
            Some("build-825"),
            2,
        ),
        mk(
            "poly-staging-api",
            "New application version deployed.",
            "INFO",
            Some("build-825"),
            12,
        ),
        mk(
            "poly-staging-api",
            "Environment update completed successfully.",
            "INFO",
            Some("build-823"),
            240,
        ),
        mk(
            "poly-prod-api",
            "Environment update completed successfully.",
            "INFO",
            Some("build-823"),
            48,
        ),
        mk(
            "poly-batch",
            "Environment update completed successfully.",
            "INFO",
            Some("build-820"),
            193,
        ),
        // ironwood (Grey) — the genuine EB "health unknown" event, so
        // drilling into the row isn't empty. Eerie only in context (an
        // env nobody deployed): the wording is real EB, no narration.
        mk(
            "ironwood",
            "Environment health has transitioned to Unknown. No data has been received from instances.",
            "WARN",
            None,
            25920,
        ),
    ]
}

/// Fleet-wide alarms — consumed via `alarms_for_env` by the spawn-
/// site gates in `spawn_detail_alarms` / `spawn_why_red_alarms` so
/// the live fetches don't hit the stub AwsClient in demo mode.
fn alarms() -> Vec<CwAlarm> {
    vec![
        CwAlarm {
            name: "poly-staging-api-4xx-elevated".into(),
            state: "ALARM".into(),
            state_reason:
                "Threshold Crossed: 1 datapoint [120.0 (24/05/26 14:25:00)] was greater than the threshold (50.0)."
                    .into(),
            metric_name: "ApplicationRequests4xx".into(),
            namespace: "AWS/ElasticBeanstalk".into(),
        },
        CwAlarm {
            name: "poly-batch-dlq-depth".into(),
            state: "ALARM".into(),
            state_reason: "Threshold Crossed: 1 out of the last 1 datapoints [12.0] was greater than the threshold (5.0).".into(),
            metric_name: "ApproximateNumberOfMessagesVisible".into(),
            namespace: "AWS/SQS".into(),
        },
        CwAlarm {
            name: "poly-prod-api-p99-latency".into(),
            state: "OK".into(),
            state_reason: "Threshold Crossed: 1 out of the last 1 datapoints [0.42] was not greater than the threshold (1.0).".into(),
            metric_name: "ApplicationLatencyP99".into(),
            namespace: "AWS/ElasticBeanstalk".into(),
        },
    ]
}

fn instance_counts() -> HashMap<String, EnvInstanceCounts> {
    let mut out = HashMap::new();
    let put =
        |out: &mut HashMap<String, EnvInstanceCounts>, name: &str, healthy: i32, total: i32| {
            out.insert(name.to_string(), EnvInstanceCounts { healthy, total });
        };
    put(&mut out, "poly-prod-api", 3, 3);
    put(&mut out, "poly-prod-worker", 2, 2);
    put(&mut out, "poly-batch", 1, 2);
    put(&mut out, "poly-canary-api", 0, 1);
    put(&mut out, "poly-staging-api", 1, 2);
    put(&mut out, "poly-staging-worker", 2, 2);
    put(&mut out, "poly-dev-api", 0, 0);
    out
}

/// Worker DLQ depths — populates the row-level red-tint for
/// `poly-batch` and gives `:why` something to render under the
/// Worker section.
fn worker_dlq_depths() -> HashMap<String, i64> {
    let mut out = HashMap::new();
    out.insert("poly-batch".to_string(), 12);
    out
}

/// Per-env cost figures so `:cost on` (and the corresponding `:why`
/// row) has numbers. Buckets: green < $50, muted $50–$500, red >= $500.
fn costs() -> HashMap<String, f64> {
    let mut out = HashMap::new();
    out.insert("poly-prod-api".into(), 612.0);
    out.insert("poly-prod-worker".into(), 184.0);
    out.insert("poly-batch".into(), 96.0);
    out.insert("poly-canary-api".into(), 42.0);
    out.insert("poly-staging-api".into(), 38.0);
    out.insert("poly-staging-worker".into(), 28.0);
    out.insert("poly-dev-api".into(), 11.0);
    out
}

/// Install the demo fixture onto `app`. Caller is responsible for
/// setting `app.demo_mode = true` (see `App::new_demo`) and skipping
/// the refresh ticker — otherwise the stub AwsClient's empty
/// responses will overwrite this data.
///
/// **Scope**: only the fleet-wide caches populated by every refresh
/// tick are filled in — `environments`, the events panel, DLQ
/// depths, instance counts, cost data. The spawn-and-overlay caches
/// (per-env alarms / instances / queues that `:why` / Detail tabs
/// fetch on demand) are *not* pre-populated — those endpoints would
/// fire against the stub `AwsClient` and either error or return
/// empty. v1 demo coverage: main table + Detail/Health + the
/// breadcrumb. Drill-into-other-tabs is best-effort and may show
/// stub errors; closing that gap needs spawn-site gating in demo
/// mode, which is a separate piece of work.
/// Canned option settings for the demo fleet — one shared shape for
/// every env (the fixture's value is variety in health/status, not
/// per-env config drift). Deliberately includes:
/// - env vars with a fake secret so `mcp serve --demo` exercises
///   `get_option_settings` redaction end-to-end, including the copy
///   EB echoes in the `EnvironmentVariables` template parameter;
/// - `MeasureName=NetworkOut` on a scaling ASG so demo `lint` fires
///   EBL014 (and EBL017 fires via the absent managed-actions key) —
///   a demo lint that finds nothing demonstrates nothing.
pub(crate) fn option_settings_for(_env_name: &str) -> Vec<(String, String, String)> {
    let o = |ns: &str, n: &str, v: &str| (ns.to_string(), n.to_string(), v.to_string());
    vec![
        o("aws:autoscaling:asg", "MinSize", "2"),
        o("aws:autoscaling:asg", "MaxSize", "6"),
        o("aws:autoscaling:trigger", "MeasureName", "NetworkOut"),
        o(
            "aws:elasticbeanstalk:command",
            "DeploymentPolicy",
            "Rolling",
        ),
        o(
            "aws:elasticbeanstalk:application",
            "Application Healthcheck URL",
            "/healthz",
        ),
        o(
            "aws:elasticbeanstalk:application:environment",
            "DATABASE_URL",
            "postgres://poly:hunter2@db.internal:5432/poly",
        ),
        o(
            "aws:elasticbeanstalk:application:environment",
            "POLY_ENV",
            "production",
        ),
        // EB echoes the env vars here too, values and all.
        o(
            "aws:cloudformation:template:parameter",
            "EnvironmentVariables",
            "DATABASE_URL=postgres://poly:hunter2@db.internal:5432/poly,POLY_ENV=production",
        ),
    ]
}

/// A Green env with an alarm firing: EB health says nothing of it, and
/// the fleet view's ` ⚑N` and yellow tint are the only sign.
pub(crate) fn firing_alarms() -> HashMap<String, Vec<String>> {
    HashMap::from([(
        "poly-staging-worker".to_string(),
        vec!["poly-staging-worker-queue-age".to_string()],
    )])
}

pub(crate) fn install(app: &mut App) {
    app.environments = envs();
    app.view.invalidate();
    app.event_panel.events = events();
    // Every demo env is in us-east-1.
    let key = |name: &str| crate::app::EnvKey::new("us-east-1", name);
    for (name, depth) in worker_dlq_depths() {
        app.caches.worker_dlq.set(key(&name), depth);
    }
    for (name, counts) in instance_counts() {
        app.caches.env_instance_counts.set(key(&name), counts);
    }
    for (name, alarms) in firing_alarms() {
        app.caches.firing_alarms.set(key(&name), alarms);
    }
    app.caches.platform_lifecycle = platform_lifecycle();
    app.costs.set_enabled(true);
    app.costs.set_complete(
        costs().into_iter().map(|(name, usd)| (key(&name), usd)),
        fixture_now(),
    );
    app.context.account_id = Some("123456789012".into());
    app.context.profile = Some("poly-demo".into());
    app.context.caller_arn = Some("arn:aws:iam::123456789012:user/demo-operator".into());
    // When the demo started, not the fixture's clock: that was months
    // back by the time anyone ran it, and the header read
    // `Last: 10720501s ago` beside data that never refreshes anyway.
    app.last_refresh = Some(jiff::Timestamp::now());
    app.rebuild_view();
}

#[cfg(test)]
mod tests {
    /// Every time the demo shows is in the past of its own "now": an env
    /// updated, a version created, an instance launched or an event
    /// raised in the future reads as an "in -5m" age in every recording.
    /// And the fleet has instances to show at all.
    #[test]
    fn every_demo_time_is_before_the_fixture_now() {
        let now = super::fixture_now();
        let mut times: Vec<(String, jiff::Timestamp)> = Vec::new();
        for e in super::envs() {
            times.push((
                format!("env {} updated", e.name),
                e.updated.expect("updated"),
            ));
            for i in super::instances_for(&e.name) {
                times.push((
                    format!("instance {} launched", i.id),
                    i.launched_at.expect("launched"),
                ));
            }
        }
        for v in super::deploys_for_app("poly") {
            times.push((
                format!("version {} created", v.label),
                v.created.expect("created"),
            ));
        }
        for ev in super::events() {
            times.push((format!("event {:?}", ev.message), ev.at.expect("at")));
        }
        assert!(
            times.iter().any(|(what, _)| what.starts_with("instance ")),
            "the demo fleet has instances"
        );
        for (what, at) in &times {
            assert!(
                at < &now,
                "{what} at {at} is not before the fixture's now {now}"
            );
        }
    }

    /// The anchor is a bare epoch second, so the date it stands for is
    /// pinned here rather than trusted to the comment beside it.
    #[test]
    fn the_fixture_anchor_is_the_documented_instant() {
        assert_eq!(
            crate::util::rfc3339(super::fixture_now()),
            "2026-05-24T14:30:00+00:00"
        );
    }

    use super::*;

    /// `:why` in demo tells each colour's story whole: status, colour,
    /// causes, when EB refreshed it, and the request mix where there is
    /// traffic. An env the fixture lacks errors as live would.
    #[test]
    fn each_demo_colour_has_its_whole_health_rollup() {
        let red = env_health_for("poly-staging-api").expect("red");
        assert_eq!(
            (red.health_status.as_str(), red.color.as_str()),
            ("Severe", "Red")
        );
        assert!(red.causes.iter().any(|c| c.contains("5xx")), "{red:?}");
        assert!(red.refreshed_at.is_some() && red.requests_per_sec.is_some());
        assert_eq!(red.pct_5xx, Some(38));

        let yellow = env_health_for("poly-batch").expect("yellow");
        assert_eq!(
            (yellow.health_status.as_str(), yellow.color.as_str()),
            ("Warning", "Yellow")
        );
        assert_eq!(yellow.causes.len(), 1, "{yellow:?}");
        assert!(yellow.refreshed_at.is_some());
        assert!(
            yellow.requests_per_sec.is_none(),
            "a worker serves no requests"
        );

        let green = env_health_for("poly-prod-api").expect("green");
        assert_eq!(
            (green.health_status.as_str(), green.color.as_str()),
            ("Ok", "Green")
        );
        assert!(green.causes.is_empty());
        assert!(green.refreshed_at.is_some());
        assert_eq!(green.requests_per_sec, Some(42.0));
        assert_eq!(green.pct_2xx, Some(99));

        let grey = env_health_for("poly-dev-api").expect("grey");
        assert_eq!(
            (grey.health_status.as_str(), grey.color.as_str()),
            ("Unknown", "Grey")
        );
        assert!(grey.causes.is_empty() && grey.requests_per_sec.is_none());

        assert!(env_health_for("no-such-env").is_err());
    }

    #[test]
    fn fixture_contains_one_of_every_health_tier() {
        let envs = envs();
        let healths: std::collections::BTreeSet<&str> =
            envs.iter().map(|e| e.health.as_str()).collect();
        // The four headline tiers a VHS demo wants to show off.
        assert!(healths.contains("Green"), "missing Green");
        assert!(healths.contains("Yellow"), "missing Yellow");
        assert!(healths.contains("Red"), "missing Red");
        // Grey = EB's "health unknown" tier; the `ironwood` egg + the
        // dev env both ride on it, and the table needs the tint shown.
        assert!(healths.contains("Grey"), "missing Grey");
        // Updating is a status, not a health — make sure at least
        // one env is in Updating so that tint also renders.
        assert!(
            envs.iter().any(|e| e.status == "Updating"),
            "no Updating env"
        );
    }

    #[test]
    fn fixture_has_ironwood_health_unknown_easter_egg() {
        // The PROJECT IRONWOOD egg: one env named `ironwood` in Grey
        // (health-unknown), running a build the deploy history has no
        // record of, and absent from the cost / instance-count maps so
        // both columns render the muted `—` ("EB knows nothing").
        let env = envs()
            .into_iter()
            .find(|e| e.name == "ironwood")
            .expect("ironwood env should be present");
        assert_eq!(env.health, "Grey", "ironwood should be health-unknown");
        assert_eq!(env.version_label, "build-1420", "ironwood build drifted");
        // Its platform must differ from the Node.js fleet — that's part
        // of the "nobody deployed this" tell. Assert it's a distinct
        // family (Go) and not the shared Node.js stack.
        let fleet = envs();
        let fleet_platforms: std::collections::BTreeSet<&str> = fleet
            .iter()
            .filter(|e| e.name != "ironwood")
            .map(|e| e.platform.as_str())
            .collect();
        assert!(
            !fleet_platforms.contains(env.platform.as_str()),
            "ironwood must not share the fleet's platform"
        );
        assert!(
            env.platform.to_ascii_lowercase().contains("go "),
            "ironwood platform should be the Go relay stack, got {:?}",
            env.platform
        );
        // The build it runs must NOT appear in the app's deploy
        // history — that's the "where did this come from?" tell.
        assert!(
            !deploys_for_app("poly")
                .iter()
                .any(|d| d.label == "build-1420"),
            "build-1420 must stay out of the deploy history"
        );
        // Absent from both maps → muted `—` in INST and COST.
        assert!(
            !instance_counts().contains_key("ironwood"),
            "ironwood must have no instance counts"
        );
        assert!(
            !costs().contains_key("ironwood"),
            "ironwood must have no cost figure"
        );
    }

    #[test]
    fn canned_ssm_session_carries_the_ironwood_tell() {
        // The session doubles as the egg: canon host, the loopback
        // login, and the 1977 "Wow! signal" timestamp — all verbatim
        // from `~/git/web/docs/ironwood.md` §4. Keep them in sync.
        let s = canned_ssm_session("i-0abc123def456789a");
        assert!(s.contains("edge-lhr-03"), "missing canon host");
        assert!(s.contains("127.0.0.1"), "missing loopback login");
        assert!(s.contains("ironwood"), "missing ironwood session");
        assert!(s.contains("1977-08-15 22:16"), "missing Wow!-signal stamp");
        // The real triage line stays the headline.
        assert!(s.contains("health Yellow → Red"), "lost the triage story");
    }

    #[test]
    fn fixture_dlq_env_has_messages() {
        // The `:why` Worker section's DLQ peek is one of the
        // demo's headline moments. The fixture must keep it non-empty.
        let dlqs = worker_dlq_depths();
        assert!(
            dlqs.get("poly-batch").copied().unwrap_or(0) > 0,
            "poly-batch DLQ should be non-empty"
        );
    }

    #[test]
    fn fixture_red_env_has_an_alarm_and_a_health_event() {
        // Demo flow: operator presses `!` on poly-staging-api,
        // sees both an ERROR-level health event and an ALARM. Both
        // need to be present for the overlay not to look thin.
        assert!(events()
            .iter()
            .any(|e| e.env == "poly-staging-api" && e.severity == "ERROR"));
        assert!(alarms()
            .iter()
            .any(|a| a.name.starts_with("poly-staging-api") && a.state == "ALARM"));
    }

    #[test]
    fn fixture_cost_buckets_span_green_muted_red() {
        // `:cost on` colours by bucket — the demo's COST column should
        // show all three so a single screenshot covers each tier.
        let c = costs();
        assert!(c.values().any(|v| *v < 50.0), "missing green-bucket cost");
        assert!(
            c.values().any(|v| *v >= 50.0 && *v < 500.0),
            "missing muted-bucket cost"
        );
        assert!(c.values().any(|v| *v >= 500.0), "missing red-bucket cost");
    }
}
