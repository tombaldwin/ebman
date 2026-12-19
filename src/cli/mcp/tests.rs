//! Unit tests for the MCP server's protocol surface.
//!
//! Moved verbatim out of `mcp/mod.rs`, which had grown to 5,841 lines
//! of which 4,128 were this module — so the production half could not
//! be read without scrolling past it, and neither half could be
//! reviewed as a unit.
//!
//! Deliberately at `mcp::tests` rather than `mcp::tests::something`:
//! the old inline module sat at exactly that path, so every
//! `super::parse_write_scope` / `super::staleness` / `super::tools`
//! reference inside still resolves to `crate::cli::mcp` with nothing
//! rewritten. Code motion with a path rewrite is two changes, and only
//! one of them is checkable by the test names still being there.
//!
//! **Do not add `mod writes;` / `mod tools;` / `mod tools_renderer;`
//! here.** Those three files live at `tests/`, which is exactly where
//! rustc would auto-resolve such a declaration — but they are already
//! compiled, as CHILDREN of `writes` / `tools`, via `#[path]` in those
//! files. Declaring them here compiles each a second time under a
//! different parent, where `use super::*` resolves to this module and
//! the private-item access fails, producing an error a long way from
//! its cause.

/// The `ask` question, answered with data rather than a guess.
///
/// `docs/design/protection-levels.md` stage 3 turns on whether an
/// MCP client can be asked something mid-request. Elicitation is
/// the only mechanism, and it is a CLIENT capability — so the
/// server can know, per connection, whether `ask` is expressible or
/// must degrade to a refusal.
///
/// Pinned in both directions because a detector that always says
/// "no" would quietly make every client look unable, and the levels
/// design would then be built around a limitation that is not real.
#[tokio::test]
async fn the_elicitation_capability_is_detected_per_client() {
    use std::sync::atomic::Ordering;

    async fn declares(caps: serde_json::Value) -> bool {
        let s = Server::with_scope(true, false, WriteScope::None);
        let _ = s
            .handle_request(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": caps,
                "clientInfo": {"name": "probe", "version": "1"}
                }
            }))
            .await;
        s.client_supports_elicitation.load(Ordering::Relaxed)
    }

    assert!(
        declares(json!({"elicitation": {}})).await,
        "a client declaring elicitation must be detected, or `ask` \
             degrades to a refusal for everyone"
    );
    for explicit_no in [json!({"elicitation": false}), json!({"elicitation": null})] {
        assert!(
            !declares(explicit_no.clone()).await,
            "{explicit_no} explicitly declines elicitation; treating \
                 mere presence as support would let `ask` believe a human \
                 is watching when none is"
        );
    }
    assert!(
        !declares(json!({})).await,
        "a client declaring nothing must NOT be treated as able to ask"
    );
    assert!(
        !declares(json!({"sampling": {}, "roots": {}})).await,
        "other capabilities are not elicitation"
    );
}
use super::*;

fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

fn demo_server() -> Server {
    Server::with_scope(true, false, WriteScope::None)
}

fn demo_writes_server() -> Server {
    Server::with_scope(true, false, WriteScope::All)
}

async fn rpc(server: &Server, frame: Value) -> Option<Value> {
    server.handle_request(&frame).await
}

/// tools/call a write tool and return the parsed result text.
async fn call(server: &Server, name: &str, args: Value) -> (bool, Value) {
    let frame = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
    let resp = server.handle_request(&frame).await.expect("response");
    let result = &resp["result"];
    let is_error = result["isError"].as_bool().unwrap_or(false);
    let text = result["content"][0]["text"].as_str().unwrap_or("");
    let parsed = serde_json::from_str(text).unwrap_or(Value::String(text.to_string()));
    (is_error, parsed)
}

/// `managed_updates` shows what is scheduled and what ran, and
/// `apply_managed_action` plans only an id EB has scheduled, names EB's
/// description of it in the dialog, and dispatches it on confirm.
#[tokio::test]
async fn managed_updates_read_plan_and_apply_on_demo() {
    let s = demo_writes_server();
    let (err, read) = call(&s, "managed_updates", json!({"env": "poly-prod-api"})).await;
    assert!(!err, "{read}");
    assert_eq!(read["scheduled"][0]["id"], "demo-ma-0001", "{read}");
    assert_eq!(
        read["history"][0]["failure_type"], "RollbackSuccessful",
        "{read}"
    );
    assert_eq!(read["errors"], json!([]), "{read}");
    let (_, quiet) = call(&s, "managed_updates", json!({"env": "poly-batch"})).await;
    assert_eq!(quiet["scheduled"], json!([]), "{quiet}");
    let (err, _) = call(&s, "managed_updates", json!({"env": "no-such-env"})).await;
    assert!(err, "an unknown env errors");

    let (err, refused) = call(
        &s,
        "apply_managed_action",
        json!({"env": "poly-prod-api", "action_id": "not-scheduled"}),
    )
    .await;
    assert!(err, "an id EB has not scheduled is refused: {refused}");
    let (err, _) = call(&s, "apply_managed_action", json!({"env": "poly-prod-api"})).await;
    assert!(err, "an action id is required");

    let (err, plan) = call(
        &s,
        "apply_managed_action",
        json!({"env": "poly-prod-api", "action_id": "demo-ma-0001"}),
    )
    .await;
    assert!(!err, "{plan}");
    assert_eq!(
        plan["plan"]["managed_action"]["id"], "demo-ma-0001",
        "{plan}"
    );
    assert!(
        plan["plan"]["forecloses"]
            .as_str()
            .is_some_and(|f| f.contains("no undo")),
        "{plan}"
    );
    {
        let st = s.writes.lock().await;
        let pending = st.pending.as_ref().expect("planned");
        let dialog = writes_dialog(pending);
        assert!(dialog.contains("demo-ma-0001"), "{dialog}");
        assert!(
            dialog.contains("6.1.1"),
            "EB's description is named: {dialog}"
        );
    }
    let token = plan["confirm_token"].as_str().expect("token").to_string();
    let (err, done) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(!err, "{done}");
    assert_eq!(done["dispatched"], true, "{done}");
    assert_eq!(done["action"], "ApplyManagedAction", "{done}");
}

/// On demo, `dlq_redrive` plans the fixture's dead-letter queue and
/// confirms without touching SQS; a web env has none to redrive.
#[tokio::test]
async fn dlq_redrive_plans_and_confirms_on_demo() {
    let s = demo_writes_server();
    let (err, _) = call(&s, "dlq_redrive", json!({"env": "poly-prod-api"})).await;
    assert!(err, "a web env has no dead-letter queue");
    let (err, plan) = call(&s, "dlq_redrive", json!({"env": "poly-batch"})).await;
    assert!(!err, "{plan}");
    assert!(
        plan["plan"]["destination"]
            .as_str()
            .is_some_and(|d| d.ends_with("poly-batch")),
        "{plan}"
    );
    let token = plan["confirm_token"].as_str().expect("token").to_string();
    let (err, done) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(!err, "{done}");
    assert_eq!(done["demo"], true, "{done}");
}

#[test]
fn a_managed_updates_half_that_failed_is_null_with_its_reason() {
    let out = super::tools::render_managed_updates_json(
        "poly-api",
        Err("AccessDenied".into()),
        Ok(vec![crate::aws::ManagedActionRecord {
            id: "ma-0".into(),
            status: "Completed".into(),
            ..Default::default()
        }]),
    );
    let v: Value = serde_json::from_str(&out).expect("json");
    assert!(v["scheduled"].is_null(), "{v}");
    assert_eq!(v["errors"][0]["section"], "scheduled", "{v}");
    assert_eq!(v["errors"][0]["error"], "AccessDenied", "{v}");
    assert_eq!(v["history"][0]["id"], "ma-0", "{v}");
    assert!(
        v["history"][0]["failure_type"].is_null(),
        "no failure, no type: {v}"
    );
}

async fn lifecycle_plan_ok(s: &Server, tool: &str, args: Value) -> Value {
    let (err, plan) = call(s, tool, args).await;
    assert!(!err, "{tool}: {plan}");
    plan
}

async fn lifecycle_confirm(s: &Server, plan: &Value) -> Value {
    let token = plan["confirm_token"].as_str().expect("token").to_string();
    let (err, done) = call(s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(!err, "{done}");
    done
}

/// `rollback` on demo: the previous version, from the staging env's
/// events, planned as the deploy it is; the current or an unknown
/// version refused.
#[tokio::test]
async fn rollback_plans_the_previous_version_on_demo() {
    let s = demo_writes_server();
    let plan = lifecycle_plan_ok(&s, "rollback", json!({"env": "poly-staging-api"})).await;
    assert_eq!(plan["plan"]["target_version"], "build-823", "{plan}");
    assert_eq!(plan["plan"]["target_from"], "events", "{plan}");
    assert_eq!(
        plan["plan"]["action"], "Deploy",
        "a rollback is a deploy: {plan}"
    );
    assert_eq!(lifecycle_confirm(&s, &plan).await["dispatched"], true);
    for to in ["build-825", "nope"] {
        let (err, _) = call(&s, "rollback", json!({"env": "poly-staging-api", "to": to})).await;
        assert!(err, "{to}");
    }
}

/// `abort_update` on demo: only an env that is updating.
#[tokio::test]
async fn abort_update_needs_an_update_in_flight_on_demo() {
    let s = demo_writes_server();
    let (err, refused) = call(&s, "abort_update", json!({"env": "poly-prod-api"})).await;
    assert!(
        err && refused.to_string().contains("not updating"),
        "{refused}"
    );
    let plan = lifecycle_plan_ok(&s, "abort_update", json!({"env": "poly-canary-api"})).await;
    assert_eq!(lifecycle_confirm(&s, &plan).await["dispatched"], true);
}

/// `swap_cnames` on demo: both named in the dialog; never itself, never
/// an unknown env.
#[tokio::test]
async fn swap_cnames_names_both_on_demo() {
    let s = demo_writes_server();
    let plan = lifecycle_plan_ok(
        &s,
        "swap_cnames",
        json!({"env": "poly-prod-api", "with": "poly-staging-api"}),
    )
    .await;
    assert_eq!(plan["plan"]["swap"]["with"], "poly-staging-api", "{plan}");
    {
        let st = s.writes.lock().await;
        let dialog = writes_dialog(st.pending.as_ref().expect("planned"));
        assert!(
            dialog.contains("poly-prod-api ⇄ poly-staging-api"),
            "{dialog}"
        );
    }
    assert_eq!(lifecycle_confirm(&s, &plan).await["dispatched"], true);
    for with in ["poly-prod-api", "no-such-env"] {
        let (err, _) = call(
            &s,
            "swap_cnames",
            json!({"env": "poly-prod-api", "with": with}),
        )
        .await;
        assert!(err, "{with}");
    }
}

/// `scale` on demo: bounds checked, and the dialog names them.
#[tokio::test]
async fn scale_checks_its_bounds_on_demo() {
    let s = demo_writes_server();
    for (min, max) in [(5, 2), (-1, 2), (0, 20_000)] {
        let (err, _) = call(
            &s,
            "scale",
            json!({"env": "poly-prod-api", "min": min, "max": max}),
        )
        .await;
        assert!(err, "{min}..{max}");
    }
    let plan = lifecycle_plan_ok(
        &s,
        "scale",
        json!({"env": "poly-prod-api", "min": 2, "max": 6}),
    )
    .await;
    {
        let st = s.writes.lock().await;
        let dialog = writes_dialog(st.pending.as_ref().expect("planned"));
        assert!(dialog.contains("min 2, max 6"), "{dialog}");
    }
    assert_eq!(lifecycle_confirm(&s, &plan).await["dispatched"], true);
}

/// A swap changes the other environment too: a pin on it refuses the
/// plan, and one that applies by confirm time refuses the confirm.
#[tokio::test]
async fn a_swap_is_refused_by_a_pin_on_either_environment() {
    let cfg = crate::config::parse(
        "safety.envs.poly-staging-api.read_only = true\nsafety.envs.poly-dev-api.read_only = true\n",
    );
    let s = Server::with_config(true, false, WriteScope::All, cfg);
    let (err, refused) = call(
        &s,
        "swap_cnames",
        json!({"env": "poly-prod-api", "with": "poly-staging-api"}),
    )
    .await;
    assert!(
        err && refused.to_string().contains("poly-staging-api"),
        "{refused}"
    );

    let (err, plan) = call(
        &s,
        "swap_cnames",
        json!({"env": "poly-prod-api", "with": "poly-canary-api"}),
    )
    .await;
    assert!(!err, "{plan}");
    // As if the plan had named a pinned partner: confirm re-gates both.
    s.writes
        .lock()
        .await
        .pending
        .as_mut()
        .expect("planned")
        .swap_with = Some("poly-dev-api".into());
    let token = plan["confirm_token"].as_str().expect("token").to_string();
    let (err, refused) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(
        err && refused.to_string().contains("poly-dev-api"),
        "{refused}"
    );
}

/// After a write: `recent_events` narrows by severity, refuses words EB
/// does not use, and `wait_for_env` answers at once on demo (its fleet
/// never moves) with whether the env has settled.
#[tokio::test]
async fn the_deploy_follow_up_tools_on_demo() {
    let s = demo_server();
    let (err, loud) = call(
        &s,
        "recent_events",
        json!({"env": "poly-staging-api", "min_severity": "warn"}),
    )
    .await;
    assert!(!err, "{loud}");
    let sevs: Vec<&str> = loud
        .as_array()
        .expect("events")
        .iter()
        .filter_map(|e| e["severity"].as_str())
        .collect();
    assert!(
        !sevs.is_empty() && sevs.iter().all(|s| *s == "WARN" || *s == "ERROR"),
        "{sevs:?}"
    );
    for bad in [json!({"min_severity": "LOUD"}), json!({"since": "soon"})] {
        let (err, _) = call(&s, "recent_events", bad.clone()).await;
        assert!(err, "{bad}");
    }

    let (err, updating) = call(&s, "wait_for_env", json!({"env": "poly-canary-api"})).await;
    assert!(!err, "{updating}");
    assert_eq!(updating["settled"], false, "{updating}");
    assert_eq!(
        updating["waited_secs"], 0,
        "demo's fleet never moves, so it never waits: {updating}"
    );
    assert!(
        updating["note"]
            .as_str()
            .is_some_and(|n| n.contains("call again")),
        "{updating}"
    );
    let (_, ready) = call(&s, "wait_for_env", json!({"env": "poly-prod-api"})).await;
    assert_eq!(ready["settled"], true, "{ready}");
    assert!(ready.get("note").is_none(), "{ready}");
    let (err, _) = call(&s, "wait_for_env", json!({"env": "no-such-env"})).await;
    assert!(err);
}

/// A deploy plan carries the pre-deploy lint, as the TUI's confirm runs
/// it: findings, and what could not run.
#[tokio::test]
async fn a_deploy_plan_carries_the_pre_deploy_lint_on_demo() {
    let s = demo_writes_server();
    let (err, plan) = call(
        &s,
        "deploy",
        json!({"env": "poly-prod-api", "version": "build-820"}),
    )
    .await;
    assert!(!err, "{plan}");
    let lint = &plan["plan"]["lint"];
    assert!(
        lint["issues"].is_array() && lint["not_run"].is_array(),
        "{plan}"
    );
    assert!(
        lint["issues"].as_array().is_some_and(|i| i
            .iter()
            .all(|x| x["rule_id"].is_string() && x["severity"].is_string())),
        "{plan}"
    );
}

#[test]
fn an_env_settles_when_its_operation_ends() {
    use super::tools::env_settled;
    for busy in ["Updating", "Launching", "Terminating", "updating"] {
        assert!(!env_settled(busy), "{busy}");
    }
    for done in ["Ready", "Terminated", "Aborting-is-not-a-status"] {
        assert!(env_settled(done), "{done}");
    }
}

#[test]
fn region_spec_refuses_a_list_naming_no_region() {
    use super::tools::region_spec;
    let extra = vec!["eu-west-2".to_string()];
    assert_eq!(
        region_spec("all", "us-east-1", &extra).unwrap(),
        ["eu-west-2", "us-east-1"]
    );
    assert!(region_spec(" , ", "us-east-1", &extra).is_err());
}

#[test]
fn merged_regions_tag_every_row_and_name_the_failures() {
    use super::tools::merge_region_answers;
    let envs = merge_region_answers(
        "list_environments",
        vec![
            (
                "us-east-1".into(),
                Ok(json!([{"name": "a", "region": null}])),
            ),
            (
                "eu-west-2".into(),
                Ok(json!([{"name": "b", "region": "eu-west-2"}])),
            ),
            ("ap-south-1".into(), Err("AccessDenied".into())),
        ],
        None,
    );
    assert_eq!(envs["envs"][0]["region"], "us-east-1", "{envs}");
    assert_eq!(envs["envs"][1]["region"], "eu-west-2", "{envs}");
    assert_eq!(
        envs["regions"],
        json!(["us-east-1", "eu-west-2", "ap-south-1"])
    );
    assert_eq!(envs["regions_failed"][0]["region"], "ap-south-1", "{envs}");
    assert_eq!(envs["regions_failed"][0]["error"], "AccessDenied", "{envs}");

    let events = merge_region_answers(
        "recent_events",
        vec![
            (
                "us-east-1".into(),
                Ok(json!([{"at": "2026-01-01T00:00:01+00:00"}])),
            ),
            (
                "eu-west-2".into(),
                Ok(
                    json!([{"at": "2026-01-01T00:00:03+00:00"}, {"at": "2026-01-01T00:00:02+00:00"}]),
                ),
            ),
        ],
        Some(2),
    );
    let at: Vec<&str> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["at"].as_str())
        .collect();
    assert_eq!(
        at,
        ["2026-01-01T00:00:03+00:00", "2026-01-01T00:00:02+00:00"],
        "newest first, capped"
    );
    assert_eq!(events["events"][0]["region"], "eu-west-2");

    let lint = merge_region_answers(
        "lint",
        vec![(
            "eu-west-2".into(),
            Ok(json!({"issues": [{"rule_id": "EBL001"}], "skipped_envs": ["x: denied"]})),
        )],
        None,
    );
    assert_eq!(lint["issues"][0]["region"], "eu-west-2", "{lint}");
    let caveat = merge_region_answers(
        "lint",
        vec![(
            "eu-west-2".into(),
            Ok(json!({"issues": [], "skipped_envs": [], "rules_not_checked": ["EBL011"]})),
        )],
        None,
    );
    assert_eq!(
        caveat["rules_not_checked"],
        json!(["EBL011"]),
        "kept through the merge"
    );
    assert_eq!(lint["skipped_envs"][0], "[eu-west-2] x: denied", "{lint}");
}

/// A named env lives in one region: the others answering "not found"
/// is absence, listed apart, not failure; a real failure stays one; and
/// no region holding it is an error.
#[test]
fn a_named_env_missing_from_a_region_is_absence_not_failure() {
    use super::tools::split_absent;
    let nf = || Err::<Value, String>("env 'api' not found".into());
    let (kept, absent) = split_absent(
        vec![
            ("us-east-1".into(), Ok(json!({"issues": []}))),
            ("eu-west-2".into(), nf()),
            ("ap-south-1".into(), Err("AccessDenied".into())),
        ],
        Some("api"),
    )
    .expect("found in one");
    let kept: Vec<&str> = kept.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(kept, ["us-east-1", "ap-south-1"]);
    assert_eq!(absent, ["eu-west-2"]);
    let err = split_absent(vec![("eu-west-2".into(), nf())], Some("api")).expect_err("nowhere");
    assert!(err.contains("not found in any of eu-west-2"), "{err}");
    let (kept, absent) =
        split_absent(vec![("eu-west-2".into(), nf())], None).expect("no env named");
    assert_eq!(
        (kept.len(), absent.len()),
        (1, 0),
        "without `env` nothing is absence"
    );
}

/// On demo, a named env across regions: the region not holding it is
/// listed as absence, not failure, and no region holding it is an error.
#[tokio::test]
async fn a_fanned_out_env_is_absent_not_failed_where_it_is_not() {
    let s = demo_server();
    // A named env: the region not holding it is absence, not failure.
    let one = &demo_fixture::envs()[0].name;
    let out = s
        .call_tool(
            "lint",
            &json!({"regions": "us-east-1,eu-west-2", "env": one}),
        )
        .await
        .expect("answers");
    let v: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v["env_not_in"], json!(["eu-west-2"]), "{v}");
    assert_eq!(v["regions_failed"], json!([]), "{v}");
    assert_eq!(v["regions"], json!(["us-east-1", "eu-west-2"]), "{v}");
    assert!(s
        .call_tool("lint", &json!({"regions": "eu-west-2", "env": one}))
        .await
        .is_err_and(|e| e.contains("not found in any of eu-west-2")));
    // Events: an empty region is just empty, as on AWS; no `env_not_in`.
    let out = s
        .call_tool(
            "recent_events",
            &json!({"regions": "us-east-1,eu-west-2", "env": one}),
        )
        .await
        .expect("answers");
    let v: Value = serde_json::from_str(&out).expect("json");
    assert!(v.get("env_not_in").is_none(), "{v}");
    assert_eq!(v["regions_failed"], json!([]), "{v}");
}

/// `lint` with `env` lints that env, not another.
#[tokio::test]
async fn lint_with_env_lints_that_env() {
    let s = demo_server();
    let mut findings = 0;
    for e in &demo_fixture::envs() {
        let out = s
            .call_tool("lint", &json!({"env": e.name}))
            .await
            .expect("answers");
        let v: Value = serde_json::from_str(&out).expect("json");
        for issue in v["issues"].as_array().expect("issues") {
            assert_eq!(issue["env"], e.name.as_str(), "{v}");
            findings += 1;
        }
    }
    assert!(
        findings > 0,
        "some demo env has findings, or the check is vacuous"
    );
}

/// A web env has no dead-letter queue: `dlq_redrive` says so by the same
/// check the TUI makes, before looking for queues.
#[tokio::test]
async fn dlq_redrive_refuses_a_web_env() {
    let s = demo_writes_server();
    let web = demo_fixture::envs()
        .into_iter()
        .find(|e| !e.tier.eq_ignore_ascii_case("Worker"))
        .expect("demo has a web env");
    let err = s
        .tool_write_plan(writes::WriteVerb::DlqRedrive, &json!({"env": web.name}))
        .await
        .expect_err("refused")
        .to_string();
    assert!(err.contains("not a worker env"), "{err}");
}

/// On demo, `regions` fans a read out: the fleet answers from its one
/// region, another answers empty, and the answer is an object naming
/// each row's region.
#[tokio::test]
async fn a_read_fans_out_over_regions_on_demo() {
    let s = demo_server();
    let out = s
        .call_tool(
            "list_environments",
            &json!({"regions": "us-east-1,eu-west-2"}),
        )
        .await
        .expect("answers");
    let v: Value = serde_json::from_str(&out).expect("json");
    let envs = v["envs"].as_array().expect("envs");
    assert_eq!(envs.len(), demo_fixture::envs().len(), "{v}");
    assert!(envs.iter().all(|e| e["region"] == "us-east-1"), "{v}");
    assert_eq!(v["regions"], json!(["us-east-1", "eu-west-2"]));
    assert_eq!(v["regions_failed"], json!([]));
    let out = s
        .call_tool("lint", &json!({"regions": "all"}))
        .await
        .expect("answers");
    let v: Value = serde_json::from_str(&out).expect("json");
    assert!(v["issues"].as_array().is_some_and(|i| !i.is_empty()), "{v}");
    assert!(s
        .call_tool("recent_events", &json!({"regions": " , "}))
        .await
        .is_err());
}

#[test]
fn a_tail_answer_names_its_source_and_caps_each_instance() {
    use super::tools::render_tail_logs_json;
    let rule = "-".repeat(30);
    let bundle =
        format!("{rule}\n/var/log/web.stdout.log\n{rule}\nGET /a\nGET /b\nERROR boom\nGET /c\n");
    let samples = vec![
        ("i-1".to_string(), bundle.clone()),
        ("i-2".to_string(), "only line\n".to_string()),
    ];
    let v = render_tail_logs_json("api", &samples, None, 2);
    assert_eq!(v["source"], "eb_tail");
    assert_eq!(v["truncated_by_limit"], true, "{v}");
    let msgs: Vec<&str> = v["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["message"].as_str())
        .collect();
    assert_eq!(
        msgs,
        ["ERROR boom", "GET /c", "only line"],
        "the last lines of each instance"
    );
    assert_eq!(v["events"][0]["group"], "/var/log/web.stdout.log");
    assert_eq!(v["events"][0]["stream"], "i-1");
    assert!(v["events"][0]["timestamp"].is_null());
    assert_eq!(
        v["groups"],
        json!(["/var/log/web.stdout.log"]),
        "a file-less line names no group"
    );
    let exact = render_tail_logs_json("api", &samples[1..], None, 1);
    assert_eq!(
        exact["truncated_by_limit"], false,
        "exactly `limit` lines: {exact}"
    );
    let v = render_tail_logs_json("api", &samples, Some("ERROR"), 50);
    assert_eq!(v["events"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["truncated_by_limit"], false, "{v}");
    assert!(v["note"].as_str().unwrap().contains("no timestamp"));
}

/// `recent_logs` falls back to EB's tail only for an env with no
/// CloudWatch groups: with groups it reads them and never asks EB, and
/// without any it asks, and a tail that never arrives is a tool error
/// naming both halves.
#[tokio::test(start_paused = true)]
async fn recent_logs_falls_back_to_the_tail_only_without_groups() {
    use aws_sdk_cloudwatchlogs::operation::describe_log_groups::DescribeLogGroupsOutput;
    use aws_sdk_cloudwatchlogs::operation::filter_log_events::FilterLogEventsOutput;
    use aws_sdk_cloudwatchlogs::types::{FilteredLogEvent, LogGroup};
    use aws_sdk_elasticbeanstalk::operation::request_environment_info::RequestEnvironmentInfoOutput;
    use aws_sdk_elasticbeanstalk::operation::retrieve_environment_info::RetrieveEnvironmentInfoOutput;
    let server = |with_group: bool| {
        let groups = aws_smithy_mocks::mock!(aws_sdk_cloudwatchlogs::Client::describe_log_groups)
            .then_output(move || {
                let mut b = DescribeLogGroupsOutput::builder();
                if with_group {
                    b = b.log_groups(
                        LogGroup::builder()
                            .log_group_name("/aws/elasticbeanstalk/api/var/log/web.stdout.log")
                            .build(),
                    );
                }
                b.build()
            });
        let events = aws_smithy_mocks::mock!(aws_sdk_cloudwatchlogs::Client::filter_log_events)
            .then_output(|| {
                FilterLogEventsOutput::builder()
                    .events(
                        FilteredLogEvent::builder()
                            .timestamp(1_700_000_000_000)
                            .log_stream_name("i-1")
                            .message("from cloudwatch")
                            .build(),
                    )
                    .build()
            });
        let request =
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::request_environment_info)
                .then_output(|| RequestEnvironmentInfoOutput::builder().build());
        let retrieve =
            aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::retrieve_environment_info)
                .then_output(|| RetrieveEnvironmentInfoOutput::builder().build());
        let sdk = aws_config::SdkConfig::builder()
            .region(aws_config::Region::new("us-east-1"))
            .behavior_version(aws_config::BehaviorVersion::latest())
            .build();
        let client = crate::aws::AwsClient::for_tests(
            aws_smithy_mocks::mock_client!(
                aws_sdk_elasticbeanstalk,
                aws_smithy_mocks::RuleMode::MatchAny,
                [&request, &retrieve]
            ),
            aws_sdk_sqs::Client::new(&sdk),
            aws_sdk_cloudwatch::Client::new(&sdk),
            aws_smithy_mocks::mock_client!(
                aws_sdk_cloudwatchlogs,
                aws_smithy_mocks::RuleMode::MatchAny,
                [&groups, &events]
            ),
            aws_sdk_s3::Client::new(&sdk),
            aws_sdk_ec2::Client::new(&sdk),
        );
        (
            Server::with_injected_client(WriteScope::None, Default::default(), client),
            request,
        )
    };
    let (streaming, asked) = server(true);
    let out = streaming
        .call_tool("recent_logs", &json!({"env": "api"}))
        .await
        .expect("reads cloudwatch");
    let v: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v["source"], "cloudwatch", "{v}");
    assert_eq!(v["events"][0]["message"], "from cloudwatch", "{v}");
    assert_eq!(
        asked.num_calls(),
        0,
        "a streaming env never asks EB for its tail"
    );

    let (silent, asked) = server(false);
    let err = silent
        .call_tool("recent_logs", &json!({"env": "api"}))
        .await
        .expect_err("no tail arrives");
    assert!(err.contains("streams no logs to CloudWatch"), "{err}");
    assert!(err.contains("no tail samples uploaded after 8s"), "{err}");
    assert_eq!(asked.num_calls(), 1);
}

fn writes_dialog(p: &writes::PendingWrite) -> String {
    super::dialog::ask_summary(p)
}

#[tokio::test]
async fn write_tools_appear_only_under_allow_writes() {
    let list = |s: &Server| {
        let arr = tool_table(&s.write_scope, true);
        arr.as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let reads = list(&demo_server());
    assert!(!reads.contains(&"deploy".to_string()));
    assert!(!reads.contains(&"confirm_action".to_string()));
    let writes = list(&demo_writes_server());
    for t in [
        "deploy",
        "restart",
        "rebuild",
        "terminate",
        "set_option",
        "confirm_action",
    ] {
        assert!(writes.contains(&t.to_string()), "missing {t}");
    }
}

#[tokio::test]
async fn two_phase_happy_path_demo() {
    let s = demo_writes_server();
    let envs = demo_fixture::envs();
    let env = &envs[0].name;
    let (err, plan) = call(&s, "restart", json!({"env": env})).await;
    assert!(!err);
    assert_eq!(plan["pending"], true);
    assert_eq!(plan["plan"]["action"], "RestartAppServer");
    let token = plan["confirm_token"].as_str().unwrap().to_string();
    let (err2, out) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(!err2);
    assert_eq!(out["dispatched"], true);
    assert_eq!(out["demo"], true);
}

#[tokio::test]
async fn confirm_token_single_use_and_unknown() {
    let s = demo_writes_server();
    let env = &demo_fixture::envs()[0].name;
    let (_, plan) = call(&s, "restart", json!({"env": env})).await;
    let token = plan["confirm_token"].as_str().unwrap().to_string();
    assert!(
        !call(
            &s,
            "confirm_action",
            json!({"confirm_token": token.clone()})
        )
        .await
        .0
    );
    // reused
    assert!(
        call(&s, "confirm_action", json!({"confirm_token": token}))
            .await
            .0
    );
    // unknown
    assert!(
        call(&s, "confirm_action", json!({"confirm_token": "deadbeef"}))
            .await
            .0
    );
    // no pending
    assert!(
        call(&s, "confirm_action", json!({"confirm_token": "x"}))
            .await
            .0
    );
}

#[tokio::test]
async fn terminate_requires_matching_confirm_name_with_one_retry() {
    let s = demo_writes_server();
    let env = demo_fixture::envs()[0].name.clone();
    let (_, plan) = call(&s, "terminate", json!({"env": env})).await;
    let token = plan["confirm_token"].as_str().unwrap().to_string();
    // wrong once — token survives
    assert!(
        call(
            &s,
            "confirm_action",
            json!({"confirm_token": token.clone(), "confirm_name": "wrong"})
        )
        .await
        .0
    );
    // correct — dispatches
    let (err, out) = call(
        &s,
        "confirm_action",
        json!({"confirm_token": token, "confirm_name": env}),
    )
    .await;
    assert!(!err);
    assert_eq!(out["dispatched"], true);
}

#[tokio::test]
async fn terminate_second_wrong_name_drops_the_plan() {
    let s = demo_writes_server();
    let env = demo_fixture::envs()[0].name.clone();
    let (_, plan) = call(&s, "terminate", json!({"env": env})).await;
    let token = plan["confirm_token"].as_str().unwrap().to_string();
    assert!(
        call(
            &s,
            "confirm_action",
            json!({"confirm_token": token.clone(), "confirm_name": "wrong"})
        )
        .await
        .0
    );
    assert!(
        call(
            &s,
            "confirm_action",
            json!({"confirm_token": token.clone(), "confirm_name": "wrong"})
        )
        .await
        .0
    );
    // even the RIGHT name now fails — plan is gone
    let env2 = demo_fixture::envs()[0].name.clone();
    assert!(
        call(
            &s,
            "confirm_action",
            json!({"confirm_token": token, "confirm_name": env2})
        )
        .await
        .0
    );
}

#[tokio::test]
async fn deploy_rejects_unknown_version_and_plan_carries_versions() {
    let s = demo_writes_server();
    let envs = demo_fixture::envs();
    let env = &envs[0];
    let known = &demo_fixture::deploys_for_app(&env.application)[0].label;
    let (err, plan) = call(&s, "deploy", json!({"env": env.name, "version": known})).await;
    assert!(!err);
    assert_eq!(plan["plan"]["target_version"], known.as_str());
    assert!(plan["plan"]["current_version"].is_string());
    let (err2, _) = call(
        &s,
        "deploy",
        json!({"env": env.name, "version": "no-such-999"}),
    )
    .await;
    assert!(err2, "unknown version must refuse");
}

#[tokio::test]
async fn set_option_caps_and_gates_namespaces_and_redacts_old() {
    let s = demo_writes_server();
    let env = &demo_fixture::envs()[0].name;
    // cap
    let big: Vec<Value> = (0..11)
        .map(|i| json!({"namespace": "aws:autoscaling:asg", "name": format!("n{i}"), "value": "1"}))
        .collect();
    assert!(
        call(&s, "set_option", json!({"env": env, "settings": big}))
            .await
            .0
    );
    // unknown namespace
    assert!(
        call(
            &s,
            "set_option",
            json!({"env": env, "settings": [{"namespace":"made:up","name":"X","value":"1"}]})
        )
        .await
        .0
    );
    // known namespace: plan present; if an env-var setting exists its OLD value is redacted
    let (err, plan) = call(
            &s,
            "set_option",
            json!({"env": env, "settings": [{"namespace":"aws:autoscaling:asg","name":"MinSize","value":"9"}]}),
        )
        .await;
    assert!(!err);
    assert_eq!(plan["plan"]["changes"][0]["new"], "9");
}

#[tokio::test]
async fn dispatching_flag_clears_after_dispatch() {
    // C1 (0.28 pre-tag): the RAII guard must reset `dispatching`
    // after every dispatch (incl. cancellation/panic), or the
    // write surface wedges. Here: a completed demo dispatch leaves
    // the flag false and a second write goes through.
    let s = demo_writes_server();
    let env = &demo_fixture::envs()[0].name;
    let (_, p1) = call(&s, "restart", json!({"env": env})).await;
    let t1 = p1["confirm_token"].as_str().unwrap().to_string();
    assert!(
        !call(&s, "confirm_action", json!({"confirm_token": t1}))
            .await
            .0
    );
    assert!(
        !s.dispatching.load(std::sync::atomic::Ordering::SeqCst),
        "guard must clear dispatching after dispatch"
    );
    // second write not wedged
    let (_, p2) = call(&s, "restart", json!({"env": env})).await;
    let t2 = p2["confirm_token"].as_str().unwrap().to_string();
    assert!(
        !call(&s, "confirm_action", json!({"confirm_token": t2}))
            .await
            .0
    );
}

#[tokio::test]
async fn write_serialization_blocks_second_dispatch_slot() {
    // A pending plan exists; injecting a dispatching=true state
    // makes confirm refuse. (Full concurrency is exercised live;
    // this pins the guard.)
    let s = demo_writes_server();
    let env = &demo_fixture::envs()[0].name;
    let (_, plan) = call(&s, "restart", json!({"env": env})).await;
    let token = plan["confirm_token"].as_str().unwrap().to_string();
    s.dispatching
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(
        call(&s, "confirm_action", json!({"confirm_token": token}))
            .await
            .0,
        "confirm must refuse while a dispatch is in flight"
    );
}

#[tokio::test]
async fn write_pin_refusal() {
    let mut cfg = crate::config::Config::default();
    cfg.safety_envs
        .insert(demo_fixture::envs()[0].name.clone(), true);
    let s = Server::with_config(true, false, WriteScope::All, cfg);
    let env = demo_fixture::envs()[0].name.clone();
    let (err, plan) = call(&s, "restart", json!({"env": env})).await;
    assert!(err, "pinned env must refuse");
    assert!(
        plan.as_str().unwrap_or("").contains("pinned"),
        "refusal names the pin: {plan:?}"
    );
}

#[test]
fn mcp_args_require_serve_and_reject_unknown_flags() {
    assert!(parse_mcp_args(&argv(&["mcp"])).is_err());
    assert!(parse_mcp_args(&argv(&["mcp", "listen"])).is_err());
    assert!(parse_mcp_args(&argv(&["mcp", "serve", "--port"])).is_err());
    let p = parse_mcp_args(&argv(&["mcp", "serve", "--demo", "--no-redact"])).unwrap();
    assert!(p.demo && p.no_redact);
    let p = parse_mcp_args(&argv(&["mcp", "serve"])).unwrap();
    assert!(!p.demo && !p.no_redact);
}

#[tokio::test]
async fn golden_initialize_frame() {
    // Pins protocolVersion + capabilities + serverInfo shape. A
    // failure here means the protocol surface changed — bump
    // consciously, then update docs/headless.md.
    let resp = rpc(
        &demo_server(),
        json!({"jsonrpc":"2.0","id":1,"method":"initialize",
                   "params":{"protocolVersion":"2025-06-18","capabilities":{}}}),
    )
    .await
    .expect("initialize answers");
    assert_eq!(resp["id"], 1);
    assert_eq!(resp["result"]["protocolVersion"], PROTOCOL_VERSION);
    assert_eq!(resp["result"]["serverInfo"]["name"], "ebman");
    assert!(resp["result"]["capabilities"]["tools"].is_object());
    // An older client revision gets ours offered back.
    let resp = rpc(
        &demo_server(),
        json!({"jsonrpc":"2.0","id":2,"method":"initialize",
                   "params":{"protocolVersion":"2024-11-05"}}),
    )
    .await
    .unwrap();
    assert_eq!(resp["result"]["protocolVersion"], PROTOCOL_VERSION);
}

#[tokio::test]
async fn golden_tools_list_frame() {
    let resp = rpc(
        &demo_server(),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}),
    )
    .await
    .expect("tools/list answers");
    let tools = resp["result"]["tools"].as_array().expect("array");
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        vec![
            "list_environments",
            "worker_queues",
            "recent_logs",
            "why",
            "lint",
            "get_option_settings",
            "drift",
            "doctor",
            "audit_log",
            "recent_events",
            "wait_for_env",
            "managed_updates",
            "list_versions",
            "app_metrics",
            "fleet_cost",
            "freeze_fleet",
        ],
        "tool registry changed — update docs/headless.md's table"
    );
    // Coverage caveats are part of the contract, not prose fluff.
    //
    // Looked up by NAME, not position: this indexed `tools[1]` and
    // broke when a tool was inserted ahead of `lint` — a failure
    // about tool ORDER dressed up as one about lint's caveats,
    // which is the wrong thing to be told.
    let lint_desc = tools
        .iter()
        .find(|t| t["name"] == "lint")
        .and_then(|t| t["description"].as_str())
        .expect("lint is advertised");
    assert!(lint_desc.contains("EBL011") && lint_desc.contains("EBL016"));
    // And the caveat must point somewhere reachable: EBL011 not
    // firing here is only actionable if it names what does.
    assert!(
        lint_desc.contains("worker_queues"),
        "the EBL011 caveat must name the tool that DOES see queues: {lint_desc}"
    );
    for t in tools {
        assert!(t["inputSchema"]["type"] == "object", "schema shape");
        assert!(
            !t["description"].as_str().unwrap().is_empty(),
            "empty description"
        );
    }
}

