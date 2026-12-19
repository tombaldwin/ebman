//! Miscellaneous commands — `:custom-platforms`, `:versions`,
//! `:delete-version`, `:pending`, `:resources`, `:custom-platform-delete`,
//! `:metric`. Pulled out as the final slice of the `execute_command`
//! split: cohesive enough as "read overlays + custom-metric admin" and
//! all that's left after the alarm / config / write / option / nav /
//! settings / view / overlay clusters were lifted.
//!
//! Tenth (and final) slice of the `execute_command` split. Same
//! parent-module visibility pattern as the other `cmd_*` sub-modules.

use std::time::Instant;

use super::{
    flatten_err, humanize_short_age, parse_metric_extra_args, App, AppMsg, DetailTab, Overlay,
};

/// Pure: render the `:lint` overlay body. Empty issue list yields
/// a "clean" stub so the operator gets explicit positive feedback
/// rather than wondering whether the rules ran at all. Each issue
/// renders as a four-line block: severity+id+title header,
/// indented detail, optional suggestion, blank separator.
pub(crate) fn render_lint_overlay(
    env_name: &str,
    issues: &[crate::lint::Issue],
    coverage_warnings: &[crate::lint::inputs::CoverageGap],
) -> String {
    use crate::lint::Severity;
    // Checks that could not run, listed — never folded into a ✓. A
    // clean pane over a check whose input fetch failed is the defect
    // the shared assembly exists to stop.
    let not_run = if coverage_warnings.is_empty() {
        String::new()
    } else {
        let mut s = format!(
            "\n{} check{} could NOT run — not a clean result:\n",
            coverage_warnings.len(),
            if coverage_warnings.len() == 1 {
                ""
            } else {
                "s"
            },
        );
        for w in coverage_warnings {
            s.push_str(&format!("  ? {w}\n"));
        }
        s
    };
    if issues.is_empty() {
        if coverage_warnings.is_empty() {
            return format!(
                "lint — {env_name}\n\n\
                 ✓ No issues found against the v1 rule set.\n\n\
                 esc / q to close"
            );
        }
        return format!(
            "lint — {env_name}\n\nNo issues found by the checks that ran.\n{not_run}\n\
             esc / q to close"
        );
    }
    let mut out = format!("lint — {env_name}\n\n");
    out.push_str(&format!(
        "{} issue{} found (severity desc, rule_id asc):\n\n",
        issues.len(),
        if issues.len() == 1 { "" } else { "s" }
    ));
    for issue in issues {
        let sev_glyph = match issue.severity {
            Severity::Error => "✗",
            Severity::Warn => "⚠",
            Severity::Info => "·",
        };
        out.push_str(&format!(
            "{sev_glyph} [{}] {}\n",
            issue.rule_id, issue.title
        ));
        for line in issue.detail.lines() {
            out.push_str(&format!("    {line}\n"));
        }
        if let Some(suggestion) = &issue.suggestion {
            out.push_str(&format!("    → {suggestion}\n"));
        }
        out.push('\n');
    }
    out.push_str(&not_run);
    out.push_str("esc / q to close");
    out
}

impl App {
    pub(crate) fn cmd_custom_platforms(&mut self) {
        let aws = self.aws.clone();
        let tx = self.msg_tx.clone();
        let gen = self.generation;
        self.status_message = Some("fetching custom platforms…".into());
        tokio::spawn(async move {
            let result = aws
                .list_custom_platforms()
                .await
                .map_err(|e| flatten_err("list_custom_platforms", e));
            let body = match result {
                Ok(platforms) if platforms.is_empty() => "Custom platforms: none\n\n\
                     This account hasn't built any custom EB platforms.\n\
                     `eb platform create` is the usual CLI entry.\n\nesc / q to close"
                    .to_string(),
                Ok(platforms) => {
                    let lines: Vec<String> = platforms
                        .iter()
                        .map(|p| {
                            format!(
                                "  ▸ {} v{}\n      branch: {}\n      status: {} / lifecycle: {}\n      {}",
                                if p.branch.is_empty() { "(unnamed)" } else { &p.branch },
                                p.version,
                                p.branch,
                                p.status,
                                p.lifecycle,
                                p.arn
                            )
                        })
                        .collect();
                    format!(
                        "Custom platforms ({})\n\
                         ─────────────────────\n\n\
                         {}\n\nesc / q to close",
                        platforms.len(),
                        lines.join("\n\n")
                    )
                }
                Err(e) => format!("custom platforms: {e}\n\nesc / q to close"),
            };
            let _ = tx.send(AppMsg::TextOverlay {
                gen,
                title: "custom platforms".into(),
                body,
            });
        });
    }

