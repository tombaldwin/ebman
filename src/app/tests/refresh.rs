//! The refresh cycle and everything spawned off it: generation
//! guards, staleness, tails, watchdogs, rollouts, deploys, the undo
//! window and the pending queue.
//!
//! Split out of the 9,515-line `app/tests.rs`. Bodies moved
//! unchanged apart from one rewrite: `super::` meant `crate::app` in
//! the flat file and would mean `crate::app::tests` here, so every
//! explicit `super::` path was re-anchored (rustfmt reflowed some
//! lines as a result, since the new path is longer).

use super::super::*;
#[allow(unused_imports)]
use super::support::*;

#[test]
fn loading_linger_target_none_when_no_load() {
    let now = Instant::now();
    assert!(compute_loading_linger_target(
        None,
        Duration::from_millis(300),
        Duration::from_millis(500),
        now,
    )
    .is_none());
}

#[test]
fn loading_linger_target_none_when_under_threshold() {
    let now = Instant::now();
    // Load started 100 ms ago — threshold (300 ms) not crossed.
    let started = now - Duration::from_millis(100);
    assert!(compute_loading_linger_target(
        Some(started),
        Duration::from_millis(300),
        Duration::from_millis(500),
        now,
    )
    .is_none());
}

#[test]
fn loading_linger_target_arms_past_threshold() {
    let now = Instant::now();
    let started = now - Duration::from_millis(400);
    let until = compute_loading_linger_target(
        Some(started),
        Duration::from_millis(300),
        Duration::from_millis(500),
        now,
    )
    .expect("should arm linger past threshold");
    // Linger should extend ~500 ms past `now`. Allow a tiny slop so the
    // assertion isn't sensitive to test runner clock granularity.
    let target_delta = until.duration_since(now);
    assert!(
        target_delta >= Duration::from_millis(495) && target_delta <= Duration::from_millis(505),
        "linger target should be ~500ms in the future, got {target_delta:?}"
    );
}

#[test]
fn render_env_resources_tree_renders_queue_urls_inline() {
    let mut res = empty_resources();
    res.queues = vec![
        crate::aws::EnvResourceQueue {
            name: "WorkerQueue".into(),
            url: "https://sqs.eu-west-2.amazonaws.com/123/main".into(),
        },
        crate::aws::EnvResourceQueue {
            name: "WorkerDeadLetterQueue".into(),
            url: "https://sqs.eu-west-2.amazonaws.com/123/dlq".into(),
        },
    ];
    let body = crate::app::render_env_resources_tree(&res, "worker-prod", "Worker");
    assert!(body.contains("├─ WorkerQueue"));
    assert!(body.contains("https://sqs.eu-west-2.amazonaws.com/123/main"));
    assert!(body.contains("└─ WorkerDeadLetterQueue"));
    assert!(body.contains("https://sqs.eu-west-2.amazonaws.com/123/dlq"));
}

#[test]
fn throttle_backoff_grows_then_caps() {
    let base = Duration::from_secs(15);
    let b0 = throttle_backoff(base, 0);
    let b1 = throttle_backoff(base, 1);
    let b2 = throttle_backoff(base, 2);
    // First throttle: 2x base (30 s); second: 4x; third: 8x.
    assert_eq!(b0, Duration::from_secs(30));
    assert_eq!(b1, Duration::from_secs(60));
    assert_eq!(b2, Duration::from_secs(120));
    // Way past the cap stays at the cap.
    let bn = throttle_backoff(base, 30);
    assert_eq!(bn, Duration::from_secs(300));
}

#[test]
fn throttle_backoff_handles_overflow_safely() {
    // Pathologically large base must not panic — saturating_mul keeps us safe.
    let base = Duration::MAX;
    let b = throttle_backoff(base, 5);
    assert_eq!(b, Duration::from_secs(300));
}

#[test]
fn format_app_versions_marks_deployed_and_shows_total_when_truncated() {
    use crate::aws::AppVersion;
    let mk = |label: &str, desc: &str| AppVersion {
        label: label.into(),
        description: desc.into(),
        created: None,
    };
    let versions: Vec<AppVersion> = (1..=30)
        .map(|i| {
            mk(
                &format!("build-{i}"),
                &format!("Application version created from https://example.com/build/{i}"),
            )
        })
        .rev()
        .collect();
    // build-5 is outside the top 20 (which is build-30 down to build-11
    // after the rev). Lets us check the truncation banner without the
    // deployed marker showing up.
    let out = crate::app::format_app_versions(&versions, Some("build-5"), 20, false);
    assert!(out.contains("showing 20 of 30"));
    assert!(!out.contains("◀ deployed"));
    // Description prefix stripped.
    assert!(out.contains("https://example.com/build/"));
    assert!(!out.contains("Application version created from "));
}

#[test]
fn format_app_versions_marks_deployed_when_present() {
    use crate::aws::AppVersion;
    let versions = vec![
        AppVersion {
            label: "build-3".into(),
            description: String::new(),
            created: None,
        },
        AppVersion {
            label: "build-2".into(),
            description: String::new(),
            created: None,
        },
    ];
    let out = crate::app::format_app_versions(&versions, Some("build-2"), 20, false);
    assert!(out.contains("◀ deployed"));
    // No truncation banner when total <= limit.
    assert!(!out.contains("showing "));
}

#[test]
fn format_deploy_preview_happy_path() {
    use crate::aws::AppVersion;
    let now = jiff::Timestamp::now();
    let versions = vec![
        AppVersion {
            label: "build-142".into(),
            description: "fix: idempotent retries".into(),
            created: Some(now - jiff::SignedDuration::from_hours(2)),
        },
        AppVersion {
            label: "build-141".into(),
            description: "feat: /metrics endpoint".into(),
            created: Some(now - jiff::SignedDuration::from_hours(24)),
        },
    ];
    let body = crate::app::format_deploy_preview("poly-prod", "build-141", "build-142", &versions);
    assert!(body.contains("env:        poly-prod"));
    assert!(body.contains("current:    build-141"));
    assert!(body.contains("candidate:  build-142"));
    assert!(body.contains("fix: idempotent retries"));
    // Newer candidate → no rollback warning.
    assert!(!body.contains("rollback"));
}

#[test]
fn format_deploy_preview_rollback_warning_fires_when_older() {
    use crate::aws::AppVersion;
    let now = jiff::Timestamp::now();
    let versions = vec![
        AppVersion {
            label: "build-old".into(),
            description: String::new(),
            created: Some(now - jiff::SignedDuration::from_hours(24 * 7)),
        },
        AppVersion {
            label: "build-new".into(),
            description: String::new(),
            created: Some(now - jiff::SignedDuration::from_hours(1)),
        },
    ];
    // Deploying the OLDER version on top of the NEWER one → rollback.
    let body = crate::app::format_deploy_preview("poly-prod", "build-new", "build-old", &versions);
    assert!(
        body.contains("rollback"),
        "expected rollback warning, got: {body}"
    );
}

#[test]
fn format_deploy_preview_unknown_label_calls_out_the_gap() {
    use crate::aws::AppVersion;
    let versions = vec![AppVersion {
        label: "build-141".into(),
        description: String::new(),
        created: Some(jiff::Timestamp::now()),
    }];
    let body = crate::app::format_deploy_preview(
        "poly-prod",
        "build-141",
        "build-DOES-NOT-EXIST",
        &versions,
    );
    assert!(body.contains("not found"));
    assert!(body.contains("build-DOES-NOT-EXIST"));
}

#[test]
fn previous_version_label_finds_prior_deploy() {
    let ev = |vl: Option<&str>| crate::aws::Event {
        at: None,
        env: "e".into(),
        application: "a".into(),
        message: "Environment update completed successfully.".into(),
        severity: "INFO".into(),
        version_label: vl.map(String::from),
    };
    // Newest-first: current build-3, an untagged event, then the
    // older deploys. The first label ≠ current is the rollback target.
    let events = vec![
        ev(Some("build-3")),
        ev(None),
        ev(Some("build-3")),
        ev(Some("build-2")),
        ev(Some("build-1")),
    ];
    assert_eq!(
        crate::app::previous_version_label(&events, "build-3"),
        Some("build-2".into())
    );
    // Only the current version (+ untagged) appears → None.
    let only_current = vec![ev(Some("build-3")), ev(None), ev(Some("build-3"))];
    assert_eq!(
        crate::app::previous_version_label(&only_current, "build-3"),
        None
    );
    // No version labels at all → None.
    assert_eq!(
        crate::app::previous_version_label(&[ev(None), ev(None)], "build-3"),
        None
    );
    // Empty event list → None.
    assert_eq!(crate::app::previous_version_label(&[], "build-3"), None);
    // Empty-string labels are skipped.
    assert_eq!(
        crate::app::previous_version_label(&[ev(Some("")), ev(Some("build-1"))], "build-3"),
        Some("build-1".into())
    );
}

/// A failed deploy's events carry the version that failed while the env
/// stays on the old one: rolling back must step over it to the last
/// version that deployed, never onto the broken build.
#[test]
fn a_rollback_never_targets_a_version_that_failed_to_deploy() {
    let ev = |msg: &str, vl: &str| crate::aws::Event {
        at: None,
        env: "e".into(),
        application: "a".into(),
        message: msg.into(),
        severity: "INFO".into(),
        version_label: Some(vl.into()),
    };
    // Newest-first: build-3 failed and the env is back on build-2.
    let events = vec![
        ev("Failed to deploy application.", "build-3"),
        ev("Environment update completed unsuccessfully.", "build-3"),
        ev(
            "Updating environment api's configuration settings.",
            "build-3",
        ),
        ev(
            "New application version was deployed to running EC2 instances.",
            "build-2",
        ),
        ev("Deployment completed successfully.", "build-1"),
    ];
    assert_eq!(
        crate::app::previous_version_label(&events, "build-2"),
        Some("build-1".into())
    );
    assert_eq!(
        crate::app::previous_version_label(&events[..4], "build-2"),
        None,
        "no earlier success in the window: refuse rather than guess"
    );
    // A rolling deploy's own success line counts too.
    let rolling = vec![
        ev("Failed to deploy application.", "build-3"),
        ev(
            "New application version was deployed to running EC2 instances.",
            "build-1",
        ),
    ];
    assert_eq!(
        crate::app::previous_version_label(&rolling, "build-2"),
        Some("build-1".into())
    );
}

#[test]
fn is_config_event_keeps_deploys_and_config_changes() {
    assert!(crate::app::is_config_event(
        "Updating environment poly-prod to use version label 'build-9'."
    ));
    assert!(crate::app::is_config_event(
        "Deploying new version to instance(s)."
    ));
    assert!(crate::app::is_config_event(
        "Updating environment poly-prod's configuration settings."
    ));
    // Routine health / lifecycle noise is filtered out.
    assert!(!crate::app::is_config_event(
        "Environment health transitioned from Ok to Severe."
    ));
    assert!(!crate::app::is_config_event(
        "Added instance 'i-abc' to environment."
    ));
}

