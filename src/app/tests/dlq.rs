//! The DLQ browser and its redrive path.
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
fn app_rollup_worker_dlq_alert_counts() {
    let envs = vec![crate::aws::Environment {
        name: "worker-prod".into(),
        application: "wapp".into(),
        status: "Ready".into(),
        health: "Green".into(),
        platform: "Java 17".into(),
        solution_stack: String::new(),
        platform_version: String::new(),
        tier: "Worker".into(),
        cname: String::new(),
        version_label: String::new(),
        arn: None,
        updated: None,
        id: None,
        region: None,
    }];
    let mut dlq: HashMap<String, i64> = HashMap::new();
    dlq.insert("worker-prod".into(), 7);
    let r = crate::app::app_rollup(&envs, "wapp", |e| dlq.get(&e.name).copied().unwrap_or(0));
    // EB calls it Green; ebman flags it because the DLQ is non-empty.
    assert_eq!(r.env_count, 1);
    assert_eq!(r.red_count, 0, "EB health stays Green");
    assert_eq!(
        r.worker_dlq_alerts, 1,
        "worker env with DLQ depth > 0 counts as alerting"
    );
}

#[test]
fn compute_red_alerts_counts_eb_red_and_worker_dlq() {
    use crate::aws::Environment;
    let mk = |name: &str, tier: &str, health: &str| Environment {
        name: name.into(),
        application: "poly".into(),
        status: "Ready".into(),
        health: health.into(),
        platform: "Java 17".into(),
        solution_stack: String::new(),
        platform_version: String::new(),
        tier: tier.into(),
        cname: String::new(),
        version_label: String::new(),
        arn: None,
        updated: None,
        id: None,
        region: None,
    };
    let envs = vec![
        mk("web-prod", "Web", "Green"),
        mk("web-red", "Web", "Red"),
        mk("worker-green-dlq", "Worker", "Green"),
        mk("worker-clean", "Worker", "Green"),
        mk("worker-red", "Worker", "Severe"),
    ];
    let mut dlq = std::collections::HashMap::new();
    dlq.insert("worker-green-dlq".to_string(), 3);
    dlq.insert("worker-clean".to_string(), 0);
    // EB-Red + DLQ-Red + EB-Red-on-worker = 3 alerts (worker-red counted once).
    assert_eq!(
        crate::app::compute_red_alerts(&envs, |e| dlq.get(&e.name).copied().unwrap_or(0)),
        3
    );
}

#[test]
fn compute_red_alerts_ignores_dlq_for_web_tier() {
    use crate::aws::Environment;
    let env = Environment {
        name: "web-prod".into(),
        application: "poly".into(),
        status: "Ready".into(),
        health: "Green".into(),
        platform: "Java 17".into(),
        solution_stack: String::new(),
        platform_version: String::new(),
        tier: "Web".into(),
        cname: String::new(),
        version_label: String::new(),
        arn: None,
        updated: None,
        id: None,
        region: None,
    };
    // Even with a spurious "web-prod" entry in dlq_depths, a Web env
    // never counts as DLQ-red. Belt-and-braces against a stale cache
    // entry surviving a tier change.
    let mut dlq = std::collections::HashMap::new();
    dlq.insert("web-prod".to_string(), 99);
    assert_eq!(
        crate::app::compute_red_alerts(&[env], |e| dlq.get(&e.name).copied().unwrap_or(0)),
        0
    );
}

#[test]
fn compute_red_alerts_zero_dlq_is_not_alert_worthy() {
    use crate::aws::Environment;
    let env = Environment {
        name: "worker-clean".into(),
        application: "poly".into(),
        status: "Ready".into(),
        health: "Green".into(),
        platform: "Java 17".into(),
        solution_stack: String::new(),
        platform_version: String::new(),
        tier: "Worker".into(),
        cname: String::new(),
        version_label: String::new(),
        arn: None,
        updated: None,
        id: None,
        region: None,
    };
    let mut dlq = std::collections::HashMap::new();
    dlq.insert("worker-clean".to_string(), 0);
    assert_eq!(
        crate::app::compute_red_alerts(&[env], |e| dlq.get(&e.name).copied().unwrap_or(0)),
        0
    );
}

#[tokio::test]
async fn worker_queue_fetch_error_keeps_previous_dlq_depth() {
    // 0.27 fix: a failed fetch must not clear the env's alert —
    // the old clear-and-rebuild dropped it every errored tick.
    let mut app = test_app();
    app.handle_msg(AppMsg::WorkerQueueCheck {
        gen: app.generation,
        round: 0,
        results: vec![(home_key("wk-prod"), Ok(Some(7)))],
    });
    assert_eq!(app.caches.worker_dlq.get(&home_key("wk-prod")), Some(&7));
    // Fetch error → depth survives, marked stale.
    app.handle_msg(AppMsg::WorkerQueueCheck {
        gen: app.generation,
        round: 0,
        results: vec![(home_key("wk-prod"), Err("AccessDenied".into()))],
    });
    assert_eq!(
        app.caches.worker_dlq.get(&home_key("wk-prod")),
        Some(&7),
        "error must not read as 'no DLQ'"
    );
    assert!(app.caches.worker_dlq.is_stale(&home_key("wk-prod")));
    // Successful re-check clears the staleness.
    app.handle_msg(AppMsg::WorkerQueueCheck {
        gen: app.generation,
        round: 0,
        results: vec![(home_key("wk-prod"), Ok(Some(3)))],
    });
    assert!(!app.caches.worker_dlq.is_stale(&home_key("wk-prod")));
    assert_eq!(app.caches.worker_dlq.get(&home_key("wk-prod")), Some(&3));
    // Genuine no-DLQ → cleared; fresh depth → updated.
    app.handle_msg(AppMsg::WorkerQueueCheck {
        gen: app.generation,
        round: 0,
        results: vec![(home_key("wk-prod"), Ok(None))],
    });
    assert!(app.caches.worker_dlq.get(&home_key("wk-prod")).is_none());
    // ...and recorded as KNOWN to have no DLQ, which a never-checked
    // env is not: lint needs the difference (EBL011).
    assert!(app.caches.worker_dlq.is_absent(&home_key("wk-prod")));
    app.handle_msg(AppMsg::WorkerQueueCheck {
        gen: app.generation,
        round: 0,
        results: vec![(home_key("wk-prod"), Ok(Some(1)))],
    });
    assert!(
        !app.caches.worker_dlq.is_absent(&home_key("wk-prod")),
        "a DLQ that appears is no longer absent"
    );
}