    pub(crate) fn cmd_versions(&mut self) {
        let Some(env) = self.pointed_env() else {
            self.error_message =
                Some("no env selected — press 1-9, click a row, or type ' to jump by name".into());
            return;
        };
        let app_name = env.application.clone();
        // Capture the env's current label at dispatch time so the
        // resulting overlay can mark "this is what's deployed".
        let deployed_label = if env.version_label.is_empty() {
            None
        } else {
            Some(env.version_label.clone())
        };
        let client = self.client_for(&env);
        let tx = self.msg_tx.clone();
        let gen = self.generation;
        self.status_message = Some(format!("fetching application versions for {app_name}…"));
        tokio::spawn(async move {
            let result = match client.resolve().await {
                Ok(aws) => aws
                    .list_application_versions(&app_name)
                    .await
                    .map_err(|e| flatten_err("list_application_versions", e)),
                Err(e) => Err(flatten_err("cached_client", e)),
            };
            let _ = tx.send(AppMsg::AppVersions {
                gen,
                application: app_name,
                deployed_label,
                result,
            });
        });
    }

    pub(crate) fn cmd_delete_version(&mut self, rest: &[&str]) {
        match rest.first().copied() {
            None => {
                self.error_message = Some(
                    "usage: :delete-version <label> [--force]  (selected env's app; --force also removes the S3 source bundle)".into(),
                );
            }
            Some(label) => {
                let force = rest.iter().skip(1).any(|s| *s == "--force" || *s == "-f");
                self.spawn_delete_app_version(label.to_string(), force);
            }
        }
    }

    /// `:abort-rollback [ENV]` — explicit disarm. No arg drains
    /// every armed watchdog in the current context; with an env
    /// name, just that one. Audit-logged so a post-mortem can pin
    /// down "operator aborted the rollback at HH:MM" even if the
    /// auto-rollback never fired.
    ///
    /// The fire-and-forget tokio task that backs each watchdog
    /// survives the abort — no JoinHandle for cancellation — but
    /// `apply_refresh`'s decision pass will find the slot empty and
    /// no-op when the deadline message lands. So aborts are
    /// genuinely synchronous from the operator's perspective.
    ///
    /// Not gated by `deny_write`: aborting a rollback is a
    /// "clean up state I previously armed" action, not a write to
    /// AWS. Per-env safety pins added mid-window must not block the
    /// operator from clearing the watchdog they themselves armed.
    pub(crate) fn cmd_abort_rollback(&mut self, rest: &[&str]) {
        match rest.first().copied() {
            Some(env_name) => {
                // Every region's watchdog for the name: aborting is
                // clearing state the operator armed, never a write, so
                // the broad reading is the safe one.
                let keys: Vec<crate::app::EnvKey> = self
                    .armed_watchdogs
                    .keys()
                    .filter(|k| k.name == env_name)
                    .cloned()
                    .collect();
                if !keys.is_empty() {
                    for key in &keys {
                        self.armed_watchdogs.remove(key);
                        crate::audit::append_action_dispatched(
                            self.context.account_id.as_deref(),
                            self.context.profile.as_deref(),
                            &key.region,
                            "AbortRollback",
                            env_name,
                            &[],
                        );
                    }
                    self.pin_status(format!("aborted auto-rollback for {env_name}"));
                } else {
                    self.error_message = Some(format!(
                        "no auto-rollback armed for '{env_name}' — try :rollbacks-armed"
                    ));
                }
            }
            None => {
                if self.armed_watchdogs.is_empty() {
                    self.pin_status("no auto-rollbacks armed to abort");
                    return;
                }
                let keys: Vec<crate::app::EnvKey> = self.armed_watchdogs.keys().cloned().collect();
                let names: Vec<String> = keys.iter().map(|k| k.name.clone()).collect();
                let n = keys.len();
                for key in &keys {
                    crate::audit::append_action_dispatched(
                        self.context.account_id.as_deref(),
                        self.context.profile.as_deref(),
                        &key.region,
                        "AbortRollback",
                        &key.name,
                        &[("reason", "batch")],
                    );
                }
                self.armed_watchdogs.clear();
                self.pin_status(format!(
                    "aborted {n} auto-rollback{}: {}",
                    if n == 1 { "" } else { "s" },
                    names.join(", ")
                ));
            }
        }
    }

    /// `:rollbacks-armed` (alias `:rb-armed`) — dump the table of
    /// currently-armed `--auto-rollback` watchdogs. Each row shows
    /// env / target_label / armed_at age / remaining-until-deadline.
    /// Updates every refresh tick because the overlay re-renders
    /// from `App.armed_watchdogs` every draw. Empty state yields a
    /// status toast rather than a thin overlay.
    pub(crate) fn cmd_rollbacks_armed(&mut self) {
        if self.armed_watchdogs.is_empty() {
            self.pin_status(
                "no auto-rollbacks armed — `:deploy LABEL --auto-rollback Nm` arms one",
            );
            return;
        }
        let body = super::format_armed_rollbacks(&self.armed_watchdogs, jiff::Timestamp::now());
        self.current_overlay = Some(Overlay::TextDump {
            title: format!("auto-rollbacks armed ({})", self.armed_watchdogs.len()),
            body,
        });
    }