#[test]
fn format_lineage_shows_gap_and_span_between_deploys() {
    // Δ-since-previous and `took` lines appear when timestamps
    // allow the maths. Empty event window → stub body so the
    // operator isn't left wondering whether the fetch failed.
    let ts = |h, mi| {
        jiff::civil::datetime(2026, 5, 24, h, mi, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
    };
    let mk = |t, vl: &str| crate::aws::Event {
        at: Some(t),
        env: "e".into(),
        application: "a".into(),
        message: "deploy event".into(),
        severity: "INFO".into(),
        version_label: Some(vl.into()),
    };
    // Empty input → stub.
    assert!(crate::app::format_lineage("prod", &[]).contains("No deploys"));
    // Two deploys: build-9 12:00→12:05 (took 5m), build-8 at 10:00
    // (gap of 2h since previous from build-9's POV).
    let evs = vec![
        mk(ts(12, 5), "build-9"),
        mk(ts(12, 0), "build-9"),
        mk(ts(10, 0), "build-8"),
    ];
    let body = crate::app::format_lineage("prod", &evs);
    // Both labels appear, newest first.
    let p9 = body.find("build-9").expect("build-9 row");
    let p8 = body.find("build-8").expect("build-8 row");
    assert!(p9 < p8, "build-9 should come before build-8 (newest first)");
    // Span row visible for build-9 (5min).
    assert!(
        body.contains("took"),
        "expected `took` span line, got:\n{body}"
    );
    // Δ-since-previous visible for build-9 → 2h gap.
    assert!(
        body.contains("Δ"),
        "expected `Δ since previous` line, got:\n{body}"
    );
}

#[test]
fn classify_update_kind_deploy_extracts_label() {
    let evs = vec![make_event(
        "Updating environment poly-prod to use version label 'build-142'.",
    )];
    match crate::app::classify_update_kind(&evs) {
        crate::app::UpdateKind::Deploy { version_label } => {
            assert_eq!(version_label.as_deref(), Some("build-142"));
        }
        other => panic!("expected Deploy, got {other:?}"),
    }
}

#[test]
fn classify_update_kind_deploy_without_label_still_classifies() {
    let evs = vec![make_event("Deploying new version to instance i-abc123.")];
    match crate::app::classify_update_kind(&evs) {
        crate::app::UpdateKind::Deploy { version_label } => {
            // Label can't be extracted from this message shape — that's
            // fine, it's still a Deploy.
            assert!(version_label.is_none());
        }
        other => panic!("expected Deploy, got {other:?}"),
    }
}

#[tokio::test]
async fn ssh_with_instance_id_arg_queues_pending_shell_target() {
    // `:ssh i-abc` is the direct path: just stages the target and
    // lets the main-loop tick pick it up. No picker, no fetch.
    let mut app = test_app();
    app.execute_command("ssh i-0abc1234567890def");
    assert_eq!(
        app.pending_shell_target
            .as_ref()
            .map(|t| t.instance_id.as_str()),
        Some("i-0abc1234567890def")
    );
    assert!(
        app.error_message.is_none(),
        "unexpected: {:?}",
        app.error_message
    );
    assert!(
        app.mode == Mode::Normal,
        "ssh-with-arg should not change mode"
    );
}

#[test]
fn deploy_snapshot_round_trips_through_persisted_form() {
    // Capture → serialize → parse must produce a snapshot equal
    // (to the nanosecond) to the original. The pipe separator
    // doesn't collide with any legal version-label character.
    let original = DeploySnapshot {
        previous_version_label: "build-825".into(),
        taken_at: jiff::civil::datetime(2026, 5, 25, 14, 30, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp(),
    };
    let raw = original.to_persisted();
    assert_eq!(raw, "build-825|2026-05-25T14:30:00+00:00");
    let parsed = DeploySnapshot::parse_persisted(&raw).expect("parses");
    // No env name to compare: the value doesn't carry one. It is the TOML
    // key — `deploy_snapshot.<env> = "..."` — which is what keeps a
    // hand-read state.toml line labelled. Pinned in
    // `state::tests::a_persisted_deploy_snapshot_line_names_its_env`.
    assert_eq!(
        parsed.previous_version_label,
        original.previous_version_label
    );
    assert_eq!(parsed.taken_at, original.taken_at);
}

#[test]
fn deploy_snapshot_parse_persisted_rejects_garbage() {
    // No pipe, missing timestamp, malformed RFC3339 — all return
    // None so the App-init loop silently drops bad lines rather
    // than aborting startup.
    assert!(DeploySnapshot::parse_persisted("nopipe").is_none());
    assert!(DeploySnapshot::parse_persisted("|2026-05-25T14:30:00Z").is_none());
    assert!(DeploySnapshot::parse_persisted("label|not-a-timestamp").is_none());
    assert!(DeploySnapshot::parse_persisted("label|").is_none());
}

#[tokio::test]
async fn rebuild_clears_armed_watchdogs_and_snapshots() {
    // Operator arms an auto-rollback in account=A region=us-east-1
    // then switches to account=B / different region. The deadline
    // tokio task survives (no JoinHandle for cancellation), but
    // its late `AutoRollbackCheck` must not act on a same-named
    // env in the new context — apply_rebuild clears both the
    // armed_watchdogs slot AND the deploy_snapshot so a stale
    // deadline message can't trigger a spurious rollback in the
    // wrong account/region.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.armed_watchdogs.insert(
        home_key("prod"),
        ArmedWatchdog {
            env_name: "prod".into(),
            target_label: "build-old".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    app.deploy_snapshots.insert(
        home_key("prod"),
        DeploySnapshot {
            previous_version_label: "build-old".into(),
            taken_at: now,
        },
    );
    // Simulate a context switch — apply_rebuild Ok-path drops
    // context-scoped state including armed_watchdogs +
    // deploy_snapshots. Use a stub client so the call doesn't
    // need real AWS.
    let _cache_guard = crate::aws::CACHE_TEST_LOCK.lock().await;
    app.apply_rebuild(
        app.rebuild_epoch,
        Ok(Box::new(crate::aws::AwsClient::stub())),
    );
    assert!(
        app.armed_watchdogs.is_empty(),
        "context switch should drop armed watchdogs"
    );
    assert!(
        app.deploy_snapshots.is_empty(),
        "context switch should drop deploy snapshots"
    );
}

#[tokio::test]
async fn rollback_to_label_with_auto_rollback_threads_secs_through() {
    // `:rollback --to LABEL --auto-rollback 5m` composes:
    // confirm modal carries both the label AND the watchdog
    // duration, so the operator can roll back AND arm a
    // roll-forward in one dispatch.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Red")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("rollback --to build-820 --auto-rollback 5m");
    match &app.action_flow {
        Some(ActionFlow::Confirm(modal)) => {
            assert_eq!(modal.params.deploy_version.as_deref(), Some("build-820"));
            assert_eq!(modal.params.auto_rollback_secs, Some(300));
        }
        _ => panic!("expected confirm modal open"),
    }
}

#[tokio::test]
async fn rollback_to_same_label_as_deployed_refuses() {
    // Typo / stale arg — operator passed the version already
    // running. Surface a clear error rather than dispatching a
    // no-op deploy.
    let mut app = test_app();
    let mut env = mk_env("prod", "shop", "Web", "Red");
    env.version_label = "build-822".into();
    app.environments = vec![env];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("rollback --to build-822");
    let err = app.error_message.as_deref().unwrap_or("");
    assert!(
        err.contains("already the deployed version"),
        "expected idempotent guard, got: {err}"
    );
    assert!(app.action_flow.is_none(), "no confirm modal on no-op");
}

#[tokio::test]
async fn rollback_auto_rollback_without_snapshot_errors_clearly() {
    // Operator asked for a watchdog but there's no snapshot to
    // arm against and they didn't pass --to. The event-scan
    // fallback path doesn't currently thread auto_rollback_secs,
    // so surface a hint pointing at `--to LABEL` rather than
    // silently dropping the flag.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Red")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    // deploy_snapshots intentionally empty.
    app.execute_command("rollback --auto-rollback 5m");
    let err = app.error_message.as_deref().unwrap_or("");
    assert!(
        err.contains("needs an in-memory snapshot") && err.contains("--to LABEL"),
        "expected refusal + hint, got: {err}"
    );
}

#[tokio::test]
async fn deploy_wait_for_green_rejects_malformed_duration() {
    // Same friendly-error pattern as `--auto-rollback`. `forever`
    // isn't parseable, so refuse rather than silently dropping
    // the flag.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("deploy build-900 --wait-for-green forever");
    let err = app.error_message.as_deref().unwrap_or("");
    assert!(
        err.contains("--wait-for-green") && err.contains("duration"),
        "expected parse refusal, got: {err}"
    );
    assert!(
        app.action_flow.is_none(),
        "no modal should open on malformed duration"
    );
}

#[tokio::test]
async fn deploy_with_both_flags_threads_both_through() {
    // Operator wants both: "watch for Green, and roll back if it
    // doesn't land". Modal carries both fields independently;
    // spawn_action registers in both maps.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("deploy build-900 --auto-rollback 10m --wait-for-green 5m");
    match &app.action_flow {
        Some(ActionFlow::Confirm(modal)) => {
            assert_eq!(modal.params.deploy_version.as_deref(), Some("build-900"));
            assert_eq!(modal.params.auto_rollback_secs, Some(600));
            assert_eq!(modal.params.wait_for_green_secs, Some(300));
        }
        _ => panic!("expected confirm modal open"),
    }
}

#[tokio::test]
async fn apply_refresh_keeps_watching_when_status_is_updating_even_if_health_is_green() {
    // Regression: EB leaves health=Green briefly while status
    // flips to Updating right after UpdateEnvironment. The
    // watcher must NOT report success during that window —
    // otherwise the operator gets a false "✓ deploy reached
    // Green" pin before the deploy has actually started.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.watching_deploys.insert(
        home_key("prod"),
        WatchingDeploy {
            env_name: "prod".into(),
            target_label: "build-900".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    let mut env = mk_env("prod", "shop", "Web", "Green");
    env.status = "Updating".into();
    app.apply_refresh(app.fanout_epoch, Ok(vec![env]), Vec::new());
    assert!(
        app.watching_deploys.contains_key(&home_key("prod")),
        "Updating+Green is mid-deploy — watcher must remain armed"
    );
    let pinned = app.status_message.as_deref().unwrap_or("");
    assert!(
        !pinned.contains("reached Green"),
        "must not pin success during Updating, got: {pinned:?}"
    );
}

#[tokio::test]
async fn apply_refresh_keeps_armed_watchdog_when_status_is_updating_even_if_health_is_green() {
    // Same regression for the auto-rollback watchdog: a brief
    // Updating+Green window must not disarm the watchdog —
    // otherwise the rollback safety net evaporates before the
    // deploy has actually rolled.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.deploy_snapshots.insert(
        home_key("prod"),
        DeploySnapshot {
            previous_version_label: "build-820".into(),
            taken_at: now,
        },
    );
    app.armed_watchdogs.insert(
        home_key("prod"),
        ArmedWatchdog {
            env_name: "prod".into(),
            target_label: "build-820".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    let mut env = mk_env("prod", "shop", "Web", "Green");
    env.status = "Updating".into();
    app.apply_refresh(app.fanout_epoch, Ok(vec![env]), Vec::new());
    assert!(
        app.armed_watchdogs.contains_key(&home_key("prod")),
        "Updating+Green is mid-deploy — watchdog must remain armed"
    );
}

#[test]
fn deploy_settled_green_requires_both_status_ready_and_health_green_or_ok() {
    assert!(crate::app::deploy_settled_green("Ready", "Green"));
    assert!(crate::app::deploy_settled_green("Ready", "Ok"));
    assert!(crate::app::deploy_settled_green("ready", "green")); // case-insensitive
    assert!(crate::app::deploy_settled_green("READY", "OK"));
    // Status mismatch — false even if health is Green.
    assert!(!crate::app::deploy_settled_green("Updating", "Green"));
    assert!(!crate::app::deploy_settled_green("Launching", "Ok"));
    assert!(!crate::app::deploy_settled_green("Terminating", "Green"));
    // Health mismatch — false even if status is Ready.
    assert!(!crate::app::deploy_settled_green("Ready", "Red"));
    assert!(!crate::app::deploy_settled_green("Ready", "Yellow"));
    assert!(!crate::app::deploy_settled_green("Ready", "Severe"));
    // Both wrong.
    assert!(!crate::app::deploy_settled_green("", ""));
}

#[test]
fn build_undo_entry_set_with_prior_value_reverses_to_set() {
    // Original write: set EC2KeyName=foo. Prior value: bar.
    // Reverse: set EC2KeyName=bar.
    let pre = vec![(
        "aws:autoscaling:launchconfiguration".into(),
        "EC2KeyName".into(),
        "bar".into(),
    )];
    let to_set = vec![(
        "aws:autoscaling:launchconfiguration".into(),
        "EC2KeyName".into(),
        "foo".into(),
    )];
    let entry = crate::app::build_undo_entry(&home_key("prod"), "keypair foo", &to_set, &[], &pre);
    assert_eq!(entry.to_set.len(), 1);
    assert_eq!(entry.to_set[0].2, "bar");
    assert!(entry.to_remove.is_empty());
    assert_eq!(entry.env, home_key("prod"));
    assert_eq!(entry.original_summary, "keypair foo");
}

#[test]
fn build_undo_entry_set_with_no_prior_value_reverses_to_remove() {
    // Original write: set a key that was previously unset.
    // Reverse: remove the key (don't leave it as "" — that's a
    // different EB state from "unset").
    let pre: Vec<(String, String, String)> = vec![];
    let to_set = vec![(
        "aws:elasticbeanstalk:application".into(),
        "Application Healthcheck URL".into(),
        "/healthz".into(),
    )];
    let entry = crate::app::build_undo_entry(
        &home_key("prod"),
        "health-check-url /healthz",
        &to_set,
        &[],
        &pre,
    );
    assert!(entry.to_set.is_empty());
    assert_eq!(entry.to_remove.len(), 1);
    assert_eq!(entry.to_remove[0].1, "Application Healthcheck URL");
}

#[test]
fn build_undo_entry_empty_string_prior_treated_as_unset() {
    // EB doesn't distinguish "unset" from "set-to-empty"; we
    // treat empty-string-prior as unset and reverse via remove.
    let pre = vec![(
        "aws:autoscaling:launchconfiguration".into(),
        "EC2KeyName".into(),
        String::new(),
    )];
    let to_set = vec![(
        "aws:autoscaling:launchconfiguration".into(),
        "EC2KeyName".into(),
        "foo".into(),
    )];
    let entry = crate::app::build_undo_entry(&home_key("prod"), "keypair foo", &to_set, &[], &pre);
    assert!(entry.to_set.is_empty());
    assert_eq!(entry.to_remove.len(), 1);
}

#[test]
fn build_undo_entry_remove_with_prior_value_reverses_to_set() {
    // Original write: remove a key that had a value. Reverse:
    // restore the value via to_set.
    let pre = vec![(
        "aws:autoscaling:launchconfiguration".into(),
        "EC2KeyName".into(),
        "bar".into(),
    )];
    let to_remove = vec![(
        "aws:autoscaling:launchconfiguration".into(),
        "EC2KeyName".into(),
    )];
    let entry =
        crate::app::build_undo_entry(&home_key("prod"), "clear keypair", &[], &to_remove, &pre);
    assert_eq!(entry.to_set.len(), 1);
    assert_eq!(entry.to_set[0].2, "bar");
    assert!(entry.to_remove.is_empty());
}

#[test]
fn build_undo_entry_remove_with_no_prior_value_is_a_noop_reverse() {
    // Original: remove a key that was already absent. Reverse:
    // nothing (both sides empty).
    let entry = crate::app::build_undo_entry(
        &home_key("prod"),
        "clear keypair",
        &[],
        &[(
            "aws:autoscaling:launchconfiguration".into(),
            "EC2KeyName".into(),
        )],
        &[],
    );
    assert!(entry.to_set.is_empty());
    assert!(entry.to_remove.is_empty());
}

#[tokio::test]
async fn handle_undo_captured_pushes_into_history_with_cap() {
    // Pushing UNDO_HISTORY_CAP + 2 entries leaves CAP-many in
    // the deque, with the OLDEST entries evicted from the
    // front. Confirms the ring-buffer eviction logic.
    let mut app = test_app();
    for i in 0..(crate::app::UNDO_HISTORY_CAP + 2) {
        let entry = crate::app::UndoEntry {
            env: home_key("prod"),
            to_set: vec![("ns".into(), format!("k{i}"), "v".into())],
            to_remove: vec![],
            original_summary: format!("write #{i}"),
            captured_at: jiff::Timestamp::now(),
        };
        app.handle_msg(AppMsg::UndoCaptured {
            gen: app.generation,
            entry,
        });
    }
    assert_eq!(app.undo_history.len(), crate::app::UNDO_HISTORY_CAP);
    // The two oldest (#0, #1) should have been evicted; #2
    // becomes the front-most surviving entry.
    assert_eq!(
        app.undo_history.front().unwrap().original_summary,
        "write #2"
    );
    // Back of the deque is the most-recent push.
    assert_eq!(
        app.undo_history.back().unwrap().original_summary,
        format!("write #{}", crate::app::UNDO_HISTORY_CAP + 1)
    );
}

// ── :incident ───────────────────────────────────────────────────

#[test]
fn incident_args_parse_start_end_and_reject_garbage() {
    use crate::app::cmd_misc::{parse_incident_args, IncidentCmd};
    // Quoted headline arrives as whitespace-split quote-carrying
    // tokens (execute_command has no shell tokenizer).
    assert_eq!(
        parse_incident_args(&["START", "\"checkout", "5xx", "spike\""]),
        Ok(IncidentCmd::Start("checkout 5xx spike".into()))
    );
    assert_eq!(
        parse_incident_args(&["start", "bare", "headline"]),
        Ok(IncidentCmd::Start("bare headline".into()))
    );
    assert_eq!(
        parse_incident_args(&["START"]),
        Ok(IncidentCmd::Start(String::new()))
    );
    assert_eq!(parse_incident_args(&["END"]), Ok(IncidentCmd::End));
    assert_eq!(parse_incident_args(&["end"]), Ok(IncidentCmd::End));
    assert!(parse_incident_args(&[]).is_err());
    assert!(parse_incident_args(&["END", "extra"]).is_err());
    assert!(parse_incident_args(&["pause"]).is_err());
}

#[tokio::test]
async fn incident_restart_updates_headline_but_keeps_start_time() {
    let mut app = test_app();
    app.execute_command("incident START first");
    let t0 = app.incident.as_ref().unwrap().started_at;
    app.execute_command("incident START \"first, refined\"");
    let incident = app.incident.as_ref().unwrap();
    assert_eq!(incident.headline, "first, refined");
    assert_eq!(
        incident.started_at, t0,
        "headline update must not reset the incident clock"
    );
}

#[tokio::test]
async fn incident_end_without_active_incident_errors() {
    let mut app = test_app();
    app.execute_command("incident END");
    assert!(app.incident.is_none());
    let err = app.error_message.clone().unwrap_or_default();
    assert!(err.contains("no active incident"), "got: {err}");
}

#[tokio::test]
async fn incident_banner_renders_red_in_header() {
    let mut app = test_app();
    app.execute_command("incident START \"db failover\"");
    let theme = app.theme.clone();
    let buf = render_buf(&mut app, 120, 30);
    let row = find_row(&buf, "INCIDENT").expect("banner pill rendered");
    assert!(
        row_has_fg(&buf, row, theme.contrast_text(theme.health_red)),
        "banner text uses contrast fg over the red pill bg"
    );
    let text = render(&mut app, 120, 30);
    assert!(text.contains("db failover"), "headline visible in header");
}

#[tokio::test]
async fn apply_refresh_drains_watching_deploy_on_green() {
    // Watcher armed; next apply_refresh sees Green → drain +
    // pinned success. Operator sees "✓ deploy reached Green: prod"
    // without having to stare at the table.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.watching_deploys.insert(
        home_key("prod"),
        WatchingDeploy {
            env_name: "prod".into(),
            target_label: "build-900".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("prod", "shop", "Web", "Green")]),
        Vec::new(),
    );
    assert!(
        app.watching_deploys.is_empty(),
        "Green should drain the watcher"
    );
    // The pin flag survives only one refresh tick — by the time
    // apply_refresh returns, the message stays in the slot but the
    // pinned flag has been reset. We assert on the message itself.
    let pinned = app.status_message.as_deref().unwrap_or("");
    assert!(
        pinned.contains("reached Green") && pinned.contains("prod"),
        "expected pinned success status, got: {pinned:?}"
    );
}

#[tokio::test]
async fn apply_refresh_drains_watching_deploy_on_timeout() {
    // Watcher armed with a deadline already in the past; next
    // apply_refresh with the env still non-Green → drain + pinned
    // timeout error. The error pin survives the auto-clear at the
    // bottom of apply_refresh.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.watching_deploys.insert(
        home_key("prod"),
        WatchingDeploy {
            env_name: "prod".into(),
            target_label: "build-900".into(),
            armed_at: now - jiff::SignedDuration::from_secs(600),
            deadline_at: now - jiff::SignedDuration::from_secs(60),
        },
    );
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("prod", "shop", "Web", "Red")]),
        Vec::new(),
    );
    assert!(
        app.watching_deploys.is_empty(),
        "expired watcher should drain on timeout"
    );
    let pinned = app.error_message.as_deref().unwrap_or("");
    assert!(
        pinned.contains("did not reach Green") && pinned.contains("prod"),
        "expected pinned timeout error, got: {pinned:?}"
    );
}