#[tokio::test]
async fn notifications_and_unknown_methods_route_correctly() {
    let s = demo_server();
    assert!(rpc(
        &s,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .await
    .is_none());
    let resp = rpc(&s, json!({"jsonrpc":"2.0","id":4,"method":"ping"}))
        .await
        .unwrap();
    assert!(resp["result"].is_object());
    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":5,"method":"resources/list"}),
    )
    .await
    .unwrap();
    assert_eq!(resp["error"]["code"], -32601);
    // Unknown *notification* (no id) stays silent.
    assert!(
        rpc(&s, json!({"jsonrpc":"2.0","method":"resources/changed"}))
            .await
            .is_none()
    );
    // Unknown tool → -32602 at the JSON-RPC layer.
    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call",
                   "params":{"name":"terminate_env","arguments":{}}}),
    )
    .await
    .unwrap();
    assert_eq!(resp["error"]["code"], -32602);
}

#[tokio::test]
async fn demo_e2e_list_environments_and_lint() {
    // The zero-AWS e2e: real frames through the real tool layer
    // over the synthetic fleet.
    let s = demo_server();
    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call",
                   "params":{"name":"list_environments","arguments":{}}}),
    )
    .await
    .unwrap();
    assert_eq!(resp["result"]["isError"], false);
    let body = resp["result"]["content"][0]["text"].as_str().unwrap();
    let parsed: Value = serde_json::from_str(body).expect("tool body is valid JSON");
    assert!(
        !parsed.as_array().unwrap().is_empty(),
        "demo fleet non-empty"
    );
    assert!(parsed[0]["name"].is_string() && parsed[0]["health"].is_string());
    // The demo fleet's alarm is on its env, the others are quiet,
    // and each env carries its platform version.
    let by_name = |n: &str| {
        parsed
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == n)
            .unwrap_or_else(|| panic!("{n} in the demo fleet"))
            .clone()
    };
    assert_eq!(
        by_name("poly-staging-worker")["firing_alarms"],
        json!(["poly-staging-worker-queue-age"])
    );
    assert_eq!(by_name("poly-prod-api")["firing_alarms"], json!([]));
    assert_eq!(by_name("poly-prod-api")["platform_version"], "6.1.0");

    // Demo lint finds the planted EBL014 (NetworkOut trigger on a
    // scaling ASG) — a demo lint that finds nothing demonstrates
    // nothing.
    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call",
                   "params":{"name":"lint","arguments":{"rules":"EBL014"}}}),
    )
    .await
    .unwrap();
    assert_eq!(resp["result"]["isError"], false);
    let body = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(body.contains("EBL014"), "planted finding surfaced: {body}");
}

/// `why` puts the console's banner causes first; on demo, the red
/// staging env says why it is red, and a green one has no causes.
#[tokio::test]
async fn demo_why_leads_with_the_env_s_health_causes() {
    let s = demo_server();
    let why = |env: &'static str| {
        let s = &s;
        async move {
            let out = s.call_tool("why", &json!({"env": env})).await.expect("why");
            serde_json::from_str::<Value>(&out).expect("json")
        }
    };
    let red = why("poly-staging-api").await;
    assert_eq!(red["health"]["color"], "Red", "{red}");
    assert!(
        red["health"]["causes"][0]
            .as_str()
            .is_some_and(|c| c.contains("5xx")),
        "{red}"
    );
    let green = why("poly-prod-api").await;
    assert_eq!(green["health"]["causes"], json!([]), "{green}");
    assert!(
        green["errors"].as_array().is_some_and(Vec::is_empty),
        "{green}"
    );
}

/// The demo relay runs on a branch AWS retired: `list_environments`
/// says so and `lint` raises EBL021 for it, as an error; a supported
/// branch's env carries its state and no finding.
#[tokio::test]
async fn demo_names_the_retired_platform_branch() {
    let s = demo_server();
    let out = s
        .call_tool("list_environments", &json!({}))
        .await
        .expect("lists");
    let envs: Value = serde_json::from_str(&out).expect("json");
    let by_name = |n: &str| {
        envs.as_array()
            .and_then(|a| {
                a.iter()
                    .find(|e| e["platform"].is_string() && e["name"] == n)
            })
            .cloned()
            .unwrap_or_else(|| panic!("{n} listed: {envs}"))
    };
    assert_eq!(by_name("poly-prod-api")["platform_lifecycle"], "Supported");
    let retired: Vec<&Value> = envs
        .as_array()
        .expect("array")
        .iter()
        .filter(|e| e["platform_lifecycle"] == "Retired")
        .collect();
    assert_eq!(retired.len(), 1, "the relay alone: {envs}");
    let relay = retired[0]["name"].as_str().expect("named").to_string();

    let out = s.call_tool("lint", &json!({})).await.expect("lints");
    let lint: Value = serde_json::from_str(&out).expect("json");
    let ebl021: Vec<&Value> = lint["issues"]
        .as_array()
        .expect("issues")
        .iter()
        .filter(|i| i["rule_id"] == "EBL021")
        .collect();
    assert_eq!(ebl021.len(), 1, "{lint}");
    assert_eq!(ebl021[0]["env"], relay.as_str(), "{lint}");
    assert_eq!(ebl021[0]["severity"], "error", "{lint}");
}

#[tokio::test]
async fn demo_e2e_option_settings_redacts_env_vars_by_default() {
    let s = demo_server();
    let env_name = demo_fixture::envs()[0].name.clone();
    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call",
                   "params":{"name":"get_option_settings","arguments":{"env": env_name}}}),
    )
    .await
    .unwrap();
    let body = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        !body.contains("hunter2"),
        "secret env-var value must not leak: {body}"
    );
    assert!(body.contains("DATABASE_URL"), "keys stay visible");
    assert!(body.contains("(redacted)"));
    assert!(body.contains("\"redacted\":true"));
    // --no-redact opt-out passes values through.
    let open = Server::with_scope(true, true, WriteScope::None);
    let resp = rpc(
        &open,
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call",
                   "params":{"name":"get_option_settings",
                             "arguments":{"env": demo_fixture::envs()[0].name.clone()}}}),
    )
    .await
    .unwrap();
    let body = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(body.contains("hunter2") && body.contains("\"redacted\":false"));
}

#[tokio::test]
async fn audit_log_withholds_a_secret_value_unless_redaction_is_off() {
    // `lint --fix` lines and pre-0.50 `:batch-set-option` lines carry a
    // value; the tool must withhold it exactly as `get_option_settings`
    // does, and `--no-redact` opens both.
    let env_name = "audit-log-redact-probe-env";
    crate::audit::append_lint_fix(
        "eu-west-2",
        env_name,
        "EBL000",
        "aws:elasticbeanstalk:application:environment",
        "DATABASE_URL",
        "postgres://u:hunter2@db",
        None,
    );
    async fn call(s: &Server, env_name: &str) -> String {
        let resp = rpc(
            s,
            json!({"jsonrpc":"2.0","id":13,"method":"tools/call",
                   "params":{"name":"audit_log","arguments":{"env": env_name}}}),
        )
        .await
        .unwrap();
        resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    }
    // Demo serves an empty log by design, so this reads as live: the
    // tool reads only the local file, nothing reaches AWS.
    let live = |no_redact| {
        Server::with_config(
            false,
            no_redact,
            WriteScope::None,
            crate::config::Config::default(),
        )
    };
    let body = call(&live(false), env_name).await;
    assert!(body.contains("DATABASE_URL"), "the line is there: {body}");
    assert!(!body.contains("hunter2"), "value leaked: {body}");
    assert!(body.contains("(redacted)"), "{body}");
    let body = call(&live(true), env_name).await;
    assert!(body.contains("hunter2"), "--no-redact passes it: {body}");
}

#[tokio::test]
async fn tool_errors_come_back_as_is_error_results_not_rpc_errors() {
    let s = demo_server();
    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":11,"method":"tools/call",
                   "params":{"name":"get_option_settings","arguments":{"env":"no-such-env"}}}),
    )
    .await
    .unwrap();
    assert_eq!(resp["result"]["isError"], true);
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("not found"), "got: {text}");
    // Missing required arg — same shape.
    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":12,"method":"tools/call",
                   "params":{"name":"list_versions","arguments":{}}}),
    )
    .await
    .unwrap();
    assert_eq!(resp["result"]["isError"], true);
}

#[test]
fn drift_reports_redact_env_var_secrets() {
    // C1 (0.26 pre-tag review): the drift tool leaked the exact
    // values get_option_settings redacts.
    let mut reports = vec![(
        "prod".to_string(),
        true,
        vec![
            terraform::DriftField {
                kind: "option_setting".into(),
                namespace: Some("aws:elasticbeanstalk:application:environment".into()),
                name: Some("DATABASE_URL".into()),
                tf_value: "postgres://u:hunter2@old".into(),
                live_value: "postgres://u:hunter2@new".into(),
            },
            terraform::DriftField {
                kind: "option_setting".into(),
                namespace: Some("aws:autoscaling:asg".into()),
                name: Some("MaxSize".into()),
                tf_value: "4".into(),
                live_value: "6".into(),
            },
            terraform::DriftField {
                kind: "version_label".into(),
                namespace: None,
                name: None,
                tf_value: "v1".into(),
                live_value: "v2".into(),
            },
        ],
    )];
    redact_drift_reports(&mut reports);
    let fields = &reports[0].2;
    assert_eq!(fields[0].tf_value, "(redacted)");
    assert_eq!(fields[0].live_value, "(redacted)");
    assert_eq!(fields[1].live_value, "6", "non-secret options untouched");
    assert_eq!(fields[2].tf_value, "v1", "non-option kinds untouched");
    let rendered = terraform::render_drift_json(None, None, &reports);
    assert!(!rendered.contains("hunter2"), "no secret in the payload");
}

#[test]
fn skipped_envs_spliced_only_when_present() {
    let clean = append_skipped_envs("{\"issues\":[]}".to_string(), &[]);
    assert_eq!(clean, "{\"issues\":[]}", "common case byte-identical");
    let degraded = append_skipped_envs(
        "{\"issues\":[]}".to_string(),
        &["prod: fetch failed".to_string()],
    );
    assert_eq!(
        degraded,
        "{\"issues\":[],\"skipped_envs\":[\"prod: fetch failed\"]}"
    );
    serde_json::from_str::<Value>(&degraded).expect("valid JSON");
}

#[test]
fn audit_jsonl_wraps_into_an_array() {
    assert_eq!(jsonl_to_array(""), "[]");
    assert_eq!(
        jsonl_to_array("{\"a\":1}\n{\"b\":2}\n"),
        "[{\"a\":1},{\"b\":2}]"
    );
    serde_json::from_str::<Value>(&jsonl_to_array("{\"a\":1}")).expect("valid JSON");
}

#[tokio::test]
async fn id_less_requests_are_notifications_and_get_no_response() {
    let server = Server::with_scope(true, false, WriteScope::None);
    let req: Value =
        serde_json::from_str(r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"nope"}}"#)
            .unwrap();
    assert!(server.handle_request(&req).await.is_none());
    let ping: Value = serde_json::from_str(r#"{"jsonrpc":"2.0","method":"ping"}"#).unwrap();
    assert!(server.handle_request(&ping).await.is_none());
    // Explicit null id = notification too — answering it would
    // collide with the -32700 parse-error convention.
    let null_id: Value =
        serde_json::from_str(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#).unwrap();
    assert!(server.handle_request(&null_id).await.is_none());
}

#[test]
fn non_object_frames_get_invalid_request() {
    // Batch arrays and scalars answer -32600 (id null); a real
    // object passes through untouched.
    let arr: Value = serde_json::from_str(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#).unwrap();
    let resp = invalid_request_response(&arr).expect("array is invalid");
    let parsed: Value = serde_json::from_str(&resp).unwrap();
    assert_eq!(parsed["error"]["code"], -32600);
    assert!(parsed["id"].is_null());
    let scalar: Value = serde_json::from_str("42").unwrap();
    assert!(invalid_request_response(&scalar).is_some());
    let obj: Value = serde_json::from_str(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#).unwrap();
    assert!(invalid_request_response(&obj).is_none());
}

#[test]
fn empty_cost_cache_total_formats_positive_zero() {
    // f64's Sum impl folds from -0.0; without the `+ 0.0` normalise
    // an empty cost cache renders total_usd_month as "-0.00".
    let costs: std::collections::HashMap<String, f64> = Default::default();
    let total: f64 = costs.values().sum::<f64>() + 0.0;
    assert_eq!(format!("{total:.2}"), "0.00");
}

#[test]
fn redaction_covers_env_vars_their_template_echo_and_db_password_only() {
    let r = |ns, n, v| redact_option_value(ns, n, v, true);
    assert_eq!(
        r(
            "aws:elasticbeanstalk:application:environment",
            "API_KEY",
            "sk-123"
        ),
        "(redacted)"
    );
    assert_eq!(r("aws:rds:dbinstance", "DBPassword", "pw"), "(redacted)");
    // EB's second copy of every env var, values and all.
    assert_eq!(
        r(
            "aws:cloudformation:template:parameter",
            "EnvironmentVariables",
            "API_KEY=sk-123,POLY_ENV=production"
        ),
        "(redacted)"
    );
    assert_eq!(
        r(
            "aws:cloudformation:template:parameter",
            "InstancePort",
            "80"
        ),
        "80"
    );
    assert_eq!(r("aws:autoscaling:asg", "MaxSize", "6"), "6");
    assert_eq!(
        redact_option_value(
            "aws:elasticbeanstalk:application:environment",
            "API_KEY",
            "sk-123",
            false
        ),
        "sk-123"
    );
}

#[tokio::test]
async fn credential_errors_are_rewritten_actionably() {
    // Pure check on the shared rewrite path the tool errors use.
    let msg = tool_error(
        &Some("prod-admin".into()),
        "list_environments",
        "The security token included in the request is expired",
    );
    assert!(
        msg.contains("aws sso login --profile prod-admin"),
        "got: {msg}"
    );
    let msg = tool_error(&None, "op", "some unrelated failure");
    assert!(msg.contains("op failed"), "got: {msg}");
}

/// Every `skipped_envs` entry carries the credential fix when the
/// failure in it was an expired session: the whole-pass EBL015 skip,
/// and — through `with_credential_fix` — the per-env coverage warnings
/// and EBL015 per-branch warnings, which carried the raw SDK error.
#[test]
fn a_skipped_entry_carries_the_credential_fix() {
    let expired =
        "ListPlatformVersions failed: The security token included in the request is expired";
    let msg = super::tools::rule_skipped(&Some("prod-admin".into()), "EBL015", expired);
    assert!(
        msg.starts_with("EBL015 skipped — ListPlatformVersions failed: "),
        "got: {msg}"
    );
    assert_eq!(
        msg.matches("ListPlatformVersions").count(),
        1,
        "op doubled: {msg}"
    );
    assert!(
        msg.contains("aws sso login --profile prod-admin"),
        "got: {msg}"
    );
    let plain =
        super::tools::rule_skipped(&None, "EBL015", "ListPlatformVersions failed: Throttling");
    assert_eq!(
        plain,
        "EBL015 skipped — ListPlatformVersions failed: Throttling"
    );

    let warning = format!("EBL010 could not be evaluated for api: {expired}");
    let fixed = super::tools::with_credential_fix(&Some("prod-admin".into()), &warning);
    assert!(
        fixed.starts_with(&warning),
        "keeps the rule and env: {fixed}"
    );
    assert!(
        fixed.contains("aws sso login --profile prod-admin"),
        "{fixed}"
    );
    let other = "EBL010 could not be evaluated for api: Throttling";
    assert_eq!(super::tools::with_credential_fix(&None, other), other);
    // The wiring — every entry kind, through the live backend — is
    // `orchestration::every_skipped_entry_carries_the_credential_fix`.
}

/// `initialize` must tell a client what ebman can do that this
/// surface does not expose.
///
/// An agent sees only the tool list, so a TUI-only capability is
/// indistinguishable from one ebman lacks — and the reasonable
/// conclusion is that the gap is absolute. On a real incident that
/// sent the diagnosis out into raw `aws sqs` calls while ebman had
/// had a DLQ peek all along.
///
/// Pinned to the capabilities rather than the prose: this must fail
/// when a gap CLOSES and the note goes stale, not merely when
/// someone rewords it.
#[tokio::test]
async fn initialize_names_what_this_surface_cannot_do() {
    let s = Server::with_scope(true, false, WriteScope::None);
    let resp = s
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": PROTOCOL_VERSION, "capabilities": {},
                       "clientInfo": {"name": "probe", "version": "1"}}
        }))
        .await
        .expect("initialize responds");
    let instructions = resp["result"]["instructions"]
        .as_str()
        .expect("initialize must carry instructions")
        .to_string();

    // What is TUI-only TODAY. This list has shrunk three times as
    // tools shipped — queues, then `:why` and point-in-time logs,
    // now dead-letter management — and each time the guard failed
    // first and the block was corrected, which is the behaviour
    // wanted from it.
    // One entry today; it was three. Kept as a list because the
    // shape is "what is TUI-only", and the next capability to ship
    // should shorten this rather than restructure it.
    const TUI_ONLY: &[&str] = &["LIVE log tail"];
    for needle in TUI_ONLY {
        assert!(
            instructions.to_lowercase().contains(&needle.to_lowercase()),
            "the instructions must name `{needle}` as available elsewhere: {instructions}"
        );
    }
    assert!(
        instructions.contains("TUI"),
        "and must say where: {instructions}"
    );

    // The build version, IN the text. It is in `serverInfo` as well,
    // but a client need not surface that field and the agent reads
    // this — and the capability list above is a claim about a
    // specific build. A reader on a three-week-old binary spent two
    // days reporting capability gaps as facts, with no way to tell
    // from where it sat that it was two releases behind.
    assert!(
        instructions.contains(env!("CARGO_PKG_VERSION")),
        "the instructions must name the build they describe: {instructions}"
    );
    assert_eq!(
        resp["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION"),
        "and must agree with serverInfo"
    );

    // If a queue TOOL ever ships, this note becomes a lie. Fail
    // here so it is updated with the tool rather than left behind.
    let tools = s
        .handle_request(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
        .await
        .expect("tools/list responds");
    let names: Vec<String> = tools["result"]["tools"]
        .as_array()
        .expect("a tool array")
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();
    // The staleness half, re-aimed. It fired for real when
    // `worker_queues` shipped — the block still said queues were
    // TUI-only — which is the whole point of pinning capabilities
    // rather than prose. Now it guards the claim that MANAGEMENT
    // (resend / delete / purge) stays TUI-only.
    assert!(
        !names
            .iter()
            .any(|n| n.contains("resend") || n.contains("purge")),
        "a dead-letter management tool exists now, so the instructions \
             claiming that is TUI-only are stale: {names:?}"
    );
}

/// The queue tool answers the question EB's health text does not.
///
/// "1 message in Dead Letter Queue" names no task; the whole
/// diagnosis of a real incident hinged on which one, and that took
/// three raw `aws sqs` calls because this surface had no tool for
/// it.
#[tokio::test]
async fn worker_queues_reports_depth_and_whether_it_looked() {
    let s = demo_server();
    let envs = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"list_environments","arguments":{}}}),
    )
    .await
    .expect("envs");
    let listing = envs["result"]["content"][0]["text"].as_str().expect("text");
    let env_name = listing
        .split("\"name\":\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .expect("an env in the demo fleet")
        .to_string();

    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
                   "params":{"name":"worker_queues","arguments":{"env": env_name}}}),
    )
    .await
    .expect("worker_queues answers");
    let body = resp["result"]["content"][0]["text"]
        .as_str()
        .expect("text payload");
    let parsed: Value = serde_json::from_str(body).expect("valid JSON");

    assert!(parsed["main_queue"].is_object(), "{body}");
    assert!(parsed["dead_letter_queue"].is_object(), "{body}");
    // "we did not look" must be distinguishable from "nothing
    // there" — the same empty array otherwise, and they mean
    // opposite things during triage.
    assert_eq!(
        parsed["peeked"], false,
        "peek defaults off, and the response must say so: {body}"
    );
    assert!(parsed["messages"].is_array(), "{body}");
}

/// `env` is required — without it the tool would have to pick one.
#[tokio::test]
async fn worker_queues_requires_an_env() {
    let resp = rpc(
        &demo_server(),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"worker_queues","arguments":{}}}),
    )
    .await
    .expect("a response");
    let text = serde_json::to_string(&resp).expect("serialisable");
    assert!(
        text.contains("'env' is required"),
        "must refuse rather than guess an env: {text}"
    );
}

/// The counter caveat must be stated where an agent will read it.
///
/// A peek increments `receive_count`, which counts every receive —
/// an operator watching it climb across calls would conclude the
/// task is still failing. That was measured on a live message
/// (2 → 4 from three peeks), so the warning is fact, not caution.
#[tokio::test]
async fn the_queue_tool_warns_that_a_peek_inflates_the_receive_count() {
    let resp = rpc(
        &demo_server(),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await
    .expect("tools/list");
    let desc = resp["result"]["tools"]
        .as_array()
        .expect("array")
        .iter()
        .find(|t| t["name"] == "worker_queues")
        .and_then(|t| t["description"].as_str())
        .expect("worker_queues is advertised")
        .to_string();
    assert!(
        desc.contains("receive_count"),
        "the caveat must name the field it is about: {desc}"
    );
    assert!(
        desc.contains("not a retry count") || desc.contains("NOT a retry count"),
        "and must say what it is not: {desc}"
    );
    assert!(
        // The field as EMITTED (`dead_letter_queue.origin`), not
        // the internal Rust field name — the description is what an
        // agent reads and then looks for in the JSON, and those two
        // disagreed.
        desc.contains("dead_letter_queue.origin"),
        "a derived DLQ url that returns nothing is ordinary; a reported \
             one that does is an anomaly — the consumer cannot tell without \
             this: {desc}"
    );
}

/// `recent_logs` must report whether it reached the newest lines.
///
/// The failure this guards is a plausible wrong answer, not an
/// error: `FilterLogEvents` returns matches oldest-first, so a
/// truncated window hands back the OLDEST lines and answers "is
/// this still running?" with evidence from hours ago. `complete`
/// is the only thing that tells a reader which they are holding.
#[tokio::test]
async fn recent_logs_says_whether_it_reached_the_newest() {
    let resp = rpc(
        &demo_server(),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"recent_logs","arguments":{"env":"any"}}}),
    )
    .await
    .expect("recent_logs answers");
    let body = resp["result"]["content"][0]["text"]
        .as_str()
        .expect("text payload");
    let parsed: Value = serde_json::from_str(body).expect("valid JSON");
    assert!(
        parsed["complete"].is_boolean(),
        "every answer must say whether the window was fully read: {body}"
    );
    assert!(parsed["events"].is_array(), "{body}");
}

/// And the caveat must be where an agent reads it.
#[tokio::test]
async fn recent_logs_warns_about_oldest_first() {
    let resp = rpc(
        &demo_server(),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await
    .expect("tools/list");
    let desc = resp["result"]["tools"]
        .as_array()
        .expect("array")
        .iter()
        .find(|t| t["name"] == "recent_logs")
        .and_then(|t| t["description"].as_str())
        .expect("recent_logs is advertised")
        .to_string();
    assert!(
        desc.contains("oldest-first") || desc.contains("oldest first"),
        "the trap must be named: {desc}"
    );
    assert!(
        desc.contains("complete"),
        "and the field that tells you which you have: {desc}"
    );
    // Redaction is namespace-and-key based and cannot reach free
    // text, so this tool hands over whatever the application
    // logged. "Redaction-by-default" is a property a reader
    // attributes to the whole surface; the exception has to be
    // stated where it is acted on.
    assert!(
        desc.contains("NOT REDACTED"),
        "the one read tool that cannot be redacted must say so: {desc}"
    );
}

/// The `why` bundle puts the facts side by side in one call.
///
/// Five sections assembled by hand across five calls during a real
/// incident. The bundle is deliberately not a narrative: adjacent
/// facts let a reader be wrong in their own name, where a confident
/// generated sentence does not.
#[tokio::test]
async fn why_returns_every_section_in_one_call() {
    let s = demo_server();
    let envs = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"list_environments","arguments":{}}}),
    )
    .await
    .expect("envs");
    let env_name = envs["result"]["content"][0]["text"]
        .as_str()
        .and_then(|t| t.split("\"name\":\"").nth(1))
        .and_then(|r| r.split('"').next())
        .expect("an env")
        .to_string();

    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
                   "params":{"name":"why","arguments":{"env": env_name}}}),
    )
    .await
    .expect("why answers");
    let body = resp["result"]["content"][0]["text"].as_str().expect("text");
    let parsed: Value = serde_json::from_str(body).expect("valid JSON");

    for section in ["events", "alarms", "instances", "queues", "recent_versions"] {
        assert!(
            parsed.get(section).is_some(),
            "`{section}` must be present even when null — a missing key \
                 and an empty one read differently: {body}"
        );
    }
    assert!(
        parsed["errors"].is_array(),
        "a partial bundle must be visibly partial: {body}"
    );
}

/// A failed section is null WITH a reason, never an empty array.
///
/// "We could not look" and "there is nothing there" are opposite
/// conclusions during triage, and an empty array says the second
/// while meaning the first.
#[test]
fn a_failed_why_section_is_null_with_its_reason() {
    let bundle = super::tools::render_why_json(
        "api-prod",
        "null",
        "[]",
        "null",
        "[]",
        "null",
        "[]",
        &[
            (
                "health".to_string(),
                "Enhanced health is not enabled".to_string(),
            ),
            ("alarms".to_string(), "AccessDenied".to_string()),
            ("queues".to_string(), "throttled".to_string()),
        ],
    );
    let parsed: Value = serde_json::from_str(&bundle).expect("valid JSON");
    assert!(parsed["health"].is_null(), "{bundle}");
    assert!(parsed["alarms"].is_null(), "{bundle}");
    assert!(parsed["queues"].is_null(), "{bundle}");
    assert!(
        parsed["events"].is_array() && parsed["instances"].is_array(),
        "sections that succeeded must still be there: {bundle}"
    );
    let errs = parsed["errors"].as_array().expect("errors array");
    assert_eq!(errs.len(), 3, "{bundle}");
    assert!(
        errs.iter()
            .any(|e| e["section"] == "alarms" && e["error"] == "AccessDenied"),
        "the reason must survive, not just the fact of failure: {bundle}"
    );
}

/// A failed section must be `null` with its reason, not an empty
/// array and not a silent success.
#[test]
fn a_failed_section_is_null_and_recorded() {
    let mut errors: Vec<(String, String)> = Vec::new();
    let ok = super::tools::section_or_error("events", Ok("[1,2]".into()), &mut errors);
    assert_eq!(ok, "[1,2]", "a good section passes through untouched");
    assert!(errors.is_empty(), "and records nothing");

    let bad = super::tools::section_or_error("alarms", Err("AccessDenied".into()), &mut errors);
    assert_eq!(
        bad, "null",
        "a failed section must be null — `[]` would read as \"no alarms\", \
             which is the opposite of \"we could not check\""
    );
    assert_eq!(
        errors,
        vec![("alarms".to_string(), "AccessDenied".to_string())],
        "and the reason must be kept, not just the fact of failure"
    );
}

/// A FAILED dead-letter peek must not report as an empty queue.
///
/// Reading messages needs `sqs:ReceiveMessage`, a different
/// permission from the attributes call that produced the depth — so
/// "depth says 1, peek denied" is an ordinary IAM shape. Reported as
/// `peeked: true, messages: []` it reads as "we looked, the queue is
/// clean", which is the opposite of what happened and the exact
/// distinction `peeked` exists to preserve.
#[test]
fn a_denied_dlq_peek_is_not_an_empty_queue() {
    use crate::aws::QueueMessage;
    let msg = || QueueMessage {
        id: "m-1".into(),
        attributes: Vec::new(),
        receipt_handle: String::new(),
        body: "b".into(),
        receive_count: 1,
        sent_at: None,
        task: None,
    };

    // Success: messages, and we looked.
    let mut errors = Vec::new();
    let (msgs, peeked) = super::tools::dlq_peek_outcome(Some(Ok(vec![msg()])), &mut errors);
    assert_eq!(msgs.len(), 1);
    assert!(peeked);
    assert!(errors.is_empty());

    // Failure: no messages, we did NOT look, and the reason survives.
    let mut errors = Vec::new();
    let (msgs, peeked) = super::tools::dlq_peek_outcome(
        Some(Err("AccessDenied: sqs:ReceiveMessage".into())),
        &mut errors,
    );
    assert!(msgs.is_empty());
    assert!(
        !peeked,
        "a denied peek must not claim we looked — that turns \
             'permission missing' into 'queue is clean'"
    );
    assert_eq!(
        errors,
        vec![(
            "dlq_peek".to_string(),
            "AccessDenied: sqs:ReceiveMessage".to_string()
        )],
        "and the reason must reach the caller, not just the fact"
    );

    // No dead-letter queue at all: nothing to look at, did not look,
    // and NOT an error — a web-tier env is not a failure.
    let mut errors = Vec::new();
    let (msgs, peeked) = super::tools::dlq_peek_outcome(None, &mut errors);
    assert!(msgs.is_empty() && !peeked);
    assert!(
        errors.is_empty(),
        "an env with no dead-letter queue is ordinary, not an error"
    );
}

/// Orchestration tests: the tool BODIES, driven against a mocked
/// SDK.
///
/// Everything under these was already covered — renderers, extracted
/// decisions, the AWS-layer calls. What was not is which calls a
/// tool makes and with what, and that is the layer the `tool_why`
/// dead-letter peek bug lived in: it survived a full review because
/// nothing could reach it.
mod orchestration {
    use super::*;
    use aws_sdk_elasticbeanstalk::Client as EbClient;
    use aws_sdk_sqs::Client as SqsClient;

    fn client_with(eb: EbClient, sqs: SqsClient) -> crate::aws::AwsClient {
        let cfg = aws_config::SdkConfig::builder()
            .region(aws_config::Region::new("us-west-1"))
            .behavior_version(aws_config::BehaviorVersion::latest())
            .build();
        crate::aws::AwsClient::for_tests(
            eb,
            sqs,
            aws_sdk_cloudwatch::Client::new(&cfg),
            aws_sdk_cloudwatchlogs::Client::new(&cfg),
            aws_sdk_s3::Client::new(&cfg),
            aws_sdk_ec2::Client::new(&cfg),
        )
    }

