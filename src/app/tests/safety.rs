//! Rule for every mutating path — `deny_write`, read-only,
//! the freeze window, and the tables that pin which commands write.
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
fn confirm_in_red_covers_terminate_and_ssm_run() {
    // Terminate has been destructive since 0.6; SsmRun added in
    // 0.17.3 — operator-explicit shell exec across instances is
    // treat-as-write and the modal renders red so the visual cue
    // matches the intent.
    assert!(Action::Terminate.confirm_in_red());
    assert!(Action::SsmRun.confirm_in_red());
    // Every other variant stays non-destructive. Exhaustive list
    // (0.17.4 — code-review flagged the previous Capacity/Clone/
    // Upgrade/Abort/Config*/TerminateInstance gap) so a future
    // accidental destructive() flip is caught here.
    assert!(!Action::Rebuild.confirm_in_red());
    assert!(!Action::RestartAppServer.confirm_in_red());
    assert!(!Action::SwapCnames.confirm_in_red());
    assert!(!Action::Deploy.confirm_in_red());
    assert!(!Action::UpgradePlatform.confirm_in_red());
    assert!(!Action::Clone.confirm_in_red());
    assert!(!Action::Scale.confirm_in_red());
    assert!(!Action::Capacity.confirm_in_red());
    assert!(!Action::AbortUpdate.confirm_in_red());
    assert!(!Action::ConfigSave.confirm_in_red());
    assert!(!Action::ConfigDelete.confirm_in_red());
    assert!(!Action::ConfigApply.confirm_in_red());
    assert!(!Action::TerminateInstance.confirm_in_red());
}

#[test]
fn deny_write_refuses_in_demo_mode_even_when_not_read_only() {
    let mut app = test_app();
    app.demo_mode = true;
    // Sanity: not in read-only mode otherwise.
    assert!(!app.read_only);
    let denied = app.deny_write(&home_key("any-env"), "rebuild");
    assert!(denied, "demo mode must deny writes");
    let err = app
        .error_message
        .as_deref()
        .expect("demo-mode deny_write should set error_message");
    assert!(
        err.contains("demo mode"),
        "expected demo-mode reason in toast, got: {err}"
    );
    // No safety pin → no "would also refuse" suffix.
    assert!(
        !err.contains("would also refuse"),
        "no pin configured → no compose suffix, got: {err}"
    );
}

#[test]
fn deny_write_demo_mode_composes_pin_reason_in_toast() {
    // Operators iterating on `safety_envs` in `--demo` to validate
    // their config wording should see BOTH the demo refusal AND
    // the pin reason — without this they'd have to exit demo to
    // confirm the pin is wired (0.17.4 review finding).
    let mut app = test_app();
    app.demo_mode = true;
    app.cfg.safety_envs.insert("prod-eu-1".into(), true);
    let denied = app.deny_write(&home_key("prod-eu-1"), "rebuild");
    assert!(denied);
    let err = app.error_message.as_deref().unwrap();
    assert!(err.contains("demo mode"), "got: {err}");
    assert!(
        err.contains("would also refuse"),
        "expected pin compose suffix, got: {err}"
    );
    assert!(
        err.contains("safety.envs.prod-eu-1"),
        "expected pin source in suffix, got: {err}"
    );
}

#[test]
fn deny_write_allows_writes_when_not_demo_and_not_read_only() {
    let mut app = test_app();
    // demo_mode is false by default in test_app.
    let denied = app.deny_write(&home_key("any-env"), "rebuild");
    assert!(!denied, "non-demo non-readonly path must allow writes");
    assert!(
        app.error_message.is_none(),
        "no error toast on allowed write, got: {:?}",
        app.error_message
    );
}

#[tokio::test]
async fn rollback_to_label_opens_confirm_for_named_label() {
    // `:rollback --to LABEL` skips the snapshot+event-scan
    // detection and routes straight to the deploy confirm. Pins
    // that the operator's explicit choice wins over any captured
    // snapshot.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Red")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    // Snapshot exists with a DIFFERENT label; --to must override.
    app.deploy_snapshots.insert(
        home_key("prod"),
        DeploySnapshot {
            previous_version_label: "build-snap".into(),
            taken_at: jiff::Timestamp::now(),
        },
    );
    app.execute_command("rollback --to build-820");
    // Confirm modal opened with the operator-named label.
    match &app.action_flow {
        Some(ActionFlow::Confirm(modal)) => {
            assert_eq!(modal.params.deploy_version.as_deref(), Some("build-820"));
            // No watchdog when --auto-rollback wasn't passed.
            assert!(modal.params.auto_rollback_secs.is_none());
        }
        _ => panic!("expected confirm modal open"),
    }
}

#[tokio::test]
async fn freeze_deploys_blocks_writes_with_reason_surfaced() {
    // Operator dispatches `:freeze-deploys incident #1234` →
    // every destructive action refuses, with the reason
    // surfaced in the toast. Same gate as the read-only pins
    // but more visible (the reason is operator-supplied).
    let mut app = test_app();
    app.execute_command("freeze-deploys incident #1234");
    assert!(app.deploy_freeze.is_some(), "freeze should be set");
    assert!(
        app.is_read_only_for("any-env"),
        "freeze must block every env"
    );
    let reason = app.read_only_reason("any-env").unwrap_or_default();
    assert!(
        reason.contains("deploys frozen") && reason.contains("incident #1234"),
        "expected reason to surface, got: {reason}"
    );
}

/// The TUI's two declares follow the rule `freeze_fleet` and `ebman
/// freeze` do: a reason that is not one short line is refused, with
/// nothing frozen and no incident started. Asserted on the rendered
/// message, which is one line.
#[tokio::test]
async fn the_tui_refuses_a_freeze_reason_that_is_not_one_short_line() {
    let long = "x".repeat(crate::freeze::REASON_MAX + 1);
    let mut app = test_app();
    app.execute_command(&format!("freeze-deploys {long}"));
    assert!(app.deploy_freeze.is_none());
    let err = app.error_message.clone().unwrap_or_default();
    assert!(
        err.starts_with("freeze not set: the reason is over 200"),
        "{err}"
    );

    let mut app = test_app();
    app.execute_command("freeze-deploys db\u{202E}failover");
    assert!(app.deploy_freeze.is_none());
    let err = app.error_message.clone().unwrap_or_default();
    assert!(err.contains("one-line status bar"), "{err}");
    assert_no_run_on_spaces(&err);

    // The headline as the freeze stores it ("incident: …"), so 191
    // characters is one too many.
    let mut app = test_app();
    app.execute_command(&format!("incident START \"{}\"", "x".repeat(191)));
    assert!(app.incident.is_none() && app.deploy_freeze.is_none());
    let err = app.error_message.clone().unwrap_or_default();
    assert!(
        err.starts_with("incident not started: the headline"),
        "{err}"
    );
    app.execute_command(&format!("incident START \"{}\"", "x".repeat(190)));
    assert!(app.incident.is_some() && app.deploy_freeze.is_some());
}

#[tokio::test]
async fn freeze_deploys_with_no_reason_still_blocks() {
    // Reason is optional — empty-reason freeze still blocks
    // but the toast wording shifts.
    let mut app = test_app();
    app.execute_command("freeze-deploys");
    assert!(app.deploy_freeze.is_some());
    let reason = app.read_only_reason("env").unwrap_or_default();
    assert!(
        reason.contains("deploys frozen") && !reason.contains(": "),
        "no-reason wording shouldn't include `: <reason>`, got: {reason}"
    );
}

#[tokio::test]
async fn thaw_deploys_clears_the_freeze() {
    let mut app = test_app();
    app.execute_command("freeze-deploys testing");
    assert!(app.deploy_freeze.is_some());
    app.execute_command("thaw-deploys");
    assert!(app.deploy_freeze.is_none(), "thaw should clear freeze");
    assert!(
        !app.is_read_only_for("env"),
        "thaw must restore writes (no other locks set in this test)"
    );
}

#[tokio::test]
async fn freeze_overrides_per_env_pin_in_read_only_reason() {
    // When BOTH a freeze AND a per-env safety pin are active,
    // the freeze reason wins in the toast — it's the more-
    // recent operator gesture and the more informative message.
    let mut app = test_app();
    app.cfg.safety_envs.insert("prod".into(), true);
    app.execute_command("freeze-deploys incident");
    let reason = app.read_only_reason("prod").unwrap_or_default();
    assert!(
        reason.contains("deploys frozen"),
        "freeze reason must win over per-env pin, got: {reason}"
    );
}

#[tokio::test]
async fn incident_start_freezes_and_end_thaws() {
    let mut app = test_app();
    app.execute_command("incident START \"checkout 5xx spike\"");
    assert!(app.incident.is_some(), "incident should be active");
    assert!(app.deploy_freeze.is_some(), "START must set the freeze");
    assert!(
        app.is_read_only_for("any-env"),
        "incident freeze blocks every env"
    );
    let reason = app.read_only_reason("any-env").unwrap_or_default();
    assert!(
        reason.contains("incident: checkout 5xx spike"),
        "freeze reason carries the headline, got: {reason}"
    );
    app.execute_command("incident END");
    assert!(app.incident.is_none(), "END clears the incident");
    assert!(app.deploy_freeze.is_none(), "END thaws deploys");
    let status = app.status_message.clone().unwrap_or_default();
    assert!(
        status.contains("incident closed") && status.contains("checkout 5xx spike"),
        "END summary names the incident, got: {status}"
    );
}

#[tokio::test]
async fn promote_env_opens_deploy_confirm_on_target_with_sources_version() {
    // `:promote-env staging prod` takes staging's current
    // version_label, opens the deploy confirm on PROD (not the
    // selected env), and threads the label as deploy_version.
    let mut app = test_app();
    let mut staging = mk_env("staging", "shop", "Web", "Green");
    staging.version_label = "build-900".into();
    let mut prod = mk_env("prod", "shop", "Web", "Green");
    prod.version_label = "build-820".into();
    app.environments = vec![staging, prod];
    app.rebuild_view();
    // Cursor is on staging — the modal must still target prod
    // because the command names target explicitly, not via the
    // table cursor.
    app.table_state.select(Some(0));
    app.execute_command("promote-env staging prod");
    match &app.action_flow {
        Some(ActionFlow::Confirm(modal)) => {
            assert_eq!(modal.target_env, "prod");
            assert_eq!(modal.params.deploy_version.as_deref(), Some("build-900"));
            assert!(matches!(modal.action, Action::Deploy));
        }
        _ => panic!("expected confirm modal open on target"),
    }
}

#[tokio::test]
async fn handle_confirm_modal_lint_stuffs_issues_into_modal() {
    // After spawn_confirm_lint emits its message, the handler
    // clears the loading flag and stores the issues vec.
    // Modal renders Warn+ as inline warnings on the next draw.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("deploy build-900");
    // Empty issues — handler still clears the loading flag.
    app.handle_msg(AppMsg::Preflight {
        gen: app.generation,
        key: EnvKey::new("us-east-1", "prod"),
        ticket: preflight_ticket(&app, |p| p.lint.ticket_in_flight()),
        answer: PreflightAnswer::Lint {
            issues: vec![],
            not_run: vec![],
        },
    });
    match &app.action_flow {
        Some(ActionFlow::Confirm(modal)) => {
            assert!(
                !modal.preflight.lint.in_flight(),
                "loading flag should clear"
            );
            assert_eq!(
                modal.preflight.lint.ready().map(|l| l.issues.len()),
                Some(0)
            );
        }
        _ => panic!("expected confirm modal open"),
    }
}

/// A lint that could not run reaches the modal as a reason, not as an
/// empty issue list.
///
/// The pre-deploy lint turned a failed option fetch into
/// `Vec::new()` — and an empty list renders as nothing, which is also
/// how a clean env renders. So "could not check" and "checked, clean"
/// looked identical immediately before a deploy.
#[tokio::test]
async fn a_lint_that_could_not_run_reaches_the_modal_as_a_reason() {
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("deploy build-900");
    app.handle_msg(AppMsg::Preflight {
        gen: app.generation,
        key: EnvKey::new("us-east-1", "prod"),
        ticket: preflight_ticket(&app, |p| p.lint.ticket_in_flight()),
        answer: PreflightAnswer::Lint {
            issues: vec![],
            not_run: vec![crate::lint::inputs::CoverageGap::whole_lint(
                "prod",
                "DescribeConfigurationSettings failed: AccessDenied",
            )],
        },
    });
    match &app.action_flow {
        Some(ActionFlow::Confirm(modal)) => {
            assert!(!modal.preflight.lint.in_flight());
            assert_eq!(
                modal.preflight.lint.ready().unwrap().not_run[0].to_string(),
                "lint could not run: DescribeConfigurationSettings failed: AccessDenied"
            );
        }
        _ => panic!("expected confirm modal open"),
    }
}

#[tokio::test]
async fn handle_confirm_modal_lint_drops_stale_target_results() {
    // If the operator opens a deploy on prod, closes it, then
    // opens a deploy on staging, the in-flight prod lint result
    // shouldn't land on the staging modal. Handler guards on
    // `modal.target_env == env_name`.
    let mut app = test_app();
    app.environments = vec![
        mk_env("prod", "shop", "Web", "Green"),
        mk_env("staging", "shop", "Web", "Green"),
    ];
    app.rebuild_view();
    // Open modal on staging.
    app.table_state.select(Some(1));
    app.execute_command("deploy build-900");
    // Late-arriving lint result for prod — should be dropped. It
    // carries the open modal's own ticket, so only the env check can
    // drop it.
    app.handle_msg(AppMsg::Preflight {
        gen: app.generation,
        key: EnvKey::new("us-east-1", "prod"),
        ticket: preflight_ticket(&app, |p| p.lint.ticket_in_flight()),
        answer: PreflightAnswer::Lint {
            issues: vec![crate::lint::Issue {
                rule_id: "EBL001".into(),
                severity: crate::lint::Severity::Warn,
                env_name: Some("prod".into()),
                title: "stale".into(),
                detail: "stale".into(),
                suggestion: None,
                fields: Default::default(),
            }],
            not_run: vec![],
        },
    });
    match &app.action_flow {
        Some(ActionFlow::Confirm(modal)) => {
            // The lint should still be in flight (we never
            // applied the stale result).
            assert!(
                modal.preflight.lint.in_flight(),
                "loading flag must stay true on stale result"
            );
            assert!(
                modal.preflight.lint.ready().is_none(),
                "stale result must not populate"
            );
        }
        _ => panic!("expected confirm modal open"),
    }
}