#[tokio::test]
async fn rebuild_clears_watching_deploys() {
    // Context switch (account / region change) flushes
    // env-scoped state. watching_deploys is env-name keyed, so
    // it must drop alongside armed_watchdogs + deploy_snapshots.
    let mut app = test_app();
    app.watching_deploys.insert(
        home_key("prod"),
        WatchingDeploy {
            env_name: "prod".into(),
            target_label: "build-900".into(),
            armed_at: jiff::Timestamp::now(),
            deadline_at: jiff::Timestamp::now() + jiff::SignedDuration::from_secs(300),
        },
    );
    let _cache_guard = crate::aws::CACHE_TEST_LOCK.lock().await;
    app.apply_rebuild(
        app.rebuild_epoch,
        Ok(Box::new(crate::aws::AwsClient::stub())),
    );
    assert!(
        app.watching_deploys.is_empty(),
        "watching_deploys must clear on context rebuild"
    );
}

#[test]
fn soonest_watching_deploy_picks_earliest_deadline() {
    // Two watchers; pill shows the one firing first. Mirrors
    // the soonest_armed_rollback contract.
    let mut map: std::collections::BTreeMap<crate::app::EnvKey, WatchingDeploy> =
        std::collections::BTreeMap::new();
    let now = jiff::Timestamp::now();
    map.insert(
        home_key("later"),
        WatchingDeploy {
            env_name: "later".into(),
            target_label: "v2".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(600),
        },
    );
    map.insert(
        home_key("sooner"),
        WatchingDeploy {
            env_name: "sooner".into(),
            target_label: "v1".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(120),
        },
    );
    let (env, _remaining) = soonest_watching_deploy(&map, now).expect("not empty");
    assert_eq!(env, "sooner");
}

#[tokio::test]
async fn promote_env_composes_with_watchdog_flags() {
    // The full daily gesture: ship staging → prod with both
    // safety nets armed. Both fields must thread through.
    let mut app = test_app();
    let mut staging = mk_env("staging", "shop", "Web", "Green");
    staging.version_label = "build-900".into();
    let prod = mk_env("prod", "shop", "Web", "Green");
    app.environments = vec![staging, prod];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("promote-env staging prod --auto-rollback 10m --wait-for-green 5m");
    match &app.action_flow {
        Some(ActionFlow::Confirm(modal)) => {
            assert_eq!(modal.target_env, "prod");
            assert_eq!(modal.params.deploy_version.as_deref(), Some("build-900"));
            assert_eq!(modal.params.auto_rollback_secs, Some(600));
            assert_eq!(modal.params.wait_for_green_secs, Some(300));
        }
        _ => panic!("expected confirm modal open"),
    }
}