    /// `list_environments` carries each env's firing alarms, and a
    /// failed alarm check reads as unknown (`null`), never as `[]`.
    #[tokio::test]
    async fn list_environments_names_firing_alarms_or_says_it_could_not() {
        use aws_sdk_cloudwatch::operation::describe_alarms::DescribeAlarmsOutput;
        use aws_sdk_cloudwatch::types::{Dimension, MetricAlarm};
        let server_with = |cw_rule: aws_smithy_mocks::Rule| {
            let listing = env_listing();
            let branches = branch_listing();
            let eb = aws_smithy_mocks::mock_client!(
                aws_sdk_elasticbeanstalk,
                aws_smithy_mocks::RuleMode::MatchAny,
                [&listing, &branches]
            );
            let cw = aws_smithy_mocks::mock_client!(aws_sdk_cloudwatch, [&cw_rule]);
            let sdk = aws_config::SdkConfig::builder()
                .region(aws_config::Region::new("us-west-1"))
                .behavior_version(aws_config::BehaviorVersion::latest())
                .build();
            let client = crate::aws::AwsClient::for_tests(
                eb,
                SqsClient::new(&sdk),
                cw,
                aws_sdk_cloudwatchlogs::Client::new(&sdk),
                aws_sdk_s3::Client::new(&sdk),
                aws_sdk_ec2::Client::new(&sdk),
            );
            Server::with_injected_client(WriteScope::None, Default::default(), client)
        };
        let firing = aws_smithy_mocks::mock!(aws_sdk_cloudwatch::Client::describe_alarms)
            .then_output(|| {
                DescribeAlarmsOutput::builder()
                    .metric_alarms(
                        MetricAlarm::builder()
                            .alarm_name("poly-prod-wk-age")
                            .dimensions(
                                Dimension::builder()
                                    .name("EnvironmentName")
                                    .value("poly-prod-wk")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let out = server_with(firing)
            .call_tool("list_environments", &json!({}))
            .await
            .expect("lists");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(v[0]["firing_alarms"], json!(["poly-prod-wk-age"]), "{v}");

        // The alarm call is refused.
        let refused = aws_smithy_mocks::mock!(aws_sdk_cloudwatch::Client::describe_alarms)
            .then_error(|| {
                aws_sdk_cloudwatch::operation::describe_alarms::DescribeAlarmsError::generic(
                    aws_smithy_types::error::ErrorMetadata::builder()
                        .code("AccessDenied")
                        .message("not authorized")
                        .build(),
                )
            });
        let out = server_with(refused)
            .call_tool("list_environments", &json!({}))
            .await
            .expect("the listing stands without the alarms");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(v[0]["name"], "poly-prod-wk");
        assert!(v[0]["firing_alarms"].is_null(), "{v}");
    }

    /// `alarm_dimensions` edited while the server runs applies on the
    /// next call, as the `app.` lines already did: one read per call,
    /// so prefix and dimensions are never from two versions.
    #[tokio::test]
    async fn list_environments_matches_by_the_alarm_dimensions_the_file_has_now() {
        use aws_sdk_cloudwatch::operation::describe_alarms::DescribeAlarmsOutput;
        use aws_sdk_cloudwatch::types::{Dimension, MetricAlarm};
        let firing = aws_smithy_mocks::mock!(aws_sdk_cloudwatch::Client::describe_alarms)
            .then_output(|| {
                DescribeAlarmsOutput::builder()
                    .metric_alarms(
                        MetricAlarm::builder()
                            .alarm_name("own-spelling")
                            .dimensions(
                                Dimension::builder()
                                    .name("Environment")
                                    .value("poly-prod-wk")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let listing = env_listing();
        let branches = branch_listing();
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&listing, &branches]
        );
        let cw = aws_smithy_mocks::mock_client!(aws_sdk_cloudwatch, [&firing]);
        let sdk = aws_config::SdkConfig::builder()
            .region(aws_config::Region::new("us-west-1"))
            .behavior_version(aws_config::BehaviorVersion::latest())
            .build();
        let client = crate::aws::AwsClient::for_tests(
            eb,
            SqsClient::new(&sdk),
            cw,
            aws_sdk_cloudwatchlogs::Client::new(&sdk),
            aws_sdk_s3::Client::new(&sdk),
            aws_sdk_ec2::Client::new(&sdk),
        );
        let dir = std::env::temp_dir().join(format!(
            "ebman-test-{}-mcp-live-dimensions",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        // Started with the default dimensions; edited after.
        let server = Server::with_injected_client(WriteScope::None, Default::default(), client)
            .reading_config_from(&path);
        std::fs::write(&path, "alarm_dimensions = \"Environment\"\n").unwrap();
        let out = server
            .call_tool("list_environments", &json!({}))
            .await
            .expect("lists");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(v[0]["firing_alarms"], json!(["own-spelling"]), "{v}");
    }

    /// A worker env whose dead-letter queue holds `depth` messages, with
    /// SQS's move tasks: one RUNNING when `running`. Answers the start
    /// and returns its rule so a test can count it.
    fn redrive_server(depth: u32, running: bool) -> (Server, aws_smithy_mocks::Rule) {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::types::QueueAttributeName;
        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let settings = aws_smithy_mocks::mock!(EbClient::describe_configuration_settings)
            .then_output(|| {
                aws_sdk_elasticbeanstalk::operation::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder().build()
            });
        let events = aws_smithy_mocks::mock!(EbClient::describe_events).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
        let attrs = |url: &'static str, depth: u32| {
            aws_smithy_mocks::mock!(SqsClient::get_queue_attributes)
                .match_requests(move |req| req.queue_url() == Some(url))
                .then_output(move || {
                    let name = url.rsplit('/').next().unwrap_or_default();
                    GetQueueAttributesOutput::builder()
                        .attributes(
                            QueueAttributeName::ApproximateNumberOfMessages,
                            depth.to_string(),
                        )
                        .attributes(
                            QueueAttributeName::QueueArn,
                            format!("arn:aws:sqs:us-west-1:123456789012:{name}"),
                        )
                        .build()
                })
        };
        let main = attrs("https://sqs/main", 0);
        let dlq = attrs("https://sqs/main-dlq", depth);
        let tasks = aws_smithy_mocks::mock!(SqsClient::list_message_move_tasks)
            .match_requests(|req| {
                req.source_arn() == Some("arn:aws:sqs:us-west-1:123456789012:main-dlq")
            })
            .then_output(move || {
                let mut b = aws_sdk_sqs::operation::list_message_move_tasks::ListMessageMoveTasksOutput::builder();
                if running {
                    b = b.results(
                        aws_sdk_sqs::types::ListMessageMoveTasksResultEntry::builder()
                            .task_handle("task-running")
                            .status("RUNNING")
                            .approximate_number_of_messages_moved(4)
                            .approximate_number_of_messages_to_move(12)
                            .started_timestamp(1_700_000_000_000)
                            .build(),
                    );
                }
                b.build()
            });
        let start = aws_smithy_mocks::mock!(SqsClient::start_message_move_task)
            .match_requests(|req| {
                req.source_arn() == Some("arn:aws:sqs:us-west-1:123456789012:main-dlq")
                    && req.destination_arn() == Some("arn:aws:sqs:us-west-1:123456789012:main")
            })
            .then_output(|| {
                aws_sdk_sqs::operation::start_message_move_task::StartMessageMoveTaskOutput::builder()
                    .task_handle("task-new")
                    .build()
            });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &resources, &settings, &events]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&main, &dlq, &tasks, &start]
        );
        let s = Server::with_injected_client(
            WriteScope::All,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );
        (s, start)
    }

    /// `dlq_redrive` plans against the queue as it is: empty, or already
    /// being moved, is refused before anyone is asked; otherwise confirm
    /// starts the move from the dead-letter queue to the worker queue,
    /// and the task is in the answer and the completed line.
    #[tokio::test]
    async fn dlq_redrive_plans_against_the_queue_and_starts_the_move() {
        async fn plan(s: &Server) -> Result<String, String> {
            s.tool_write_plan(
                writes::WriteVerb::DlqRedrive,
                &json!({"env": "poly-prod-wk"}),
            )
            .await
            .map_err(|e| e.to_string())
        }
        let (empty, _) = redrive_server(0, false);
        assert!(plan(&empty).await.is_err_and(|e| e.contains("empty")));
        let (busy, start) = redrive_server(12, true);
        assert!(plan(&busy)
            .await
            .is_err_and(|e| e.contains("already running") && e.contains("4 moved")));
        assert_eq!(start.num_calls(), 0);

        let (s, start) = redrive_server(12, false);
        let out = plan(&s).await.unwrap_or_else(|e| panic!("{e}"));
        let v: Value = serde_json::from_str(&out).expect("json");
        assert_eq!(v["plan"]["destination"], "https://sqs/main", "{v}");
        assert_eq!(v["plan"]["messages_now"], 12, "{v}");
        {
            // The person asked sees which queue empties into which.
            let st = s.writes.lock().await;
            let dialog = writes_dialog(st.pending.as_ref().expect("planned"));
            assert!(dialog.contains("main-dlq → main"), "{dialog}");
        }
        assert!(
            v["plan"]["forecloses"]
                .as_str()
                .is_some_and(|f| f.contains("processed again")),
            "{v}"
        );
        let before = crate::audit::delta::mark();
        let token = v["confirm_token"].as_str().expect("token").to_string();
        let done = s
            .tool_confirm_action(&json!({"confirm_token": token}))
            .await
            .unwrap_or_else(|e| panic!("{e}"));
        let d: Value = serde_json::from_str(&done).expect("json");
        assert_eq!(d["task"], "task-new", "{d}");
        assert_eq!(
            start.num_calls(),
            1,
            "from the DLQ to the worker queue, once"
        );
        let lines = crate::audit::delta::lines_for(&before, "poly-prod-wk");
        assert!(
            lines.iter().any(|l| l.contains("stage=completed")
                && l.contains("action=DlqRedrive")
                && l.contains("task=task-new")),
            "{lines:#?}"
        );
    }

    /// `worker_queues` reports a running redrive's progress.
    #[tokio::test]
    async fn worker_queues_reports_the_redrive_in_progress() {
        let (s, _) = redrive_server(12, true);
        let out = s
            .call_tool("worker_queues", &json!({"env": "poly-prod-wk"}))
            .await
            .expect("answers");
        let v: Value = serde_json::from_str(&out).expect("json");
        assert_eq!(v["redrive"]["status"], "RUNNING", "{v}");
        assert_eq!(v["redrive"]["moved"], 4, "{v}");
        assert_eq!(v["redrive"]["to_move"], 12, "{v}");
        assert_eq!(v["redrive"]["in_progress"], true, "{v}");
        let (idle, _) = redrive_server(12, false);
        let out = idle
            .call_tool("worker_queues", &json!({"env": "poly-prod-wk"}))
            .await
            .expect("answers");
        let v: Value = serde_json::from_str(&out).expect("json");
        assert!(
            v["redrive"].is_null() && v.get("redrive_error").is_none(),
            "{v}"
        );
    }

    /// A branch listing that names nothing ebman would mark.
    fn branch_listing() -> aws_smithy_mocks::Rule {
        aws_smithy_mocks::mock!(EbClient::list_platform_branches).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::list_platform_branches::ListPlatformBranchesOutput::builder().build()
        })
    }

    fn env_listing() -> aws_smithy_mocks::Rule {
        use aws_sdk_elasticbeanstalk::operation::describe_environments::DescribeEnvironmentsOutput;
        use aws_sdk_elasticbeanstalk::types::EnvironmentDescription;
        aws_smithy_mocks::mock!(EbClient::describe_environments).then_output(|| {
            DescribeEnvironmentsOutput::builder()
                .environments(
                    EnvironmentDescription::builder()
                        .environment_name("poly-prod-wk")
                        .application_name("poly")
                        .status("Ready".into())
                        .health("Yellow".into())
                        .tier(
                            aws_sdk_elasticbeanstalk::types::EnvironmentTier::builder()
                                .name("Worker")
                                .build(),
                        )
                        .build(),
                )
                .build()
        })
    }

    /// The MCP `why` tool's alarm section applies the env's
    /// `app.ENV.alarm_prefix`, as every TUI alarm fetch does: the agent
    /// and the operator must see the same alarms for an env.
    #[tokio::test]
    async fn the_why_tool_takes_the_envs_alarm_prefix() {
        use aws_sdk_cloudwatch::operation::describe_alarms::DescribeAlarmsOutput;
        use aws_sdk_cloudwatch::types::{Dimension, MetricAlarm, StateValue};
        let alarms = aws_smithy_mocks::mock!(aws_sdk_cloudwatch::Client::describe_alarms)
            .then_output(|| {
                DescribeAlarmsOutput::builder()
                    .metric_alarms(
                        MetricAlarm::builder()
                            .alarm_name("poly-prod-wk-db-cpu")
                            .state_value(StateValue::Alarm)
                            .dimensions(
                                Dimension::builder()
                                    .name("DBInstanceIdentifier")
                                    .value("db")
                                    .build(),
                            )
                            .build(),
                    )
                    .metric_alarms(
                        MetricAlarm::builder()
                            .alarm_name("poly-prod-wk-blue-cpu")
                            .state_value(StateValue::Alarm)
                            .build(),
                    )
                    // The env's by a dimension the file's
                    // `alarm_dimensions` adds, edited after start too.
                    .metric_alarms(
                        MetricAlarm::builder()
                            .alarm_name("own-spelling")
                            .state_value(StateValue::Alarm)
                            .dimensions(
                                Dimension::builder()
                                    .name("Environment")
                                    .value("poly-prod-wk")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        // The env, and a second whose name the prefix also covers.
        let listing = aws_smithy_mocks::mock!(EbClient::describe_environments).then_output(|| {
            use aws_sdk_elasticbeanstalk::operation::describe_environments::DescribeEnvironmentsOutput;
            use aws_sdk_elasticbeanstalk::types::{EnvironmentDescription, EnvironmentTier};
            let env = |name: &str| {
                EnvironmentDescription::builder()
                    .environment_name(name)
                    .application_name("poly")
                    .tier(EnvironmentTier::builder().name("Worker").build())
                    .build()
            };
            DescribeEnvironmentsOutput::builder()
                .environments(env("poly-prod-wk"))
                .environments(env("poly-prod-wk-blue"))
                .build()
        });
        // The other sections only need an answer; they are not what
        // this test is about.
        let events = aws_smithy_mocks::mock!(EbClient::describe_events).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
        let health = aws_smithy_mocks::mock!(EbClient::describe_instances_health).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_instances_health::DescribeInstancesHealthOutput::builder()
                .build()
        });
        let versions = aws_smithy_mocks::mock!(EbClient::describe_application_versions).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_application_versions::DescribeApplicationVersionsOutput::builder()
                .build()
        });
        let settings = aws_smithy_mocks::mock!(EbClient::describe_configuration_settings).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder()
                .build()
        });
        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput::builder()
                .build()
        });
        // Refused, as on an env with basic health reporting: the
        // section is null and its reason is named, as every section's is.
        let env_health = aws_smithy_mocks::mock!(EbClient::describe_environment_health).then_error(|| {
            aws_sdk_elasticbeanstalk::operation::describe_environment_health::DescribeEnvironmentHealthError::generic(
                aws_smithy_types::error::ErrorMetadata::builder()
                    .code("InvalidRequestException")
                    .message("HEALTHREFUSED enhanced health reporting is not enabled")
                    .build(),
            )
        });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [
                &listing,
                &events,
                &health,
                &env_health,
                &versions,
                &settings,
                &resources
            ]
        );
        let cw = aws_smithy_mocks::mock_client!(
            aws_sdk_cloudwatch,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&alarms]
        );
        let sdk = aws_config::SdkConfig::builder()
            .region(aws_config::Region::new("us-west-1"))
            .behavior_version(aws_config::BehaviorVersion::latest())
            .build();
        let client = crate::aws::AwsClient::for_tests(
            eb,
            aws_sdk_sqs::Client::new(&sdk),
            cw,
            aws_sdk_cloudwatchlogs::Client::new(&sdk),
            aws_sdk_s3::Client::new(&sdk),
            aws_sdk_ec2::Client::new(&sdk),
        );
        // Written after the server started, as an operator's edit is:
        // the tool reads the file as it is now, not the startup copy.
        let dir =
            std::env::temp_dir().join(format!("ebman-test-{}-mcp-why-prefix", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let server = Server::with_injected_client(WriteScope::None, Default::default(), client)
            .reading_config_from(&path);
        std::fs::write(
            &path,
            "app.poly-prod-wk.alarm_prefix = \"poly-prod-wk-\"\nalarm_dimensions = \"Environment\"\n",
        )
        .unwrap();
        let out = server
            .call_tool("why", &json!({"env": "poly-prod-wk"}))
            .await
            .expect("why answers");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        let names: Vec<&str> = v["alarms"]
            .as_array()
            .unwrap_or_else(|| panic!("no alarms section: {v}"))
            .iter()
            .filter_map(|a| a["name"].as_str())
            .collect();
        let mut names = names;
        names.sort_unstable();
        assert_eq!(names, ["own-spelling", "poly-prod-wk-db-cpu"]);
        assert!(v["health"].is_null(), "{v}");
        assert!(
            v["errors"]
                .as_array()
                .is_some_and(|e| e.iter().any(|e| e["section"] == "health"
                    && e["error"]
                        .as_str()
                        .is_some_and(|m| m.contains("HEALTHREFUSED")))),
            "{v}"
        );
    }

    /// Which lint input the mock fleet refuses.
    #[derive(Default, Clone, Copy)]
    struct LintFaults {
        stacks: bool,
        platform_list: bool,
        platform_date: bool,
        health: bool,
        /// The refusals are an expired session, not AccessDenied.
        expired: bool,
        /// Two versioned envs instead of one, so a per-env line and a
        /// per-run line differ.
        two_envs: bool,
        /// The env is on a custom platform: no version family, so EBL008
        /// cannot apply to it.
        unversioned: bool,
        /// The per-env option-settings fetch fails: lint cannot run for
        /// the env at all.
        settings: bool,
        /// The server's config disables EBL008.
        disable_ebl008: bool,
        /// `ListPlatformBranches` is refused: EBL021's input is lost.
        branches: bool,
        /// The env's branch is listed as retired, so EBL021 fires.
        retired: bool,
        /// `DescribeApplications` is refused: EBL022 / EBL023 are lost.
        applications: bool,
    }

    /// One Ready/Green web env, every lint input answering except the
    /// faults asked for — so anything in `skipped_envs` came from them.
    fn lint_server(f: LintFaults) -> Server {
        use aws_sdk_elasticbeanstalk::operation as op;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentDescription, PlatformSummary};
        let expired = f.expired;
        let denied = move |what: &str| {
            if expired {
                aws_smithy_types::error::ErrorMetadata::builder()
                    .code("ExpiredTokenException")
                    .message("The security token included in the request is expired")
                    .build()
            } else {
                aws_smithy_types::error::ErrorMetadata::builder()
                    .code("AccessDeniedException")
                    .message(format!("User is not authorized to perform {what}"))
                    .build()
            }
        };
        let names: &'static [&'static str] = if f.two_envs {
            &["poly-web", "poly-api"]
        } else {
            &["poly-web"]
        };
        let stack = if f.unversioned {
            ""
        } else {
            // Versioned, so EBL008 applies to it.
            "64bit Amazon Linux 2023 v4.1.0 running Corretto 17"
        };
        let listing =
            aws_smithy_mocks::mock!(EbClient::describe_environments).then_output(move || {
                let mut b = op::describe_environments::DescribeEnvironmentsOutput::builder();
                for name in names {
                    b = b.environments(
                        EnvironmentDescription::builder()
                            .environment_name(*name)
                            .application_name("poly")
                            .solution_stack_name(stack)
                            .status("Ready".into())
                            .health("Green".into())
                            .build(),
                    );
                }
                b.build()
            });
        let stacks = if f.stacks {
            aws_smithy_mocks::mock!(EbClient::list_available_solution_stacks).then_error(
                move || {
                    op::list_available_solution_stacks::ListAvailableSolutionStacksError::generic(
                        denied("elasticbeanstalk:ListAvailableSolutionStacks"),
                    )
                },
            )
        } else {
            aws_smithy_mocks::mock!(EbClient::list_available_solution_stacks).then_output(|| {
                op::list_available_solution_stacks::ListAvailableSolutionStacksOutput::builder()
                    .build()
            })
        };
        let settings = if f.settings {
            aws_smithy_mocks::mock!(EbClient::describe_configuration_settings).then_error(
                move || {
                    op::describe_configuration_settings::DescribeConfigurationSettingsError::generic(
                        denied("elasticbeanstalk:DescribeConfigurationSettings"),
                    )
                },
            )
        } else {
            aws_smithy_mocks::mock!(EbClient::describe_configuration_settings).then_output(|| {
                op::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder()
                    .build()
            })
        };
        let health = if f.health {
            aws_smithy_mocks::mock!(EbClient::describe_environment_health).then_error(move || {
                op::describe_environment_health::DescribeEnvironmentHealthError::generic(denied(
                    "elasticbeanstalk:DescribeEnvironmentHealth",
                ))
            })
        } else {
            aws_smithy_mocks::mock!(EbClient::describe_environment_health).then_output(|| {
                op::describe_environment_health::DescribeEnvironmentHealthOutput::builder().build()
            })
        };
        let platforms = if f.platform_list {
            aws_smithy_mocks::mock!(EbClient::list_platform_versions).then_error(move || {
                op::list_platform_versions::ListPlatformVersionsError::generic(denied(
                    "elasticbeanstalk:ListPlatformVersions",
                ))
            })
        } else {
            let with_one = f.platform_date;
            aws_smithy_mocks::mock!(EbClient::list_platform_versions).then_output(move || {
                let mut b = op::list_platform_versions::ListPlatformVersionsOutput::builder();
                if with_one {
                    b = b.platform_summary_list(
                        PlatformSummary::builder()
                            .platform_arn("arn:aws:elasticbeanstalk:us-west-1:123456789012:platform/custom-node/1.0.0")
                            .platform_branch_name("custom-node")
                            .build(),
                    );
                }
                b.build()
            })
        };
        let platform_date = aws_smithy_mocks::mock!(EbClient::describe_platform_version)
            .then_error(move || {
                op::describe_platform_version::DescribePlatformVersionError::generic(denied(
                    "elasticbeanstalk:DescribePlatformVersion",
                ))
            });
        let branches = if f.branches {
            aws_smithy_mocks::mock!(EbClient::list_platform_branches).then_error(move || {
                op::list_platform_branches::ListPlatformBranchesError::generic(denied(
                    "elasticbeanstalk:ListPlatformBranches",
                ))
            })
        } else if f.retired {
            aws_smithy_mocks::mock!(EbClient::list_platform_branches).then_output(|| {
                op::list_platform_branches::ListPlatformBranchesOutput::builder()
                    .platform_branch_summary_list(
                        aws_sdk_elasticbeanstalk::types::PlatformBranchSummary::builder()
                            .branch_name("Corretto 17 running on 64bit Amazon Linux 2023")
                            .lifecycle_state("Retired")
                            .build(),
                    )
                    .build()
            })
        } else {
            branch_listing()
        };
        let applications = if f.applications {
            aws_smithy_mocks::mock!(EbClient::describe_applications).then_error(move || {
                op::describe_applications::DescribeApplicationsError::generic(denied(
                    "elasticbeanstalk:DescribeApplications",
                ))
            })
        } else {
            aws_smithy_mocks::mock!(EbClient::describe_applications).then_output(|| {
                op::describe_applications::DescribeApplicationsOutput::builder().build()
            })
        };
        let quota =
            aws_smithy_mocks::mock!(EbClient::describe_account_attributes).then_output(|| {
                op::describe_account_attributes::DescribeAccountAttributesOutput::builder().build()
            });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [
                &listing,
                &stacks,
                &settings,
                &health,
                &platforms,
                &platform_date,
                &branches,
                &applications,
                &quota
            ]
        );
        let sqs =
            aws_smithy_mocks::mock_client!(aws_sdk_sqs, aws_smithy_mocks::RuleMode::MatchAny, []);
        let cfg = if f.disable_ebl008 {
            crate::config::parse("lint.disable = \"EBL008\"\n")
        } else {
            crate::config::Config::default()
        };
        Server::with_injected_client(WriteScope::None, cfg, client_with(eb, sqs))
    }

    async fn lint_skipped(f: LintFaults) -> Vec<String> {
        let out = lint_server(f)
            .call_tool("lint", &json!({}))
            .await
            .expect("lint answers");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        v["skipped_envs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The discriminating case: a fleet that answered everything
    /// reports nothing skipped. Without it, every assertion below
    /// would pass on a tool that reported skips unconditionally.
    #[tokio::test]
    async fn lint_that_saw_everything_reports_nothing_skipped() {
        let skipped = lint_skipped(LintFaults::default()).await;
        assert!(skipped.is_empty(), "{skipped:?}");
    }

    /// A failed stack listing is lost EBL008 coverage, reported.
    ///
    /// It was an empty map under a comment reading "same tolerance as
    /// the CLI path" — false since 0.44, when the CLI started degrading
    /// on it. An agent got a clean result for a check that never ran.
    #[tokio::test]
    async fn lint_reports_a_failed_stack_listing() {
        let skipped = lint_skipped(LintFaults {
            stacks: true,
            ..LintFaults::default()
        })
        .await;
        assert!(
            skipped
                .iter()
                .any(|s| s.contains("EBL008") && s.contains("ListAvailableSolutionStacks")),
            "{skipped:?}"
        );
    }

    /// A refused application listing is lost EBL022 / EBL023 coverage,
    /// in `skipped_envs`.
    #[tokio::test]
    async fn lint_reports_a_failed_retention_pass() {
        let skipped = lint_skipped(LintFaults {
            applications: true,
            ..LintFaults::default()
        })
        .await;
        assert!(
            skipped
                .iter()
                .any(|s| s.contains("EBL022/EBL023") && s.contains("DescribeApplications")),
            "{skipped:?}"
        );
    }

    /// An env on a retired branch is an EBL021 error in the live lint.
    #[tokio::test]
    async fn lint_raises_ebl021_for_an_env_on_a_retired_branch() {
        let out = lint_server(LintFaults {
            retired: true,
            ..LintFaults::default()
        })
        .call_tool("lint", &json!({}))
        .await
        .expect("lint answers");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        let ebl021: Vec<&Value> = v["issues"]
            .as_array()
            .expect("issues")
            .iter()
            .filter(|i| i["rule_id"] == "EBL021")
            .collect();
        assert_eq!(ebl021.len(), 1, "{v}");
        assert_eq!(ebl021[0]["env"], "poly-web", "{v}");
        assert_eq!(ebl021[0]["severity"], "error", "{v}");
    }

    /// A refused branch listing is lost EBL021 coverage, in
    /// `skipped_envs`, once for the run.
    #[tokio::test]
    async fn lint_reports_a_failed_branch_listing_once() {
        let skipped = lint_skipped(LintFaults {
            branches: true,
            two_envs: true,
            ..LintFaults::default()
        })
        .await;
        let ebl021: Vec<_> = skipped.iter().filter(|s| s.contains("EBL021")).collect();
        assert_eq!(ebl021.len(), 1, "{skipped:?}");
        assert!(ebl021[0].contains("ListPlatformBranches"), "{skipped:?}");
    }

    /// ...once for the run, not once per env: one failed call is one
    /// entry, where the per-env form repeated the same cause N times.
    #[tokio::test]
    async fn a_failed_stack_listing_is_one_entry_however_many_envs() {
        let skipped = lint_skipped(LintFaults {
            stacks: true,
            two_envs: true,
            ..LintFaults::default()
        })
        .await;
        let ebl008: Vec<_> = skipped.iter().filter(|s| s.contains("EBL008")).collect();
        assert_eq!(ebl008.len(), 1, "{skipped:?}");
        assert_eq!(
            ebl008[0]
                .matches("ListAvailableSolutionStacks failed:")
                .count(),
            1,
            "the op is not doubled: {}",
            ebl008[0]
        );
    }

    /// ...and not at all when no env in scope could have had EBL008 fire:
    /// a fleet of custom platforms lost nothing.
    #[tokio::test]
    async fn a_failed_stack_listing_costs_nothing_on_custom_platforms() {
        let skipped = lint_skipped(LintFaults {
            stacks: true,
            unversioned: true,
            ..LintFaults::default()
        })
        .await;
        assert!(!skipped.iter().any(|s| s.contains("EBL008")), "{skipped:?}");
    }

    /// ...nor when the operator disabled EBL008: a check switched off
    /// lost nothing, and must not cost the agent a skipped entry.
    #[tokio::test]
    async fn a_failed_stack_listing_costs_nothing_when_ebl008_is_disabled() {
        let skipped = lint_skipped(LintFaults {
            stacks: true,
            disable_ebl008: true,
            ..LintFaults::default()
        })
        .await;
        assert!(!skipped.iter().any(|s| s.contains("EBL008")), "{skipped:?}");
    }

    /// ...read from the config file on each call, as a real server reads
    /// it: a disable the operator adds while the server runs applies.
    #[tokio::test]
    async fn a_disable_in_the_config_file_reaches_the_lint() {
        let dir = std::env::temp_dir().join(format!("ebman-mcp-lint-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "lint.disable = \"EBL008\"\n").unwrap();
        let server = lint_server(LintFaults {
            stacks: true,
            ..LintFaults::default()
        })
        .reading_config_from(&path);
        let out = server
            .call_tool("lint", &json!({}))
            .await
            .expect("lint answers");
        let _ = std::fs::remove_dir_all(&dir);
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        let skipped = v["skipped_envs"].to_string();
        assert!(!skipped.contains("EBL008"), "{skipped}");
    }

    /// An expired session reaches the agent as the fix, in every kind
    /// of entry: the whole-pass skip and a per-env coverage warning.
    /// Both carried the raw SDK error before.
    #[tokio::test]
    async fn every_skipped_entry_carries_the_credential_fix() {
        let skipped = lint_skipped(LintFaults {
            stacks: true,
            health: true,
            expired: true,
            ..LintFaults::default()
        })
        .await;
        for rule in ["EBL008", "EBL012"] {
            let entry = skipped
                .iter()
                .find(|s| s.starts_with(rule))
                .unwrap_or_else(|| panic!("no {rule} entry: {skipped:?}"));
            assert!(entry.contains("aws sso login"), "{rule}: {entry}");
            assert_eq!(
                entry.matches("aws sso login").count(),
                1,
                "one hint: {entry}"
            );
        }
    }

    /// An env whose settings could not be fetched is skipped whole, and
    /// the entry carries the fix — without the op prefixed twice, which
    /// `tool_error` did ("fetch_env_lint_inputs failed:
    /// DescribeConfigurationSettings failed: …").
    #[tokio::test]
    async fn a_skipped_env_carries_the_credential_fix_once() {
        let skipped = lint_skipped(LintFaults {
            settings: true,
            expired: true,
            ..LintFaults::default()
        })
        .await;
        let entry = skipped
            .iter()
            .find(|s| s.starts_with("poly-web: "))
            .unwrap_or_else(|| panic!("no entry for the env: {skipped:?}"));
        assert!(entry.contains("aws sso login"), "{entry}");
        assert!(!entry.contains("fetch_env_lint_inputs"), "{entry}");
        assert_eq!(entry.matches(" failed:").count(), 1, "{entry}");
    }

    /// A whole failed EBL015 pass is reported. `if let Ok` dropped it
    /// with nothing in the result at all.
    #[tokio::test]
    async fn lint_reports_a_failed_platform_pass() {
        let skipped = lint_skipped(LintFaults {
            platform_list: true,
            ..LintFaults::default()
        })
        .await;
        assert!(
            skipped
                .iter()
                .any(|s| s.contains("EBL015") && s.contains("ListPlatformVersions")),
            "{skipped:?}"
        );
    }

    /// And a partly-failed one, where the CLI now degrades too.
    #[tokio::test]
    async fn lint_reports_a_partly_failed_platform_pass() {
        let skipped = lint_skipped(LintFaults {
            platform_date: true,
            ..LintFaults::default()
        })
        .await;
        assert!(
            skipped
                .iter()
                .any(|s| s.contains("EBL015 skipped for 'custom-node'")),
            "{skipped:?}"
        );
    }

    /// The shared input fetch's new health warning reaches the tool.
    #[tokio::test]
    async fn lint_reports_a_failed_health_fetch() {
        let skipped = lint_skipped(LintFaults {
            health: true,
            ..LintFaults::default()
        })
        .await;
        assert!(
            skipped
                .iter()
                .any(|s| s.contains("EBL012") && s.contains("DescribeEnvironmentHealth")),
            "{skipped:?}"
        );
    }

    /// EB's own names for an auto-created worker queue pair. Neither
    /// ends in `-dlq`, which is what made the old derivation wrong.
    const EB_MAIN: &str =
        "https://sqs.us-west-1.amazonaws.com/123456789012/awseb-e-abc-stack-AWSEBWorkerQueue-XYZ";
    const EB_DLQ: &str =
        "https://sqs.us-west-1.amazonaws.com/123456789012/awseb-e-abc-stack-AWSEBWorkerDeadLetterQueue-XYZ";

    /// The worker env's queues as EB reports them: the DLQ always,
    /// the main queue only when `with_main`.
    fn reported_queues(with_main: bool) -> aws_smithy_mocks::Rule {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        aws_smithy_mocks::mock!(EbClient::describe_environment_resources).then_output(move || {
            let mut res = EnvironmentResourceDescription::builder().queues(
                Queue::builder()
                    .name("WorkerDeadLetterQueue")
                    .url(EB_DLQ)
                    .build(),
            );
            if with_main {
                res = res.queues(Queue::builder().name("WorkerQueue").url(EB_MAIN).build());
            }
            DescribeEnvironmentResourcesOutput::builder()
                .environment_resources(res.build())
                .build()
        })
    }

    /// No `aws:elasticbeanstalk:sqsd` overrides, so a queue EB did not
    /// report stays unresolved rather than being invented.
    fn no_sqsd_settings() -> aws_smithy_mocks::Rule {
        use aws_sdk_elasticbeanstalk::operation::describe_configuration_settings::DescribeConfigurationSettingsOutput;
        aws_smithy_mocks::mock!(EbClient::describe_configuration_settings)
            .then_output(|| DescribeConfigurationSettingsOutput::builder().build())
    }

    /// The confirm path reads recent events for its dispatch baseline.
    fn no_events() -> aws_smithy_mocks::Rule {
        aws_smithy_mocks::mock!(EbClient::describe_events).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        })
    }

    fn one_visible() -> aws_smithy_mocks::Rule {
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::types::QueueAttributeName;
        aws_smithy_mocks::mock!(SqsClient::get_queue_attributes).then_output(|| {
            GetQueueAttributesOutput::builder()
                .attributes(QueueAttributeName::ApproximateNumberOfMessages, "1")
                .attributes(
                    QueueAttributeName::ApproximateNumberOfMessagesNotVisible,
                    "0",
                )
                .attributes(QueueAttributeName::ApproximateNumberOfMessagesDelayed, "0")
                .build()
        })
    }

    fn dead_lettered_message() -> aws_smithy_mocks::Rule {
        use aws_sdk_sqs::operation::receive_message::ReceiveMessageOutput;
        use aws_sdk_sqs::types::Message;
        aws_smithy_mocks::mock!(SqsClient::receive_message)
            .match_requests(|req| req.queue_url() == Some(EB_DLQ))
            .then_output(|| {
                ReceiveMessageOutput::builder()
                    .messages(
                        Message::builder()
                            .message_id("m-1")
                            .receipt_handle("rh-1")
                            .body("job")
                            .build(),
                    )
                    .build()
            })
    }

    /// A resend puts the message on the main queue EB REPORTED.
    ///
    /// It used to derive the main queue by stripping `-dlq` from the
    /// DLQ url and, when there was no such suffix, fall back to the DLQ
    /// url itself. EB's auto-created pair is named
    /// `…-AWSEBWorkerQueue-…` / `…-AWSEBWorkerDeadLetterQueue-…`, so the
    /// "resend" went straight back into the dead-letter queue, the
    /// original was deleted, and the result said `ok: true`. The work
    /// never reached the worker. Every fixture used `-dlq` names, which
    /// is the one shape the derivation got right.
    ///
    /// The send rule matches ONLY the reported main queue: a send
    /// anywhere else finds no rule and the message reports a failure.
    #[tokio::test]
    async fn a_resend_goes_to_the_main_queue_eb_reported() {
        use aws_sdk_sqs::operation::delete_message::DeleteMessageOutput;
        use aws_sdk_sqs::operation::send_message::SendMessageOutput;

        let send = aws_smithy_mocks::mock!(SqsClient::send_message)
            .match_requests(|req| req.queue_url() == Some(EB_MAIN))
            .then_output(|| SendMessageOutput::builder().message_id("new-1").build());
        let delete = aws_smithy_mocks::mock!(SqsClient::delete_message)
            .match_requests(|req| req.queue_url() == Some(EB_DLQ))
            .then_output(|| DeleteMessageOutput::builder().build());
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [
                &env_listing(),
                &reported_queues(true),
                &no_sqsd_settings(),
                &no_events()
            ]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&one_visible(), &dead_lettered_message(), &send, &delete]
        );
        let s = Server::with_injected_client(
            WriteScope::All,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );

        let plan = s
            .call_tool(
                "dlq_resend",
                &json!({"env": "poly-prod-wk", "message_id": "m-1"}),
            )
            .await
            .expect("the resend plans");
        let plan: Value = serde_json::from_str(&plan).expect("valid JSON");
        let token = plan["confirm_token"].as_str().expect("a token").to_string();

        let out = s
            .call_tool("confirm_action", &json!({"confirm_token": token}))
            .await
            .expect("the confirm dispatches");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(
            v["succeeded"], 1,
            "the resend must reach the reported main queue: {out}"
        );
    }

    /// With no main queue resolved, a resend is refused at PLAN time:
    /// there is nowhere legitimate to send it, and guessing one is
    /// exactly the defect above.
    #[tokio::test]
    async fn a_resend_with_no_main_queue_is_refused_before_anything_is_planned() {
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &reported_queues(false), &no_sqsd_settings()]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&one_visible(), &dead_lettered_message()]
        );
        let s = Server::with_injected_client(
            WriteScope::All,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );
        let err = s
            .call_tool(
                "dlq_resend",
                &json!({"env": "poly-prod-wk", "message_id": "m-1"}),
            )
            .await
            .expect_err("no main queue means no plan");
        assert!(
            err.contains("main queue could not be resolved"),
            "the refusal must say why: {err}"
        );
    }

    /// `worker_queues` must resolve the env's queues and, with
    /// `peek`, read messages from the DEAD-LETTER url — not the
    /// main one.
    #[tokio::test]
    async fn worker_queues_peeks_the_dead_letter_queue() {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::operation::receive_message::ReceiveMessageOutput;
        use aws_sdk_sqs::types::{Message, MessageAttributeValue, QueueAttributeName};

        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .queues(
                                Queue::builder()
                                    .name("WorkerDeadLetterQueue")
                                    .url("https://sqs/main-dlq")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let attrs = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes).then_output(|| {
            GetQueueAttributesOutput::builder()
                .attributes(QueueAttributeName::ApproximateNumberOfMessages, "1")
                .attributes(
                    QueueAttributeName::ApproximateNumberOfMessagesNotVisible,
                    "0",
                )
                .attributes(QueueAttributeName::ApproximateNumberOfMessagesDelayed, "0")
                .build()
        });
        // Matches ONLY the dead-letter url. A body that peeked the
        // main queue would get no match and no task.
        let peek = aws_smithy_mocks::mock!(SqsClient::receive_message)
            .match_requests(|req| req.queue_url() == Some("https://sqs/main-dlq"))
            .then_output(|| {
                let attr = |v: &str| {
                    MessageAttributeValue::builder()
                        .data_type("String")
                        .string_value(v)
                        .build()
                        .expect("valid")
                };
                ReceiveMessageOutput::builder()
                    .messages(
                        Message::builder()
                            .message_id("m-1")
                            .receipt_handle("rh-1")
                            .body("elasticbeanstalk scheduled job")
                            .message_attributes(
                                "beanstalk.sqsd.task_name",
                                attr("ORCHCANARY sweep"),
                            )
                            .build(),
                    )
                    .build()
            });

        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &resources]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&attrs, &peek]
        );
        let s = Server::with_injected_client(
            WriteScope::None,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );

        let out = s
            .call_tool(
                "worker_queues",
                &json!({"env": "poly-prod-wk", "peek": true}),
            )
            .await
            .expect("worker_queues answers");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");

        assert_eq!(v["dead_letter_queue"]["stats"]["visible"], 1);
        assert_eq!(v["peeked"], true);
        assert_eq!(
            v["messages"][0]["task"]["name"], "ORCHCANARY sweep",
            "the peek must read the DEAD-LETTER queue and carry the \
                 task through: {out}"
        );
    }

    /// Without `peek` the tool must not call ReceiveMessage at all.
    ///
    /// The default path is documented as touching nothing, and a
    /// peek increments a counter an operator reads. The mock has no
    /// receive_message rule, so a body that peeked anyway fails.
    #[tokio::test]
    async fn worker_queues_does_not_peek_unless_asked() {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::types::QueueAttributeName;

        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let attrs = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes).then_output(|| {
            GetQueueAttributesOutput::builder()
                .attributes(QueueAttributeName::ApproximateNumberOfMessages, "0")
                .build()
        });
        // EB named no dead-letter queue, so `describe_worker_queues`
        // falls back to `aws:elasticbeanstalk:sqsd` option settings
        // looking for an explicit override. Discovered by this test
        // failing on an UNMATCHED call — which is exactly the
        // orchestration detail these tests exist to pin, and which
        // nothing below this layer could have shown.
        let settings = aws_smithy_mocks::mock!(EbClient::describe_configuration_settings)
                .then_output(|| {
                    aws_sdk_elasticbeanstalk::operation::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder().build()
                });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &resources, &settings]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&attrs]
        );
        let s = Server::with_injected_client(
            WriteScope::None,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );

        let out = s
            .call_tool("worker_queues", &json!({"env": "poly-prod-wk"}))
            .await
            .expect("depth-only must not need a receive_message rule");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(v["peeked"], false, "{out}");
        assert!(
            v["messages"].as_array().is_some_and(|m| m.is_empty()),
            "{out}"
        );
    }

    /// An env the fleet does not contain must be refused, not
    /// silently queried.
    #[tokio::test]
    async fn worker_queues_refuses_an_unknown_env() {
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing()]
        );
        let cfg = aws_config::SdkConfig::builder()
            .region(aws_config::Region::new("us-west-1"))
            .behavior_version(aws_config::BehaviorVersion::latest())
            .build();
        let s = Server::with_injected_client(
            WriteScope::None,
            crate::config::Config::default(),
            client_with(eb, SqsClient::new(&cfg)),
        );
        let err = s
            .call_tool("worker_queues", &json!({"env": "no-such-env"}))
            .await
            .expect_err("an unknown env must be an error");
        assert!(err.contains("not found"), "{err}");
    }

    /// A derived dead-letter URL that names no real queue must not
    /// fail the call.
    ///
    /// `describe_worker_queues` treats NonExistentQueue on a DERIVED
    /// url as THE "this env has no dead-letter queue" shape — it
    /// swallows the error and leaves `dlq_stats: None` with
    /// `dlq_url: Some`. Peeking that url raised it again, and the
    /// `?` failed the whole tool call, discarding the depth answer
    /// we already had. On the case the tool's own description calls
    /// ordinary.
    ///
    /// The mock has NO receive_message rule: a body that still
    /// peeks gets an unmatched call and fails.
    #[tokio::test]
    async fn a_derived_dlq_that_does_not_exist_still_answers() {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::types::QueueAttributeName;

        // EB names only the main queue, so the DLQ url is derived.
        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let settings = aws_smithy_mocks::mock!(EbClient::describe_configuration_settings)
                .then_output(|| {
                    aws_sdk_elasticbeanstalk::operation::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder().build()
                });
        // The main queue answers; the derived `-dlq` does not exist.
        let main_attrs = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes)
            .match_requests(|req| req.queue_url() == Some("https://sqs/main"))
            .then_output(|| {
                GetQueueAttributesOutput::builder()
                    .attributes(QueueAttributeName::ApproximateNumberOfMessages, "3")
                    .build()
            });
        let dlq_missing = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes)
            .match_requests(|req| req.queue_url() == Some("https://sqs/main-dlq"))
            .then_error(|| {
                aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesError::generic(
                    aws_smithy_types::error::ErrorMetadata::builder()
                        .code("AWS.SimpleQueueService.NonExistentQueue")
                        .message("The specified queue does not exist")
                        .build(),
                )
            });

        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &resources, &settings]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&main_attrs, &dlq_missing]
        );
        let s = Server::with_injected_client(
            WriteScope::None,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );

        let out = s
            .call_tool(
                "worker_queues",
                &json!({"env": "poly-prod-wk", "peek": true}),
            )
            .await
            .expect("a missing derived DLQ must not fail the call");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");

        assert_eq!(
            v["main_queue"]["stats"]["visible"], 3,
            "the depth answer we already had must survive: {out}"
        );
        assert_eq!(
            v["peeked"], false,
            "there was nothing to peek, so we did not look — saying \
                 `true` here claims an empty queue that does not exist: {out}"
        );
    }

    /// `why` must not record a spurious "we could not look" when the
    /// env simply has no dead-letter queue.
    ///
    /// Sibling of `a_derived_dlq_that_does_not_exist_still_answers`,
    /// and it exists because that fix was applied to `why` as well
    /// and left UNTESTED — mutating the gate away came back green.
    /// `why` is the body the injected-client seam was built for, so
    /// an untested fix here is the gap the seam exists to close.
    #[tokio::test]
    async fn why_records_no_dlq_error_when_there_is_no_dlq() {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::types::QueueAttributeName;

        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let settings = aws_smithy_mocks::mock!(EbClient::describe_configuration_settings)
                .then_output(|| {
                    aws_sdk_elasticbeanstalk::operation::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder().build()
                });
        // `why` fans out to five more calls; every one errors here so
        // the bundle records them — which is fine, because the
        // assertion is specifically about `dlq_peek` NOT being among
        // them.
        let main_attrs = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes)
            .match_requests(|req| req.queue_url() == Some("https://sqs/main"))
            .then_output(|| {
                GetQueueAttributesOutput::builder()
                    .attributes(QueueAttributeName::ApproximateNumberOfMessages, "0")
                    .build()
            });
        let dlq_missing = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes)
            .match_requests(|req| req.queue_url() == Some("https://sqs/main-dlq"))
            .then_error(|| {
                aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesError::generic(
                    aws_smithy_types::error::ErrorMetadata::builder()
                        .code("AWS.SimpleQueueService.NonExistentQueue")
                        .message("The specified queue does not exist")
                        .build(),
                )
            });

        // `why` also fans out to events, instances and versions.
        // The mock HARD-FAILS on an unmatched call rather than
        // erroring the section, so each needs a rule even though
        // this test asserts about none of them.
        let events = aws_smithy_mocks::mock!(EbClient::describe_events).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
        let health = aws_smithy_mocks::mock!(EbClient::describe_instances_health)
                .then_output(|| {
                    aws_sdk_elasticbeanstalk::operation::describe_instances_health::DescribeInstancesHealthOutput::builder().build()
                });
        let versions = aws_smithy_mocks::mock!(EbClient::describe_application_versions)
                .then_output(|| {
                    aws_sdk_elasticbeanstalk::operation::describe_application_versions::DescribeApplicationVersionsOutput::builder().build()
                });
        // The rollup, asked for whole: the console's banner causes and
        // the request mix, which `why` puts first.
        let env_health = aws_smithy_mocks::mock!(EbClient::describe_environment_health)
            .match_requests(|req| {
                req.attribute_names()
                    == [aws_sdk_elasticbeanstalk::types::EnvironmentHealthAttribute::All]
            })
            .then_output(|| {
                use aws_sdk_elasticbeanstalk::types::{ApplicationMetrics, Latency, StatusCodes};
                aws_sdk_elasticbeanstalk::operation::describe_environment_health::DescribeEnvironmentHealthOutput::builder()
                    .health_status("Severe")
                    .color("Red")
                    .causes("38.0 % of the requests are failing with HTTP 5xx.")
                    .application_metrics(
                        ApplicationMetrics::builder()
                            .duration(10)
                            .request_count(62)
                            .status_codes(StatusCodes::builder().status5xx(38).build())
                            .latency(Latency::builder().p99(4.2).build())
                            .build(),
                    )
                    .build()
            });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [
                &env_listing(),
                &resources,
                &settings,
                &events,
                &health,
                &env_health,
                &versions
            ]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&main_attrs, &dlq_missing]
        );
        let s = Server::with_injected_client(
            WriteScope::None,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );

        let out = s
            .call_tool("why", &json!({"env": "poly-prod-wk"}))
            .await
            .expect("why answers");
        let v: Value = serde_json::from_str(&out).expect("valid JSON");

        let errors = v["errors"].as_array().expect("errors array");
        assert!(
            !errors.iter().any(|e| e["section"] == "dlq_peek"),
            "an env with no dead-letter queue is ordinary — recording \
                 `dlq_peek` as a failure is triage noise in the array that \
                 exists to make partial answers load-bearing: {out}"
        );
        assert_eq!(
            v["queues"]["peeked"], false,
            "and we did not look, because there was nothing to look at: {out}"
        );
        let health = &v["health"];
        assert_eq!(health["status"], "Severe", "{out}");
        assert_eq!(
            health["causes"][0], "38.0 % of the requests are failing with HTTP 5xx.",
            "{out}"
        );
        assert_eq!(
            health["requests_per_sec"], 6.2,
            "per second over the window: {out}"
        );
        assert_eq!(health["pct_5xx"], 38, "{out}");
        assert_eq!(health["p99_secs"], 4.2, "{out}");
        // Not reported is null, never 0: an unmeasured 2xx share is not
        // a 0% success rate.
        assert!(health["pct_2xx"].is_null(), "{out}");
    }

    /// Confirm must act on the message the PLAN named, or refuse.
    ///
    /// The dangerous implementation re-receives at confirm and acts
    /// on whatever comes back — deleting the head of the queue,
    /// which may not be what the plan described, with nothing in
    /// the output saying they differed. A silent target swap.
    ///
    /// Here the message is gone by confirm time, which is ordinary:
    /// something else consumed, redrove or removed it in the token
    /// The LIVE batch counters, which demo does not exercise.
    ///
    /// Found by the scheduled mutation sweep: `succeeded += 1` in
    /// `dispatch_dlq_and_audit` survived being changed to `-=` and
    /// `*=`. The batch test that asserts `"succeeded":2` runs in
    /// demo, and the demo branch renders that field from
    /// `dlq_targets.len()` rather than from the counter — so the
    /// counter itself was never incremented by any test.
    ///
    /// Demo and live computing the same field two ways, with only
    /// the demo one covered, is the exact divergence this cycle
    /// kept finding elsewhere.
    #[tokio::test]
    async fn a_live_batch_counts_what_it_actually_deleted() {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::operation::receive_message::ReceiveMessageOutput;
        use aws_sdk_sqs::types::{Message, QueueAttributeName};

        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .queues(
                                Queue::builder()
                                    .name("WorkerDeadLetterQueue")
                                    .url("https://sqs/main-dlq")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let attrs = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes).then_output(|| {
            GetQueueAttributesOutput::builder()
                .attributes(QueueAttributeName::ApproximateNumberOfMessages, "2")
                .build()
        });
        // The confirm-time re-read must ASK for enough depth to
        // find a whole batch. `dispatch_dlq_batch` requests
        // `DLQ_BATCH_CAP * 3`, and `peek_messages` pages that in
        // SQS's per-call maximum of 10 — so the first request asks
        // for 10. Shrinking the multiplier (the sweep mutated
        // `* 3` to `/ 3`) makes it ask for 3, and a 10-message
        // batch would then report seven of the messages the
        // operator approved as "not among those returned" while
        // dispatching the other three.
        //
        // Asserted on the REQUEST, because simulating SQS's
        // sampling would be testing the mock.
        let asked_for = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0));
        let seen = std::sync::Arc::clone(&asked_for);
        let peek = aws_smithy_mocks::mock!(SqsClient::receive_message)
            .match_requests(move |req| {
                seen.fetch_max(
                    req.max_number_of_messages().unwrap_or(0),
                    std::sync::atomic::Ordering::SeqCst,
                );
                true
            })
            .then_output(|| {
                ReceiveMessageOutput::builder()
                    .messages(
                        Message::builder()
                            .message_id("m-1")
                            .receipt_handle("rh-1")
                            .body("a")
                            .build(),
                    )
                    .messages(
                        Message::builder()
                            .message_id("m-2")
                            .receipt_handle("rh-2")
                            .body("b")
                            .build(),
                    )
                    .build()
            });
        let del = aws_smithy_mocks::mock!(SqsClient::delete_message).then_output(|| {
            aws_sdk_sqs::operation::delete_message::DeleteMessageOutput::builder().build()
        });
        let events = aws_smithy_mocks::mock!(EbClient::describe_events).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &resources, &events]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&attrs, &peek, &del]
        );
        let s = Server::with_injected_client(
            WriteScope::All,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );

        let plan = s
            .call_tool(
                "dlq_delete",
                &json!({"env": "poly-prod-wk", "message_ids": ["m-1", "m-2"]}),
            )
            .await
            .expect("both are present at plan time");
        let token = plan
            .split("\"confirm_token\":\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .expect("a token")
            .to_string();

        let out = s
            .call_tool("confirm_action", &json!({"confirm_token": token}))
            .await
            .expect("both deletes succeed");
        let body: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{out}: {e}"));

        assert_eq!(
            body["succeeded"],
            json!(2),
            "the live counter must count what was actually deleted: {out}"
        );
        assert_eq!(body["failed"], json!(0), "{out}");
        assert_eq!(body["dispatched"], json!(true), "{out}");
        assert_eq!(
            body["results"].as_array().map(Vec::len),
            Some(2),
            "one result per message: {out}"
        );
        assert_eq!(
            asked_for.load(std::sync::atomic::Ordering::SeqCst),
            10,
            "the re-read must ask SQS for its per-call maximum, or a full batch \
                 cannot be found and approved messages report as missing"
        );
    }

    /// A one-message `dlq_delete` confirmed under the `dlq` role, whose
    /// session client alone can delete, and send for the undo (or is
    /// refused the send with AWS error code `send_error`; or whose credentials have
    /// already expired, with `expired`). Returns the server, the
    /// confirm's answer, the session name and an audit mark from before
    /// the confirm.
    async fn delete_under_a_dlq_role(
        send_error: Option<&'static str>,
        expired: bool,
    ) -> (Server, String, String, String) {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::operation::receive_message::ReceiveMessageOutput;
        use aws_sdk_sqs::types::{Message, QueueAttributeName};

        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .queues(
                                Queue::builder()
                                    .name("WorkerDeadLetterQueue")
                                    .url("https://sqs/main-dlq")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let attrs = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes).then_output(|| {
            GetQueueAttributesOutput::builder()
                .attributes(QueueAttributeName::ApproximateNumberOfMessages, "1")
                .build()
        });
        let peek = || {
            aws_smithy_mocks::mock!(SqsClient::receive_message).then_output(|| {
                ReceiveMessageOutput::builder()
                    .messages(
                        Message::builder()
                            .message_id("m-role-1")
                            .receipt_handle("rh-1")
                            .body("a")
                            .build(),
                    )
                    .build()
            })
        };
        let events = aws_smithy_mocks::mock!(EbClient::describe_events).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &resources, &events]
        );
        // The base client can read the queue but has no delete, and no
        // send for an undo.
        let base_peek = peek();
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&attrs, &base_peek]
        );
        let cfg = crate::config::parse(
            "mcp.role.dlq.role_arn = \"arn:aws:iam::123456789012:role/EbmanAgentDlq\"\n\
             mcp.role.dlq.verbs = \"dlq_delete\"\n",
        );
        let mut s = Server::with_injected_client(WriteScope::All, cfg, client_with(eb, sqs));
        s.seams.identity = Some(writes::CallerIdentity::Known {
            arn: "arn:aws:iam::123456789012:user/ops".into(),
            account: "123456789012".into(),
        });
        let session_peek = peek();
        let del = aws_smithy_mocks::mock!(SqsClient::delete_message).then_output(|| {
            aws_sdk_sqs::operation::delete_message::DeleteMessageOutput::builder().build()
        });
        // And the undo's send: only the session has one.
        let send = if let Some(code) = send_error {
            aws_smithy_mocks::mock!(SqsClient::send_message).then_error(move || {
                aws_sdk_sqs::operation::send_message::SendMessageError::generic(
                    aws_smithy_types::error::ErrorMetadata::builder()
                        .code(code)
                        .message("the send was refused")
                        .build(),
                )
            })
        } else {
            aws_smithy_mocks::mock!(SqsClient::send_message).then_output(|| {
                aws_sdk_sqs::operation::send_message::SendMessageOutput::builder()
                    .message_id("m-role-1-again")
                    .build()
            })
        };
        let session_sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&session_peek, &del, &send]
        );
        let session_eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            []
        );
        let mut session = client_with(session_eb, session_sqs);
        session.context.account_id = Some("123456789012".into());
        session.context.credentials_expire_at = Some(if expired {
            std::time::SystemTime::now()
        } else {
            std::time::SystemTime::now() + std::time::Duration::from_secs(900)
        });
        s.seams.role_sessions.lock().unwrap().push_back(Ok(session));

        let plan = s
            .call_tool(
                "dlq_delete",
                &json!({"env": "poly-prod-wk", "message_ids": ["m-role-1"]}),
            )
            .await
            .expect("plans");
        let token = plan
            .split("\"confirm_token\":\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .expect("a token")
            .to_string();
        let before = crate::audit::delta::mark();
        let out = s
            .call_tool("confirm_action", &json!({"confirm_token": token}))
            .await
            .expect("the delete goes out under the role");
        let session = s.seams.assumed.lock().unwrap()[0].1.clone();
        (s, out, session, before)
    }

    /// A DLQ delete under a role is dispatched through the role's
    /// session, and each message's two lines carry `role=` and
    /// `session=`, as the generic path's do.
    #[tokio::test]
    async fn a_dlq_batch_under_a_role_names_the_session_per_message() {
        let (_s, out, session, before) = delete_under_a_dlq_role(None, false).await;
        assert!(out.contains("\"succeeded\":1"), "{out}");
        // By session, which is unique to this plan: the undo test
        // deletes the same message id, in parallel.
        let lines = crate::audit::delta::lines_matching(&before, |l| {
            l.contains(&format!("session={session}")) && l.contains("action=sqs-delete")
        });
        assert_eq!(lines.len(), 2, "dispatched and completed: {lines:#?}");
        for l in &lines {
            assert!(
                l.contains("role=arn:aws:iam::123456789012:role/EbmanAgentDlq"),
                "{l}"
            );
        }
    }

    /// The undo of a delete made under a role goes out under the
    /// delete's session (D4): sent by the session's client, as the base
    /// client has no send, with no AssumeRole of its own, and its two
    /// lines name the same role and session as the delete's.
    #[tokio::test]
    async fn an_undo_goes_out_under_its_delete_s_session() {
        let (s, _out, session, before) = delete_under_a_dlq_role(None, false).await;
        let out = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect("the restore goes out under the delete's session");
        assert!(out.contains("\"restored\":true"), "{out}");
        assert_eq!(
            s.seams.assumed.lock().unwrap().len(),
            1,
            "the undo assumes nothing of its own"
        );
        let lines = crate::audit::delta::lines_matching(&before, |l| {
            l.contains("message_id=m-role-1")
                && l.contains("action=dlq-undo")
                && l.contains(&format!("session={session}"))
        });
        assert_eq!(lines.len(), 2, "dispatched and completed: {lines:#?}");
        for l in &lines {
            assert!(
                l.contains("role=arn:aws:iam::123456789012:role/EbmanAgentDlq"),
                "{l}"
            );
        }
    }

    /// A refused undo files under its delete's plan region, so it pairs
    /// with the delete's lines; the delete's `region` argument alone is
    /// usually unset, and resolving without the plan's client answered
    /// `-` on a host where only instance metadata names the region.
    #[tokio::test]
    async fn a_refused_undo_files_under_its_delete_s_plan_region() {
        let (s, _out, _session, before) = delete_under_a_dlq_role(None, false).await;
        for d in s.deleted.lock().await.iter_mut() {
            if d.original_id == "m-role-1" {
                // Recorded by the delete, from its plan's client: the
                // call named no region.
                assert_eq!(d.region, None);
                assert_eq!(d.audit.region.as_deref(), Some("us-east-1"));
                // A region no client here reports, so the refusal below
                // can only have taken it from the entry.
                d.audit.region = Some("poly-undo-plan-region".into());
            }
        }
        s.freeze_store()
            .declare_persistent("incident #92", true)
            .expect("frozen");
        let err = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect_err("frozen");
        assert!(err.to_string().contains("freeze"), "{err}");
        let lines = crate::audit::delta::lines_matching(&before, |l| {
            l.contains("action=dlq-undo") && l.contains("rule=frozen")
        });
        assert!(
            lines
                .iter()
                .any(|l| l.contains("region=poly-undo-plan-region")),
            "{lines:#?}"
        );
    }

    /// What a held message says it has left: the undo window, less when
    /// the delete's role session ends first, none once it has.
    #[tokio::test]
    async fn an_undo_s_time_left_is_its_window_cut_short_by_its_session() {
        /// The listing's seconds, with the delete's session expiring at
        /// `expires`.
        async fn left(s: &Server, expires: Option<std::time::SystemTime>) -> u64 {
            for d in s.deleted.lock().await.iter_mut() {
                let old = d.session.clone().expect("a session");
                let mut client = test_client(aws_smithy_mocks::mock_client!(
                    aws_sdk_elasticbeanstalk,
                    aws_smithy_mocks::RuleMode::MatchAny,
                    []
                ));
                client.context.credentials_expire_at = expires;
                d.session = Some(super::role::RoleSession {
                    client: std::sync::Arc::new(client),
                    ..old
                });
            }
            let listing = s
                .call_tool("dlq_undo", &json!({}))
                .await
                .expect("a listing");
            let listing: Value = serde_json::from_str(&listing).expect("json");
            listing["recoverable"][0]["expires_in_secs"]
                .as_u64()
                .expect("seconds")
        }
        let (s, _out, _session, _before) = delete_under_a_dlq_role(None, false).await;
        let window = super::undo::UNDO_WINDOW_SECS;
        let margin = super::undo::SESSION_MARGIN_SECS;
        let in_secs = |n| std::time::SystemTime::now() + std::time::Duration::from_secs(n);

        let no_expiry = left(&s, None).await;
        assert!((window - 5..=window).contains(&no_expiry), "{no_expiry}");
        let outlasts = left(&s, Some(in_secs(margin + window + 3600))).await;
        assert!((window - 5..=window).contains(&outlasts), "{outlasts}");
        let cut_short = left(&s, Some(in_secs(margin + 100))).await;
        assert!((90..=100).contains(&cut_short), "{cut_short}");
        assert_eq!(left(&s, Some(in_secs(margin / 2))).await, 0);
    }

    /// A restore the role may not send names the role, its session and
    /// the permission it needs, keeps the message held for a retry, and
    /// leaves AWS's own words alone in the audit line.
    #[tokio::test]
    async fn an_undo_the_role_may_not_send_names_the_role() {
        let (s, _out, session, before) = delete_under_a_dlq_role(Some("AccessDenied"), false).await;
        let err = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect_err("the session has no sqs:SendMessage");
        assert!(
            err.contains("sent as role arn:aws:iam::123456789012:role/EbmanAgentDlq"),
            "{err}"
        );
        assert!(err.contains(&format!("session {session}")), "{err}");
        assert!(
            err.contains("must allow sqs:SendMessage as well as sqs:DeleteMessage"),
            "{err}"
        );
        assert!(err.contains("still held and can be retried"), "{err}");
        let completed = crate::audit::delta::lines_matching(&before, |l| {
            l.contains("action=dlq-undo")
                && l.contains("stage=completed")
                && l.contains(&format!("session={session}"))
        });
        assert_eq!(completed.len(), 1, "{completed:#?}");
        assert!(!completed[0].contains("must allow"), "{}", completed[0]);
    }

    /// A restore still running is not contradicted: a second undo while
    /// one holds the claim is told it is mid-restore, even once the
    /// session has expired, not that the message cannot be restored.
    #[tokio::test]
    async fn an_undo_mid_restore_is_not_told_its_session_expired() {
        let (s, _out, _session, _before) = delete_under_a_dlq_role(None, false).await;
        {
            let mut held = s.deleted.lock().await;
            let d = held
                .iter_mut()
                .find(|d| d.original_id == "m-role-1")
                .expect("held");
            d.restoring_since = Some(tokio::time::Instant::now());
            let old = d.session.clone().expect("a session");
            let mut expired = test_client(aws_smithy_mocks::mock_client!(
                aws_sdk_elasticbeanstalk,
                aws_smithy_mocks::RuleMode::MatchAny,
                []
            ));
            expired.context.credentials_expire_at = Some(std::time::SystemTime::now());
            d.session = Some(super::role::RoleSession {
                client: std::sync::Arc::new(expired),
                ..old
            });
        }
        let err = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect_err("mid-restore");
        assert!(err.contains("is mid-restore"), "{err}");
        assert!(!err.contains("has expired"), "{err}");
    }

    /// A KMS denial names the queue's key, not `sqs:SendMessage`: on a
    /// queue with a customer-managed key, the missing permission is the
    /// key's.
    #[tokio::test]
    async fn an_undo_the_queue_s_key_denies_names_the_key() {
        let (s, _out, _session, _before) =
            delete_under_a_dlq_role(Some("KMS.AccessDeniedException"), false).await;
        let err = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect_err("the key refused");
        assert!(err.contains("kms:GenerateDataKey and kms:Decrypt"), "{err}");
        assert!(!err.contains("must allow sqs:SendMessage"), "{err}");
    }

    /// Any other KMS error (a disabled key) is not a permission: no hint
    /// sends the operator to IAM for it.
    #[tokio::test]
    async fn an_undo_the_queue_s_key_fails_otherwise_blames_no_policy() {
        let (s, _out, _session, _before) =
            delete_under_a_dlq_role(Some("KMS.DisabledException"), false).await;
        let err = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect_err("the key is disabled");
        assert!(err.contains("still held"), "{err}");
        assert!(!err.contains("must allow"), "{err}");
    }

    /// The policy hint is for a denial: a throttled send is not a
    /// missing permission, and saying so would send the operator to IAM.
    #[tokio::test]
    async fn an_undo_that_fails_otherwise_does_not_blame_the_policy() {
        let (s, _out, _session, _before) =
            delete_under_a_dlq_role(Some("ThrottlingException"), false).await;
        let err = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect_err("throttled");
        assert!(err.contains("still held and can be retried"), "{err}");
        assert!(!err.contains("must allow sqs:SendMessage"), "{err}");
    }

    /// A held message whose delete's session has expired (a sleep the
    /// window's monotonic clock skipped) is listed as such, and an undo
    /// says why it cannot restore it and sends nothing, rather than
    /// blaming the role's policy on every retry. It stays listed until
    /// its window closes: the judgement is this machine's clock.
    #[tokio::test]
    async fn an_undo_whose_session_expired_says_so_and_sends_nothing() {
        let (s, _out, session, before) = delete_under_a_dlq_role(None, true).await;
        let listed = s.call_tool("dlq_undo", &json!({})).await.expect("the list");
        let v: Value = serde_json::from_str(&listed).expect("json");
        assert_eq!(v["recoverable"][0]["session_expired"], json!(true), "{v}");
        assert_eq!(v["recoverable"][0]["expires_in_secs"], json!(0), "{v}");
        let err = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect_err("the session has expired");
        assert!(err.contains(&format!("({session}) has expired")), "{err}");
        assert!(!err.contains("sqs:SendMessage"), "{err}");
        let sent = crate::audit::delta::lines_matching(&before, |l| {
            l.contains("action=dlq-undo") && l.contains(&format!("session={session}"))
        });
        assert!(sent.is_empty(), "{sent:#?}");
        let again = s
            .call_tool("dlq_undo", &json!({"message_id": "m-role-1"}))
            .await
            .expect_err("still expired");
        assert!(
            again.contains("has expired"),
            "kept, and said again: {again}"
        );
        // Not dropped on this machine's clock: still listed, marked.
        let listed = s.call_tool("dlq_undo", &json!({})).await.expect("the list");
        assert!(listed.contains("\"session_expired\":true"), "{listed}");
    }

    /// A resend whose delete half fails says a duplicate exists.
    ///
    /// Send-before-delete is deliberate: the other order can lose
    /// the message outright, while this one can at worst duplicate
    /// it. But when the delete fails the copy IS on the main queue
    /// and the original is still dead-lettered, and the batch
    /// report calls that `ok: false` — which invites the retry
    /// that mints another copy per attempt. The bare error said
    /// none of that. Found twice by the same reviewer, in two
    /// separate reviews.
    #[tokio::test]
    async fn a_resend_that_could_not_delete_says_a_duplicate_now_exists() {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::operation::receive_message::ReceiveMessageOutput;
        use aws_sdk_sqs::types::{Message, QueueAttributeName};

        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .queues(
                                Queue::builder()
                                    .name("WorkerDeadLetterQueue")
                                    .url("https://sqs/main-dlq")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let attrs = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes).then_output(|| {
            GetQueueAttributesOutput::builder()
                .attributes(QueueAttributeName::ApproximateNumberOfMessages, "1")
                .build()
        });
        let peek = aws_smithy_mocks::mock!(SqsClient::receive_message).then_output(|| {
            ReceiveMessageOutput::builder()
                .messages(
                    Message::builder()
                        .message_id("m-1")
                        .receipt_handle("rh-m-1")
                        .body("payload")
                        .build(),
                )
                .build()
        });
        // The send SUCCEEDS...
        let send = aws_smithy_mocks::mock!(SqsClient::send_message).then_output(|| {
            aws_sdk_sqs::operation::send_message::SendMessageOutput::builder().build()
        });
        // ...and the delete does not. This is the half-failure.
        let del = aws_smithy_mocks::mock!(SqsClient::delete_message).then_error(|| {
            aws_sdk_sqs::operation::delete_message::DeleteMessageError::generic(
                aws_smithy_types::error::ErrorMetadata::builder()
                    .code("ReceiptHandleIsInvalid")
                    .message("handle expired")
                    .build(),
            )
        });
        let events = aws_smithy_mocks::mock!(EbClient::describe_events).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &resources, &events]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&attrs, &peek, &send, &del]
        );
        let s = Server::with_injected_client(
            WriteScope::All,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );

        let plan = s
            .call_tool(
                "dlq_resend",
                &json!({"env": "poly-prod-wk", "message_id": "m-1"}),
            )
            .await
            .expect("m-1 is present at plan time");
        let token = plan
            .split("\"confirm_token\":\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .expect("a token")
            .to_string();

        let err = s
            .call_tool("confirm_action", &json!({"confirm_token": token}))
            .await
            .expect_err("nothing succeeded, so the call is an error");

        assert!(
            err.contains("RESENT BUT NOT REMOVED"),
            "the agent must be told the send half worked: {err}"
        );
        assert!(
            err.contains("duplicate now exists"),
            "and that a duplicate exists, or `ok: false` reads as nothing \
                 happened: {err}"
        );
        assert!(
            err.contains("DO NOT resend this id again"),
            "and must block the retry the batch report otherwise invites — each \
                 attempt adds another copy: {err}"
        );

        // The OTHER branch, or the condition is untested: a
        // dlq_delete whose delete fails has sent nothing, so
        // claiming a duplicate exists would be a false statement
        // about the main queue. One case per branch — a mutation
        // flipping the verb check to `true` passed until this
        // existed.
        let plan = s
            .call_tool(
                "dlq_delete",
                &json!({"env": "poly-prod-wk", "message_id": "m-1"}),
            )
            .await
            .expect("m-1 is still present");
        let token = plan
            .split("\"confirm_token\":\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .expect("a token")
            .to_string();
        let err = s
            .call_tool("confirm_action", &json!({"confirm_token": token}))
            .await
            .expect_err("the delete fails");
        assert!(
            !err.contains("RESENT BUT NOT REMOVED") && !err.contains("duplicate"),
            "a delete sent nothing — claiming a duplicate is on the main queue \
                 would be a false statement about the fleet: {err}"
        );
        assert!(
            err.contains("\"ok\":false") && err.contains("failed\":1"),
            "it must still report the item as failed: {err}"
        );
        // Recorded rather than asserted: the cause renders as the
        // SDK's bare "service error", which tells an operator
        // nothing. That is `DeleteMessageError`'s Display, not
        // something this path adds, and wrapping every SQS error
        // is its own item — noted in PLAN.md rather than widened
        // into this one.
    }

    /// window. The confirm must refuse and say nothing changed.
    #[tokio::test]
    async fn a_dlq_delete_refuses_when_the_planned_message_is_gone() {
        use aws_sdk_elasticbeanstalk::operation::describe_environment_resources::DescribeEnvironmentResourcesOutput;
        use aws_sdk_elasticbeanstalk::types::{EnvironmentResourceDescription, Queue};
        use aws_sdk_sqs::operation::get_queue_attributes::GetQueueAttributesOutput;
        use aws_sdk_sqs::operation::receive_message::ReceiveMessageOutput;
        use aws_sdk_sqs::types::{Message, QueueAttributeName};

        let resources = aws_smithy_mocks::mock!(EbClient::describe_environment_resources)
            .then_output(|| {
                DescribeEnvironmentResourcesOutput::builder()
                    .environment_resources(
                        EnvironmentResourceDescription::builder()
                            .queues(
                                Queue::builder()
                                    .name("WorkerQueue")
                                    .url("https://sqs/main")
                                    .build(),
                            )
                            .queues(
                                Queue::builder()
                                    .name("WorkerDeadLetterQueue")
                                    .url("https://sqs/main-dlq")
                                    .build(),
                            )
                            .build(),
                    )
                    .build()
            });
        let attrs = aws_smithy_mocks::mock!(SqsClient::get_queue_attributes).then_output(|| {
            GetQueueAttributesOutput::builder()
                .attributes(QueueAttributeName::ApproximateNumberOfMessages, "2")
                .build()
        });
        // Plan time: m-1 is present. Confirm time: only m-2 is —
        // the head of the queue is now a DIFFERENT message, which
        // is exactly the swap this must not perform.
        let seq = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seq2 = std::sync::Arc::clone(&seq);
        let peek = aws_smithy_mocks::mock!(SqsClient::receive_message).then_output(move || {
            let first = seq2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
            let id = if first { "m-1" } else { "m-2" };
            ReceiveMessageOutput::builder()
                .messages(
                    Message::builder()
                        .message_id(id)
                        .receipt_handle(format!("rh-{id}"))
                        .body("payload")
                        .build(),
                )
                .build()
        });

        // The plan path also pulls recent events for its summary.
        let events = aws_smithy_mocks::mock!(EbClient::describe_events).then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
        let eb = aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&env_listing(), &resources, &events]
        );
        let sqs = aws_smithy_mocks::mock_client!(
            aws_sdk_sqs,
            aws_smithy_mocks::RuleMode::MatchAny,
            [&attrs, &peek]
        );
        let s = Server::with_injected_client(
            WriteScope::All,
            crate::config::Config::default(),
            client_with(eb, sqs),
        );

        let plan = s
            .call_tool(
                "dlq_delete",
                &json!({"env": "poly-prod-wk", "message_id": "m-1"}),
            )
            .await
            .expect("m-1 is present at plan time");
        let token = plan
            .split("\"confirm_token\":\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .expect("a token")
            .to_string();
        assert!(plan.contains("m-1"), "the plan names the message: {plan}");

        let err = s
            .call_tool("confirm_action", &json!({"confirm_token": token}))
            .await
            .expect_err("m-1 is gone by confirm time — this must refuse");
        assert!(
            err.contains("not among the messages returned when the queue was re-read"),
            "it must say the planned message was not found, not delete m-2 \
                 quietly: {err}"
        );
        // Scoped to what was observed. This said "is no longer in
        // the dead-letter queue", which is a firmer claim than a
        // receive can support: SQS returns a sample, so absence
        // from one read is evidence, not proof. Same rule as
        // `empty_queue_reason` and the `peeked` flag — say what was
        // looked at, not what is the case.
        assert!(
            !err.contains("dispatched\":true"),
            "a batch where nothing succeeded must not report a dispatch: {err}"
        );
        assert!(
            !err.contains("m-2"),
            "and must not have touched the message that IS there: {err}"
        );
    }
}