#[tokio::test]
async fn is_read_only_for_layers_global_env_and_account() {
    // Global toggle wins over everything — even an env not in the
    // pin map.
    let mut app = test_app();
    app.read_only = true;
    assert!(app.is_read_only_for("any-env"));
    assert!(app.read_only_reason("any-env").unwrap().contains("global"));

    // Global off + per-env pin → that one env is locked, others
    // aren't.
    let mut app = test_app();
    app.cfg.safety_envs.insert("poly-prod".into(), true);
    app.cfg.safety_envs.insert("poly-staging".into(), false);
    assert!(app.is_read_only_for("poly-prod"));
    assert!(!app.is_read_only_for("poly-staging"));
    assert!(!app.is_read_only_for("poly-dev"));
    assert!(app
        .read_only_reason("poly-prod")
        .unwrap()
        .contains("safety.envs.poly-prod"));

    // Global off + per-account pin → every env in that profile is
    // locked.
    let mut app = test_app();
    app.context.profile = Some("prod-acct".into());
    app.cfg.safety_accounts.insert("prod-acct".into(), true);
    assert!(app.is_read_only_for("any-env"));
    assert!(app
        .read_only_reason("any-env")
        .unwrap()
        .contains("safety.accounts.prod-acct"));
    // Switching profile away clears the lock.
    app.context.profile = Some("dev-acct".into());
    assert!(!app.is_read_only_for("any-env"));

    // Nothing pinned → unlocked + reason is None.
    let app = test_app();
    assert!(!app.is_read_only_for("any-env"));
    assert!(app.read_only_reason("any-env").is_none());
}

#[tokio::test]
async fn deny_write_batch_refuses_when_any_selected_env_is_pinned() {
    // Regression: pre-fix, cmd_batch_* gated only on the global
    // `read_only` flag, so a per-env safety pin (safety.envs.X) was
    // silently bypassed for batch ops. deny_write_batch must refuse
    // the whole batch if ANY selected env is pinned.
    let mut app = test_app();
    app.cfg.safety_envs.insert("prod-web".into(), true);
    let selection = vec![home_key("staging-web"), home_key("prod-web")];
    assert!(
        app.deny_write_batch(&selection, "batch action"),
        "a pinned env in the selection must refuse the batch"
    );
    let msg = app.error_message.clone().unwrap();
    // Names the locked env + the safety.envs source.
    assert!(msg.contains("prod-web"), "got: {msg}");
    assert!(msg.contains("safety.envs.prod-web"), "got: {msg}");
    // Refuse-all: the unpinned env is NOT quietly let through.
    assert!(msg.contains("1 of 2"), "got: {msg}");
}

#[tokio::test]
async fn deny_write_batch_allows_when_no_env_pinned() {
    let mut app = test_app();
    app.cfg.safety_envs.insert("other-env".into(), true); // not in selection
    let selection = vec![home_key("staging-web"), home_key("dev-web")];
    assert!(
        !app.deny_write_batch(&selection, "batch action"),
        "no selected env pinned → batch proceeds"
    );
    assert!(app.error_message.is_none());
}

#[tokio::test]
async fn deny_write_batch_global_flag_uses_fleet_message_not_per_env_list() {
    // The env-independent gates (global read-only / freeze / demo)
    // should still produce their familiar whole-fleet toast rather
    // than enumerating envs.
    let mut app = test_app();
    app.read_only = true;
    let selection = vec![home_key("a"), home_key("b")];
    assert!(app.deny_write_batch(&selection, "batch action"));
    let msg = app.error_message.clone().unwrap();
    assert!(msg.contains("read-only mode"), "got: {msg}");
    // Not the per-env "N of M …" shape.
    assert!(!msg.contains(" of "), "got: {msg}");
}

#[tokio::test]
async fn render_greens_type_to_confirm_only_on_exact_match() {
    // Styled-harness demo: the type-to-confirm field turns green only
    // when the typed text exactly matches the target env name.
    let mut app = test_app();
    // Red env behind the modal so the only green on screen can come
    // from the modal's match indicator, not a table health dot.
    app.environments = vec![mk_env("prod", "poly", "Web", "Red")];
    app.rebuild_view();
    app.mode = Mode::Action;
    let mut modal = mk_modal(Action::Terminate, "prod");
    modal.kind = ConfirmKind::TypeName;

    // Differential count so constant green chrome (header) doesn't
    // confound the check: the exact match must add green cells (the
    // typed field + enter hint) over the partial-match baseline.
    let theme = app.theme.clone();
    modal.typed = "pro".into();
    app.action_flow = Some(ActionFlow::Confirm(modal.clone()));
    let no_match_green = count_fg(&render_buf(&mut app, 120, 30), theme.health_green);

    modal.typed = "prod".into();
    app.action_flow = Some(ActionFlow::Confirm(modal));
    let matched_green = count_fg(&render_buf(&mut app, 120, 30), theme.health_green);

    assert!(
        matched_green > no_match_green,
        "exact type-to-confirm match should paint more green than a partial match \
             (matched={matched_green}, no_match={no_match_green})"
    );
}

#[tokio::test]
async fn every_write_command_is_refused_in_read_only_mode() {
    for cmd in WRITE_COMMANDS.iter().chain(APPLICATION_SCOPED_WRITES) {
        let mut app = read_only_app_with_env();
        app.execute_command(cmd);
        let err = app.error_message.as_deref().unwrap_or_default();
        assert!(
            err.contains("read-only mode"),
            ":{cmd} was not refused by the safety gate — got {err:?}\n\
             (a write that doesn't reach `deny_write` ignores --deny-write \
             and safety.envs.*.read_only)"
        );
    }
}

#[tokio::test]
async fn an_application_scoped_write_still_honours_the_global_toggle() {
    // It can't match a per-env pin — there's no single env — so the
    // global toggle is the only thing standing in front of it.
    for cmd in APPLICATION_SCOPED_WRITES {
        let mut app = read_only_app_with_env();
        app.execute_command(cmd);
        let err = app.error_message.as_deref().unwrap_or_default();
        assert!(err.contains("read-only mode"), ":{cmd} — got {err:?}");
    }
}

#[tokio::test]
async fn every_write_command_is_refused_by_a_per_env_safety_pin() {
    // The global toggle and the per-env pin are separate paths through
    // `is_read_only_for`; a command could honour one and not the other.
    for cmd in WRITE_COMMANDS {
        let mut app = read_only_app_with_env();
        app.read_only = false;
        app.cfg.safety_envs.insert("api-prod".into(), true);
        app.execute_command(cmd);
        let err = app.error_message.as_deref().unwrap_or_default();
        assert!(
            err.contains("safety.envs"),
            ":{cmd} ignored the per-env safety pin — got {err:?}"
        );
    }
}

#[tokio::test]
async fn every_batch_write_is_refused_in_read_only_mode() {
    for cmd in BATCH_WRITE_COMMANDS {
        let mut app = read_only_app_with_env();
        // Bulk ops act on the space-multi-selected set.
        app.multi_selected = [home_key("api-prod")].into_iter().collect();
        app.execute_command(cmd);
        let err = app.error_message.as_deref().unwrap_or_default();
        assert!(
            err.contains("read-only"),
            ":{cmd} was not refused by the batch safety gate — got {err:?}"
        );
    }
}

#[tokio::test]
async fn every_batch_write_is_refused_when_one_member_is_pinned() {
    // The point of `deny_write_batch`: a batch is refused if ANY member
    // is pinned, not just if all of them are. A batch that skipped the
    // pinned env and wrote to the rest would be worse than refusing.
    for cmd in BATCH_WRITE_COMMANDS {
        let mut app = read_only_app_with_env();
        app.environments = vec![
            mk_env("api-prod", "poly", "Web", "Green"),
            mk_env("api-staging", "poly", "Web", "Green"),
        ];
        app.rebuild_view();
        app.table_state.select(Some(0));
        app.read_only = false;
        // Only ONE of the two is pinned.
        app.cfg.safety_envs.insert("api-prod".into(), true);
        app.multi_selected = [home_key("api-prod"), home_key("api-staging")]
            .into_iter()
            .collect();
        app.execute_command(cmd);
        let err = app.error_message.as_deref().unwrap_or_default();
        assert!(
            err.contains("safety.envs"),
            ":{cmd} wrote to a batch containing a pinned env — got {err:?}"
        );
    }
}

// --- the destructive commands actually route --------------------------
//
// From the 131-command dispatch sweep: each of these could be turned
// into a no-op and the whole suite stayed green. The safety tests pin
// the 29 declared WRITE_COMMANDS, but those are the option-setting ones
// that gate inside their own handler. The confirm-modal actions —
// restart, rebuild, terminate, stop, start — were pinned by nothing, so
// a broken or renamed dispatch arm would silently do nothing at all.

#[tokio::test]
async fn the_confirm_modal_commands_arm_the_right_action() {
    for (cmd, expected) in [
        ("restart", Action::RestartAppServer),
        ("rebuild", Action::Rebuild),
        ("stop", Action::Scale),
        ("start", Action::Scale),
    ] {
        let mut app = test_app();
        app.environments = vec![mk_env("api-prod", "poly", "Web", "Green")];
        app.view.invalidate();
        app.rebuild_view();
        app.table_state.select(Some(0));

        app.execute_command(cmd);

        let Some(ActionFlow::Confirm(modal)) = app.action_flow.as_ref() else {
            panic!(
                ":{cmd} armed no confirm modal at all (error: {:?})",
                app.error_message
            );
        };
        assert_eq!(modal.action, expected, ":{cmd} armed the wrong action");
        assert_eq!(
            modal.target_env, "api-prod",
            ":{cmd} aimed at the wrong env"
        );
        assert_eq!(app.mode, Mode::Action, ":{cmd} left the mode behind");
    }
}

#[tokio::test]
async fn terminate_routes_to_the_strict_typed_name_guard() {
    // Terminate deliberately does NOT use the Y/N confirm the others
    // do — it goes through the action menu so the operator has to type
    // the env name. That difference is the whole safety story for the
    // one irreversible action, and nothing pinned it.
    let mut app = test_app();
    app.environments = vec![mk_env("api-prod", "poly", "Web", "Green")];
    app.view.invalidate();
    app.rebuild_view();
    app.table_state.select(Some(0));

    app.execute_command("terminate");

    let Some(ActionFlow::Confirm(modal)) = app.action_flow.as_ref() else {
        panic!(
            ":terminate armed no confirm at all (error: {:?})",
            app.error_message
        );
    };
    assert_eq!(modal.action, Action::Terminate);
    assert_eq!(modal.target_env, "api-prod");
    assert_eq!(
        modal.kind,
        ConfirmKind::TypeName,
        ":terminate must demand the typed env name, not a Y/N"
    );
}

#[tokio::test]
async fn destructive_commands_still_refuse_under_deny_write() {
    // The routing tests above arm a modal; this pins that the same
    // route still refuses when writes are denied. Without it, a fix to
    // routing could quietly bypass the gate and both other tests would
    // still pass.
    for cmd in ["restart", "rebuild", "terminate", "stop", "start"] {
        let mut app = read_only_app_with_env();
        app.execute_command(cmd);
        assert!(
            app.action_flow.is_none(),
            ":{cmd} armed an action despite --deny-write"
        );
        assert!(
            app.error_message.is_some(),
            ":{cmd} refused silently — the operator needs to be told"
        );
    }
}

// --- the mutating commands the write tables never listed -------------
//
// From the 131-command dispatch sweep. `WRITE_COMMANDS` pins the
// option-setting commands — the ones with no `deny_write` of their own.
// Everything that gates *inside* its own handler was therefore in no
// list at all, so nothing pinned that it kept doing so. All of these
// were verified to refuse before being listed here; none of them was a
// hole, but none of them was pinned either.

#[tokio::test]
async fn every_gated_command_is_refused_in_read_only_mode() {
    for cmd in GATED_COMMANDS {
        let mut app = read_only_app_with_env();
        app.execute_command(cmd);
        let err = app.error_message.as_deref().unwrap_or_default();
        assert!(
            err.contains("read-only mode"),
            ":{cmd} was not refused by the safety gate — got {err:?}"
        );
    }
}

#[tokio::test]
async fn swap_is_refused_in_read_only_mode() {
    // Needs a second env in the same application, or it is turned away
    // on the argument before the gate is ever consulted — which is what
    // made it look ungated on first inspection.
    let mut app = read_only_app_with_env();
    app.environments
        .push(mk_env("api-staging", "poly", "Web", "Green"));
    app.view.invalidate();
    app.rebuild_view();
    app.table_state.select(Some(0));

    app.execute_command("swap api-staging");
    let err = app.error_message.as_deref().unwrap_or_default();
    assert!(err.contains("read-only mode"), ":swap got {err:?}");
}

#[tokio::test]
async fn ssm_run_is_refused_in_read_only_mode() {
    // Same shape: it needs cached instances from an open Detail pane
    // before it reaches the gate.
    let mut app = read_only_app_with_env();
    app.open_detail();
    if let Some(d) = app.detail.as_mut() {
        d.instances = vec![crate::aws::Instance {
            id: "i-0abc".into(),
            health: "Ok".into(),
            color: "Green".into(),
            causes: Vec::new(),
            instance_type: "t3.medium".into(),
            availability_zone: "eu-west-2a".into(),
            launched_at: None,
            app_stats: None,
        }];
    }

    app.execute_command("ssm-run uptime");
    let err = app.error_message.as_deref().unwrap_or_default();
    assert!(err.contains("read-only mode"), ":ssm-run got {err:?}");
}

