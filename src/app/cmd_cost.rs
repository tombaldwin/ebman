//! Cost and promotion-report `:commands`.

use super::*;

impl App {
    /// Toggle the COST column. `state` = None flips the current
    /// value; Some(true)/Some(false) sets explicitly. Persists to
    /// state.toml so the toggle survives restarts. Opting in triggers
    /// a fetch immediately (with stale-cache rendered while it runs);
    /// opting out clears the costs map so the column stops showing
    /// numbers that no longer represent reality.
    pub(crate) fn cmd_cost(&mut self, rest: &[&str]) {
        let next = match rest.first().copied() {
            Some("on") | Some("true") | Some("enable") => true,
            Some("off") | Some("false") | Some("disable") => false,
            Some("status") | None => {
                // A truncated walk deliberately leaves `costs_fetched_at`
                // unset so a retry isn't suppressed — which meant this
                // reported "no data yet" while dollar figures were
                // visibly on screen.
                let partial = if self.costs.is_complete() {
                    ""
                } else {
                    " — INCOMPLETE (Cost Explorer page cap)"
                };
                let pretty = match (self.costs.enabled(), self.costs.fetched_at()) {
                    (false, _) => "off".to_string(),
                    (true, None) if !self.costs.is_empty() => {
                        format!("on ({} env(s){partial})", self.costs.len())
                    }
                    (true, None) => "on (no data yet)".into(),
                    (true, Some(t)) => {
                        let age = jiff::Timestamp::now()
                            .duration_since(t)
                            .try_into()
                            .unwrap_or_default();
                        // Reachable with incomplete data: a truncated
                        // walk over a NON-empty map leaves the previous
                        // timestamp in place. Saying "cached" there is
                        // doubly wrong — the handler explicitly refused
                        // to cache a partial result, and the age
                        // describes the older complete one.
                        if self.costs.is_complete() {
                            format!(
                                "on (refreshed {} ago, {} env(s) cached)",
                                humanize_short_age(age),
                                self.costs.len()
                            )
                        } else {
                            format!(
                                "on ({} env(s){partial}; last complete fetch {} ago)",
                                self.costs.len(),
                                humanize_short_age(age)
                            )
                        }
                    }
                };
                self.status_message = Some(format!("cost: {pretty}"));
                return;
            }
            Some(other) => {
                self.error_message =
                    Some(format!("usage: :cost on | off | status  (got '{other}')"));
                return;
            }
        };
        if next == self.costs.enabled() {
            // `:cost on` while already on is the ONLY way back from a
            // truncated walk. `spawn_cost_fetch` has exactly one caller
            // — the `:cost on` transition below — so there is no
            // periodic refetch to pick it up, and the truncated branch
            // deliberately leaves `costs_fetched_at` unstamped to avoid
            // suppressing a retry that otherwise never came. Answering
            // "already on" made the partial map terminal for the
            // session.
            //
            // Nor only after a truncated walk: with no walk ever settled
            // (the fetch failed, or the cache was one 0.46.2 wrote by bare
            // name and so read as stale) there is nothing to stand on
            // either, and "already on" left `—` in every row.
            if next && (!self.costs.is_complete() || self.costs.fetched_at().is_none()) {
                self.status_message = Some(if self.costs.is_complete() {
                    "cost: retrying the Cost Explorer fetch…".into()
                } else {
                    "cost: retrying the incomplete Cost Explorer walk…".into()
                });
                self.spawn_cost_fetch();
                return;
            }
            self.status_message =
                Some(format!("cost: already {}", if next { "on" } else { "off" }));
            return;
        }
        self.costs.set_enabled(next);
        if next {
            // Load whatever the cache has so the column renders
            // immediately with stale data; spawn a fresh fetch in
            // the background. The CostsFetched handler will refresh
            // and persist when the result lands.
            let account = self
                .context
                .account_id
                .clone()
                .unwrap_or_else(|| "unknown".into());
            let cache = crate::cost_cache::load(&account, &self.context.region);
            let now = jiff::Timestamp::now();
            let stale = cache.is_stale(now);
            self.costs.restore_cached(cache.costs, cache.fetched_at);
            // Only complete walks are ever persisted, so anything the
            // cache hands back is complete by construction.

            if stale {
                // Cache stale (>24h) or absent. Fetch in background;
                // operator sees stale numbers (or "—") immediately
                // and the column refreshes when CostsFetched lands.
                self.spawn_cost_fetch();
                self.status_message =
                    Some("cost: on — fetching latest from Cost Explorer (1-3s; cached 24h)".into());
            } else {
                // Fresh cache hit — Cost Explorer data only refreshes
                // ~24h on AWS's side anyway, so an extra fetch buys
                // nothing but rate-limit pressure. Tell the operator
                // what they're seeing.
                let age = now
                    .duration_since(cache.fetched_at.unwrap_or(now))
                    .try_into()
                    .unwrap_or_default();
                self.status_message = Some(format!(
                    "cost: on — cached ({} ago; AWS refreshes ~24h)",
                    humanize_short_age(age)
                ));
            }
        } else {
            self.costs.clear();
            self.status_message = Some("cost: off — column hidden, cache preserved".into());
        }
        self.persist_state();
    }

    /// `:promotions` — overlay showing the in-memory promotion
    /// history captured by `:promote-env` in this session. Lineage
    /// trace for "this version was promoted from staging → prod (at
    /// T)" post-mortems. Empty state is a status toast, not an
    /// overlay (low-noise UX for the common case).
    pub(crate) fn cmd_promotions(&mut self) {
        if self.promotion_history.is_empty() {
            self.status_message = Some(
                "promotions: no promotion history in this session — run `:promote-env SOURCE TARGET` first".into(),
            );
            return;
        }
        let body = render_promotions(&self.promotion_history, jiff::Timestamp::now());
        self.current_overlay = Some(Overlay::TextDump {
            title: format!("promotions ({})", self.promotion_history.len()),
            body,
        });
    }

    /// `:fleet-cost` — one-screen overlay summarising the current
    /// context's Cost Explorer cache: total $/mo, broken down by
    /// application, tier, and health. Read-only over the existing
    /// `App.costs` cache (populated by `:cost on`). No AWS calls.
    ///
    /// Empty state when `:cost on` hasn't been run yet (or the
    /// cache is empty): toast pointing the operator at the enable
    /// command, no overlay opened.
    pub(crate) fn cmd_fleet_cost(&mut self) {
        if !self.costs.enabled() {
            self.error_message =
                Some("cost tracking is off — run `:cost on` to populate the cache first".into());
            return;
        }
        if self.costs.is_empty() {
            self.status_message = Some(
                "fleet-cost: no cost data yet (Cost Explorer fetch may still be in flight; try again in 10s)".into(),
            );
            return;
        }
        if !self.costs.is_complete() {
            self.error_message = Some(
                "fleet-cost: the cost data is INCOMPLETE (Cost Explorer page cap) — \
                 the total below under-reports"
                    .into(),
            );
        }
        let body = render_fleet_cost(
            &self.environments,
            self.costs.by_env(),
            &self.context.region,
            self.costs.fetched_at(),
            jiff::Timestamp::now(),
        );
        self.current_overlay = Some(Overlay::TextDump {
            title: format!("fleet cost ({})", self.context.region),
            body,
        });
    }
}