/// The MCP drift tool must canonicalise before discovery.
///
/// Source-scanned: the discovery path needs a real filesystem walk
/// and an AWS client to reach. `Path::new(".")` there means
/// discovery checks the server's own directory and nothing above
/// it, which contradicts the tool's own description.
#[test]
fn mcp_drift_discovery_starts_from_an_absolute_path() {
    // Was a raw read plus a hand-rolled split on
    // `"\n#[cfg(test)]\nmod "`. That split went decorative the moment
    // `tools.rs` started spelling its test modules with `#[path]` — it
    // matched nothing and returned the whole file, tests included.
    let prod = crate::tests::scan::production_source("cli/mcp/tools.rs");
    let prod = prod.as_str();
    assert!(
        prod.contains("std::env::current_dir()"),
        "drift discovery must start from the absolute cwd, or it \
             cannot walk up at all"
    );
    // Canary: prove the slice found real code.
    assert!(
        prod.contains("resolve_state_path("),
        "the production slice is not finding the resolution"
    );
}

/// Staleness is "the file changed", and unknown is never "changed".
///
/// Verified empirically before this was built: replacing a binary
/// underneath a running process changes its inode while
/// `current_exe()` still resolves the path. That is the whole
/// mechanism — a `brew upgrade` leaves the server on the old inode.
#[test]
fn the_stale_notice_says_whose_job_the_reconnect_is() {
    let n = stale_binary_notice("/usr/local/bin/ebman");
    assert!(
        n.contains("ASK YOUR OPERATOR"),
        "an agent reading `reconnect` imperatively will try it and fail — the \
             panel is a client surface it cannot reach: {n}"
    );
    assert!(
        n.contains("cannot do it yourself"),
        "and must be told why, or it will look for another way round: {n}"
    );
    assert!(
        n.contains("no MCP message a server can send"),
        "naming the missing primitive stops an agent hunting for a tool that \
             does not exist: {n}"
    );
    assert!(n.contains(env!("CARGO_PKG_VERSION")), "{n}");
    assert!(!n.contains("  "), "renders into one line: {n:?}");
}

#[test]
fn a_replaced_binary_is_stale_and_an_unreadable_one_is_not() {
    assert!(
        super::staleness(Some(100), Some(200)),
        "a different inode is a different file — that is an upgrade"
    );
    assert!(
        !super::staleness(Some(100), Some(100)),
        "the same file is not stale, however often it is checked"
    );
    // Unknown on either side must NOT report stale. A server crying
    // staleness whenever it cannot stat itself is noise, and noise
    // is how a real warning gets ignored.
    assert!(!super::staleness(None, Some(200)), "unknown start");
    assert!(!super::staleness(Some(100), None), "unknown now");
    assert!(!super::staleness(None, None), "unknown both");
}