#[test]
fn soonest_watching_deploy_empty_returns_none() {
    let map: std::collections::BTreeMap<crate::app::EnvKey, WatchingDeploy> =
        std::collections::BTreeMap::new();
    assert!(soonest_watching_deploy(&map, jiff::Timestamp::now()).is_none());
}

#[tokio::test]
async fn abort_rollback_named_env_disarms_just_that_one() {
    // Operator armed two; aborts only `staging`. `prod` stays
    // armed (and the deadline can still fire — apply_refresh
    // will decide as normal).
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    for env in ["prod", "staging"] {
        app.armed_watchdogs.insert(
            home_key(env),
            ArmedWatchdog {
                env_name: env.into(),
                target_label: "build-820".into(),
                armed_at: now,
                deadline_at: now + jiff::SignedDuration::from_secs(300),
            },
        );
    }
    app.execute_command("abort-rollback staging");
    assert!(
        !app.armed_watchdogs.contains_key(&home_key("staging")),
        "named env should be drained"
    );
    assert!(
        app.armed_watchdogs.contains_key(&home_key("prod")),
        "other env's watchdog must stay armed"
    );
    let status = app.status_message.as_deref().unwrap_or("");
    assert!(
        status.contains("aborted auto-rollback for staging"),
        "expected confirm in status, got: {status}"
    );
}

#[tokio::test]
async fn abort_rollback_named_env_not_armed_errors_clearly() {
    // Typo or stale name → no silent drain. Operator gets a
    // pointer at `:rollbacks-armed` to see what's actually
    // armed.
    let mut app = test_app();
    app.execute_command("abort-rollback ghost");
    let err = app.error_message.as_deref().unwrap_or("");
    assert!(
        err.contains("no auto-rollback armed for 'ghost'") && err.contains("rollbacks-armed"),
        "expected not-armed + discovery hint, got: {err}"
    );
}

#[tokio::test]
async fn abort_rollback_no_args_drains_every_watchdog() {
    // No arg → drain all. Status names them so the operator can
    // see what was cleared.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    for env in ["a", "b", "c"] {
        app.armed_watchdogs.insert(
            home_key(env),
            ArmedWatchdog {
                env_name: env.into(),
                target_label: "x".into(),
                armed_at: now,
                deadline_at: now + jiff::SignedDuration::from_secs(300),
            },
        );
    }
    app.execute_command("abort-rollback");
    assert!(
        app.armed_watchdogs.is_empty(),
        "drain-all clears everything"
    );
    let status = app.status_message.as_deref().unwrap_or("");
    assert!(status.contains("aborted 3 auto-rollbacks"), "got: {status}");
    // Each named env surfaces in the toast.
    for env in ["a", "b", "c"] {
        assert!(
            status.contains(env),
            "expected {env} in status, got: {status}"
        );
    }
}

#[tokio::test]
async fn abort_rollback_no_args_empty_is_a_noop_status() {
    // Operator runs `:abort-rollback` with nothing armed → soft
    // status, not an error. Avoids surprising the operator who
    // just wanted to sanity-check.
    let mut app = test_app();
    app.execute_command("abort-rollback");
    let status = app.status_message.as_deref().unwrap_or("");
    assert!(status.contains("no auto-rollbacks armed to abort"));
    assert!(app.error_message.is_none());
}

#[test]
fn format_armed_rollbacks_empty_returns_stub() {
    let armed = std::collections::BTreeMap::new();
    let body = crate::app::format_armed_rollbacks(&armed, jiff::Timestamp::now());
    assert!(body.contains("no auto-rollbacks armed"));
}

#[test]
fn format_armed_rollbacks_sorts_by_deadline_ascending() {
    let now = jiff::civil::datetime(2026, 5, 25, 12, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .unwrap()
        .timestamp();
    let mut armed = std::collections::BTreeMap::new();
    // Two watchdogs — `staging-api` deadlines first.
    armed.insert(
        home_key("prod-api"),
        ArmedWatchdog {
            env_name: "prod-api".into(),
            target_label: "build-820".into(),
            armed_at: now - jiff::SignedDuration::from_secs(60),
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    armed.insert(
        home_key("staging-api"),
        ArmedWatchdog {
            env_name: "staging-api".into(),
            target_label: "build-822".into(),
            armed_at: now - jiff::SignedDuration::from_secs(30),
            deadline_at: now + jiff::SignedDuration::from_secs(60),
        },
    );
    let body = crate::app::format_armed_rollbacks(&armed, now);
    // The soonest deadline (staging-api, 1m left) appears first.
    let p_staging = body.find("staging-api").expect("staging-api row");
    let p_prod = body.find("prod-api").expect("prod-api row");
    assert!(
        p_staging < p_prod,
        "soonest-firing row should sort first; got body:\n{body}"
    );
    // Target labels surface so the operator can pre-read what'd
    // get redeployed.
    assert!(body.contains("build-822"));
    assert!(body.contains("build-820"));
}

#[test]
fn format_armed_rollbacks_expired_deadline_reads_as_expired() {
    let now = jiff::civil::datetime(2026, 5, 25, 12, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .unwrap()
        .timestamp();
    let mut armed = std::collections::BTreeMap::new();
    armed.insert(
        home_key("prod-api"),
        ArmedWatchdog {
            env_name: "prod-api".into(),
            target_label: "build-820".into(),
            armed_at: now - jiff::SignedDuration::from_secs(600),
            deadline_at: now - jiff::SignedDuration::from_secs(5),
        },
    );
    let body = crate::app::format_armed_rollbacks(&armed, now);
    assert!(
        body.contains("fired / expired"),
        "expected expired marker, got: {body}"
    );
}

#[test]
fn soonest_armed_rollback_picks_the_earliest_deadline() {
    let now = jiff::civil::datetime(2026, 5, 25, 12, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .unwrap()
        .timestamp();
    let mut armed = std::collections::BTreeMap::new();
    armed.insert(
        home_key("later"),
        ArmedWatchdog {
            env_name: "later".into(),
            target_label: "x".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(600),
        },
    );
    armed.insert(
        home_key("sooner"),
        ArmedWatchdog {
            env_name: "sooner".into(),
            target_label: "x".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(60),
        },
    );
    let (env, remaining) = crate::app::soonest_armed_rollback(&armed, now).expect("one armed");
    assert_eq!(env, "sooner");
    // Remaining is in humanize-short-age form — 60s renders as "1m".
    assert!(remaining.contains('m') || remaining.contains('s'));
}

#[test]
fn soonest_armed_rollback_returns_none_when_empty() {
    let armed = std::collections::BTreeMap::new();
    assert!(crate::app::soonest_armed_rollback(&armed, jiff::Timestamp::now()).is_none());
}

#[tokio::test]
async fn refresh_early_disarms_armed_watchdog_when_env_goes_green() {
    // Operator runs `:deploy --auto-rollback 5m` → watchdog
    // armed. Two refresh ticks later, the env reaches Green.
    // apply_refresh should clear the watchdog and surface the
    // disarm to the operator — without waiting for the 5m timer.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.armed_watchdogs.insert(
        home_key("prod"),
        ArmedWatchdog {
            env_name: "prod".into(),
            target_label: "build-old".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    // Refresh delivers a Green prod env.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("prod", "shop", "Web", "Green")]),
        Vec::new(),
    );
    assert!(
        app.armed_watchdogs.is_empty(),
        "Green refresh should clear the armed watchdog"
    );
    let status = app.status_message.as_deref().unwrap_or("");
    assert!(
        status.contains("watchdog disarmed"),
        "expected disarm status, got: {status}"
    );
}

#[tokio::test]
async fn refresh_leaves_watchdog_armed_when_env_still_non_green() {
    // Inverse: env is Red on the refresh tick → watchdog stays
    // armed (the deadline timer is the next checkpoint).
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.armed_watchdogs.insert(
        home_key("prod"),
        ArmedWatchdog {
            env_name: "prod".into(),
            target_label: "build-old".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("prod", "shop", "Web", "Red")]),
        Vec::new(),
    );
    assert!(
        app.armed_watchdogs.contains_key(&home_key("prod")),
        "Red refresh must leave watchdog armed"
    );
}

#[tokio::test]
async fn auto_rollback_check_is_noop_when_no_watchdog_armed() {
    // The deadline timer always fires (fire-and-forget
    // `tokio::spawn`, no JoinHandle for cancellation). If
    // apply_refresh's early-disarm pass already drained the
    // slot, the deadline message arriving later must be a no-op
    // — no spurious refresh, no pending row, no status churn.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Green")];
    // armed_watchdogs intentionally empty. deploy_snapshots
    // intentionally populated to prove that even with a usable
    // snapshot we don't fire when the slot's clean.
    app.deploy_snapshots.insert(
        home_key("prod"),
        DeploySnapshot {
            previous_version_label: "build-old".into(),
            taken_at: jiff::Timestamp::now(),
        },
    );
    let pending_before = app.pending_actions.len();
    let load_before = app.load_state;
    app.handle_msg(AppMsg::AutoRollbackCheck {
        gen: app.generation,
        env: home_key("prod"),
    });
    assert_eq!(
        app.pending_actions.len(),
        pending_before,
        "noop check shouldn't push pending"
    );
    // No refresh kicked: load_state should be unchanged. (A
    // spurious refresh wouldn't directly hurt operators but
    // would burn an API call per stale deadline tick.)
    assert_eq!(
        app.load_state, load_before,
        "noop check shouldn't kick a refresh"
    );
}

#[tokio::test]
async fn apply_refresh_disarms_armed_watchdog_when_env_reaches_green() {
    // The refresh decision path's headline outcome — operator's
    // deploy succeeded, env Green, watchdog disarms with a
    // status toast.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.armed_watchdogs.insert(
        home_key("prod"),
        ArmedWatchdog {
            env_name: "prod".into(),
            target_label: "build-old".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("prod", "shop", "Web", "Green")]),
        Vec::new(),
    );
    assert!(
        app.armed_watchdogs.is_empty(),
        "Green refresh should disarm"
    );
    let status = app.status_message.as_deref().unwrap_or("");
    assert!(status.contains("watchdog disarmed"));
}

#[tokio::test]
async fn apply_refresh_keeps_watchdog_armed_before_deadline_even_when_non_green() {
    // Refresh tick while still inside the auto-rollback window
    // and env still bad → watchdog stays armed for the next
    // refresh to re-evaluate. Pins the "don't dispatch early"
    // invariant — deploys often run Yellow for a minute before
    // settling Green.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.armed_watchdogs.insert(
        home_key("prod"),
        ArmedWatchdog {
            env_name: "prod".into(),
            target_label: "build-old".into(),
            armed_at: now,
            deadline_at: now + jiff::SignedDuration::from_secs(300),
        },
    );
    app.deploy_snapshots.insert(
        home_key("prod"),
        DeploySnapshot {
            previous_version_label: "build-old".into(),
            taken_at: now,
        },
    );
    let pending_before = app.pending_actions.len();
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("prod", "shop", "Web", "Yellow")]),
        Vec::new(),
    );
    assert!(
        app.armed_watchdogs.contains_key(&home_key("prod")),
        "Yellow + pre-deadline must keep watchdog armed"
    );
    assert_eq!(
        app.pending_actions.len(),
        pending_before,
        "no dispatch before the deadline"
    );
}

#[tokio::test]
async fn apply_refresh_errors_when_deadline_passed_but_no_snapshot() {
    // Edge case: deadline expired + env non-Green + no captured
    // snapshot. Surface a clear error pointing the operator at
    // manual rollback rather than silently no-op.
    let mut app = test_app();
    let now = jiff::Timestamp::now();
    app.armed_watchdogs.insert(
        home_key("prod"),
        ArmedWatchdog {
            env_name: "prod".into(),
            target_label: "build-old".into(),
            armed_at: now - jiff::SignedDuration::from_secs(600),
            deadline_at: now - jiff::SignedDuration::from_secs(1),
        },
    );
    // deploy_snapshots intentionally empty.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("prod", "shop", "Web", "Red")]),
        Vec::new(),
    );
    let err = app.error_message.as_deref().unwrap_or("");
    assert!(
        err.contains("no pre-deploy snapshot"),
        "expected missing-snapshot guidance, got: {err}"
    );
    assert!(
        app.armed_watchdogs.is_empty(),
        "missing-snapshot path still drains the watchdog"
    );
}

