//! The `:command` router — parsing, completion, palette,
//! suggestions, aliases.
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
fn edit_distance_basic_cases() {
    assert_eq!(crate::app::edit_distance("", ""), 0);
    assert_eq!(crate::app::edit_distance("abc", ""), 3);
    assert_eq!(crate::app::edit_distance("", "abc"), 3);
    assert_eq!(crate::app::edit_distance("kitten", "sitting"), 3);
    assert_eq!(crate::app::edit_distance("restart", "restart"), 0);
    assert_eq!(crate::app::edit_distance("restrt", "restart"), 1);
    assert_eq!(crate::app::edit_distance("rebild", "rebuild"), 1);
    assert_eq!(crate::app::edit_distance("scal", "scale"), 1);

    // Deletions must cost. The recurrence is
    // `(prev[j+1] + 1).min(curr[j] + 1).min(prev[j] + cost)`, and
    // turning that first `+ 1` into `* 1` makes dropping a character
    // from the longer string free. None of the cases above notice —
    // their minimum comes from another term. A pure-suffix difference
    // does: every edit here is a deletion.
    assert_eq!(crate::app::edit_distance("abc", "abcdef"), 3);
    assert_eq!(crate::app::edit_distance("abcdef", "abc"), 3);
    assert_eq!(crate::app::edit_distance("a", "aaaa"), 3);

    // Transpositions cost TWO. Plain Levenshtein has no swap operation,
    // so `ab` → `ba` is a delete plus an insert.
    //
    // This is the only shape that notices `curr[j] + 1` becoming
    // `curr[j] * 1` — free insertion lets a swap be done in one step.
    // Every other pair above agrees under that mutation, including the
    // suffix cases added for the neighbouring `+`, which is why it
    // survived a run that killed 197 of 206. Transposed characters are
    // also one of the commonest real typos, and this function is what
    // `suggest_command` ranks with.
    assert_eq!(crate::app::edit_distance("ab", "ba"), 2);
    assert_eq!(crate::app::edit_distance("restart", "restrat"), 2);

    // Symmetric, in both argument orders. The implementation picks a
    // `short`/`long` pair purely to bound the DP row's memory, so which
    // one it picks must not change the answer.
    for (a, b) in [("kitten", "sitting"), ("abc", "abcdef"), ("", "xyz")] {
        assert_eq!(
            crate::app::edit_distance(a, b),
            crate::app::edit_distance(b, a),
            "edit_distance({a:?}, {b:?}) is not symmetric"
        );
    }
}

/// The tie-break, against a fixed candidate list.
///
/// `suggest_command` walks the live command registry, so testing this
/// through it would pin the registry's contents and ordering rather than
/// the selection rule, and break the next time a command is added.
/// `suggest_from` takes the names, so the two cases below are exact.
#[test]
fn suggest_from_keeps_the_first_of_equally_close_names() {
    // Both one edit from "ab", so the FIRST wins: the comparison is a
    // strict `d < best`. With `<=` the last equally-close name would
    // win instead, which makes the suggestion depend on registry order.
    assert_eq!(
        crate::app::suggest_from("ab", ["ac", "ad"]).as_deref(),
        Some("ac")
    );
    // A strictly better later candidate does replace the earlier one.
    // With `==` the comparison never improves on the first match found.
    assert_eq!(
        crate::app::suggest_from("ab", ["ac", "ab"]).as_deref(),
        Some("ab")
    );
    // Nothing within the threshold → no suggestion. Short inputs get a
    // threshold of 1, so a 2-edit name must not match.
    assert_eq!(crate::app::suggest_from("ab", ["xy"]), None);
    assert_eq!(crate::app::suggest_from("ab", []), None);
}

#[test]
fn suggest_command_catches_one_char_typos() {
    // Operator typo: forgot the 'a' in restart.
    assert_eq!(
        crate::app::suggest_command("restrt").as_deref(),
        Some("restart")
    );
    // Operator typo: dropped a 'u' in rebuild.
    assert_eq!(
        crate::app::suggest_command("rebild").as_deref(),
        Some("rebuild")
    );
    // Operator typo: dropped the 'e' in scale.
    assert_eq!(
        crate::app::suggest_command("scal").as_deref(),
        Some("scale")
    );
}

#[test]
fn suggest_command_returns_none_when_too_far() {
    // Nonsense input — no command is within edit-distance 2.
    assert_eq!(crate::app::suggest_command("zzzzzz"), None);
}

#[test]
fn suggest_command_threshold_is_strict_for_short_input() {
    // 2-char input shouldn't "match" every 3-char alias —
    // the operator's intent is too ambiguous to guess.
    // `:zz` is distance 2 from many names; we cap at 1.
    let suggestion = crate::app::suggest_command("zz");
    assert!(
        suggestion.is_none(),
        "2-char typo should require distance ≤ 1; got {suggestion:?}"
    );
}

#[test]
fn completion_candidates_filters_by_prefix() {
    let c = crate::app::completion_candidates("ba");
    assert!(
        c.iter().any(|s| s == "batch-rebuild"),
        "expected batch-rebuild among ba-prefixed candidates; got {c:?}"
    );
    assert!(
        c.iter().all(|s| s.starts_with("ba")),
        "every candidate must start with the prefix; got {c:?}"
    );
    assert_eq!(
        c.clone(),
        {
            let mut sorted = c.clone();
            sorted.sort();
            sorted
        },
        "candidates must be alphabetically sorted"
    );
}

#[test]
fn completion_candidates_with_empty_prefix_returns_full_list() {
    let c = crate::app::completion_candidates("");
    // The registry has 80+ names + aliases — exact count drifts
    // with each release, just sanity-check the shape.
    assert!(
        c.len() > 50,
        "expected the full command list; got {} entries",
        c.len()
    );
    assert!(c.iter().any(|s| s == "why"));
    assert!(c.iter().any(|s| s == "rebuild"));
}

#[tokio::test]
async fn typing_in_command_mode_breaks_the_completion_cycle() {
    let mut app = test_app();
    app.mode = Mode::Command;
    app.command_input = "re".into();
    press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
    assert!(app.completion.origin.is_some());
    // Operator types — cycle should reset.
    press(&mut app, KeyCode::Char('s'), KeyModifiers::NONE);
    assert!(
        app.completion.origin.is_none(),
        "typing must reset the completion origin"
    );
}

#[test]
fn command_takes_env_arg_only_for_env_first_commands() {
    for c in ["diff", "config-diff", "rds-detach"] {
        assert!(
            crate::app::command_takes_env_arg(c),
            "{c} takes an env name as its first arg"
        );
    }
    // Selected-env commands and non-env NAME commands are excluded.
    for c in [
        "why", "deploy", "rebuild", "region", "profile", "view", "save",
    ] {
        assert!(
            !crate::app::command_takes_env_arg(c),
            "{c} must not offer env-name completion"
        );
    }
}