    /// `:freeze-deploys [reason]` — set a session-scoped fleet-wide
    /// write-lock. Any destructive action against any env refuses
    /// while the lock is on, with the reason surfaced in the toast.
    /// Cleared by `:thaw-deploys` or by exiting ebman.
    ///
    /// Re-issuing the command while frozen replaces the reason
    /// (operators sometimes refine "rolling back" → "rolling back,
    /// PROD only" mid-incident — letting them update the message
    /// without thaw + refreeze is the obvious shape).
    pub(crate) fn cmd_freeze_deploys(&mut self, rest: &[&str]) {
        let reason = rest.join(" ");
        let trimmed = reason.trim();
        let reason_for_store = trimmed.to_string();
        // The rule every declare follows: one line, read at a glance by
        // whoever lifts it.
        if let Err(bad) = crate::freeze::check_reason(&reason_for_store) {
            self.pin_error(format!("freeze not set: the reason {}", bad.what()));
            return;
        }
        let was_frozen = self.deploy_freeze.is_some();
        self.deploy_freeze = Some(crate::app::DeployFreeze {
            reason: reason_for_store.clone(),
            frozen_at: jiff::Timestamp::now(),
        });
        // Persist the cross-process marker so MCP writes + the CLI
        // write paths honour the freeze. Demo freeze is play-acting.
        // A persist failure must be surfaced (I2): a silently-absent
        // marker fails OPEN — agent/CLI writes would NOT be blocked.
        let mut marker_failed = false;
        if !self.demo_mode {
            if let Err(e) =
                self.freeze
                    .declare_session(std::process::id(), &reason_for_store, false)
            {
                marker_failed = true;
                tracing::warn!(error = %e, "freeze marker persist failed");
            }
        }
        crate::audit::append_freeze_declared(
            self.context.account_id.as_deref(),
            self.context.profile.as_deref(),
            &self.context.region,
            &crate::audit::FreezeDeclared {
                incident: false,
                reason: &reason_for_store,
                persistent: false,
                via: crate::audit::FreezeVia::Tui,
                extras: &[],
            },
        );
        let verb = if was_frozen { "updated" } else { "set" };
        if marker_failed {
            // Persist failed → this TUI's own writes are still frozen
            // (in-memory), but cross-process (agent/CLI) writes are
            // NOT blocked. Say so rather than claiming full coverage.
            self.pin_error(format!(
                "freeze {verb} for THIS session, but the cross-process marker FAILED to write — agent (MCP) and other-terminal CLI writes are NOT blocked"
            ));
        } else {
            self.pin_status(if reason_for_store.is_empty() {
                format!("freeze {verb}: deploys + writes blocked until :thaw-deploys")
            } else {
                format!("freeze {verb}: deploys + writes blocked — reason: {reason_for_store}")
            });
        }
    }

    /// `:readonly [on|off]` — toggle the session's read-only guard, and
    /// record the change.
    ///
    /// Turning it OFF re-enables every destructive action in the
    /// session, and it left no trace: `--read-only` is advertised as the
    /// audit-friendly posture, yet one keystroke undid it and the log
    /// showed nothing. Now every change is a line, in both directions.
    /// Demo writes nothing, as elsewhere.
    pub(crate) fn cmd_readonly(&mut self, arg: Option<&str>) {
        let was = self.read_only;
        self.read_only = super::parse_toggle(arg, self.read_only);
        if self.read_only != was && !self.demo_mode {
            let state = if self.read_only { "on" } else { "off" };
            crate::audit::append_read_only_toggle(
                self.context.account_id.as_deref(),
                self.context.profile.as_deref(),
                &self.context.region,
                state,
            );
        }
        self.status_message = Some(if self.read_only {
            "read-only ON — destructive actions disabled".into()
        } else {
            "read-only off".into()
        });
    }

    /// `:thaw-deploys` — clear the session-scoped freeze. No-op
    /// (status toast) if no freeze was active. Audit-logged either
    /// way so the audit stream captures the lifecycle.
    pub(crate) fn cmd_thaw_deploys(&mut self) {
        let mut was_frozen = self.deploy_freeze.take().is_some();
        // A freeze declared with `ebman freeze` is lifted here too: this
        // is an explicit thaw. Another live session's is not, and says so.
        let mut held_elsewhere = None;
        let mut lifted_persistent = false;
        if !self.demo_mode {
            self.freeze.clear_session(std::process::id());
            match self.freeze.thaw() {
                crate::freeze::Thaw::Lifted { still_held, .. } => {
                    was_frozen = true;
                    lifted_persistent = true;
                    held_elsewhere = still_held.filter(|m| m.pid != std::process::id());
                }
                crate::freeze::Thaw::HeldBySession(m) if m.pid != std::process::id() => {
                    held_elsewhere = Some(m)
                }
                _ => {}
            }
            self.foreign_freeze = self.foreign_freeze_now();
        }
        let was_frozen_str = was_frozen.to_string();
        let mut extras = vec![("was_frozen", was_frozen_str.as_str())];
        // An `ebman freeze` lifted from here is audited as one, as
        // `ebman thaw`'s lift is.
        if lifted_persistent {
            extras.push(("persistent", "true"));
        }
        crate::audit::append_action_dispatched(
            self.context.account_id.as_deref(),
            self.context.profile.as_deref(),
            &self.context.region,
            "ThawDeploys",
            "",
            &extras,
        );
        if let Some(m) = held_elsewhere {
            self.pin_error(format!(
                "{} — still frozen: it is {}; lift it there with `{}`",
                if was_frozen {
                    "this session's freeze cleared"
                } else {
                    "nothing of this session's to thaw"
                },
                m.holder(),
                m.remedy()
            ));
        } else if was_frozen {
            self.pin_status("freeze cleared — deploys + writes re-enabled");
        } else {
            self.pin_status("no freeze active — nothing to thaw");
        }
    }