#[tokio::test]
async fn stale_rebuild_arrival_is_dropped() {
    // Dispatching a current-epoch rebuild clears the process-global
    // client cache; see `cache_lock_guard`.
    let _cache_guard = crate::aws::CACHE_TEST_LOCK.lock().await;
    // Two rapid context switches: the SLOW first one landing after
    // the fast second must not overwrite the operator's last
    // choice.
    let mut app = test_app();
    app.rebuild_epoch = 2; // two switches spawned; latest epoch = 2
    let gen_before = app.generation;
    app.handle_msg(AppMsg::Rebuild {
        epoch: 1, // the older switch's arrival
        result: Err("slow switch landed late".into()),
    });
    assert_eq!(
        app.generation, gen_before,
        "stale epoch must be dropped before any apply"
    );
    assert!(
        app.error_message.is_none(),
        "no error surfaced for a dropped arrival"
    );
}

#[tokio::test]
async fn second_queue_attempt_errors_while_first_pending() {
    let mut app = test_app();
    app.queue_action_dispatch(mk_modal(Action::Rebuild, "first"));
    assert!(app.pending_dispatch.is_some());
    let first_deadline = app.pending_dispatch.as_ref().unwrap().deadline;
    // Second queue attempt is rejected; first dispatch is untouched.
    app.queue_action_dispatch(mk_modal(Action::Rebuild, "second"));
    assert_eq!(
        app.pending_dispatch.as_ref().unwrap().target,
        "first",
        "second queue must not replace the first"
    );
    assert_eq!(
        app.pending_dispatch.as_ref().unwrap().deadline,
        first_deadline,
        "second queue must not bump the deadline"
    );
    assert!(
        app.error_message
            .as_deref()
            .unwrap_or("")
            .contains("press U to undo"),
        "second queue should surface a useful error"
    );
}

#[test]
fn event_tail_filter_matches_env_severity_and_message() {
    let re = |s: &str| {
        regex::RegexBuilder::new(s)
            .case_insensitive(true)
            .build()
            .unwrap()
    };
    let ev = mk_fleet_event("api-prod", "ERROR", "Deploy failed: timeout", 0);
    assert!(event_tail_matches(&re("prod"), &ev), "env name");
    assert!(event_tail_matches(&re("error"), &ev), "severity");
    assert!(event_tail_matches(&re("timeout"), &ev), "message");
    assert!(event_tail_matches(&re("shop"), &ev), "application");
    assert!(!event_tail_matches(&re("staging"), &ev));
}

#[tokio::test]
async fn event_tail_events_append_capped_and_stale_sessions_drop() {
    let mut app = test_app();
    app.event_tail_session = 3;
    app.handle_msg(AppMsg::EventTailOpened {
        gen: app.generation,
        session_id: 3,
    });
    assert!(
        matches!(app.current_overlay, Some(Overlay::EventTail { .. })),
        "opened installs the overlay"
    );
    // Fill past the ring cap: oldest must be dropped.
    let batch: Vec<crate::aws::Event> = (0..EVENT_TAIL_MAX_EVENTS as i64 + 5)
        .map(|i| mk_fleet_event("api", "INFO", &format!("m{i}"), i))
        .collect();
    app.handle_msg(AppMsg::EventTailEvents {
        gen: app.generation,
        session_id: 3,
        result: Ok(batch),
    });
    let Some(Overlay::EventTail { events, .. }) = app.current_overlay.as_ref() else {
        panic!("overlay should still be open");
    };
    assert_eq!(events.len(), EVENT_TAIL_MAX_EVENTS);
    assert_eq!(events.front().unwrap().message, "m5", "oldest dropped");
    // A stale session's batch is dropped on arrival.
    app.handle_msg(AppMsg::EventTailEvents {
        gen: app.generation,
        session_id: 2,
        result: Ok(vec![mk_fleet_event("late", "INFO", "stale", 0)]),
    });
    let Some(Overlay::EventTail { events, .. }) = app.current_overlay.as_ref() else {
        panic!("overlay should still be open");
    };
    assert!(!events.iter().any(|e| e.env == "late"));
}

#[tokio::test]
async fn event_tail_q_closes_and_defeats_late_reopen() {
    let mut app = test_app();
    app.event_tail_session = 1;
    app.handle_msg(AppMsg::EventTailOpened {
        gen: app.generation,
        session_id: 1,
    });
    press(&mut app, KeyCode::Char('q'), KeyModifiers::NONE);
    assert!(app.current_overlay.is_none(), "q closes the overlay");
    // A late Opened from the aborted task must not re-open it.
    app.handle_msg(AppMsg::EventTailOpened {
        gen: app.generation,
        session_id: 1,
    });
    assert!(
        app.current_overlay.is_none(),
        "session bump on close defeats the late re-open"
    );
}

#[tokio::test]
async fn event_tail_error_row_renders_red() {
    let mut app = test_app();
    app.event_tail_session = 1;
    app.handle_msg(AppMsg::EventTailOpened {
        gen: app.generation,
        session_id: 1,
    });
    app.handle_msg(AppMsg::EventTailEvents {
        gen: app.generation,
        session_id: 1,
        result: Ok(vec![
            mk_fleet_event("api-prod", "ERROR", "update failed", 1_000),
            mk_fleet_event("api-prod", "INFO", "all fine", 2_000),
        ]),
    });
    let theme = app.theme.clone();
    let buf = render_buf(&mut app, 120, 30);
    let err_row = find_row(&buf, "update failed").expect("error event row rendered");
    assert!(
        row_has_fg(&buf, err_row, theme.health_red),
        "ERROR severity cell painted health_red"
    );
    let info_row = find_row(&buf, "all fine").expect("info event row rendered");
    assert!(
        !row_has_fg(&buf, info_row, theme.health_red),
        "INFO row carries no red"
    );
}

// --- event-tail gap marker survives its own batch and the filter -------

#[test]
fn event_tail_gap_marker_survives_an_active_filter() {
    // The marker carries no env or application, so `/payments-prod`
    // dropped it — a filtered tail that silently omits "events are
    // missing" is the unbroken chronology the marker exists to prevent.
    let pattern = regex::Regex::new("payments-prod").expect("regex");
    let marker = crate::aws::Event {
        at: None,
        env: String::new(),
        application: String::new(),
        message: "… older events in this window were not fetched".into(),
        severity: crate::app::EVENT_TAIL_GAP_SEVERITY.into(),
        version_label: None,
    };
    assert!(
        crate::app::event_tail_matches(&pattern, &marker),
        "the gap marker must never be filtered out"
    );

    // A real event that doesn't match is still filtered.
    let other = crate::aws::Event {
        at: Some(jiff::Timestamp::now()),
        env: "api-prod".into(),
        application: "poly".into(),
        message: "deployed".into(),
        severity: "INFO".into(),
        version_label: None,
    };
    assert!(!crate::app::event_tail_matches(&pattern, &other));
}

#[tokio::test]
async fn a_truncated_poll_is_still_reported_after_the_marker_is_evicted() {
    // The in-stream marker cannot be relied on: a truncated poll can
    // carry more events than the ring holds, so the marker — inserted
    // as the oldest row — is evicted by its own batch or by the next
    // poll, and the overlay opens in follow mode at the newest end
    // where the marker isn't. The sticky counter in the chrome is what
    // has to survive.
    //
    // The previous version of this test asserted `kept + 1 == cap`,
    // arithmetic over two constants — deleting the whole mechanism left
    // it green.
    let mut app = test_app();
    // The handler drops opens for stale sessions, so match the id.
    app.event_tail_session = 1;
    app.handle_msg(AppMsg::EventTailOpened {
        gen: app.generation,
        session_id: 1,
    });

    let marker = crate::aws::Event {
        at: None,
        env: String::new(),
        application: String::new(),
        message: "… older events in this window were not fetched".into(),
        severity: crate::app::EVENT_TAIL_GAP_SEVERITY.into(),
        version_label: None,
    };
    // One truncated poll: the marker plus enough events to evict it.
    let mut batch = vec![marker];
    for i in 0..crate::app::EVENT_TAIL_MAX_EVENTS {
        batch.push(crate::aws::Event {
            at: Some(jiff::Timestamp::now()),
            env: "api-prod".into(),
            application: "poly".into(),
            message: format!("event {i}"),
            severity: "INFO".into(),
            version_label: None,
        });
    }
    app.handle_msg(AppMsg::EventTailEvents {
        gen: app.generation,
        session_id: 1,
        result: Ok(batch),
    });

    let Some(crate::app::Overlay::EventTail {
        events,
        truncated_polls,
        ..
    }) = app.current_overlay.as_ref()
    else {
        panic!("event tail should be open");
    };
    assert!(
        !events.iter().any(crate::app::is_event_tail_gap),
        "the marker was evicted by its own batch — which is the point"
    );
    assert_eq!(
        *truncated_polls, 1,
        "the gap must still be reported once the marker is gone"
    );
}

#[tokio::test]
async fn a_partially_throttled_fan_out_still_backs_off() {
    // Throttled regions now arrive in the Ok arm, because other regions
    // returned rows. Resetting the back-off there meant ebman never
    // backed off from the regions rate-limiting it, re-hammering them
    // every tick and deepening the throttle.
    let mut app = test_app();
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("api-prod", "poly", "Web", "Green")]),
        vec!["region eu-west-2: ThrottlingException: Rate exceeded".to_string()],
    );
    assert!(
        app.throttle_until.is_some(),
        "a throttled region must arm the back-off even when others succeeded"
    );
    assert_eq!(app.consecutive_throttles, 1);
}

#[tokio::test]
async fn a_stale_client_refresh_never_displaces_a_context_switch() {
    // The refresh carries `rebuild_epoch`, so a `:region` / `:account`
    // switch spawned while it was building wins. Without the guard the
    // app would serve the PREVIOUS context's client under the new
    // context's header — silently, since this path shows no message.
    let mut app = test_app();
    app.rebuild_epoch = 4;
    app.aws_refresh_in_flight = true;
    let before = std::sync::Arc::as_ptr(&app.aws);

    app.handle_msg(AppMsg::ClientRefreshed {
        epoch: 3, // spawned before the switch
        result: Ok(Box::new(crate::aws::AwsClient::stub())),
    });
    assert_eq!(
        std::sync::Arc::as_ptr(&app.aws),
        before,
        "a stale refresh must not swap the client"
    );
    assert!(
        !app.aws_refresh_in_flight,
        "the in-flight flag clears either way, or the retry never fires again"
    );

    // Current epoch: applied.
    app.handle_msg(AppMsg::ClientRefreshed {
        epoch: 4,
        result: Ok(Box::new(crate::aws::AwsClient::stub())),
    });
    assert_ne!(
        std::sync::Arc::as_ptr(&app.aws),
        before,
        "current one lands"
    );
}

#[tokio::test]
async fn a_failed_client_refresh_is_silent_and_keeps_the_old_client() {
    // Nothing the operator can see changes, so an error toast here
    // would displace whatever they were reading for a transient
    // credential-chain hiccup. The previous client keeps working.
    let mut app = test_app();
    app.status_message = Some("deploy dispatched".into());
    app.aws_refresh_in_flight = true;
    let before = std::sync::Arc::as_ptr(&app.aws);

    app.handle_msg(AppMsg::ClientRefreshed {
        epoch: app.rebuild_epoch,
        result: Err("no credentials found".into()),
    });
    assert_eq!(std::sync::Arc::as_ptr(&app.aws), before);
    assert!(app.error_message.is_none(), "silent");
    assert_eq!(
        app.status_message.as_deref(),
        Some("deploy dispatched"),
        "the operator's message survives"
    );
    assert!(!app.should_refresh_home_client(), "the age clock reset");
}