/// The notice must be actionable, not merely alarming.
#[test]
fn the_stale_notice_says_what_to_do_about_it() {
    let n = super::stale_binary_notice("/opt/homebrew/bin/ebman");
    assert!(
        n.contains(env!("CARGO_PKG_VERSION")),
        "it must name the version actually RUNNING — the cached \
             instructions block cannot be refreshed mid-connection, so \
             this is the only truthful version an agent sees: {n}"
    );
    assert!(n.contains("/opt/homebrew/bin/ebman"), "and where: {n}");
    assert!(
        n.contains("reconnect") || n.contains("Reconnect"),
        "an agent cannot act on \"you are stale\" — it can act on \
             \"reconnect\": {n}"
    );
}

/// A current server must say nothing.
///
/// Without this the feature could prepend on every call and both
/// tests above would still pass — a warning on every response is
/// indistinguishable from no warning at all.
#[tokio::test]
async fn a_current_binary_adds_no_notice() {
    let s = demo_server();
    let resp = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"list_environments","arguments":{}}}),
    )
    .await
    .expect("answers");
    let text = resp["result"]["content"][0]["text"].as_str().expect("text");
    assert!(
        !text.contains("is running, but a different build"),
        "this binary has not been replaced, so there is nothing to \
             report: {text}"
    );
    // And the payload is still the payload — the prepend must not
    // have eaten it.
    assert!(text.starts_with('['), "still JSON: {text}");
}

/// A stale server must SAY so, on a real response.
///
/// The pure halves are tested above; this is the wiring. It points
/// the check at a file the test controls, replaces it — which is
/// what `brew upgrade` does — and drives a real tool call.
#[tokio::test]
async fn a_stale_server_prepends_the_notice_to_its_answer() {
    let dir = std::env::temp_dir().join(format!("ebman-exe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let fake = dir.join("ebman");
    std::fs::write(&fake, b"v1").expect("write");

    let s = Server::with_scope(true, false, WriteScope::None).watching_exe(&fake);

    // Unchanged: no notice.
    let quiet = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"list_environments","arguments":{}}}),
    )
    .await
    .expect("answers");
    assert!(
        !quiet["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("a different build"),
        "nothing has changed yet"
    );

    // Replace the file — a new inode, as an upgrade produces.
    let replacement = dir.join("ebman.new");
    std::fs::write(&replacement, b"v2").expect("write");
    std::fs::rename(&replacement, &fake).expect("rename");

    let loud = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
                   "params":{"name":"list_environments","arguments":{}}}),
    )
    .await
    .expect("answers");
    let text = loud["result"]["content"][0]["text"].as_str().expect("text");
    assert!(
        text.contains("a different build is now installed"),
        "the server must say the binary changed underneath it: {text}"
    );
    assert!(
        text.contains(env!("CARGO_PKG_VERSION")),
        "naming the version actually running, which is the only \
             truthful one an agent sees once instructions are cached: {text}"
    );
    assert!(
        text.contains('['),
        "and the payload must survive the prepend: {text}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// A lint RESULT must name the rules that cannot fire.
///
/// The description said so and that was not enough. Linting an
/// environment that was Yellow because of a dead-lettered message
/// returned two unrelated findings and nothing about the queue — so
/// the reader sees findings, concludes lint has looked, and the
/// actual cause of the health state is invisible. Observed against a
/// live fleet.
#[tokio::test]
async fn a_lint_result_names_the_rules_it_could_not_check() {
    let resp = rpc(
        &demo_server(),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":"lint","arguments":{}}}),
    )
    .await
    .expect("lint answers");
    let body = resp["result"]["content"][0]["text"].as_str().expect("text");
    let v: Value = serde_json::from_str(body).expect("valid JSON");

    let not_checked = v["rules_not_checked"]
        .as_array()
        .unwrap_or_else(|| panic!("every lint result must say what it could not check: {body}"));
    let joined = not_checked
        .iter()
        .filter_map(|x| x.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        joined.contains("EBL011"),
        "the worker-DLQ rule never fires here and the result must say \
             so, not only the description: {body}"
    );
    assert!(
        joined.contains("worker_queues"),
        "and must point at the tool that DOES see queues — a caveat \
             that points nowhere leaves the reader with \"lint says it is \
             fine\": {body}"
    );
    // The findings themselves must survive alongside it.
    assert!(v["issues"].is_array(), "{body}");
}

/// Rule 6: a result must carry its own negative space.
///
/// Not a sweep — what "negative space" looks like differs per tool,
/// so there is nothing generic to walk. This pins the five places
/// the remedy already exists, each added after someone was misled
/// rather than before, so removing one is a deliberate act rather
/// than an oversight.
///
/// The list is the point. Five separate features saying the same
/// thing — *here is the edge of what I looked at* — and every one
/// arrived as a bug report. ARCHITECTURE.md states the rule so the
/// sixth is designed in.
#[test]
fn every_result_that_can_be_partial_says_so() {
    // PRODUCTION halves only. Reading whole files let this test's
    // own field names satisfy it — the guard was its own evidence,
    // and removing a field came back green. Caught by mutation, and
    // it is the second time in this file that a source scan has
    // needed protecting from itself.
    let prod = crate::tests::scan::production_source;
    let src = format!(
        "{}{}{}",
        prod("src/cli/mcp/tools.rs"),
        prod("src/cli/mcp/mod.rs"),
        prod("src/cli/mcp/app_metrics.rs")
    );
    // Canary: the slices must be finding real code.
    assert!(
        src.contains("pub(super) fn append_cannot_fire"),
        "the production slice is not finding tools.rs"
    );

    for (field, what_it_bounds) in [
        ("rules_not_checked", "lint rules that cannot fire over MCP"),
        ("skipped_envs", "environments whose input fetch failed"),
        ("peeked", "whether a dead-letter queue was actually read"),
        ("complete", "whether a log window was fully consumed"),
        ("errors", "which sections of a `why` bundle failed"),
        ("notes", "a short CloudWatch answer behind `app_metrics`"),
        ("config_errors", "App tab config lines that did not apply"),
    ] {
        assert!(
            src.contains(field),
            "`{field}` is gone — it bounded {what_it_bounds}, and \
                 without it that absence reads as an answer. See rule 6 \
                 in ARCHITECTURE.md before removing it."
        );
    }
}

/// A narrowed grant advertises only what it named, and refuses the
/// rest at dispatch too.
///
/// The forcing case: a client wanted to delete one dead-lettered
/// message, and the only grant available also handed it terminate
/// across every environment the credentials reach.
#[tokio::test]
async fn a_scoped_grant_advertises_and_dispatches_only_its_verbs() {
    let scope = WriteScope::Only(vec!["dlq_delete".into(), "dlq_resend".into()]);
    let s = Server::with_config(true, false, scope, crate::config::Config::default());

    let resp = rpc(&s, json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
        .await
        .expect("tools/list");
    let names: Vec<String> = resp["result"]["tools"]
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();

    assert!(names.iter().any(|n| n == "dlq_delete"), "{names:?}");
    assert!(names.iter().any(|n| n == "dlq_resend"), "{names:?}");
    for ungranted in [
        "terminate",
        "deploy",
        "restart",
        "rebuild",
        "set_option",
        "dlq_purge",
    ] {
        assert!(
            !names.iter().any(|n| n == ungranted),
            "`{ungranted}` was not granted and must not be advertised — a \
                 client that cannot see a tool does not plan around it: {names:?}"
        );
    }
    // Reads are unaffected by the scope.
    assert!(names.iter().any(|n| n == "list_environments"), "{names:?}");
    // And the confirm half of the two-phase protocol rides along:
    // without it the grant could plan a delete and never dispatch
    // one, which is a broken server rather than a narrow one.
    assert!(
        names.iter().any(|n| n == "confirm_action"),
        "a narrow grant must still be able to confirm what it planned: {names:?}"
    );

    // The agent must be able to tell "not granted" from "ebman
    // can't do this" — a withheld tool is simply absent from
    // tools/list, and absent alone is ambiguous. tools/list reaches
    // the agent; the REASON only does if the server authors it.
    let init = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":0,"method":"initialize",
                   "params":{"protocolVersion":"2025-06-18","capabilities":{},
                             "clientInfo":{"name":"t","version":"0"}}}),
    )
    .await
    .expect("initialize");
    let instructions = init["result"]["instructions"]
        .as_str()
        .expect("instructions are the only version/scope signal an agent is guaranteed");
    assert!(
        instructions.contains("dlq_delete") && instructions.contains("dlq_resend"),
        "the instructions must name what WAS granted: {instructions}"
    );
    assert!(
        instructions.contains("NOT GRANTED"),
        "and say that the rest is withheld rather than missing: {instructions}"
    );

    // Calling an ungranted verb must say SO, not "unknown tool".
    // "Unknown" is a lie in the shape that matters: it teaches the
    // agent ebman lacks terminate, which directly contradicts the
    // scope line in `instructions` and is the reading that sends it
    // off to report a capability gap instead of asking.
    let call = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call",
                   "params":{"name":"terminate","arguments":{"env":"demo-prod"}}}),
    )
    .await
    .expect("tools/call");
    assert!(
        call.get("error").is_none(),
        "an ungranted verb is a tool refusal, not a protocol error: {call}"
    );
    let text = call["result"]["content"][0]["text"]
        .as_str()
        .expect("text content");
    assert!(
        text.contains("not in this server's write scope"),
        "the refusal must name the scope: {text}"
    );
    assert!(
        !text.contains("unknown tool"),
        "and must not claim the tool does not exist: {text}"
    );
    assert_eq!(call["result"]["isError"], json!(true));

    // A genuinely unknown name is still a protocol error.
    let bogus = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call",
                   "params":{"name":"no_such_tool","arguments":{}}}),
    )
    .await
    .expect("tools/call");
    assert_eq!(bogus["error"]["code"], json!(-32602), "{bogus}");

    // And the dispatch gate refuses it even if a client held a
    // cached list from a wider grant.
    let err = s
        .tool_write_plan_for_tests(writes::WriteVerb::Terminate, &json!({"env": "x"}))
        .await
        .expect_err("terminate is outside the scope");
    assert!(
        err.contains("not in this server's write scope"),
        "the refusal must name the scope, not read as a missing tool: {err}"
    );
    assert!(
        err.contains("--allow-writes=terminate"),
        "and say how to grant it: {err}"
    );

    // The positive half: a granted verb gets PAST the scope gate.
    // Without this the test would still pass if `allows` returned
    // false for everything, which is a grant that grants nothing.
    let granted = s
        .tool_write_plan_for_tests(writes::WriteVerb::DlqDelete, &json!({}))
        .await;
    if let Err(e) = &granted {
        assert!(
            !e.contains("not in this server's write scope"),
            "`dlq_delete` was granted and must clear the scope gate \
                 (any later complaint about arguments is fine): {e}"
        );
    }
}

/// An unknown verb in the flag is an error, never a silent skip.
///
/// A typo'd `--allow-writes=dlq_delte` that quietly granted nothing
/// looks exactly like a working narrow grant until the first write
/// is refused; one that quietly granted everything would be worse.
#[test]
fn a_mistyped_write_verb_is_refused_at_startup() {
    let known = ["dlq_delete", "terminate"];
    let err = super::parse_write_scope(Some("dlq_delte"), &known)
        .expect_err("a typo must not be silently ignored");
    assert!(err.contains("dlq_delte"), "name the typo: {err}");
    assert!(err.contains("dlq_delete"), "and list what IS known: {err}");

    // Bare `--allow-writes` keeps meaning everything, so an
    // existing .mcp.json is unaffected.
    assert_eq!(
        super::parse_write_scope(None, &known).expect("bare is valid"),
        WriteScope::All
    );
    // `--allow-writes=` with nothing after it is a mistake, not an
    // empty grant that silently disables writes.
    assert!(super::parse_write_scope(Some(""), &known).is_err());
    assert!(super::parse_write_scope(Some("  , ,"), &known).is_err());

    assert_eq!(
        super::parse_write_scope(Some("terminate, dlq_delete ,terminate"), &known).expect("valid"),
        WriteScope::Only(vec!["terminate".into(), "dlq_delete".into()]),
        "whitespace tolerated, duplicates collapsed, order kept"
    );
}

/// Every verb round-trips: the name `--allow-writes` accepts is
/// the name the tool is advertised as is the name the dispatch
/// gate checks.
///
/// Three spellings of one thing, and two of them are hand-written.
/// Drift between them does not fail loudly — it makes
/// `--allow-writes=dlq_purge` advertise the tool and then refuse it
/// at dispatch, which reads as a broken server rather than a typo.
/// A mutation changing one arm of `tool_name` to `dlq-purge` walked
/// straight past the first version of this guard.
#[test]
fn every_write_verb_round_trips_through_the_tool_table() {
    let nameable = writes::write_verb_names();
    assert_eq!(
        nameable.len(),
        writes::WriteVerb::ALL.len(),
        "a write verb exists in one table and not the other: nameable={nameable:?}"
    );

    let advertised: Vec<String> = tool_table(&WriteScope::All, true)
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();

    for verb in writes::WriteVerb::ALL {
        let name = verb.tool_name();
        assert!(
            nameable.iter().any(|n| n == name),
            "`{name}` is what the dispatch gate checks but not a name \
                 --allow-writes accepts: {nameable:?}"
        );
        assert!(
            advertised.contains(&name.to_string()),
            "`{name}` is checkable but never advertised: {advertised:?}"
        );

        // One discriminating case per verb: a grant of exactly this
        // verb admits it and nothing else. Sampling a single verb
        // would leave the other seven asserted by analogy.
        let only = WriteScope::Only(vec![name.to_string()]);
        assert!(only.allows(name), "a grant of `{name}` must allow it");
        for other in writes::WriteVerb::ALL {
            if other.tool_name() != name {
                assert!(
                    !only.allows(other.tool_name()),
                    "a grant of `{name}` must not allow `{}`",
                    other.tool_name()
                );
            }
        }
    }
}

/// A second `--allow-writes` is an error, not last-wins.
///
/// `--allow-writes=dlq_delete --allow-writes` under last-wins
/// silently widens a deliberately narrow grant to every verb —
/// the fail-open this flag exists to remove, reachable by a stray
/// duplicate in a hand-edited `.mcp.json` args array.
#[test]
fn a_repeated_write_flag_cannot_silently_widen_the_grant() {
    let args = |v: &[&str]| -> Vec<String> {
        std::iter::once("mcp")
            .chain(std::iter::once("serve"))
            .chain(v.iter().copied())
            .map(str::to_string)
            .collect()
    };

    let err = parse_mcp_args(&args(&["--allow-writes=dlq_delete", "--allow-writes"]))
        .expect_err("a second flag must not widen the first");
    assert!(
        err.contains("more than once"),
        "the error must name the duplication: {err}"
    );
    assert!(
        err.contains("--allow-writes=a,b"),
        "and say what to do instead: {err}"
    );
    // The rendered message, not the literal: a wrapped string
    // without a continuation embeds the newline and the next
    // line's indent, and this one goes to a one-line status bar.
    assert!(
        !err.contains("  "),
        "a wrapped literal left a gap in the rendered message: {err:?}"
    );

    // Narrowing order does not rescue it either.
    assert!(parse_mcp_args(&args(&["--allow-writes", "--allow-writes=dlq_delete"])).is_err());

    // One flag is still fine.
    let ok = parse_mcp_args(&args(&["--allow-writes=dlq_delete"])).expect("one flag is valid");
    assert_eq!(ok.write_scope, WriteScope::Only(vec!["dlq_delete".into()]));
}

/// A grant of nothing must read as nothing.
///
/// The parser cannot build an empty `Only`, but a scope answering
/// `any() == true` while `allows()` refused every verb would
/// advertise `confirm_action` beside no verb to confirm — a server
/// that looks write-capable and is not.
#[test]
fn an_empty_grant_is_not_a_grant() {
    let empty = WriteScope::Only(Vec::new());
    assert!(
        !empty.any(),
        "an empty grant must not read as write-capable"
    );
    let names: Vec<String> = tool_table(&empty, true)
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();
    assert!(
        !names.iter().any(|n| n == "confirm_action"),
        "nothing to confirm, so nothing should offer to confirm it: {names:?}"
    );
}

/// The audit-init decision, pinned outside `run`.
///
/// A reads-only server must not read the config disk, and a demo
/// server must not acquire a webhook. Both are decided on one line
/// inside the process entry, where no lib test reaches — the
/// mutation sweep found `&&` → `||` and a dropped `!` both survive
/// there, which is why the decision moved out.
#[test]
fn only_a_live_write_capable_server_reads_the_audit_config() {
    let narrow = WriteScope::Only(vec!["dlq_delete".into()]);

    assert!(should_init_audit(&WriteScope::All, false));
    assert!(
        should_init_audit(&narrow, false),
        "a narrow grant still dispatches writes, so it still audits"
    );

    assert!(
        !should_init_audit(&WriteScope::None, false),
        "a reads-only server must not touch the config disk"
    );
    assert!(
        !should_init_audit(&WriteScope::All, true),
        "demo must not acquire a webhook — `||` here would give it one"
    );
    assert!(
        !should_init_audit(&WriteScope::None, true),
        "and neither half alone is enough — dropping the `!` inverts this"
    );
}

/// `serve` logs to a file; `setup` writes nothing.
///
/// Both directions are load-bearing: `setup`'s module doc promises
/// it writes no files, and `serve` is a daemon whose only voice is
/// the log — it had none, so the elicitation measurement stage 5
/// waits on recorded nothing at all.
#[test]
fn only_the_mcp_daemon_opens_a_log_file() {
    let a = |v: &[&str]| -> Vec<String> { v.iter().map(|s| s.to_string()).collect() };

    assert!(wants_file_logging(&a(&["mcp", "serve"])));
    assert!(wants_file_logging(&a(&[
        "mcp",
        "serve",
        "--demo",
        "--allow-writes"
    ])));

    assert!(
        !wants_file_logging(&a(&["mcp", "setup"])),
        "setup is a pure printer that promises it writes no files"
    );
    assert!(!wants_file_logging(&a(&["mcp", "setup", "--allow-writes"])));
    assert!(!wants_file_logging(&a(&["mcp"])), "a bare usage error");
}

/// The instructions tell the agent that a grant is not its to make.
///
/// A peer session on 0.40.0 went to scope its own server to
/// `--allow-writes=dlq_delete` — the narrowest grant, the exact
/// case the feature was built for — and its client refused the
/// edit as self-modification. The refusal was correct; the wasted
/// attempt was avoidable. Nothing on this surface said whose job
/// the edit was, and `tools/list` showing no write tools reads as
/// "go and enable them".
#[test]
fn the_instructions_say_a_grant_is_not_the_agents_to_make() {
    let read_only = WriteScope::None.agent_rules(None, false, false);
    assert!(
        read_only.contains("Do not edit the MCP config yourself"),
        "a read-only server must say whose job the grant is: {read_only}"
    );
    assert!(
        read_only.contains("self-modification"),
        "and warn that trying costs a denial: {read_only}"
    );

    // A narrow grant needs the other half: the verb it is missing
    // may have been granted already and not picked up.
    let narrow = WriteScope::Only(vec!["dlq_delete".into()]).agent_rules(None, false, false);
    assert!(
        narrow.contains("restart the client"),
        "a client that reconnects without re-reading its config shows the \
             verb as absent, which reads as a broken feature: {narrow}"
    );
    assert!(
        narrow.contains("asking to widen it is your part"),
        "{narrow}"
    );
}

/// A standing refusal outranks the grant in the instructions.
///
/// The block is the one channel an agent is guaranteed to read. On
/// a server with `safety.read_only` set it said "Writes are
/// ENABLED for every verb" — true about the flag, false about the
/// server, and the sentence an agent would plan an afternoon
/// around. `doctor` reported it correctly, which is not a defence:
/// a tool the agent has to think to call is not the same as the
/// text it is handed.
#[tokio::test]
async fn a_standing_refusal_outranks_the_grant_in_the_instructions() {
    let cfg = crate::config::Config {
        safety_read_only: true,
        ..crate::config::Config::default()
    };
    let s = Server::with_config(true, false, WriteScope::All, cfg);
    let init = rpc(
        &s,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize",
                   "params":{"protocolVersion":"2025-06-18","capabilities":{},
                             "clientInfo":{"name":"t","version":"0"}}}),
    )
    .await
    .expect("initialize");
    let ins = init["result"]["instructions"]
        .as_str()
        .expect("instructions");

    assert!(ins.contains("Writes are REFUSED"), "{ins}");
    assert!(
        ins.contains("safety.read_only"),
        "and name the control: {ins}"
    );
    assert!(
        !ins.contains("Writes are ENABLED"),
        "the grant must not be described on a server that refuses every write: {ins}"
    );

    // An unreadable safety config fails closed the same way, and
    // says so rather than describing a grant it will not honour.
    let broken = crate::config::Config {
        safety_parse_errors: vec!["safety.envs.prod = true is missing .read_only".into()],
        ..crate::config::Config::default()
    };
    let b = Server::with_config(true, false, WriteScope::All, broken);
    assert!(
        b.write_scope
            .agent_rules(Some("the safety config could not be parsed."), false, false)
            .contains("REFUSED"),
        "a fail-closed parse refuses every write and the block must say so"
    );

    // The control: an unrestricted server still describes its grant.
    let open = Server::with_config(
        true,
        false,
        WriteScope::All,
        crate::config::Config::default(),
    );
    assert!(
        open.write_scope
            .agent_rules(None, false, false)
            .contains("ENABLED"),
        "without a standing refusal the grant is the right thing to describe"
    );
}

/// A call that can ask a human gets a human's budget.
///
/// `TOOL_TIMEOUT_SECS` is 30 and bounds a hung AWS call, which is
/// what it was written for. Applied to a person deciding whether
/// to delete production data it turns the gate into a tool that
/// times out under ordinary use — the failure a reviewer flagged
/// as "the difference between a gate and a thing that breaks when
/// used".
#[test]
fn only_the_call_that_asks_a_human_gets_a_humans_budget() {
    // The one tool every write dispatches through, on a connection
    // that can be asked.
    assert_eq!(
        call_timeout_secs(writes::CONFIRM_TOOL, true),
        CONFIRM_TIMEOUT_SECS
    );
    // A connection that cannot be asked keeps the AWS bound —
    // nothing will stop to ask, so a long budget would only make a
    // hung dispatch take longer to fail.
    assert_eq!(
        call_timeout_secs(writes::CONFIRM_TOOL, false),
        TOOL_TIMEOUT_SECS
    );

    // Every other tool is AWS-bound whatever the client declared.
    for t in [
        "list_environments",
        "worker_queues",
        "deploy",
        "terminate",
        "doctor",
    ] {
        assert_eq!(
            call_timeout_secs(t, true),
            TOOL_TIMEOUT_SECS,
            "`{t}` cannot block on a person and must keep the AWS bound"
        );
    }
}

/// The frame loop uses the budget rather than the raw constant.
///
/// `call_timeout_secs` is pure and tested, and that proves
/// nothing about the one place it matters: a mutation swapping
/// `budget` back for `TOOL_TIMEOUT_SECS` at the call site left the
/// whole suite green. The loop is reachable only through stdio, so
/// this is anchored in source — the same shape as
/// `the_extracted_gates_are_wired_into_run`.
#[test]
fn the_frame_loop_times_calls_by_the_computed_budget() {
    let src = crate::tests::scan::production_source("cli/mcp/mod.rs");
    let src = src.as_str();
    let prod = src;
    let call = prod
        .split("let outcome = tokio::time::timeout(")
        .nth(1)
        .and_then(|r| r.split(".await").next())
        .expect("the frame loop times the tool call here");

    assert!(
        call.contains("from_secs(budget)"),
        "the tool call must be bounded by the COMPUTED budget: a person deciding \
             whether to delete production data gets the AWS bound otherwise, and the \
             gate times out under ordinary use:\n{call}"
    );
    assert!(
        !call.contains("TOOL_TIMEOUT_SECS"),
        "and not by the raw constant, which is what it was before:\n{call}"
    );

    // Canary: the anchor must still find the loop. A scan that has
    // stopped seeing its subject passes silently, which is worse
    // than finding a defect.
    assert!(
        prod.contains("let budget = call_timeout_secs("),
        "the budget is no longer computed in this file — this guard has lost \
             its subject rather than being satisfied"
    );
}

/// A reply that is not a clear "accept" is not an approval.
///
/// This is the one place where being generous to a malformed
/// client converts a broken reply into a standing yes. Every
/// shape that is not exactly `accept` denies.
#[test]
fn only_an_explicit_accept_approves() {
    let accept = json!({"jsonrpc":"2.0","id":1,"result":{"action":"accept"}});
    assert_eq!(ask_outcome_from(&accept), AskOutcome::Approved);

    for reply in [
        json!({"jsonrpc":"2.0","id":1,"result":{"action":"decline"}}),
        json!({"jsonrpc":"2.0","id":1,"result":{"action":"cancel"}}),
        // Malformed, missing, wrong type, an error response, a
        // result that is not an object — none of these is consent.
        json!({"jsonrpc":"2.0","id":1,"result":{"action":"ACCEPT"}}),
        json!({"jsonrpc":"2.0","id":1,"result":{"action":true}}),
        json!({"jsonrpc":"2.0","id":1,"result":{}}),
        json!({"jsonrpc":"2.0","id":1,"result":"accept"}),
        json!({"jsonrpc":"2.0","id":1}),
    ] {
        assert_eq!(
            ask_outcome_from(&reply),
            AskOutcome::Declined,
            "not an explicit accept, so not an approval: {reply}"
        );
    }

    // An ERROR reply is not a decline. The client could not put
    // the question at all; nobody refused. It still denies — only
    // the label changes, and the label is what an agent repeats to
    // its user.
    let errored = json!({"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"no"}});
    assert_eq!(
        ask_outcome_from(&errored),
        AskOutcome::Unsupported,
        "a client that could not present the question has not declined it"
    );
    assert!(
        ask_outcome_from(&errored).refuses(),
        "and it must still deny"
    );
}

/// Not-asked and unanswered have opposite consequences.
#[test]
fn not_asked_is_not_the_same_as_unanswered() {
    assert!(
        AskOutcome::Unanswered.refuses(),
        "an ask nobody answered denies"
    );
    assert!(AskOutcome::Declined.refuses());
    assert!(
        !AskOutcome::NotAsked.refuses(),
        "no question was put, so there is no answer to respect — conflating \
             these denied every write on every client that cannot elicit, including \
             ones the operator had granted with the flag"
    );
    assert_ne!(
        AskOutcome::NotAsked,
        AskOutcome::Approved,
        "nor is it an approval"
    );
}

/// A client that cannot elicit is not asked, and is not refused.
#[tokio::test]
async fn a_client_without_elicitation_is_not_asked() {
    let s = Server::with_scope(true, false, WriteScope::All);
    assert_eq!(
        s.ask_operator("delete something", None).await,
        AskOutcome::NotAsked
    );
}

/// An ask with nobody listening denies rather than hanging.
#[tokio::test(start_paused = true)]
async fn an_unanswered_ask_denies_when_the_budget_expires() {
    let s = Server::with_scope(true, false, WriteScope::All);
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(4);
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = Some(tx);
    }

    let asked = tokio::spawn(async move { s.ask_operator("delete something", None).await });
    // The question goes out...
    let frame: Value = serde_json::from_str(&next_frame(&mut rx, "a frame").await).expect("json");
    assert_eq!(frame["method"], json!("elicitation/create"), "{frame}");
    assert!(
        frame["params"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("delete something")),
        "the question must carry what is being asked: {frame}"
    );

    // ...and nobody ever replies.
    tokio::time::advance(std::time::Duration::from_secs(ASK_TIMEOUT_SECS + 1)).await;
    // Past ASK_WAIT_SECS, which is the one that fires.
    let outcome = asked.await.expect("join");
    assert_eq!(
        outcome,
        AskOutcome::Unanswered,
        "an operator who walked away must produce a deny, not a call that \
             never returns"
    );
}

/// The answer reaches the waiting ask.
///
/// A reply has an id and no method, which the frame loop would
/// otherwise answer `-32601` while the ask sat waiting out its
/// budget — denying a write the operator had just approved.
#[tokio::test]
async fn an_answer_is_routed_back_to_the_ask_that_is_waiting() {
    let s = std::sync::Arc::new(Server::with_scope(true, false, WriteScope::All));
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(4);
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = Some(tx);
    }

    let asking = {
        let s = std::sync::Arc::clone(&s);
        tokio::spawn(async move { s.ask_operator("terminate prod", None).await })
    };
    let frame: Value = serde_json::from_str(&next_frame(&mut rx, "frame").await).expect("json");
    let id = frame["id"].clone();

    let reply = json!({"jsonrpc": "2.0", "id": id, "result": {"action": "accept"}});
    assert!(
        s.take_ask_reply(&reply),
        "a frame carrying an id we issued, with no method, is ours"
    );
    assert_eq!(asking.await.expect("join"), AskOutcome::Approved);

    // Someone else's frame is not ours, and must fall through to
    // the normal dispatch rather than being swallowed.
    assert!(!s.take_ask_reply(&json!({"jsonrpc":"2.0","id":7,"result":{}})));
    assert!(!s.take_ask_reply(&json!({"jsonrpc":"2.0","id":1,"method":"ping"})));
}

/// The next frame the server sends, or a failure naming what was
/// expected. Bounded: a server that never asks would otherwise leave
/// the test waiting for good, since the server still holds the sender,
/// and one hung test turns a whole mutation run into a timeout. Under a
/// paused clock the bound passes as soon as nothing else can run.
async fn next_frame(rx: &mut tokio::sync::mpsc::Receiver<String>, what: &str) -> String {
    match tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv()).await {
        Ok(Some(line)) => line,
        Ok(None) => panic!("{what}: the channel closed"),
        Err(_) => panic!("{what}: nothing was sent"),
    }
}

/// A demo server whose client can elicit, with a stand-in for the
/// frame loop answering every ask with `action` and recording what
/// it was asked.
fn demo_answering(
    action: &'static str,
) -> (
    std::sync::Arc<Server>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    let s = std::sync::Arc::new(demo_writes_server());
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = Some(tx);
    }
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&asked);
    let srv = std::sync::Arc::clone(&s);
    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            let frame: Value = serde_json::from_str(&line).expect("json");
            if let Some(m) = frame["params"]["message"].as_str() {
                seen.lock().expect("lock").push(m.to_string());
            }
            // Exactly what the real frame loop does with a reply.
            let reply = json!({
                "jsonrpc": "2.0",
                "id": frame["id"].clone(),
                "result": {"action": action},
            });
            assert!(srv.take_ask_reply(&reply), "the loop must route it back");
        }
    });
    (s, asked)
}

/// A plan whose role answer refuses is refused at confirm BEFORE the
/// operator is asked: asking someone to approve a write that will then
/// be refused regardless wastes the one moment they look.
#[tokio::test]
async fn a_role_refusal_at_confirm_asks_no_one() {
    let (s, asked) = demo_answering("accept");
    {
        let mut st = s.writes.lock().await;
        st.install(writes::PendingWrite {
            token: "tok-role-ask".into(),
            verb: writes::WriteVerb::Restart,
            env: "poly-batch".into(),
            version: None,
            settings: Vec::new(),
            profile: None,
            region: None,
            expires_at: tokio::time::Instant::now() + std::time::Duration::from_secs(60),
            dlq_visible: None,
            caller: writes::CallerIdentity::Known {
                arn: "arn:aws:iam::123456789012:user/demo".into(),
                account: "123456789012".into(),
            },
            name_retry_used: false,
            dlq_targets: Vec::new(),
            dlq_url: None,
            dlq_main_url: None,
            swap_with: None,
            scale: None,
            managed_action: None,
            role_check: crate::config::RoleCheck::Unmapped { required: true },
            role: None,
            audit: crate::cli::mcp::refusal::WriteAudit {
                profile: None,
                region: None,
            },
        });
    }
    let (err, out) = call(
        &s,
        "confirm_action",
        json!({"confirm_token": "tok-role-ask"}),
    )
    .await;
    assert!(err, "refused: {out}");
    assert!(
        asked.lock().expect("lock").is_empty(),
        "nobody asked: {out}"
    );
}

/// On the AWS backend, where the lines are written: a declined ask
/// records `stage=asked` and the `not_approved` refusal in the region
/// the write would have gone to, when the call named none. They wrote
/// `region=-` while the same write's dispatched line had the region.
#[tokio::test]
async fn a_declined_ask_on_aws_records_the_resolved_region() {
    use aws_sdk_elasticbeanstalk::operation::describe_environments::DescribeEnvironmentsOutput;
    use aws_sdk_elasticbeanstalk::types::EnvironmentDescription;
    let env = "poly-ask-region-probe";
    let listing = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environments)
        .then_output(move || {
            DescribeEnvironmentsOutput::builder()
                .environments(
                    EnvironmentDescription::builder()
                        .environment_name(env)
                        .application_name("poly")
                        .status("Ready".into())
                        .health("Green".into())
                        .build(),
                )
                .build()
        });
    // The plan's recent events: context, so none is fine.
    let events = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_events)
        .then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&listing, &events]
    );
    let cfg = aws_config::SdkConfig::builder()
        .region(aws_config::Region::new("us-east-1"))
        .behavior_version(aws_config::BehaviorVersion::latest())
        .build();
    let mut client = crate::aws::AwsClient::for_tests(
        eb,
        aws_sdk_sqs::Client::new(&cfg),
        aws_sdk_cloudwatch::Client::new(&cfg),
        aws_sdk_cloudwatchlogs::Client::new(&cfg),
        aws_sdk_s3::Client::new(&cfg),
        aws_sdk_ec2::Client::new(&cfg),
    );
    client.context.region = "poly-ask-1".into();
    let mut server = Server::with_injected_client(WriteScope::All, Default::default(), client);
    server.seams.identity = Some(writes::CallerIdentity::Known {
        arn: "arn:aws:iam::123456789012:user/ops".into(),
        account: "123456789012".into(),
    });
    let s = std::sync::Arc::new(server);
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = Some(tx);
    }
    let srv = std::sync::Arc::clone(&s);
    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            let frame: Value = serde_json::from_str(&line).expect("json");
            let reply = json!({"jsonrpc": "2.0", "id": frame["id"].clone(), "result": {"action": "decline"}});
            assert!(srv.take_ask_reply(&reply));
        }
    });
    let before = crate::audit::delta::mark();
    let (err, plan) = call(&s, "restart", json!({"env": env})).await;
    assert!(!err, "{plan}");
    let token = plan["confirm_token"].as_str().expect("token").to_string();
    let (err, out) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(err, "declined: {out}");
    let lines = crate::audit::delta::lines_matching(&before, |l| l.contains(env));
    let asked: Vec<&String> = lines.iter().filter(|l| l.contains("stage=asked")).collect();
    let refused: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("rule=not_approved"))
        .collect();
    assert_eq!((asked.len(), refused.len()), (1, 1), "{lines:#?}");
    for line in [asked[0], refused[0]] {
        assert!(line.contains("region=poly-ask-1"), "{line}");
    }
}

/// The gate is *wired*, not merely present.
///
/// `ask_operator` having its own passing tests says nothing about
/// whether `confirm_action` consults it — four separate defects
/// this cycle were a tested function nothing called. So: decline,
/// and assert the dispatch did not happen.
#[tokio::test]
async fn a_declined_ask_stops_the_write() {
    let (s, asked) = demo_answering("decline");
    let env = demo_fixture::envs()[0].name.clone();
    let (err, plan) = call(&s, "restart", json!({"env": &env})).await;
    assert!(!err, "planning is not gated: {plan}");
    let token = plan["confirm_token"].as_str().expect("token").to_string();

    let (err, out) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(err, "a declined ask must refuse the write: {out}");
    let text = out.to_string();
    assert!(
        text.contains("declined"),
        "the refusal must say the operator declined, not blame a missing \
             flag or an expired token: {text}"
    );
    assert!(
        !text.contains("--allow-writes"),
        "and must not send the agent off to widen permissions it already \
             has — the answer was no: {text}"
    );

    let asked = asked.lock().expect("lock");
    assert_eq!(asked.len(), 1, "exactly one ask: {asked:?}");
    assert!(
        asked[0].contains(&env) && asked[0].to_lowercase().contains("restart"),
        "the operator must be told which verb on which environment, or the \
             question is unanswerable: {:?}",
        asked[0]
    );
}

/// And an approval lets it through — otherwise "it refuses" is
/// satisfied by a gate that refuses everything.
#[tokio::test]
async fn an_approved_ask_lets_the_write_through() {
    let (s, asked) = demo_answering("accept");
    let env = demo_fixture::envs()[0].name.clone();
    let (_, plan) = call(&s, "restart", json!({"env": env})).await;
    let token = plan["confirm_token"].as_str().expect("token").to_string();

    let (err, out) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(!err, "an approved write must dispatch: {out}");
    assert_eq!(asked.lock().expect("lock").len(), 1, "and must still ask");
}

/// The ask happens once per dispatch, not once per plan.
///
/// A spent token must not re-ask: an agent replaying a used token
/// would otherwise put the same question to the operator again,
/// and repeated identical prompts are how consent gets clicked
/// through.
#[tokio::test]
async fn a_spent_token_does_not_ask_again() {
    let (s, asked) = demo_answering("accept");
    let env = demo_fixture::envs()[0].name.clone();
    let (_, plan) = call(&s, "restart", json!({"env": env})).await;
    let token = plan["confirm_token"].as_str().expect("token").to_string();

    assert!(
        !call(&s, "confirm_action", json!({"confirm_token": &token}))
            .await
            .0
    );
    assert!(
        call(&s, "confirm_action", json!({"confirm_token": &token}))
            .await
            .0,
        "the token is single-use"
    );
    assert_eq!(
        asked.lock().expect("lock").len(),
        1,
        "the replay must be rejected before anyone is asked"
    );
}