    /// `:incident START "headline"` / `:incident END` — composite
    /// incident-mode gesture over existing machinery. START freezes
    /// deploys (the same session-scoped fleet-wide write-lock as
    /// `:freeze-deploys`, reason = the headline), pins a header
    /// banner, and writes an `IncidentStart` audit line. END thaws,
    /// clears the banner, and writes an `IncidentEnd` line carrying
    /// the duration. Re-issuing START mid-incident replaces the
    /// headline in place (same shape as freeze re-issue).
    ///
    /// Deliberately minimal for now: no auto-`:why`, no auto
    /// logs-tail — those can grow onto START if the composite earns
    /// use (BACKLOG 0.25 design note).
    pub(crate) fn cmd_incident(&mut self, rest: &[&str]) {
        match parse_incident_args(rest) {
            Err(msg) => self.error_message = Some(msg),
            Ok(IncidentCmd::Start(headline)) => {
                // Checked as the freeze will store it, before anything
                // changes: the same rule every declare follows.
                let freeze_reason = if headline.is_empty() {
                    "incident".to_string()
                } else {
                    format!("incident: {headline}")
                };
                if let Err(bad) = crate::freeze::check_reason(&freeze_reason) {
                    self.pin_error(format!(
                        "incident not started: the headline, as the freeze's reason, {}",
                        bad.what()
                    ));
                    return;
                }
                let was_active = self.incident.is_some();
                let now = jiff::Timestamp::now();
                // Keep the original start time on a headline update —
                // the incident began when it began.
                let started_at = self.incident.as_ref().map(|i| i.started_at).unwrap_or(now);
                self.incident = Some(crate::app::Incident {
                    headline: headline.clone(),
                    started_at,
                });
                // Freeze rides along; reason mirrors the headline so
                // refusal toasts explain themselves. Preserve an
                // earlier freeze's timestamp if one was already on.
                let frozen_at = self
                    .deploy_freeze
                    .as_ref()
                    .map(|f| f.frozen_at)
                    .unwrap_or(now);
                self.deploy_freeze = Some(crate::app::DeployFreeze {
                    reason: if headline.is_empty() {
                        "incident".to_string()
                    } else {
                        format!("incident: {headline}")
                    },
                    frozen_at,
                });
                let mut marker_failed = false;
                if !self.demo_mode {
                    let reason = self
                        .deploy_freeze
                        .as_ref()
                        .map(|f| f.reason.clone())
                        .unwrap_or_else(|| "incident".to_string());
                    if let Err(e) = self
                        .freeze
                        .declare_session(std::process::id(), &reason, true)
                    {
                        marker_failed = true;
                        tracing::warn!(error = %e, "freeze marker persist failed");
                    }
                }
                let audit_headline = if headline.is_empty() {
                    "no-headline".to_string()
                } else {
                    headline.clone()
                };
                let reason = self
                    .deploy_freeze
                    .as_ref()
                    .map(|f| f.reason.clone())
                    .unwrap_or_default();
                crate::audit::append_freeze_declared(
                    self.context.account_id.as_deref(),
                    self.context.profile.as_deref(),
                    &self.context.region,
                    &crate::audit::FreezeDeclared {
                        incident: true,
                        reason: &reason,
                        persistent: false,
                        via: crate::audit::FreezeVia::Tui,
                        extras: &[("headline", audit_headline.as_str())],
                    },
                );
                let verb = if was_active { "updated" } else { "started" };
                if marker_failed {
                    self.pin_error(format!(
                        "incident {verb} for THIS session, but the cross-process marker FAILED to write — agent (MCP) and other-terminal CLI writes are NOT blocked"
                    ));
                } else {
                    self.pin_status(if headline.is_empty() {
                        format!("incident {verb} — deploys frozen; :incident END to close")
                    } else {
                        format!(
                            "incident {verb}: {headline} — deploys frozen; :incident END to close"
                        )
                    });
                }
            }
            Ok(IncidentCmd::End) => {
                let Some(incident) = self.incident.take() else {
                    self.error_message = Some(
                        "no active incident — start one with :incident START \"headline\"".into(),
                    );
                    return;
                };
                // END is the all-clear: thaw unconditionally, even if
                // the freeze predated the incident (the operator is
                // declaring the fleet safe to write again). A
                // mid-incident `:thaw-deploys` (the "deploy the
                // hotfix" escape hatch) may have already lifted it —
                // the summary reflects which happened.
                let was_frozen = self.deploy_freeze.take().is_some();
                if !self.demo_mode {
                    self.freeze.clear_session(std::process::id());
                }
                let elapsed = (jiff::Timestamp::now() - incident.started_at)
                    .try_into()
                    .unwrap_or_default();
                let duration = crate::app::humanize_short_age(elapsed);
                let audit_headline = if incident.headline.is_empty() {
                    "no-headline".to_string()
                } else {
                    incident.headline.clone()
                };
                crate::audit::append_action_dispatched(
                    self.context.account_id.as_deref(),
                    self.context.profile.as_deref(),
                    &self.context.region,
                    "IncidentEnd",
                    "",
                    &[
                        ("headline", audit_headline.as_str()),
                        ("duration", duration.as_str()),
                    ],
                );
                let thaw_note = if was_frozen {
                    "deploys re-enabled"
                } else {
                    "deploys were already thawed"
                };
                self.pin_status(if incident.headline.is_empty() {
                    format!("incident closed after {duration} — {thaw_note}")
                } else {
                    format!(
                        "incident closed after {duration}: {} — {thaw_note}",
                        incident.headline
                    )
                });
            }
        }
    }