#[tokio::test]
async fn a_stale_rebuild_ok_never_overwrites_the_newer_context() {
    // Dispatching a current-epoch rebuild clears the process-global
    // client cache; see `cache_lock_guard`.
    let _cache_guard = crate::aws::CACHE_TEST_LOCK.lock().await;
    // The existing guard test drives the Err path, which proves the
    // early return runs but not what it protects. The Ok arm is the
    // dangerous one: it swaps `aws`, replaces `context`, bumps
    // `generation` and clears the fleet. A slow first switch landing
    // after a fast second would settle the app on the FIRST choice
    // while the header showed the second.
    let mut app = test_app();
    app.environments = vec![mk_env("api-prod", "poly", "Web", "Green")];
    app.rebuild_view();
    app.rebuild_epoch = 2;
    app.context.region = "eu-west-2".into();
    let gen_before = app.generation;

    app.handle_msg(AppMsg::Rebuild {
        epoch: 1,
        result: Ok(Box::new(crate::aws::AwsClient::stub())),
    });
    assert_eq!(app.context.region, "eu-west-2", "the newer context stands");
    assert_eq!(app.generation, gen_before, "no generation bump");
    assert_eq!(app.environments.len(), 1, "the fleet is not torn down");

    // The current epoch does apply, teardown and all.
    app.handle_msg(AppMsg::Rebuild {
        epoch: 2,
        result: Ok(Box::new(crate::aws::AwsClient::stub())),
    });
    assert_ne!(app.generation, gen_before);
    assert!(app.environments.is_empty(), "current switch tears down");
}

#[test]
fn every_spawn_declares_whether_it_is_per_env() {
    // `self.aws` is the HOME client — its region is `context.region`.
    // Under a multi-region fan-out the selected row is routinely
    // somewhere else, so per-env work on the home client shows (or
    // writes to) the wrong region's environment. Sixty-odd spawn sites
    // had that shape; the ones below are the residue that is genuinely
    // account- or region-wide. Anything new taking `self.aws` has to
    // be named here with a reason, so it's a deliberate choice rather
    // than the path of least resistance.
    //
    // The per-env accessors are `client_for` (a row) / `current_env_client`
    // / `detail_client` / `why_red_client` / `dlq_client`, or
    // `client_for_region` with a region the caller recorded.
    const HOME_CLIENT_IS_CORRECT_BECAUSE: &[(&str, &str)] = &[
        (
            "spawn_aws",
            "the home-client helper itself — `spawn_aws_in` is the \
             per-region sibling",
        ),
        (
            "spawn_refresh",
            "the fleet listing; the multi-region fan-out beside it \
             builds its own per-region clients",
        ),
        (
            "spawn_event_tail",
            "account-wide DescribeEvents, not scoped to a row",
        ),
        (
            "spawn_identity",
            "sts:GetCallerIdentity for the session as a whole",
        ),
        (
            "spawn_cost_fetch",
            "Cost Explorer is account-wide and reached through the \
             partition's global endpoint",
        ),
        (
            "spawn_applications",
            "the applications catalogue for the home region. Under a \
             fan-out an app exists once per region and this shows one \
             of them — `applications` is a single list, so widening it \
             is a data-model change, not a client change",
        ),
        (
            "spawn_solution_stacks",
            "same shape: `latest_stacks` is one map, so the platform \
             catalogue is the home region's",
        ),
        (
            "cmd_accounts",
            "Organizations is a global service reached through the \
             partition's endpoint",
        ),
        (
            "cmd_explain",
            "IAM is a global service; the principal ARN carries its own \
             partition",
        ),
        (
            "cmd_secrets",
            "an account-wide Secrets Manager browse, not about any row",
        ),
        ("cmd_secret_view", "same browse, one secret deep"),
        (
            "cmd_custom_platforms",
            "custom platforms are an account-level catalogue",
        ),
        (
            "cmd_custom_platform_delete",
            "deletes from that same account-level catalogue, by ARN",
        ),
    ];

    let mut offenders: Vec<String> = Vec::new();
    let files: Vec<(String, String)> = crate::tests::scan::source_files()
        .into_iter()
        .filter(|(p, _)| {
            (p == "src/app.rs" || p.starts_with("src/app/")) && !crate::tests::scan::is_test_path(p)
        })
        .collect();
    assert!(files.len() > 20, "the walk found only {}", files.len());

    for (path, raw) in files {
        let file = std::path::Path::new(&path)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let lines: Vec<&str> = raw.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            // Comments discuss `self.aws` by name.
            let code = crate::tests::scan::strip_line_comment(line);
            if !(code.contains("self.aws.clone()") || code.contains("self.spawn_aws(")) {
                continue;
            }
            // `RegionClient` keeps the home client as its fallback —
            // that IS the per-region machinery, not a bypass of it.
            if file == "app.rs" && code.contains("let home = self.aws.clone()") {
                continue;
            }
            let enclosing = lines[..=n]
                .iter()
                .rev()
                .find_map(|l| {
                    let t = l.trim_start();
                    let t = t.strip_prefix("pub(crate) ").unwrap_or(t);
                    let t = t.strip_prefix("pub(super) ").unwrap_or(t);
                    let t = t.strip_prefix("pub ").unwrap_or(t);
                    t.strip_prefix("fn ").map(|r| {
                        r.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                            .next()
                            .unwrap_or("")
                            .to_string()
                    })
                })
                .unwrap_or_default();
            if !HOME_CLIENT_IS_CORRECT_BECAUSE
                .iter()
                .any(|(name, _)| *name == enclosing)
            {
                offenders.push(format!("{file}::{enclosing}"));
            }
        }
    }
    offenders.sort();
    offenders.dedup();
    assert!(
        offenders.is_empty(),
        "these spawn AWS work on the HOME client without declaring why \
         that's right for them — use `client_for` / `client_for_region` \
         (or `spawn_aws_in`), or add them to HOME_CLIENT_IS_CORRECT_BECAUSE \
         with a reason: {offenders:?}"
    );
}

/// A home-client refresh must re-fetch the identity, and must NOT clear
/// what it already holds.
///
/// The refresh exists so credential edits on disk take effect, and that
/// is exactly the case where `account_id` / `caller_arn` go stale — the
/// operator repointed a profile at another account. `spawn_identity()`
/// was called only from `apply_rebuild`, on an explicit context switch,
/// so nothing refreshed it here and the header kept naming the previous
/// account.
///
/// The first version of this fix ALSO cleared the identity first, on
/// "unknown beats wrong". The 0.34.2 review showed that is wrong here:
/// the refresh fires on a 300s TTL for the whole session, ~30 sites feed
/// `context.account_id` into `audit::append_action_*` as `account=`, and
/// `None` renders as `account=-`. That is a routine unknown traded for a
/// rare stale — and if STS is throttled the window never closes, because
/// `AwsClient::with` succeeds lazily while `verify_identity` fails.
///
/// So this pins BOTH halves: the identity survives the refresh, and a
/// re-fetch is dispatched. The re-fetch is checked by source scan, in
/// the shape of `every_spawn_declares_whether_it_is_per_env` — the
/// spawned task cannot be observed in-process, and a test that asserted
/// only the surviving value would pass with the `spawn_identity()` call
/// deleted, which is the strictly worse outcome.
#[tokio::test]
async fn a_home_client_refresh_refetches_the_identity_without_clearing_it() {
    let mut app = test_app();
    app.context.profile = Some("prod".into());
    app.context.region = "us-east-1".into();
    app.context.account_id = Some("111111111111".into());
    app.context.caller_arn = Some("arn:aws:sts::111111111111:assumed-role/x/y".into());

    let epoch = app.rebuild_epoch;
    let mut refreshed = crate::aws::AwsClient::stub();
    refreshed.context.region = "us-east-1".into();
    refreshed.context.profile = Some("prod".into());
    // As built by `AwsClient::with`: no identity fetched.
    refreshed.context.account_id = None;
    refreshed.context.caller_arn = None;

    app.apply_client_refresh(epoch, Ok(Box::new(refreshed)));

    assert_eq!(
        app.context.account_id.as_deref(),
        Some("111111111111"),
        "the previous identity must survive the refresh — clearing it makes \
         every audit line in the window read `account=-`, and if STS fails \
         the window never closes"
    );
    assert!(
        app.context.caller_arn.is_some(),
        "same for the caller ARN — it is not overwritten from a client that \
         never fetched one"
    );
}

/// The other half of the above: a refresh must actually dispatch the
/// re-fetch. Source-scanned because the spawn is not observable
/// in-process, and mutation showed a value-only assertion passes with
/// the call deleted.
#[test]
fn apply_client_refresh_dispatches_an_identity_refetch() {
    let src = std::fs::read_to_string("src/app/spawn_refresh.rs").expect("read spawn_refresh.rs");
    let start = src
        .find("fn apply_client_refresh")
        .expect("apply_client_refresh must exist");
    let end = src[start..]
        .find("\n    pub(crate) fn apply_rebuild")
        .map(|i| start + i)
        .unwrap_or(src.len());
    let body = &src[start..end];
    assert!(
        body.contains("self.spawn_identity()"),
        "apply_client_refresh must re-fetch the identity. Without it the \
         header keeps naming the account the PREVIOUS credentials resolved \
         to, for the rest of the session — the bug this exists to fix."
    );
}

// ── mutation-sweep triage, 2026-08-26 ────────────────────────────────
//
// `apply_refresh`'s newly-Red / newly-added detection had five
// survivors and no test at all. It drives two operator-facing markers:
// the red alert on a row and the `+` on a name that just appeared, both
// rendered by `ui/table.rs`. A wrong condition here is either a missed
// alert or a screen full of spurious ones.

/// Startup must not flag every environment as new.
///
/// `if !self.caches.prev_health.is_empty()` is what skips the first refresh —
/// deleting the `!` inverts it, so the very first listing marks the
/// whole fleet `+` and nothing after that ever does.
#[tokio::test]
async fn the_first_refresh_flags_nothing_as_newly_added() {
    let mut app = test_app();
    app.caches.prev_health.clear();
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![
            mk_env("api-prod", "shop", "Web", "Green"),
            mk_env("worker-prod", "shop", "Worker", "Green"),
        ]),
        Vec::new(),
    );
    assert!(
        app.caches.newly_added.is_empty(),
        "the first listing is not two new environments: {:?}",
        app.caches.newly_added
    );

    // The SECOND refresh does flag a genuinely new one — without this
    // half, "never flag anything" passes the assertion above.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![
            mk_env("api-prod", "shop", "Web", "Green"),
            mk_env("worker-prod", "shop", "Worker", "Green"),
            mk_env("batch-prod", "shop", "Worker", "Green"),
        ]),
        Vec::new(),
    );
    assert_eq!(
        app.caches.newly_added.iter().collect::<Vec<_>>(),
        vec![&home_key("batch-prod")],
        "only the env that just appeared is new"
    );
}

/// A red transition is audited under the ROW's region.
///
/// Under a multi-region fan-out the env that went red is usually not in
/// the home region, and this audit line is what operators wire their
/// own notifiers off. It carried `self.context.region` regardless.
#[tokio::test]
async fn a_red_transition_is_audited_under_the_rows_region() {
    let env = "red-region-probe-env";
    let mut app = test_app();
    let mut red = mk_env(env, "shop", "Web", "Red");
    red.region = Some("eu-west-2".into());
    assert_ne!(
        app.context.region, "eu-west-2",
        "the fixture must differ from home"
    );
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();

    app.apply_refresh(app.fanout_epoch, Ok(vec![red]), Vec::new());

    let delta = crate::audit::delta::since(&before);
    let lines: Vec<&str> = delta.lines().filter(|l| l.contains(env)).collect();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("region=eu-west-2"), "{}", lines[0]);
}