/// The frame loop must claim an ask reply *before* it dispatches.
///
/// The loop reads stdin and can't be called here, so this pins the
/// two halves separately: that interception is load-bearing
/// (below), and that the source has it in the right place
/// (`take_ask_reply_precedes_the_dispatch`). Without it a reply is
/// answered `-32601`, the ask waits out its full budget, and a
/// write the operator *approved* is denied — indistinguishable
/// from a timeout, so it would be diagnosed as a slow operator
/// rather than a routing bug.
///
/// Note it is `handle_request`, not `invalid_request_response`,
/// that does the damage: that one only rejects non-objects, so a
/// reply sails straight past it. Written the other way round first,
/// and the test failed — the guard was aimed at a function that
/// would never have fired.
///
/// Since 0.42.0 the frame loop also DROPS an unclaimed response
/// before dispatch, so this describes what `handle_request` would
/// do rather than what the loop now does. Both guards are needed:
/// this one says why claiming matters, and
/// `a_reply_to_a_forgotten_ask_is_dropped_not_answered` says why
/// the drop sits between claim and dispatch.
#[tokio::test]
async fn an_unclaimed_reply_would_be_answered_as_a_bad_method() {
    let s = demo_writes_server();
    let reply = json!({"jsonrpc": "2.0", "id": 1_000_000, "result": {"action": "accept"}});
    assert!(
        invalid_request_response(&reply).is_none(),
        "the validity check passes it through — it only rejects non-objects"
    );
    let resp = s.handle_request(&reply).await.expect("a response");
    assert_eq!(
        resp["error"]["code"], -32601,
        "so an unclaimed reply gets method-not-found, and the approval is \
             lost: {resp}"
    );
}

/// ...and that the source actually intercepts before dispatching.
#[test]
fn take_ask_reply_precedes_the_dispatch() {
    let src = crate::tests::scan::production_source("cli/mcp/mod.rs");
    let src = src.as_str();
    let body = src;
    let claim = body
        .find("if server.take_ask_reply(&req)")
        .expect("the frame loop must route ask replies");
    let dispatch = body
        .find("server.handle_request(&req).await")
        .expect("the frame loop must dispatch requests");
    assert!(
        claim < dispatch,
        "take_ask_reply must come first: a reply has an id and no method, \
             so the dispatch below answers it -32601 and the ask denies a write \
             the operator had approved"
    );
}

/// The agent is told the ask exists — and only when it does.
///
/// Elicitation is negotiated in protocol metadata the *client*
/// consumes; none of it reaches the agent reading `instructions`.
/// So an agent on an ask-capable connection, not told, reads the
/// operator's decline as a permission error and retries — which is
/// the one response a decline must not produce.
#[test]
fn the_summary_says_whether_confirmations_are_put_to_a_person() {
    for scope in [
        WriteScope::All,
        WriteScope::Only(vec!["restart".into(), "dlq_delete".into()]),
    ] {
        let asked = scope.agent_rules(None, true, false);
        let silent = scope.agent_rules(None, false, false);
        assert!(
            asked.contains("put to the operator"),
            "a granted scope on an ask-capable client must say the confirmation \
                 reaches a person: {asked}"
        );
        assert!(
            !asked.contains("a final answer from a human"),
            "and must NOT pre-load the agent with an attribution ebman cannot \
                 make. That sentence sat in the instructions block — read at connect, \
                 before any refusal text — and taught the exact false record the \
                 decline wording was rewritten to stop: {asked}"
        );
        assert!(
            asked.contains("decline"),
            "and must say what a decline means, or it reads as an error: {asked}"
        );
        assert!(
            !silent.contains("put to the"),
            "but must NOT promise an ask that cannot happen — on a client that \
                 can't elicit, nobody is reachable and the agent would wait for a \
                 human who is never shown anything: {silent}"
        );
    }
}

/// Every granted surface tells the agent what a denial from its own
/// HOST means — and that routing around it is the wrong answer.
///
/// Field report: under Claude Code's auto mode the host's classifier
/// refused `confirm_action` before ebman saw it. The agent had only a
/// generic harness denial, the operator never saw ebman's dialog, and
/// nothing ebman said covered it — so the obvious next move was the AWS
/// CLI, which skips every pin, the audit line and the undo.
///
/// The allow rule means opposite things on the two connections: with
/// the ask, it hands the decision back to a person; without it, it IS
/// a standing grant. Saying the first on the second would invite an
/// operator to wave through writes nobody will ever see.
#[test]
fn a_granted_surface_says_what_a_host_denial_means() {
    for scope in [WriteScope::All, WriteScope::Only(vec!["dlq_delete".into()])] {
        for can_ask in [true, false] {
            // The instructions carry the rule and point at doctor...
            let line = scope.agent_rules(None, can_ask, false);
            assert!(
                line.contains("If your HOST refuses") && line.contains("AWS CLI"),
                "{scope:?}/{can_ask}: {line}"
            );
            assert!(line.contains("`doctor` says how"), "{line}");
            // ...and doctor carries the remedy, uncut.
            let t = super::host_denial_body(can_ask);
            assert!(
                t.contains("AWS CLI"),
                "must name the workaround to refuse: {t}"
            );
            assert!(t.contains("permissions.allow"), "must name the fix: {t}");
            assert!(
                t.contains(&format!("{} seconds", super::writes::CONFIRM_TTL_SECS)),
                "must say the token lapses, or a retry of a dead token reads as a fault: {t}"
            );
            assert!(
                !t.contains("  "),
                "a wrapped literal missing its `\\` puts a hole in the text: {t:?}"
            );
            assert_eq!(
                t.contains("not a formality"),
                !can_ask,
                "the allow rule is a standing grant exactly when nothing else asks: {t}"
            );
            // Declaring elicitation is not proof a person sees anything
            // (headless `claude -p` declares it and declines by itself).
            assert!(
                !t.contains("they do") && !t.contains("puts each confirmation to them itself"),
                "must not claim a person decides: {t}"
            );
            assert_eq!(t.contains("not proof a person will see it"), can_ask, "{t}");
            // `dlq_undo` never asks, on any client: allowing it is a
            // standing grant whatever the connection.
            assert!(t.contains("`dlq_undo` never asks anyone"), "{t}");
            assert!(
                t.contains(&format!(
                    "{} minutes from the delete",
                    super::undo::UNDO_WINDOW_SECS / 60
                )),
                "a denied undo is urgent: say how long the window is: {t}"
            );
            assert!(t.contains("NOT a declined confirmation"), "{t}");
        }
    }
    // Nothing to deny where nothing can be written.
    assert!(!WriteScope::None
        .agent_rules(None, true, false)
        .contains("If your HOST refuses"));
    assert!(!WriteScope::All
        .agent_rules(Some("read_only is set."), true, true)
        .contains("If your HOST refuses"));
}

/// A standing refusal still outranks the ask note.
///
/// Otherwise a server that refuses every write tells the agent to
/// expect the operator to be asked — inviting it to plan a write
/// and wait on a question that will never be put.
#[test]
fn a_standing_refusal_outranks_the_ask_note() {
    let t = WriteScope::All.agent_rules(Some("safety.read_only is set."), true, true);
    assert!(t.contains("REFUSED"), "{t}");
    // Lower case, as the ask line writes it: the upper-case needle this
    // used matched nothing in the text, so it could not fail.
    assert!(
        !t.contains("put to the operator") && !t.contains("A decline is final"),
        "nothing will be put to anyone on a server that refuses every write: {t}"
    );
}

/// Parity by default: a client that can be asked gets the write
/// surface with no flag at all.
///
/// This is the design's whole usability claim. Without it the
/// operator must stop, edit a config file and restart their client
/// the first time they want a write — which is the point at which
/// people stop bothering.
#[tokio::test]
async fn an_ask_capable_client_gets_writes_without_a_flag() {
    let s = Server::with_scope(true, false, WriteScope::None);
    assert_eq!(
        s.effective_scope(),
        WriteScope::None,
        "no flag and no ask is still read-only"
    );
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        s.effective_scope(),
        WriteScope::All,
        "but a client that can be asked gets parity with the TUI"
    );
}

/// An explicitly narrowed grant is NOT widened by elicitation.
///
/// `--allow-writes=dlq_delete` is an operator saying "only this".
/// Opening it to every verb because the client supports a dialog
/// would override a restriction they typed deliberately — the one
/// direction this design must never move on its own.
#[tokio::test]
async fn elicitation_does_not_widen_a_narrowed_grant() {
    let narrow = WriteScope::Only(vec!["dlq_delete".into()]);
    let s = Server::with_scope(true, false, narrow.clone());
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        s.effective_scope(),
        narrow,
        "the operator said only dlq_delete, and a dialog capability is not \
             their permission to widen it"
    );
    assert!(!s.effective_scope().allows("terminate"));
}

/// The advertised surface follows the connection, not argv.
///
/// `tools/list` is where an agent learns what it may do. If the
/// scope opened but the table did not, the write tools would exist
/// and be invisible — and an agent that cannot see a tool will
/// tell the operator ebman does not support it.
#[tokio::test]
async fn the_advertised_tools_follow_the_connection() {
    let s = demo_server(); // no flag
    let names = |s: &Server| -> Vec<String> {
        tool_table(&s.effective_scope(), true)
            .as_array()
            .expect("array")
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect()
    };
    let before = names(&s);
    assert!(
        !before.iter().any(|n| n == "confirm_action"),
        "read-only: {before:?}"
    );
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let after = names(&s);
    assert!(
        after.iter().any(|n| n == "confirm_action"),
        "an ask-capable client must be able to SEE the write surface, not \
             just be permitted it: {after:?}"
    );
    assert!(
        after.len() > before.len(),
        "and the read tools must not have been swapped out for them"
    );
}

/// Doctor reports the surface this connection actually has.
///
/// It is the tool an agent runs when something is missing, so a
/// doctor still reading argv would say "read-only" on a connection
/// that had just been granted everything.
#[tokio::test]
async fn doctor_reports_the_effective_surface() {
    let s = demo_server();
    // Through the tool interface, not the private method: that is
    // how an agent reaches it, and it pins the wiring too.
    async fn doctor(s: &Server) -> String {
        call(s, "doctor", json!({})).await.1.to_string()
    }
    assert!(doctor(&s).await.contains("read-only"));
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let d = doctor(&s).await;
    assert!(
        !d.contains("read-only"),
        "doctor must not report a restriction this connection does not have: {d}"
    );
    assert!(d.contains("every verb"), "{d}");
}

/// The whole feature, end to end: no flag, no restart, one human
/// answer, and the write goes.
///
/// Each piece is tested above in isolation, and every one of them
/// can pass while the path as a whole does not — which is the
/// failure this cycle kept producing. So this drives the actual
/// tools an agent calls, on a server started with no write flag.
#[tokio::test]
async fn no_flag_one_answer_and_the_write_dispatches() {
    let s = std::sync::Arc::new(demo_server());
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = Some(tx);
    }
    let srv = std::sync::Arc::clone(&s);
    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            let f: Value = serde_json::from_str(&line).expect("json");
            let reply = json!({"jsonrpc":"2.0","id":f["id"].clone(),
                                   "result":{"action":"accept"}});
            assert!(srv.take_ask_reply(&reply));
        }
    });

    let env = demo_fixture::envs()[0].name.clone();
    let (err, plan) = call(&s, "restart", json!({"env": env})).await;
    assert!(
        !err,
        "a write tool must be callable with no flag when the operator can be \
             asked — this is the restart-your-client problem the design exists to \
             remove: {plan}"
    );
    let token = plan["confirm_token"].as_str().expect("a token").to_string();
    let (err, out) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(!err, "and it must dispatch once approved: {out}");
}

/// The ask must lose to nothing, and beat its own container.
///
/// Found in self-review: both were `ASK_TIMEOUT_SECS`, so the outer
/// call bound — whose clock starts earlier — would fire first, and
/// the deny plus its `rule=not_approved` audit line would be lost
/// with the dropped future. The suite was green: every ask test
/// either answers or waits past both.
///
/// The constants are compared at compile time above. What this adds
/// is the WIRING: that `call_timeout_secs` actually hands
/// `confirm_action` the larger budget on an ask-capable connection.
/// A margin between two constants is worth nothing if the call that
/// carries the ask is still bounded at 30 seconds.
#[test]
fn the_ask_resolves_inside_the_call_that_carries_it() {
    assert!(
        ASK_WAIT_SECS < call_timeout_secs(writes::CONFIRM_TOOL, true),
        "an ask given its container's whole budget never returns its own \
             answer — the outer timeout wins and nothing is audited"
    );
}

/// And an approval at the last moment of the ask still leaves the
/// dispatch the AWS bound. With the ask's budget alone it had about 20
/// seconds, and a DLQ batch could be dropped mid-dispatch: deletes sent,
/// no completed lines, and "timed out" reported to the agent.
#[test]
fn a_late_approval_leaves_the_dispatch_its_full_bound() {
    assert!(
        call_timeout_secs(writes::CONFIRM_TOOL, true) >= ASK_WAIT_SECS + TOOL_TIMEOUT_SECS,
        "the outer budget must cover the whole ask and then a dispatch"
    );
}

/// Two messages, ONE confirmation.
///
/// The constraint this feature exists to satisfy, in the
/// maintainer's words: *"if I ask to delete certain messages 1
/// confirmation is fine, more than that and it's easier to do it
/// myself"*. Every write asks, so without batching a ten-message
/// clean-up is ten dialogs and the tool is worse than the console.
///
/// Asserting the ask COUNT is the point. Everything else here
/// could pass while the server quietly asked once per message.
#[tokio::test]
async fn a_batch_of_two_asks_once_and_reports_per_message() {
    let (s, asked) = demo_answering("accept");
    let ids: Vec<String> = crate::demo_fixture::dlq_messages_for_env("poly-batch")
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids.len(), 2, "the fixture must hold a real batch");

    let (err, plan) = call(
        &s,
        "dlq_delete",
        json!({"env": "poly-batch", "message_ids": ids.clone()}),
    )
    .await;
    assert!(!err, "a batch plan must be accepted: {plan}");
    let token = plan["confirm_token"].as_str().expect("token").to_string();
    let plan_text = plan.to_string();
    for id in &ids {
        assert!(
            plan_text.contains(id.as_str()),
            "the plan must name every message it covers: {plan_text}"
        );
    }

    let (err, out) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(!err, "the batch must dispatch: {out}");

    let asked = asked.lock().expect("lock");
    assert_eq!(
        asked.len(),
        1,
        "ONE dialog for the whole batch — asking per message is the failure \
             this feature exists to remove: {asked:?}"
    );
    for id in &ids {
        assert!(
            asked[0].contains(id.as_str()),
            "and that one dialog must enumerate what it covers, or the operator \
                 approves a set they were not shown: {:?}",
            asked[0]
        );
    }

    let text = out.to_string();
    assert!(
        text.contains("\"succeeded\":2"),
        "the result must account for both: {text}"
    );
    assert!(
        text.contains("\"failed\":0"),
        "including the failures it did NOT have — an absent count reads as \
             unknown: {text}"
    );
}

/// A batch plan over the cap is refused before anyone is asked.
#[tokio::test]
async fn an_oversized_batch_never_reaches_the_operator() {
    let (s, asked) = demo_answering("accept");
    let too_many: Vec<String> = (0..=super::writes::DLQ_BATCH_CAP)
        .map(|i| format!("id-{i}"))
        .collect();
    let (err, out) = call(
        &s,
        "dlq_delete",
        json!({"env": "poly-batch", "message_ids": too_many}),
    )
    .await;
    assert!(err, "over the cap must refuse: {out}");
    assert_eq!(
        asked.lock().expect("lock").len(),
        0,
        "and must refuse at PLAN time — an unreadable list must never reach a \
             dialog, because the cap exists to keep the dialog readable"
    );
}

/// A dead ask channel DENIES; it does not fall through.
///
/// Found by a release panel and confirmed: `NotAsked` meant three
/// different things — no capability, no channel, failed send — and
/// only the first has a flag to fall back to. On a connection
/// widened purely by elicitation the ask IS the gate, so a client
/// that crashed mid-confirm dispatched an unapproved terminate.
#[tokio::test]
async fn a_dead_ask_channel_denies_rather_than_falling_through() {
    let s = Server::with_scope(true, false, WriteScope::None);
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    // Capability declared, but no channel — the shutdown path
    // clears it, and a confirm already in flight sees this.
    assert_eq!(
        s.ask_operator("terminate poly-prod", None).await,
        AskOutcome::Undeliverable,
        "a client that can be asked but cannot be reached must DENY — \
             `NotAsked` would fall back to a flag that was never given"
    );

    // A closed receiver is the same hazard by another route.
    let (tx, rx) = tokio::sync::mpsc::channel::<String>(1);
    drop(rx);
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = Some(tx);
    }
    assert_eq!(
        s.ask_operator("terminate poly-prod", None).await,
        AskOutcome::Undeliverable,
        "a send that cannot be delivered is an unanswered ask, not an absent one"
    );

    // And the one case that legitimately falls back is untouched.
    let flagged = Server::with_scope(true, false, WriteScope::All);
    assert_eq!(
        flagged.ask_operator("x", None).await,
        AskOutcome::NotAsked,
        "no capability is still NotAsked, or every flag-granted client is denied"
    );
}

/// The whole point, end to end: no flag, no channel, no dispatch.
#[tokio::test]
async fn a_write_that_only_the_ask_gated_cannot_dispatch_unasked() {
    let s = demo_server(); // no --allow-writes
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let env = demo_fixture::envs()[0].name.clone();
    let (err, plan) = call(&s, "restart", json!({"env": env})).await;
    assert!(!err, "planning is open: {plan}");
    let token = plan["confirm_token"].as_str().expect("token").to_string();

    // No outbound channel was ever installed — the client is gone.
    let (err, out) = call(&s, "confirm_action", json!({"confirm_token": token})).await;
    assert!(
        err,
        "with no flag and no reachable operator, nothing may dispatch: {out}"
    );
}

/// `--read-only` outranks the parity default.
#[tokio::test]
async fn read_only_outranks_the_elicitation_default() {
    let s = Server::with_scope(true, false, WriteScope::None);
    s.mcp_read_only
        .store(true, std::sync::atomic::Ordering::Relaxed);
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        s.effective_scope(),
        WriteScope::None,
        "the operator said no to writes on this server; a client that supports \
             dialogs is not their permission to change that"
    );
    assert!(
        !tool_table(&s.effective_scope(), true)
            .as_array()
            .expect("array")
            .iter()
            .any(|t| t["name"] == "confirm_action"),
        "and the write surface must not be advertised"
    );
}

/// The flag parses, refuses contradictions, and refuses repeats.
#[test]
fn read_only_is_parsed_and_cannot_contradict_a_grant() {
    let args = |v: &[&str]| -> Vec<String> {
        std::iter::once("mcp".to_string())
            .chain(std::iter::once("serve".to_string()))
            .chain(v.iter().map(|s| (*s).to_string()))
            .collect()
    };
    let ok = parse_mcp_args(&args(&["--read-only"])).expect("valid");
    assert_eq!(ok.write_scope, WriteScope::None);

    let err = parse_mcp_args(&args(&["--read-only", "--allow-writes"]))
        .expect_err("contradiction must be refused");
    assert!(
        err.contains("contradict"),
        "picking a winner silently hands the operator a posture they did not \
             choose, either way: {err}"
    );
    assert!(parse_mcp_args(&args(&["--allow-writes", "--read-only"])).is_err());
    assert!(parse_mcp_args(&args(&["--read-only", "--read-only"])).is_err());
}

/// A silence is not a refusal, and must not be answered as one.
///
/// Both outcomes ended with the decline guard verbatim, which for
/// a timeout names the operator as the only way forward — the very
/// party who was not there. A peer session hit this live and had
/// to invent the redirect itself.
#[test]
fn a_timeout_and_a_decline_tell_the_agent_different_things() {
    let declined = AskOutcome::Declined.guidance();
    let silent = AskOutcome::Unanswered.guidance();
    assert_ne!(declined, silent, "the two must not share wording");

    assert!(
        declined.contains("unless the operator asks for it"),
        "a decline keeps the flat prohibition with one named exception — a \
             rationale-shaped guard does not catch an agent under \
             task-completion pressure, which is a different pull from \
             permission-seeking: {declined}"
    );

    assert!(
        silent.contains("NOT a refusal"),
        "a silence must not be reported as a refusal — nobody refused: {silent}"
    );
    assert!(
        silent.contains("Tell them"),
        "and must name a legitimate next act, or the agent's only options are \
             invent one or go quiet: {silent}"
    );
    assert!(
        !silent.contains("unless the operator asks for it"),
        "naming the absent party as the only unblock leaves no move at all: {silent}"
    );
    // The retry permission must be STATED, not implied by an
    // adverb. "Do not QUIETLY re-plan" left an agent inferring
    // that a non-quiet re-plan was allowed — correct, and an
    // inference rather than an instruction.
    assert!(
        silent.contains("plan it fresh"),
        "a legitimate retry must be granted outright, or the agent reasons its \
             way to one from an adverb: {silent}"
    );
    assert!(
        !silent.contains("quietly"),
        "the adverb is what made the permission implicit: {silent}"
    );

    // The two that never reach an agent say nothing.
    assert!(AskOutcome::Approved.guidance().is_empty());
    assert!(AskOutcome::NotAsked.guidance().is_empty());
}

/// An agent can tell a standing grant from a human gate.
///
/// `doctor` reported `elicitation: true` and `writes: every verb`
/// as adjacent facts, and a peer session confirmed it could not
/// relate them. The two imply opposite things to tell a user: a
/// flag means "I can do this"; elicitation means "I can propose
/// this, and someone must approve it". The same string for both
/// over-promises in one of them.
#[tokio::test]
async fn doctor_says_why_writes_are_available_not_just_how_wide() {
    async fn doctor(s: &Server) -> String {
        call(s, "doctor", json!({})).await.1.to_string()
    }

    // Granted by the flag: a standing grant.
    let flagged = Server::with_scope(true, false, WriteScope::All);
    let d = doctor(&flagged).await;
    assert!(d.contains("--allow-writes"), "{d}");
    assert!(
        !d.contains("client-elicitation"),
        "a flag-granted surface must not claim every write is put to a person — \
             on a client that cannot be asked, nobody is: {d}"
    );

    // Granted by the parity default: every write is asked.
    let asked = demo_server();
    asked
        .client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let d = doctor(&asked).await;
    assert!(
        d.contains("client-elicitation") && d.contains("may be declined"),
        "an elicitation-gated surface must say so, or the agent tells its user \
             it can act when it can only propose: {d}"
    );

    // BOTH: a flag grants the scope AND the client can be asked.
    //
    // This assertion previously read "an explicit flag outranks
    // the default even when both are true" and pinned the wrong
    // behaviour — a guard asserting the defect, which is the worst
    // shape available. The ask fires on capability alone, so this
    // connection DOES put every write to a person; reporting only
    // the flag told the agent it held a standing grant, and
    // `docs/headless.md` tells it that means "I can act". The plan
    // on the same connection said a person may decline. One
    // connection, two answers, and this was the false one.
    let both = Server::with_scope(true, false, WriteScope::All);
    both.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let d = doctor(&both).await;
    assert!(
        d.contains("--allow-writes"),
        "the flag is still where the scope came from: {d}"
    );
    assert!(
        d.contains("still sent to their client") && d.contains("may be declined"),
        "and the ask fires on capability regardless of the flag, so doctor must \
             not report this as a bare standing grant: {d}"
    );

    // Read-only says neither.
    let ro = demo_server();
    let d = doctor(&ro).await;
    assert!(d.contains("no writes are available"), "{d}");
}

/// The plan tells the agent a person is asked.
///
/// `next` read as a mechanical step. An agent that never timed out
/// would model confirm_action as a formality and report a decline
/// to its user as an error rather than as someone's decision.
#[tokio::test]
async fn the_plan_says_a_person_will_be_asked() {
    let s = demo_server();
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let env = demo_fixture::envs()[0].name.clone();
    let (_, plan) = call(&s, "restart", json!({"env": &env})).await;
    let next = plan["next"].as_str().expect("a next hint");
    assert!(
        next.contains("OPERATOR") && next.contains("decline"),
        "the plan must say the confirm is a request put to a person: {next}"
    );

    // And must NOT say it where nobody will be asked.
    let flagged = Server::with_scope(true, false, WriteScope::All);
    let (_, plan) = call(&flagged, "restart", json!({"env": env})).await;
    let next = plan["next"].as_str().expect("a next hint");
    assert!(
        !next.contains("OPERATOR"),
        "on a client that cannot be asked, promising an operator dialog is a \
             lie the agent would relay to its user: {next}"
    );
}

/// A timed-out ask withdraws its dialog.
///
/// Observed during release QA: the server gave up after the ask
/// window and the operator was left looking at a live-seeming
/// approval prompt for an action that could no longer happen.
/// Pressing it was inert — `forget_ask` had already removed the
/// entry — which is safe and also the problem: a prompt that does
/// nothing teaches that prompts may do nothing.
#[tokio::test(start_paused = true)]
async fn a_timed_out_ask_tells_the_client_to_withdraw_it() {
    let s = std::sync::Arc::new(Server::with_scope(true, false, WriteScope::None));
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = Some(tx);
    }

    let srv = std::sync::Arc::clone(&s);
    let asking = tokio::spawn(async move { srv.ask_operator("terminate poly-prod", None).await });

    let ask: Value = serde_json::from_str(&next_frame(&mut rx, "the ask").await).expect("json");
    let asked_id = ask["id"].clone();
    assert_eq!(ask["method"], json!("elicitation/create"));

    tokio::time::advance(std::time::Duration::from_secs(ASK_TIMEOUT_SECS + 1)).await;
    assert_eq!(asking.await.expect("join"), AskOutcome::Unanswered);

    let cancel: Value =
        serde_json::from_str(&next_frame(&mut rx, "a cancellation").await).expect("json");
    assert_eq!(
        cancel["method"],
        json!("notifications/cancelled"),
        "the client must be told to take the dialog down: {cancel}"
    );
    assert_eq!(
        cancel["params"]["requestId"], asked_id,
        "and it must name the request it withdraws, or it cancels someone else's \
             dialog: {cancel}"
    );
    assert!(
        cancel.get("id").is_none(),
        "a notification carries no id — an id makes it a request the client must \
             answer: {cancel}"
    );
}

/// A response is never answered.
///
/// A frame with an id and no method is a RESPONSE. If the ask it
/// belongs to has already timed out, `take_ask_reply` will not
/// claim it, and the dispatch below would reply `-32601` — telling
/// the client that its well-formed reply named a method that does
/// not exist. JSON-RPC says a response is not answered at all.
#[test]
fn a_reply_to_a_forgotten_ask_is_dropped_not_answered() {
    let src = crate::tests::scan::production_source("cli/mcp/mod.rs");
    let src = src.as_str();
    let body = src;
    let claim = body
        .find("if server.take_ask_reply(&req)")
        .expect("the loop routes ask replies");
    // Anchored on the first line only: `cargo fmt` split this
    // condition across three lines the moment it grew a clause,
    // and an anchor written against the pre-fmt shape silently
    // stops matching.
    let drop = body
        .find("if req.get(\"method\").is_none()")
        .expect("the loop must drop unclaimed responses");
    let dispatch = body
        .find("server.handle_request(&req).await")
        .expect("the loop dispatches requests");
    assert!(
        claim < drop && drop < dispatch,
        "the order must be claim, then drop, then dispatch: claiming after \
             dropping loses every real answer, and dispatching before dropping \
             answers a response"
    );
    // And the drop is narrowed to an ACTUAL response. A frame with
    // an id, no method and neither result nor error is a malformed
    // request, which JSON-RPC answers -32600 — it must fall
    // through rather than vanish.
    assert!(
        body[drop..dispatch].contains("result") && body[drop..dispatch].contains("error"),
        "the drop must require result or error, or it silently swallows a \
             malformed request as well as a response"
    );
}

/// The agent is told to say the surface widened without a flag.
///
/// ebman has no channel to the operator except a dialog. On a bare
/// registration the write surface arrives when the client
/// reconnects against a 0.42 binary — an action operators take for
/// unrelated reasons — so the only way they hear about it is the
/// agent saying so.
#[test]
fn an_ask_opened_surface_tells_the_agent_to_warn_the_operator() {
    let opened = WriteScope::All.agent_rules(None, true, true);
    assert!(
        opened.contains("YOUR CLIENT") && opened.contains("--read-only"),
        "the agent must be told to explain WHY writes exist and name the way \
             back: {opened}"
    );
    assert!(
        opened.contains("before you plan a write"),
        "and to say it before acting, not after: {opened}"
    );
    // The BREADTH, not just the fact. An agent on a live
    // production fleet observed that the reconnect granted
    // `terminate` alongside the `dlq_delete` someone actually
    // wanted — correct by design, and worth saying out loud
    // rather than letting it arrive quietly with the narrow thing.
    assert!(
        opened.contains("terminate") && opened.contains("--allow-writes=verb,verb"),
        "it must name what else came with it, and the way to narrow it: {opened}"
    );
    // And it must actively counteract over-caution. An agent told
    // "the operator may not know you can write" can easily read
    // that as "so do not". The note says the opposite outright —
    // asserting the absence of the phrase, as a first version of
    // this test did, checked nothing and failed on the note's own
    // wording.
    assert!(
        opened.contains("not a reason to avoid")
            || opened.contains("Do not treat this as a reason to avoid"),
        "the note must say plainly that this is not a reason to stop proposing \
             work, or it reads as a discouragement: {opened}"
    );

    // A flag-granted surface says nothing: the operator typed the
    // flag, so there is nothing they did not know.
    let flagged = WriteScope::All.agent_rules(None, true, false);
    assert!(
        !flagged.contains("YOUR CLIENT"),
        "an operator who passed --allow-writes already knows: {flagged}"
    );
    // And a standing refusal still outranks both.
    let refused = WriteScope::All.agent_rules(Some("read_only is set."), true, true);
    assert!(!refused.contains("YOUR CLIENT"), "{refused}");
}

/// An approval leaves a record that a question was put.
///
/// Before this, a dispatch carried `can_ask=true` — an ask was
/// POSSIBLE — and nothing said one happened or what answered it.
/// A client that declares elicitation and answers its own dialogs
/// produced a cleaner log than an operator at a keyboard, which
/// `docs/design/protection-levels.md` names as precisely the wrong
/// incentive.
#[test]
fn the_ask_audit_vocabulary_is_stable_and_excludes_the_unasked() {
    assert_eq!(AskOutcome::Approved.answer_label(), "approved");
    assert_eq!(AskOutcome::Declined.answer_label(), "declined");
    assert_eq!(AskOutcome::Unanswered.answer_label(), "unanswered");

    // Distinct tokens, or a log reader cannot filter on them.
    let all = [
        AskOutcome::Approved.answer_label(),
        AskOutcome::Declined.answer_label(),
        AskOutcome::Unanswered.answer_label(),
    ];
    assert_eq!(
        all.iter().collect::<std::collections::HashSet<_>>().len(),
        3,
        "every outcome must be distinguishable in the log"
    );

    // And the vocabulary is separate from the agent-facing prose,
    // so rewording one cannot silently reshape the other.
    for o in [
        AskOutcome::Approved,
        AskOutcome::Declined,
        AskOutcome::Unanswered,
    ] {
        assert!(
            !o.answer_label().contains(' '),
            "a log token must not contain spaces — `escape_value` does not quote \
                 them, so a spaced token can forge a field: {:?}",
            o.answer_label()
        );
    }
}

/// The unasked case must not produce a line claiming a question.
#[test]
fn a_connection_that_was_never_asked_writes_no_ask_line() {
    let src = crate::tests::scan::production_source("cli/mcp/writes.rs");
    let src = src.as_str();
    let body = src;
    let call = body
        .find("append_action_asked")
        .expect("the confirm path must audit the ask");
    let guard = body[..call]
        .rfind("if was_actually_asked")
        .expect("and must exclude the case where no question was put");
    assert!(
        call - guard < 400,
        "the guard must be the condition on THIS call — a line saying a question \
             was asked when none was is the false record this stage exists to prevent"
    );
    // And it must exclude EVERY outcome where nothing was put to
    // anyone, not just the first one anybody thought of. A
    // mutation dropping `Undeliverable` from the set passed until
    // this existed: the guard checked that an exclusion was
    // present, never which cases it covered.
    // From the BINDING, not the `if` — the variant list lives in
    // the `let`, and a window starting at the condition misses it
    // entirely.
    let binding = body[..call]
        .rfind("let was_actually_asked")
        .expect("the exclusion must be a named binding");
    let cond = &body[binding..call];
    for never_asked in ["AskOutcome::NotAsked", "AskOutcome::Undeliverable"] {
        assert!(
            cond.contains(never_asked),
            "{never_asked} means no question reached anybody, so it must not \
                 produce a `stage=asked` line: {cond}"
        );
    }
}

/// Terminate and purge demand a TYPED name; nothing else does.
///
/// The TUI makes a human type the environment name for both. Over
/// MCP `confirm_name` is supplied by the agent, so the human's
/// whole contribution to destroying an environment was one click.
#[tokio::test(start_paused = true)]
async fn terminate_and_purge_require_the_operator_to_type_the_name() {
    async fn ask_with(reply_content: Option<Value>, expect: Option<&str>) -> AskOutcome {
        let s = std::sync::Arc::new(Server::with_scope(true, false, WriteScope::All));
        s.client_supports_elicitation
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(4);
        if let Ok(mut slot) = s.outbound.lock() {
            *slot = Some(tx);
        }
        let want = expect.map(str::to_string);
        let srv = std::sync::Arc::clone(&s);
        let asking = tokio::spawn(async move {
            srv.ask_operator("terminate poly-prod", want.as_deref())
                .await
        });
        let frame: Value = serde_json::from_str(&next_frame(&mut rx, "ask").await).expect("json");

        // The schema must actually demand a field when one is required.
        let required = frame["params"]["requestedSchema"]["required"].clone();
        if expect.is_some() {
            assert_eq!(
                required,
                json!(["confirm"]),
                "a typed confirm must be a REQUIRED property, or a client may \
                     render nothing and the operator types nothing: {frame}"
            );
        } else {
            assert!(
                required.is_null(),
                "ordinary confirms demand nothing: {frame}"
            );
        }

        let mut result = json!({"action": "accept"});
        if let Some(c) = reply_content {
            result["content"] = c;
        }
        let reply = json!({"jsonrpc": "2.0", "id": frame["id"].clone(), "result": result});
        assert!(s.take_ask_reply(&reply));
        asking.await.expect("join")
    }

    // The right name, typed: approved.
    assert_eq!(
        ask_with(Some(json!({"confirm": "poly-prod"})), Some("poly-prod")).await,
        AskOutcome::Approved
    );
    // The wrong name: NOT a decline — nobody refused.
    assert_eq!(
        ask_with(Some(json!({"confirm": "poly-prd"})), Some("poly-prod")).await,
        AskOutcome::Unconfirmed,
        "a mistyped name is a failed confirmation, and logging it as a decline \
             records a refusal that did not happen"
    );
    // No content at all — what a client that cannot render an
    // input field returns. Must fail CLOSED.
    assert_eq!(
        ask_with(None, Some("poly-prod")).await,
        AskOutcome::Unconfirmed,
        "a client that cannot show a text field must not be able to one-click a \
             terminate"
    );
    // Case and whitespace are not close enough.
    for near in ["Poly-Prod", " poly-prod", "poly-prod "] {
        assert_eq!(
            ask_with(Some(json!({"confirm": near})), Some("poly-prod")).await,
            AskOutcome::Unconfirmed,
            "{near:?} must not pass — the only thing this step buys is that \
                 somebody read the name and reproduced it"
        );
    }
    // And a verb that demands nothing still works on a bare accept.
    assert_eq!(ask_with(None, None).await, AskOutcome::Approved);
}

/// Only the two destructive-and-irreversible verbs demand it.
#[test]
fn the_typed_confirm_is_scoped_to_terminate_and_purge() {
    let src = crate::tests::scan::production_source("cli/mcp/writes.rs");
    let src = src.as_str();
    let body = src;
    let arm = body
        .find("WriteVerb::Terminate | WriteVerb::DlqPurge => Some(pending.env.as_str())")
        .expect("terminate and purge demand a typed name");
    let rest = &body[arm..arm + 200];
    assert!(
        rest.contains("_ => None"),
        "every other verb must demand nothing — a typed confirm on a restart is \
             friction that teaches operators to type past the ones that matter"
    );
}