    /// `:undo` — reverse the most-recent option-settings write
    /// captured in `undo_history`. Pops the back of the deque and
    /// re-dispatches via `spawn_option_settings_update`, which
    /// captures ITS OWN undo entry — so `:undo` of an undo
    /// effectively redoes the original (free redo without a
    /// separate command).
    ///
    /// Empty history yields a status toast pointing at the
    /// existing config-edit commands rather than a thin overlay.
    pub(crate) fn cmd_undo(&mut self) {
        let Some(entry) = self.undo_history.pop_back() else {
            self.pin_status(
                "no undo history — option-settings writes get captured into a 10-entry ring buffer",
            );
            return;
        };
        // The reverse-action could be empty if the original write
        // matched the prior state exactly (e.g. `:keypair foo` when
        // EC2KeyName was already foo). Surface that rather than
        // silently no-op'ing.
        if entry.to_set.is_empty() && entry.to_remove.is_empty() {
            self.pin_status(format!(
                "nothing to undo for '{}': prior state was identical",
                entry.original_summary
            ));
            return;
        }
        // The captured env may no longer exist (context switch,
        // terminated mid-undo). Refuse early with a clear message.
        let Some(env) = self.env_by_key(&entry.env).cloned() else {
            self.error_message = Some(format!(
                "undo: env '{}' is no longer in the current view",
                entry.env.name
            ));
            return;
        };
        let age_secs = (jiff::Timestamp::now() - entry.captured_at)
            .as_secs()
            .max(0) as u64;
        let age = humanize_short_age(std::time::Duration::from_secs(age_secs));
        let summary = format!("undo: {} (captured {age} ago)", entry.original_summary);
        // Straight to the captured env. Steering the write by moving the
        // table cursor onto its row stopped working once writes followed
        // Detail's env: with Detail open, the reverse diff went there.
        self.spawn_option_settings_update_on(env, summary, entry.to_set, entry.to_remove);
    }