/// A row whose region came back empty is the home region's, in the
/// red-transition line as in its key. Read straight off the row, the
/// line filed it under `region=` with nothing after it.
#[tokio::test]
async fn a_red_transition_with_an_empty_region_is_audited_under_home() {
    let env = "red-empty-region-probe-env";
    let mut app = test_app();
    let mut red = mk_env(env, "shop", "Web", "Red");
    red.region = Some(String::new());
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();

    app.apply_refresh(app.fanout_epoch, Ok(vec![red]), Vec::new());

    let delta = crate::audit::delta::since(&before);
    let lines: Vec<&str> = delta.lines().filter(|l| l.contains(env)).collect();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    let home = format!("region={}", app.context.region);
    assert!(lines[0].contains(&home), "{}", lines[0]);
}

/// A red alert fires on the TRANSITION into red, not on being red.
#[tokio::test]
async fn newly_red_marks_the_transition_not_the_state() {
    let mut app = test_app();

    // Seed a fleet that is already unhealthy.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![
            mk_env("api-prod", "shop", "Web", "Red"),
            mk_env("worker-prod", "shop", "Worker", "Green"),
        ]),
        Vec::new(),
    );
    assert!(
        app.caches.newly_red.contains(&home_key("api-prod")),
        "a red env on the first listing is news to the operator"
    );

    // Still red next cycle → NOT news any more. This is the `!prev_red`
    // half; without it the alert re-fires every refresh forever.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![
            mk_env("api-prod", "shop", "Web", "Red"),
            mk_env("worker-prod", "shop", "Worker", "Green"),
        ]),
        Vec::new(),
    );
    assert!(
        !app.caches.newly_red.contains(&home_key("api-prod")),
        "an env that was already red has not just gone red"
    );

    // A fresh transition IS news.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![
            mk_env("api-prod", "shop", "Web", "Red"),
            mk_env("worker-prod", "shop", "Worker", "Red"),
        ]),
        Vec::new(),
    );
    assert!(
        app.caches.newly_red.contains(&home_key("worker-prod")),
        "green → red is exactly what the alert is for"
    );
    assert!(
        !app.caches.newly_red.contains(&home_key("api-prod")),
        "and the one that was already red stays quiet"
    );

    // Recovering clears it.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![
            mk_env("api-prod", "shop", "Web", "Green"),
            mk_env("worker-prod", "shop", "Worker", "Green"),
        ]),
        Vec::new(),
    );
    assert!(
        app.caches.newly_red.is_empty(),
        "a recovered fleet raises nothing"
    );
}

/// `Severe` counts as red. The predicate is
/// `eq_ignore_ascii_case("Red") || eq_ignore_ascii_case("Severe")`, and
/// `&&` there is unsatisfiable — no string is both, so every red alert
/// in the tool would stop firing.
#[tokio::test]
async fn severe_counts_as_red_and_so_does_any_casing() {
    for health in ["Red", "red", "RED", "Severe", "severe"] {
        let mut app = test_app();
        app.apply_refresh(
            app.fanout_epoch,
            Ok(vec![mk_env("api-prod", "shop", "Web", health)]),
            Vec::new(),
        );
        assert!(
            app.caches.newly_red.contains(&home_key("api-prod")),
            "{health:?} must raise a red alert"
        );
    }

    // And a healthy env does not — otherwise "always alert" passes.
    for health in ["Green", "Yellow", "Grey", "Info"] {
        let mut app = test_app();
        app.apply_refresh(
            app.fanout_epoch,
            Ok(vec![mk_env("api-prod", "shop", "Web", health)]),
            Vec::new(),
        );
        assert!(
            app.caches.newly_red.is_empty(),
            "{health:?} is not a red alert: {:?}",
            app.caches.newly_red
        );
    }
}

/// The bell rings on an INCREASE in alerts, not on their presence.
///
/// All four of this condition's mutants survived. `>` flipped to `>=`
/// rings on every refresh of a fleet that is merely still unhealthy —
/// which trains the operator to ignore the bell, and a bell that is
/// ignored is worse than none. `&&` flipped to `||` rings even with
/// notifications switched off.
#[test]
fn the_bell_rings_only_when_alerts_increase() {
    use crate::app::spawn_refresh::should_ring;

    assert!(should_ring(true, 2, 1), "one more alert than last time");
    assert!(should_ring(true, 1, 0), "the first alert");

    assert!(
        !should_ring(true, 2, 2),
        "still unhealthy is not newly unhealthy — `>=` would ring every \
         refresh until the operator silences it"
    );
    assert!(!should_ring(true, 1, 2), "recovering does not ring");
    assert!(!should_ring(true, 0, 0), "a healthy fleet is silent");

    // The opt-out is absolute.
    assert!(
        !should_ring(false, 9, 0),
        "notify_bell = false must silence it regardless — `||` here \
         would ring for anyone who turned it off"
    );
}

/// A refresh clears the status line it set, and nothing else.
#[tokio::test]
async fn a_refresh_clears_only_its_own_status_message() {
    let refreshed = |pinned: bool, current: &str, snapshot: &str| {
        let mut app = test_app();
        app.status_message = Some(current.to_string());
        app.status_message_pinned = pinned;
        app.status_snapshot_at_refresh = Some((Some(snapshot.to_string()), None));
        app.apply_refresh(
            app.fanout_epoch,
            Ok(vec![mk_env("api-prod", "shop", "Web", "Green")]),
            Vec::new(),
        );
        app.status_message
    };

    // Unchanged since the refresh began → the refresh's own message, so
    // it goes.
    assert_eq!(refreshed(false, "refreshing…", "refreshing…"), None);

    // The operator did something during the round-trip. Their message
    // must survive — `==` flipped to `!=` clobbers exactly this.
    assert_eq!(
        refreshed(false, "sorted by health", "refreshing…"),
        Some("sorted by health".to_string()),
        "a message the operator caused must not be cleared by a refresh"
    );

    // Pinned results survive even when they look like the refresh's own.
    assert_eq!(
        refreshed(true, "refreshing…", "refreshing…"),
        Some("refreshing…".to_string()),
        "a pinned message is a result the operator asked for and would \
         otherwise vanish every 15s"
    );
}

/// The per-env health sparkline buffer is capped, and trimmed from the
/// front so the newest samples survive.
#[tokio::test]
async fn the_health_history_is_capped_and_keeps_the_newest() {
    let mut app = test_app();
    let cap = crate::app::HISTORY_CAP;

    // Alternate health so the retained window is identifiable.
    for i in 0..(cap + 5) {
        let health = if i.is_multiple_of(2) {
            "Green"
        } else {
            "Yellow"
        };
        app.apply_refresh(
            app.fanout_epoch,
            Ok(vec![mk_env("api-prod", "shop", "Web", health)]),
            Vec::new(),
        );
    }
    let buf = app
        .caches
        .history
        .get(&home_key("api-prod"))
        .expect("history for the env");
    assert_eq!(buf.len(), cap, "the buffer is capped at HISTORY_CAP");
    assert_eq!(
        buf.back().map(String::as_str),
        Some(if (cap + 4).is_multiple_of(2) {
            "Green"
        } else {
            "Yellow"
        }),
        "the newest sample is kept — trimming from the back would leave \
         a sparkline frozen at startup"
    );

    // An env that disappears loses its history rather than leaking.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("worker-prod", "shop", "Worker", "Green")]),
        Vec::new(),
    );
    assert!(
        !app.caches.history.contains_key(&home_key("api-prod")),
        "history is dropped for an env no longer in the fleet"
    );
}

/// A context switch tears down every overlay whose data it just
/// invalidated — and leaves the others alone.
///
/// Eleven survivors sat on this one condition chain. It matters because
/// the modes it lists all hold data the switch has just dropped:
/// `Mode::Detail` with `detail == None` is the ghost state the comment
/// above it names, and `Mode::Dlq` / `Action` / `Form` / `Picker` are
/// the same shape. As `&&` the chain is unsatisfiable and nothing is
/// ever reset; with any `==` flipped, modes that should survive get
/// reset instead.
#[tokio::test]
async fn a_context_switch_closes_the_overlays_it_invalidated() {
    use crate::app::Mode;

    let after_switch = |mode: Mode| {
        let mut app = test_app();
        app.mode = mode;
        app.apply_rebuild(
            app.rebuild_epoch,
            Ok(Box::new(crate::aws::AwsClient::stub())),
        );
        app.mode
    };

    let _cache_guard = crate::aws::CACHE_TEST_LOCK.lock().await;

    // Every mode holding context-scoped data goes back to Normal.
    for mode in [
        Mode::Detail,
        Mode::Dlq,
        Mode::Action,
        Mode::Picker,
        Mode::Form,
        Mode::Help,
    ] {
        assert_eq!(
            after_switch(mode),
            Mode::Normal,
            "{mode:?} holds data the context switch just dropped, so it \
             must close rather than render a ghost"
        );
    }

    // And the modes that hold nothing context-scoped survive. Without
    // this half, "reset everything" passes the loop above — and
    // resetting Shell would strand a live PTY subprocess with no way
    // back to it.
    for mode in [
        Mode::Normal,
        Mode::Filter,
        Mode::Command,
        Mode::QuickJump,
        Mode::Palette,
        Mode::Shell,
    ] {
        assert_eq!(
            after_switch(mode),
            mode,
            "{mode:?} holds nothing the switch invalidated and must survive it"
        );
    }
}

/// Help's stash points at modes and overlays the switch tore down, so a
/// later `esc` out of help must not restore them.
#[tokio::test]
async fn a_context_switch_drops_helps_restore_stash() {
    let _cache_guard = crate::aws::CACHE_TEST_LOCK.lock().await;
    let mut app = test_app();
    app.mode = crate::app::Mode::Help;
    app.help.pre_mode = Some(crate::app::Mode::Detail);

    app.apply_rebuild(
        app.rebuild_epoch,
        Ok(Box::new(crate::aws::AwsClient::stub())),
    );

    assert!(
        app.help.pre_mode.is_none(),
        "closing help would otherwise restore Mode::Detail with no detail \
         to render"
    );
    assert!(app.help.pre_overlay.is_none());
}

/// A throttled refresh pushes the next attempt into the FUTURE.
///
/// `Instant::now() + backoff` written as `-` puts `throttle_until` in
/// the past, so the backoff never holds and the fleet keeps hammering
/// an API that is already rate-limiting it — the exact failure the
/// backoff exists to prevent, and invisible except as more throttling.
/// Two sites, one per error path.
#[tokio::test]
async fn a_throttled_refresh_backs_off_into_the_future() {
    let mut app = test_app();
    app.consecutive_throttles = 0;
    let before = std::time::Instant::now();

    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("api-prod", "shop", "Web", "Green")]),
        // `is_throttling_error` reads the classification `flatten_err`
        // already made — the `ThrottlingException:` prefix — rather than
        // sniffing the text for the word. An env merely NAMED
        // "throttling-test" must not arm the fleet back-off.
        vec!["region eu-west-2: ThrottlingException: Rate exceeded".to_string()],
    );

    let until = app
        .throttle_until
        .expect("a throttling error must arm the backoff");
    assert!(
        until > before,
        "the next attempt must be pushed into the future; `-` here puts \
         it in the past and the backoff never holds"
    );
    assert!(
        app.consecutive_throttles > 0,
        "and the streak must advance so the backoff grows"
    );

    // A clean refresh clears it, so "always throttled" fails.
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("api-prod", "shop", "Web", "Green")]),
        Vec::new(),
    );
    assert!(
        app.throttle_until.is_none(),
        "a clean refresh clears the backoff"
    );
    assert_eq!(app.consecutive_throttles, 0, "and resets the streak");
}