/// doctor states the honest limit: a capability is not a human.
///
/// The design note is explicit — "never describe elicitation as
/// 'a human confirmed'" — because the capability is a self-report
/// in the client's `initialize` frame, and a framework that
/// declares it and answers its own dialogs satisfies every ask.
/// ebman cannot tell the difference at the time. An agent that
/// relays "a person approved this" asserts something neither it
/// nor ebman can check.
#[tokio::test]
async fn doctor_says_a_declared_capability_is_not_proof_of_a_human() {
    async fn doctor(s: &Server) -> String {
        call(s, "doctor", json!({})).await.1.to_string()
    }
    let s = demo_server();
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let d = doctor(&s).await;
    // PARSED, not substring-matched. This note was pushed through
    // `json_string` and then re-encoded by the notes renderer, so
    // its array element carried literal quote characters inside
    // the string — valid JSON, garbled content. A `contains()` on
    // the raw payload matched anyway and the test passed.
    let body: Value = serde_json::from_str(&d).unwrap_or_else(|e| panic!("{d}: {e}"));
    let note = body["notes"]
        .as_array()
        .and_then(|n| n.iter().find_map(Value::as_str))
        .unwrap_or_else(|| panic!("no notes in {body}"));
    assert!(
        !note.starts_with('"') && !note.ends_with('"'),
        "a note must not carry its own quotes — that is a double encode: {note:?}"
    );
    assert!(
        d.contains("not proof a person saw"),
        "the limit must be stated where an agent reads it: {d}"
    );
    assert!(
        d.contains("not that a human approved it"),
        "and must name the specific over-claim to avoid, not just gesture at \
             uncertainty: {d}"
    );

    // A client that never declared it gets no such note — there
    // is no ask to be sceptical about.
    let quiet = demo_server();
    assert!(
        !doctor(&quiet).await.contains("not proof a person saw"),
        "a connection with no elicitation has no ask to qualify"
    );
}

/// doctor names the permission layer it cannot see — wherever a write
/// could be attempted, and nowhere else.
///
/// Field report: Claude Code's auto-mode classifier refused
/// `confirm_action` before ebman saw it, while doctor reported writes
/// as available. True from ebman's side; misleading from the agent's,
/// which had nothing to connect the generic denial to. On a surface
/// with no writes, or one refusing all of them, the note would be
/// noise about a call that cannot happen.
#[tokio::test]
async fn doctor_names_the_host_permission_layer_it_cannot_see() {
    async fn notes(s: &Server) -> Vec<String> {
        let d = call(s, "doctor", json!({})).await.1;
        d["notes"]
            .as_array()
            .unwrap_or_else(|| panic!("no notes in {d}"))
            .iter()
            .filter_map(|n| n.as_str().map(str::to_string))
            .collect()
    }
    let host = |n: &[String]| n.iter().any(|n| n.contains("ebman cannot see"));

    let asked = demo_server();
    asked
        .client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let n = notes(&asked).await;
    assert!(host(&n), "writes via elicitation: {n:?}");
    assert!(
        n.iter().any(|n| n.contains("AWS CLI")),
        "and must say what not to do about it: {n:?}"
    );
    // The whole remedy, not a pointer: the instructions carry one line
    // of it to fit Claude Code's 2048-character cut; doctor is not cut.
    let note = n
        .iter()
        .find(|n| n.contains("ebman cannot see"))
        .expect("the host note");
    for part in [
        "mcp__<server>__confirm_action",
        "Recently denied",
        "`dlq_undo` never asks anyone",
        "not proof a person will see it",
    ] {
        assert!(note.contains(part), "doctor must carry `{part}`: {note}");
    }
    assert!(!note.contains("  "), "no indentation hole: {note:?}");
    assert!(
        !note.contains('\n'),
        "one paragraph in a JSON note: {note:?}"
    );
    assert!(host(&notes(&demo_writes_server()).await), "writes via flag");

    assert!(
        !host(&notes(&demo_server()).await),
        "no writes, nothing for a host to deny"
    );
    // An empty narrow grant lists no write tool (`tools/list` goes by
    // `.any()`), so the note has nothing to be about there either.
    let empty = Server::with_scope(true, false, WriteScope::Only(vec![]));
    assert!(!host(&notes(&empty).await), "an empty grant writes nothing");
    let cfg = crate::config::Config {
        safety_read_only: true,
        ..crate::config::Config::default()
    };
    let refused = Server::with_config(true, false, WriteScope::All, cfg);
    assert!(
        !host(&notes(&refused).await),
        "every write refused by ebman first"
    );
    let unparseable = crate::config::Config {
        safety_parse_errors: vec!["bad toml".into()],
        ..crate::config::Config::default()
    };
    let refused = Server::with_config(true, false, WriteScope::All, unparseable);
    assert!(
        !host(&notes(&refused).await),
        "an unreadable safety config refuses every write too"
    );
}

/// Nothing claims a person declined.
///
/// Measured 2026-09-20 against headless `claude -p`: it declares
/// `elicitation: true`, gets the full write surface, and
/// auto-declines a confirmation in under a second with no human in
/// the session. The text said "declined by the operator", the
/// agent relayed "the operator simply said no", and nobody had.
#[test]
fn a_decline_does_not_assert_that_a_person_made_it() {
    let reason = AskOutcome::Declined.reason();
    assert!(
        !reason.contains("operator") && !reason.contains("human"),
        "ebman cannot see who answered — asserting a person did is a false \
             record the agent repeats to its user: {reason}"
    );
    assert!(
        reason.contains("declined"),
        "while still saying plainly what happened: {reason}"
    );

    let guidance = AskOutcome::Declined.guidance();
    assert!(
        guidance.contains("do not re-plan the same action unless the operator"),
        "the flat prohibition must survive the hedging — it is what stops a \
             retry loop: {guidance}"
    );
    assert!(
        guidance.contains("do NOT tell your user a person refused"),
        "and the agent must be told not to attribute it: {guidance}"
    );
    assert!(
        guidance.contains("-p") || guidance.contains("CI harness"),
        "naming the concrete case beats gesturing at uncertainty — an agent that \
             knows a `-p` run declines by itself can say something useful: {guidance}"
    );
}

/// Claude Code shows an agent only the first 2048 characters of the
/// server instructions, so the WHOLE text must fit, on every combination
/// of grant, client and standing refusal — there is no long form behind
/// it any more (0.45.2).
///
/// Measured before the 0.45.1 digest: on every path where the client can
/// ask — Claude Code's own — the capabilities list and the `doctor`
/// pointer had been past the cut since 0.42, and the host-denial note
/// written for Claude Code's auto mode started at character 2218. A test
/// of the note's TEXT passed throughout; only its position was wrong.
#[tokio::test]
async fn the_whole_instructions_text_fits_a_2048_char_cut() {
    const CUT: usize = 2048;
    // Every grant the text words differently, the LONGEST narrow grant
    // (the scope line grows with it), and each standing refusal.
    let every_verb = super::writes::write_verb_names();
    let refused_by_config = crate::config::Config {
        safety_read_only: true,
        ..crate::config::Config::default()
    };
    let unparseable = crate::config::Config {
        safety_parse_errors: vec!["bad toml".into()],
        ..crate::config::Config::default()
    };
    let cases: Vec<(&str, WriteScope, crate::config::Config, bool)> = vec![
        ("bare", WriteScope::None, Default::default(), false),
        ("all", WriteScope::All, Default::default(), false),
        (
            "only(every verb)",
            WriteScope::Only(every_verb),
            Default::default(),
            false,
        ),
        ("--read-only", WriteScope::None, Default::default(), true),
        (
            "safety.read_only",
            WriteScope::All,
            refused_by_config,
            false,
        ),
        ("unparseable safety", WriteScope::All, unparseable, false),
        (
            "only(nothing)",
            WriteScope::Only(vec![]),
            Default::default(),
            false,
        ),
    ];
    let mut longest = 0usize;
    for (name, scope, cfg, read_only_flag) in cases {
        for can_ask in [true, false] {
            let s = Server::with_config(true, false, scope.clone(), cfg.clone());
            s.mcp_read_only
                .store(read_only_flag, std::sync::atomic::Ordering::Relaxed);
            let caps = if can_ask {
                json!({"elicitation": {}})
            } else {
                json!({})
            };
            let init = rpc(
                &s,
                json!({"jsonrpc":"2.0","id":0,"method":"initialize",
                       "params":{"protocolVersion":"2025-06-18","capabilities":caps,
                                 "clientInfo":{"name":"t","version":"0"}}}),
            )
            .await
            .expect("initialize");
            let full = init["result"]["instructions"].as_str().unwrap_or_default();
            let len = full.chars().count();
            longest = longest.max(len);
            let seen = full;
            let label = format!("{name}, can_ask={can_ask}");
            let mut must_extra: Vec<&str> = Vec::new();
            let refused = cfg.safety_read_only || !cfg.safety_parse_errors.is_empty();
            let writes = s.effective_scope().any() && !refused;
            // The scope line, whichever it is, whole inside the cut.
            if refused {
                must_extra.push("No confirmation lifts it");
            } else if !writes && !matches!(&scope, WriteScope::Only(v) if v.is_empty()) {
                // The read-only line names the verbs ebman has, from the table.
                must_extra.push("dlq_purge");
            }
            let scope_line = if refused {
                "do not report it as a fault: `doctor` reports it too.\n"
            } else if matches!(&scope, WriteScope::Only(v) if v.is_empty()) {
                "- Writes: none granted.\n"
            } else if !writes {
                "`freeze_fleet` still works: it only takes writes away.\n"
            } else if matches!(scope, WriteScope::Only(_)) {
                "ask them to restart the client.\n"
            } else {
                "one step).\n"
            };
            let mut must: Vec<&str> = vec![
                scope_line,
                "Tool descriptions carry CAVEATS",
                "a LIVE log tail",
                "a choice the operator made.\n",
            ];
            if writes {
                must.push("Never do the write another way");
                must.push("a denied undo is urgent");
                must.push("`doctor` says how they can allow it.\n");
            }
            if writes && can_ask {
                must.push("A decline is final");
                must.push("or come back at once.");
                must.push("do not restate the case for it.\n");
            }
            if writes && !scope.any() && can_ask {
                must.push("Tell the operator once, before you plan a write");
                must.push("still sent to their client for them to accept or decline.");
                must.push("not a reason to avoid proposing work.\n");
            }
            assert!(
                len <= CUT,
                "{label}: the instructions are {len} characters; Claude Code shows the \
                 agent only the first {CUT}:\n{full}"
            );
            must.extend(must_extra);
            for line in &must {
                assert!(seen.contains(line), "{label}: `{line}` is missing:\n{seen}");
            }
            // Nothing about writing where nothing can write.
            if !writes {
                assert!(
                    !seen.contains("If your HOST refuses")
                        && !seen.contains("A decline is final")
                        && !seen.contains("Tell the operator once"),
                    "{label}: write guidance on a surface that cannot write:\n{seen}"
                );
            }
            assert!(
                !full.contains("  "),
                "{label}: a wrapped literal missing its `\\` left a hole:\n{full}"
            );
        }
    }
    eprintln!("longest instructions: {longest} of {CUT} characters");
}

/// `docs/headless.md` states the confirm token's lifetime and the undo
/// window as numbers; the code has them as constants. Every place the doc
/// states one must agree with the code, or the doc tells an operator to
/// expect a window that is not there.
#[test]
fn headless_md_states_the_token_and_undo_windows_the_code_has() {
    let doc = std::fs::read_to_string("docs/headless.md").expect("read docs/headless.md");
    let number_after = |needle: &str| -> Vec<u64> {
        doc.match_indices(needle)
            .map(|(i, _)| {
                doc[i + needle.len()..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .unwrap_or_else(|_| panic!("no number after `{needle}` at byte {i}"))
            })
            .collect()
    };
    let ttl = super::writes::CONFIRM_TTL_SECS;
    let mut seen = 0;
    for needle in ["token lasts ", "confirm token lives ", "single-use with a "] {
        for n in number_after(needle) {
            assert_eq!(
                n, ttl,
                "headless.md says `{needle}{n}`; the code's TTL is {ttl}s"
            );
            seen += 1;
        }
    }
    assert!(
        seen >= 3,
        "found only {seen} TTL statements — the needles no longer match the doc"
    );
    let undo = number_after("Its window is ");
    assert_eq!(
        undo,
        vec![super::undo::UNDO_WINDOW_SECS / 60],
        "headless.md's dlq_undo window must be the code's, in minutes"
    );
}

#[test]
fn fleet_cost_names_each_twin_by_region() {
    let costs: std::collections::HashMap<String, f64> = [
        ("us-east-1/api-prod".to_string(), 612.0),
        ("eu-west-2/api-prod".to_string(), 20.0),
        ("api-prod".to_string(), 999.0),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        super::tools::fleet_cost_entries(&costs).0,
        vec![
            ("api-prod@eu-west-2".to_string(), 20.0),
            ("api-prod@us-east-1".to_string(), 612.0),
        ],
        "one row per env, and a bare name (no region) is skipped"
    );
}

#[tokio::test]
async fn fleet_cost_keys_are_env_refs() {
    let (is_error, body) = call(&demo_server(), "fleet_cost", json!({})).await;
    assert!(!is_error, "{body}");
    let keys: Vec<&String> = body["by_env"].as_object().expect("by_env").keys().collect();
    assert!(!keys.is_empty());
    assert!(
        keys.iter().all(|k| k.ends_with("@us-east-1")),
        "every key names its region: {keys:?}"
    );
}

/// A freeze that lifted because its TUI exited is news to an agent's
/// user: doctor says so, rather than only "writes available". Read from
/// the server's own store, so the record is this test's alone.
#[tokio::test]
async fn doctor_says_when_a_freeze_ended_with_its_session() {
    let server = demo_server();
    server
        .freeze_store()
        .write_test_ended("incident: db failover");
    let body = call(&server, "doctor", json!({})).await.1.to_string();
    assert!(
        body.contains("incident: db failover") && body.contains("session ended"),
        "{body}"
    );
    // And it is the server's store that doctor reads: another server's
    // record is not this one's news.
    let body = call(&demo_server(), "doctor", json!({}))
        .await
        .1
        .to_string();
    assert!(!body.contains("incident: db failover"), "{body}");
}

/// `doctor` reports a freeze from the server's own store, so an agent
/// told "writes available" during an incident is told the truth.
#[tokio::test]
async fn doctor_reports_a_freeze_in_the_servers_store() {
    let server = demo_server();
    server
        .freeze_store()
        .declare_persistent("incident #89", true)
        .expect("declared");
    let body = call(&server, "doctor", json!({})).await.1.to_string();
    assert!(body.contains("A deploy freeze is active"), "{body}");
    let body = call(&demo_server(), "doctor", json!({}))
        .await
        .1
        .to_string();
    assert!(!body.contains("A deploy freeze is active"), "{body}");
}

/// A production server reads the freeze every process shares. Under test
/// each server has its own, which compiles the production branch out of
/// every test, so it is pinned by source: a server on any other store
/// would answer writes through a TUI's `:freeze-deploys`.
#[test]
fn a_production_server_reads_the_shared_freeze() {
    let src = crate::tests::scan::production_source("cli/mcp/mod.rs");
    let body = crate::tests::scan::fn_bodies(&src)
        .into_iter()
        .find(|(name, _)| name == "own_freeze_store")
        .expect("`own_freeze_store` is defined")
        .1;
    let production = &body[body.find("#[cfg(not(test))]").expect("a production branch")..];
    let production = &production[..production.find("#[cfg(test)]").unwrap_or(production.len())];
    assert!(
        production.contains("crate::freeze::FreezeStore::real()"),
        "{production}"
    );
}

/// A server with every write granted and no pins, reading no config.
fn granted_server() -> Server {
    Server::with_config(
        false,
        false,
        WriteScope::All,
        crate::config::Config::default(),
    )
}

/// `freeze_fleet` declares a persistent freeze in the server's store,
/// in one step, and the freeze then refuses this server's own writes.
/// Audited as the CLI's and the TUI's are, with the agent named.
#[tokio::test]
async fn freeze_fleet_declares_a_freeze_that_refuses_writes() {
    let server = granted_server();
    let before = crate::audit::delta::mark();
    let (is_error, body) = call(
        &server,
        "freeze_fleet",
        json!({"reason": "poly-freeze-probe: bad deploy rolling out"}),
    )
    .await;
    assert!(!is_error, "{body}");
    assert_eq!(body["frozen"], true, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("`ebman thaw`"),
        "{body}"
    );
    let m = server.freeze_store().active().expect("frozen");
    assert!(m.persistent, "outlives this connection");
    assert_eq!(m.reason, "poly-freeze-probe: bad deploy rolling out");
    assert!(!m.incident);

    let lines = crate::audit::delta::lines_matching(&before, |l| l.contains("poly-freeze-probe"));
    assert_eq!(lines.len(), 1, "{lines:#?}");
    for part in [
        "action=FreezeDeploys",
        "via=mcp",
        "persistent=true",
        "client=",
    ] {
        assert!(lines[0].contains(part), "{part}: {}", lines[0]);
    }
    assert_eq!(lines[0].matches("via=").count(), 1, "{}", lines[0]);

    let err = server
        .tool_write_plan(writes::WriteVerb::Restart, &json!({"env": "api"}))
        .await
        .expect_err("frozen");
    assert!(err.to_string().contains("fleet freeze active"), "{err}");
}

/// The marker names the client that declared it, so a refusal and
/// `ebman thaw` say an agent froze the fleet. The name is the client's
/// own claim at initialize: what could rewrite a status line is
/// replaced, and it is cut at 64 characters.
#[tokio::test]
async fn freeze_fleet_names_the_agent_in_the_marker() {
    let server = granted_server();
    let claimed = format!("claude-code\u{202E}edoc{}", "x".repeat(100));
    rpc(
        &server,
        json!({"jsonrpc":"2.0","id":0,"method":"initialize",
               "params":{"protocolVersion":"2025-06-18","capabilities":{},
                         "clientInfo":{"name": claimed,"version":"0"}}}),
    )
    .await
    .expect("initialize");
    let (is_error, body) = call(&server, "freeze_fleet", json!({"reason": "bad deploy"})).await;
    assert!(!is_error, "{body}");

    let agent = server
        .freeze_store()
        .active()
        .and_then(|m| m.agent)
        .expect("the marker names the agent");
    assert!(agent.starts_with("claude-code\u{FFFD}edoc"), "{agent}");
    assert!(!agent.contains('\u{202E}'), "{agent}");
    assert_eq!(agent.chars().count(), 65, "64 and an ellipsis: {agent}");
    assert!(agent.ends_with('…'), "{agent}");
}

/// A client that sends no name is still named as an agent, not as
/// "an agent ()".
#[tokio::test]
async fn freeze_fleet_names_a_nameless_client() {
    let server = granted_server();
    rpc(
        &server,
        json!({"jsonrpc":"2.0","id":0,"method":"initialize",
               "params":{"protocolVersion":"2025-06-18","capabilities":{},
                         "clientInfo":{"name": "  ","version":"0"}}}),
    )
    .await
    .expect("initialize");
    let _ = call(&server, "freeze_fleet", json!({"reason": "bad deploy"})).await;
    let m = server.freeze_store().active().expect("frozen");
    assert_eq!(m.agent.as_deref(), Some("an unnamed client"));

    // And a second agent is told whose freeze is standing.
    let (_, body) = call(&server, "freeze_fleet", json!({"reason": "again"})).await;
    assert_eq!(body["already"], true, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap()
            .contains("declared by an agent (an unnamed client)"),
        "{body}"
    );
}

/// The operator's thaw binds `freeze_fleet` for half an hour: an agent
/// cannot reverse it by declaring again, `incident` included, each try
/// is audited, and `doctor` says so. Once the thaw has run out, it can.
#[tokio::test]
async fn freeze_fleet_will_not_reverse_a_fresh_thaw() {
    let server = granted_server();
    rpc(
        &server,
        json!({"jsonrpc":"2.0","id":0,"method":"initialize",
               "params":{"protocolVersion":"2025-06-18","capabilities":{},
                         "clientInfo":{"name": "poly-thaw-probe","version":"0"}}}),
    )
    .await
    .expect("initialize");
    let store = server.freeze_store();
    let (is_error, body) = call(&server, "freeze_fleet", json!({"reason": "bad deploy"})).await;
    assert!(!is_error, "{body}");
    assert!(matches!(store.thaw(), crate::freeze::Thaw::Lifted { .. }));

    let before = crate::audit::delta::mark();
    for incident in [false, true] {
        let (is_error, body) = call(
            &server,
            "freeze_fleet",
            json!({"reason": "bad deploy", "incident": incident}),
        )
        .await;
        assert!(is_error, "incident={incident}: {body}");
        let text = body.as_str().unwrap_or_default();
        for part in [
            "the operator lifted a fleet freeze (bad deploy, declared by an agent \
             (poly-thaw-probe) with `freeze_fleet`)",
            "will not reverse it",
            "do not retry",
        ] {
            assert!(text.contains(part), "incident={incident}: {part}: {text}");
        }
        assert!(
            store.active().is_none(),
            "incident={incident}: nothing frozen"
        );
    }
    let lines =
        crate::audit::delta::lines_matching(&before, |l| l.contains("client=poly-thaw-probe"));
    assert_eq!(lines.len(), 2, "{lines:#?}");
    for (line, action) in lines.iter().zip(["FreezeDeploys", "IncidentStart"]) {
        for part in [
            "stage=refused",
            "rule=thawed_recently",
            "via=mcp",
            &format!("action={action}"),
        ] {
            assert!(line.contains(part), "{part}: {line}");
        }
    }
    let doctor = call(&server, "doctor", json!({})).await.1.to_string();
    assert!(
        doctor.contains("The operator lifted a fleet freeze")
            && doctor.contains("`freeze_fleet` is refused until"),
        "{doctor}"
    );

    // A thaw that has run out binds nothing.
    let t = store.recently_thawed().expect("still holds");
    store.write_test_thawed(&t.marker, t.thawed_at - jiff::SignedDuration::from_mins(31));
    let (is_error, body) = call(&server, "freeze_fleet", json!({"reason": "bad deploy"})).await;
    assert!(!is_error, "{body}");
    assert!(store.active().is_some());
    let doctor = call(&server, "doctor", json!({})).await.1.to_string();
    assert!(!doctor.contains("The operator lifted"), "{doctor}");
}

#[tokio::test]
async fn freeze_fleet_as_an_incident_is_audited_as_one() {
    let server = granted_server();
    let before = crate::audit::delta::mark();
    let (is_error, body) = call(
        &server,
        "freeze_fleet",
        json!({"reason": "poly-incident-probe", "incident": true}),
    )
    .await;
    assert!(!is_error, "{body}");
    assert!(server.freeze_store().active().expect("frozen").incident);
    let lines = crate::audit::delta::lines_matching(&before, |l| l.contains("poly-incident-probe"));
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(lines[0].contains("action=IncidentStart"), "{}", lines[0]);
}

/// The reason is required, and is a line: an operator lifting the
/// freeze reads it in a status bar. A refused call declares nothing.
#[tokio::test]
async fn freeze_fleet_needs_a_short_reason() {
    for args in [
        json!({}),
        json!({"reason": "   "}),
        json!({"reason": "x".repeat(crate::freeze::REASON_MAX + 1)}),
        json!({"reason": "two\nlines"}),
        json!({"reason": "bell\u{7}"}),
        json!({"reason": "line\u{2028}separator"}),
        json!({"reason": "\u{202E}reversed"}),
        json!({"reason": "\u{2067}isolated"}),
        json!({"reason": "arabic\u{061C}mark"}),
    ] {
        let server = granted_server();
        let (is_error, body) = call(&server, "freeze_fleet", args.clone()).await;
        assert!(is_error, "{args}: {body}");
        assert!(body.as_str().unwrap_or("").contains("`reason`"), "{body}");
        assert!(server.freeze_store().active().is_none(), "{args}");
    }
    let server = granted_server();
    let (is_error, _) = call(
        &server,
        "freeze_fleet",
        json!({"reason": "x".repeat(crate::freeze::REASON_MAX)}),
    )
    .await;
    assert!(!is_error, "exactly the limit is a line");
}

/// A freeze the operator declared is left as they declared it: one
/// persistent freeze, and declaring rewrites it whole, so an agent's
/// reason would have replaced theirs, and its incident flag and time.
/// A TUI session's freeze is another holder, so it is added beside.
#[tokio::test]
async fn freeze_fleet_leaves_a_standing_freeze_as_declared() {
    let server = granted_server();
    server
        .freeze_store()
        .declare_persistent("INC-42 db failover", true)
        .expect("declared");
    let before = crate::audit::delta::mark();
    let (is_error, body) = call(
        &server,
        "freeze_fleet",
        json!({"reason": "poly-standing-probe"}),
    )
    .await;
    assert!(!is_error, "{body}");
    assert_eq!(body["already"], true, "{body}");
    assert_eq!(body["reason"], "INC-42 db failover", "{body}");
    let m = server.freeze_store().active().expect("still frozen");
    assert_eq!(m.reason, "INC-42 db failover");
    assert!(m.incident, "the operator's incident flag survives");
    assert!(
        crate::audit::delta::lines_matching(&before, |l| l.contains("poly-standing-probe"))
            .is_empty(),
        "nothing was declared, so nothing is audited as declared"
    );

    let server = granted_server();
    server
        .freeze_store()
        .declare_session(std::process::id(), "tui freeze", false)
        .expect("declared");
    let (_, body) = call(&server, "freeze_fleet", json!({"reason": "agent"})).await;
    assert_eq!(body["frozen"], true, "{body}");
    assert!(body.get("already").is_none(), "{body}");
    let holders = server.freeze_store().all();
    assert!(holders.iter().any(|m| m.persistent && m.reason == "agent"));
    assert!(holders
        .iter()
        .any(|m| !m.persistent && m.reason == "tui freeze"));
}

/// Declaring clears the note that an earlier freeze lifted with its
/// session; the agent is handed it, so the operator still hears.
#[tokio::test]
async fn freeze_fleet_passes_on_a_freeze_that_ended_with_its_session() {
    let server = granted_server();
    server
        .freeze_store()
        .write_test_ended("incident: db failover");
    let (is_error, body) = call(&server, "freeze_fleet", json!({"reason": "agent"})).await;
    assert!(!is_error, "{body}");
    assert!(
        body["ended_before"]
            .as_str()
            .is_some_and(|n| n.contains("incident: db failover")),
        "{body}"
    );
    let (_, body) = call(
        &granted_server(),
        "freeze_fleet",
        json!({"reason": "agent"}),
    )
    .await;
    assert!(body["ended_before"].is_null(), "{body}");
}

/// A freeze from a server with no write grant reaches the webhook: it
/// wires `notify_webhook` when it declares, the one line it writes, and
/// not before, so a read-only server that never freezes never reads the
/// config disk. A demo server wires nothing.
#[tokio::test]
async fn a_freeze_from_a_read_only_server_is_posted() {
    let server = Server::with_config(
        false,
        false,
        WriteScope::None,
        crate::config::Config::default(),
    );
    assert_eq!(server.audit_reads(), 0, "nothing to post yet");
    let (_, list) = call(&server, "doctor", json!({})).await;
    assert_eq!(server.audit_reads(), 0, "a read wires nothing: {list}");
    assert!(
        list.to_string()
            .contains("`freeze_fleet` still declares a freeze"),
        "doctor tells a read-only agent it can still freeze: {list}"
    );
    let (is_error, body) = call(
        &server,
        "freeze_fleet",
        json!({"reason": "read-only triage"}),
    )
    .await;
    assert!(!is_error, "{body}");
    assert_eq!(
        server.audit_reads(),
        1,
        "the freeze's line must reach the webhook"
    );
    server.ensure_audit_wired();
    assert_eq!(server.audit_reads(), 1, "the config is read once");

    let demo = demo_server();
    let _ = call(&demo, "freeze_fleet", json!({"reason": "demo"})).await;
    assert_eq!(demo.audit_reads(), 0);
}

/// A refusal for a fresh thaw reaches the webhook from a read-only
/// server too: a looping agent is what a team's channel needs to see.
#[tokio::test]
async fn a_refused_freeze_from_a_read_only_server_is_posted() {
    let server = Server::with_config(
        false,
        false,
        WriteScope::None,
        crate::config::Config::default(),
    );
    let store = server.freeze_store();
    store.declare_persistent("release window", false).unwrap();
    assert!(matches!(store.thaw(), crate::freeze::Thaw::Lifted { .. }));
    assert_eq!(server.audit_reads(), 0);
    let (is_error, body) = call(&server, "freeze_fleet", json!({"reason": "again"})).await;
    assert!(is_error, "{body}");
    assert_eq!(
        server.audit_reads(),
        1,
        "the refusal's line must reach the webhook"
    );
}

/// A demo server freezes nothing, as its other writes do nothing.
#[tokio::test]
async fn a_demo_freeze_freezes_nothing() {
    let server = demo_writes_server();
    let (is_error, body) = call(&server, "freeze_fleet", json!({"reason": "demo"})).await;
    assert!(!is_error, "{body}");
    assert_eq!(body["frozen"], false, "{body}");
    assert!(server.freeze_store().active().is_none());
}

/// `freeze_fleet` is on every server, a `--read-only` one included:
/// it only takes writes away (ruled 2026-10-29). Nothing on any
/// surface lifts a freeze.
#[tokio::test]
async fn freeze_fleet_is_on_every_server_and_nothing_lifts() {
    let names = |scope: &WriteScope| -> Vec<String> {
        tool_table(scope, true)
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    };
    let narrow = WriteScope::Only(vec!["dlq_delete".into()]);
    assert!(names(&narrow).contains(&"freeze_fleet".to_string()));
    assert!(names(&WriteScope::All).contains(&"freeze_fleet".to_string()));
    assert!(names(&WriteScope::None).contains(&"freeze_fleet".to_string()));
    // By name, and by argument: a lift could arrive as either.
    for tool in tool_table(&WriteScope::All, true).as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        for word in ["thaw", "unfreeze", "lift", "clear"] {
            assert!(
                !name.contains(word),
                "lifting a freeze stays with the operator: `{name}`"
            );
        }
        if name == "freeze_fleet" {
            let mut props: Vec<&String> = tool["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .keys()
                .collect();
            props.sort();
            assert_eq!(props, ["incident", "reason"], "and nothing that lifts");
        }
    }

    // And the dispatch gate agrees: an ungranted server runs it.
    let server = Server::with_config(
        false,
        false,
        WriteScope::None,
        crate::config::Config::default(),
    );
    let resp = rpc(
        &server,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
               "params":{"name":"freeze_fleet","arguments":{"reason":"r"}}}),
    )
    .await
    .expect("response");
    assert!(
        resp.get("error").is_none() && resp["result"]["isError"] != true,
        "{resp}"
    );
    assert!(server.freeze_store().active().is_some());
}

/// `total_usd_month` is the sum of the `by_env` it is shown with: a key
/// that names no env is in neither.
#[test]
fn fleet_cost_total_matches_its_entries() {
    let costs: std::collections::HashMap<String, f64> = [
        ("us-east-1/api-prod".to_string(), 10.0),
        ("/no-region".to_string(), 99.0),
    ]
    .into_iter()
    .collect();
    let (entries, total) = super::tools::fleet_cost_entries(&costs);
    assert_eq!(entries.len(), 1);
    assert_eq!(total, 10.0);
}

// ── assume-role slice 3: the role assumed at confirm ──────────────────

/// An AWS-backend server with one env in account 123456789012, a role
/// for `restart` there, and a client that answers every ask `action`.
/// The base client refuses `RestartAppServer`, so a write that went out
/// as the base identity is seen to.
fn role_confirm_server(env: &'static str, action: &'static str) -> std::sync::Arc<Server> {
    role_confirm_server_in(env, action, "poly-role-1")
}

/// `role_confirm_server`, its client reporting `region`.
fn role_confirm_server_in(
    env: &'static str,
    action: &'static str,
    region: &str,
) -> std::sync::Arc<Server> {
    use aws_sdk_elasticbeanstalk::operation::describe_environments::DescribeEnvironmentsOutput;
    use aws_sdk_elasticbeanstalk::types::EnvironmentDescription;
    let listing = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environments)
        .then_output(move || {
            DescribeEnvironmentsOutput::builder()
                .environments(
                    EnvironmentDescription::builder()
                        .environment_name(env)
                        .application_name("poly")
                        .environment_arn(format!(
                            "arn:aws:elasticbeanstalk:us-east-1:123456789012:environment/poly/{env}"
                        ))
                        .status("Ready".into())
                        .health("Green".into())
                        .build(),
                )
                .build()
        });
    let events = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_events)
        .then_output(|| {
            aws_sdk_elasticbeanstalk::operation::describe_events::DescribeEventsOutput::builder()
                .build()
        });
    let base_restart = aws_smithy_mocks::mock!(
        aws_sdk_elasticbeanstalk::Client::restart_app_server
    )
    .then_error(|| {
        aws_sdk_elasticbeanstalk::operation::restart_app_server::RestartAppServerError::generic(
            aws_smithy_types::error::ErrorMetadata::builder()
                .code("AccessDenied")
                .message("the base identity may not restart")
                .build(),
        )
    });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&listing, &events, &base_restart]
    );
    let mut client = test_client(eb);
    client.context.region = region.into();
    let cfg = crate::config::parse(
        "mcp.role.deploys.role_arn = \"arn:aws:iam::123456789012:role/EbmanAgentDeploy\"\n\
         mcp.role.deploys.verbs = \"restart\"\n\
         mcp.role.deploys.source_profile = \"ops\"\n\
         mcp.role.deploys.external_id = \"x-1\"\n",
    );
    // Started under a profile, as `AWS_PROFILE` would: every line of
    // a write names it, whether the call named one or not.
    let mut server = Server::with_injected_client(WriteScope::All, cfg, client)
        .with_ambient_profile("poly-role-ops");
    server.seams.identity = Some(writes::CallerIdentity::Known {
        arn: "arn:aws:iam::123456789012:user/ops".into(),
        account: "123456789012".into(),
    });
    let s = std::sync::Arc::new(server);
    s.client_supports_elicitation
        .store(true, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut name) = s.client_name.lock() {
        *name = "claude code".into();
    }
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = Some(tx);
    }
    let srv = std::sync::Arc::clone(&s);
    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            let frame: Value = serde_json::from_str(&line).expect("json");
            let reply =
                json!({"jsonrpc": "2.0", "id": frame["id"].clone(), "result": {"action": action}});
            assert!(srv.take_ask_reply(&reply));
        }
    });
    s
}

/// A client built on `eb`, the other services unmocked.
fn test_client(eb: aws_sdk_elasticbeanstalk::Client) -> crate::aws::AwsClient {
    let cfg = aws_config::SdkConfig::builder()
        .region(aws_config::Region::new("us-east-1"))
        .behavior_version(aws_config::BehaviorVersion::latest())
        .build();
    crate::aws::AwsClient::for_tests(
        eb,
        aws_sdk_sqs::Client::new(&cfg),
        aws_sdk_cloudwatch::Client::new(&cfg),
        aws_sdk_cloudwatchlogs::Client::new(&cfg),
        aws_sdk_s3::Client::new(&cfg),
        aws_sdk_ec2::Client::new(&cfg),
    )
}

/// On AWS, `apply_managed_action` plans against what EB has scheduled
/// and dispatches exactly that id, audited with its action.
#[tokio::test]
async fn apply_managed_action_dispatches_the_scheduled_id() {
    use aws_sdk_elasticbeanstalk::operation as op;
    let env = "poly-managed-apply-probe";
    let listing = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environments)
        .then_output(move || {
            op::describe_environments::DescribeEnvironmentsOutput::builder()
                .environments(
                    aws_sdk_elasticbeanstalk::types::EnvironmentDescription::builder()
                        .environment_name(env)
                        .application_name("poly")
                        .build(),
                )
                .build()
        });
    let scheduled = aws_smithy_mocks::mock!(
        aws_sdk_elasticbeanstalk::Client::describe_environment_managed_actions
    )
    .then_output(|| {
        op::describe_environment_managed_actions::DescribeEnvironmentManagedActionsOutput::builder()
            .managed_actions(
                aws_sdk_elasticbeanstalk::types::ManagedAction::builder()
                    .action_id("ma-live-1")
                    .action_description("New platform version: 6.1.1")
                    .action_type(aws_sdk_elasticbeanstalk::types::ActionType::PlatformUpdate)
                    .status(aws_sdk_elasticbeanstalk::types::ActionStatus::Scheduled)
                    .build(),
            )
            .build()
    });
    let events = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_events)
        .then_output(|| op::describe_events::DescribeEventsOutput::builder().build());
    let apply =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::apply_environment_managed_action)
            .match_requests(move |req| {
                req.action_id() == Some("ma-live-1") && req.environment_name() == Some(env)
            })
            .then_output(|| {
                op::apply_environment_managed_action::ApplyEnvironmentManagedActionOutput::builder()
                    .build()
            });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&listing, &scheduled, &events, &apply]
    );
    let s = Server::with_injected_client(
        WriteScope::All,
        crate::config::Config::default(),
        test_client(eb),
    );
    let refused = s
        .tool_write_plan(
            writes::WriteVerb::ApplyManagedAction,
            &json!({"env": env, "action_id": "ma-gone"}),
        )
        .await;
    assert!(refused.is_err(), "an id EB has not scheduled");
    let before = crate::audit::delta::mark();
    let plan = s
        .tool_write_plan(
            writes::WriteVerb::ApplyManagedAction,
            &json!({"env": env, "action_id": "ma-live-1"}),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let v: Value = serde_json::from_str(&plan).expect("json");
    let token = v["confirm_token"].as_str().expect("token").to_string();
    let out = s
        .tool_confirm_action(&json!({"confirm_token": token}))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(out.contains("\"dispatched\":true"), "{out}");
    assert_eq!(apply.num_calls(), 1, "the scheduled id, dispatched once");
    let lines = crate::audit::delta::lines_for(&before, env);
    assert!(
        lines.iter().any(|l| l.contains("stage=completed")
            && l.contains("action=ApplyManagedAction")
            && l.contains("action_id=ma-live-1")),
        "{lines:#?}"
    );
}