    /// `:lint [ENV]` — run the rule engine against the selected env
    /// (or against `ENV` when one is named) and surface the issues
    /// in a TextDump overlay. Same engine the `ebman lint` CLI uses,
    /// same Issue shape — only the rendering differs.
    ///
    /// Async because the engine needs the env's option-settings,
    /// which we fetch via `DescribeConfigurationSettings`. Result
    /// lands as a TextOverlay message; cancellable via Esc on the
    /// overlay (the spawned fetch carries on but its result is
    /// dropped at the overlay layer).
    /// `:drift [ENV]` — terraform drift report for the named env
    /// (or the selected env). Fetches the env's live option-
    /// settings, compares against the tf-declared intent from the
    /// cached tfstate, surfaces the diff in a TextDump overlay.
    /// Subcommand `:drift refresh` re-reads tfstate from cwd
    /// (useful after running `terraform apply` mid-session).
    ///
    /// Non-tf-managed envs surface a "not managed by terraform"
    /// stub rather than an empty drift report — explicit signal
    /// is better than ambiguous silence.
    pub(crate) fn cmd_drift(&mut self, rest: &[&str]) {
        // `:drift refresh` — re-read tfstate. Operator just ran
        // `terraform apply` and wants to see the post-apply state
        // without restarting ebman.
        if rest.first().copied() == Some("refresh") {
            self.tf_state = crate::terraform::load_from_cwd();
            self.pin_status(match &self.tf_state {
                Some(s) => format!("tfstate reloaded — {} tf-managed env(s)", s.envs.len()),
                None => "tfstate reload: no tfstate found in cwd ancestors".into(),
            });
            return;
        }
        let target_name = rest.first().copied().map(String::from);
        let env = match target_name.as_ref() {
            Some(name) => {
                // `NAME` or `NAME@REGION`: a bare name listed in two
                // regions is refused rather than taking the first.
                match self.env_by_ref(name) {
                    Ok(e) => e,
                    Err(message) => {
                        self.error_message = Some(message);
                        return;
                    }
                }
            }
            None => {
                let Some(e) = self.pointed_env() else {
                    self.error_message =
                        Some("no env selected — pass an env name: `:drift <env-name>`".into());
                    return;
                };
                e
            }
        };
        // Snapshot the tf state for the move into the spawn task —
        // tfstate could be re-read mid-spawn via :drift refresh, but
        // each :drift dispatch sees a consistent snapshot.
        let tf_state_snapshot = self.tf_state.clone();
        if tf_state_snapshot.is_none() {
            self.pin_status(
                "no terraform.tfstate found — run from a directory with .terraform/ or a tfstate file",
            );
            return;
        }
        let client = self.client_for(&env);
        let tx = self.msg_tx.clone();
        let gen = self.generation;
        let env_name = env.name.clone();
        let region = self.region_for(&env);
        let app_name = env.application.clone();
        self.status_message = Some(format!("computing drift for {env_name}…"));
        tokio::spawn(async move {
            let aws = match client.resolve().await {
                Ok(aws) => aws,
                Err(e) => {
                    let _ = tx.send(AppMsg::TextOverlay {
                        gen,
                        title: format!("drift — {env_name}"),
                        body: format!("drift: {}", flatten_err("cached_client", e)),
                    });
                    return;
                }
            };
            let tf_env = tf_state_snapshot
                .as_ref()
                .and_then(|s| s.env_for(&env_name, &region).cloned());
            let body = match tf_env {
                None => crate::terraform::render_drift_text(&env_name, false, &[]),
                Some(tf_env) => match aws.fetch_env_option_settings(&app_name, &env_name).await {
                    Ok(opts) => {
                        let mut drift = crate::terraform::compute_drift(&tf_env, &env, &opts);
                        // Overlay redacts drifted secret values — the
                        // deliberate paths for reading real values are
                        // the Config tab / `:env list`, not a drift diff.
                        crate::terraform::redact_drift_fields(&mut drift);
                        crate::terraform::render_drift_text(&env_name, true, &drift)
                    }
                    Err(e) => format!(
                        "drift — failed to fetch live option settings:\n  {}\n\nesc / q to close",
                        flatten_err("fetch_env_option_settings", e)
                    ),
                },
            };
            let _ = tx.send(AppMsg::TextOverlay {
                gen,
                title: format!("drift — {env_name}"),
                body,
            });
        });
    }

    pub(crate) fn cmd_lint(&mut self, rest: &[&str]) {
        // Pick the target env: explicit arg first, else selected env.
        let target_name = rest.first().copied().map(String::from);
        let env = match target_name.as_ref() {
            Some(name) => {
                // `NAME` or `NAME@REGION`: a bare name listed in two
                // regions is refused rather than taking the first.
                match self.env_by_ref(name) {
                    Ok(e) => e,
                    Err(message) => {
                        self.error_message = Some(message);
                        return;
                    }
                }
            }
            None => {
                let Some(e) = self.pointed_env() else {
                    self.error_message =
                        Some("no env selected — pass an env name: `:lint <env-name>`".into());
                    return;
                };
                e
            }
        };
        let client = self.client_for(&env);
        let tx = self.msg_tx.clone();
        let gen = self.generation;
        let env_name = env.name.clone();
        // The same snapshot `:explain` and the pre-deploy lint take;
        // project-level disables are read inside the spawn so a
        // mid-session edit to `.ebman/ebman.toml` takes effect.
        let snap = self.lint_snapshot(&env);
        self.status_message = Some(format!("running lint on {env_name}…"));
        tokio::spawn(async move {
            let aws = match client.resolve().await {
                Ok(aws) => aws,
                Err(e) => {
                    let _ = tx.send(AppMsg::TextOverlay {
                        gen,
                        title: format!("lint — {env_name}"),
                        body: format!("lint: {}", flatten_err("cached_client", e)),
                    });
                    return;
                }
            };
            // The shared assembly, not a TUI copy: the copy here kept
            // its own fetches, dropped tag and health failures in
            // silence, and never ran the EBL020 / EBL018 probes — so
            // the same env linted differently here and in `ebman lint`.
            let body = match super::tui_lint::run_tui_lint(&aws, &snap, &tx, gen).await {
                Ok(run) => render_lint_overlay(&env_name, &run.issues, &run.coverage_warnings),
                Err(e) => {
                    format!("lint — failed to fetch option settings:\n  {e}\n\nesc / q to close")
                }
            };
            let _ = tx.send(AppMsg::TextOverlay {
                gen,
                title: format!("lint — {env_name}"),
                body,
            });
        });
    }