/// `safety.envs.NAME.read_only` must protect an env from being swapped
/// INTO, not just out of.
///
/// A CNAME swap rewrites BOTH environments' DNS, so it is a write to the
/// target as much as to the source. But the only `deny_write` on this
/// path was in `open_action_menu`, against the *selected* env — and the
/// target is chosen afterwards, from a picker. So a pin on `green` did
/// nothing if you selected `blue` first and swapped towards it.
///
/// This drives the real flow — open the menu on the unpinned env, pick
/// the pinned one — rather than calling `deny_write` directly, which
/// would only prove the gate function works and not that anything calls
/// it. The first version of this test made exactly that mistake and
/// passed against the unfixed code.
#[tokio::test]
async fn a_read_only_env_cannot_be_swapped_into() {
    let mut app = test_app();
    app.environments = vec![
        mk_env("blue", "shop", "WebServer", "Green"),
        mk_env("green", "shop", "WebServer", "Green"),
    ];
    app.rebuild_view();
    app.cfg.safety_envs.insert("green".into(), true);
    assert!(app.is_read_only_for("green"), "the pin must be in effect");
    assert!(!app.is_read_only_for("blue"), "the source is writable");

    // Select the UNPINNED env; the menu opens because only it is checked.
    app.table_state.select(Some(0));
    assert!(app.open_action_menu(), "`blue` is writable");
    app.advance_action_flow(crate::app::Action::SwapCnames);

    // The picker should be offering `green` as the swap target.
    let picking = matches!(
        app.action_flow,
        Some(crate::app::ActionFlow::SwapTarget { .. })
    );
    assert!(picking, "swap opens a target picker");

    // Choose it. This is the moment the target becomes known.
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);

    // It must NOT have reached a confirm modal.
    let confirmed = matches!(app.action_flow, Some(crate::app::ActionFlow::Confirm(_)));
    assert!(
        !confirmed,
        "a swap INTO a read-only env must be refused before the confirm \
         modal, not dispatched"
    );
    let msg = app
        .error_message
        .clone()
        .or_else(|| app.status_message.clone())
        .unwrap_or_default();
    assert!(
        msg.contains("green"),
        "the refusal must name the pinned env so the operator knows which \
         pin stopped it, got: {msg:?}"
    );
}

/// The command path has the same hole as the picker path, so it needs
/// the same gate. `:swap TARGET` routes through
/// `open_parameterised_action`, which checks the env it was handed —
/// the SOURCE — and never looked at the target.
///
/// Separate test from the picker one because they are separate entry
/// points into the same write, and fixing one is exactly how the other
/// gets left behind.
#[tokio::test]
async fn swap_cnames_command_also_gates_the_target() {
    let mut app = test_app();
    app.environments = vec![
        mk_env("blue", "shop", "WebServer", "Green"),
        mk_env("green", "shop", "WebServer", "Green"),
    ];
    app.rebuild_view();
    app.cfg.safety_envs.insert("green".into(), true);
    app.table_state.select(Some(0)); // `blue` — writable

    app.execute_command("swap green");

    let confirmed = matches!(app.action_flow, Some(crate::app::ActionFlow::Confirm(_)));
    assert!(
        !confirmed,
        "`:swap green` must be refused when `green` is pinned \
         read-only, even though the selected env `blue` is writable"
    );
    let msg = app
        .error_message
        .clone()
        .or_else(|| app.status_message.clone())
        .unwrap_or_default();
    assert!(
        msg.contains("green"),
        "the refusal must name the pinned env, got: {msg:?}"
    );
}

/// The success path of the swap picker, which the refusal tests above do
/// not cover.
///
/// Found by `cargo mutants --in-diff`: deleting `swap_with` from the
/// `ConfirmModal` the picker builds survived the whole suite. The modal
/// would then carry no target, and the dispatch would fall through to
/// "swap target missing" — after the operator had confirmed. Two tests
/// asserted the swap is REFUSED when the target is pinned; none asserted
/// the target actually arrives when it is not.
///
/// Exactly the "a change that adds a distinction must be chased to every
/// call site" rule, turned on the change that added the distinction.
#[tokio::test]
async fn the_swap_picker_carries_its_target_into_the_confirm_modal() {
    let mut app = test_app();
    app.environments = vec![
        mk_env("blue", "shop", "WebServer", "Green"),
        mk_env("green", "shop", "WebServer", "Green"),
    ];
    app.rebuild_view();
    app.table_state.select(Some(0)); // `blue`, neither env pinned

    assert!(app.open_action_menu());
    app.advance_action_flow(crate::app::Action::SwapCnames);
    assert!(
        matches!(
            app.action_flow,
            Some(crate::app::ActionFlow::SwapTarget { .. })
        ),
        "swap opens a target picker"
    );

    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);

    let Some(crate::app::ActionFlow::Confirm(modal)) = &app.action_flow else {
        panic!("choosing a target must open the confirm modal");
    };
    assert_eq!(
        modal.action,
        crate::app::Action::SwapCnames,
        "and it must be the swap it was opened for"
    );
    assert_eq!(
        modal.params.swap_with.as_deref(),
        Some("green"),
        "the chosen target must ride on the modal — without it the dispatch \
         reaches `swap target missing` only after the operator confirms"
    );
    assert_eq!(
        modal.target_env, "blue",
        "and the source must be the selected env, not the picked one"
    );
}

/// `:rollback` must not roll back the env the cursor happens to be on
/// when the result lands.
///
/// `:rollback` fetches the target env's recent events, finds the
/// previously-deployed version, then opens the deploy-confirm modal —
/// and that modal targets the SELECTED env. So if the cursor moved
/// while the fetch was in flight, the modal would offer env A's previous
/// version for deployment to env B. `handle_rollback_target` guards
/// against it and says so in a comment.
///
/// `cargo mutants` found both directions of that guard surviving, so
/// nothing tested it. The generation guard does not help here: the
/// generation only advances on a context switch (profile/region), not on
/// moving the cursor between envs in the same account.
#[tokio::test]
async fn a_rollback_result_does_not_target_whatever_env_is_selected_now() {
    let mut app = test_app();
    app.environments = vec![
        mk_env("api-prod", "shop", "WebServer", "Green"),
        mk_env("worker-prod", "shop", "Worker", "Green"),
    ];
    app.rebuild_view();
    app.table_state.select(Some(0)); // `:rollback` issued for api-prod

    let ev = |vl: Option<&str>| crate::aws::Event {
        at: None,
        env: "api-prod".into(),
        application: "shop".into(),
        message: "New application version was deployed to running EC2 instances.".into(),
        severity: "INFO".into(),
        version_label: vl.map(String::from),
    };
    // Newest first: current is v2, so the prior version is v1.
    let events = vec![ev(Some("v2")), ev(Some("v1"))];

    // The operator moves the cursor while the fetch is in flight.
    app.table_state.select(Some(1)); // now on worker-prod

    let gen = app.generation;
    app.handle_msg(crate::app::AppMsg::RollbackTarget {
        gen,
        env_name: "api-prod".to_string(),
        region: "us-east-1".to_string(),
        current_version: "v2".to_string(),
        result: Ok(events),
    });

    assert!(
        app.action_flow.is_none(),
        "no confirm modal may open: the modal targets the SELECTED env, \
         which is now worker-prod, and this result is about api-prod"
    );
    let msg = app.error_message.clone().unwrap_or_default();
    assert!(
        msg.contains("selection moved"),
        "and the operator must be told why nothing happened, got: {msg:?}"
    );
}

/// The other half: with the cursor still on the target env, the rollback
/// must actually proceed — or the guard above could be "never roll back"
/// and still pass.
#[tokio::test]
async fn a_rollback_result_opens_the_modal_when_the_cursor_stayed_put() {
    let mut app = test_app();
    app.environments = vec![mk_env("api-prod", "shop", "WebServer", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));

    let ev = |vl: Option<&str>| crate::aws::Event {
        at: None,
        env: "api-prod".into(),
        application: "shop".into(),
        message: "New application version was deployed to running EC2 instances.".into(),
        severity: "INFO".into(),
        version_label: vl.map(String::from),
    };
    let gen = app.generation;
    app.handle_msg(crate::app::AppMsg::RollbackTarget {
        gen,
        env_name: "api-prod".to_string(),
        region: "us-east-1".to_string(),
        current_version: "v2".to_string(),
        result: Ok(vec![ev(Some("v2")), ev(Some("v1"))]),
    });

    let Some(crate::app::ActionFlow::Confirm(modal)) = &app.action_flow else {
        panic!("the rollback should open a deploy-confirm modal");
    };
    assert_eq!(modal.target_env, "api-prod");
    assert_eq!(
        modal.params.deploy_version.as_deref(),
        Some("v1"),
        "and it must offer the PREVIOUS version, not the current one"
    );
}