#[tokio::test]
async fn render_dlq_depth_tints_the_ready_pill_amber() {
    // A Worker env that EB reports Green but whose DLQ has messages
    // gets its `Ready` pill rendered in health_yellow — the row-level
    // "this isn't actually fine" signal. Differential: same env with
    // an empty DLQ shows no amber pill.
    let mut app = test_app();
    app.environments = vec![mk_env("worker-x", "poly", "Worker", "Green")];
    app.rebuild_view();
    app.table_state.select(None);
    let theme = app.theme.clone();

    let clean = render_buf(&mut app, 140, 30);
    let clean_amber = count_fg(&clean, theme.health_yellow);

    app.caches.worker_dlq.set(home_key("worker-x"), 12);
    let backed_up = render_buf(&mut app, 140, 30);
    let dlq_amber = count_fg(&backed_up, theme.health_yellow);

    assert!(
        dlq_amber > clean_amber,
        "a non-empty DLQ should add amber (Ready-pill) cells \
             (dlq={dlq_amber}, clean={clean_amber})"
    );
}

#[tokio::test]
async fn dlq_destructive_operations_are_refused_in_read_only_mode() {
    // Purge and replay are irreversible and driven from the DLQ
    // viewer's keymap rather than a `:command`, so the command-level
    // property tests above never reach them.
    /// One destructive DLQ handler, driven from the viewer's keymap.
    type DlqOp = fn(&mut App);
    let cases: Vec<(&str, DlqOp)> = vec![
        ("purge", |app: &mut App| {
            app.spawn_dlq_purge("api-prod".into(), "https://sqs/q-dlq".into())
        }),
        ("replay", |app: &mut App| app.spawn_dlq_replay_batch(vec![])),
        ("resend", |app: &mut App| app.spawn_dlq_resend_selected()),
        ("delete", |app: &mut App| app.spawn_dlq_delete_one("m-1")),
    ];
    for (name, op) in cases {
        let mut app = read_only_app_with_env();
        // `replay`/`resend`/`delete` read the env from DLQ state and
        // return early without it, so they'd never reach the gate.
        app.dlq = Some(open_dlq_state("api-prod"));
        op(&mut app);
        let err = app.error_message.as_deref().unwrap_or_default();
        assert!(
            err.contains("read-only mode"),
            "DLQ {name} was not refused — got {err:?}"
        );
    }
}

#[tokio::test]
async fn dlq_destructive_operations_honour_a_per_env_pin() {
    let mut app = read_only_app_with_env();
    app.read_only = false;
    app.cfg.safety_envs.insert("api-prod".into(), true);
    app.spawn_dlq_purge("api-prod".into(), "https://sqs/q-dlq".into());
    let err = app.error_message.as_deref().unwrap_or_default();
    assert!(err.contains("safety.envs"), "got {err:?}");
}

// --- per-row work goes to the row's region -----------------------------

#[tokio::test]
async fn detail_and_why_and_dlq_use_the_rows_own_region() {
    // Under a multi-region fan-out the selected row is routinely in
    // some other region, but every per-row background fetch used
    // `self.aws`, whose region is `context.region`. Detail showed the
    // environment's name beside the home region's instances, metrics,
    // events and alarms — wrong data wearing the right label.
    let mut app = test_app();
    let mut env = mk_env("api-prod", "poly", "Web", "Green");
    env.region = Some("eu-west-2".into());
    app.environments = vec![env.clone()];
    app.rebuild_view();
    app.table_state.select(Some(0));
    assert_eq!(app.context.region, "us-east-1", "home region differs");

    // The lookup all four accessors share.
    assert_eq!(app.region_for(&env), "eu-west-2");

    app.open_detail();
    assert_eq!(
        app.detail_client().region_for_tests(),
        "eu-west-2",
        "Detail must fetch from where the environment actually is"
    );
    // Through the real path: Detail's Queue tab records the row's region
    // on the viewer. Demo mode keeps the viewer's first peek off AWS.
    {
        let d = app.detail.as_mut().expect("detail open");
        d.tabs = vec![crate::app::DetailTab::Queue];
        d.tab_idx = 0;
        d.queues.dlq_url = Some("https://sqs/q-dlq".into());
    }
    app.demo_mode = true;
    app.open_dlq();
    app.demo_mode = false;
    assert_eq!(
        app.dlq.as_ref().map(|d| d.region.as_str()),
        Some("eu-west-2")
    );
    // The viewer keeps it once the row is gone.
    app.environments.clear();
    app.view.invalidate();
    app.rebuild_view();
    assert_eq!(
        app.dlq_client().region_for_tests(),
        "eu-west-2",
        "an SQS queue URL doesn't even exist in the home region"
    );
}

// --- render smoke for the screens the ui.rs split moved -----------------
//
// Measured after the split: `draw_dlq`, `draw_shell` and `draw_events`
// could each be replaced with `return;` and all 1,098 tests still
// passed. Three whole screens with no render coverage — and they are
// the ones an operator reaches during an incident, which is when a
// panic or a blank pane costs most. These are smoke tests, not
// golden-frame tests: they assert the screen draws and puts its own
// identifying content on the buffer.
//
// All three are covered now. `draw_shell` was left out at first on the
// belief that it needed a real PTY; it does not, and that belief was
// recorded twice without being checked. Each test was verified by
// stubbing its screen out and confirming the test fails.

#[tokio::test]
async fn the_dlq_viewer_renders_its_messages() {
    let mut app = test_app();
    app.environments = vec![mk_env("wk-prod", "poly", "Worker", "Green")];
    app.rebuild_view();
    app.table_state.select(Some(0));
    app.dlq = Some(crate::app::DlqState {
        messages: vec![crate::aws::QueueMessage {
            id: "MSG-CANARY-1".into(),
            attributes: Vec::new(),
            receipt_handle: "rh".into(),
            body: "poison pill payload".into(),
            receive_count: 7,
            sent_at: None,
            task: None,
        }],
        ..crate::app::DlqState::open(
            "wk-prod".into(),
            "us-east-1".into(),
            "https://sqs.eu-west-2.amazonaws.com/1/awseb-main".into(),
            "https://sqs.eu-west-2.amazonaws.com/1/awseb-main-dlq".into(),
            crate::app::QueueView::Dlq,
        )
    });
    app.mode = crate::app::Mode::Dlq;

    let out = render(&mut app, 150, 30);
    assert!(
        out.contains("MSG-CANARY-1"),
        "the message id renders:\n{out}"
    );
    assert!(out.contains("wk-prod"), "and the env it belongs to:\n{out}");
}