    pub(crate) fn cmd_pending(&mut self) {
        if self.pending_actions.is_empty() {
            self.pin_status("no actions in flight or recently completed");
        } else {
            let now = Instant::now();
            let mut lines: Vec<String> = Vec::with_capacity(self.pending_actions.len() + 2);
            for entry in self.pending_actions.iter().rev() {
                let age = humanize_short_age(now.duration_since(entry.started));
                let status = match &entry.completed {
                    None => " ⏳ in flight".to_string(),
                    Some((c, Ok(()))) => {
                        format!(" ✓ ok ({} ago)", humanize_short_age(now.duration_since(*c)))
                    }
                    Some((c, Err(e))) => format!(
                        " ✗ err ({} ago): {}",
                        humanize_short_age(now.duration_since(*c)),
                        e.chars().take(80).collect::<String>()
                    ),
                };
                lines.push(format!(
                    "  {} → {}  ({} ago){}",
                    entry.label, entry.target, age, status
                ));
            }
            self.current_overlay = Some(Overlay::TextDump {
                title: "in-flight + recently-completed actions".into(),
                body: lines.join("\n"),
            });
        }
    }

    pub(crate) fn cmd_resources(&mut self) {
        let Some(env) = self.pointed_env() else {
            self.error_message =
                Some("no env selected — press 1-9, click a row, or type ' to jump by name".into());
            return;
        };
        let client = self.client_for(&env);
        let tx = self.msg_tx.clone();
        let gen = self.generation;
        let env_name = env.name.clone();
        let tier = env.tier.clone();
        self.status_message = Some(format!("fetching env resources for {env_name}…"));
        let env_name_for_title = env_name.clone();
        tokio::spawn(async move {
            let result = match client.resolve().await {
                Ok(aws) => aws
                    .describe_env_resources(&env_name)
                    .await
                    .map_err(|e| flatten_err("describe_env_resources", e)),
                Err(e) => Err(flatten_err("cached_client", e)),
            };
            let body = match result {
                Ok(res) => super::render_env_resources_tree(&res, &env_name, &tier),
                Err(e) => format!("resources: {e}\n\nesc / q to close"),
            };
            let _ = tx.send(AppMsg::TextOverlay {
                gen,
                title: format!("resources — {env_name_for_title}"),
                body,
            });
        });
    }

    pub(crate) fn cmd_custom_platform_delete(&mut self, rest: &[&str]) {
        match rest.first().copied() {
            None => {
                self.error_message = Some(
                    "usage: :custom-platform-delete <platform-arn>  (fails if any env still uses it)".into(),
                );
            }
            Some(arn) => {
                // Custom platforms are account-scoped, not env-scoped —
                // an empty env name in deny_write fires the global /
                // account pin but doesn't match any per-env entry.
                // The catalogue is the home region's (`cmd_custom_platforms`).
                let home = super::EnvKey::new(self.context.region.clone(), "");
                if self.deny_write(&home, "custom-platform-delete") {
                    return;
                }
                let arn = arn.to_string();
                crate::audit::append_action_dispatched(
                    self.context.account_id.as_deref(),
                    self.context.profile.as_deref(),
                    &self.context.region,
                    "DeleteCustomPlatform",
                    &arn,
                    &[],
                );
                let pending = self.push_pending("Delete custom platform", arn.clone());
                // In-flight ack lives on the pending pill.
                let aws = self.aws.clone();
                let tx = self.msg_tx.clone();
                let gen = self.generation;
                let arn_for_msg = arn.clone();
                let account = self.context.account_id.clone();
                let profile = self.context.profile.clone();
                let region = self.context.region.clone();
                tokio::spawn(async move {
                    let result = aws
                        .delete_custom_platform(&arn_for_msg)
                        .await
                        .map_err(|e| flatten_err("delete_custom_platform", e));
                    crate::audit::append_action_completed(
                        account.as_deref(),
                        profile.as_deref(),
                        &region,
                        "DeleteCustomPlatform",
                        &arn_for_msg,
                        result.as_ref().map(|_| ()).map_err(String::as_str),
                        &[],
                    );
                    // Reuse OptionSettingsUpdate's plumbing so the pending
                    // row is closed and a toast fires — the variant's
                    // shape (env_name + summary) maps cleanly to
                    // (target_arn + summary).
                    let _ = tx.send(AppMsg::OptionSettingsUpdate {
                        gen,
                        pending,
                        env_name: arn_for_msg,
                        region: region.clone(),
                        summary: "Delete custom platform".into(),
                        result,
                    });
                });
            }
        }
    }