/// The type-the-env-name confirmation must actually compare the text.
///
/// Terminate opens a `ConfirmKind::TypeName` modal: the operator has to
/// type the environment's name and press Enter. `cargo mutants` found
/// THREE survivors on that comparison — the guard replaced with `true`,
/// with `false`, and the `==` flipped to `!=` — so neither direction was
/// tested.
///
/// Replaced with `true` it is the worst outcome in this codebase:
/// pressing Enter with an empty field, or with any text at all,
/// dispatches a terminate. The comment beside it calls the typed-name
/// guard the thing that "already prevents accidental dispatch", with the
/// 5s cancel window as a last-ditch rescue — so this is the primary
/// protection, not the backup.
#[tokio::test]
async fn terminate_requires_the_env_name_typed_exactly() {
    async fn modal_for_terminate() -> App {
        let mut app = test_app();
        app.environments = vec![mk_env("api-prod", "shop", "WebServer", "Green")];
        app.rebuild_view();
        app.table_state.select(Some(0));
        // Via the menu, so `mode` becomes `Mode::Action` — without it the
        // typed characters route to the NORMAL keymap and never reach the
        // confirm field.
        assert!(app.open_action_menu(), "the action menu should open");
        app.advance_action_flow(crate::app::Action::Terminate);
        let Some(crate::app::ActionFlow::Confirm(m)) = &app.action_flow else {
            panic!("terminate should open a confirm modal");
        };
        assert_eq!(
            m.kind,
            crate::app::ConfirmKind::TypeName,
            "terminate must be type-to-confirm, not Y/N"
        );
        app
    }

    // Nothing typed: Enter must not dispatch.
    let mut app = modal_for_terminate().await;
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        app.pending_dispatch.is_none(),
        "Enter on an EMPTY type-to-confirm field must not queue a terminate"
    );
    assert!(app.action_flow.is_some(), "and the modal must stay open");

    // Wrong name: Enter must not dispatch.
    let mut app = modal_for_terminate().await;
    for c in "api-prd".chars() {
        press(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        app.pending_dispatch.is_none(),
        "a MISTYPED env name must not queue a terminate — this is the guard \
         the modal's own comment calls the thing that prevents accidental \
         dispatch"
    );

    // Exact name: Enter dispatches. Without this the guard could be
    // "never confirm" and the two assertions above would still pass.
    let mut app = modal_for_terminate().await;
    for c in "api-prod".chars() {
        press(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        app.pending_dispatch.is_some(),
        "the EXACT env name must confirm, or terminate is unreachable"
    );
    assert!(
        app.action_flow.is_none(),
        "and the modal closes into the cancel window"
    );
}

// ── type-to-confirm gates ─────────────────────────────────────────────
//
// The 2026-08-26 mutation sweep found the DLQ purge's type-the-env-name
// gate completely untested — all three of its mutants survived,
// including `==` flipped to `!=`, which purges when the typed name is
// WRONG. `p` on a DLQ is not recoverable.
//
// The audit that followed found only one other such gate (Terminate),
// and that one was properly covered. But the audit was a one-off, and a
// third gate added tomorrow would ship the same way. This turns it into
// a standing check: every place production compares typed input against
// an expected value is classified here, and a gate has to name the test
// that proves it.

/// What a typed-input comparison is for.
enum TypedUse {
    /// A confirmation gate on an irreversible operation. Names the test
    /// that proves it refuses a near-miss and accepts an exact match.
    Gate(&'static str),
    /// Not a gate — rendering, or a change check. Says why.
    NotAGate(&'static str),
}

/// Confirmation state: every `confirm_*` field DECLARED on a type.
///
/// Added after the guard below let a real one through. Its first version
/// covered only typed confirmations (`X.text() == Y`), which is narrower
/// than its name suggested — the saved-configs delete confirm is a y/n
/// gate, so it sat outside the guard entirely and had every arm
/// survivable, including one where Enter applied a config instead of
/// deleting it. Confirmation state turns out to be consistently named,
/// so it is enumerable after all.
///
/// Keyed `file::field`, because one file can hold several.
const CONFIRM_STATE: &[(&str, TypedUse)] = &[
    (
        "src/mode_dlq.rs::confirm_purge",
        TypedUse::Gate("a_purge_fires_only_when_the_typed_name_matches"),
    ),
    (
        "src/mode_dlq.rs::confirm_delete_id",
        TypedUse::Gate("a_delete_confirm_takes_yes_and_cancels_on_anything_else"),
    ),
    (
        "src/app/types.rs::confirm_delete",
        TypedUse::Gate("a_delete_confirm_can_be_declined_and_ignores_navigation"),
    ),
    (
        "src/mode_detail.rs::config_delete_confirm",
        TypedUse::Gate("x_arms_the_delete_belonging_to_the_focused_tab_and_no_other"),
    ),
    (
        "src/mode_detail.rs::instance_terminate_confirm",
        TypedUse::Gate("x_arms_the_delete_belonging_to_the_focused_tab_and_no_other"),
    ),
    (
        "src/ui/overlays.rs::confirm_delete",
        TypedUse::NotAGate(
            "a render function's parameter, not state — it draws the \
             prompt the gate in app/types.rs owns.",
        ),
    ),
];

/// Every `X.text() == Y` in production. See the note above.
const TYPED_COMPARISONS: &[(&str, TypedUse)] = &[
    (
        "src/app/mode_dlq_handlers.rs",
        TypedUse::Gate("a_purge_fires_only_when_the_typed_name_matches"),
    ),
    (
        "src/app/action_flow.rs",
        TypedUse::Gate("terminate_requires_the_env_name_typed_exactly"),
    ),
    (
        "src/ui/action.rs",
        TypedUse::NotAGate(
            "render only — colours the typed text by whether it matches. \
             The gate it mirrors is action_flow.rs's.",
        ),
    ),
    (
        "src/ui/dlq.rs",
        TypedUse::NotAGate("render only — same mirror for the purge prompt."),
    ),
    (
        "src/app/config_edit.rs",
        TypedUse::NotAGate(
            "change detection, not confirmation: an unedited value is \
             submitted as a no-op rather than refused.",
        ),
    ),
];

#[test]
fn every_confirmation_gate_names_its_test() {
    // 1. The list must cover every comparison in production, so a new
    //    gate cannot be added without being classified.
    let mut found: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        if crate::tests::scan::is_test_path(&path) {
            continue;
        }
        for line in text.lines() {
            if crate::tests::scan::strip_line_comment(line).contains(".text() == ") {
                found.push(path.clone());
            }
        }
    }
    found.sort();
    found.dedup();

    let listed: Vec<&str> = TYPED_COMPARISONS.iter().map(|(p, _)| *p).collect();
    for f in &found {
        assert!(
            listed.contains(&f.as_str()),
            "{f} compares typed input against an expected value and is not \
             classified in TYPED_COMPARISONS. If it gates an irreversible \
             operation it needs a test that refuses a near-miss; if it \
             doesn't, say so there."
        );
    }
    for l in &listed {
        assert!(
            found.contains(&l.to_string()),
            "TYPED_COMPARISONS names {l}, which no longer compares typed \
             input — drop the entry rather than leave it asserting nothing."
        );
    }

    // 2. Every gate's named test must actually exist. A renamed test
    //    would otherwise leave a gate claiming cover it doesn't have.
    let all_tests: String = crate::tests::scan::source_files()
        .into_iter()
        .filter(|(p, _)| crate::tests::scan::is_test_path(p))
        .map(|(_, t)| t)
        .collect();
    for (path, use_) in TYPED_COMPARISONS {
        if let TypedUse::Gate(test_name) = use_ {
            assert!(
                all_tests.contains(&format!("fn {test_name}(")),
                "{path} is a confirmation gate on an irreversible \
                 operation, and the test it names — {test_name} — does not \
                 exist. Either it was renamed, or the gate is uncovered."
            );
        }
    }

    // 3. A "not a gate" claim has to carry a reason. Without this the
    //    payload is decoration — clippy says so, and the cheapest way
    //    to silence this guard would be `NotAGate("")`.
    for (path, use_) in TYPED_COMPARISONS {
        if let TypedUse::NotAGate(why) = use_ {
            assert!(
                why.len() > 20,
                "{path} is classified as not a confirmation gate, which is \
                 the classification that exempts it from needing a test. \
                 Say why in more than a few words: {why:?}"
            );
        }
    }

    // 4. The same three checks for confirmation STATE, which is the
    //    half this guard originally missed.
    let mut found_state: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        if crate::tests::scan::is_test_path(&path) {
            continue;
        }
        for line in text.lines() {
            let t = crate::tests::scan::strip_line_comment(line).trim();
            let Some(rest) = t.strip_prefix("pub ").or(Some(t)) else {
                continue;
            };
            let rest = rest.strip_prefix("pub(crate) ").unwrap_or(rest);
            // BOTH orders. The first version of this scan matched only
            // `confirm_*`, which is how `config_delete_confirm` and
            // `instance_terminate_confirm` — two real gates on
            // irreversible operations — stayed outside a guard whose
            // stated job is "every confirmation field". That is the same
            // mistake this guard's docstring already records making
            // once: a check narrower than its own name.
            //
            // Matched on the field NAME rather than a prefix, so a third
            // convention (`pending_delete_confirmed`, say) would also be
            // caught.
            let name_part = rest.split(':').next().unwrap_or("").trim();
            if !(name_part.starts_with("confirm_") || name_part.ends_with("_confirm")) {
                continue;
            }
            let Some((field, ty)) = rest.split_once(':') else {
                continue;
            };
            // A DECLARATION has a type on the right (`bool`,
            // `Option<String>`); an initialiser has a value (`false`,
            // `None`). Only declarations are the surface.
            let ty = ty.trim().trim_end_matches(',').trim();
            if !(ty == "bool" || ty.starts_with("Option<") || ty.starts_with("String")) {
                continue;
            }
            found_state.push(format!("{path}::{}", field.trim()));
        }
    }
    found_state.sort();
    found_state.dedup();
    assert!(
        found_state.len() >= 5,
        "expected at least five confirmation declarations; found \
         {found_state:?} — the scan is broken"
    );

    let listed_state: Vec<&str> = CONFIRM_STATE.iter().map(|(p, _)| *p).collect();
    for f in &found_state {
        assert!(
            listed_state.contains(&f.as_str()),
            "{f} is confirmation state and is not classified in \
             CONFIRM_STATE. If it gates an irreversible operation it \
             needs a test that the DECLINE path works; if it doesn't, \
             say so there."
        );
    }
    for l in &listed_state {
        assert!(
            found_state.contains(&l.to_string()),
            "CONFIRM_STATE names {l}, which no longer exists — drop it \
             rather than leave it asserting nothing."
        );
    }
    for (path, use_) in CONFIRM_STATE {
        match use_ {
            TypedUse::Gate(test_name) => assert!(
                all_tests.contains(&format!("fn {test_name}(")),
                "{path} is a confirmation gate and the test it names — \
                 {test_name} — does not exist."
            ),
            TypedUse::NotAGate(why) => assert!(
                why.len() > 20,
                "{path} is exempted from needing a test; say why in more \
                 than a few words: {why:?}"
            ),
        }
    }

    // 5. Non-vacuity: at least the two known gates.
    let gates = TYPED_COMPARISONS
        .iter()
        .filter(|(_, u)| matches!(u, TypedUse::Gate(_)))
        .count();
    assert!(
        gates >= 2,
        "expected at least the Terminate and DLQ-purge gates; found {gates}"
    );
}

/// `Ctrl-J` / `Ctrl-K` must not move the swap-target picker.
///
/// `^K` is the command-palette chord, advertised in the footer on every
/// screen. Without the `!CONTROL` guards on these arms it also moves the
/// selection in this picker — so an operator reaching for the palette
/// silently changes which environment they are about to swap production
/// DNS onto, and the next `Enter` acts on it. Both guards were free in
/// the 2026-08-27 sweep.
///
/// Drives the real flow rather than poking `Picker` directly: the point
/// is that the KEY HANDLER honours the guard, not that a picker can move.
#[tokio::test]
async fn ctrl_chords_do_not_move_the_swap_target_picker() {
    let selected = |app: &App| -> Option<String> {
        match app.action_flow.as_ref() {
            Some(crate::app::ActionFlow::SwapTarget { picker, .. }) => picker.selected_value(),
            _ => panic!("not in the swap picker"),
        }
    };
    let open = || {
        let mut app = test_app();
        app.environments = vec![
            mk_env("blue", "shop", "WebServer", "Green"),
            mk_env("green", "shop", "WebServer", "Green"),
            mk_env("amber", "shop", "WebServer", "Green"),
        ];
        app.rebuild_view();
        app.table_state.select(Some(0));
        assert!(app.open_action_menu());
        app.advance_action_flow(crate::app::Action::SwapCnames);
        app
    };

    // Plain j / k / Down / Up move it — the guard must not block the
    // ordinary case, which is how "always refuse" would pass.
    for key in [KeyCode::Char('j'), KeyCode::Down] {
        let mut app = open();
        let before = selected(&app);
        press(&mut app, key, KeyModifiers::NONE);
        assert_ne!(selected(&app), before, "{key:?} should move the picker");
    }

    // The same keys with Ctrl held must not.
    for key in [KeyCode::Char('j'), KeyCode::Char('k')] {
        let mut app = open();
        let before = selected(&app);
        press(&mut app, key, KeyModifiers::CONTROL);
        assert_eq!(
            selected(&app),
            before,
            "Ctrl-{key:?} moved the swap target — reaching for the palette \
             must not re-aim a production DNS swap"
        );
    }
}

/// A refused write must leave a trace.
///
/// The gap this closes: a blocked write never dispatches, so no
/// `dispatched`/`completed` pair was ever written and repeated attempts
/// on a pinned env were indistinguishable from nobody trying at all.
///
/// Reads the log back rather than asserting on a formatter, so the
/// wiring is pinned and not a copy of it. Every test in this process
/// shares one audit file, so the env name is unique to this test and
/// the delta is `audit_delta::since`, which follows a rotation.
#[tokio::test]
async fn a_refused_write_is_recorded_with_its_rule_and_remedy() {
    let env_name = "refusal-audit-probe-env";
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();

    let mut app = test_app();
    app.cfg.safety_envs.insert(env_name.into(), true);
    assert!(
        app.deny_write(&home_key(env_name), "Terminate"),
        "must refuse"
    );

    let delta = crate::audit::delta::since(&before);
    let lines: Vec<&str> = delta.lines().filter(|l| l.contains(env_name)).collect();
    assert_eq!(lines.len(), 1, "exactly one line for the refusal: {delta}");
    let line = lines[0];

    assert!(
        line.contains("stage=refused"),
        "a policy denial is not stage=skipped, which means a benign \
         non-dispatch: {line}"
    );
    assert!(line.contains("action=Terminate"), "{line}");
    assert!(
        line.contains("rule=env_pinned"),
        "the rule must be named by a stable token, not by prose that \
         moves when a toast is reworded: {line}"
    );
    assert!(
        line.contains(&format!("safety.envs.{env_name}.read_only")),
        "the remedy must name the control that would have to change: {line}"
    );
}

/// Demo mode refuses, and must STILL write no audit line.
///
/// `--demo` runs a synthetic fleet against a fake client; its whole
/// contract is that it touches nothing real. A refusal is the easiest
/// place to break that, because the refusal is genuine even though the
/// fleet is not.
#[tokio::test]
async fn demo_mode_refuses_without_writing_an_audit_line() {
    let env_name = "demo-refusal-probe-env";
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();

    let mut app = test_app();
    app.demo_mode = true;
    app.cfg.safety_envs.insert(env_name.into(), true);
    assert!(
        app.deny_write(&home_key(env_name), "Terminate"),
        "demo must refuse"
    );

    let delta = crate::audit::delta::since(&before);
    // Matched on a WORD BOUNDARY, not as a bare substring and not as
    // one named field.
    //
    // Bare `contains` was a cross-test false failure:
    // `mcp-demo-refusal-probe-env` in src/cli/mcp/writes.rs contains
    // this test's env name, so whenever that test wrote first this one
    // reported demo mode leaking an audit line — the single thing it
    // exists to catch, which makes the false positive the expensive
    // kind.
    //
    // The first fix narrowed to `target=<env>`. That removed the
    // collision and also the property: this test is named "writes NO
    // audit lines", and a leak naming the env under `env=` (which every
    // DLQ writer uses) or inside a quoted `reason="…"` would have
    // passed it. Boundary-matching keeps the whole claim.
    let leaked = delta.match_indices(env_name).any(|(i, _)| {
        let prev_ok = i == 0
            || !delta[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_');
        prev_ok
    });
    assert!(!leaked, "demo mode writes NO audit lines: {delta}");
}

/// A write that is ALLOWED must not file a refusal.
///
/// Without this, an implementation that audits unconditionally passes
/// the refusal test above while filing a denial for every legal write.
#[tokio::test]
async fn an_allowed_write_files_no_refusal() {
    let env_name = "allowed-write-probe-env";
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();

    let mut app = test_app();
    assert!(
        !app.deny_write(&home_key(env_name), "Restart"),
        "must allow"
    );

    let delta = crate::audit::delta::since(&before);
    assert!(
        !delta.contains(env_name),
        "an allowed write is not a refusal: {delta}"
    );
}

/// A partially-readable safety policy must announce itself at startup,
/// not on the first blocked keystroke.
///
/// Driven through `for_tests`, which is the constructor `--demo` also
/// builds on. That matters: `deny_write` documents `--demo` as the way
/// to validate `safety.envs.*` before going live, so a demo session
/// that stayed quiet about an unparseable pin would be hiding the one
/// thing wrong with the config it was being used to check.
#[tokio::test]
async fn an_unreadable_safety_config_announces_itself_at_startup() {
    let cfg = crate::config::parse("safety.envs.poly-prod = true\n");
    assert_eq!(
        cfg.safety_parse_errors.len(),
        1,
        "fixture must actually be malformed, or this test proves nothing"
    );

    let app = App::for_tests(crate::aws::AwsClient::stub(), cfg);
    let derived = app.effective_error_message();
    let msg = derived
        .as_deref()
        .expect("a policy that refuses every write must say so up front");
    assert!(msg.contains("writes refused"), "{msg}");
    assert!(
        msg.contains("poly-prod"),
        "the banner must name the offending line, not just that one exists: {msg}"
    );

    // And a clean config stays quiet.
    let clean = crate::config::parse("safety.envs.poly-prod.read_only = true\n");
    let app = App::for_tests(crate::aws::AwsClient::stub(), clean);
    assert!(
        app.effective_error_message().is_none(),
        "a healthy session must not open with a warning: {:?}",
        app.effective_error_message()
    );
}

/// A batch refusal must file one line per locked env, each matchable
/// and each in that env's own region.
///
/// The joined form (`target=env-a,env-b`) matched no env, so `ebman
/// audit --env env-a` found nothing — and the region lookup missed too
/// and fell back to home.
#[tokio::test]
async fn a_batch_refusal_files_one_matchable_line_per_env() {
    let a = "batch-refusal-probe-a";
    let b = "batch-refusal-probe-b";
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();

    let mut app = test_app();
    for (n, region) in [(a, "us-east-1"), (b, "ap-south-1")] {
        let mut env = mk_env(n, "poly", "Web", "Green");
        env.region = Some(region.into());
        app.environments.push(env);
        app.cfg.safety_envs.insert(n.into(), true);
    }
    app.rebuild_view();

    assert!(
        app.deny_write_batch(
            &[home_key(a), crate::app::EnvKey::new("ap-south-1", b)],
            "Terminate"
        ),
        "both envs are pinned"
    );

    let delta = crate::audit::delta::since(&before);

    for (n, region) in [(a, "us-east-1"), (b, "ap-south-1")] {
        let lines: Vec<&str> = delta
            .lines()
            .filter(|l| l.contains(&format!("target={n}")))
            .collect();
        assert_eq!(lines.len(), 1, "one matchable line for {n}: {delta}");
        assert!(
            lines[0].contains(&format!("region={region}")),
            "each refusal takes its own env's region, not home: {}",
            lines[0]
        );
    }
    assert!(
        !delta.contains(&format!("{a},{b}")),
        "no joined target — it matches no env: {delta}"
    );
}

/// The safety-config banner must survive a refresh.
///
/// It is not a transient notice: while the policy is only partially
/// readable, every write is refused for the whole session. The refresh
/// completion clears transient messages, which wiped it within one
/// cycle — so a live session showed it briefly and then let the
/// operator discover the refusal at a confirm modal instead. It
/// persisted only under `--demo`, which never refreshes, which is why
/// the demo-only test did not catch it.
#[tokio::test]
async fn the_safety_banner_survives_a_refresh() {
    let cfg = crate::config::parse("safety.envs.poly-prod = true\n");
    assert_eq!(
        cfg.safety_parse_errors.len(),
        1,
        "fixture must be malformed"
    );

    let mut app = App::for_tests(crate::aws::AwsClient::stub(), cfg);
    assert!(
        app.effective_error_message().is_some(),
        "banner shows at startup"
    );

    // Drive a refresh the way a live session does: snapshot, then apply.
    app.status_snapshot_at_refresh = Some((app.status_message.clone(), app.error_message.clone()));
    app.apply_refresh(app.fanout_epoch, Ok(vec![]), vec![]);

    let derived = app.effective_error_message();
    let msg = derived
        .as_deref()
        .expect("the banner must survive — the writes are still refused");
    assert!(msg.contains("writes refused"), "{msg}");

    // A healthy config still ends the refresh quiet.
    let clean = crate::config::parse("safety.envs.poly-prod.read_only = true\n");
    let mut app = App::for_tests(crate::aws::AwsClient::stub(), clean);
    app.status_snapshot_at_refresh = Some((app.status_message.clone(), app.error_message.clone()));
    app.apply_refresh(app.fanout_epoch, Ok(vec![]), vec![]);
    assert!(
        app.effective_error_message().is_none(),
        "a healthy session must not gain a banner: {:?}",
        app.effective_error_message()
    );
}

/// A fleet-wide refusal must read as fleet-wide, not as a list of
/// individually-locked envs.
///
/// `deny_write_batch` used to carry its own hand-written list of which
/// rungs are env-independent, and the list drifted in the same release
/// that added `SafetyConfigUnreadable` — so one broken config line
/// produced "2 of 2 selected env(s) locked (a, b)", which describes
/// per-env pins the operator does not have. The knowledge now lives on
/// the `Refusal` enum, where a new variant cannot dodge the question.
#[tokio::test]
async fn a_fleet_wide_refusal_is_not_reported_as_per_env_pins() {
    let cfg = crate::config::parse("safety.envs.poly-prod = true\n");
    let mut app = App::for_tests(crate::aws::AwsClient::stub(), cfg);

    let envs = vec![home_key("env-a"), home_key("env-b")];
    assert!(app.deny_write_batch(&envs, "Terminate"), "must refuse");

    let msg = app.error_message.as_deref().expect("a refusal toast");
    assert!(
        msg.contains("safety config unreadable"),
        "the whole-fleet reason must lead: {msg}"
    );
    assert!(
        !msg.contains("selected env(s) locked"),
        "one broken config line is not a set of per-env pins: {msg}"
    );

    // The env-scoped rungs still produce the per-env list.
    let mut app = test_app();
    app.cfg.safety_envs.insert("env-a".into(), true);
    assert!(app.deny_write_batch(&envs, "Terminate"));
    let msg = app.error_message.as_deref().expect("a refusal toast");
    assert!(
        msg.contains("selected env(s) locked"),
        "a real per-env pin must still name what to deselect: {msg}"
    );
}

/// The safety banner must not starve the partial-failure notice.
///
/// "Some regions failed and their environments are NOT shown" is the
/// only channel telling an operator that data is missing. The banner
/// has a second channel — the refusal itself, in full, the moment a
/// write is attempted. Filling the slot first meant a broken safety
/// line plus one throttled region hid the missing-envs warning for the
/// whole session.
#[tokio::test]
async fn the_safety_banner_yields_to_the_partial_failure_notice() {
    let cfg = crate::config::parse("safety.envs.poly-prod = true\n");
    let mut app = App::for_tests(crate::aws::AwsClient::stub(), cfg);

    app.status_snapshot_at_refresh = Some((app.status_message.clone(), app.error_message.clone()));
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![]),
        vec!["eu-west-2: throttled".to_string()],
    );

    let derived = app.effective_error_message();
    let msg = derived.as_deref().expect("a notice");
    assert!(
        msg.contains("NOT shown"),
        "missing data is the notice with no second channel: {msg}"
    );

    // With no partial failure, the banner takes the slot as before.
    app.status_snapshot_at_refresh = Some((app.status_message.clone(), app.error_message.clone()));
    app.apply_refresh(app.fanout_epoch, Ok(vec![]), vec![]);
    assert!(
        app.effective_error_message()
            .as_deref()
            .is_some_and(|m| m.contains("writes refused")),
        "the banner returns once the slot is free: {:?}",
        app.effective_error_message()
    );
}