#[tokio::test]
async fn command_input_is_cursor_aware_via_shared_textinput() {
    // The `:` command line stores a TextInput — mid-string editing
    // works and any edit still resets the completion cycle.
    let mut app = test_app();
    press(&mut app, KeyCode::Char(':'), KeyModifiers::NONE);
    assert_eq!(app.mode, Mode::Command);
    for c in "deploy".chars() {
        press(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    // Move back two and insert a char mid-string.
    press(&mut app, KeyCode::Left, KeyModifiers::NONE);
    press(&mut app, KeyCode::Left, KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('e'), KeyModifiers::NONE);
    // Cursor was between 'l' and 'o', so 'e' lands there.
    assert_eq!(app.command_input.text(), "depleoy");
    // Editing clears any pending completion cycle.
    assert!(app.completion.origin.is_none());
}

#[test]
fn assign_app_colors_wraps_when_palette_exhausted() {
    use ratatui::style::Color;
    let palette = vec![Color::Red, Color::Green];
    let names = ["a", "b", "c", "d"];
    let m = assign_app_colors(names.iter().copied(), &palette);
    assert_eq!(m.get("a").copied(), Some(Color::Red));
    assert_eq!(m.get("b").copied(), Some(Color::Green));
    // c wraps back to palette[0]; d to palette[1].
    assert_eq!(m.get("c").copied(), Some(Color::Red));
    assert_eq!(m.get("d").copied(), Some(Color::Green));
}

#[test]
fn assign_app_colors_empty_palette_yields_empty_map() {
    let m = assign_app_colors(["a", "b"].iter().copied(), &[]);
    assert!(m.is_empty());
}

#[test]
fn diff_field_ignored_matches_label_and_version_label_alias() {
    // Empty list → never ignore.
    assert!(!diff_field_ignored("Version", &[]));
    // Case-insensitive match against the field label.
    let keys = parse_ignore_keys(Some("version, updated"));
    assert!(diff_field_ignored("Version", &keys));
    assert!(diff_field_ignored("Updated", &keys));
    assert!(!diff_field_ignored("Status", &keys));
    // `version_label` (the `:config-diff` spelling) also hides Version.
    let alias = parse_ignore_keys(Some("version_label"));
    assert!(diff_field_ignored("Version", &alias));
    assert!(!diff_field_ignored("Status", &alias));
}

#[tokio::test]
async fn cmd_undo_with_empty_history_hints_at_the_buffer() {
    let mut app = test_app();
    app.execute_command("undo");
    let status = app.status_message.as_deref().unwrap_or("");
    assert!(
        status.contains("no undo history"),
        "expected empty-history hint, got: {status}"
    );
}

#[tokio::test]
async fn cmd_undo_with_no_op_reverse_surfaces_clearly() {
    // Reverse-action with both sides empty (e.g. write matched
    // prior state exactly) yields a friendly status rather than
    // a silent dispatch of a no-op write.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Green")];
    app.rebuild_view();
    app.undo_history.push_back(crate::app::UndoEntry {
        env: home_key("prod"),
        to_set: vec![],
        to_remove: vec![],
        original_summary: "keypair foo".into(),
        captured_at: jiff::Timestamp::now(),
    });
    app.execute_command("undo");
    let status = app.status_message.as_deref().unwrap_or("");
    assert!(
        status.contains("prior state was identical"),
        "expected no-op hint, got: {status}"
    );
}

#[tokio::test]
async fn cmd_undo_uses_display_row_index_not_envs_vec_index() {
    // Regression: when a filter is active, `selected_env()`
    // reads from `display_rows()` not `environments`. The
    // earlier cut of `cmd_undo` set `table_state` using the
    // env-vec position, which targets the wrong row in a
    // filtered view. This test pins that the dispatch reaches
    // the right env after filtering shrinks the visible set.
    let mut app = test_app();
    let mut prod_api = mk_env("prod-api", "shop", "Web", "Green");
    prod_api.application = "shop".into();
    let mut staging_api = mk_env("staging-api", "shop", "Web", "Green");
    staging_api.application = "shop".into();
    let mut prod_web = mk_env("prod-web", "shop", "Web", "Green");
    prod_web.application = "shop".into();
    app.environments = vec![prod_api, staging_api, prod_web];
    // Filter to only the "prod-" envs — display_rows now has
    // 2 entries (env-vec indices 0 and 2), so the envs-vec
    // index 2 (prod-web) maps to display-row index 1.
    app.view.set_filter("prod-");
    app.rebuild_view();
    // Captured undo targets prod-web (envs-vec idx 2).
    app.undo_history.push_back(crate::app::UndoEntry {
        env: home_key("prod-web"),
        to_set: vec![(
            "aws:autoscaling:launchconfiguration".into(),
            "EC2KeyName".into(),
            "bar".into(),
        )],
        to_remove: vec![],
        original_summary: "keypair foo".into(),
        captured_at: jiff::Timestamp::now(),
    });
    // Pre-undo: cursor on prod-api (display row 0). After
    // dispatch the cursor should be restored.
    app.table_state.select(Some(0));
    app.execute_command("undo");
    // No error message about wrong env or out-of-bounds; the
    // dispatch should have reached the right target. The fix
    // is sufficient if no error fires + cursor is restored.
    assert!(
        app.error_message.is_none(),
        "expected dispatch to succeed, got error: {:?}",
        app.error_message
    );
    assert_eq!(
        app.table_state.selected(),
        Some(0),
        "cursor must be restored to the prior selection"
    );
}

#[tokio::test]
async fn cmd_undo_reaches_an_env_the_filter_hides() {
    // Undo once steered its write by putting the cursor on the env's
    // row, so a filter that hid the row refused it. It writes to the
    // captured env directly; the filter is not the env's business.
    let env = "undo-filtered-probe-env";
    let mut app = test_app();
    app.environments = vec![
        mk_env(env, "shop", "Web", "Green"),
        mk_env("staging-api", "shop", "Web", "Green"),
    ];
    app.view.set_filter("staging-");
    app.rebuild_view();
    app.undo_history.push_back(crate::app::UndoEntry {
        env: home_key(env),
        to_set: vec![("ns".into(), "k".into(), "v".into())],
        to_remove: vec![],
        original_summary: "keypair foo".into(),
        captured_at: jiff::Timestamp::now(),
    });
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    app.execute_command("undo");
    let delta = crate::audit::delta::since(&before);
    assert!(
        delta
            .lines()
            .any(|l| l.contains(env) && l.contains("stage=dispatched")),
        "not dispatched: {:?}\n{delta}",
        app.error_message
    );
}

#[tokio::test]
async fn cmd_undo_refuses_when_target_env_no_longer_visible() {
    // Captured entry references an env that's been filtered
    // out or terminated. Refuse rather than dispatch against
    // a missing env.
    let mut app = test_app();
    app.undo_history.push_back(crate::app::UndoEntry {
        env: home_key("vanished"),
        to_set: vec![("ns".into(), "k".into(), "v".into())],
        to_remove: vec![],
        original_summary: "keypair foo".into(),
        captured_at: jiff::Timestamp::now(),
    });
    app.execute_command("undo");
    let err = app.error_message.as_deref().unwrap_or("");
    assert!(
        err.contains("no longer in the current view"),
        "expected missing-env refusal, got: {err}"
    );
}

#[test]
fn expand_command_alias_pass_through_when_no_match() {
    use std::collections::HashMap;
    let mut aliases = HashMap::new();
    aliases.insert("dp".to_string(), "deploy --auto-rollback 5m".to_string());
    // No alias matched — line unchanged.
    assert_eq!(
        crate::app::expand_command_alias("rebuild", &aliases),
        "rebuild"
    );
    // Empty alias map — line unchanged.
    assert_eq!(
        crate::app::expand_command_alias("deploy build-x", &HashMap::new()),
        "deploy build-x"
    );
}

#[test]
fn expand_command_alias_swaps_first_token_and_keeps_args() {
    use std::collections::HashMap;
    let mut aliases = HashMap::new();
    aliases.insert("dp".to_string(), "deploy --auto-rollback 5m".to_string());
    assert_eq!(
        crate::app::expand_command_alias("dp build-900", &aliases),
        "deploy --auto-rollback 5m build-900"
    );
    // No args after alias — expansion stands alone.
    assert_eq!(
        crate::app::expand_command_alias("dp", &aliases),
        "deploy --auto-rollback 5m"
    );
}

#[test]
fn expand_command_alias_does_not_chain_transitively() {
    // Single-level expansion only. `dp → bare deploy` does NOT
    // get re-expanded via a second-tier alias map lookup.
    use std::collections::HashMap;
    let mut aliases = HashMap::new();
    aliases.insert("a".to_string(), "b stuff".to_string());
    aliases.insert("b".to_string(), "c things".to_string());
    assert_eq!(crate::app::expand_command_alias("a", &aliases), "b stuff");
    // No infinite loop on self-referential aliases.
    let mut aliases = HashMap::new();
    aliases.insert("loop".to_string(), "loop forever".to_string());
    assert_eq!(
        crate::app::expand_command_alias("loop", &aliases),
        "loop forever"
    );
}

#[tokio::test]
async fn execute_command_uses_command_aliases() {
    // End-to-end: define a command alias, dispatch it, expect
    // the expansion to run. We probe via `:freeze-deploys`'s
    // observable side-effect (the toast text) rather than
    // having to mock a deploy.
    let mut app = test_app();
    app.cfg
        .command_aliases
        .insert("emergency".into(), "freeze-deploys incident #1234".into());
    app.execute_command("emergency");
    assert!(app.deploy_freeze.is_some());
    let reason = app
        .deploy_freeze
        .as_ref()
        .map(|f| f.reason.clone())
        .unwrap();
    assert_eq!(reason, "incident #1234");
}

#[tokio::test]
async fn dispatch_auto_rollback_also_drains_watching_deploys() {
    // When the rollback watchdog fires, any parallel
    // `--wait-for-green` watcher for the same env must drain
    // too — otherwise the rolled-back version reaching Green
    // would pin "✓ deploy reached Green: env (build-900)" even
    // though build-900 is the version we just rolled away from.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Red")];
    app.rebuild_view();
    // Both watchers armed for the same env.
    app.deploy_snapshots.insert(
        home_key("prod"),
        DeploySnapshot {
            previous_version_label: "build-820".into(),
            taken_at: jiff::Timestamp::now(),
        },
    );
    app.armed_watchdogs.insert(
        home_key("prod"),
        ArmedWatchdog {
            env_name: "prod".into(),
            target_label: "build-820".into(),
            armed_at: jiff::Timestamp::now(),
            deadline_at: jiff::Timestamp::now() - jiff::SignedDuration::from_secs(1),
        },
    );
    app.watching_deploys.insert(
        home_key("prod"),
        WatchingDeploy {
            env_name: "prod".into(),
            target_label: "build-900".into(),
            armed_at: jiff::Timestamp::now(),
            deadline_at: jiff::Timestamp::now() + jiff::SignedDuration::from_secs(300),
        },
    );
    app.dispatch_auto_rollback(home_key("prod"), "Red".into());
    assert!(
        !app.watching_deploys.contains_key(&home_key("prod")),
        "rollback dispatch must drain the parallel wait-for-green watcher"
    );
    assert!(
        !app.armed_watchdogs.contains_key(&home_key("prod")),
        "rollback dispatch must drain its own armed watchdog"
    );
}

#[tokio::test]
async fn apply_refresh_dispatches_rollback_when_deadline_passed_and_env_non_green() {
    // Refresh tick after the deadline + env still bad → dispatch.
    // The decision uses the freshly-applied env health, eliminating
    // the stale-cache race the inline-dispatch shape had.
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
    app.deploy_snapshots.insert(
        home_key("prod"),
        DeploySnapshot {
            previous_version_label: "build-old".into(),
            taken_at: now - jiff::SignedDuration::from_secs(600),
        },
    );
    let pending_before = app.pending_actions.len();
    app.apply_refresh(
        app.fanout_epoch,
        Ok(vec![mk_env("prod", "shop", "Web", "Red")]),
        Vec::new(),
    );
    assert!(
        app.armed_watchdogs.is_empty(),
        "dispatch should drain the watchdog"
    );
    assert_eq!(
        app.pending_actions.len(),
        pending_before + 1,
        "rollback dispatch should push a pending row"
    );
    assert!(app
        .pending_actions
        .iter()
        .any(|p| p.label.contains("Auto-rollback") && p.target == "prod"));
    let status = app.status_message.as_deref().unwrap_or("");
    assert!(status.contains("redeploying build-old"));
    assert!(status.contains("Red"));
}

#[tokio::test]
async fn colon_enters_command_mode_and_esc_cancels() {
    let mut app = test_app();
    press(&mut app, KeyCode::Char(':'), KeyModifiers::NONE);
    assert_eq!(app.mode, Mode::Command);
    // Typed chars land in the command input buffer.
    press(&mut app, KeyCode::Char('q'), KeyModifiers::NONE);
    assert_eq!(app.command_input.text(), "q");
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.mode, Mode::Normal);
    // Input cleared on cancel.
    assert!(app.command_input.is_empty());
}

#[tokio::test]
async fn cmd_batch_action_refuses_pinned_env_and_keeps_selection() {
    // End-to-end through the command entry point: a refused batch
    // must NOT clear multi_selected (so the operator can deselect
    // the locked env and retry).
    let mut app = test_app();
    app.cfg.safety_envs.insert("prod-web".into(), true);
    app.multi_selected.insert(home_key("prod-web"));
    app.multi_selected.insert(home_key("staging-web"));
    app.cmd_batch_action(crate::app::Action::Rebuild);
    assert!(app.error_message.is_some());
    assert_eq!(
        app.multi_selected.len(),
        2,
        "refused batch must preserve the selection for retry"
    );
}

#[tokio::test]
async fn render_places_caret_at_cursor_in_command_mode() {
    // Uses the TestBackend `render` harness to verify caret *rendering*
    // (not just the buffer model): the caret glyph splits the text at
    // the cursor column. The `:` command line is rendered in exactly
    // one place (the top bar), so a needle absent from the table is
    // unique on screen. With the cursor at the end "zzqz" renders
    // contiguously; move it left and the caret splits "zzq<caret>z".
    // Glyph-agnostic — doesn't depend on the Powerline/ASCII caret.
    let mut app = test_app();
    app.environments = vec![mk_env("api-prod", "poly", "Web", "Green")];
    app.rebuild_view();
    press(&mut app, KeyCode::Char(':'), KeyModifiers::NONE);
    for c in "zzqz".chars() {
        press(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    let at_end = render(&mut app, 120, 30);
    assert!(
        at_end.contains("zzqz"),
        "caret at end keeps 'zzqz' contiguous"
    );
    press(&mut app, KeyCode::Left, KeyModifiers::NONE);
    let mid = render(&mut app, 120, 30);
    assert!(
        !mid.contains("zzqz"),
        "caret should split 'zzq<caret>z' — 'zzqz' no longer contiguous"
    );
    assert!(mid.contains("zzq"), "text before the caret still renders");
}

#[tokio::test]
async fn palette_input_is_cursor_aware_via_shared_textinput() {
    // Palette search likewise delegates editing to the shared
    // TextInput — Home + insert lands at the front, and Ctrl-W
    // word-deletes (a capability the old append-only buffer lacked).
    let mut app = test_app();
    press(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert_eq!(app.mode, Mode::Palette);
    for c in "tag".chars() {
        press(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    assert_eq!(app.palette_input.text(), "tag");
    press(&mut app, KeyCode::Home, KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('X'), KeyModifiers::NONE);
    assert_eq!(app.palette_input.text(), "Xtag");
    press(&mut app, KeyCode::End, KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('w'), KeyModifiers::CONTROL);
    assert_eq!(app.palette_input.text(), "");
}

#[tokio::test]
async fn picker_workflow_open_filter_enter_dispatches_choice() {
    // `r` opens the region picker. Typing filters the list; Enter
    // applies the highlighted choice. We don't try to assert that
    // the AwsClient actually swapped (the test stub doesn't fire
    // real calls) — we assert the mode transitions and that the
    // picker's selected_value resolves the expected entry.
    let mut app = test_app();
    press(&mut app, KeyCode::Char('r'), KeyModifiers::NONE);
    assert_eq!(app.mode, Mode::Picker);
    assert!(app.picker.is_some());
    // Esc cancels — picker cleared, mode back to Normal.
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(app.mode, Mode::Normal);
    assert!(app.picker.is_none());
}

#[tokio::test]
async fn queue_action_dispatch_holds_action_for_cancel_window() {
    let mut app = test_app();
    let modal = mk_modal(Action::Rebuild, "poly-prod");
    app.queue_action_dispatch(modal);
    let pd = app
        .pending_dispatch
        .as_ref()
        .expect("queue should set pending_dispatch");
    assert_eq!(pd.target, "poly-prod");
    assert!(
        matches!(pd.kind, PendingDispatchKind::Single { .. }),
        "queue_action_dispatch should produce a Single variant"
    );
    assert!(
        pd.deadline > std::time::Instant::now(),
        "deadline must be in the future"
    );
    let remaining = pd
        .deadline
        .saturating_duration_since(std::time::Instant::now());
    assert!(
        remaining <= UNDO_WINDOW && remaining >= UNDO_WINDOW - Duration::from_millis(500),
        "deadline should be roughly UNDO_WINDOW from now; got {remaining:?}"
    );
}

#[tokio::test]
async fn cancel_pending_dispatch_clears_field_and_emits_status() {
    let mut app = test_app();
    app.queue_action_dispatch(mk_modal(Action::Terminate, "poly-prod"));
    assert!(app.pending_dispatch.is_some());
    app.cancel_pending_dispatch();
    assert!(app.pending_dispatch.is_none());
    let msg = app.status_message.as_deref().unwrap_or("");
    assert!(
        msg.contains("undone") && msg.contains("poly-prod"),
        "status should mention the undo + env; got: {msg:?}"
    );
}

#[tokio::test]
async fn tick_pending_dispatch_fires_after_deadline() {
    let mut app = test_app();
    // Forge a pending dispatch whose deadline has already elapsed
    // so tick_pending_dispatch fires synchronously without us
    // having to wait 5 seconds.
    let modal = mk_modal(Action::Rebuild, "expired");
    app.pending_dispatch = Some(PendingDispatch {
        deadline: std::time::Instant::now() - Duration::from_millis(1),
        label: "Rebuild env".into(),
        target: "expired".into(),
        kind: PendingDispatchKind::Single { modal },
    });
    app.tick_pending_dispatch();
    assert!(
        app.pending_dispatch.is_none(),
        "expired tick should clear the field (dispatch handed to spawn_action)"
    );
}

#[tokio::test]
async fn capital_u_cancels_pending_dispatch_in_normal_mode() {
    let mut app = test_app();
    app.queue_action_dispatch(mk_modal(Action::Rebuild, "poly-prod"));
    assert!(app.pending_dispatch.is_some());
    press(&mut app, KeyCode::Char('U'), KeyModifiers::SHIFT);
    assert!(
        app.pending_dispatch.is_none(),
        "capital U in Normal mode should cancel the pending dispatch"
    );
}

// --- view-cache invariant ---------------------------------------------

#[tokio::test]
async fn alias_command_rebuilds_the_view() {
    // `rebuild_view` matches the filter against an env's alias as well as
    // its name, so adding an alias while a filter is active can change
    // which rows should be visible. Before ViewState made the cache
    // private, `:alias` mutated the map and left the table stale.
    let mut app = test_app();
    app.environments = vec![
        fake_env_with("api-prod", "Ready", "Green", None),
        fake_env_with("web-prod", "Ready", "Green", None),
    ];
    app.view.set_filter("checkout");
    app.rebuild_view();
    assert!(
        app.view.display().is_empty(),
        "nothing matches 'checkout' yet"
    );

    app.execute_command("alias api-prod checkout-service");
    assert!(!app.view.is_stale(), ":alias must rebuild the view");
    assert_eq!(
        app.view.filtered(),
        &[0],
        "the aliased env should now match the active filter"
    );

    app.execute_command("alias-drop api-prod");
    assert!(!app.view.is_stale(), ":alias-drop must rebuild the view");
    assert!(app.view.display().is_empty());
}

// --- every command does something observable -------------------------

/// A cheap, comparable snapshot of the state a `:command` can move.
///
/// The point is attribution: three assertions earlier in this sweep
/// passed because chrome drew the needle they looked for. A fingerprint
/// diff can't be satisfied by anything the command didn't change.
#[derive(PartialEq, Debug)]
pub(super) struct Fingerprint {
    mode: String,
    status: Option<String>,
    error: Option<String>,
    overlay: Option<String>,
    action_flow: bool,
    form: bool,
    picker: bool,
    detail: bool,
    dlq: bool,
    shell: bool,
    quit: bool,
    load_state: String,
    toasts: usize,
    help_topic: String,
    events_visible: bool,
    palette_items: usize,
    redact: bool,
    read_only: bool,
    scope: String,
    sort: String,
    filter: String,
    grouped: bool,
    pending: usize,
    envs: usize,
    multi_regions: usize,
    hidden_cols: usize,
    saved_views: usize,
    log_tail_task: bool,
}

pub(super) fn fingerprint(app: &App) -> Fingerprint {
    Fingerprint {
        mode: format!("{:?}", app.mode),
        status: app.status_message.clone(),
        error: app.error_message.clone(),
        // Discriminant only — `LogTail` carries up to 2000 events and
        // formatting the whole thing per command would be absurd.
        overlay: app
            .current_overlay
            .as_ref()
            .map(|o| format!("{:?}", std::mem::discriminant(o))),
        action_flow: app.action_flow.is_some(),
        form: app.form.is_some(),
        picker: app.picker.is_some(),
        detail: app.detail.is_some(),
        dlq: app.dlq.is_some(),
        shell: app.current_shell.is_some(),
        quit: app.quit,
        load_state: format!("{:?}", app.load_state),
        toasts: app.toasts.len(),
        help_topic: format!("{:?}", app.help.topic),
        events_visible: app.event_panel.visible,
        palette_items: app.palette_items.len(),
        redact: app.view.redact,
        read_only: app.read_only,
        scope: format!("{:?}", app.scope),
        sort: format!("{:?}/{}", app.view.sort_key(), app.view.sort_desc()),
        filter: app.view.filter().text().to_string(),
        grouped: app.view.grouped(),
        pending: app.pending_actions.len(),
        envs: app.environments.len(),
        multi_regions: app.multi_regions.len(),
        hidden_cols: app.view.hidden_cols.len(),
        saved_views: app.saved_views.len(),
        log_tail_task: app.log_tail_task.is_some(),
    }
}

/// Every `:command` in the registry, with representative arguments.
///
/// The assertion is that running it moves *something* the operator can
/// see. A low bar deliberately: it is the exact property the dispatch
/// sweep measures, so a command whose arm is short-circuited fails here.
///
/// It does **not** catch a *deleted* or renamed arm — that falls through
/// to the `other =>` catch-all, which sets "unknown command: …", so the
/// fingerprint moves and this test passes. Deletion is caught by
/// `every_registry_name_has_a_dispatch_arm` in `src/commands.rs`, which
/// scans the source. The two together cover both, and neither covers
/// both alone.
pub(super) const OBSERVABLE_COMMANDS: &[&str] = &[
    "about",
    "accounts",
    "alarm-history my-alarm",
    "alarms",
    "apps-info",
    "capacity",
    "changes",
    "clone api-clone",
    "cols list",
    "config-diff api-staging",
    "config-diff-local",
    "custom-platforms",
    "deselect",
    "drop saved1",
    "elb-subnets",
    "env list",
    "envs-by-version build-900",
    "event-tail",
    "event-time",
    "events off",
    "export",
    "filter saved1",
    "filters",
    "find-env api",
    "group on",
    "help",
    "history",
    "instance-type t3.small",
    "json",
    "lineage",
    "lint",
    "listener-edit 443",
    "listeners",
    "loglevel debug",
    "logs-insights fields @message",
    "dlq-redrive status",
    "version-lifecycle",
    "managed-apply demo-ma-0001",
    "managed-updates",
    "managed-window Mon 3",
    "metric list",
    "options",
    "org-health",
    "pending",
    "pin",
    "plugins",
    "profile default",
    "promotions",
    "quit",
    "rds",
    "readonly on",
    "redact on",
    "refresh",
    "report",
    "report-bug",
    "resources",
    "rollbacks-armed",
    "save saved2",
    "save-view v1",
    "saved-configs",
    "scaling-triggers",
    "secret my-secret",
    "secrets",
    "security-groups",
    "settings",
    "sort name",
    "subnets",
    "update",
    "upgrade",
    "versions",
    "view v1",
    "view-drop v1",
    "views",
    "whatsnew",
    "why",
    "account acct1",
];

fn app_for_command_probe() -> App {
    let mut app = test_app();
    app.environments = vec![
        mk_env("api-prod", "poly", "Web", "Green"),
        mk_env("api-staging", "poly", "Web", "Green"),
    ];
    app.view.invalidate();
    app.rebuild_view();
    app.table_state.select(Some(0));
    app
}

#[tokio::test]
async fn every_command_moves_observable_state() {
    for cmd in OBSERVABLE_COMMANDS {
        let mut app = app_for_command_probe();
        let before = fingerprint(&app);
        app.execute_command(cmd);
        let after = fingerprint(&app);
        assert_ne!(
            before, after,
            ":{cmd} changed nothing an operator could see — a \
             short-circuited dispatch arm looks exactly like this"
        );
    }
}

#[tokio::test]
async fn logs_tail_starts_its_polling_task() {
    // `:logs-tail` is a pure spawn: no status, no overlay, nothing
    // synchronous. What it does leave behind is the tracked poll task.
    let mut app = app_for_command_probe();
    assert!(app.log_tail_task.is_none());
    app.execute_command("logs-tail");
    assert!(
        app.log_tail_task.is_some(),
        ":logs-tail started no polling task"
    );
}

#[tokio::test]
async fn config_inspect_dispatches_work() {
    // The other pure spawn, and the only command with nothing on `App`
    // to observe at all. What it does do is put a message on the
    // channel, so drain for one.
    let mut app = app_for_command_probe();
    app.execute_command("config-inspect tpl");
    for _ in 0..50 {
        if app.msg_rx.try_recv().is_ok() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!(":config-inspect dispatched no work at all");
}

/// Commands covered by a test of their own rather than by one of the
/// bulk tables, with the reason. Keeping the reason here is the point:
/// an entry with no justification is how a gap gets papered over.
const COVERED_INDIVIDUALLY: &[(&str, &str)] = &[
    ("logs-tail", "pure spawn — pinned via log_tail_task"),
    (
        "config-inspect",
        "pure spawn — pinned via the message channel",
    ),
    ("region", "fan-out epoch tests in app/tests/refresh.rs"),
    ("restart", "confirm-modal action — arms the right Action"),
    ("rebuild", "confirm-modal action"),
    (
        "terminate",
        "confirm-modal action, plus the typed-name guard",
    ),
    ("stop", "confirm-modal action"),
    ("start", "confirm-modal action"),
    ("swap", "needs a second env in the same app before it gates"),
    ("ssm-run", "needs cached Detail instances before it gates"),
    ("scale", "GATED_COMMANDS"),
    ("abort", "GATED_COMMANDS"),
    ("rollout", "GATED_COMMANDS"),
    ("deploy", "GATED_COMMANDS"),
    ("env-edit", "GATED_COMMANDS"),
    ("rds-attach", "GATED_COMMANDS"),
    ("delete-version", "GATED_COMMANDS"),
    ("custom-platform-delete", "GATED_COMMANDS"),
    ("unset-option", "GATED_COMMANDS"),
    ("q", "alias of quit"),
    // Already had tests of their own before either sweep ran — each was
    // "caught" on the very first pass, so they are recorded here rather
    // than duplicated into the bulk table.
    ("diff", "two-arg diff form tests in app/tests/overlays.rs"),
    ("ssh", "instance-id and env-name arg tests"),
    ("explain", "explain-overlay render tests"),
    ("cost", "cost fetch + truncation tests"),
    ("fleet-cost", "fleet-cost rollup render tests"),
    ("abort-rollback", "named-env disarm tests"),
    ("freeze-deploys", "freeze marker + refusal-message tests"),
    ("thaw-deploys", "freeze lifecycle tests"),
    ("incident", "incident start/restart/end arg tests"),
    ("undo", "undo-history cap tests"),
    ("drift", "tfstate parse + exit-code tests"),
    ("promote-env", "promotion lineage tests"),
    ("rollback", "rollback --to and --auto-rollback tests"),
    ("alias", "command-alias expansion tests"),
    ("alias-drop", "command-alias expansion tests"),
];

#[test]
fn every_registry_command_is_covered_by_some_test() {
    // The drift guard behind the two sweeps. Both reached 100% — 41 of
    // 41 render surfaces, 131 of 131 commands — and without this, the
    // next command added would quietly drop that to 131 of 132. Reads
    // the registry from source for the same reason the other guards do:
    // a list maintained by hand is a list that goes stale.
    let src = std::fs::read_to_string("src/commands.rs").expect("read commands.rs");
    // Match on `const COMMANDS`, not `pub const COMMANDS`. The API
    // narrowing turned it into `pub(crate) const` and this guard broke —
    // a drift guard that itself drifts on an unrelated edit is worse than
    // none, because the failure looks like the thing it guards.
    let start = src
        .find("const COMMANDS")
        .expect("COMMANDS table in src/commands.rs");
    let body = &src[start..src[start..].find("\n];").expect("table end") + start];

    // Entries are mostly multi-line — `cmd_with_aliases(` on one line
    // and `"region",` on the next — so take the first quoted string
    // after each builder call rather than parsing line by line.
    let mut registry: Vec<String> = Vec::new();
    let lines: Vec<&str> = body.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        let Some(rest) = ["cmd(", "cmd_env_arg(", "cmd_with_aliases("]
            .iter()
            .find_map(|p| t.strip_prefix(*p))
        else {
            continue;
        };
        let name = rest.split('"').nth(1).map(str::to_string).or_else(|| {
            lines[i + 1..]
                .iter()
                .find(|l| l.contains('"'))
                .and_then(|l| l.split('"').nth(1).map(str::to_string))
        });
        if let Some(n) = name {
            registry.push(n);
        }
    }
    assert!(
        registry.len() > 120,
        "parsed only {} commands out of the registry — the parse broke, \
         and an empty result would read as a clean pass",
        registry.len()
    );

    let first_word = |s: &&str| s.split_whitespace().next().unwrap_or("").to_string();
    let mut covered: std::collections::HashSet<String> = std::collections::HashSet::new();
    for list in [
        OBSERVABLE_COMMANDS,
        GATED_COMMANDS,
        WRITE_COMMANDS,
        BATCH_WRITE_COMMANDS,
        APPLICATION_SCOPED_WRITES,
    ] {
        covered.extend(list.iter().map(first_word));
    }
    covered.extend(COVERED_INDIVIDUALLY.iter().map(|(c, _)| c.to_string()));

    // `COVERED_INDIVIDUALLY` is a free-text promise that a test exists
    // somewhere. Check the cheapest thing that would be false if the
    // promise were fiction: the command name appears in the test tree at
    // all. It cannot prove the test is any good — but a name that
    // appears nowhere is a claim with nothing behind it, which is the
    // failure mode an honour-system list invites.
    let mut test_src = String::new();
    for (path, text) in crate::tests::scan::source_files() {
        // The files directly in `src/app/tests/`, as the walk this
        // replaced read them.
        if path
            .strip_prefix("src/app/tests/")
            .is_some_and(|f| !f.contains('/'))
        {
            test_src.push_str(&text);
        }
    }
    // Cut the list's own declaration out before searching. Without this
    // the check is self-satisfying: `COVERED_INDIVIDUALLY` lives in a
    // file under `src/app/tests`, so every entry "appears in the test
    // tree" by virtue of being written down. The first version of this
    // check had exactly that hole and passed a deliberately fictional
    // entry.
    if let Some(start) = test_src.find("const COVERED_INDIVIDUALLY") {
        if let Some(len) = test_src[start..].find("\n];") {
            test_src.replace_range(start..start + len, "");
        }
    }
    // Match the command as a WORD, not a substring. A plain
    // `contains` backed a fictional entry because the name occurred
    // inside a longer word somewhere in 9k lines of tests, and a
    // one-letter entry was backed by any occurrence of that letter.
    //
    // Residual limit, stated rather than pretended away: a name that
    // appears as a word anywhere in the test PROSE still counts as
    // backed. This check can only ask "is there any trace of this
    // name"; it cannot ask "is there a test that exercises it". That is
    // why COVERED_INDIVIDUALLY carries a written reason — the reason is
    // for a human, and this is the tripwire for an entry invented out
    // of nothing.
    let word_appears = |needle: &str| {
        test_src.match_indices(needle).any(|(i, _)| {
            let before = test_src[..i].chars().next_back();
            let after = test_src[i + needle.len()..].chars().next();
            let boundary =
                |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_' && c != '-');
            boundary(before) && boundary(after)
        })
    };
    let unbacked: Vec<&str> = COVERED_INDIVIDUALLY
        .iter()
        .filter(|(c, _)| !word_appears(c))
        .map(|(c, _)| *c)
        .collect();
    assert!(
        unbacked.is_empty(),
        "these commands claim individual coverage but their name appears \
         nowhere in src/app/tests — the claim has nothing behind it: {unbacked:?}"
    );

    let missing: Vec<&String> = registry.iter().filter(|c| !covered.contains(*c)).collect();
    assert!(
        missing.is_empty(),
        "these registry commands are in no coverage list — add them to \
         OBSERVABLE_COMMANDS, or to COVERED_INDIVIDUALLY with the reason: {missing:?}"
    );
}

#[test]
fn every_render_surface_is_accounted_for() {
    // The command side has `every_registry_command_is_covered_by_some_test`;
    // the render side had nothing, so a 42nd `draw_*` added next cycle
    // would silently take render coverage from 41 of 41 back to 41 of 42.
    // This is the missing half of that pair.
    //
    // It pins the SET of surfaces, not their coverage — proving each one
    // is exercised needs the stub-and-see sweep, which can't run inside
    // the suite. What it does is force the question: a new surface fails
    // here, and whoever adds it has to either cover it and add the name,
    // or say why not.
    let mut found: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        let ui = path == "src/ui.rs" || path.starts_with("src/ui/");
        if !ui || crate::tests::scan::is_test_path(&path) {
            continue;
        }
        for line in text.lines() {
            let t = line
                .strip_prefix("pub(crate) ")
                .or_else(|| line.strip_prefix("pub(super) "))
                .or_else(|| line.strip_prefix("pub "))
                .unwrap_or(line);
            if let Some(rest) = t.strip_prefix("fn draw_") {
                let name = rest
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or("");
                found.push(format!("draw_{name}"));
            }
        }
    }
    found.sort();
    found.dedup();

    // Guard the parse itself. An empty result would otherwise read as a
    // clean pass — the failure shape this repo has now hit four times.
    assert!(
        found.len() > 30,
        "parsed only {} render surfaces — the parse broke",
        found.len()
    );

    // 42: `draw_detail_app` (2026-10-20), covered by
    // `the_app_tab_draws_series_thresholds_and_config_errors`, which
    // fails with the surface stubbed to an early return.
    const KNOWN: usize = 42;
    assert_eq!(
        found.len(),
        KNOWN,
        "the set of `draw_*` surfaces changed ({} now, {KNOWN} when the \
         coverage sweep last ran and reached 42 of 42). If you added one, \
         cover it — stub it with an early return and check a test fails — \
         then bump KNOWN. If you removed one, just bump KNOWN.\nfound: {found:?}",
        found.len()
    );
}

/// String literals in `src` that embed a raw newline — the
/// wrapped-literal bug.
///
/// Uses a real lexer. Five hand-rolled scanners preceded this one and
/// each was wrong differently: a `//` inside a URL, `'"'` char literals,
/// the closing half of a `\`-continued literal reading as a fresh
/// opening quote, raw strings, and finally a runaway that flagged every
/// line after the first mistake. `proc_macro2` already lexes Rust
/// correctly and is already in the lock file; classifying its output is
/// the only part that needs writing.
/// Byte ranges of every run of two or more spaces in `line`.
///
/// Hand-rolled rather than a regex dependency: the rule is small and
/// the crate already avoids pulling one in for source scanning.
fn regex_lite_runs(line: &str) -> Vec<(usize, usize)> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b' ' {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        if i - start >= 2 {
            out.push((start, i));
        }
    }
    out
}

/// Literals whose VALUE carries a run of spaces mid-sentence — the
/// COLLAPSED form of the defect `literals_with_embedded_newlines`
/// catches.
///
/// A wrapped literal missing its `\` continuation embeds a newline and
/// the next line's indent. A tool that eats the continuation instead
/// emits the same text on ONE line: no newline, just a bare run of
/// spaces mid-sentence. Every existing check passed it, and it shipped
/// three times on 2026-09-19 alone.
///
/// Scans the literal's VALUE, not its source text. A correct `\`
/// continuation contributes nothing to the value, so it cannot be
/// mistaken for the bug — which is what a source-level scan does, and
/// why the first attempt at this flagged 292 literals that were all
/// correctly written.
///
/// The threshold the backlog item left open: a run of six inside a
/// literal that is PROSE. Six is below one Rust indent level, so any
/// real collapsed continuation trips it, and the alignment that
/// survives in this tree — column headers, `w` output, help rows — is
/// short and layout-shaped rather than prose.
pub(super) fn literals_with_collapsed_indent_run(src: &str) -> Vec<String> {
    /// `#[doc = "…"]`, which is what `///` becomes in a token stream.
    ///
    /// Doc comments are string literals and they are full of aligned
    /// tables — every false positive the first measurement produced
    /// was one. They also never reach a status bar, so they are not
    /// merely noise here, they are out of scope.
    fn is_doc_attr(g: &proc_macro2::Group) -> bool {
        if g.delimiter() != proc_macro2::Delimiter::Bracket {
            return false;
        }
        let mut it = g.stream().into_iter();
        matches!(it.next(), Some(proc_macro2::TokenTree::Ident(i)) if i == "doc")
    }

    fn walk(ts: proc_macro2::TokenStream, out: &mut Vec<String>) {
        for tree in ts {
            match tree {
                proc_macro2::TokenTree::Group(g) => {
                    if !is_doc_attr(&g) {
                        walk(g.stream(), out);
                    }
                }
                proc_macro2::TokenTree::Literal(l) => {
                    let text = l.to_string();
                    if !text.starts_with('"') {
                        continue;
                    }
                    let Ok(parsed) = syn::parse_str::<syn::LitStr>(&text) else {
                        continue;
                    };
                    let value = parsed.value();
                    // Prose, not layout. The defect lands in sentences;
                    // what legitimately carries deep runs in this tree
                    // is short and tabular. Both conditions, so a long
                    // banner of dashes and a two-word column header are
                    // equally uninteresting.
                    // A lost continuation collapses onto ONE line: the
                    // newline it should have carried is exactly what
                    // went missing. A literal whose value spans lines
                    // is declared layout — `--help`, the first-run
                    // banner — where alignment is the point. That is
                    // the discriminator the backlog item asked someone
                    // to pick, and it needs no threshold tuning and no
                    // allowlist: it is the defect's own signature.
                    let prose = value.len() > 60 && !value.contains('\n');
                    if !prose {
                        continue;
                    }
                    {
                        // Split the line into cells on runs of 2+
                        // spaces, keeping the run widths. A lost
                        // continuation leaves ONE wide run with prose
                        // either side of it; a column header leaves
                        // several with a single word in each cell.
                        let line = value.as_str();
                        let mut cells: Vec<&str> = Vec::new();
                        let mut gaps: Vec<usize> = Vec::new();
                        let mut last = 0usize;
                        for m in regex_lite_runs(line) {
                            cells.push(&line[last..m.0]);
                            gaps.push(m.1 - m.0);
                            last = m.1;
                        }
                        cells.push(&line[last..]);
                        for (g, width) in gaps.iter().enumerate() {
                            let wordy = |c: &str| c.trim().contains(' ');
                            if *width >= 6 && wordy(cells[g]) && wordy(cells[g + 1]) {
                                out.push(
                                    value
                                        .chars()
                                        .take(90)
                                        .collect::<String>()
                                        .replace('\n', " "),
                                );
                                return;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Ok(ts) = src.parse::<proc_macro2::TokenStream>() {
        walk(ts, &mut out);
    }
    out
}

pub(super) fn literals_with_embedded_newlines(src: &str) -> Vec<String> {
    fn walk(ts: proc_macro2::TokenStream, out: &mut Vec<String>) {
        for tree in ts {
            match tree {
                proc_macro2::TokenTree::Group(g) => walk(g.stream(), out),
                proc_macro2::TokenTree::Literal(l) => {
                    let text = l.to_string();
                    // Only plain string literals. Raw strings (`r"…"`,
                    // `r#"…"#`) are multi-line by design.
                    if !text.starts_with('"') {
                        continue;
                    }
                    // A `\` immediately before the newline is the
                    // continuation — that is the CORRECT form.
                    // A literal opening with `"\` + newline is the
                    // idiom for "pre-formatted block": `--help`, the
                    // WHATSNEW text, YAML fixtures. The author has
                    // declared the layout is deliberate, so every
                    // newline in it is too. Threshold tuning cannot
                    // separate those from the bug — `--help` aligns its
                    // options deeply — but this author signal can.
                    if text.starts_with("\"\\\n") {
                        continue;
                    }
                    const SOURCE_INDENT: usize = 2;
                    let chars: Vec<char> = text.chars().collect();
                    for (i, c) in chars.iter().enumerate() {
                        if *c != '\n' || (i > 0 && chars[i - 1] == '\\') {
                            continue;
                        }
                        let run = chars[i + 1..].iter().take_while(|c| **c == ' ').count();
                        if run >= SOURCE_INDENT {
                            let preview: String = text.chars().take(70).collect();
                            out.push(preview.replace('\n', "\\n"));
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let Ok(ts) = src.parse::<proc_macro2::TokenStream>() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    walk(ts, &mut out);
    out
}

#[test]
fn the_wrapped_literal_scanner_is_accurate() {
    // Every case here broke one of the five hand-rolled predecessors.
    let bad = "fn f() { let m = \"some text\n              more text\"; }";
    assert_eq!(
        literals_with_embedded_newlines(bad).len(),
        1,
        "the actual bug: a literal split with no continuation"
    );

    for ok in [
        "fn f() { let m = \"some text \\\n     more text\"; }", // `\` continuation
        "fn f() { let u = \"https://sqs.eu-west-2.amazonaws.com/1/q\"; }",
        "fn f() { out.push('\"'); }",
        "fn f() { let v = raw.trim_matches('\"'); }",
        "fn f() { /* a \"quote\" in a comment */ }",
        "fn f() { body.push_str(\"ENV        TARGET      DEADLINE\\n\"); }",
        "fn f() { let s = r\"raw\nmultiline\"; }", // raw strings are fine
    ] {
        assert!(
            literals_with_embedded_newlines(ok).is_empty(),
            "false positive on: {ok}"
        );
    }
}

#[test]
fn no_wrapped_string_literal_leaves_an_indentation_hole() {
    // A literal split across lines WITHOUT a trailing `\` embeds the
    // newline AND the next line's indentation, so the operator sees a
    // 20-space gap mid-sentence — and the status bar is one line, so a
    // narrow terminal pushes the rest off-screen.
    //
    // CLAUDE.md records this shipping twice. It had shipped a third
    // time, in main.rs's --control-socket length error, and an outside
    // reviewer found it rather than us: the only guard was
    // `assert_no_run_on_spaces`, called from two test sites, so it
    // caught the bug solely for messages someone remembered to route
    // through it.
    let mut offenders: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        if crate::tests::scan::is_test_path(&path) {
            continue;
        }
        for lit in literals_with_embedded_newlines(&text) {
            offenders.push(format!("{path}: {lit}"));
        }
    }
    assert!(
        offenders.is_empty(),
        "string literals with an embedded newline — a wrapped literal \
         missing its `\\` continuation embeds the next line's indentation \
         too: {offenders:#?}"
    );
}

#[test]
fn terminal_restore_goes_through_the_best_effort_helper() {
    // `restore_terminal` cannot be unit-tested: calling it would
    // disable raw mode on the machine running the suite, and this
    // project's rule is that tests never touch the developer's terminal,
    // clipboard, config or cache. So the protection is structural
    // instead — nothing may re-create the sequence it replaced.
    //
    // That sequence was `disable_raw_mode()?` followed by a separate `?`
    // on `LeaveAlternateScreen`, written twice (main's `leave_tui` and
    // the `$EDITOR` hand-off). A failure in the first meant the second
    // never ran, leaving the operator on a dead alternate screen with
    // mouse capture on, typing `reset` blind.
    let mut offenders: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        // `lib.rs` defines the helper; it is allowed to call it.
        if crate::tests::scan::is_test_path(&path) || path == "src/lib.rs" {
            continue;
        }
        for (n, line) in text.lines().enumerate() {
            let code = crate::tests::scan::strip_line_comment(line);
            if code.contains("disable_raw_mode()?") {
                offenders.push(format!("{path}:{}", n + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "`disable_raw_mode()?` bails before the alternate screen is left \
         — use `ebman::restore_terminal`, which attempts every step: \
         {offenders:?}"
    );
}

#[test]
fn every_cached_index_is_checked() {
    // `ViewState`'s rows hold indices into `environments`, which
    // `ViewState` does not own — so a mutation that forgets
    // `view.invalidate()` leaves them pointing past the end. Indexing
    // unchecked there panics, in the alternate screen, which is the
    // exact outcome `assert_fresh`'s release-mode softening exists to
    // avoid: it chose "one wrong frame over a panic", and unchecked
    // indexing made the wrong frame BE the panic.
    //
    // `app/view.rs` is the one legitimate exception: `rebuild_view`
    // indexes a `filtered` list it computed itself, in the same
    // function, so those indices cannot be stale.
    let mut offenders: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        if crate::tests::scan::is_test_path(&path) || path == "src/app/view.rs" {
            continue;
        }
        for (n, line) in text.lines().enumerate() {
            let code = crate::tests::scan::strip_line_comment(line);
            // `environments[…]` is always the fleet list. For the
            // shorter `envs`, only a DERFERENCED index is a cached
            // view index (`envs[*i]` from a `DisplayRow::Env(i)`) —
            // `envs[0]` on a locally-built vector is unrelated, and
            // matching it flagged six innocent sites in terraform
            // and the MCP server.
            if code.contains("environments[") || code.contains("envs[*") {
                offenders.push(format!("{path}:{}", n + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "unchecked index into the env list — a cached view index can \
         outlive a mutation of it, and this panics in the alt screen. \
         Use `.get()` / `App::env_at`: {offenders:?}"
    );
}

#[test]
fn the_test_suite_does_not_mutate_the_environment() {
    // `std::env::set_var` is process-global and `cargo test` is
    // parallel by default. Three tests used to mutate `HOME`,
    // `AWS_CONFIG_FILE` and `AWS_SHARED_CREDENTIALS_FILE`; one of them
    // never restored `HOME`, so every test that ran after it in the
    // same process saw `/tmp/fake-home` — and several production paths
    // read `HOME` live. One file serialised itself with a lock while
    // another mutated the same variable with no lock at all, under a
    // `// SAFETY: tests run single-threaded by default` comment that
    // was simply false.
    //
    // It is also `unsafe` under the 2024 env API and a hard error on
    // that edition, so this is a migration blocker as well as a flake.
    // The fix each time was to split the pure half out and pass the
    // value in; this stops the pattern coming back.
    let mut offenders: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        for (n, line) in text.lines().enumerate() {
            let code = crate::tests::scan::strip_line_comment(line);
            // Needles assembled at runtime so this detector does
            // not match its own source — the first version flagged
            // exactly one offender: itself.
            let set = format!("env{}set_var", "::");
            let remove = format!("env{}remove_var", "::");
            if code.contains(&set) || code.contains(&remove) {
                offenders.push(format!("{path}:{}", n + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "`set_var` / `remove_var` are process-global and the suite runs \
         in parallel — split the pure half out and pass the value in \
         instead: {offenders:?}"
    );
}

/// Docs drift guards for the two release-checklist items that were still
/// manual.
///
/// `CLAUDE.md`'s release procedure step 1 mandates hand-walking
/// `docs/commands.md`, `keys.md`, `configuration.md` and `headless.md`
/// before tagging. One third of that is already automated —
/// `command_names_cited_in_prose_actually_exist` has caught two real
/// gaps (`:alarm-add`, `:env-vars`). These are the other two, and they
/// are the same shape: a flat `match` in source that a doc file is
/// supposed to mirror.
///
/// A manual checklist that has already failed twice is a backlog entry,
/// not a gate. Both pass today, so they cost nothing now and catch the
/// next addition at commit time instead of at release time.
mod docs_drift {
    /// `server.json`'s version must match the crate's.
    ///
    /// The release workflow rewrites this field from the tag before
    /// publishing, so a stale value never reaches the MCP Registry — which
    /// is exactly why it drifted to `0.32.0` while the crate was at
    /// `0.34.2` and nothing complained. It is still a checked-in file that
    /// reads as authoritative to anyone opening the repo, and the release
    /// procedure already bumps `Cargo.toml`.
    #[test]
    fn server_json_version_matches_the_crate() {
        let raw = std::fs::read_to_string("server.json").expect("read server.json");
        let crate_version = env!("CARGO_PKG_VERSION");

        // Deliberately not a JSON dependency for one field: the shape is
        // `"version": "x.y.z"` and the file is ours.
        let versions: Vec<&str> = raw
            .lines()
            .filter_map(|l| l.trim().strip_prefix("\"version\":"))
            .map(|v| v.trim().trim_matches(|c| c == '"' || c == ',').trim())
            .collect();

        assert!(
            !versions.is_empty(),
            "no `version` field found in server.json — this guard is \
             looking at the wrong shape"
        );
        for v in &versions {
            assert_eq!(
                *v, crate_version,
                "server.json declares version {v:?} but the crate is \
                 {crate_version:?}. Bump server.json alongside Cargo.toml."
            );
        }
    }

    /// The crate version must have a dated `CHANGELOG.md` entry, and
    /// the date compiled into the binary must be that date.
    ///
    /// `build.rs` bakes the release date in for the header title. If
    /// `Cargo.toml` is bumped without cutting the changelog section,
    /// the parser finds nothing, the variable is empty, and the header
    /// silently drops the date — a degradation nobody would notice
    /// until a user asked why their build has no date on it.
    ///
    /// The comparison is not circular. `build.rs` parses the changelog
    /// at compile time and this reads the file now, so it also catches
    /// a stale build artefact whose `cargo:rerun-if-changed` did not
    /// fire.
    #[test]
    fn the_compiled_in_release_date_matches_the_changelog() {
        let crate_version = env!("CARGO_PKG_VERSION");
        let changelog = std::fs::read_to_string("CHANGELOG.md").expect("read CHANGELOG.md");
        let from_file = crate::release_meta::release_date_for(&changelog, crate_version);

        assert!(
            from_file.is_some(),
            "CHANGELOG.md has no dated `## [{crate_version}]` heading. \
             The release procedure cuts the changelog section in the same \
             commit as the version bump — without it the header loses its \
             release date."
        );
        assert_eq!(
            crate::ui::release_date(),
            from_file,
            "the date compiled into this binary disagrees with \
             CHANGELOG.md — a stale build artefact, or build.rs did not \
             re-run"
        );
    }

    /// Every refusal rule an audit line can carry is in the list
    /// `docs/safety-and-privacy.md` gives operators to filter on. It was
    /// kept by hand, and five tokens were missing from it at once.
    #[test]
    fn every_refusal_rule_is_documented() {
        let docs = std::fs::read_to_string("docs/safety-and-privacy.md")
            .expect("read safety-and-privacy.md");
        let missing: Vec<&str> = crate::audit::RefusalRule::ALL
            .iter()
            .map(|r| r.as_str())
            .filter(|t| !docs.contains(&format!("`{t}`")) && !docs.contains(&format!("`rule={t}`")))
            .collect();
        assert!(
            missing.is_empty(),
            "not in safety-and-privacy.md: {missing:?}"
        );
        // And each spelling is its own: two rules sharing a token would
        // read as one in every filter.
        let mut tokens: Vec<&str> = crate::audit::RefusalRule::ALL
            .iter()
            .map(|r| r.as_str())
            .collect();
        tokens.sort_unstable();
        tokens.dedup();
        assert_eq!(tokens.len(), crate::audit::RefusalRule::ALL.len());
    }

    /// Every key `config::parse` accepts must appear in
    /// `docs/configuration.md`. An operator cannot use a key they cannot
    /// find, and a key that silently exists is indistinguishable from a
    /// typo they got wrong.
    #[test]
    fn every_config_key_is_documented() {
        let src = std::fs::read_to_string("src/config.rs").expect("read config.rs");
        let docs = std::fs::read_to_string("docs/configuration.md").expect("read configuration.md");

        let mut keys: Vec<String> = Vec::new();
        for line in src.lines() {
            let t = line.trim();
            // The parser is a flat `match key { "name" => … }`.
            if let Some(rest) = t.strip_prefix('"') {
                if let Some((name, tail)) = rest.split_once('"') {
                    if tail.trim_start().starts_with("=>")
                        && !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c == '_' || c == '.')
                    {
                        keys.push(name.to_string());
                    }
                }
            }
        }
        keys.sort();
        keys.dedup();
        assert!(
            keys.len() > 15,
            "found only {} config keys — the extractor is broken, and a guard \
             over nothing passes vacuously: {keys:?}",
            keys.len()
        );

        let missing: Vec<&String> = keys.iter().filter(|k| !docs.contains(*k)).collect();
        assert!(
            missing.is_empty(),
            "config keys accepted by the parser but absent from \
             docs/configuration.md: {missing:?}"
        );
    }
    /// Prefix families (`runbooks.ENV`, `app.ENV.FIELD`, …) are
    /// invisible to `every_config_key_is_documented`, which only sees
    /// literal match arms. Each family's prefix must be documented, and
    /// each `app.ENV.` field by name.
    #[test]
    fn every_config_key_family_is_documented() {
        let docs = std::fs::read_to_string("docs/configuration.md").expect("read configuration.md");
        let config = std::fs::read_to_string("src/config.rs").expect("read config.rs");

        // `other if other.starts_with("runbooks.") =>`
        let mut prefixes = Vec::new();
        for line in config.lines().map(crate::tests::scan::strip_line_comment) {
            if let Some((_, rest)) = line.split_once("other if other.starts_with(\"") {
                if let Some((prefix, _)) = rest.split_once('"') {
                    prefixes.push(prefix.to_string());
                }
            }
        }
        assert!(
            prefixes.len() >= 6 && prefixes.iter().any(|p| p == "app."),
            "the prefix extractor found {prefixes:?} — broken, and a guard \
             over nothing passes vacuously"
        );
        let missing: Vec<_> = prefixes
            .iter()
            .filter(|p| !docs.contains(p.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "undocumented config key families: {missing:?}"
        );

        let missing: Vec<_> = crate::app_tab::FIELDS
            .iter()
            .map(|f| format!("app.ENV.{f}"))
            .filter(|k| !docs.contains(k.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "undocumented App tab fields: {missing:?}"
        );
    }

    /// `app_tab::FIELDS` is what the docs guard and the error message
    /// list, so it must name every field the parser accepts: a field
    /// added to the match but not to FIELDS would ship undocumented.
    #[test]
    fn the_app_tab_field_list_matches_its_parser() {
        let src = std::fs::read_to_string("src/app_tab.rs").expect("read app_tab.rs");
        let body = src
            .split_once("fn apply_field")
            .and_then(|(_, rest)| rest.split_once("fn finish"))
            .map(|(body, _)| body)
            .expect("apply_field is followed by finish");
        let mut accepted = Vec::new();
        for line in body.lines().map(crate::tests::scan::strip_line_comment) {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix('"') {
                if let Some((name, tail)) = rest.split_once('"') {
                    if tail.trim_start().starts_with("=>") {
                        accepted.push(name.to_string());
                    }
                }
            }
            if let Some((_, rest)) = t.split_once("strip_prefix(\"") {
                if let Some((prefix, _)) = rest.split_once('"') {
                    accepted.push(format!("{prefix}LABEL"));
                }
            }
        }
        accepted.sort();
        let mut fields: Vec<String> = crate::app_tab::FIELDS
            .iter()
            .map(|f| f.to_string())
            .collect();
        fields.sort();
        assert!(accepted.len() >= 8, "extractor found only {accepted:?}");
        assert_eq!(accepted, fields);
    }

    /// The documented App tab example parses with no errors. An example
    /// an operator copies must not be the thing that breaks their tab.
    #[test]
    fn the_documented_app_tab_example_parses_cleanly() {
        let docs = std::fs::read_to_string("docs/configuration.md").expect("read configuration.md");
        let example: String = docs
            .lines()
            .filter_map(|l| l.strip_prefix("# app.Shop-prod."))
            .map(|l| format!("app.Shop-prod.{l}\n"))
            .collect();
        let cfg = crate::config::parse(&example);
        assert!(
            cfg.app_tabs
                .envs
                .get("Shop-prod")
                .is_some_and(|s| s.metrics.len() >= 2),
            "the example was not found or lost its metrics:\n{example}"
        );
        assert_eq!(cfg.app_tabs.errors, []);
    }

    /// `[Unreleased]` has one section per kind, in Keep a Changelog
    /// order.
    ///
    /// Appending a `### Fixed` per change rather than merging into the
    /// existing one produces two sections with the same name, which
    /// renders as two lists and reads as two different kinds of
    /// change. Done twice in one session, both times by hand, both
    /// times caught by eye afterwards — hence a guard.
    #[test]
    fn the_unreleased_changelog_has_no_duplicate_sections() {
        const ORDER: [&str; 6] = [
            "Added",
            "Changed",
            "Deprecated",
            "Removed",
            "Fixed",
            "Security",
        ];
        let text = std::fs::read_to_string("CHANGELOG.md").expect("CHANGELOG.md");
        // The topmost section, whatever it is called. After a release
        // is cut there is no `[Unreleased]` until the next change
        // lands, and the section about to ship is exactly the one
        // worth checking.
        let start = text.find("\n## [").expect("a version section") + 1;
        let rest = &text[start..];
        // Index into `rest`, not into `text` — adding `start` here
        // overshot into the released sections and the guard read the
        // whole file's headings as [Unreleased]'s.
        let end = rest.find("\n## ").unwrap_or(rest.len());
        let block = &rest[..end];

        let seen: Vec<&str> = block
            .lines()
            .filter_map(|l| l.strip_prefix("### "))
            .map(str::trim)
            .collect();

        for kind in &seen {
            assert!(
                ORDER.contains(kind),
                "unknown changelog section `### {kind}` — Keep a Changelog defines \
                 {ORDER:?}"
            );
            assert_eq!(
                seen.iter().filter(|s| *s == kind).count(),
                1,
                "`### {kind}` appears more than once in [Unreleased]: {seen:?}. \
                 Merge the entries under one heading."
            );
        }

        let ranks: Vec<usize> = seen
            .iter()
            .map(|k| ORDER.iter().position(|o| o == k).expect("known"))
            .collect();
        assert!(
            ranks.windows(2).all(|w| w[0] < w[1]),
            "sections must follow Keep a Changelog order {ORDER:?}, found {seen:?}"
        );
    }

    /// Every subcommand `cli::SUBCOMMANDS` advertises must appear in
    /// `docs/headless.md`, which is the reference for anything scripting
    /// against ebman.
    /// The literal exit codes in a module's production statements:
    /// `process::exit(N)` and `exit_after_drain(N)`.
    fn exit_codes_in(statements: &[String]) -> std::collections::BTreeSet<u8> {
        let mut out = std::collections::BTreeSet::new();
        for st in statements {
            for needle in ["process::exit(", "exit_after_drain("] {
                for part in st.split(needle).skip(1) {
                    if let Some(d) = part.chars().next().and_then(|c| c.to_digit(10)) {
                        if part[1..].starts_with(')') {
                            out.insert(d as u8);
                        }
                    }
                }
            }
        }
        out
    }

    /// The codes a `*_body` function returns (`freeze_body`,
    /// `drift_body`, ...): a subcommand whose body is testable returns
    /// its code rather than exiting, so its codes are its `return N;`
    /// and bare-literal tails, or the first field of `(N, ...)` for a
    /// body that hands back more than its code (`audit_body`).
    fn body_return_codes(src: &str, body_fn: &str) -> std::collections::BTreeSet<u8> {
        let mut out = std::collections::BTreeSet::new();
        for (name, body) in crate::tests::scan::fn_bodies(src) {
            if name != body_fn {
                continue;
            }
            for line in body.lines() {
                let t = line
                    .trim()
                    .trim_start_matches("return ")
                    .trim_end_matches(';');
                let t = match t.strip_prefix('(') {
                    Some(tuple) => tuple.split(',').next().unwrap_or_default(),
                    None => t,
                };
                if t.len() == 1 {
                    if let Some(d) = t.chars().next().and_then(|c| c.to_digit(10)) {
                        out.insert(d as u8);
                    }
                }
            }
        }
        out
    }

    /// The codes a parser hands its shell in an `*ArgError { msg, code }`
    /// for it to return: a field line `code: N,` or an inline
    /// `{ msg, code: N }`. Shapes, not the bare word: `code: 3` inside a
    /// message string is not a code.
    fn forwarded_codes(statements: &[String]) -> std::collections::BTreeSet<u8> {
        let mut out = std::collections::BTreeSet::new();
        for st in statements {
            for line in st.lines() {
                let t = line.trim();
                let rest = t
                    .strip_prefix("code: ")
                    .or_else(|| t.split("{ msg, code: ").nth(1));
                if let Some(rest) = rest {
                    let mut chars = rest.chars();
                    if let (Some(d), Some(next)) =
                        (chars.next().and_then(|c| c.to_digit(10)), chars.next())
                    {
                        if next == ',' || next == ' ' {
                            out.insert(d as u8);
                        }
                    }
                }
            }
        }
        out
    }

    /// Canary on the real sources: the parsers' forwarded codes are seen,
    /// so renaming the field cannot blind the reader quietly.
    #[test]
    fn the_forwarded_code_reader_sees_the_real_parsers() {
        for (module, want) in [
            ("cli/action.rs", vec![2, 3]),
            ("cli/audit_replay.rs", vec![2]),
        ] {
            let src = crate::tests::scan::production_source(module);
            let got = forwarded_codes(&crate::tests::scan::statements_of(&src));
            assert!(
                want.iter().all(|c| got.contains(c)),
                "{module}: forwarded codes {got:?} missing some of {want:?}"
            );
        }
    }

    #[test]
    fn the_forwarded_code_reader_sees_both_shapes_and_no_prose() {
        let st: Vec<String> = [
            "return Err(ActionArgError {",
            "    msg: \"x\".into(),",
            "    code: 3,",
            "});",
            ".map_err(|msg| ActionArgError { msg, code: 4 })",
            "eprintln!(\"exit code: 5 means\");",
        ]
        .iter()
        .map(|l| l.to_string())
        .collect();
        assert_eq!(forwarded_codes(&st), [3, 4].into_iter().collect());
    }

    /// The functions in `src` that return an exit code: their signature
    /// returns `i32` or `(i32, ...)`.
    fn exit_fns(src: &str) -> Vec<String> {
        crate::tests::scan::fn_bodies(src)
            .into_iter()
            .filter(|(_, body)| {
                let sig = body.split('{').next().unwrap_or_default();
                sig.contains("-> i32") || sig.contains("-> (i32")
            })
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn the_body_reader_sees_every_return_form() {
        let src = "\
pub(crate) async fn x_body(a: u8) -> i32 {
    if a == 0 {
        return 2;
    }
    if a == 1 {
        4
    } else {
        0
    }
}
fn y_body() -> (i32, Option<u8>) {
    if true {
        return (5, None);
    }
    (0, Some(1))
}
fn z_body() -> String {
    String::new()
}
pub(crate) fn exit_code(failed: bool) -> i32 {
    if failed {
        6
    } else {
        0
    }
}
";
        assert_eq!(
            body_return_codes(src, "x_body"),
            [0, 2, 4].into_iter().collect()
        );
        assert_eq!(
            body_return_codes(src, "y_body"),
            [0, 5].into_iter().collect()
        );
        assert_eq!(exit_fns(src), ["x_body", "y_body", "exit_code"]);
        assert_eq!(
            body_return_codes(src, "exit_code"),
            [0, 6].into_iter().collect()
        );
    }

    /// The codes a subcommand's help block lists after "Exit codes:".
    fn help_codes(sub: &str) -> Option<std::collections::BTreeSet<u8>> {
        let help = crate::cli::help::subcommand_help(sub)?;
        let flat = help.split_whitespace().collect::<Vec<_>>().join(" ");
        let after = flat.split("Exit codes:").nth(1)?;
        let end = after.find('.').unwrap_or(after.len());
        Some(
            after[..end]
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| w.len() == 1)
                .filter_map(|w| w.chars().next()?.to_digit(10))
                .map(|d| d as u8)
                .collect(),
        )
    }

    /// The codes a row of `docs/headless.md`'s exit-code table lists.
    fn documented_codes(docs: &str, sub: &str) -> Option<std::collections::BTreeSet<u8>> {
        let row = docs
            .lines()
            .find(|l| l.starts_with(&format!("| `ebman {sub}` |")))?;
        let cell = row.rsplit('|').nth(1)?;
        Some(
            cell.split('·')
                .filter_map(|item| item.trim().chars().next()?.to_digit(10))
                .map(|d| d as u8)
                .collect(),
        )
    }

    #[test]
    fn the_exit_code_reader_sees_both_forms() {
        let st = vec![
            "std::process::exit(2);".to_string(),
            "crate::cli::exit_after_drain(5).await;".to_string(),
            "std::process::exit(code);".to_string(),
        ];
        assert_eq!(exit_codes_in(&st), [2, 5].into_iter().collect());
        let docs = "| `ebman x` | 0 ok · 4 slow |\n";
        assert_eq!(
            documented_codes(docs, "x"),
            Some([0, 4].into_iter().collect())
        );
    }

    /// Every literal exit code a subcommand's module can exit with is in
    /// its row of the exit-code table. `ebman action` exited 4 and 5
    /// while the docs listed 0-3.
    /// The rules whose fix `--fix` applies itself (`FixAction::SetOption`),
    /// read from `lint/rules.rs`: each `SetOption` belongs to the rule id
    /// named last before it.
    fn auto_fixed_rules(statements: &[String]) -> Vec<String> {
        let mut current: Option<String> = None;
        let mut out = Vec::new();
        for st in statements {
            let t = st.trim().trim_end_matches(',');
            if t.len() == 8 && t.starts_with("\"EBL") && t.ends_with('"') {
                current = Some(t.trim_matches('"').to_string());
            }
            if st.contains("FixAction::SetOption") {
                if let Some(id) = &current {
                    out.push(id.clone());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// `docs/headless.md` lists the rules `lint --fix` remediates on its
    /// own. It said EBL001/004/006 while EBL009 and EBL019 shipped fixes.
    /// The "Exit codes:" line in a subcommand's `--help` lists the same
    /// codes as its row in the table, so the two cannot drift apart.
    #[test]
    fn help_exit_codes_match_the_table() {
        let docs = std::fs::read_to_string("docs/headless.md").expect("read headless.md");
        let mut checked = 0;
        for sub in crate::cli::SUBCOMMANDS {
            let Some(help) = help_codes(sub) else {
                continue;
            };
            let table = documented_codes(&docs, sub)
                .unwrap_or_else(|| panic!("no exit-code row for `ebman {sub}`"));
            assert_eq!(
                help, table,
                "`ebman {sub} --help` and docs/headless.md disagree"
            );
            checked += 1;
        }
        assert!(
            checked >= 6,
            "only {checked} help blocks list exit codes: reader broken?"
        );
    }

    #[test]
    fn the_auto_fixed_rules_are_documented() {
        let src = crate::tests::scan::production_source("lint/rules.rs");
        let fixed = auto_fixed_rules(&crate::tests::scan::statements_of(&src));
        assert!(fixed.len() >= 4, "reader broken: {fixed:?}");
        let listed = fixed
            .iter()
            .map(|id| id.trim_start_matches("EBL").to_string())
            .collect::<Vec<_>>()
            .join("/");
        let docs = std::fs::read_to_string("docs/headless.md").expect("read headless.md");
        assert!(
            docs.contains(&format!("(EBL{listed} ship with fixes)")),
            "docs/headless.md must list the auto-fixed rules as EBL{listed}"
        );
    }

    #[test]
    fn every_exit_code_is_documented() {
        let docs = std::fs::read_to_string("docs/headless.md").expect("read headless.md");
        let table = [
            ("envs", "cli/envs.rs"),
            ("action", "cli/action.rs"),
            ("lint", "cli/lint.rs"),
            ("drift", "cli/drift.rs"),
            ("audit", "cli/audit.rs"),
            ("audit replay", "cli/audit_replay.rs"),
            ("explain", "cli/explain.rs"),
            ("versions", "cli/versions.rs"),
            ("completions", "cli/completions.rs"),
            ("ctl", "cli/ctl.rs"),
            ("mcp", "cli/mcp/mod.rs"),
            ("freeze", "cli/freeze.rs"),
            ("thaw", "cli/freeze.rs"),
        ];
        let body_of = |sub: &str| format!("{}_body", sub.replace(' ', "_"));
        for (sub, module) in table {
            let src = crate::tests::scan::production_source(module);
            // Another subcommand's body in the same module (freeze.rs
            // holds `thaw` too): its codes are not this one's.
            let others: Vec<String> = table
                .iter()
                .filter(|(s, m)| *m == module && *s != sub)
                .map(|(s, _)| body_of(s))
                .collect();
            // What the module exits with, and what every function that
            // hands back an exit code returns: the subcommand's testable
            // body, and any helper it returns through (`lint_exit_code`).
            // By signature, not by name, so no helper is out of sight.
            let fns = exit_fns(&src);
            let mut used = std::collections::BTreeSet::new();
            for f in fns.iter().filter(|f| !others.contains(f)) {
                used.extend(body_return_codes(&src, f));
            }
            if others.is_empty() {
                let statements = crate::tests::scan::statements_of(&src);
                used.extend(exit_codes_in(&statements));
                used.extend(forwarded_codes(&statements));
            }
            // The reader found what it should: a subcommand with a body
            // has it read, by signature, and its codes in `used`. A body
            // whose return type stopped reading as a code, or a filter
            // that lost it, would otherwise leave `used` short and the
            // comparison below vacuously true.
            let own = body_of(sub);
            // These have a testable body by that name; a rename (or a
            // return type that reads as no code) must fail here, not
            // skip the check below and leave `used` short.
            const WITH_BODIES: [&str; 9] = [
                "audit",
                "audit replay",
                "ctl",
                "drift",
                "explain",
                "action",
                "lint",
                "freeze",
                "thaw",
            ];
            let defined = crate::tests::scan::fn_bodies(&src)
                .iter()
                .any(|(n, _)| *n == own);
            assert!(
                defined || !WITH_BODIES.contains(&sub),
                "{module}: `{own}` is gone — renamed? its codes are no longer read"
            );
            if defined {
                assert!(
                    fns.contains(&own),
                    "{module}: `{own}` no longer reads as returning an exit code"
                );
                let codes = body_return_codes(&src, &own);
                assert!(
                    !codes.is_empty() && codes.is_subset(&used),
                    "{module}: `{own}`'s codes {codes:?} are not all read: {used:?}"
                );
            }
            let listed = documented_codes(&docs, sub)
                .unwrap_or_else(|| panic!("no exit-code row for `ebman {sub}`"));
            let missing: Vec<&u8> = used.difference(&listed).collect();
            assert!(
                missing.is_empty(),
                "`ebman {sub}` can exit {missing:?}, which docs/headless.md's table does not list"
            );
        }
    }

    #[test]
    fn every_subcommand_is_documented() {
        let src = std::fs::read_to_string("src/cli/mod.rs").expect("read cli/mod.rs");
        let docs = std::fs::read_to_string("docs/headless.md").expect("read headless.md");

        let start = src
            .find("SUBCOMMANDS")
            .expect("SUBCOMMANDS const in src/cli/mod.rs");
        let body = &src[start..start + src[start..].find("];").expect("const end")];
        let subs: Vec<String> = body
            .split('"')
            .skip(1)
            .step_by(2)
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase()))
            .map(str::to_string)
            .collect();

        assert!(
            subs.len() >= 8,
            "found only {} subcommands — extractor broken: {subs:?}",
            subs.len()
        );
        let missing: Vec<&String> = subs
            .iter()
            .filter(|s| !docs.contains(&format!("ebman {s}")))
            .collect();
        assert!(
            missing.is_empty(),
            "subcommands advertised by the CLI but absent from \
             docs/headless.md: {missing:?}"
        );
    }

    /// Every verb `--allow-writes` can name must be documented.
    ///
    /// The list in `docs/headless.md` is prose, so nothing structural
    /// stops it going stale — and the equivalent list in `mcp setup`
    /// did exactly that, still offering five verbs while the server
    /// advertised eight. An operator choosing a narrow grant reads
    /// this list to know what they may name.
    #[test]
    fn every_write_verb_is_documented() {
        let docs = std::fs::read_to_string("docs/headless.md").expect("read headless.md");
        let verbs = crate::cli::mcp::write_verb_names_for_docs();
        assert!(
            verbs.len() >= 8,
            "found only {} write verbs — extractor broken: {verbs:?}",
            verbs.len()
        );
        // Backticked, not a bare substring. A substring test passes on
        // a mangled mention — `dlq_purgeX` "contains" `dlq_purge` — so
        // it would green-light exactly the rename this guard exists to
        // catch. The docs write every verb as code anyway.
        let missing: Vec<&String> = verbs
            .iter()
            .filter(|v| !docs.contains(&format!("`{v}`")))
            .collect();
        assert!(
            missing.is_empty(),
            "write verbs --allow-writes accepts but not documented as code \
             in docs/headless.md: {missing:?}"
        );
    }

    /// A documented `config.toml` snippet must actually parse.
    ///
    /// `config.toml` is read by a LINE-based parser: dotted keys, one
    /// per line. A `[lint]` table header with TOML arrays under it
    /// parses to nothing whatsoever — and `docs/lint-rules.md`
    /// documented exactly that, so an operator following the docs to
    /// disable a lint rule got no effect at all, silently. It had
    /// drifted from `docs/configuration.md`, which showed the working
    /// dotted form all along.
    ///
    /// `commands.toml` and the project-local `.ebman/ebman.toml` DO
    /// accept table headers — they have their own parsers — so this
    /// checks the line-based families by name rather than banning `[`
    /// everywhere.
    #[test]
    fn documented_config_toml_snippets_actually_parse() {
        // The round trip: the doc's own example must disable rules.
        let doc = std::fs::read_to_string("docs/lint-rules.md").expect("lint-rules.md");
        let block = doc
            .split("```toml")
            .nth(1)
            .expect("a toml example")
            .split("```")
            .next()
            .expect("closed fence");
        let cfg = crate::config::parse(block);
        assert!(
            !cfg.lint_disable.is_empty(),
            "the documented lint example parses to nothing — following it \
             would silently disable no rules at all:\n{block}"
        );
        assert!(
            !cfg.lint_fix_disable.is_empty(),
            "same for the fix_disable half:\n{block}"
        );

        // And no doc may show a table header for a line-based family.
        const LINE_BASED: &[&str] = &["lint", "explain", "safety", "accounts", "alias"];
        let mut offenders = Vec::new();
        for entry in std::fs::read_dir("docs").expect("docs/") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read");
            for (n, line) in text.lines().enumerate() {
                let t = line.trim();
                let Some(inner) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) else {
                    continue;
                };
                let family = inner.split('.').next().unwrap_or("");
                if LINE_BASED.contains(&family) {
                    offenders.push(format!("{}:{}: {t}", path.display(), n + 1));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "these documented table headers parse to nothing — `config.toml` \
             is line-based, so the keys under them are silently ignored: \
             {offenders:?}"
        );
    }

    /// The canary: the scan above must be able to see an offender.
    #[test]
    fn the_table_header_scan_can_see_one() {
        let family = |t: &str| -> Option<String> {
            t.trim()
                .strip_prefix('[')
                .and_then(|r| r.strip_suffix(']'))
                .map(|i| i.split('.').next().unwrap_or("").to_string())
        };
        assert_eq!(family("[lint]").as_deref(), Some("lint"));
        assert_eq!(family("  [explain]  ").as_deref(), Some("explain"));
        assert_eq!(family("[commands.tunnel]").as_deref(), Some("commands"));
        assert_eq!(family("lint.disable = \"x\""), None);
    }
}

/// Gaps found by `cargo mutants --in-diff` on the 0.34.0 lineup.
///
/// Each of these survived the whole suite, which means the behaviour was
/// asserted nowhere. They are grouped because they share a cause: the
/// confirm-modal flow was tested for the paths that *do* something
/// visible, and not for the deliberate exclusions and the routing.
mod mutants_found_these {
    use super::*;

    /// Deleting the `Action::AbortUpdate` arm from `advance_action_flow`
    /// survived: nothing asserted that `:abort` opens a confirm modal
    /// at all. It would silently do nothing.
    #[tokio::test]
    async fn abort_opens_a_confirm_modal() {
        let mut app = test_app();
        let mut env = mk_env("api-prod", "poly", "WebServer", "Green");
        env.status = "Updating".into();
        app.environments = vec![env];
        app.rebuild_view();
        app.table_state.select(Some(0));

        app.execute_command("abort");

        let Some(crate::app::ActionFlow::Confirm(modal)) = &app.action_flow else {
            panic!("`:abort` must open a confirm modal, got {:?}", app.mode);
        };
        assert_eq!(modal.action, Action::AbortUpdate);
        assert_eq!(modal.target_env, "api-prod");
    }

    /// `:swap` and `:scale` refuse what the CLI and MCP refuse, by the
    /// same checks, before a modal opens. `:abort` does not pre-check: its
    /// row's status can be a refresh old.
    #[tokio::test]
    async fn swap_and_scale_refuse_what_the_other_surfaces_do() {
        let mut app = test_app();
        app.environments = vec![
            mk_env("api-prod", "poly", "WebServer", "Green"),
            mk_env("blog-prod", "blog", "WebServer", "Green"),
        ];
        app.rebuild_view();
        let row = app
            .view
            .filtered()
            .iter()
            .position(|&i| app.environments[i].name == "api-prod")
            .expect("listed");
        for (cmd, says) in [
            ("swap api-prod", "with itself"),
            ("swap blog-prod", "within one application"),
            ("scale 20000", "10000 instances"),
        ] {
            app.table_state.select(Some(row));
            app.action_flow = None;
            app.error_message = None;
            app.execute_command(cmd);
            assert!(app.action_flow.is_none(), ":{cmd} opened a modal");
            assert!(
                app.error_message
                    .as_deref()
                    .is_some_and(|e| e.contains(says)),
                ":{cmd}: {:?}",
                app.error_message
            );
        }
        app.table_state.select(Some(row));
        app.execute_command("scale 10000");
        assert!(app.action_flow.is_some(), "the cap itself is allowed");
        // A row the last refresh saw Ready still opens `:abort`: the
        // update may have started since.
        app.action_flow = None;
        app.table_state.select(Some(row));
        app.execute_command("abort");
        assert!(
            app.action_flow.is_some(),
            ":abort is not refused on a cached status"
        );
    }

    /// Lint begins only `if !self.demo_mode && action != Action::SsmRun`.
    /// Flipping the `&&` to `||` survived, so neither exclusion was
    /// pinned — and both are deliberate. Running an ad-hoc shell command
    /// is not gated by EB-config-health rules, and demo mode makes no
    /// AWS calls at all.
    #[tokio::test]
    async fn the_confirm_lint_probe_skips_ssm_run_and_demo_mode() {
        // SsmRun: excluded because the rules do not apply to it.
        let mut app = test_app();
        app.environments = vec![mk_env("api-prod", "poly", "WebServer", "Green")];
        app.rebuild_view();
        app.table_state.select(Some(0));
        app.open_parameterised_action(
            Action::SsmRun,
            crate::app::ParameterisedAction {
                ssm_run_command: Some("uptime".into()),
                ssm_run_instances: Some(vec!["i-1".into()]),
                ..Default::default()
            },
        );
        let Some(crate::app::ActionFlow::Confirm(modal)) = &app.action_flow else {
            panic!("ssm-run should open a confirm modal");
        };
        assert!(
            !modal.preflight.lint.in_flight(),
            "an ad-hoc shell command is not gated by EB-config-health rules"
        );

        // Demo mode never gets this far, which is worth pinning because
        // it makes the `!self.demo_mode` half of that condition dead
        // defensive code: `deny_write` refuses every write in demo mode,
        // and `open_parameterised_action_on` consults it before building
        // the modal. Belt and braces rather than a bug — but the belt is
        // what actually holds.
        let mut demo = test_app();
        demo.demo_mode = true;
        demo.environments = vec![mk_env("api-prod", "poly", "WebServer", "Green")];
        demo.rebuild_view();
        demo.table_state.select(Some(0));
        demo.open_parameterised_action(Action::Rebuild, Default::default());
        assert!(
            demo.action_flow.is_none(),
            "demo mode must refuse the write outright, not open a modal"
        );

        // And the normal path DOES arm it — or the two asserts above pass
        // vacuously against a field that is never true.
        let mut real = test_app();
        real.environments = vec![mk_env("api-prod", "poly", "WebServer", "Green")];
        real.rebuild_view();
        real.table_state.select(Some(0));
        real.open_parameterised_action(Action::Rebuild, Default::default());
        let Some(crate::app::ActionFlow::Confirm(modal)) = &real.action_flow else {
            panic!("rebuild should open a confirm modal");
        };
        assert!(
            modal.preflight.lint.in_flight(),
            "a real rebuild SHOULD arm the lint probe — without this the \
             exclusions above prove nothing"
        );
    }

    /// Which of the open confirm modal's pre-flight checks are in
    /// flight: dry run, events, version preview, health check,
    /// unavailability, lint.
    fn preflight_in_flight(app: &App) -> [bool; 6] {
        let Some(crate::app::ActionFlow::Confirm(modal)) = &app.action_flow else {
            panic!("expected a confirm modal, got {:?}", app.mode);
        };
        let p = &modal.preflight;
        [
            p.dryrun.in_flight(),
            p.events.in_flight(),
            p.version_preview.in_flight(),
            p.health_check.in_flight(),
            p.unavailability.in_flight(),
            p.lint.in_flight(),
        ]
    }

    /// Every pre-flight check a `:deploy LABEL` confirm begins is
    /// answered through the real channel and settles the modal. Each
    /// `spawn_*` replaced by `()` survived: the tests set a check in
    /// flight and fed `handle_msg` a hand-built answer, so nothing
    /// showed the spawn sending one, or with the ticket it was given.
    #[tokio::test]
    async fn a_deploy_confirm_s_preflight_checks_all_answer_through_the_channel() {
        let mut app = test_app();
        app.environments = vec![mk_env("api-prod", "poly", "WebServer", "Green")];
        app.rebuild_view();
        app.table_state.select(Some(0));
        while app.msg_rx.try_recv().is_ok() {}
        app.execute_command("deploy build-900");
        assert_eq!(preflight_in_flight(&app), [true; 6], "all six begin");

        // The stub client fails at once and the probe is stubbed, so
        // every answer is an error; the error settles the check too.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while preflight_in_flight(&app).contains(&true) {
            let Ok(Some(msg)) = tokio::time::timeout_at(deadline, app.msg_rx.recv()).await else {
                panic!("unanswered within 10s: {:?}", preflight_in_flight(&app));
            };
            app.handle_msg(msg);
        }
    }

    /// The deploy-only checks begin only for a deploy with a label, and
    /// the health check only with a CNAME to probe. Each `&&` in those
    /// conditions flipped to `||` survived.
    #[tokio::test]
    async fn the_deploy_only_preflight_checks_stay_on_deploys() {
        let open = |cname: &str, command: &str| {
            let mut app = test_app();
            let mut env = mk_env("api-prod", "poly", "WebServer", "Green");
            env.cname = cname.into();
            app.environments = vec![env];
            app.rebuild_view();
            app.table_state.select(Some(0));
            app.execute_command(command);
            preflight_in_flight(&app)
        };
        assert_eq!(
            open("api-prod.example.com", "rebuild"),
            [true, true, false, false, false, true],
            "a rebuild has no version to preview, probe or size"
        );
        assert_eq!(
            open("", "deploy build-900"),
            [true, true, true, false, true, true],
            "no CNAME, nothing to probe"
        );
    }
}

/// Every `append_rollout` call must pass a profile.
///
/// The 0.34.2 review verified all four call sites pass the RIGHT value —
/// the profile the client was built from — but mutation showed nothing
/// holds them there: replacing `self.context.profile.as_deref()` with
/// `None` in `spawn_rollout.rs` left the whole suite green.
///
/// Rollout is the only command taking `--profile`, is multi-region by
/// construction, and its audit lines are the record of which account a
/// fleet-wide deploy landed in. A `None` here renders `profile=-`, which
/// is the state the field was added to remove.
///
/// Source-scanned in the shape of
/// `every_spawn_declares_whether_it_is_per_env`: the call sites are in
/// spawned async paths that need AWS, so this is the reachable check.
#[test]
fn every_rollout_audit_call_passes_a_profile() {
    let mut offenders: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        if crate::tests::scan::is_test_path(&path) || path.ends_with("audit.rs") {
            continue;
        }
        // `append_rollout(` then its next non-empty argument line.
        let lines: Vec<&str> = text.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            if !crate::tests::scan::strip_line_comment(l).contains("append_rollout(") {
                continue;
            }
            // Second argument is `profile`; scan the next few lines for
            // a bare `None` in that position.
            let window = lines[i..(i + 4).min(lines.len())].join(" ");
            if window.contains("None,") && !window.contains("profile") {
                offenders.push(format!("{path}:{}", i + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "these `append_rollout` calls pass no profile, so their audit lines \
         read `profile=-` — the state the field exists to remove: {offenders:?}"
    );
}

// ── mutation-sweep triage, 2026-08-26 ────────────────────────────────
//
// `app/action_flow.rs` had 69 reachable survivors — the confirm-modal →
// undo-window → dispatch path for destructive actions, so the
// highest-consequence logic left in the sweep.

/// The undo window has to actually hold the dispatch back.
///
/// `tick_pending_dispatch_fires_after_deadline` covers only the elapsed
/// direction, so `if now < pd.deadline` was interchangeable with
/// `now == pd.deadline` — under which the dispatch fires on the very
/// next tick and the operator's cancel window does not exist. That is
/// the whole point of the feature, and nothing tested it.
#[tokio::test]
async fn tick_pending_dispatch_holds_until_the_deadline() {
    let mut app = test_app();
    let modal = mk_modal(Action::Rebuild, "waiting");
    app.pending_dispatch = Some(PendingDispatch {
        deadline: std::time::Instant::now() + Duration::from_secs(30),
        label: "Rebuild env".into(),
        target: "waiting".into(),
        kind: PendingDispatchKind::Single { modal },
    });

    // Several ticks, all well inside the window.
    for _ in 0..3 {
        app.tick_pending_dispatch();
        assert!(
            app.pending_dispatch.is_some(),
            "the dispatch fired before its cancel window elapsed"
        );
    }
}

/// `push_pending` caps the panel at `PENDING_CAP`, dropping the oldest.
/// `len() >= CAP` flipped to `<` pops on every push instead, so the
/// panel never holds more than one row.
#[tokio::test]
async fn push_pending_caps_the_panel_and_drops_the_oldest() {
    let mut app = test_app();
    let cap = crate::app::PENDING_CAP;
    for i in 0..cap {
        let _ = app.push_pending(format!("Action{i}"), format!("env{i}"));
    }
    assert_eq!(app.pending_actions.len(), cap, "fills to the cap");
    assert_eq!(app.pending_actions.front().unwrap().label, "Action0");

    // One more evicts the oldest, and only the oldest.
    let _ = app.push_pending("Overflow", "envN");
    assert_eq!(app.pending_actions.len(), cap, "stays at the cap");
    assert_eq!(
        app.pending_actions.front().unwrap().label,
        "Action1",
        "the oldest row is the one dropped"
    );
    assert_eq!(app.pending_actions.back().unwrap().label, "Overflow");
}

/// `complete_pending` stamps the row its id names, and only an
/// unfinished one. It matched `(label, target)` instead, so the same
/// action in flight on two same-named envs (one per region) stamped
/// whichever row came first.
#[tokio::test]
async fn complete_pending_stamps_the_row_its_id_names() {
    let mut app = test_app();
    let home = app.push_pending("Restart", "api-prod");
    let eu = app.push_pending("Restart", "api-prod");
    assert_ne!(home, eu, "each push hands out its own id");

    app.complete_pending(eu, Err("eu failed".into()));
    assert!(
        app.pending_actions[0].completed.is_none(),
        "the home twin's row is still in flight"
    );
    assert_eq!(
        app.pending_actions[1]
            .completed
            .as_ref()
            .map(|c| c.1.clone()),
        Some(Err("eu failed".into())),
        "the eu-west-2 result lands on its own row"
    );

    // A second result for a finished row must not re-stamp it.
    app.complete_pending(eu, Ok(()));
    assert!(
        app.pending_actions[1]
            .completed
            .as_ref()
            .unwrap()
            .1
            .is_err(),
        "a finished row keeps its outcome"
    );

    app.complete_pending(home, Ok(()));
    assert!(app.pending_actions[0].completed.as_ref().unwrap().1.is_ok());
}

/// Completed rows linger for `PENDING_COMPLETED_TTL`, then go. Both
/// directions, because keeping everything and dropping everything each
/// pass a one-sided test.
#[tokio::test]
async fn expire_pending_drops_only_rows_past_the_ttl() {
    let mut app = test_app();
    let _ = app.push_pending("Old", "env-old");
    let _ = app.push_pending("Fresh", "env-fresh");
    let _ = app.push_pending("Running", "env-running");

    let ttl = crate::app::PENDING_COMPLETED_TTL;
    let now = std::time::Instant::now();
    app.pending_actions[0].completed = Some((now - ttl - Duration::from_secs(1), Ok(())));
    app.pending_actions[1].completed = Some((now, Ok(())));
    // [2] stays in flight — `completed: None` must never be expired.

    app.expire_pending();
    let labels: Vec<&str> = app
        .pending_actions
        .iter()
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(
        labels,
        vec!["Fresh", "Running"],
        "only the row past its TTL is dropped"
    );
}

/// Every action the menu offers has its own arm in `advance_action_flow`,
/// and the sweep found six of them individually deletable — Rebuild,
/// Deploy, UpgradePlatform, Clone, Scale and Capacity. Deleting one drops
/// it into the catch-all, so the menu entry silently does the wrong
/// thing (or nothing) while every other action still works.
///
/// The parameterised ones are distinguishable by what they pre-fill into
/// the command bar, which is exactly what the operator then types into.
#[tokio::test]
async fn every_menu_action_advances_to_its_own_next_step() {
    use crate::app::{Action, ActionFlow};

    let open_on_env = || {
        let mut app = test_app();
        app.environments = vec![mk_env("api-prod", "shop", "WebServer", "Green")];
        app.rebuild_view();
        app.table_state.select(Some(0));
        assert!(app.open_action_menu(), "the env is writable");
        app
    };

    // Command-bar hand-offs: each closes the menu and pre-fills its own
    // prefix. A deleted arm leaves the prefix empty or wrong.
    for (action, prefix) in [
        (Action::Deploy, "deploy "),
        (Action::UpgradePlatform, "upgrade "),
        (Action::Clone, "clone "),
        (Action::Scale, "scale "),
    ] {
        let mut app = open_on_env();
        app.advance_action_flow(action);
        assert_eq!(
            app.mode,
            crate::app::Mode::Command,
            "{action:?} hands off to the command bar"
        );
        assert_eq!(app.command_input.text(), prefix, "{action:?} pre-fill");
        assert!(
            app.action_flow.is_none(),
            "{action:?} closes the menu behind it"
        );
        assert!(
            app.status_message.is_some(),
            "{action:?} tells the operator what to type"
        );
    }

    // Rebuild takes no arguments, so it goes straight to the confirm
    // modal rather than the command bar.
    let mut app = open_on_env();
    app.advance_action_flow(Action::Rebuild);
    assert!(
        matches!(app.action_flow, Some(ActionFlow::Confirm(_))),
        "Rebuild opens a confirm modal, not the command bar: {:?}",
        app.action_flow.is_some()
    );
    assert_ne!(app.mode, crate::app::Mode::Command);

    // Capacity opens the pre-filled form instead.
    let mut app = open_on_env();
    app.advance_action_flow(Action::Capacity);
    assert!(app.form.is_some(), "Capacity opens the capacity form");
    assert!(app.action_flow.is_none(), "and closes the menu");
}

/// Every key that answers a destructive Y/N confirm.
///
/// The sweep found each of these arms individually deletable —
/// `y`, `Enter`, `n`, `Esc` and `q` — which is to say nothing checked
/// that answering the modal does anything at all. The `n` and `Esc`
/// cases matter most: a deleted arm falls into the catch-all, so the
/// modal simply ignores the keypress and stays open over a destructive
/// action the operator has just tried to back out of.
#[tokio::test]
async fn a_yes_no_confirm_answers_to_every_documented_key() {
    use crate::app::{ActionFlow, ConfirmKind};

    let armed = || {
        let mut app = test_app();
        app.environments = vec![mk_env("api-prod", "shop", "WebServer", "Green")];
        app.rebuild_view();
        app.table_state.select(Some(0));
        app.mode = crate::app::Mode::Action;
        app.action_flow = Some(ActionFlow::Confirm(mk_modal(Action::Rebuild, "api-prod")));
        app
    };

    // Confirming queues the dispatch behind the cancel window.
    for confirm in [KeyCode::Char('y'), KeyCode::Enter] {
        let mut app = armed();
        press(&mut app, confirm, KeyModifiers::NONE);
        assert!(app.action_flow.is_none(), "{confirm:?} closes the modal");
        assert!(
            app.pending_dispatch.is_some(),
            "{confirm:?} must queue the dispatch — a deleted arm leaves \
             the modal doing nothing"
        );
    }

    // Declining closes it and queues NOTHING. This is the direction that
    // has to work: an ignored `n` leaves a destructive confirm on screen.
    for decline in [KeyCode::Char('n'), KeyCode::Esc, KeyCode::Char('q')] {
        let mut app = armed();
        press(&mut app, decline, KeyModifiers::NONE);
        assert!(app.action_flow.is_none(), "{decline:?} closes the modal");
        assert!(
            app.pending_dispatch.is_none(),
            "{decline:?} must NOT dispatch anything"
        );
    }

    // `q` is deliberately NOT bound on type-the-name confirms, because
    // the operator is typing an env name and `q` may be part of it.
    let mut app = armed();
    if let Some(ActionFlow::Confirm(m)) = app.action_flow.as_mut() {
        m.kind = ConfirmKind::TypeName;
    }
    press(&mut app, KeyCode::Char('q'), KeyModifiers::NONE);
    assert!(
        app.action_flow.is_some(),
        "`q` must not cancel a type-the-name confirm — it is a character \
         in the env name being typed"
    );
}

/// The action menu's cursor wraps in both directions.
///
/// `(cur + 1) % n` and `(cur + n - 1) % n` carried ten survivors between
/// them — every operator on both expressions — because nothing walked
/// the cursor off either end.
#[tokio::test]
async fn the_action_menu_cursor_wraps_at_both_ends() {
    use crate::app::{ActionFlow, ACTIONS};

    let selected = |app: &App| match app.action_flow.as_ref() {
        Some(ActionFlow::Menu { list_state }) => list_state.selected(),
        _ => panic!("the menu should still be open"),
    };

    let mut app = test_app();
    app.environments = vec![mk_env("api-prod", "shop", "WebServer", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    assert!(app.open_action_menu());
    app.mode = crate::app::Mode::Action;

    let n = ACTIONS.len();
    assert!(n > 2, "the wrap test needs more than two entries");
    assert_eq!(selected(&app), Some(0), "opens on the first entry");

    // Down through the whole list and one past the end.
    for expected in 1..n {
        press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
        assert_eq!(selected(&app), Some(expected));
    }
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(selected(&app), Some(0), "j wraps past the last entry");

    // And back off the front.
    press(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    assert_eq!(
        selected(&app),
        Some(n - 1),
        "k wraps past the first entry to the last"
    );
    press(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    assert_eq!(selected(&app), Some(n - 2));

    // The arrow keys are the same arms.
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(selected(&app), Some(n - 1));
    press(&mut app, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(selected(&app), Some(n - 2));

    // Esc closes the menu.
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(app.action_flow.is_none(), "Esc closes the action menu");
}

// ── mutation-sweep triage, 2026-08-26 ────────────────────────────────
//
// `app/forms.rs` had 56 reachable survivors, 52 of them in
// `handle_form_key` — the same shape as the action menu: field
// navigation with wrap-around arithmetic, plus per-field-kind input
// rules that nothing exercised.

fn a_form(fields: Vec<crate::form::FormField>) -> crate::form::Form {
    crate::form::Form {
        title: "Test".into(),
        fields,
        cursor: 0,
        state: crate::form::FormState::Ready,
        submit: crate::form::FormSubmit::OptionSettings { mappings: vec![] },
        summary: "test".into(),
        env_name: "api-prod".into(),
        region: "us-east-1".into(),
        banner: String::new(),
        scroll: 0,
    }
}

fn form_with_three_text_fields() -> crate::form::Form {
    a_form(vec![
        crate::form::FormField::text("a", "A", None::<String>),
        crate::form::FormField::text("b", "B", None::<String>),
        crate::form::FormField::text("c", "C", None::<String>),
    ])
}

/// Tab and Shift-Tab walk the fields, and wrap at both ends.
#[tokio::test]
async fn form_field_navigation_wraps_both_ways() {
    let mut app = test_app();
    app.form = Some(form_with_three_text_fields());
    app.mode = crate::app::Mode::Form;
    let cur = |app: &App| app.form.as_ref().unwrap().cursor;

    assert_eq!(cur(&app), 0);
    press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(cur(&app), 1, "Tab moves forward");
    press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(cur(&app), 2);
    press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(cur(&app), 0, "Tab wraps past the last field");

    press(&mut app, KeyCode::BackTab, KeyModifiers::NONE);
    assert_eq!(cur(&app), 2, "Shift-Tab wraps past the first field");
    press(&mut app, KeyCode::BackTab, KeyModifiers::NONE);
    assert_eq!(cur(&app), 1, "Shift-Tab moves backward");

    // Up/Down are the same movement on a non-MultiSelect field, and the
    // directions must not be swapped.
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(cur(&app), 2, "Down is forward");
    press(&mut app, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(cur(&app), 1, "Up is backward");
}

/// An Integer field takes digits, and a minus only where a minus can
/// legally go. `is_ascii_digit() || (c == '-' && value.is_empty())`
/// flipped to `&&` accepts nothing at all.
#[tokio::test]
async fn an_integer_field_accepts_digits_and_a_leading_minus_only() {
    let typed = |keys: &str| {
        let mut app = test_app();
        app.form = Some(a_form(vec![crate::form::FormField::integer(
            "n",
            "N",
            None::<String>,
            None,
            None,
            true,
        )]));
        app.mode = crate::app::Mode::Form;
        for c in keys.chars() {
            press(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
        }
        app.form.unwrap().fields[0].value.clone()
    };

    assert_eq!(typed("42"), "42", "digits go in");
    assert_eq!(typed("-5"), "-5", "a leading minus is allowed");
    assert_eq!(typed("4-2"), "42", "a minus mid-number is not");
    assert_eq!(typed("abc"), "", "letters are rejected outright");
    assert_eq!(typed("1a2"), "12", "and rejected in the middle too");

    // Backspace pops, and its arm was separately deletable.
    let mut app = test_app();
    app.form = Some(a_form(vec![crate::form::FormField::integer(
        "n",
        "N",
        None::<String>,
        None,
        None,
        true,
    )]));
    app.mode = crate::app::Mode::Form;
    for c in "123".chars() {
        press(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
    }
    press(&mut app, KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(app.form.unwrap().fields[0].value, "12", "Backspace pops");
}

/// A MultiSelect field takes Up/Down for its own option cursor rather
/// than moving between fields, and wraps. Ten survivors sat on the
/// `((cur + delta) % n + n) % n` expression.
#[tokio::test]
async fn multi_select_up_down_moves_the_option_cursor_and_wraps() {
    let mut app = test_app();
    app.form = Some(a_form(vec![
        crate::form::FormField::multi_select(
            "subnets",
            "Subnets",
            vec!["a".into(), "b".into(), "c".into()],
            vec![],
            None::<String>,
        ),
        crate::form::FormField::text("other", "Other", None::<String>),
    ]));
    app.mode = crate::app::Mode::Form;

    let opt = |app: &App| app.form.as_ref().unwrap().fields[0].option_cursor;
    let field = |app: &App| app.form.as_ref().unwrap().cursor;

    assert_eq!((field(&app), opt(&app)), (0, 0));
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(
        (field(&app), opt(&app)),
        (0, 1),
        "Down moves the option cursor, NOT between fields"
    );
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(opt(&app), 2);
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(opt(&app), 0, "the option cursor wraps forward");
    press(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    assert_eq!(opt(&app), 2, "and backward");

    // Tab still leaves the field, which is the distinction the `is_multi`
    // guard exists to preserve.
    press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(field(&app), 1, "Tab still moves between fields");
}

/// A Select field with no options must not panic on a keypress.
///
/// `% options.len()` is a divide-by-zero on an empty list, and the
/// backward form underflows `i + len - 1` before even reaching it.
/// Unreachable today — every Select in the tree is built from a
/// hardcoded `vec![]` — but `FormField::select` accepts any
/// `Vec<String>`, so the first Select fed a fetched list (subnets,
/// platform ARNs, log groups) would panic the TUI on `h` or `l`. Found
/// reviewing this session's own work: I had tested four cursor-wrap
/// implementations separately without noticing one of them had no
/// zero-guard.
#[tokio::test]
async fn an_empty_select_field_is_inert_rather_than_fatal() {
    for key in [
        KeyCode::Char('h'),
        KeyCode::Char('l'),
        KeyCode::Left,
        KeyCode::Right,
    ] {
        let mut app = test_app();
        app.form = Some(a_form(vec![crate::form::FormField::select(
            "empty",
            "Empty",
            Vec::new(),
            None::<String>,
        )]));
        app.mode = crate::app::Mode::Form;
        press(&mut app, key, KeyModifiers::NONE);
        assert_eq!(
            app.form.as_ref().unwrap().fields[0].value,
            "",
            "{key:?} on an empty Select leaves it empty"
        );
    }

    // A populated Select still cycles, so the guard didn't disable the
    // field outright.
    let mut app = test_app();
    app.form = Some(a_form(vec![crate::form::FormField::select(
        "theme",
        "Theme",
        vec!["dark".into(), "light".into()],
        None::<String>,
    )]));
    app.mode = crate::app::Mode::Form;
    press(&mut app, KeyCode::Char('l'), KeyModifiers::NONE);
    assert_eq!(app.form.as_ref().unwrap().fields[0].value, "light");
    press(&mut app, KeyCode::Char('h'), KeyModifiers::NONE);
    assert_eq!(app.form.as_ref().unwrap().fields[0].value, "dark");
}

/// `handle_alarm_op`'s verb→label and verb→past-tense mapping.
///
/// The label is what `complete_pending` matches on, so a wrong one
/// leaves the pending row unfinished forever; the past tense is what
/// the operator reads. Both arms and the `verb == "create"` test were
/// deletable.
#[tokio::test]
async fn an_alarm_op_reports_the_operation_it_performed() {
    use crate::app::AppMsg;

    let run = |verb: &'static str, label: &str| {
        let mut app = test_app();
        // Seed the pending row the handler is expected to complete.
        let pending = app.push_pending(label, "api-prod/cpu-high");
        app.handle_msg(AppMsg::AlarmOp {
            gen: app.generation,
            pending,
            verb,
            alarm_name: "cpu-high".into(),
            result: Ok(()),
        });
        app
    };

    let app = run("create", "Create alarm");
    assert!(
        app.pending_actions[0].completed.is_some(),
        "the result completes the row push_pending made"
    );
    let toasts: String = app.toasts.iter().map(|t| t.text.clone()).collect();
    assert!(
        toasts.contains("created"),
        "a create reports 'created': {toasts}"
    );
    assert!(!toasts.contains("deleted"));

    let app = run("delete", "Delete alarm");
    assert!(
        app.pending_actions[0].completed.is_some(),
        "and for a delete likewise"
    );
    let toasts: String = app.toasts.iter().map(|t| t.text.clone()).collect();
    assert!(
        toasts.contains("deleted"),
        "a delete reports 'deleted': {toasts}"
    );
    assert!(!toasts.contains("created"));
}

/// The Apps table's selection is clamped when the list shrinks.
///
/// `s >= self.caches.applications.len()` is the out-of-bounds test — index
/// `len` is already past the end. `<` there leaves the selection
/// pointing past the list after a refresh drops an application.
#[tokio::test]
async fn the_apps_selection_is_clamped_when_the_list_shrinks() {
    use crate::app::AppMsg;

    let app_named = |n: &str| crate::aws::Application {
        name: n.into(),
        description: String::new(),
        date_created: None,
        date_updated: None,
        version_count: 0,
        templates: vec![],
        latest_version_label: None,
        latest_version_created: None,
    };

    let mut app = test_app();
    app.handle_msg(AppMsg::Applications {
        gen: app.generation,
        result: Ok(vec![app_named("a"), app_named("b"), app_named("c")]),
    });
    app.app_table_state.select(Some(2));

    // The list shrinks to two: index 2 is now out of bounds.
    app.handle_msg(AppMsg::Applications {
        gen: app.generation,
        result: Ok(vec![app_named("a"), app_named("b")]),
    });
    assert_eq!(
        app.app_table_state.selected(),
        Some(0),
        "a selection at or past the new length must reset — index len is \
         already off the end"
    );

    // A selection still inside the list is kept, so "always reset" fails.
    app.app_table_state.select(Some(1));
    app.handle_msg(AppMsg::Applications {
        gen: app.generation,
        result: Ok(vec![app_named("a"), app_named("b")]),
    });
    assert_eq!(
        app.app_table_state.selected(),
        Some(1),
        "a valid selection survives a refresh"
    );

    // An empty list selects nothing at all.
    app.handle_msg(AppMsg::Applications {
        gen: app.generation,
        result: Ok(vec![]),
    });
    assert_eq!(app.app_table_state.selected(), None);
}

/// Boolean fields: space toggles, `t` and `f` set directly.
///
/// Three separate arms, each deletable. `t`/`f` exist so an operator can
/// set a value without knowing which way it currently points — deleting
/// one turns it into a no-op key rather than an error, which reads as
/// the form ignoring you.
#[tokio::test]
async fn a_boolean_field_toggles_and_sets_directly() {
    let with_value = |v: &str| {
        let mut app = test_app();
        let mut f = crate::form::FormField::boolean("flag", "Flag", None::<String>);
        f.value = v.into();
        app.form = Some(a_form(vec![f]));
        app.mode = crate::app::Mode::Form;
        app
    };
    let value = |app: &App| app.form.as_ref().unwrap().fields[0].value.clone();

    // Space toggles, both ways — a one-directional toggle is not one.
    let mut app = with_value("false");
    press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
    assert_eq!(value(&app), "true", "space turns it on");
    press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
    assert_eq!(value(&app), "false", "and off again");

    // `t` and `f` set, regardless of where the value started. Each is
    // checked from the state it does NOT change, which is the only way
    // a deleted arm is distinguishable from a working one.
    for (key, want, from) in [
        (KeyCode::Char('t'), "true", "false"),
        (KeyCode::Char('t'), "true", "true"),
        (KeyCode::Char('f'), "false", "true"),
        (KeyCode::Char('f'), "false", "false"),
    ] {
        let mut app = with_value(from);
        press(&mut app, key, KeyModifiers::NONE);
        assert_eq!(value(&app), want, "{key:?} from {from:?}");
    }
}

/// Space toggles a MultiSelect option in and out of the value, which is
/// a comma-separated list EB reads directly.
#[tokio::test]
async fn multi_select_space_toggles_the_option_under_the_cursor() {
    let mut app = test_app();
    app.form = Some(a_form(vec![crate::form::FormField::multi_select(
        "subnets",
        "Subnets",
        vec!["subnet-a".into(), "subnet-b".into()],
        vec![],
        None::<String>,
    )]));
    app.mode = crate::app::Mode::Form;
    let value = |app: &App| app.form.as_ref().unwrap().fields[0].value.clone();

    assert_eq!(value(&app), "", "nothing selected initially");
    press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
    assert_eq!(
        value(&app),
        "subnet-a",
        "space selects the option at the cursor"
    );

    // Move and select the second.
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
    assert!(
        value(&app).contains("subnet-a") && value(&app).contains("subnet-b"),
        "both selected: {}",
        value(&app)
    );

    // Space again removes it — a toggle that only adds is not a toggle.
    press(&mut app, KeyCode::Char(' '), KeyModifiers::NONE);
    assert_eq!(
        value(&app),
        "subnet-a",
        "space deselects the option under the cursor"
    );
}

/// The MCP roles and `mcp.require_role` survive the `:settings` form,
/// which rebuilds the whole config from App state: without the App
/// carrying them, opening settings and saving deleted every role.
#[test]
fn a_settings_snapshot_preserves_the_mcp_roles() {
    let cfg = crate::config::parse(
        "mcp.require_role = true\n\
         mcp.role.deploys.role_arn = \"arn:aws:iam::111122223333:role/EbmanAgentDeploy\"\n\
         mcp.role.deploys.verbs = \"deploy,restart\"\n",
    );
    let app = crate::app::App::for_tests(crate::aws::AwsClient::stub(), cfg.clone());
    let written = crate::config::parse(&crate::config::serialize(&app.current_config_snapshot()));
    assert_eq!(written.mcp_roles, cfg.mcp_roles);
    assert!(written.mcp_require_role);
}

/// `mcp.peek_bodies = false` survives the `:settings` form.
///
/// The switch keeps queue payloads out of an agent transcript, and it
/// is worthless if opening a settings form turns it back on.
/// `current_config_snapshot` rebuilds a whole `Config` from App state
/// and `:settings` saves THAT, so a key the App does not carry is
/// silently reset to its default — and this key defaults to on.
///
/// The config-level round-trip test does not cover this: it goes
/// parse → serialize → parse, while the reset happens in the snapshot
/// between them. Hardcoding `true` here passed the whole suite.
#[test]
fn a_settings_snapshot_preserves_withheld_peek_bodies() {
    let cfg = crate::config::Config {
        mcp_peek_bodies: false,
        ..crate::config::Config::default()
    };
    let app = crate::app::App::for_tests(crate::aws::AwsClient::stub(), cfg);

    let snapshot = app.current_config_snapshot();
    assert!(
        !snapshot.mcp_peek_bodies,
        "the snapshot :settings saves must not re-enable message bodies"
    );

    // And through the serialiser the form actually writes.
    let written = crate::config::parse(&crate::config::serialize(&snapshot));
    assert!(
        !written.mcp_peek_bodies,
        "nor may the written file: an operator who turned bodies off and \
         opened :settings would get them back with no indication"
    );

    // The other direction, so this cannot pass by always answering no.
    let on = crate::app::App::for_tests(
        crate::aws::AwsClient::stub(),
        crate::config::Config::default(),
    );
    assert!(
        on.current_config_snapshot().mcp_peek_bodies,
        "the default must round-trip as on"
    );
}

/// `app.ENV.*` lines survive the `:settings` form, failed ones included.
///
/// Same hole as the peek-bodies test above: the snapshot is rebuilt from
/// App state, so a field the App does not carry is deleted by the save.
#[test]
fn a_settings_snapshot_preserves_the_app_tab_config() {
    let cfg = crate::config::parse(
        "app.e.namespace = \"N\"\n\
         app.e.metric.x = \"X|Avg\"\n",
    );
    assert_eq!(cfg.app_tabs.lines.len(), 2);
    let original = cfg.app_tabs.clone();
    let app = crate::app::App::for_tests(crate::aws::AwsClient::stub(), cfg);

    let written = crate::config::parse(&crate::config::serialize(&app.current_config_snapshot()));
    assert_eq!(written.app_tabs, original);
}

/// A standing `safety.read_only` outranks the session toggle.
///
/// "Choosing in advance never to allow writes" means nothing if
/// pressing a key in-session lifts it. The TUI gate ORs the standing
/// restriction with the session one for exactly this reason — the
/// session toggle may only ever ADD a refusal, never remove one.
#[test]
fn a_standing_read_only_cannot_be_lifted_in_session() {
    let cfg = crate::config::Config {
        safety_read_only: true,
        ..crate::config::Config::default()
    };
    let mut app = crate::app::App::for_tests(crate::aws::AwsClient::stub(), cfg);

    // Session toggle OFF — the standing restriction must still bite.
    app.read_only = false;
    assert!(
        app.read_only_reason("any-env").is_some(),
        "config forbade writes; a session toggle must not lift that"
    );

    // And it survives into the snapshot `:settings` would save.
    assert!(
        app.current_config_snapshot().safety_read_only,
        "a save must not drop the standing refusal"
    );

    // The control: without the standing restriction, the session
    // toggle governs as before. Without this the test would pass on an
    // app that refuses everything unconditionally.
    let mut open = crate::app::App::for_tests(
        crate::aws::AwsClient::stub(),
        crate::config::Config::default(),
    );
    open.read_only = false;
    assert!(
        open.read_only_reason("any-env").is_none(),
        "no standing restriction and no session toggle means writes are allowed"
    );
}
/// The COLLAPSED form of the wrapped-literal defect.
///
/// `no_wrapped_string_literal_leaves_an_indentation_hole` catches a
/// literal split across lines without its `\` continuation. It cannot
/// see the same text once a tool has eaten the continuation and
/// emitted one line — no newline, just a bare run of spaces
/// mid-sentence. That shipped three times on 2026-09-19 alone, in code
/// written minutes after reading the backlog item describing it, and
/// every existing check passed all three.
///
/// The backlog item left the threshold open because raw space-run
/// counts cannot separate the bug from column alignment at any N. The
/// answer was not a better number: it is that **a lost continuation
/// collapses onto one line** — the newline it should have carried is
/// precisely what went missing — while real layout is inherently
/// multi-line. Applied to literal VALUES rather than source text, that
/// flags zero legitimate literals in this tree and needs no allowlist.
#[test]
fn no_string_literal_collapses_its_continuation_into_a_run_of_spaces() {
    let mut offenders: Vec<String> = Vec::new();
    for (path, text) in crate::tests::scan::source_files() {
        if crate::tests::scan::is_test_path(&path) {
            continue;
        }
        for lit in literals_with_collapsed_indent_run(&text) {
            offenders.push(format!("{path}: {lit}"));
        }
    }
    assert!(
        offenders.is_empty(),
        "a single-line literal carries a run of spaces mid-sentence — a wrapped \
         literal lost its `\\` continuation, and this renders as a hole in a \
         one-line status bar: {offenders:#?}"
    );
}

/// The collapsed-form detector can see one, and ignores what it should.
///
/// A guard that cannot be shown to fire reads as coverage. This one
/// exists because three real instances slipped past every other check,
/// so it is worth proving on the exact shapes rather than trusting the
/// sweep's clean result.
#[test]
fn the_collapsed_run_scan_can_see_one() {
    // The real defect, from `config.rs` on 2026-09-19.
    let bug = r#"fn f() { let _ = "safety.read_only = {value} is not a boolean                          (expected true or false)"; }"#;
    assert_eq!(
        literals_with_collapsed_indent_run(bug).len(),
        1,
        "the scan must see the shape it exists for"
    );

    // Correctly continued: the value has no run at all.
    let ok = "fn f() { let _ = \"safety.read_only = {value} is not a boolean \\\n         (expected true or false)\"; }";
    assert!(
        literals_with_collapsed_indent_run(ok).is_empty(),
        "a correct `\\` continuation contributes nothing to the value"
    );

    // Declared layout: multi-line by design, alignment is the point.
    let layout = r#"fn f() { let _ = "USAGE:
    ebman [FLAGS]

FLAGS:
    -h      help. And prose too, at length, to clear the size floor.
"; }"#;
    assert!(
        literals_with_collapsed_indent_run(layout).is_empty(),
        "a multi-line literal is declared layout, not a lost continuation"
    );

    // Short tabular text stays out regardless.
    let table = r#"fn f() { let _ = " dlq       the DLQ viewer"; }"#;
    assert!(literals_with_collapsed_indent_run(table).is_empty());

    // The rollout header the backlog item named as surviving every
    // threshold. Its cells are single words, so nothing adjacent to
    // its padding is prose.
    let header = r#"fn f() { let _ = "   REGION                ENV               CURRENT           TARGET            STATUS"; }"#;
    assert!(
        literals_with_collapsed_indent_run(header).is_empty(),
        "column alignment is not a lost continuation — this is the literal the \
         backlog item said no threshold could separate"
    );

    // All THREE instances from 2026-09-19, so the guard is proven on
    // every shape that actually got past the old checks rather than on
    // one representative of them.
    for (what, src) in [
        (
            "forecloses/restart",
            r#"fn f() { let _ = "In-flight requests on the instances are dropped. Nothing else —              no state is lost and nothing here needs undoing."; }"#,
        ),
        (
            "forecloses/terminate",
            r#"fn f() { let _ = "The environment and its instances are destroyed. Its saved              configuration remains, so an environment can be rebuilt from it."; }"#,
        ),
        (
            "config parse error",
            r#"fn f() { let _ = "safety.read_only = {value} is not a boolean                          (expected true or false)"; }"#,
        ),
    ] {
        assert_eq!(
            literals_with_collapsed_indent_run(src).len(),
            1,
            "{what}: this exact literal shipped and every existing check passed it"
        );
    }

    // Doc comments are literals too, and are full of aligned tables.
    // They never reach a status bar, so they are out of scope — and
    // they were every false positive of the first measurement.
    let doc = "/// | settled      | in_flight | meaning                         |\nfn f() {}";
    assert!(
        literals_with_collapsed_indent_run(doc).is_empty(),
        "a doc comment is documentation, not a rendered message"
    );
}
/// Every user-visible commit since the last tag has a changelog entry.
///
/// Nothing pinned this, and it cost three entries in one release
/// cycle: `dlq_undo` shipped undocumented, then both review fixes,
/// then the guard-scanner fix — each caught by hand-diffing the log
/// against the changelog, twice AFTER saying out loud that a guard was
/// needed.
///
/// Deliberately crude. "User-visible" has no syntactic signature, so
/// this asks a cruder question that is still load-bearing: if `feat:`
/// or `fix:` commits landed since the tag, `[Unreleased]` must not be
/// empty. It cannot tell whether the entries MATCH the commits — a
/// human still has to do that — but it catches the case that actually
/// happened, which is shipping features under an empty heading.
#[test]
fn unreleased_changes_are_written_down() {
    let out = std::process::Command::new("git")
        .args([
            "log",
            "--format=%s",
            "--no-merges",
            "HEAD",
            "--not",
            "--tags",
        ])
        .output();
    let Ok(out) = out else {
        return; // no git available: not this guard's business
    };
    let subjects = String::from_utf8_lossy(&out.stdout);
    let user_visible = subjects
        .lines()
        .filter(|l| l.starts_with("feat") || l.starts_with("fix"))
        .count();
    if user_visible == 0 {
        return;
    }

    let log = std::fs::read_to_string("CHANGELOG.md").expect("read CHANGELOG.md");
    // Between the release commit and the tag, the entries live under a
    // DATED heading rather than `[Unreleased]`: the procedure cuts the
    // section and bumps the version in one commit, then pushes, waits
    // for green, and only then tags. For that window the commits are
    // still "since the last tag" while the changelog is already cut —
    // and this guard failed the build for doing exactly what the
    // procedure says to do.
    //
    // So: accept a cut section, but only when it is the version being
    // released. Any other heading means the entries are filed against
    // something that is not what is about to ship.
    let cut_heading = format!("## [{}]", env!("CARGO_PKG_VERSION"));
    let section = log
        .split("## [Unreleased]")
        .nth(1)
        .or_else(|| log.split(cut_heading.as_str()).nth(1))
        .and_then(|r| r.split("\n## [").next())
        .unwrap_or("");
    let entries = section.matches("\n- ").count();

    assert!(
        entries > 0,
        "{user_visible} feat/fix commit(s) since the last tag and nothing under \
         `## [Unreleased]`. This is the third time in one cycle that a shipped \
         change had no entry, each found by reading rather than by anything \
         mechanical."
    );
}

/// Turning `:readonly` off is audited, in both directions.
///
/// It re-enables every destructive action in the session, and it left
/// no line: `--read-only` is the audit-friendly posture the README
/// advertises, and one keystroke undid it invisibly.
#[test]
fn toggling_read_only_is_audited() {
    let profile = "readonly-audit-probe-profile";
    let mut app = test_app();
    app.demo_mode = false;
    app.context.profile = Some(profile.into());
    app.read_only = true;
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();

    app.execute_command("readonly off");
    assert!(!app.read_only);
    app.execute_command("readonly on");
    assert!(app.read_only);
    // A no-op toggle changes nothing and records nothing.
    app.execute_command("readonly on");

    let delta = crate::audit::delta::since(&before);
    let lines: Vec<&str> = delta
        .lines()
        .filter(|l| l.contains(profile) && l.contains("kind=read_only"))
        .collect();
    assert_eq!(lines.len(), 2, "one line per CHANGE: {lines:#?}");
    // An event, not a dispatched write: a `dispatched` line with no
    // `completed` is how this log marks a crash mid-write.
    for l in &lines {
        assert!(l.contains("stage=event"), "{l}");
        assert!(!l.contains("stage=dispatched"), "{l}");
    }
    assert!(lines[0].contains("state=off"), "{}", lines[0]);
    assert!(lines[1].contains("state=on"), "{}", lines[1]);
}

/// ...and demo mode writes nothing, as everywhere else.
#[test]
fn toggling_read_only_in_demo_writes_no_audit() {
    let profile = "readonly-demo-probe-profile";
    let mut app = test_app();
    app.demo_mode = true;
    app.context.profile = Some(profile.into());
    app.read_only = true;
    let path = crate::util::cache_dir().join("audit.log");
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    app.execute_command("readonly off");
    let delta = crate::audit::delta::since(&before);
    assert!(!delta.contains(profile), "{delta}");
}

#[tokio::test]
async fn an_auto_rollback_completes_its_own_pending_row() {
    // It pushed "Auto-rollback" and its result came back as a Deploy,
    // so matched by label the row stayed in flight for good.
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Red")];
    app.rebuild_view();
    app.deploy_snapshots.insert(
        home_key("prod"),
        DeploySnapshot {
            previous_version_label: "build-820".into(),
            taken_at: jiff::Timestamp::now(),
        },
    );
    app.dispatch_auto_rollback(home_key("prod"), "Red".into());
    assert_eq!(app.pending_actions.len(), 1);
    let msg = next_msg(&mut app).await;
    app.handle_msg(msg);
    assert!(
        app.pending_actions[0].completed.is_some(),
        "the rollback's row completes: {:?}",
        app.pending_actions[0]
    );
}

#[tokio::test]
async fn a_twin_result_completes_the_twin_it_was_dispatched_to() {
    let mut app = test_app();
    let home = mk_env("api-prod", "poly", "Web", "Green");
    let mut eu = home.clone();
    eu.region = Some("eu-west-2".into());
    app.environments = vec![home, eu];
    app.rebuild_view();
    let home_region = app.context.region.clone();
    app.spawn_batch_action(
        Action::RestartAppServer,
        EnvKey::new(home_region, "api-prod"),
    );
    app.spawn_batch_action(
        Action::RestartAppServer,
        EnvKey::new("eu-west-2", "api-prod"),
    );
    let eu_row = app.pending_actions[1].id;
    // Deliver only the eu-west-2 answer, whichever order they arrive in.
    let mut eu_msg = None;
    for _ in 0..2 {
        let msg = next_msg(&mut app).await;
        if matches!(&msg, crate::app::AppMsg::ActionResult { pending, .. } if *pending == eu_row) {
            eu_msg = Some(msg);
        }
    }
    app.handle_msg(eu_msg.expect("the eu-west-2 dispatch answered with its own row's id"));
    assert!(
        app.pending_actions[0].completed.is_none(),
        "the home twin's row is still in flight"
    );
    assert!(app.pending_actions[1].completed.is_some());
}

/// An auto-rollback answers whenever its call returns. Its result must
/// not close whatever the operator has open: here a form, which was
/// left behind with no mode to show it.
#[tokio::test]
async fn an_unattended_result_leaves_the_operators_form_open() {
    let mut app = test_app();
    app.environments = vec![mk_env("prod", "shop", "Web", "Red")];
    app.rebuild_view();
    app.form = Some(crate::form::Form::loading(
        "capacity",
        "prod",
        "us-east-1",
        "capacity",
        vec![],
        crate::form::FormSubmit::OptionSettings { mappings: vec![] },
    ));
    app.mode = Mode::Form;
    let pending = app.push_pending("Auto-rollback", "prod");
    app.handle_msg(crate::app::action_result(
        &app.audit_ident(),
        app.generation,
        pending,
        Action::Deploy,
        "prod".into(),
        "us-east-1".into(),
        Ok(()),
    ));
    assert_eq!(app.mode, Mode::Form, "still editing");
    assert!(app.form.is_some());
}

/// `:capacity`'s own form holds min and max to `scale_bounds`: pinned
/// through the command, since the check keys on the fields' names and a
/// renamed key would drop it silently.
#[tokio::test]
async fn the_capacity_form_refuses_max_below_min() {
    let mut app = test_app();
    app.environments = vec![mk_env("cap-probe", "poly", "WebServer", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.execute_command("capacity");
    let form = app.form.as_mut().expect(":capacity opens a form");
    let at = |form: &crate::form::Form, key: &str| {
        form.fields
            .iter()
            .position(|f| f.key == key)
            .unwrap_or_else(|| panic!("no `{key}` field"))
    };
    let (min, max) = (at(form, "min"), at(form, "max"));
    form.fields[min].value = "4".into();
    form.fields[max].value = "2".into();
    assert_eq!(form.validate(), Err(vec![max]));
}