#[tokio::test]
async fn the_embedded_shell_pane_renders_its_transcript() {
    // This one was recorded twice as "needs a PTY, can't test". That was
    // wrong: `ShellSession`'s `writer` / `master` / `child` are all
    // `Option` precisely so `--demo` can build a session with no
    // subprocess, and `resize` is a no-op when `master` is `None`. So
    // the pane renders perfectly well in a test — the blocker was a
    // guess that never got checked.
    let mut app = test_app();
    let shell = crate::shell::ShellSession::demo(
        "i-0canary123".into(),
        "$ systemctl status web\nactive (running)\n",
        28,
        140,
    );
    // `demo` parks the transcript in the typewriter, not the parser —
    // the run loop drains it a couple of characters per frame. Drain it
    // fully here so the assertion is about the render, not the pacing.
    for _ in 0..500 {
        shell.tick_demo_typer();
    }
    shell.resize(28, 140);
    app.current_shell = Some(Box::new(shell));
    app.mode = crate::app::Mode::Shell;

    let out = render(&mut app, 150, 30);
    assert!(
        out.contains("i-0canary123"),
        "the pane titles itself with the instance it is attached to:\n{out}"
    );
    assert!(
        out.contains("F12 detach"),
        "and keeps the detach hint visible — it is the way out:\n{out}"
    );
    assert!(
        out.contains("active (running)"),
        "vt100 screen contents reach the ratatui buffer:\n{out}"
    );
}

// ── mutation-sweep triage, 2026-08-26 ────────────────────────────────
//
// `app/msg.rs`'s DLQ handlers carried eleven survivors between them.
// They are worth the attention because the DLQ view is the one place
// where a keystroke destroys a message: `x` deletes the *selected* row
// and `p` purges the queue. A cursor pointing at the wrong row, or a
// result from the wrong env landing in the view, is a real hazard
// rather than a cosmetic one.

fn msg(id: &str) -> crate::aws::QueueMessage {
    crate::aws::QueueMessage {
        id: id.into(),
        attributes: Vec::new(),
        receipt_handle: format!("rh-{id}"),
        body: "{}".into(),
        receive_count: 1,
        sent_at: None,
        task: None,
    }
}

/// A peek result belongs to the env and the queue it was launched for.
#[tokio::test]
async fn dlq_messages_from_another_env_or_queue_are_dropped() {
    use crate::app::AppMsg;

    let armed = || {
        let mut app = test_app();
        app.dlq = Some(open_dlq_state("api-prod"));
        app
    };
    let ids = |app: &App| -> Vec<String> {
        app.dlq
            .as_ref()
            .unwrap()
            .messages
            .iter()
            .map(|m| m.id.clone())
            .collect()
    };

    // Baseline: the right env and the currently-viewed queue apply.
    let mut app = armed();
    let ticket = app.dlq.as_mut().unwrap().fetch.begin();
    app.handle_msg(AppMsg::DlqMessages {
        gen: app.generation,
        env_name: "api-prod".into(),
        queue_url: "https://sqs/q-dlq".into(),
        ticket,
        result: Ok(vec![msg("new-1"), msg("new-2")]),
    });
    assert_eq!(
        ids(&app),
        vec!["new-1", "new-2"],
        "the matching peek applies"
    );

    // Another env's peek must not land in this view.
    let mut app = armed();
    let ticket = app.dlq.as_mut().unwrap().fetch.begin();
    app.handle_msg(AppMsg::DlqMessages {
        gen: app.generation,
        env_name: "worker-prod".into(),
        queue_url: "https://sqs/q-dlq".into(),
        ticket,
        result: Ok(vec![msg("wrong-env")]),
    });
    assert_eq!(ids(&app), vec!["m-1"], "another env's messages were shown");

    // A peek that raced an `m`-toggle: right env, but the main queue
    // while the DLQ is being viewed.
    let mut app = armed();
    let ticket = app.dlq.as_mut().unwrap().fetch.begin();
    app.handle_msg(AppMsg::DlqMessages {
        gen: app.generation,
        env_name: "api-prod".into(),
        queue_url: "https://sqs/q".into(),
        ticket,
        result: Ok(vec![msg("main-queue")]),
    });
    assert_eq!(
        ids(&app),
        vec!["m-1"],
        "the main queue's messages were shown in the DLQ view"
    );
}