/// The banner must actually reach the screen.
///
/// Deriving it in `effective_error_message` only helps if the footer
/// calls that rather than reading `error_message` directly — the class
/// of gap where a helper is tested and the wiring is not. Renders a real
/// frame and greps it.
#[tokio::test]
async fn the_safety_banner_is_rendered_in_the_footer() {
    let cfg = crate::config::parse("safety.envs.poly-prod = true\n");
    let mut app = App::for_tests(crate::aws::AwsClient::stub(), cfg);
    let screen = render(&mut app, 200, 30);
    assert!(
        screen.contains("writes refused"),
        "a policy that refuses every write must be visible on screen:\n{screen}"
    );

    // And a healthy config renders no such warning.
    let clean = crate::config::parse("safety.envs.poly-prod.read_only = true\n");
    let mut app = App::for_tests(crate::aws::AwsClient::stub(), clean);
    let screen = render(&mut app, 200, 30);
    assert!(
        !screen.contains("writes refused"),
        "a healthy session must not show the banner:\n{screen}"
    );
}

/// Every mapped audit label must be one something actually dispatches
/// under, and every mapped toast verb must still be a real `deny_write`
/// argument.
///
/// Both directions matter and fail differently. A value that matches no
/// dispatch means the refusal correlates with nothing — the defect the
/// table exists to fix, reintroduced by a typo. A key that no longer
/// appears at a call site means a toast was reworded and quietly
/// unmapped itself, which fails silently and looks like nothing.
#[test]
fn the_refusal_label_table_matches_the_dispatch_vocabulary() {
    // EXCLUDING the file the table lives in. The first version of this
    // guard scanned every source file, so a fabricated label was found
    // in the table's own declaration and the check passed against
    // exactly the defect it exists to catch — the table was its own
    // evidence. Verified by mutation, which is the only reason it was
    // noticed.
    let src = crate::tests::scan::source_files();
    let all: String = src
        .iter()
        .filter(|(path, _)| !path.ends_with("app/safety.rs"))
        .map(|(_, t)| t.as_str())
        .collect();
    assert!(
        !all.contains("(\"auto-rollback\", \"AutoRollback\")"),
        "the table's own file is still in the corpus, so this guard \
         cannot fail — a fabricated label would be found in the table's \
         own declaration"
    );

    for (toast, audit) in crate::app::safety::REFUSAL_ACTION_LABELS {
        assert!(
            all.contains(&format!("\"{audit}\"")) || all.contains(&format!("Action::{audit}")),
            "`{toast}` maps to `{audit}`, which nothing dispatches under — \
             the refusal would correlate with no write at all"
        );
        assert!(
            all.contains(&format!("\"{toast}\"")),
            "`{toast}` is no longer passed to deny_write anywhere, so this \
             mapping is dead and a reworded toast is silently unmapped"
        );
    }
}

/// The canary: the check above must be able to fail in both directions.
#[test]
fn the_refusal_label_table_check_can_fail() {
    let all = "\"AlarmCreate\" and Action::Terminate and \"alarm-create\"";
    assert!(all.contains("\"AlarmCreate\""), "value form is detectable");
    assert!(
        all.contains("Action::Terminate"),
        "variant form is detectable"
    );
    assert!(all.contains("\"alarm-create\""), "key form is detectable");
    assert!(
        !all.contains("\"NotADispatchLabel\""),
        "a fabricated label must NOT be found, or the check passes on anything"
    );
}

/// The mapping must reach the audit line, not just exist in a table.
///
/// `deny_write` could pass the raw toast verb through and every
/// table-level test would still pass — the helper-tested/wiring-untested
/// gap. Drives a real refusal and reads the log back.
#[tokio::test]
async fn a_refusal_is_audited_under_the_label_its_dispatch_uses() {
    let env_name = "label-mapping-probe-env";
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();

    let mut app = test_app();
    app.cfg.safety_envs.insert(env_name.into(), true);
    // "purge" is the toast verb; `spawn_dlq` dispatches it as `dlq-purge`.
    assert!(app.deny_write(&home_key(env_name), "purge"), "must refuse");

    let delta = crate::audit::delta::since(&before);
    let line = delta
        .lines()
        .find(|l| l.contains(env_name))
        .expect("the refusal was recorded");
    assert!(
        line.contains("action=dlq-purge"),
        "the refusal must correlate with the write it would have been — \
         `ebman audit --action dlq-purge` has to find both: {line}"
    );
    assert!(
        !line.contains("action=purge "),
        "and must not still carry the bare toast verb: {line}"
    );

    // The BATCH path must map identically. It files its own audit lines
    // rather than going through `deny_write`, so it had its own chance
    // to pass the raw verb — and did, until this test.
    let batch_env = "label-mapping-batch-probe";
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    app.cfg.safety_envs.insert(batch_env.into(), true);
    assert!(
        app.deny_write_batch(&[home_key(batch_env)], "purge"),
        "must refuse"
    );
    let delta = crate::audit::delta::since(&before);
    let line = delta
        .lines()
        .find(|l| l.contains(batch_env))
        .expect("the batch refusal was recorded");
    assert!(
        line.contains("action=dlq-purge"),
        "a batch refusal must correlate the same way a single one does: {line}"
    );
}

// --- a name in two regions ---------------------------------------------
//
// Under `:region all` a name can be listed once per region. Every write
// goes to the region of the row it was aimed at: the twin in the other
// region is a different environment. These were refused outright until
// writes carried their region (the `AmbiguousEnv` refusal); now they are
// written, so the tests below say where.

/// The env name for this test: the test's own name, so the lines it
/// finds in the shared test audit log are its own while the other twin
/// tests run beside it. The `-x` end stops one name matching inside a
/// longer one.
fn twin() -> String {
    let thread = std::thread::current();
    let test = thread
        .name()
        .unwrap_or("main")
        .rsplit("::")
        .next()
        .unwrap_or("main");
    format!("twin-{test}-x")
}

/// Its application, named so its lines are found the same way.
fn twin_app() -> String {
    format!("{}-app", twin())
}

/// `twin()` at home and in eu-west-2, with the eu-west-2 row selected.
fn app_with_a_name_in_two_regions() -> App {
    let mut app = test_app();
    let mut home = mk_env(&twin(), &twin_app(), "Web", "Green");
    home.id = Some("e-home".into());
    let mut away = mk_env(&twin(), &twin_app(), "Web", "Green");
    away.region = Some("eu-west-2".into());
    // `:config-save` needs the env's id.
    away.id = Some("e-away".into());
    app.environments = vec![home, away];
    app.multi_regions = vec!["us-east-1".into(), "eu-west-2".into()];
    app.rebuild_view();
    let eu_row = app
        .view
        .filtered()
        .iter()
        .position(|&i| app.environments[i].region.is_some())
        .expect("eu row");
    app.table_state.select(Some(eu_row));
    app
}

/// The audit log as it stands, so a test can read what it appended.
fn audit_log() -> String {
    std::fs::read_to_string(crate::util::cache_dir().join("audit.log")).unwrap_or_default()
}

/// The `region=` of every line appended since `before` that names `twin()`.
/// A refusal is not a write: its line also names the region, so one
/// fails here rather than counting as where the write went.
fn twin_audit_regions(before: &str) -> Vec<String> {
    let delta = crate::audit::delta::since(before);
    let lines: Vec<&str> = delta.lines().filter(|l| l.contains(&twin())).collect();
    assert!(
        !lines.iter().any(|l| l.contains("stage=refused")),
        "refused, not written: {lines:#?}"
    );
    lines
        .into_iter()
        .filter_map(|l| {
            l.split_whitespace()
                .find_map(|t| t.strip_prefix("region="))
                .map(|r| r.trim_matches('"').to_string())
        })
        .collect()
}

/// Where `app` sent a write: the region a confirm modal or a form
/// recorded, and the region of every audit line it appended.
fn where_it_went(app: &App, before: &str) -> Vec<String> {
    let mut regions = twin_audit_regions(before);
    if let Some(ActionFlow::Confirm(modal)) = app.action_flow.as_ref() {
        regions.push(modal.target_region.clone());
    }
    if let Some(form) = app.form.as_ref() {
        regions.push(form.region.clone());
    }
    regions
}

#[tokio::test]
async fn every_write_to_a_name_in_two_regions_goes_to_the_selected_rows_region() {
    let cmds = WRITE_COMMANDS
        .iter()
        .chain(APPLICATION_SCOPED_WRITES)
        .chain(&["delete-version build-1"]);
    for cmd in cmds {
        let cmd = cmd
            .replace("api-prod", &twin())
            .replace("poly", &twin_app());
        let mut app = app_with_a_name_in_two_regions();
        let before = audit_log();
        app.execute_command(&cmd);
        let went = where_it_went(&app, &before);
        assert!(
            !went.is_empty(),
            ":{cmd} left no trace of where it went — {:?}",
            app.error_message
        );
        assert!(
            went.iter().all(|r| r == "eu-west-2"),
            ":{cmd} reached the twin: {went:?}"
        );
    }
}

#[tokio::test]
async fn a_write_from_detail_goes_to_detail_s_env_when_the_cursor_has_moved() {
    // Detail can outlive its row's place in the table: a refresh that
    // drops the env (its region failed this tick, or it terminated)
    // leaves the cursor on whatever row now holds that index. Commands
    // read the table cursor, so a write typed in Detail went to that
    // other env, audited as it.
    for cmd in WRITE_COMMANDS
        .iter()
        .chain(APPLICATION_SCOPED_WRITES)
        .chain(&["delete-version build-1", "capacity", "scaling-triggers"])
    {
        let cmd = cmd
            .replace("api-prod", &twin())
            .replace("poly", &twin_app());
        let mut app = app_with_a_name_in_two_regions();
        app.open_detail();
        // The cursor drifts to the home twin; Detail stays on eu-west-2.
        let home_row = app
            .view
            .filtered()
            .iter()
            .position(|&i| app.environments[i].region.is_none())
            .expect("home row");
        app.table_state.select(Some(home_row));
        let before = audit_log();
        app.execute_command(&cmd);
        let went = where_it_went(&app, &before);
        assert!(
            !went.is_empty(),
            ":{cmd} left no trace of where it went — {:?}",
            app.error_message
        );
        assert!(
            went.iter().all(|r| r == "eu-west-2"),
            ":{cmd} from Detail went to the cursor's env: {went:?}"
        );
    }
}