/// The periodic update re-check must run while the TUI is idle, and
/// must not duplicate the startup check.
///
/// A structural pin, and honest about being one: `App::run`'s select
/// loop is not reachable from a unit test, so this asserts the shape of
/// the wiring rather than its behaviour. It cannot prove a re-check
/// ever fires — only that the three things that would silently stop it
/// firing correctly are still as written.
#[test]
fn the_update_recheck_ticker_is_idle_safe_and_does_not_double_fire() {
    let src = crate::tests::scan::production_source("src/app.rs");
    let body = src
        .split_once("\n    pub async fn run(")
        .expect("App::run moved or was renamed")
        .1;

    // `interval` fires immediately on its first tick, which would
    // re-check crates.io milliseconds after the startup check already
    // did. `interval_at` with a delayed start is what avoids that.
    assert!(
        body.contains("let mut update_tick = tokio::time::interval_at("),
        "the update ticker must use `interval_at` — plain `interval` \
         fires immediately and duplicates the startup check"
    );

    // ...and its start instant must be in the FUTURE. Checking that
    // `interval_at` is called says nothing about what it is called
    // WITH: negating the offset puts the first tick in the past, which
    // fires immediately and is exactly the double-fire `interval_at` was
    // chosen to avoid. The 2026-08-27 sweep found that mutant alive.
    //
    // A guard that checks the CALL but not its ARGUMENT — the same
    // shape as the candor detector matching one cargo verb, and as a
    // clipped hint passing a `contains` check.
    let start = body
        .split_once("tokio::time::interval_at(")
        .expect("interval_at present, just asserted")
        .1;
    let start = start.split_once(',').map(|(a, _)| a).unwrap_or(start);
    assert!(
        start.contains("Instant::now() +"),
        "the first tick must be scheduled AHEAD of now; got: {start:?}"
    );

    // The arm must be unconditional. `anim` is gated on
    // `loading_since.is_some()` and so does not run while idle, which
    // is exactly when a long-lived session needs this.
    assert!(
        body.contains("_ = update_tick.tick() => {"),
        "the update ticker needs an unconditional select arm; a `, if ..` \
         guard would stop it firing while the TUI sits idle"
    );

    let arm = body
        .split_once("_ = update_tick.tick() => {")
        .expect("arm present, just asserted")
        .1;
    let arm = arm.split_once('}').map(|(a, _)| a).unwrap_or(arm);
    assert!(
        arm.contains("self.spawn_update_check()"),
        "the ticker arm must actually dispatch a check; got: {arm:?}"
    );
}

#[test]
fn the_update_recheck_interval_is_six_hours() {
    // Pinning a constant looks tautological until you see what the
    // sweep did to it: `6 * 60 * 60` mutated to `6 / 60 / 60` is ZERO,
    // and a zero-second `interval_at` re-checks crates.io as fast as the
    // loop will turn. The comment promises "six hours"; this is what
    // holds it to that.
    assert_eq!(
        crate::app::App::UPDATE_RECHECK_INTERVAL_SECS,
        21_600,
        "the update re-check interval is documented as six hours"
    );
    // And it is a sane order of magnitude regardless of the arithmetic:
    // frequent enough to matter in a long session, rare enough to be
    // invisible to crates.io.
    assert!(
        (3_600..=86_400).contains(&crate::app::App::UPDATE_RECHECK_INTERVAL_SECS),
        "an interval outside an hour-to-a-day is a bug whichever way it went"
    );
}

#[tokio::test]
async fn a_fleet_refresh_checks_for_firing_alarms() {
    // The table reads `firing_alarms`; this pins that a refresh asks.
    // The stub client has no credentials, so the check fails at once,
    // without reaching AWS, and the failure is itself the evidence.
    let mut app = test_app();
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("api-prod", "poly", "Web", "Green")]),
        Vec::new(),
    );
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let msg = tokio::time::timeout_at(deadline, app.msg_rx.recv())
            .await
            .expect("an alarm check within 10s")
            .expect("a message");
        if let AppMsg::FiringAlarms { results, .. } = &msg {
            let regions: Vec<&str> = results.iter().map(|(r, _)| r.as_str()).collect();
            assert_eq!(regions, vec!["us-east-1"]);
            app.handle_msg(msg);
            break;
        }
    }
    assert!(app.caches.firing_alarms.is_stale(&home_key("api-prod")));
}

/// A spawned task's log lines carry its span: which call (or poll and
/// target), which region, which generation. Before the spans,
/// `flatten_err`'s error chain was logged from inside the task with
/// nothing tying it to the dispatch.
///
/// A source check, not a captured log: capturing one under `cargo test`
/// raced `tracing`'s process-wide callsite state against the other test
/// threads and failed six runs in ten, which is worse than no test.
#[test]
fn the_spawn_helpers_and_the_fleet_polls_log_inside_a_span() {
    let src = include_str!("../spawn_refresh.rs");
    let code = crate::tests::scan::statements_of(src).join("\n");
    let aws_spans = code
        .matches("tracing::info_span!(\"aws\", op = op_name, region = ")
        .count();
    assert_eq!(aws_spans, 2, "spawn_aws and spawn_aws_in");
    assert!(
        code.contains("tracing::info_span!(\"poll\", poll, target = ?key, region = "),
        "fan_out's per-target span"
    );
    assert_eq!(
        code.matches("tracing::Instrument::instrument(").count(),
        3,
        "each span is attached to its task"
    );
}

#[test]
fn a_rollback_target_is_named_or_read_and_never_the_current_or_missing() {
    use crate::app::{rollback_target, rollback_version_known, RollbackSource};
    let ev = |vl: &str| crate::aws::Event {
        at: None,
        env: "e".into(),
        application: "a".into(),
        message: "Environment update completed successfully.".into(),
        severity: "INFO".into(),
        version_label: Some(vl.into()),
    };
    let events = [ev("build-3"), ev("build-2")];
    assert_eq!(
        rollback_target("e", "build-3", None, &events),
        Ok(("build-2".into(), RollbackSource::Events))
    );
    assert_eq!(
        rollback_target("e", "build-3", Some("build-1"), &[]),
        Ok(("build-1".into(), RollbackSource::Named))
    );
    assert!(rollback_target("e", "build-3", Some("build-3"), &[])
        .is_err_and(|e| e.contains("already the deployed")));
    assert!(rollback_target("e", "build-3", None, &[ev("build-3")])
        .is_err_and(|e| e.contains("no earlier version")));
    let versions = [crate::aws::AppVersion {
        label: "build-2".into(),
        description: String::new(),
        created: None,
    }];
    assert!(rollback_version_known("a", "build-2", &versions).is_ok());
    assert!(rollback_version_known("a", "gone", &versions)
        .is_err_and(|e| e.contains("'gone' does not exist for application 'a'")));
}

/// The exact lineage body, and both zero cases: a deploy with a single
/// event took no measurable time and gets no "took" line, and two
/// deploys stamped the same instant get no "Δ since previous".
#[test]
fn format_lineage_omits_zero_spans_and_gaps() {
    let ts = |h, mi| {
        jiff::civil::datetime(2026, 5, 24, h, mi, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
    };
    let mk = |t, vl: &str| crate::aws::Event {
        at: Some(t),
        env: "e".into(),
        application: "a".into(),
        message: "deploy event".into(),
        severity: "INFO".into(),
        version_label: Some(vl.into()),
    };
    let evs = vec![
        mk(ts(12, 5), "build-9"),
        mk(ts(12, 0), "build-9"),
        mk(ts(10, 0), "build-8"),
        mk(ts(10, 0), "build-7"),
    ];
    assert_eq!(
        crate::app::format_lineage("prod", &evs),
        "Deploy lineage — prod\n\
         3 deploy(s), newest first.  Δ = gap between deploy starts.\n\n\
         \x20 ▸ 2026-05-24 12:00:00Z  build-9\n\
         \x20      took 5m\n\
         \x20      Δ 2h since previous deploy\n\n\
         \x20 ▸ 2026-05-24 10:00:00Z  build-8\n\n\
         \x20 ▸ 2026-05-24 10:00:00Z  build-7\n\n\
         esc / q to close"
    );
}

/// An App whose home client answers EB calls from `rules`.
fn app_with_eb(rules: &[&aws_smithy_mocks::Rule]) -> App {
    let sdk = aws_config::SdkConfig::builder()
        .region(aws_config::Region::new("us-east-1"))
        .behavior_version(aws_config::BehaviorVersion::latest())
        .build();
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        rules
    );
    let client = crate::aws::AwsClient::for_tests(
        eb,
        aws_sdk_sqs::Client::new(&sdk),
        aws_sdk_cloudwatch::Client::new(&sdk),
        aws_sdk_cloudwatchlogs::Client::new(&sdk),
        aws_sdk_s3::Client::new(&sdk),
        aws_sdk_ec2::Client::new(&sdk),
    );
    App::for_tests(client, crate::config::parse(""))
}

/// The Applications view's "latest version" column: each app's newest
/// version label and when it was created, from its version list.
#[tokio::test]
async fn each_application_gets_its_newest_version() {
    use aws_sdk_elasticbeanstalk::operation::describe_application_versions::DescribeApplicationVersionsOutput;
    use aws_sdk_elasticbeanstalk::types::ApplicationVersionDescription;
    let versions =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_application_versions)
            .match_requests(|r| r.application_name() == Some("shop"))
            .then_output(|| {
                let v = |label: &str, secs: i64| {
                    ApplicationVersionDescription::builder()
                        .version_label(label)
                        .date_created(aws_smithy_types::DateTime::from_secs(secs))
                        .build()
                };
                DescribeApplicationVersionsOutput::builder()
                    .application_versions(v("build-2", 1_779_876_000))
                    .application_versions(v("build-1", 1_779_000_000))
                    .build()
            });
    let mut app = app_with_eb(&[&versions]);
    app.caches.applications = vec![crate::aws::Application {
        name: "shop".into(),
        description: String::new(),
        date_created: None,
        date_updated: None,
        version_count: 2,
        templates: Vec::new(),
        latest_version_label: None,
        latest_version_created: None,
    }];
    while app.msg_rx.try_recv().is_ok() {}
    app.spawn_app_latest_versions();
    let results = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            if let AppMsg::AppLatestVersions { results, .. } =
                app.msg_rx.recv().await.expect("a result")
            {
                return results;
            }
        }
    })
    .await
    .expect("the latest versions arrive");
    assert_eq!(
        results,
        vec![(
            "shop".to_string(),
            Some("build-2".to_string()),
            Some(jiff::Timestamp::constant(1_779_876_000, 0))
        )]
    );
}

/// `:event-tail` opens its overlay, then delivers the first batch
/// oldest-first, as the ring buffer appends.
#[tokio::test]
async fn the_event_tail_opens_and_delivers_its_first_batch() {
    use aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput;
    use aws_sdk_elasticbeanstalk::types::EventDescription;
    let events = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_events)
        .then_output(|| {
            let e = |msg: &str, secs: i64| {
                EventDescription::builder()
                    .environment_name("api-prod")
                    .message(msg)
                    .event_date(aws_smithy_types::DateTime::from_secs(secs))
                    .build()
            };
            DescribeEventsOutput::builder()
                .events(e("newer", 1_779_876_060))
                .events(e("older", 1_779_876_000))
                .build()
        });
    let mut app = app_with_eb(&[&events]);
    while app.msg_rx.try_recv().is_ok() {}
    app.spawn_event_tail();
    let (opened, batch) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        let mut opened = false;
        loop {
            match app.msg_rx.recv().await.expect("a message") {
                AppMsg::EventTailOpened { .. } => opened = true,
                AppMsg::EventTailEvents { result, .. } => return (opened, result),
                _ => {}
            }
        }
    })
    .await
    .expect("the first batch arrives");
    assert!(opened, "the overlay opens before the first batch");
    let messages: Vec<String> = batch
        .expect("events")
        .into_iter()
        .map(|e| e.message)
        .collect();
    assert_eq!(messages, vec!["older".to_string(), "newer".to_string()]);
}