/// A peek that read the queue before a delete landed does not put the
/// deleted message back.
///
/// A refresh (`^R`) still in flight when the operator deletes a message
/// answers with a page taken before the delete. It was the latest peek,
/// so it landed, and the message came back with a receipt handle AWS
/// would reject. The viewer now drops what it removed meanwhile from
/// that page, and a purge drops the page. It does not peek again: a
/// second receive racing the first sees only what the first did not
/// hold invisible, and lands a thin or empty page.
#[tokio::test]
async fn a_late_peek_does_not_bring_back_a_deleted_message() {
    use crate::app::{AppMsg, DlqOp};

    let mut app = test_app();
    app.dlq = Some(open_dlq_state("api-prod"));
    let answer = |app: &mut App, ticket, ids: &[&str]| {
        let gen = app.generation;
        app.handle_msg(AppMsg::DlqMessages {
            gen,
            env_name: "api-prod".into(),
            queue_url: "https://sqs/q-dlq".into(),
            ticket,
            result: Ok(ids.iter().map(|id| msg(id)).collect()),
        });
    };
    let landed = |app: &mut App, op: DlqOp| {
        let gen = app.generation;
        app.handle_msg(AppMsg::DlqActionResult {
            gen,
            key: EnvKey::new("us-east-1", "api-prod"),
            result: Ok(op),
        });
    };
    let deleted = |id: &str| DlqOp::Deleted {
        message_id: id.into(),
    };
    let ids = |app: &App| -> Vec<String> {
        let dlq = app.dlq.as_ref().unwrap();
        dlq.messages.iter().map(|m| m.id.clone()).collect()
    };
    let in_flight = |app: &App| app.dlq.as_ref().unwrap().fetch.ticket_in_flight();

    // No peek in flight: the delete asks nothing.
    landed(&mut app, deleted("m-1"));
    assert!(ids(&app).is_empty());
    assert_eq!(in_flight(&app), None, "a delete alone must not peek");

    // A refresh in flight, then each op that removes one message: the
    // refresh's page lands without it, and nothing peeks again.
    for op in [
        deleted("m-2"),
        DlqOp::Resent {
            message_id: "m-2".into(),
        },
    ] {
        let label = format!("{op:?}");
        app.dlq.as_mut().unwrap().messages = vec![msg("m-2"), msg("m-4")];
        app.spawn_dlq_fetch();
        let refresh = in_flight(&app).expect("the refresh is in flight");
        landed(&mut app, op);
        assert_eq!(in_flight(&app), Some(refresh), "{label}: peeked again");
        answer(&mut app, refresh, &["m-2", "m-4"]);
        assert_eq!(
            ids(&app),
            ["m-4"],
            "{label}: the refresh's page brought the message back"
        );
        // And only that page: the next peek reads after the op.
        app.spawn_dlq_fetch();
        let next = in_flight(&app).unwrap();
        answer(&mut app, next, &["m-2"]);
        assert_eq!(ids(&app), ["m-2"], "{label}: a later page is not filtered");
    }

    // A message resent with no peek in flight, failing again and
    // redriven back under the same id: the next peek shows it.
    app.dlq.as_mut().unwrap().messages = vec![msg("m-6")];
    landed(
        &mut app,
        DlqOp::Resent {
            message_id: "m-6".into(),
        },
    );
    app.spawn_dlq_fetch();
    let next = in_flight(&app).unwrap();
    answer(&mut app, next, &["m-6"]);
    assert_eq!(ids(&app), ["m-6"], "a redriven message is hidden");

    // A purge during a refresh: the refresh's page is all gone.
    app.dlq.as_mut().unwrap().messages = vec![msg("m-5")];
    app.spawn_dlq_fetch();
    let refresh = in_flight(&app).unwrap();
    landed(
        &mut app,
        DlqOp::Purged {
            queue_url: "https://sqs/q-dlq".into(),
        },
    );
    assert_eq!(in_flight(&app), None, "a purge does not peek again");
    answer(&mut app, refresh, &["m-5"]);
    assert!(
        ids(&app).is_empty(),
        "the purged page came back: {:?}",
        ids(&app)
    );

    // A purge landing after an `m`-toggle: the main queue on screen, and
    // its peek, were not what was purged.
    app.dlq.as_mut().unwrap().viewing = crate::app::QueueView::Main;
    app.dlq.as_mut().unwrap().messages = vec![msg("main-1")];
    app.spawn_dlq_fetch();
    let main_peek = in_flight(&app).unwrap();
    landed(
        &mut app,
        DlqOp::Purged {
            queue_url: "https://sqs/q-dlq".into(),
        },
    );
    assert_eq!(ids(&app), ["main-1"], "the main queue's list was cleared");
    assert_eq!(
        in_flight(&app),
        Some(main_peek),
        "the main queue's peek was dropped"
    );
}

/// The cursor after a refetch. `x` deletes whatever the cursor points
/// at, so a cursor left past the end of a shorter page is the shape that
/// destroys the wrong message.
#[tokio::test]
async fn a_dlq_refetch_clamps_the_cursor_into_the_new_page() {
    use crate::app::AppMsg;

    let with_cursor = |at: Option<usize>| {
        let mut app = test_app();
        let mut dlq = open_dlq_state("api-prod");
        dlq.list_state.select(at);
        app.dlq = Some(dlq);
        app
    };
    let sel = |app: &App| app.dlq.as_ref().unwrap().list_state.selected();
    let fetch = |app: &mut App, n: usize| {
        let gen = app.generation;
        let ticket = app.dlq.as_mut().unwrap().fetch.begin();
        app.handle_msg(AppMsg::DlqMessages {
            gen,
            env_name: "api-prod".into(),
            queue_url: "https://sqs/q-dlq".into(),
            ticket,
            result: Ok((0..n).map(|i| msg(&format!("m{i}"))).collect()),
        });
    };

    // Cursor exactly at the new length is OUT of bounds — indices stop
    // at len - 1. This is the case `<=` would wave through.
    let mut app = with_cursor(Some(2));
    fetch(&mut app, 2);
    assert_eq!(sel(&app), Some(0), "a cursor at index == len must reset");

    // Well past the end.
    let mut app = with_cursor(Some(9));
    fetch(&mut app, 2);
    assert_eq!(sel(&app), Some(0));

    // A cursor validly inside the new page is KEPT — without this the
    // clamp could reset every time and still pass the cases above.
    let mut app = with_cursor(Some(1));
    fetch(&mut app, 3);
    assert_eq!(sel(&app), Some(1), "a valid cursor survives the refetch");

    // Nothing selected yet → row 0, so Enter/x/r are live immediately.
    let mut app = with_cursor(None);
    fetch(&mut app, 3);
    assert_eq!(sel(&app), Some(0));

    // An empty page has nothing to point at.
    let mut app = with_cursor(Some(1));
    fetch(&mut app, 0);
    assert_eq!(sel(&app), None, "an empty queue selects nothing");
}