#[tokio::test]
async fn env_edit_writes_to_the_env_its_vars_came_from() {
    // The vars were fetched from the eu-west-2 twin; the operator moved
    // to the home one before the editor closed. The diff is against the
    // eu vars, so it goes there.
    let mut app = app_with_a_name_in_two_regions();
    app.handle_msg(AppMsg::EnvVarsForEdit {
        gen: app.generation,
        env_name: twin(),
        region: "eu-west-2".into(),
        result: Ok(vec![("A".into(), "1".into())]),
    });
    let Some((target, vars)) = app.pending_env_edit.take() else {
        panic!("not stashed: {:?}", app.error_message);
    };
    let home_row = app
        .view
        .filtered()
        .iter()
        .position(|&i| app.environments[i].region.is_none())
        .expect("home row");
    app.table_state.select(Some(home_row));
    let before = audit_log();
    app.apply_env_edit(&target, &vars, "A=2\n");
    let went = twin_audit_regions(&before);
    assert!(!went.is_empty(), "not dispatched: {:?}", app.error_message);
    assert!(went.iter().all(|r| r == "eu-west-2"), "{went:?}");
}

#[tokio::test]
async fn a_pin_set_after_the_confirm_is_audited_when_it_stops_the_dispatch() {
    let mut app = app_with_a_name_in_two_regions();
    app.execute_command("restart");
    let Some(ActionFlow::Confirm(modal)) = app.action_flow.take() else {
        panic!("no confirm modal: {:?}", app.error_message);
    };
    // Pinned during the undo window.
    app.cfg.safety_envs.insert(twin(), true);
    let before = audit_log();
    app.spawn_action(modal);
    let delta = crate::audit::delta::since(&before);
    let lines: Vec<&str> = delta.lines().filter(|l| l.contains(&twin())).collect();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(
        lines[0].contains("stage=refused") && lines[0].contains("region=eu-west-2"),
        "{}",
        lines[0]
    );
}

#[tokio::test]
async fn undo_writes_to_its_captured_env_with_detail_open_on_another() {
    // The undo entry is the eu-west-2 env's; Detail is open on the home
    // one. Writes follow Detail's env, so undo must not reach its env
    // through the cursor: the reverse diff went to the home env.
    let mut app = app_with_a_name_in_two_regions();
    let home_row = app
        .view
        .filtered()
        .iter()
        .position(|&i| app.environments[i].region.is_none())
        .expect("home row");
    app.table_state.select(Some(home_row));
    app.open_detail();
    app.undo_history.push_back(crate::app::UndoEntry {
        env: crate::app::EnvKey::new("eu-west-2", twin()),
        to_set: vec![("ns".into(), "k".into(), "v".into())],
        to_remove: vec![],
        original_summary: "keypair foo".into(),
        captured_at: jiff::Timestamp::now(),
    });
    let before = audit_log();
    app.execute_command("undo");
    let went = twin_audit_regions(&before);
    assert!(!went.is_empty(), "not dispatched: {:?}", app.error_message);
    assert!(went.iter().all(|r| r == "eu-west-2"), "{went:?}");
}

#[tokio::test]
async fn a_confirmed_action_on_a_name_in_two_regions_is_dispatched_to_its_row() {
    for cmd in ["restart", "rebuild"] {
        let mut app = app_with_a_name_in_two_regions();
        app.execute_command(cmd);
        let Some(ActionFlow::Confirm(modal)) = app.action_flow.take() else {
            panic!(":{cmd} opened no confirm modal: {:?}", app.error_message);
        };
        let before = audit_log();
        app.spawn_action(modal);
        let went = twin_audit_regions(&before);
        assert!(
            !went.is_empty(),
            ":{cmd} was not dispatched: {:?}",
            app.error_message
        );
        assert!(
            went.iter().all(|r| r == "eu-west-2"),
            ":{cmd} reached the twin: {went:?}"
        );
    }
}

#[tokio::test]
async fn a_batch_over_one_of_two_same_named_envs_writes_only_that_one() {
    for cmd in BATCH_WRITE_COMMANDS {
        let mut app = app_with_a_name_in_two_regions();
        app.multi_selected = [crate::app::EnvKey::new("eu-west-2", twin())]
            .into_iter()
            .collect();
        app.execute_command(cmd);
        let Some(pd) = app.pending_dispatch.as_mut() else {
            panic!(":{cmd} queued nothing: {:?}", app.error_message);
        };
        pd.deadline = std::time::Instant::now();
        let before = audit_log();
        app.tick_pending_dispatch();
        let went = twin_audit_regions(&before);
        assert!(
            !went.is_empty(),
            ":{cmd} was not dispatched: {:?}",
            app.error_message
        );
        assert!(
            went.iter().all(|r| r == "eu-west-2"),
            ":{cmd} reached the twin: {went:?}"
        );
    }
}

#[tokio::test]
async fn undoing_a_write_to_one_of_two_same_named_envs_is_audited_in_its_region() {
    let mut app = app_with_a_name_in_two_regions();
    app.execute_command("restart");
    let Some(ActionFlow::Confirm(modal)) = app.action_flow.take() else {
        panic!("no confirm modal: {:?}", app.error_message);
    };
    app.queue_action_dispatch(modal);
    let before = audit_log();
    app.cancel_pending_dispatch();
    assert_eq!(twin_audit_regions(&before), vec!["eu-west-2".to_string()]);
}

#[tokio::test]
async fn a_form_on_one_of_two_same_named_envs_submits_to_its_region() {
    let mut app = app_with_a_name_in_two_regions();
    app.execute_command("capacity");
    let Some(form) = app.form.as_mut() else {
        panic!("no form: {:?}", app.error_message);
    };
    assert_eq!(form.region, "eu-west-2");
    form.state = crate::form::FormState::Ready;
    form.fields[0].value = "2".into();
    form.fields[1].value = "7".into();
    let before = audit_log();
    press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
    let went = twin_audit_regions(&before);
    assert!(!went.is_empty(), "not submitted: {:?}", app.error_message);
    assert!(went.iter().all(|r| r == "eu-west-2"), "{went:?}");
}

#[tokio::test]
async fn alarms_for_one_of_two_same_named_envs_ignore_the_others_answer() {
    let mut app = app_with_a_name_in_two_regions();
    app.execute_command("alarms");
    let eu = crate::app::EnvKey::new("eu-west-2", twin());
    assert!(
        matches!(
            app.current_overlay.as_ref(),
            Some(crate::app::Overlay::Alarms { env, .. }) if *env == eu
        ),
        "{:?}",
        app.current_overlay.is_some()
    );
    // A late answer for the home twin does not fill the eu overlay.
    app.handle_msg(AppMsg::Alarms {
        gen: app.generation,
        env: crate::app::EnvKey::new("us-east-1", twin()),
        result: Err("CANARY-HOME-TWIN".into()),
    });
    let Some(crate::app::Overlay::Alarms { body, .. }) = app.current_overlay.as_ref() else {
        panic!("overlay gone");
    };
    assert!(!body.contains("CANARY-HOME-TWIN"), "{body}");
}

#[tokio::test]
async fn the_events_panel_refetches_when_the_cursor_moves_to_a_same_named_env() {
    let mut app = app_with_a_name_in_two_regions();
    app.event_panel.visible = true;
    app.spawn_events();
    let eu = crate::app::EnvKey::new("eu-west-2", twin());
    assert_eq!(app.event_panel.for_env, Some(eu.clone()));
    let other = app
        .view
        .filtered()
        .iter()
        .position(|&i| app.environments[i].region.is_none())
        .expect("home row");
    let eu_row = app.table_state.selected();
    app.table_state.select(Some(other));
    app.refresh_events_if_selection_changed();
    assert_eq!(
        app.event_panel.for_env,
        Some(crate::app::EnvKey::new("us-east-1", twin()))
    );
    // And back: a change detected in one direction only is half of it.
    app.table_state.select(eu_row);
    app.refresh_events_if_selection_changed();
    assert_eq!(app.event_panel.for_env, Some(eu));
}

#[tokio::test]
async fn a_log_tail_keeps_the_region_it_was_opened_in() {
    let mut app = test_app();
    app.log_tail_session = 1;
    app.handle_msg(AppMsg::LogTailOpened {
        gen: app.generation,
        session_id: 1,
        env_name: twin(),
        region: "eu-west-2".into(),
        log_group: "/aws/elasticbeanstalk/x/var/log/web.stdout.log".into(),
        since_ms: 0,
    });
    assert!(matches!(
        app.current_overlay.as_ref(),
        Some(crate::app::Overlay::LogTail { region, .. }) if region == "eu-west-2"
    ));
}

#[tokio::test]
async fn a_refusal_for_one_of_two_same_named_envs_is_audited_in_its_region() {
    // Pins are by name, so a pin refuses both twins; the refusal is
    // filed under the region of the one the operator aimed at.
    let mut app = app_with_a_name_in_two_regions();
    app.cfg.safety_envs.insert(twin(), true);
    let before = audit_log();
    assert!(app.deny_write(&crate::app::EnvKey::new("eu-west-2", twin()), "restart"));
    let delta = crate::audit::delta::since(&before);
    let lines: Vec<&str> = delta.lines().filter(|l| l.contains(&twin())).collect();
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(
        lines[0].contains("stage=refused") && lines[0].contains("region=eu-west-2"),
        "{}",
        lines[0]
    );
}

#[tokio::test]
async fn a_confirm_modal_records_the_region_of_the_row_it_was_opened_on() {
    // The dispatch goes to the region the modal recorded, so the modal
    // must carry the ROW's region, not the home one.
    for cmd in ["restart", "terminate", "deploy build-1", "swap other-env"] {
        let mut app = test_app();
        let mut away = mk_env("api-eu", "poly", "Web", "Green");
        away.region = Some("eu-west-2".into());
        let mut other = mk_env("other-env", "poly", "Web", "Green");
        other.region = Some("eu-west-2".into());
        app.environments = vec![away, other];
        app.rebuild_view();
        let row = app
            .view
            .filtered()
            .iter()
            .position(|&i| app.environments[i].name == "api-eu")
            .unwrap();
        app.table_state.select(Some(row));
        app.execute_command(cmd);
        match app.action_flow.as_ref() {
            Some(ActionFlow::Confirm(modal)) => {
                assert_eq!(modal.target_region, "eu-west-2", ":{cmd}")
            }
            _ => panic!(":{cmd} opened no confirm modal: {:?}", app.error_message),
        }
    }
}