    /// `:metric add LABEL NAMESPACE NAME [STAT]` upserts a custom
    /// metric chart for the Metrics tab; `:metric remove LABEL`
    /// drops it; `:metric list` dumps the table. STAT defaults to
    /// Average. Persists to state.toml automatically via
    /// `persist_state`.
    pub(crate) fn cmd_metric(&mut self, rest: &[&str]) {
        let sub = rest.first().copied();
        match sub {
            Some("list") | Some("ls") | None => {
                if self.custom_metrics.is_empty() {
                    self.status_message = Some(
                        "no custom metrics — add with `:metric add LABEL NAMESPACE NAME [STAT]`"
                            .into(),
                    );
                } else {
                    let mut lines = String::new();
                    for (label, spec) in &self.custom_metrics {
                        lines.push_str(&format!(
                            "{label:<24}  {:<32}  {:<32}  {}\n",
                            spec.namespace, spec.name, spec.stat
                        ));
                    }
                    self.current_overlay = Some(Overlay::TextDump {
                        title: format!("custom metrics ({} total)", self.custom_metrics.len()),
                        body: lines,
                    });
                }
            }
            Some("add") => match (
                rest.get(1).copied(),
                rest.get(2).copied(),
                rest.get(3).copied(),
            ) {
                (Some(label), Some(namespace), Some(name)) => {
                    // Args after NAME are STAT and/or DIMS in any order.
                    // The token containing `=` is dims (e.g.
                    // `InstanceId=i-abc,Foo=bar`); the other is stat.
                    // STAT defaults to Average; DIMS defaults to the
                    // env-scoped dimension (resolved at fetch time).
                    let (stat, dimensions) = parse_metric_extra_args(&rest[4..]);
                    self.custom_metrics.insert(
                        label.to_string(),
                        crate::state::CustomMetricSpec {
                            namespace: namespace.to_string(),
                            name: name.to_string(),
                            stat,
                            dimensions,
                        },
                    );
                    self.persist_state();
                    self.status_message = Some(format!(
                        "custom metric '{label}' added — re-open Detail/Metrics to see"
                    ));
                    // If we're on the Metrics tab, refetch so the
                    // chart appears without the user toggling tabs.
                    if let Some(d) = self.detail.as_ref() {
                        if d.tab() == DetailTab::Metrics {
                            let env_name = d.env_name.clone();
                            self.spawn_detail_metrics(env_name);
                        }
                    }
                }
                _ => {
                    self.error_message = Some(
                        "usage: :metric add LABEL NAMESPACE NAME [STAT] [DIM=VAL,DIM=VAL]  (dimensions default to EnvironmentName=<env>; pass overrides for AWS/EC2 InstanceId, AWS/ApplicationELB LoadBalancer, etc.)".into(),
                    );
                }
            },
            Some("remove") | Some("rm") | Some("delete") => match rest.get(1).copied() {
                None => {
                    self.error_message = Some("usage: :metric remove LABEL".into());
                }
                Some(label) => {
                    if self.custom_metrics.remove(label).is_some() {
                        self.persist_state();
                        self.status_message = Some(format!("custom metric '{label}' removed"));
                        if let Some(d) = self.detail.as_ref() {
                            if d.tab() == DetailTab::Metrics {
                                let env_name = d.env_name.clone();
                                self.spawn_detail_metrics(env_name);
                            }
                        }
                    } else {
                        self.error_message = Some(format!("no custom metric named '{label}'"));
                    }
                }
            },
            Some(other) => {
                self.error_message = Some(format!(
                    "unknown subcommand '{other}'  (use: list | add LABEL NS NAME [STAT] | remove LABEL)"
                ));
            }
        }
    }
}

/// Parsed `:incident` subcommand.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IncidentCmd {
    /// Headline may be empty ("" — allowed, same as a reasonless
    /// freeze). Surrounding quotes are stripped: `execute_command`
    /// splits on whitespace with no shell-style tokenizer, so a
    /// quoted headline arrives as multiple quote-carrying tokens
    /// (same reconstruction pattern as `:ssm-run`).
    Start(String),
    End,
}

/// Pure parser for `:incident START "headline" | END`. The
/// subcommand is case-insensitive; anything else is a usage error.
pub(crate) fn parse_incident_args(rest: &[&str]) -> Result<IncidentCmd, String> {
    const USAGE: &str = "usage: :incident START \"headline\"  |  :incident END";
    let Some(sub) = rest.first() else {
        return Err(USAGE.into());
    };
    match sub.to_ascii_lowercase().as_str() {
        "start" => {
            let headline = rest[1..]
                .join(" ")
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .to_string();
            Ok(IncidentCmd::Start(headline))
        }
        "end" | "stop" | "close" => {
            if rest.len() > 1 {
                return Err(format!("{USAGE}  (END takes no arguments)"));
            }
            Ok(IncidentCmd::End)
        }
        other => Err(format!("unknown :incident subcommand '{other}' — {USAGE}")),
    }
}