/// A completed DLQ operation removes exactly the message it names.
#[tokio::test]
async fn a_dlq_op_removes_only_the_message_it_names() {
    use crate::app::{AppMsg, DlqOp};

    let armed = || {
        let mut app = test_app();
        let mut dlq = open_dlq_state("api-prod");
        dlq.messages = vec![msg("m-1"), msg("m-2"), msg("m-3")];
        app.dlq = Some(dlq);
        app
    };
    let ids = |app: &App| -> Vec<String> {
        app.dlq
            .as_ref()
            .unwrap()
            .messages
            .iter()
            .map(|m| m.id.clone())
            .collect()
    };

    for op in [
        DlqOp::Deleted {
            message_id: "m-2".into(),
        },
        DlqOp::Resent {
            message_id: "m-2".into(),
        },
    ] {
        let mut app = armed();
        app.handle_msg(AppMsg::DlqActionResult {
            gen: app.generation,
            key: home_key("api-prod"),
            result: Ok(op.clone()),
        });
        assert_eq!(
            ids(&app),
            vec!["m-1", "m-3"],
            "{op:?} must drop only its own message — inverting the retain \
             predicate would leave only that one"
        );
    }

    // Another env's result must not touch this view.
    let mut app = armed();
    app.handle_msg(AppMsg::DlqActionResult {
        gen: app.generation,
        key: home_key("worker-prod"),
        result: Ok(DlqOp::Purged {
            queue_url: "https://sqs/q-dlq".into(),
        }),
    });
    assert_eq!(
        ids(&app),
        vec!["m-1", "m-2", "m-3"],
        "wrong env purged the view"
    );

    // Nor a same-named env's in another region.
    let mut app = armed();
    app.handle_msg(AppMsg::DlqActionResult {
        gen: app.generation,
        key: EnvKey::new("eu-west-2", "api-prod"),
        result: Ok(DlqOp::Purged {
            queue_url: "https://sqs/q-dlq".into(),
        }),
    });
    assert_eq!(
        ids(&app),
        vec!["m-1", "m-2", "m-3"],
        "a same-named env's purge cleared this view"
    );

    // Purge clears everything.
    let mut app = armed();
    app.handle_msg(AppMsg::DlqActionResult {
        gen: app.generation,
        key: home_key("api-prod"),
        result: Ok(DlqOp::Purged {
            queue_url: "https://sqs/q-dlq".into(),
        }),
    });
    assert!(ids(&app).is_empty());
}

/// A partial replay is an error, not a success toast. `failures == 0`
/// flipped to `!=` reports every clean replay as a failure and every
/// failed one as clean.
#[tokio::test]
async fn a_replay_with_failures_reports_as_an_error() {
    use crate::app::{AppMsg, DlqOp};

    let replay = |count: usize, failures: usize| {
        let mut app = test_app();
        app.dlq = Some(open_dlq_state("api-prod"));
        app.handle_msg(AppMsg::DlqActionResult {
            gen: app.generation,
            key: home_key("api-prod"),
            result: Ok(DlqOp::Replayed { count, failures }),
        });
        app
    };

    let clean = replay(5, 0);
    assert!(
        clean
            .status_message
            .as_deref()
            .unwrap_or("")
            .contains("replayed 5"),
        "a clean replay is a status message: {:?}",
        clean.status_message
    );
    assert!(clean.error_message.is_none(), "and not an error");

    let partial = replay(5, 2);
    assert!(
        partial
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("2 failed"),
        "a partial replay is an error: {:?}",
        partial.error_message
    );
}

/// The type-the-env-name gate on a queue purge.
///
/// `KeyCode::Enter if dlq.purge_typed.text() == dlq.env_name` had all
/// three of its mutants survive the sweep, and one of them is the worst
/// single finding in it: `==` flipped to `!=` purges when the typed name
/// is WRONG and refuses when it is right. The other two bypass the gate
/// entirely (guard → true) or wedge it shut (guard → false).
///
/// `p` on a DLQ is not recoverable. Nothing was checking this.
#[tokio::test]
async fn a_purge_fires_only_when_the_typed_name_matches() {
    let armed = |typed: &str| {
        let mut app = test_app();
        let mut dlq = open_dlq_state("api-prod");
        dlq.confirm_purge = true;
        for c in typed.chars() {
            dlq.purge_typed.handle_key(crossterm::event::KeyEvent {
                code: KeyCode::Char(c),
                modifiers: KeyModifiers::NONE,
                kind: crossterm::event::KeyEventKind::Press,
                state: crossterm::event::KeyEventState::NONE,
            });
        }
        app.dlq = Some(dlq);
        app.mode = crate::app::Mode::Dlq;
        app
    };
    let still_confirming = |app: &App| app.dlq.as_ref().unwrap().confirm_purge;

    // The exact name dispatches: the confirm closes and the buffer clears.
    let mut app = armed("api-prod");
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    assert!(
        !still_confirming(&app),
        "typing the env name exactly must confirm the purge"
    );
    assert!(app.dlq.as_ref().unwrap().purge_typed.text().is_empty());

    // Anything else is a no-op that leaves the prompt up. A near-miss
    // is the realistic case — the operator meant to type it and didn't.
    for wrong in ["api-prod ", "api-pro", "API-PROD", "", "worker-prod"] {
        let mut app = armed(wrong);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(
            still_confirming(&app),
            "{wrong:?} is not the env name and must NOT purge"
        );
    }

    // Esc abandons the confirm and clears what was typed.
    let mut app = armed("api-pro");
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!still_confirming(&app), "Esc leaves the confirm");
    assert!(app.dlq.as_ref().unwrap().purge_typed.text().is_empty());
}

/// And the matching arm must actually reach the dispatch, not merely
/// clear the flag. A read-only env refuses at `deny_write`, which is
/// only reachable if `spawn_dlq_purge` was called at all — the same
/// wiring-vs-predicate distinction the rollout freeze needed.
#[tokio::test]
async fn a_confirmed_purge_reaches_the_write_gate() {
    let mut app = read_only_app_with_env();
    let mut dlq = open_dlq_state("api-prod");
    dlq.confirm_purge = true;
    for c in "api-prod".chars() {
        dlq.purge_typed.handle_key(crossterm::event::KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers::NONE,
            kind: crossterm::event::KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        });
    }
    app.dlq = Some(dlq);
    app.mode = crate::app::Mode::Dlq;

    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let msg = app.error_message.clone().unwrap_or_default();
    assert!(
        msg.contains("read-only") || msg.contains("refus"),
        "a confirmed purge must reach the write gate — a read-only env \
         should have refused it: {msg:?}"
    );
}