#[tokio::test]
async fn a_swap_picked_from_the_action_menu_records_the_sources_region() {
    let mut app = test_app();
    let env = |name: &str| {
        let mut e = mk_env(name, "shop", "WebServer", "Green");
        e.region = Some("eu-west-2".into());
        e
    };
    app.environments = vec![env("blue"), env("green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    assert!(app.open_action_menu());
    app.advance_action_flow(crate::app::Action::SwapCnames);
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    match app.action_flow.as_ref() {
        Some(ActionFlow::Confirm(modal)) => assert_eq!(modal.target_region, "eu-west-2"),
        _ => panic!("no confirm modal: {:?}", app.error_message),
    }
}

// ── A freeze this session did not declare (`ebman freeze`, another TUI) ──

fn app_with_prod() -> App {
    let mut app = test_app();
    app.environments = vec![mk_env("api-prod", "poly", "Web", "Green")];
    app.rebuild_view();
    app
}

#[tokio::test]
async fn an_ebman_freeze_refuses_a_tui_write() {
    let mut app = app_with_prod();
    app.freeze.write_test_marker(0, "release window", true);
    assert!(app.deny_write(&home_key("api-prod"), "restart"));
    let msg = app.error_message.clone().unwrap_or_default();
    assert!(
        msg.contains("release window") && msg.contains("ebman thaw"),
        "{msg}"
    );
}

#[tokio::test]
async fn another_sessions_freeze_refuses_a_tui_write_and_this_ones_own_does_not() {
    // pid 1 is alive and started first: another session's live marker.
    let mut app = app_with_prod();
    app.freeze.write_test_marker(1, "incident: db", false);
    assert!(app.deny_write(&home_key("api-prod"), "restart"));

    // This process's own marker is this session's freeze, which
    // `deploy_freeze` already decides; on its own it refuses nothing.
    let mut app = app_with_prod();
    app.freeze
        .write_test_marker(std::process::id(), "mine", false);
    assert!(!app.deny_write(&home_key("api-prod"), "restart"));
}

#[tokio::test]
async fn the_header_names_a_freeze_from_elsewhere() {
    let mut app = app_with_prod();
    app.freeze.write_test_marker(0, "release window", true);
    app.announce_freeze_state();
    let frame = render(&mut app, 200, 20);
    assert!(
        frame.contains("WRITES FROZEN (ebman freeze): release window"),
        "{frame}"
    );
}

#[tokio::test]
async fn thaw_deploys_lifts_an_ebman_freeze_but_not_another_sessions() {
    let mut app = app_with_prod();
    // A region no other test audits from: the line has no target, and
    // `thaw_deploys_says_when_another_session_still_holds` writes the
    // same one concurrently.
    app.context.region = "poly-thaw-1".into();
    app.freeze.write_test_marker(0, "release window", true);
    let before = crate::audit::delta::mark();
    app.execute_command("thaw-deploys");
    assert!(app.foreign_freeze_now().is_none(), "lifted");
    assert!(!app.deny_write(&home_key("api-prod"), "restart"));
    // Audited as the lift of a persistent freeze, as `ebman thaw` is.
    // The only TUI path that lifts one; the CLI's lines say `via=cli`.
    let lifted = crate::audit::delta::lines_matching(&before, |l| {
        l.contains("region=poly-thaw-1")
            && l.contains("action=ThawDeploys")
            && l.contains("persistent=true")
            && !l.contains("via=cli")
    });
    assert_eq!(lifted.len(), 1, "{lifted:#?}");
    // And the lift holds an agent's `freeze_fleet` off, as `ebman
    // thaw`'s does.
    let t = app.freeze.recently_thawed().expect("the thaw holds");
    assert_eq!(t.marker.reason, "release window");

    let mut app = app_with_prod();
    app.freeze.write_test_marker(1, "incident: db", false);
    app.execute_command("thaw-deploys");
    assert!(
        app.freeze.recently_thawed().is_none(),
        "nothing persistent was lifted, so nothing holds"
    );
    assert!(
        app.foreign_freeze_now().is_some(),
        "another session's stays"
    );
    let err = app.error_message.clone().unwrap_or_default();
    assert!(
        err.contains("still frozen") && err.contains("pid 1"),
        "{err}"
    );
}

#[tokio::test]
async fn startup_says_when_a_freeze_ended_with_its_session() {
    let mut app = app_with_prod();
    app.freeze.write_test_ended("incident: db failover");
    app.announce_freeze_state();
    let err = app.error_message.clone().unwrap_or_default();
    assert!(
        err.contains("incident: db failover") && err.contains("ebman freeze"),
        "{err}"
    );
}

#[tokio::test]
async fn startup_says_nothing_of_an_ended_freeze_while_one_holds() {
    let mut app = app_with_prod();
    // The freeze first: declaring one clears the ended record.
    app.freeze.write_test_marker(0, "release window", true);
    app.freeze.write_test_ended("incident: db failover");
    app.announce_freeze_state();
    let err = app.error_message.clone().unwrap_or_default();
    assert!(
        !err.contains("db failover"),
        "a freeze holds, so 'declare it again' is wrong: {err}"
    );
}

/// The TUI's own freeze goes through its marker path, writes and
/// clears alike, so a test App's freeze stays its own and production
/// cannot drift between the path it writes and the one it reads.
#[tokio::test]
async fn the_tuis_own_freeze_goes_through_its_marker_path() {
    let mut app = app_with_prod();
    app.execute_command("freeze-deploys release window");
    let held = app.freeze.all();
    assert_eq!(
        held.iter().map(|m| m.pid).collect::<Vec<_>>(),
        vec![std::process::id()],
        "{held:?}"
    );
    app.execute_command("thaw-deploys");
    assert!(app.freeze.all().is_empty());
}

/// The App reaches the freeze only through the store it holds: the
/// real store is for the CLI, MCP and the App's own constructor.
#[test]
fn the_app_uses_no_global_freeze_path() {
    let hits =
        crate::tests::scan::production_statements_where(|code| code.contains("FreezeStore::real("));
    let in_app: Vec<&String> = hits
        .iter()
        .filter(|h| h.starts_with("src/app/") || h.starts_with("src/ui/"))
        .collect();
    assert!(in_app.is_empty(), "{in_app:#?}");
}

/// `App::fresh` is the one App literal, and what every test App and the
/// `--demo` App are built from: it must read nothing about this machine,
/// and neither may `MachineSeed::none`, which those Apps are given.
/// Anything from the machine is a `MachineSeed` field that `new` fills.
/// A field added to the literal as `state::load().x` would have every
/// test read the developer's real state.
#[test]
fn the_fresh_app_reads_nothing_from_the_machine() {
    let src = crate::tests::scan::production_source("app.rs");
    let body_of = |signature: &str| {
        src.split(signature)
            .nth(1)
            .and_then(|rest| rest.split("\n    }\n").next())
            .unwrap_or_else(|| panic!("`{signature}` is here"))
            .lines()
            .map(crate::tests::scan::strip_line_comment)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let fresh = body_of(
        "    fn fresh(aws: Arc<crate::aws::AwsClient>, config: Config, seed: MachineSeed) -> Self {",
    );
    assert!(fresh.contains("Self {"), "the body was found: {fresh}");
    let none = body_of("    pub(crate) fn none() -> Self {");
    assert!(
        none.contains("FreezeStore::isolated"),
        "the body was found: {none}"
    );
    for (name, code) in [("App::fresh", &fresh), ("MachineSeed::none", &none)] {
        for reads in [
            "state::load",
            "state::file_exists",
            "load_from_cwd",
            "std::env::var",
            "FreezeStore::real",
            "latest_session_expiry",
            "TimeZone::system",
            "stamp_of",
            "plugins::load",
            "config_path",
            "config_dir",
            "cache_dir",
        ] {
            assert!(!code.contains(reads), "{name} reads `{reads}`");
        }
    }
    // Only `new` hands `fresh` a seed it read; every other App gets none.
    let seeded: Vec<&str> = src
        .lines()
        .filter(|l| l.contains("Self::fresh(") && !l.contains("MachineSeed::none()"))
        .collect();
    assert_eq!(seeded.len(), 1, "{seeded:#?}");
}

/// The chip follows the marker on idle ticks, at most every two seconds:
/// it used to update only on a refresh, so with auto-refresh paused an
/// `ebman freeze` refused writes with no chip showing.
#[tokio::test]
async fn the_freeze_chip_follows_the_marker_on_idle_ticks() {
    let mut app = app_with_prod();
    let t0 = std::time::Instant::now();
    app.tick_foreign_freeze(t0);
    assert!(app.foreign_freeze.is_none());
    app.freeze.write_test_marker(0, "release window", true);
    app.tick_foreign_freeze(t0 + std::time::Duration::from_millis(500));
    assert!(
        app.foreign_freeze.is_none(),
        "not re-read inside two seconds"
    );
    app.tick_foreign_freeze(t0 + std::time::Duration::from_secs(3));
    assert!(app.foreign_freeze.is_some(), "seen on the next check");
}

/// This session's own freeze, declared first, must not hide another
/// session's from the gate or the chip: it read only the first holder.
#[tokio::test]
async fn another_sessions_freeze_is_seen_behind_this_ones_own() {
    let mut app = app_with_prod();
    app.execute_command("freeze-deploys mine");
    std::thread::sleep(std::time::Duration::from_millis(5));
    app.freeze.write_test_marker(1, "theirs", false);
    let foreign = app
        .foreign_freeze_now()
        .expect("the other session's freeze");
    assert_eq!(foreign.reason, "theirs");
}

/// Lifting an `ebman freeze` while another session holds its own must
/// not say writes are re-enabled.
#[tokio::test]
async fn thaw_deploys_says_when_another_session_still_holds() {
    let mut app = app_with_prod();
    app.freeze.write_test_marker(0, "release window", true);
    app.freeze.write_test_marker(1, "incident: db", false);
    app.execute_command("thaw-deploys");
    let err = app.error_message.clone().unwrap_or_default();
    assert!(
        err.contains("still frozen") && err.contains("pid 1"),
        "{err}"
    );
}

/// The TUI's freeze declares are audited as `ebman freeze` and
/// `freeze_fleet` are: `via=tui`, the reason the freeze holds and
/// `persistent=false`, with `:incident`'s `headline=` kept beside them.
#[tokio::test]
async fn the_tui_s_freeze_lines_name_what_every_declare_names() {
    let mut app = test_app();
    let before = crate::audit::delta::mark();
    app.execute_command("freeze-deploys poly-tui-freeze-probe");
    let lines =
        crate::audit::delta::lines_matching(&before, |l| l.contains("poly-tui-freeze-probe"));
    assert_eq!(lines.len(), 1, "{lines:#?}");
    for part in [
        "action=FreezeDeploys",
        "via=tui",
        "reason=poly-tui-freeze-probe",
        "persistent=false",
    ] {
        assert!(lines[0].contains(part), "{part}: {}", lines[0]);
    }

    let before = crate::audit::delta::mark();
    app.execute_command("incident START \"poly-tui-incident-probe\"");
    let lines =
        crate::audit::delta::lines_matching(&before, |l| l.contains("poly-tui-incident-probe"));
    assert_eq!(lines.len(), 1, "{lines:#?}");
    for part in [
        "action=IncidentStart",
        "via=tui",
        "headline=poly-tui-incident-probe",
        "persistent=false",
    ] {
        assert!(lines[0].contains(part), "{part}: {}", lines[0]);
    }
    assert!(
        lines[0].contains("reason=\"incident: poly-tui-incident-probe\""),
        "the reason the freeze holds: {}",
        lines[0]
    );
}

/// `:managed-apply` is a write like any other: refused in demo and by
/// a pin before anything is dispatched; otherwise the named action goes
/// out, both its lines carry its id, and the pending pill and toast say
/// what to do next.
#[tokio::test]
async fn managed_apply_is_gated_dispatched_and_reported() {
    let apply = aws_smithy_mocks::mock!(
        aws_sdk_elasticbeanstalk::Client::apply_environment_managed_action
    )
    .match_requests(|req| req.action_id() == Some("ma-1"))
    .then_output(|| {
        aws_sdk_elasticbeanstalk::operation::apply_environment_managed_action::ApplyEnvironmentManagedActionOutput::builder().build()
    });
    // The refresh a started update asks for, answered.
    let listing = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environments)
        .then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_environments::DescribeEnvironmentsOutput::builder().build()
        });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&apply, &listing]
    );
    let sdk = aws_config::SdkConfig::builder()
        .region(aws_config::Region::new("us-east-1"))
        .behavior_version(aws_config::BehaviorVersion::latest())
        .build();
    let client = crate::aws::AwsClient::for_tests(
        eb,
        aws_sdk_sqs::Client::new(&sdk),
        aws_sdk_cloudwatch::Client::new(&sdk),
        aws_sdk_cloudwatchlogs::Client::new(&sdk),
        aws_sdk_s3::Client::new(&sdk),
        aws_sdk_ec2::Client::new(&sdk),
    );
    let mut app = App::for_tests(client, crate::config::Config::default());
    app.environments = vec![mk_env("managed-apply-probe", "shop", "Web", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));

    app.demo_mode = true;
    app.execute_command("managed-apply ma-1");
    assert!(app.pending_actions.is_empty(), "demo refuses");
    app.demo_mode = false;
    app.cfg
        .safety_envs
        .insert("managed-apply-probe".into(), true);
    let refused_at = crate::audit::delta::mark();
    app.execute_command("managed-apply ma-1");
    assert!(app.pending_actions.is_empty(), "a pin refuses");
    // Under the label the dispatch would have used, so the refusal and
    // the writes that went through sit side by side in `ebman audit`.
    let refusals = crate::audit::delta::lines_for(&refused_at, "managed-apply-probe");
    assert!(
        refusals
            .iter()
            .any(|l| l.contains("stage=refused") && l.contains("action=ApplyManagedAction")),
        "{refusals:#?}"
    );
    assert!(
        app.error_message
            .as_deref()
            .is_some_and(|e| e.contains("safety.envs.managed-apply-probe")),
        "{:?}",
        app.error_message
    );
    assert_eq!(apply.num_calls(), 0, "nothing dispatched");

    app.cfg.safety_envs.clear();
    while app.msg_rx.try_recv().is_ok() {}
    let before = crate::audit::delta::mark();
    app.execute_command("managed-apply ma-1");
    assert_eq!(app.pending_actions.len(), 1, "tracked while it runs");
    let msg = loop {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(10), app.msg_rx.recv())
            .await
            .expect("a result within 10s")
            .expect("a message");
        if matches!(msg, AppMsg::ManagedApplied { .. }) {
            break msg;
        }
    };
    app.handle_msg(msg);
    assert_eq!(apply.num_calls(), 1, "the named action, once");
    assert!(
        matches!(app.load_state, crate::app::LoadState::Loading),
        "the env goes to Updating: the fleet is refreshed to show it"
    );
    let toasts: String = app.toasts.iter().map(|t| t.text.clone()).collect();
    assert!(
        toasts.contains("ma-1") && toasts.contains(":abort"),
        "{toasts}"
    );
    let lines = crate::audit::delta::lines_for(&before, "managed-apply-probe");
    for stage in ["stage=dispatched", "stage=completed"] {
        assert!(
            lines.iter().any(|l| l.contains(stage)
                && l.contains("action=ApplyManagedAction")
                && l.contains("action_id=ma-1")),
            "{stage}: {lines:#?}"
        );
    }

    app.execute_command("managed-apply");
    assert!(
        app.error_message
            .as_deref()
            .is_some_and(|e| e.contains("usage")),
        "{:?}",
        app.error_message
    );
}

/// A mocked worker env for `:dlq-redrive`: its queues, a move task
/// RUNNING when `running`, and the start and cancel SQS answers.
fn redrive_app(running: bool) -> (App, aws_smithy_mocks::Rule, aws_smithy_mocks::Rule) {
    redrive_app_with(running, "5")
}

/// The same worker env, its queues holding `depth` messages each.
fn redrive_app_with(
    running: bool,
    depth: &'static str,
) -> (App, aws_smithy_mocks::Rule, aws_smithy_mocks::Rule) {
    use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
    use aws_sdk_sqs::types::QueueAttributeName;
    let resources = aws_smithy_mocks::mock!(
        aws_sdk_elasticbeanstalk::Client::describe_environment_resources
    )
    .then_output(|| {
        aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput::builder()
            .environment_resources(
                aws_sdk_elasticbeanstalk::types::EnvironmentResourceDescription::builder()
                    .queues(
                        aws_sdk_elasticbeanstalk::types::Queue::builder()
                            .name("WorkerQueue")
                            .url("https://sqs/main")
                            .build(),
                    )
                    .build(),
            )
            .build()
    });
    let settings = aws_smithy_mocks::mock!(
        aws_sdk_elasticbeanstalk::Client::describe_configuration_settings
    )
    .then_output(|| {
        aws_sdk_elasticbeanstalk::operation::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder().build()
    });
    // Each queue its own ARN, so a start naming them the wrong way round
    // matches no rule.
    let attrs = |url: &'static str| {
        aws_smithy_mocks::mock!(aws_sdk_sqs::Client::get_queue_attributes)
            .match_requests(move |r| r.queue_url() == Some(url))
            .then_output(move || {
                let name = url.rsplit('/').next().unwrap_or_default();
                GetQueueAttributesOutput::builder()
                    .attributes(QueueAttributeName::ApproximateNumberOfMessages, depth)
                    .attributes(
                        QueueAttributeName::QueueArn,
                        format!("arn:aws:sqs:us-east-1:123456789012:{name}"),
                    )
                    .build()
            })
    };
    let (main_attrs, dlq_attrs) = (attrs("https://sqs/main"), attrs("https://sqs/main-dlq"));
    let tasks = aws_smithy_mocks::mock!(aws_sdk_sqs::Client::list_message_move_tasks)
        .match_requests(|r| r.source_arn() == Some("arn:aws:sqs:us-east-1:123456789012:main-dlq"))
        .then_output(move || {
            let mut b = aws_sdk_sqs::operation::list_message_move_tasks::ListMessageMoveTasksOutput::builder();
            if running {
                b = b.results(
                    aws_sdk_sqs::types::ListMessageMoveTasksResultEntry::builder()
                        .task_handle("task-running")
                        .status("RUNNING")
                        .approximate_number_of_messages_moved(3)
                        .approximate_number_of_messages_to_move(5)
                        .build(),
                );
            }
            b.build()
        });
    let start = aws_smithy_mocks::mock!(aws_sdk_sqs::Client::start_message_move_task)
        .match_requests(|r| {
            r.source_arn() == Some("arn:aws:sqs:us-east-1:123456789012:main-dlq")
                && r.destination_arn() == Some("arn:aws:sqs:us-east-1:123456789012:main")
        })
        .then_output(|| {
            aws_sdk_sqs::operation::start_message_move_task::StartMessageMoveTaskOutput::builder()
                .task_handle("task-new")
                .build()
        });
    let cancel = aws_smithy_mocks::mock!(aws_sdk_sqs::Client::cancel_message_move_task)
        .match_requests(|req| req.task_handle() == Some("task-running"))
        .then_output(|| {
            aws_sdk_sqs::operation::cancel_message_move_task::CancelMessageMoveTaskOutput::builder()
                .approximate_number_of_messages_moved(3)
                .build()
        });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&resources, &settings]
    );
    let sqs = aws_smithy_mocks::mock_client!(
        aws_sdk_sqs,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&main_attrs, &dlq_attrs, &tasks, &start, &cancel]
    );
    let sdk = aws_config::SdkConfig::builder()
        .region(aws_config::Region::new("us-east-1"))
        .behavior_version(aws_config::BehaviorVersion::latest())
        .build();
    let client = crate::aws::AwsClient::for_tests(
        eb,
        sqs,
        aws_sdk_cloudwatch::Client::new(&sdk),
        aws_sdk_cloudwatchlogs::Client::new(&sdk),
        aws_sdk_s3::Client::new(&sdk),
        aws_sdk_ec2::Client::new(&sdk),
    );
    let mut app = App::for_tests(client, crate::config::Config::default());
    app.environments = vec![mk_env("redrive-probe-wk", "shop", "Worker", "Yellow")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    while app.msg_rx.try_recv().is_ok() {}
    (app, start, cancel)
}