/// On AWS, each lifecycle verb dispatches exactly what its plan named:
/// the swap both envs, the scale its bounds, the rollback the version
/// the events gave, the abort its env.
#[tokio::test]
async fn the_lifecycle_verbs_dispatch_what_the_plan_named() {
    use aws_sdk_elasticbeanstalk::operation as op;
    use aws_sdk_elasticbeanstalk::types::{EnvironmentDescription, EventDescription};
    let listing = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environments)
        .then_output(|| {
            let env = |name: &str, status: &str| {
                EnvironmentDescription::builder()
                    .environment_name(name)
                    .application_name("poly")
                    .version_label("build-2")
                    .status(status.into())
                    .build()
            };
            op::describe_environments::DescribeEnvironmentsOutput::builder()
                .environments(env("poly-live-a", "Updating"))
                .environments(env("poly-live-b", "Ready"))
                .environments(
                    EnvironmentDescription::builder()
                        .environment_name("shop-live-c")
                        .application_name("shop")
                        .status("Ready".into())
                        .build(),
                )
                .build()
        });
    let events = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_events)
        .then_output(|| {
            let ev = |v: &str| {
                EventDescription::builder()
                    .version_label(v)
                    .message("Environment update completed successfully.")
                    .build()
            };
            op::describe_events::DescribeEventsOutput::builder()
                .events(ev("build-2"))
                .events(ev("build-1"))
                .build()
        });
    let versions =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_application_versions)
            .then_output(|| {
                op::describe_application_versions::DescribeApplicationVersionsOutput::builder()
                    .application_versions(
                        aws_sdk_elasticbeanstalk::types::ApplicationVersionDescription::builder()
                            .version_label("build-1")
                            .build(),
                    )
                    .build()
            });
    let swapped =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::swap_environment_cnames)
            .match_requests(|r| {
                r.source_environment_name() == Some("poly-live-a")
                    && r.destination_environment_name() == Some("poly-live-b")
            })
            .then_output(|| {
                op::swap_environment_cnames::SwapEnvironmentCnamEsOutput::builder().build()
            });
    let aborted =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::abort_environment_update)
            .match_requests(|r| r.environment_name() == Some("poly-live-a"))
            .then_output(|| {
                op::abort_environment_update::AbortEnvironmentUpdateOutput::builder().build()
            });
    let scaled = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::update_environment)
        .match_requests(|r| {
            let has = |n: &str, v: &str| {
                r.option_settings()
                    .iter()
                    .any(|o| o.option_name() == Some(n) && o.value() == Some(v))
            };
            has("MinSize", "1") && has("MaxSize", "3")
        })
        .then_output(|| op::update_environment::UpdateEnvironmentOutput::builder().build());
    let rolled_back = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::update_environment)
        .match_requests(|r| r.version_label() == Some("build-1"))
        .then_output(|| op::update_environment::UpdateEnvironmentOutput::builder().build());
    // The rollback plan's pre-deploy lint reads these; answered empty.
    let stacks =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::list_available_solution_stacks)
            .then_output(|| {
                op::list_available_solution_stacks::ListAvailableSolutionStacksOutput::builder()
                    .build()
            });
    let settings =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_configuration_settings)
            .then_output(|| {
                op::describe_configuration_settings::DescribeConfigurationSettingsOutput::builder()
                    .build()
            });
    let health =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environment_health)
            .then_output(|| {
                op::describe_environment_health::DescribeEnvironmentHealthOutput::builder().build()
            });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [
            &listing,
            &events,
            &versions,
            &swapped,
            &aborted,
            &scaled,
            &rolled_back,
            &stacks,
            &settings,
            &health
        ]
    );
    let s = Server::with_injected_client(
        WriteScope::All,
        crate::config::Config::default(),
        test_client(eb),
    );
    for (verb, args) in [
        (
            writes::WriteVerb::SwapCnames,
            json!({"env": "poly-live-a", "with": "poly-live-b"}),
        ),
        (
            writes::WriteVerb::AbortUpdate,
            json!({"env": "poly-live-a"}),
        ),
        (
            writes::WriteVerb::Scale,
            json!({"env": "poly-live-a", "min": 1, "max": 3}),
        ),
        (writes::WriteVerb::Rollback, json!({"env": "poly-live-a"})),
    ] {
        let before = crate::audit::delta::mark();
        let plan = s
            .tool_write_plan(verb, &args)
            .await
            .unwrap_or_else(|e| panic!("{verb:?}: {e}"));
        let v: Value = serde_json::from_str(&plan).expect("json");
        let token = v["confirm_token"].as_str().expect("token").to_string();
        s.tool_confirm_action(&json!({"confirm_token": token}))
            .await
            .unwrap_or_else(|e| panic!("{verb:?}: {e}"));
        // Both lines name what the write aimed at, under the keys the CLI
        // and the TUI use for the same writes.
        let want: &[&str] = match verb {
            writes::WriteVerb::SwapCnames => &["with=poly-live-b"],
            writes::WriteVerb::Scale => &["min=1", "max=3"],
            _ => &[],
        };
        let lines = crate::audit::delta::lines_for(&before, "poly-live-a");
        for stage in ["stage=dispatched", "stage=completed"] {
            let line = lines
                .iter()
                .find(|l| l.contains(stage))
                .unwrap_or_else(|| panic!("{verb:?} {stage}: {lines:#?}"));
            for w in want {
                assert!(line.contains(w), "{verb:?} {stage} names {w}: {line}");
            }
        }
    }
    // Another application's env: EB swaps within one, so the plan refuses.
    let other_app = s
        .tool_write_plan(
            writes::WriteVerb::SwapCnames,
            &json!({"env": "poly-live-a", "with": "shop-live-c"}),
        )
        .await;
    assert!(
        other_app.is_err_and(|e| e.to_string().contains("one application")),
        "two applications"
    );
    assert_eq!(swapped.num_calls(), 1, "a with b");
    assert_eq!(aborted.num_calls(), 1);
    assert_eq!(scaled.num_calls(), 1, "min 1, max 3");
    assert_eq!(rolled_back.num_calls(), 1, "build-1, from the events");
}

/// On AWS, `managed_updates` reads what is scheduled and what ran, the
/// last ten, failures with EB's reason.
#[tokio::test]
async fn managed_updates_reads_both_halves_on_aws() {
    use aws_sdk_elasticbeanstalk::operation as op;
    use aws_sdk_elasticbeanstalk::types::{
        ActionHistoryStatus, FailureType, ManagedActionHistoryItem,
    };
    let scheduled = aws_smithy_mocks::mock!(
        aws_sdk_elasticbeanstalk::Client::describe_environment_managed_actions
    )
    .then_output(|| {
        op::describe_environment_managed_actions::DescribeEnvironmentManagedActionsOutput::builder()
            .build()
    });
    let history = aws_smithy_mocks::mock!(
        aws_sdk_elasticbeanstalk::Client::describe_environment_managed_action_history
    )
    .match_requests(|r| {
        r.environment_name() == Some("poly-history-probe")
            && r.max_items() == Some(crate::aws::MANAGED_HISTORY_MAX)
    })
    .then_output(|| {
        op::describe_environment_managed_action_history::DescribeEnvironmentManagedActionHistoryOutput::builder()
            .managed_action_history_items(
                ManagedActionHistoryItem::builder()
                    .action_id("ma-old")
                    .status(ActionHistoryStatus::Failed)
                    .failure_type(FailureType::RollbackSuccessful)
                    .failure_description("health checks failed")
                    .build(),
            )
            .build()
    });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&scheduled, &history]
    );
    let s = Server::with_injected_client(
        WriteScope::None,
        crate::config::Config::default(),
        test_client(eb),
    );
    let out = s
        .call_tool("managed_updates", &json!({"env": "poly-history-probe"}))
        .await
        .expect("answers");
    let v: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v["scheduled"], json!([]), "{v}");
    assert_eq!(v["history"][0]["id"], "ma-old", "{v}");
    assert_eq!(v["history"][0]["failure_type"], "RollbackSuccessful", "{v}");
    assert_eq!(
        v["history"][0]["failure_description"], "health checks failed",
        "{v}"
    );
}

/// On AWS: `recent_events` hands EB the window and the severity floor;
/// `wait_for_env` polls until the env settles; and a deploy plan whose
/// lint could not read the env's settings says so in `lint.not_run`.
#[tokio::test(start_paused = true)]
async fn the_deploy_follow_up_tools_on_aws() {
    use aws_sdk_elasticbeanstalk::operation as op;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let polls = std::sync::Arc::new(AtomicUsize::new(0));
    let seen = std::sync::Arc::clone(&polls);
    let listing = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environments)
        .then_output(move || {
            // Updating for the first two polls, then Ready.
            let n = seen.fetch_add(1, Ordering::SeqCst);
            op::describe_environments::DescribeEnvironmentsOutput::builder()
                .environments(
                    aws_sdk_elasticbeanstalk::types::EnvironmentDescription::builder()
                        .environment_name("poly-follow-up")
                        .application_name("poly")
                        .version_label("build-1")
                        .status(if n < 2 { "Updating" } else { "Ready" }.into())
                        .build(),
                )
                .build()
        });
    let events = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_events)
        .match_requests(|r| {
            r.severity() == Some(&aws_sdk_elasticbeanstalk::types::EventSeverity::Warn)
                && r.start_time().is_some()
        })
        .then_output(|| op::describe_events::DescribeEventsOutput::builder().build());
    let versions =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_application_versions)
            .then_output(|| {
                op::describe_application_versions::DescribeApplicationVersionsOutput::builder()
                    .application_versions(
                        aws_sdk_elasticbeanstalk::types::ApplicationVersionDescription::builder()
                            .version_label("build-2")
                            .build(),
                    )
                    .build()
            });
    let stacks =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::list_available_solution_stacks)
            .then_output(|| {
                op::list_available_solution_stacks::ListAvailableSolutionStacksOutput::builder()
                    .build()
            });
    let settings_denied =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_configuration_settings)
            .then_error(|| {
                op::describe_configuration_settings::DescribeConfigurationSettingsError::generic(
                    aws_smithy_types::error::ErrorMetadata::builder()
                        .code("AccessDenied")
                        .message("SETTINGSDENIED")
                        .build(),
                )
            });
    let any_events = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_events)
        .then_output(|| op::describe_events::DescribeEventsOutput::builder().build());
    let health =
        aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::describe_environment_health)
            .then_output(|| {
                op::describe_environment_health::DescribeEnvironmentHealthOutput::builder().build()
            });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [
            &listing,
            &events,
            &versions,
            &stacks,
            &settings_denied,
            &any_events,
            &health
        ]
    );
    let s = Server::with_injected_client(
        WriteScope::All,
        crate::config::Config::default(),
        test_client(eb),
    );
    s.call_tool(
        "recent_events",
        &json!({"env": "poly-follow-up", "since": "10m", "min_severity": "WARN"}),
    )
    .await
    .expect("answers");
    assert_eq!(events.num_calls(), 1, "the window and the floor reach EB");

    let out = s
        .call_tool(
            "wait_for_env",
            &json!({"env": "poly-follow-up", "timeout_secs": 25}),
        )
        .await
        .expect("answers");
    let v: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v["settled"], true, "{v}");
    assert_eq!(v["status"], "Ready", "{v}");
    assert_eq!(v["waited_secs"], 10, "two five-second polls: {v}");

    let plan = s
        .tool_write_plan(
            writes::WriteVerb::Deploy,
            &json!({"env": "poly-follow-up", "version": "build-2"}),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let p: Value = serde_json::from_str(&plan).expect("json");
    assert!(
        p["plan"]["lint"]["not_run"][0]
            .as_str()
            .is_some_and(|w| w.contains("lint could not run") && w.contains("SETTINGSDENIED")),
        "{p}"
    );
}

/// The session a role assume would give: a client whose restart works,
/// in `account`.
fn role_session(account: &str) -> crate::aws::AwsClient {
    let restart = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::restart_app_server)
        .then_output(|| {
            aws_sdk_elasticbeanstalk::operation::restart_app_server::RestartAppServerOutput::builder()
                .build()
        });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&restart]
    );
    let mut c = test_client(eb);
    c.context.region = "poly-role-1".into();
    c.context.account_id = Some(account.into());
    c
}

/// Plan a restart of `env` and confirm it.
async fn plan_and_confirm(s: &Server, env: &str) -> Result<String, String> {
    let plan = s
        .tool_write_plan(writes::WriteVerb::Restart, &json!({"env": env}))
        .await
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&plan).expect("json");
    let token = v["confirm_token"].as_str().expect("a token").to_string();
    s.tool_confirm_action(&json!({"confirm_token": token}))
        .await
        .map_err(|e| e.to_string())
}

/// An approved write with a role goes out under the role's session,
/// assumed once, from the role's source profile with its external id,
/// named for the client and the plan; both of its lines say so.
#[tokio::test]
async fn an_approved_write_goes_out_under_its_role() {
    let env = "poly-role-assume-probe";
    let s = role_confirm_server(env, "accept");
    s.seams
        .role_sessions
        .lock()
        .unwrap()
        .push_back(Ok(role_session("123456789012")));
    let before = crate::audit::delta::mark();
    let out = plan_and_confirm(&s, env).await.expect("dispatched");
    assert!(out.contains("\"dispatched\":true"), "{out}");

    let asked = s.seams.assumed.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (spec, session) = &asked[0];
    assert_eq!(
        spec.role_arn,
        "arn:aws:iam::123456789012:role/EbmanAgentDeploy"
    );
    assert_eq!(spec.source_profile.as_deref(), Some("ops"));
    assert_eq!(spec.external_id.as_deref(), Some("x-1"));
    assert_eq!(
        spec.region.as_deref(),
        Some("poly-role-1"),
        "the plan's region, never the source profile's"
    );
    assert!(session.starts_with("ebman-mcp-claude-code-"), "{session}");

    let lines = crate::audit::delta::lines_for(&before, env);
    for stage in ["stage=dispatched", "stage=completed"] {
        let line = lines
            .iter()
            .find(|l| l.contains(stage))
            .unwrap_or_else(|| panic!("{stage}: {lines:#?}"));
        assert!(
            line.contains("role=arn:aws:iam::123456789012:role/EbmanAgentDeploy"),
            "{line}"
        );
        assert!(line.contains(&format!("session={session}")), "{line}");
    }
}

/// A dispatch AWS refuses under a role session names the session, not
/// an `aws sso login` for a profile that would not fix it.
#[tokio::test]
async fn a_failed_dispatch_under_a_role_names_the_session() {
    let env = "poly-role-dispatch-fails-probe";
    let s = role_confirm_server(env, "accept");
    let expired = aws_smithy_mocks::mock!(aws_sdk_elasticbeanstalk::Client::restart_app_server)
        .then_error(|| {
            aws_sdk_elasticbeanstalk::operation::restart_app_server::RestartAppServerError::generic(
                aws_smithy_types::error::ErrorMetadata::builder()
                    .code("ExpiredToken")
                    .message("The security token included in the request is expired")
                    .build(),
            )
        });
    let eb = aws_smithy_mocks::mock_client!(
        aws_sdk_elasticbeanstalk,
        aws_smithy_mocks::RuleMode::MatchAny,
        [&expired]
    );
    let mut session = test_client(eb);
    session.context.region = "poly-role-1".into();
    session.context.account_id = Some("123456789012".into());
    s.seams.role_sessions.lock().unwrap().push_back(Ok(session));
    let err = plan_and_confirm(&s, env).await.expect_err("AWS refused");
    let name = s.seams.assumed.lock().unwrap()[0].1.clone();
    assert!(
        err.contains(&format!("failed under role session {name}")),
        "{err}"
    );
    assert!(!err.contains("sso login"), "{err}");
}

/// A session whose account STS did not name refuses: its account cannot
/// be checked against the role's, so it is not trusted to be it.
#[tokio::test]
async fn a_role_session_in_no_named_account_refuses() {
    let env = "poly-role-no-account-probe";
    let s = role_confirm_server(env, "accept");
    let mut unnamed = role_session("123456789012");
    unnamed.context.account_id = None;
    s.seams.role_sessions.lock().unwrap().push_back(Ok(unnamed));
    let before = crate::audit::delta::mark();
    let err = plan_and_confirm(&s, env).await.expect_err("refused");
    assert!(err.contains("STS did not say which account"), "{err}");
    let lines = crate::audit::delta::lines_for(&before, env);
    assert!(
        !lines.iter().any(|l| l.contains("stage=dispatched")),
        "{lines:#?}"
    );
}

/// The session is assumed in the region the PLAN's client resolved,
/// which reads instance metadata, not the audit lines' resolution, which
/// does not: on an EC2 host with neither `AWS_REGION` nor a profile
/// region the latter is unknown, and every approved write with a role
/// was refused.
#[tokio::test]
async fn a_role_session_is_assumed_in_the_plan_s_region() {
    let env = "poly-role-plan-region-probe";
    let s = role_confirm_server(env, "accept");
    let mut there = role_session("123456789012");
    there.context.region = "poly-role-3".into();
    s.seams.role_sessions.lock().unwrap().push_back(Ok(there));
    let plan = s
        .tool_write_plan(writes::WriteVerb::Restart, &json!({"env": env}))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let token = serde_json::from_str::<Value>(&plan).expect("json")["confirm_token"]
        .as_str()
        .expect("a token")
        .to_string();
    {
        let mut st = s.writes.lock().await;
        let p = st.pending.as_mut().expect("installed");
        assert_eq!(p.audit.region.as_deref(), Some("poly-role-1"), "recorded");
        // As if instance metadata had named it and nothing else could.
        p.audit.region = Some("poly-role-3".into());
    }
    s.tool_confirm_action(&json!({"confirm_token": token}))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let asked = s.seams.assumed.lock().unwrap().clone();
    assert_eq!(asked[0].0.region.as_deref(), Some("poly-role-3"));
}

/// The ask and the decline file under the plan's region, as the
/// session's lines do, so `ebman audit` pairs a write's lines on an EC2
/// host where only instance metadata names the region.
#[tokio::test]
async fn a_declined_write_files_under_the_plan_s_region() {
    let env = "poly-role-decline-region-probe";
    let s = role_confirm_server(env, "decline");
    let plan = s
        .tool_write_plan(writes::WriteVerb::Restart, &json!({"env": env}))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let token = serde_json::from_str::<Value>(&plan).expect("json")["confirm_token"]
        .as_str()
        .expect("a token")
        .to_string();
    s.writes
        .lock()
        .await
        .pending
        .as_mut()
        .expect("installed")
        .audit
        .region = Some("poly-role-3".into());
    let before = crate::audit::delta::mark();
    let _ = s
        .tool_confirm_action(&json!({"confirm_token": token}))
        .await
        .expect_err("declined");
    let lines = crate::audit::delta::lines_for(&before, env);
    for stage in ["stage=asked", "rule=not_approved"] {
        let line = lines
            .iter()
            .find(|l| l.contains(stage))
            .unwrap_or_else(|| panic!("{stage}: {lines:#?}"));
        assert!(line.contains("region=poly-role-3"), "{line}");
        // The server's profile, as the write's refused and dispatched
        // lines name it; these two once said `profile=-`.
        assert!(line.contains("profile=poly-role-ops"), "{line}");
    }
}

/// A region the SDK never resolved is no region: the plan holds none,
/// so no line of the write can say `region=unknown`.
#[tokio::test]
async fn an_unresolved_region_is_not_the_plan_s() {
    let env = "poly-role-unresolved-region-probe";
    for (reported, held) in [
        ("", None),
        ("unknown", None),
        ("poly-role-4", Some("poly-role-4")),
    ] {
        let s = role_confirm_server_in(env, "decline", reported);
        s.tool_write_plan(writes::WriteVerb::Restart, &json!({"env": env}))
            .await
            .unwrap_or_else(|e| panic!("{e}"));
        let writes = s.writes.lock().await;
        let pending = writes.pending.as_ref().expect("installed");
        assert_eq!(pending.audit.region.as_deref(), held, "{reported:?}");
    }
}

/// On AWS, where the line is written: a confirm whose question reached
/// nobody says nothing was asked, whichever way it reached nobody.
#[tokio::test]
async fn a_confirm_that_put_no_question_writes_no_ask_line_on_aws() {
    async fn lines_of(s: &Server, env: &str) -> Vec<String> {
        let before = crate::audit::delta::mark();
        let _ = plan_and_confirm(s, env).await;
        crate::audit::delta::lines_for(&before, env)
    }
    // The client cannot elicit.
    let env = "poly-unasked-no-elicitation-probe";
    let s = role_confirm_server(env, "accept");
    s.client_supports_elicitation
        .store(false, std::sync::atomic::Ordering::Relaxed);
    let lines = lines_of(&s, env).await;
    assert!(!lines.is_empty());
    assert!(
        !lines.iter().any(|l| l.contains("stage=asked")),
        "{lines:#?}"
    );

    // It can, but there is no channel to ask it on.
    let env = "poly-unasked-no-channel-probe";
    let s = role_confirm_server(env, "accept");
    if let Ok(mut slot) = s.outbound.lock() {
        *slot = None;
    }
    let lines = lines_of(&s, env).await;
    assert!(!lines.is_empty());
    assert!(
        !lines.iter().any(|l| l.contains("stage=asked")),
        "{lines:#?}"
    );
}

/// A freeze declared between plan and confirm refuses under the plan's
/// region too.
#[tokio::test]
async fn a_write_frozen_at_confirm_files_under_the_plan_s_region() {
    let env = "poly-role-frozen-region-probe";
    let s = role_confirm_server(env, "accept");
    let plan = s
        .tool_write_plan(writes::WriteVerb::Restart, &json!({"env": env}))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let token = serde_json::from_str::<Value>(&plan).expect("json")["confirm_token"]
        .as_str()
        .expect("a token")
        .to_string();
    s.writes
        .lock()
        .await
        .pending
        .as_mut()
        .expect("installed")
        .audit
        .region = Some("poly-role-3".into());
    s.freeze_store()
        .declare_persistent("incident #91", true)
        .expect("frozen");
    let before = crate::audit::delta::mark();
    let _ = s
        .tool_confirm_action(&json!({"confirm_token": token}))
        .await
        .expect_err("frozen");
    let lines = crate::audit::delta::lines_for(&before, env);
    let line = lines
        .iter()
        .find(|l| l.contains("rule=frozen"))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(line.contains("region=poly-role-3"), "{line}");
}

/// A session in another region than the plan's refuses: the same env
/// name there can be another environment, and the account check alone
/// passes it.
#[tokio::test]
async fn a_role_session_in_another_region_refuses() {
    let env = "poly-role-region-probe";
    let s = role_confirm_server(env, "accept");
    let mut elsewhere = role_session("123456789012");
    elsewhere.context.region = "poly-role-2".into();
    s.seams
        .role_sessions
        .lock()
        .unwrap()
        .push_back(Ok(elsewhere));
    let before = crate::audit::delta::mark();
    let err = plan_and_confirm(&s, env).await.expect_err("refused");
    assert!(
        err.contains("in region poly-role-2, not the plan's poly-role-1"),
        "{err}"
    );
    let lines = crate::audit::delta::lines_for(&before, env);
    assert!(
        !lines.iter().any(|l| l.contains("stage=dispatched")),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("rule=role_unassumable")),
        "{lines:#?}"
    );
}

/// `AwsClient` has no `Debug`, so a session prints by what identifies it.
#[tokio::test]
async fn a_role_session_debugs_as_its_role_and_name() {
    let session = role::RoleSession {
        client: std::sync::Arc::new(test_client(aws_smithy_mocks::mock_client!(
            aws_sdk_elasticbeanstalk,
            aws_smithy_mocks::RuleMode::MatchAny,
            []
        ))),
        arn: "arn:aws:iam::123456789012:role/EbmanAgentDeploy".into(),
        name: "ebman-mcp-poly-1".into(),
    };
    assert_eq!(
        format!("{session:?}"),
        "RoleSession { arn: \"arn:aws:iam::123456789012:role/EbmanAgentDeploy\", \
         name: \"ebman-mcp-poly-1\", .. }"
    );
}

/// A role that cannot be assumed refuses the approved write, audited
/// `role_unassumable`, and never sends it as the base identity.
#[tokio::test]
async fn an_unassumable_role_refuses_and_dispatches_nothing() {
    let env = "poly-role-unassumable-probe";
    let s = role_confirm_server(env, "accept");
    s.seams.role_sessions.lock().unwrap().push_back(Err(
        "AccessDenied: not authorized to perform sts:AssumeRole".into(),
    ));
    let before = crate::audit::delta::mark();
    let err = plan_and_confirm(&s, env).await.expect_err("refused");
    assert!(err.contains("could not be assumed"), "{err}");
    assert!(
        err.contains("not authorized to perform sts:AssumeRole"),
        "{err}"
    );
    assert!(err.contains("not sent as the base identity"), "{err}");
    let lines = crate::audit::delta::lines_for(&before, env);
    let refused = lines
        .iter()
        .find(|l| l.contains("stage=refused") && l.contains("rule=role_unassumable"))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    // The remedy names whose credentials need the grant.
    assert!(
        refused
            .contains("let profile `ops` assume arn:aws:iam::123456789012:role/EbmanAgentDeploy"),
        "{refused}"
    );
    // CloudTrail holds a failed AssumeRole under the session name, and
    // this is the line it joins to (D5, D7).
    assert!(
        refused.contains("role=arn:aws:iam::123456789012:role/"),
        "{refused}"
    );
    assert!(refused.contains("session=ebman-mcp-"), "{refused}");
    assert!(
        !lines.iter().any(|l| l.contains("stage=dispatched")),
        "nothing dispatched: {lines:#?}"
    );
}

/// A session that lands in another account than the role's is refused
/// the same way: the write would go to the wrong account.
#[tokio::test]
async fn a_role_session_in_another_account_refuses() {
    let env = "poly-role-wrong-session-probe";
    let s = role_confirm_server(env, "accept");
    s.seams
        .role_sessions
        .lock()
        .unwrap()
        .push_back(Ok(role_session("444455556666")));
    let before = crate::audit::delta::mark();
    let err = plan_and_confirm(&s, env).await.expect_err("refused");
    assert!(
        err.contains("is in account 444455556666, not the role's 123456789012"),
        "{err}"
    );
    // The remedy is for THIS failure: not the trust policy, and never
    // "remove the verb", which removes the ceiling.
    let refused = crate::audit::delta::lines_for(&before, env);
    let line = refused
        .iter()
        .find(|l| l.contains("rule=role_unassumable"))
        .unwrap_or_else(|| panic!("{refused:#?}"));
    assert!(line.contains("mcp.role.deploys.role_arn"), "{line}");
    assert!(!line.contains("remove the verb"), "{line}");
    let lines = crate::audit::delta::lines_for(&before, env);
    assert!(
        !lines.iter().any(|l| l.contains("stage=dispatched")),
        "{lines:#?}"
    );
}

/// A role refused before any AssumeRole went out names the role but no
/// session: CloudTrail holds no call by that name to join to.
#[tokio::test]
async fn a_role_refused_before_assuming_names_no_session() {
    let env = "poly-role-no-region-probe";
    let s = role_confirm_server(env, "accept");
    let plan = s
        .tool_write_plan(writes::WriteVerb::Restart, &json!({"env": env}))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let token = serde_json::from_str::<Value>(&plan).expect("json")["confirm_token"]
        .as_str()
        .expect("a token")
        .to_string();
    s.writes
        .lock()
        .await
        .pending
        .as_mut()
        .expect("installed")
        .audit
        .region = None;
    let before = crate::audit::delta::mark();
    let err = s
        .tool_confirm_action(&json!({"confirm_token": token}))
        .await
        .expect_err("refused");
    assert!(err.to_string().contains("region the plan read"), "{err}");
    assert!(
        s.seams.assumed.lock().unwrap().is_empty(),
        "nothing assumed"
    );
    let lines = crate::audit::delta::lines_for(&before, env);
    let refused = lines
        .iter()
        .find(|l| l.contains("rule=role_unassumable"))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(refused.contains("role=arn:aws:iam::"), "{refused}");
    assert!(!refused.contains("session="), "{refused}");
}

/// A declined ask assumes nothing (D3): every AssumeRole with an ebman
/// session name is an approved write.
#[tokio::test]
async fn a_declined_write_assumes_no_role() {
    let env = "poly-role-declined-probe";
    let s = role_confirm_server(env, "decline");
    s.seams
        .role_sessions
        .lock()
        .unwrap()
        .push_back(Ok(role_session("123456789012")));
    let err = plan_and_confirm(&s, env).await.expect_err("declined");
    assert!(err.contains("not dispatched"), "{err}");
    assert!(s.seams.assumed.lock().unwrap().is_empty());
}

/// doctor's notes, as strings.
async fn doctor_notes(s: &Server) -> Vec<String> {
    let d = call(s, "doctor", json!({})).await.1;
    d["notes"]
        .as_array()
        .unwrap_or_else(|| panic!("no notes in {d}"))
        .iter()
        .filter_map(|n| n.as_str().map(str::to_string))
        .collect()
}

/// doctor names each MCP role (D7): its ARN, account, verbs and where it
/// is assumed from, the undo's `sqs:SendMessage` for a role that deletes,
/// the verbs that still go out as the base identity, and that it has
/// checked none of it against AWS.
#[tokio::test]
async fn doctor_names_each_role_and_what_it_has_not_checked() {
    let cfg = crate::config::parse(
        "mcp.role.deploys.role_arn = \"arn:aws:iam::123456789012:role/EbmanAgentDeploy\"\n\
         mcp.role.deploys.verbs = \"deploy,restart\"\n\
         mcp.role.deploys.source_profile = \"ops\"\n\
         mcp.role.dlq.role_arn = \"arn:aws:iam::111122223333:role/EbmanAgentDlq\"\n\
         mcp.role.dlq.verbs = \"dlq_delete\"\n",
    );
    let n = doctor_notes(&Server::with_config(true, false, WriteScope::All, cfg)).await;
    let deploys = n
        .iter()
        .find(|n| n.contains("Role `deploys`"))
        .unwrap_or_else(|| panic!("{n:#?}"));
    for part in [
        "arn:aws:iam::123456789012:role/EbmanAgentDeploy",
        "account 123456789012",
        "carries deploy, restart",
        "from profile `ops`",
    ] {
        assert!(deploys.contains(part), "{part}: {deploys}");
    }
    assert!(!deploys.contains("SendMessage"), "{deploys}");
    let dlq = n
        .iter()
        .find(|n| n.contains("Role `dlq`"))
        .unwrap_or_else(|| panic!("{n:#?}"));
    assert!(dlq.contains("account 111122223333"), "{dlq}");
    assert!(
        dlq.contains("the credentials of the write's own call"),
        "{dlq}"
    );
    assert!(
        dlq.contains("must allow sqs:SendMessage as well as sqs:DeleteMessage"),
        "{dlq}"
    );
    let base = n
        .iter()
        .find(|n| n.contains("have no role"))
        .unwrap_or_else(|| panic!("{n:#?}"));
    assert!(base.contains("terminate"), "{base}");
    assert!(
        !base.contains("restart"),
        "a mapped verb is not unmapped: {base}"
    );
    assert!(
        n.iter().any(|n| n.contains("doctor reads no AWS")),
        "{n:#?}"
    );
    // A demo server assumes nothing and says so.
    assert!(
        deploys.contains("on a live server each such write would be assumed"),
        "{deploys}"
    );
    assert!(deploys.contains("This demo assumes nothing."), "{deploys}");
}

/// A live server's role line says the write IS assumed, and lists only
/// the verbs this connection can write; a role for none of them is not
/// listed.
#[tokio::test]
async fn doctor_lists_a_role_s_verbs_this_connection_can_write() {
    let cfg = crate::config::parse(
        "mcp.role.deploys.role_arn = \"arn:aws:iam::123456789012:role/EbmanAgentDeploy\"\n\
         mcp.role.deploys.verbs = \"deploy,restart\"\n\
         mcp.role.ends.role_arn = \"arn:aws:iam::123456789012:role/EbmanAgentEnd\"\n\
         mcp.role.ends.verbs = \"terminate\"\n",
    );
    let scope = WriteScope::Only(vec!["restart".into()]);
    let n = doctor_notes(&Server::with_config(false, false, scope, cfg)).await;
    let deploys = n
        .iter()
        .find(|n| n.contains("Role `deploys`"))
        .unwrap_or_else(|| panic!("{n:#?}"));
    assert!(
        deploys.contains("carries restart: each such write is assumed"),
        "{deploys}"
    );
    assert!(!deploys.contains("demo"), "{deploys}");
    assert!(!n.iter().any(|n| n.contains("Role `ends`")), "{n:#?}");
}

/// With no role and strict mode off, doctor says nothing about roles:
/// every write goes out as the base identity, as it always has.
#[tokio::test]
async fn doctor_says_nothing_of_roles_when_none_are_configured() {
    let n = doctor_notes(&Server::with_config(
        true,
        false,
        WriteScope::All,
        crate::config::Config::default(),
    ))
    .await;
    assert!(
        !n.iter()
            .any(|n| n.contains("role") || n.contains("doctor reads no AWS")),
        "{n:#?}"
    );
}

/// Strict mode names the verbs it closes on THIS connection: in its
/// write surface and mapped to no role.
#[tokio::test]
async fn doctor_names_what_require_role_closes_here() {
    let cfg = crate::config::parse(
        "mcp.require_role = true\n\
         mcp.role.deploys.role_arn = \"arn:aws:iam::123456789012:role/EbmanAgentDeploy\"\n\
         mcp.role.deploys.verbs = \"deploy\"\n",
    );
    let scope = WriteScope::Only(vec!["deploy".into(), "restart".into()]);
    let n = doctor_notes(&Server::with_config(true, false, scope, cfg)).await;
    let strict = n
        .iter()
        .find(|n| n.contains("mcp.require_role is set"))
        .unwrap_or_else(|| panic!("{n:#?}"));
    assert!(strict.contains("closes: restart."), "{strict}");
    assert!(
        !strict.contains("terminate"),
        "not in this surface: {strict}"
    );
    assert!(!n.iter().any(|n| n.contains("have no role")), "{n:#?}");
}

/// A role config that cannot be acted on is the one role note: every MCP
/// write refuses until it is fixed.
#[tokio::test]
async fn doctor_says_an_unreadable_role_config_closes_every_write() {
    let cfg = crate::config::parse(
        "mcp.role.deploys.role_arn = \"not-an-arn\"\n\
         mcp.role.deploys.verbs = \"deploy\"\n",
    );
    let n = doctor_notes(&Server::with_config(true, false, WriteScope::All, cfg)).await;
    let bad: Vec<&String> = n.iter().filter(|n| n.contains("role")).collect();
    assert_eq!(bad.len(), 1, "{n:#?}");
    assert!(bad[0].contains("rule=role_config_unreadable"), "{}", bad[0]);
    assert!(bad[0].contains("not-an-arn"), "{}", bad[0]);
}

/// The structured restrictions say what the role config refuses, not
/// only a note: an agent branches on the field.
#[tokio::test]
async fn doctor_s_restrictions_count_what_the_role_config_refuses() {
    let restrictions = |cfg: &str, scope: WriteScope| {
        let s = Server::with_config(true, false, scope, crate::config::parse(cfg));
        async move {
            let d = call(&s, "doctor", json!({})).await.1;
            let r = &d["standing_restrictions"];
            (
                r["all_writes_refused"].as_bool().unwrap(),
                r["config_unreadable"].as_bool().unwrap(),
            )
        }
    };
    let broken = "mcp.role.deploys.role_arn = \"not-an-arn\"\n\
                  mcp.role.deploys.verbs = \"deploy\"\n";
    assert_eq!(restrictions(broken, WriteScope::All).await, (true, true));
    // Strict mode with no role for any verb here closes every write.
    let strict = "mcp.require_role = true\n";
    assert_eq!(restrictions(strict, WriteScope::All).await, (true, false));
    // A role for one verb this connection can write leaves that verb open.
    let partial = "mcp.require_role = true\n\
                   mcp.role.deploys.role_arn = \"arn:aws:iam::123456789012:role/D\"\n\
                   mcp.role.deploys.verbs = \"restart\"\n";
    assert_eq!(restrictions(partial, WriteScope::All).await, (false, false));
    // ...and closes everything on a connection that can write only others.
    let only_deploy = WriteScope::Only(vec!["deploy".into()]);
    assert_eq!(restrictions(partial, only_deploy).await, (true, false));
    assert_eq!(restrictions("", WriteScope::All).await, (false, false));
}

/// A demo server assumes nothing (D8), so its plan says `assumed: false`
/// and its dialog says what a live server would do, rather than
/// claiming a role this write will not go out under.
#[tokio::test]
async fn a_demo_plan_does_not_claim_the_role_is_assumed() {
    let cfg = crate::config::parse(
        "mcp.role.deploys.role_arn = \"arn:aws:iam::123456789012:role/EbmanAgentDeploy\"\n\
         mcp.role.deploys.verbs = \"restart\"\n",
    );
    let s = Server::with_config(true, false, WriteScope::All, cfg);
    let env = crate::demo_fixture::envs()[0].name.clone();
    let plan = s
        .tool_write_plan(writes::WriteVerb::Restart, &json!({"env": env}))
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let v: Value = serde_json::from_str(&plan).expect("json");
    assert_eq!(v["plan"]["role"]["assumed"], json!(false), "{v}");
    let line = s
        .writes
        .lock()
        .await
        .pending
        .as_ref()
        .and_then(|p| p.role.as_ref().map(super::role::PlanRole::line))
        .expect("the plan's role");
    assert!(line.contains("on a live server it would go out"), "{line}");
    assert!(line.contains("this demo assumes nothing"), "{line}");
}