/// The single-message delete confirm: `y` / `Y` / `Enter` go ahead,
/// **anything else cancels**. The confirming arm was deletable, and the
/// cancel-on-anything-else behaviour is what makes a stray keypress safe.
#[tokio::test]
async fn a_delete_confirm_takes_yes_and_cancels_on_anything_else() {
    let armed = || {
        let mut app = read_only_app_with_env();
        let mut dlq = open_dlq_state("api-prod");
        dlq.confirm_delete_id = Some("m-1".into());
        app.dlq = Some(dlq);
        app.mode = crate::app::Mode::Dlq;
        app
    };

    for confirm in [KeyCode::Char('y'), KeyCode::Char('Y'), KeyCode::Enter] {
        let mut app = armed();
        press(&mut app, confirm, KeyModifiers::NONE);
        assert!(
            app.dlq.as_ref().unwrap().confirm_delete_id.is_none(),
            "{confirm:?} answers the confirm"
        );
        let msg = app.error_message.clone().unwrap_or_default();
        assert!(
            msg.contains("read-only") || msg.contains("refus"),
            "{confirm:?} must reach the write gate: {msg:?}"
        );
    }

    // Anything else cancels WITHOUT dispatching.
    for other in [KeyCode::Char('n'), KeyCode::Esc, KeyCode::Char('z')] {
        let mut app = armed();
        press(&mut app, other, KeyModifiers::NONE);
        assert!(
            app.dlq.as_ref().unwrap().confirm_delete_id.is_none(),
            "{other:?} clears the confirm"
        );
        assert!(
            app.error_message.is_none(),
            "{other:?} must not dispatch anything: {:?}",
            app.error_message
        );
    }
}