async fn next_redrive_toast(app: &mut App) -> String {
    loop {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(10), app.msg_rx.recv())
            .await
            .expect("a result within 10s")
            .expect("a message");
        let done = matches!(msg, AppMsg::RedriveDone { .. });
        app.handle_msg(msg);
        if done {
            return app.toasts.iter().map(|t| t.text.clone()).collect();
        }
    }
}

/// `:dlq-redrive` starts the move, audited with its task; refuses while
/// one runs; `cancel` stops the running one; a pin refuses both; and a
/// web env has no dead-letter queue to redrive.
#[tokio::test]
async fn dlq_redrive_starts_refuses_and_cancels() {
    let (mut app, start, _) = redrive_app(false);
    let before = crate::audit::delta::mark();
    app.execute_command("dlq-redrive");
    assert_eq!(app.pending_actions.len(), 1);
    let toasts = next_redrive_toast(&mut app).await;
    assert!(toasts.contains("redrive started"), "{toasts}");
    assert_eq!(start.num_calls(), 1);
    let lines = crate::audit::delta::lines_for(&before, "redrive-probe-wk");
    assert!(
        lines.iter().any(|l| l.contains("stage=completed")
            && l.contains("action=DlqRedrive")
            && l.contains("task=task-new")),
        "{lines:#?}"
    );

    // An empty dead-letter queue has nothing to move: refused, as MCP's
    // plan refuses it, though `status` still reads it.
    let (mut app, start, _) = redrive_app_with(false, "0");
    let empty_at = crate::audit::delta::mark();
    app.execute_command("dlq-redrive");
    let toasts = next_redrive_toast(&mut app).await;
    assert!(toasts.contains("is empty: nothing to redrive"), "{toasts}");
    assert_eq!(start.num_calls(), 0);
    assert!(
        !crate::audit::delta::lines_for(&empty_at, "redrive-probe-wk")
            .iter()
            .any(|l| l.contains("stage=dispatched")),
        "refused before anything is audited as dispatched"
    );

    let (mut app, start, cancel) = redrive_app(true);
    // `status` lists the running task, from the dead-letter queue's ARN.
    app.execute_command("dlq-redrive status");
    let body = loop {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(10), app.msg_rx.recv())
            .await
            .expect("an overlay within 10s")
            .expect("a message");
        if let AppMsg::TextOverlay { body, .. } = msg {
            break body;
        }
    };
    assert!(body.contains("RUNNING  3 of 5 moved"), "{body}");
    let running_at = crate::audit::delta::mark();
    app.execute_command("dlq-redrive");
    let toasts = next_redrive_toast(&mut app).await;
    assert!(toasts.contains("already running"), "{toasts}");
    assert!(
        !crate::audit::delta::lines_for(&running_at, "redrive-probe-wk")
            .iter()
            .any(|l| l.contains("stage=dispatched") && l.contains("action=DlqRedrive")),
        "a refused start is not audited as dispatched"
    );
    assert_eq!(start.num_calls(), 0, "SQS would refuse a second task");
    app.toasts.clear();
    app.execute_command("dlq-redrive cancel");
    let toasts = next_redrive_toast(&mut app).await;
    assert!(toasts.contains("cancelled after about 3"), "{toasts}");
    assert_eq!(cancel.num_calls(), 1);

    let (mut app, start, cancel) = redrive_app(true);
    app.cfg.safety_envs.insert("redrive-probe-wk".into(), true);
    let refused_at = crate::audit::delta::mark();
    app.execute_command("dlq-redrive");
    app.execute_command("dlq-redrive cancel");
    assert!(app.pending_actions.is_empty(), "a pin refuses both");
    let refusals = crate::audit::delta::lines_for(&refused_at, "redrive-probe-wk");
    for label in ["action=DlqRedrive", "action=dlq-redrive-cancel"] {
        assert!(
            refusals
                .iter()
                .any(|l| l.contains("stage=refused") && l.contains(label)),
            "{label}: {refusals:#?}"
        );
    }
    assert_eq!((start.num_calls(), cancel.num_calls()), (0, 0));

    app.environments = vec![mk_env("web-probe", "shop", "Web", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("dlq-redrive");
    assert!(
        app.error_message
            .as_deref()
            .is_some_and(|e| e.contains("not a worker env")),
        "{:?}",
        app.error_message
    );
}

/// `:version-lifecycle` sets the policy under the app's own role, says
/// what it replaced, and `undo` puts that back; a pin refuses it under
/// the label the dispatch uses.
#[tokio::test]
async fn version_lifecycle_sets_says_what_it_replaced_and_undoes() {
    use aws_sdk_elasticbeanstalk::operation as op;
    use aws_sdk_elasticbeanstalk::types::{
        ApplicationDescription, ApplicationResourceLifecycleConfig,
        ApplicationVersionLifecycleConfig, MaxCountRule,
    };
    let apps = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_applications)
        .then_output(|| {
            op::describe_applications::DescribeApplicationsOutput::builder()
                .applications(
                    ApplicationDescription::builder()
                        .application_name("shop")
                        .resource_lifecycle_config(
                            ApplicationResourceLifecycleConfig::builder()
                                .service_role("shop-role")
                                .version_lifecycle_config(
                                    ApplicationVersionLifecycleConfig::builder()
                                        .max_count_rule(
                                            MaxCountRule::builder()
                                                .enabled(true)
                                                .max_count(100)
                                                .delete_source_from_s3(false)
                                                .build()
                                                .unwrap(),
                                        )
                                        // Off, but holding a value and its
                                        // own source flag: an undo keeps both.
                                        .max_age_rule(
                                            aws_sdk_elasticbeanstalk::types::MaxAgeRule::builder()
                                                .enabled(false)
                                                .max_age_in_days(90)
                                                .delete_source_from_s3(true)
                                                .build()
                                                .unwrap(),
                                        )
                                        .build(),
                                )
                                .build(),
                        )
                        .build(),
                )
                .build()
        });
    let count_of = |n: i32| {
        aws_smithy_mocks::mock!(
            aws_sdk_elasticbeanstalk::Client::update_application_resource_lifecycle
        )
        .match_requests(move |r| {
            let c = r.resource_lifecycle_config();
            c.and_then(|c| c.service_role()) == Some("shop-role")
                && c.and_then(|c| c.version_lifecycle_config())
                    .and_then(|v| v.max_count_rule())
                    .is_some_and(|m| m.enabled() && m.max_count() == Some(n))
        })
        .then_output(|| {
            op::update_application_resource_lifecycle::UpdateApplicationResourceLifecycleOutput::builder().build()
        })
    };
    let set_200 = count_of(200);
    // The undo sends both rules back exactly as they were read.
    let back_to_100 = aws_smithy_mocks::mock!(
        aws_sdk_elasticbeanstalk::Client::update_application_resource_lifecycle
    )
    .match_requests(|r| {
        let v = r
            .resource_lifecycle_config()
            .and_then(|c| c.version_lifecycle_config());
        let count = v.and_then(|v| v.max_count_rule());
        let age = v.and_then(|v| v.max_age_rule());
        count.is_some_and(|m| {
            m.enabled() && m.max_count() == Some(100) && m.delete_source_from_s3() == Some(false)
        }) && age.is_some_and(|a| {
            !a.enabled() && a.max_age_in_days() == Some(90) && a.delete_source_from_s3() == Some(true)
        })
    })
    .then_output(|| {
        op::update_application_resource_lifecycle::UpdateApplicationResourceLifecycleOutput::builder().build()
    });
    let quota =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_account_attributes)
            .then_output(|| {
                op::describe_account_attributes::DescribeAccountAttributesOutput::builder().build()
            });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&apps, &set_200, &back_to_100, &quota]
    );
    let sdk = aws_config::SdkConfig::builder()
        .region(aws_config::Region::new("us-east-1"))
        .behavior_version(aws_config::BehaviorVersion::latest())
        .build();
    let client = crate::aws::AwsClient::for_tests(
        eb,
        aws_sdk_sqs::Client::new(&sdk),
        aws_sdk_cloudwatch::Client::new(&sdk),
        aws_sdk_cloudwatchlogs::Client::new(&sdk),
        aws_sdk_s3::Client::new(&sdk),
        aws_sdk_ec2::Client::new(&sdk),
    );
    let mut app = App::for_tests(client, crate::config::Config::default());
    app.environments = vec![
        mk_env("lifecycle-probe", "shop", "Web", "Green"),
        mk_env("lifecycle-prod", "shop", "Web", "Green"),
        mk_env("lifecycle-other", "blog", "Web", "Green"),
        {
            let mut eu = mk_env("lifecycle-eu", "shop", "Web", "Green");
            eu.region = Some("eu-west-2".into());
            eu
        },
    ];
    app.rebuild_view();
    let probe_row = app
        .view
        .filtered()
        .iter()
        .position(|&i| app.environments[i].name == "lifecycle-probe")
        .expect("listed");
    app.table_state.select(Some(probe_row));
    while app.msg_rx.try_recv().is_ok() {}
    async fn next_set(app: &mut App) -> String {
        loop {
            let msg = tokio::time::timeout(std::time::Duration::from_secs(10), app.msg_rx.recv())
                .await
                .expect("a result within 10s")
                .expect("a message");
            let done = matches!(msg, AppMsg::LifecycleSet { .. });
            app.handle_msg(msg);
            if done {
                return app.toasts.iter().map(|t| t.text.clone()).collect();
            }
        }
    }

    // With no argument it shows the selected env's application's policy.
    app.execute_command("version-lifecycle");
    let body = loop {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(10), app.msg_rx.recv())
            .await
            .expect("an overlay within 10s")
            .expect("a message");
        if let AppMsg::TextOverlay { body, .. } = msg {
            break body;
        }
    };
    assert!(body.contains("retention: max 100 versions"), "{body}");
    app.execute_command("version-lifecycle undo");
    assert!(
        app.error_message
            .as_deref()
            .is_some_and(|e| e.contains("nothing") || e.contains("no retention change")),
        "nothing to undo yet: {:?}",
        app.error_message
    );
    let before = crate::audit::delta::mark();
    app.execute_command("version-lifecycle max-count 200");
    let toasts = next_set(&mut app).await;
    assert!(
        toasts.contains("max 200 versions") && toasts.contains("was max 100 versions"),
        "{toasts}"
    );
    assert_eq!(set_200.num_calls(), 1, "under the app's own role");
    let lines = crate::audit::delta::lines_for(&before, "shop");
    assert!(
        lines.iter().any(|l| l.contains("action=VersionLifecycle")
            && l.contains("stage=completed")
            && l.contains("max 100 versions")),
        "{lines:#?}"
    );

    app.toasts.clear();
    app.execute_command("version-lifecycle undo");
    let toasts = next_set(&mut app).await;
    assert!(toasts.contains("restored: max 100 versions"), "{toasts}");
    assert_eq!(back_to_100.num_calls(), 1);
    app.error_message = None;
    app.execute_command("version-lifecycle undo");
    assert!(
        app.error_message
            .as_deref()
            .is_some_and(|e| e.contains("no retention change")),
        "one undo per change: {:?}",
        app.error_message
    );

    // A pin on another application's env does not refuse it, nor one on
    // this application's env in another region, whose policy is its own...
    app.cfg.safety_envs.insert("lifecycle-other".into(), true);
    app.cfg.safety_envs.insert("lifecycle-eu".into(), true);
    let pending_before = app.pending_actions.len();
    app.execute_command("version-lifecycle off");
    assert_eq!(
        app.pending_actions.len(),
        pending_before + 1,
        "another app's pin is not this one's"
    );
    // ...but one on any env of this application does, though it is not
    // the env selected: the policy, and --delete-source, reach them all.
    app.cfg.safety_envs.insert("lifecycle-prod".into(), true);
    let refused_at = crate::audit::delta::mark();
    let pending_before = app.pending_actions.len();
    app.execute_command("version-lifecycle off");
    assert_eq!(
        app.pending_actions.len(),
        pending_before,
        "nothing dispatched"
    );
    let refusals = crate::audit::delta::lines_for(&refused_at, "lifecycle-prod");
    assert!(
        refusals
            .iter()
            .any(|l| l.contains("stage=refused") && l.contains("action=VersionLifecycle")),
        "{refusals:#?}"
    );
}