/// The DLQ cursor wraps both ways. Ten survivors sat on these two
/// expressions, and this cursor is what `x` deletes and what `r`
/// resends — the same reason the refetch clamp mattered.
#[tokio::test]
async fn the_dlq_cursor_wraps_at_both_ends() {
    let mut app = test_app();
    let mut dlq = open_dlq_state("api-prod");
    dlq.messages = vec![msg("m-1"), msg("m-2"), msg("m-3")];
    dlq.list_state.select(Some(0));
    app.dlq = Some(dlq);
    app.mode = crate::app::Mode::Dlq;
    let sel = |app: &App| app.dlq.as_ref().unwrap().list_state.selected();

    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(sel(&app), Some(1));
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(sel(&app), Some(2));
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    assert_eq!(sel(&app), Some(0), "j wraps past the last message");

    press(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    assert_eq!(sel(&app), Some(2), "k wraps past the first");
    press(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    assert_eq!(sel(&app), Some(1));

    // The arrow keys are the same arms.
    press(&mut app, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(sel(&app), Some(2));
    press(&mut app, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(sel(&app), Some(1));

    // An empty queue must not panic on either key — `if n == 0`.
    let mut app = test_app();
    let mut dlq = open_dlq_state("api-prod");
    dlq.messages.clear();
    dlq.list_state.select(None);
    app.dlq = Some(dlq);
    app.mode = crate::app::Mode::Dlq;
    press(&mut app, KeyCode::Char('j'), KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('k'), KeyModifiers::NONE);
    assert_eq!(sel(&app), None, "an empty queue has nothing to select");
}

/// `r` resends, `Ctrl-R` refetches, and the main-queue view refuses the
/// destructive half.
///
/// The two share a character and are told apart by a modifier guard —
/// ARCHITECTURE rule 4, whose *ordering* is enforced by
/// `key_arm_order.rs` but whose *behaviour* had nothing on it. And the
/// main/DLQ distinction is a safety rule: resend and purge are disabled
/// on a live main queue, which is exactly the kind of restriction that
/// stops mattering the moment nothing checks it.
#[tokio::test]
async fn resend_is_refused_on_the_main_queue_and_refetch_is_not() {
    let viewing = |view: crate::app::QueueView| {
        let mut app = read_only_app_with_env();
        let mut dlq = open_dlq_state("api-prod");
        dlq.viewing = view;
        app.dlq = Some(dlq);
        app.mode = crate::app::Mode::Dlq;
        app
    };

    // `r` on the main queue refuses before reaching any write gate.
    let mut app = viewing(crate::app::QueueView::Main);
    press(&mut app, KeyCode::Char('r'), KeyModifiers::NONE);
    assert!(
        app.error_message
            .as_deref()
            .unwrap_or("")
            .contains("only available in DLQ view"),
        "resend must be refused on a live main queue: {:?}",
        app.error_message
    );

    // `r` in DLQ view goes through to the write gate instead.
    let mut app = viewing(crate::app::QueueView::Dlq);
    press(&mut app, KeyCode::Char('r'), KeyModifiers::NONE);
    let msg = app.error_message.clone().unwrap_or_default();
    assert!(
        !msg.contains("only available in DLQ view"),
        "resend is allowed in DLQ view: {msg:?}"
    );

    // Ctrl-R is a refetch, not a resend — it must NOT be refused on the
    // main queue. If the guarded arm were shadowed, this would take the
    // resend path and report the refusal above.
    let mut app = viewing(crate::app::QueueView::Main);
    press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert!(
        !app.error_message
            .as_deref()
            .unwrap_or("")
            .contains("only available in DLQ view"),
        "Ctrl-R refetches and is safe on either queue: {:?}",
        app.error_message
    );
}

/// `R` opens the replay prompt, and refuses when there is nothing to
/// replay or the wrong queue is in view.
#[tokio::test]
async fn replay_opens_only_when_there_is_something_to_replay() {
    let armed = |view: crate::app::QueueView, empty: bool| {
        let mut app = test_app();
        let mut dlq = open_dlq_state("api-prod");
        dlq.viewing = view;
        if empty {
            dlq.messages.clear();
        }
        app.dlq = Some(dlq);
        app.mode = crate::app::Mode::Dlq;
        app
    };
    let prompt_open = |app: &App| app.dlq.as_ref().unwrap().replay_input.is_some();

    let mut app = armed(crate::app::QueueView::Dlq, false);
    press(&mut app, KeyCode::Char('R'), KeyModifiers::NONE);
    assert!(prompt_open(&app), "R opens the replay prompt");

    // Esc closes it without replaying.
    press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!prompt_open(&app), "Esc abandons the replay prompt");

    // Wrong queue, and nothing to replay, both refuse.
    let mut app = armed(crate::app::QueueView::Main, false);
    press(&mut app, KeyCode::Char('R'), KeyModifiers::NONE);
    assert!(!prompt_open(&app));
    assert!(app
        .error_message
        .as_deref()
        .unwrap_or("")
        .contains("only available in DLQ view"));

    let mut app = armed(crate::app::QueueView::Dlq, true);
    press(&mut app, KeyCode::Char('R'), KeyModifiers::NONE);
    assert!(!prompt_open(&app), "an empty DLQ has nothing to replay");
    assert!(app.error_message.as_deref().unwrap_or("").contains("empty"));
}

/// `m` toggles which queue is loaded, and clears what was on screen so
/// the old queue's messages can't be acted on against the new one.
#[tokio::test]
async fn m_toggles_the_queue_and_clears_the_stale_page() {
    let mut app = test_app();
    let mut dlq = open_dlq_state("api-prod");
    dlq.viewing = crate::app::QueueView::Dlq;
    app.dlq = Some(dlq);
    app.mode = crate::app::Mode::Dlq;

    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    {
        let d = app.dlq.as_ref().unwrap();
        assert!(matches!(d.viewing, crate::app::QueueView::Main), "toggled");
        assert!(
            d.messages.is_empty(),
            "the previous queue's messages must not survive the switch — \
             `x` acts on the selection, and it would be the wrong queue's"
        );
        assert_eq!(d.list_state.selected(), None);
    }

    // And back again, so "always switches to Main" fails.
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert!(matches!(
        app.dlq.as_ref().unwrap().viewing,
        crate::app::QueueView::Dlq
    ));

    // With no main queue known it refuses rather than switching to one
    // that does not exist.
    let mut app = test_app();
    let mut dlq = open_dlq_state("api-prod");
    dlq.main_queue_url = String::new();
    app.dlq = Some(dlq);
    app.mode = crate::app::Mode::Dlq;
    press(&mut app, KeyCode::Char('m'), KeyModifiers::NONE);
    assert!(matches!(
        app.dlq.as_ref().unwrap().viewing,
        crate::app::QueueView::Dlq
    ));
    assert!(app
        .error_message
        .as_deref()
        .unwrap_or("")
        .contains("no main queue"));
}

/// `x` and `p` are the two destructive keys in the DLQ view, and both
/// arms were deletable in the 2026-08-28 sweep.
///
/// Neither dispatches on its own — `x` arms a per-message confirm and
/// `p` arms a type-to-confirm purge — but an arm that stops working is
/// not the failure to worry about here. `p` is gated on actually being
/// in DLQ view, and the comment on that gate records why: it once armed
/// a purge OF THE DLQ URL while the operator was looking at the MAIN
/// queue. Both directions of that gate are covered below.
#[tokio::test]
async fn the_dlq_destructive_keys_arm_only_what_they_should() {
    let open = |viewing: crate::app::QueueView| {
        let mut app = test_app();
        app.environments = vec![mk_env("api-prod", "poly", "Worker", "Green")];
        app.rebuild_view();
        app.table_state.select(Some(0));
        let mut dlq = open_dlq_state("api-prod");
        dlq.viewing = viewing;
        app.dlq = Some(dlq);
        app.mode = crate::app::Mode::Dlq;
        app
    };
    let state = |app: &App| {
        let d = app.dlq.as_ref().expect("dlq open");
        (d.confirm_delete_id.clone(), d.confirm_purge)
    };

    // `x` arms the delete for the SELECTED message, by id.
    let mut app = open(crate::app::QueueView::Dlq);
    press(&mut app, KeyCode::Char('x'), KeyModifiers::NONE);
    assert_eq!(
        state(&app),
        (Some("m-1".to_string()), false),
        "`x` should arm the delete for the selected message and nothing else"
    );

    // `p` in DLQ view arms the purge.
    let mut app = open(crate::app::QueueView::Dlq);
    press(&mut app, KeyCode::Char('p'), KeyModifiers::NONE);
    assert_eq!(
        state(&app),
        (None, true),
        "`p` in DLQ view should arm the purge"
    );

    // `p` in MAIN view must NOT arm it, and must say why. This is the
    // direction with the history: the purge targets the DLQ url, so
    // arming it from the main-queue view destroys a queue the operator
    // is not looking at.
    let mut app = open(crate::app::QueueView::Main);
    press(&mut app, KeyCode::Char('p'), KeyModifiers::NONE);
    assert_eq!(
        state(&app),
        (None, false),
        "`p` armed a purge from the MAIN queue view"
    );
    assert!(
        app.error_message
            .as_deref()
            .is_some_and(|m| m.contains("only available in DLQ view")),
        "refusing silently is worse than refusing loudly; got {:?}",
        app.error_message
    );
}

/// The DLQ view must name the task, and must not present the receive
/// count as a retry count.
///
/// Both are render-path changes and neither was covered: mutating the
/// task preview back to the message body, and `recv~` back to `recv:`,
/// left the whole suite green during a pre-release review.
///
/// For an EB worker task the body is the fixed literal "elasticbeanstalk
/// scheduled job" — the same string on every row — so rendering it
/// wastes the widest column on nothing and answers none of the question
/// the screen exists for.
#[tokio::test]
async fn the_dlq_view_names_the_task_and_marks_the_count_approximate() {
    let mut app = test_app();
    let mut state = open_dlq_state("api-prod");
    state.messages = vec![crate::aws::QueueMessage {
        id: "m-1".into(),
        attributes: Vec::new(),
        receipt_handle: "rh-1".into(),
        body: "elasticbeanstalk scheduled job".into(),
        receive_count: 4,
        sent_at: None,
        task: Some(crate::aws::SqsdTask {
            name: Some("Remove unattended jobs".into()),
            path: Some("/STCleanupUnattendedJobs.do".into()),
            scheduled_time_raw: Some("2026-09-17 06:04:00 UTC".into()),
            scheduled_at: None,
        }),
    }];
    app.dlq = Some(state);
    app.mode = crate::app::Mode::Dlq;

    let screen = render(&mut app, 200, 40);
    assert!(
        screen.contains("Remove unattended jobs"),
        "the task name is what the screen is for:\n{screen}"
    );
    assert!(
        !screen.contains("elasticbeanstalk scheduled job"),
        "the fixed cron body carries nothing and must not take the \
         widest column:\n{screen}"
    );
    assert!(
        screen.contains("recv~"),
        "the receive count includes ebman's own peeks — rendered as a \
         bare `recv:` it reads as a retry count:\n{screen}"
    );
}

/// A message that is not an EB task still renders its body.
///
/// Without this the preview change could drop the body entirely and the
/// test above would still pass — it only asserts the cron literal is
/// absent.
#[tokio::test]
async fn a_plain_dlq_message_still_shows_its_body() {
    let mut app = test_app();
    let mut state = open_dlq_state("api-prod");
    state.messages = vec![crate::aws::QueueMessage {
        id: "m-2".into(),
        attributes: Vec::new(),
        receipt_handle: "rh-2".into(),
        body: "ORDER-4471-RETRY".into(),
        receive_count: 1,
        sent_at: None,
        task: None,
    }];
    app.dlq = Some(state);
    app.mode = crate::app::Mode::Dlq;

    let screen = render(&mut app, 200, 40);
    assert!(
        screen.contains("ORDER-4471-RETRY"),
        "a non-task message has nothing BUT its body:\n{screen}"
    );
}

#[tokio::test]
async fn a_context_switch_forgets_which_workers_have_no_dlq() {
    // "Known to have no DLQ" is per-account knowledge. Carried across a
    // switch, a same-named worker in the new account would lint EBL011
    // as nothing-to-check before its queue was ever read.
    let _cache_guard = crate::aws::CACHE_TEST_LOCK.lock().await;
    let mut app = test_app();
    app.handle_msg(AppMsg::WorkerQueueCheck {
        gen: app.generation,
        round: 0,
        results: vec![(home_key("wk-prod"), Ok(None))],
    });
    assert!(app.caches.worker_dlq.is_absent(&home_key("wk-prod")));
    app.handle_msg(AppMsg::Rebuild {
        epoch: app.rebuild_epoch,
        result: Ok(Box::new(crate::aws::AwsClient::stub())),
    });
    assert!(!app.caches.worker_dlq.is_absent(&home_key("wk-prod")));
}

/// Each DLQ write's answer names the viewer's own env, region included:
/// driven through the real senders on a viewer open in eu-west-2.
#[tokio::test]
async fn dlq_write_answers_carry_the_viewers_region() {
    use crate::app::AppMsg;
    for which in ["delete", "resend", "purge", "replay"] {
        let mut app = test_app();
        let mut dlq = open_dlq_state("api-prod");
        dlq.region = "eu-west-2".into();
        let messages = dlq.messages.clone();
        app.dlq = Some(dlq);
        match which {
            "delete" => app.spawn_dlq_delete_one("m-1"),
            "resend" => app.spawn_dlq_resend_selected(),
            "purge" => app.spawn_dlq_purge("api-prod".into(), "https://sqs/q-dlq".into()),
            _ => app.spawn_dlq_replay_batch(messages),
        }
        let key = loop {
            if let AppMsg::DlqActionResult { key, .. } = next_msg(&mut app).await {
                break key;
            }
        };
        assert_eq!(key, EnvKey::new("eu-west-2", "api-prod"), "{which}");
    }
}

/// The queue on screen is the one `viewing` names, both ways round: what
/// a peek, a delete, a purge and a stale answer are each judged against.
#[test]
fn the_viewed_url_follows_the_toggle() {
    let mut dlq = crate::app::DlqState::open(
        "wk".into(),
        "us-east-1".into(),
        "https://sqs/main".into(),
        "https://sqs/dlq".into(),
        crate::app::QueueView::Dlq,
    );
    assert_eq!(dlq.viewed_url(), "https://sqs/dlq");
    dlq.viewing = crate::app::QueueView::Main;
    assert_eq!(dlq.viewed_url(), "https://sqs/main");
}

/// Enter on a message opens its detail: which queue, the id, the
/// receive count, when it was sent in the operator's zone, its size and
/// its body.
#[tokio::test]
async fn enter_on_a_dlq_message_opens_its_detail() {
    let mut app = test_app();
    app.local_tz = jiff::tz::TimeZone::fixed(jiff::tz::offset(1));
    let mut dlq = crate::app::DlqState::open(
        "wk-prod".into(),
        "us-east-1".into(),
        "https://sqs.eu-west-2.amazonaws.com/1/awseb-main".into(),
        "https://sqs.eu-west-2.amazonaws.com/1/awseb-main-dlq".into(),
        crate::app::QueueView::Dlq,
    );
    dlq.messages = vec![crate::aws::QueueMessage {
        sent_at: Some(jiff::Timestamp::constant(1_779_876_000, 0)),
        body: "poison".into(),
        receive_count: 7,
        ..msg("MSG-1")
    }];
    dlq.list_state.select(Some(0));
    app.dlq = Some(dlq);
    app.mode = crate::app::Mode::Dlq;

    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let Some(Overlay::Describe(body)) = &app.current_overlay else {
        panic!("Enter opened no message detail");
    };
    assert_eq!(
        body,
        "DLQ message\n\
         ─────────────────────────────\n\
         id:           MSG-1\n\
         receive-count:7\n\
         sent:         2026-05-27 11:00:00 +01\n\
         bytes:        6\n\n\
         ─ body ─\npoison\n\nesc / q to close"
    );
}

/// Enter on the replay prompt: a spec it cannot read keeps the prompt
/// open and says what it takes; a window nothing falls in says so; a
/// spec that matches closes the prompt and hands the batch on.
#[tokio::test]
async fn the_replay_prompt_resolves_its_spec_on_enter() {
    let typed = |spec: &str| {
        let mut app = test_app();
        let mut dlq = open_dlq_state("api-prod");
        dlq.viewing = crate::app::QueueView::Dlq;
        for m in &mut dlq.messages {
            m.sent_at = None;
        }
        app.dlq = Some(dlq);
        app.mode = crate::app::Mode::Dlq;
        press(&mut app, KeyCode::Char('R'), KeyModifiers::NONE);
        for c in spec.chars() {
            press(&mut app, KeyCode::Char(c), KeyModifiers::NONE);
        }
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        app
    };
    let prompt_open = |app: &App| app.dlq.as_ref().unwrap().replay_input.is_some();

    let app = typed("soon");
    assert!(prompt_open(&app), "an unreadable spec keeps the prompt");
    assert!(
        app.dlq
            .as_ref()
            .unwrap()
            .error
            .as_deref()
            .unwrap_or("")
            .starts_with("replay: type"),
        "{:?}",
        app.dlq.as_ref().unwrap().error
    );

    // No message has a sent time, so no window can hold one.
    let app = typed("1h");
    assert!(!prompt_open(&app));
    assert_eq!(
        app.error_message.as_deref(),
        Some("replay: no messages match")
    );

    let app = typed("all");
    assert!(!prompt_open(&app), "a matching spec closes the prompt");
    assert_ne!(
        app.error_message.as_deref(),
        Some("replay: no messages match")
    );
}
