//! DLQ inspection mode — viewer for the worker tier's main + dead-letter
//! SQS queues with peek / delete / purge / resend flows.
//!
//! Type cluster lives here; the methods that *use* these types
//! (`spawn_dlq_fetch`, `spawn_dlq_delete_one`, `spawn_dlq_purge`,
//! `spawn_dlq_resend_selected`, `handle_dlq_key`, `open_dlq`, `close_dlq`)
//! still sit on [`crate::app::App`] because every step reaches into the
//! shared AwsClient + status toasts + audit log. Same split rationale as
//! `mode_action.rs` — types first, App-coupled handlers later if the
//! coupling can be cleanly broken.
//!
//! Types are re-exported from `crate::app` so consumers of
//! `crate::app::DlqState` / `crate::app::QueueView` keep working without
//! a sweep across the call sites.

use ratatui::widgets::ListState;
use tui_common::TextInput;

use crate::aws::QueueMessage;

/// One in-flight DLQ session. Owned by `App.dlq` while the operator is
/// in the queue viewer (entered from Detail's Queue tab via `d`).
/// Cleared on `Esc` / `q` / context switch.
pub(crate) struct DlqState {
    pub env_name: String,
    /// The env's region, recorded when the viewer opened: its queue URLs
    /// were fetched there, and SQS URLs only exist in their own region.
    pub region: String,
    pub main_queue_url: String,
    pub dlq_url: String,
    pub messages: Vec<QueueMessage>,
    pub list_state: ListState,
    /// The peek in flight, if any. Only the latest peek's answer lands:
    /// a refresh, an `m`-toggle and a replay each issue one.
    pub fetch: crate::app::Request,
    /// Messages deleted or resent since the latest peek began. A page
    /// that peek returns predates them, and put them back with a receipt
    /// handle AWS rejects, so they are dropped from it when it lands.
    /// Not answered by peeking again: a second receive racing the first
    /// is hidden from what the first holds invisible, and lands a thin
    /// or empty page. Cleared when a peek begins, since its page is then
    /// the queue as it stands: a resent message that fails again is
    /// redriven back under the same id, and must show.
    pub removed_since_peek: std::collections::HashSet<String>,
    pub error: Option<String>,
    pub confirm_purge: bool,
    pub purge_typed: TextInput,
    /// Which queue is currently loaded — DLQ (default) or the main worker
    /// queue. Toggled by `m`. The same UI surfaces both; resend / purge are
    /// disabled in Main view because purging a working queue is too dangerous.
    pub viewing: QueueView,
    /// Pending single-message delete confirmation. Holds the index of the
    /// message the user pressed `x` on; `y` confirms, anything else cancels.
    /// Armed single-message delete confirm, keyed by MESSAGE ID (not
    /// list index — a refresh landing mid-confirm reorders the list,
    /// and an index-armed `y` deleted whatever now sat at that slot).
    pub confirm_delete_id: Option<String>,
    /// When `Some`, the time-windowed replay prompt is open and this holds
    /// the operator's typed spec (`all` / a count / a window like `24h`).
    /// Dead-letter view only.
    pub replay_input: Option<TextInput>,
}

impl DlqState {
    /// A viewer opening on `viewing`, one of an env's two queues, before
    /// its first peek.
    pub(crate) fn open(
        env_name: String,
        region: String,
        main_queue_url: String,
        dlq_url: String,
        viewing: QueueView,
    ) -> Self {
        Self {
            env_name,
            region,
            main_queue_url,
            dlq_url,
            messages: Vec::new(),
            list_state: ListState::default(),
            fetch: Default::default(),
            removed_since_peek: Default::default(),
            error: None,
            confirm_purge: false,
            purge_typed: TextInput::new(),
            viewing,
            confirm_delete_id: None,
            replay_input: None,
        }
    }

    /// The URL of the queue on screen.
    pub(crate) fn viewed_url(&self) -> &str {
        match self.viewing {
            QueueView::Dlq => &self.dlq_url,
            QueueView::Main => &self.main_queue_url,
        }
    }
}

/// What subset of the loaded DLQ messages a replay should cover. Parsed
/// from the replay prompt by [`parse_replay_spec`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReplaySpec {
    /// Every message currently loaded in the viewer.
    All,
    /// The N most-recently-sent loaded messages.
    Last(usize),
    /// Loaded messages sent within the given window before "now".
    Within(jiff::SignedDuration),
}

/// Parse the DLQ replay-prompt input into a [`ReplaySpec`]:
/// - empty or `all` → every loaded message;
/// - a bare positive integer → the N newest loaded messages;
/// - `<n><unit>` with unit `m` / `h` / `d` → messages sent within that window.
///
/// Returns `None` for anything unparseable or non-positive. Note "every
/// loaded message" means every message *currently peeked into the viewer* —
/// SQS has no cheap full-queue enumeration, so a deep DLQ replays a page.
pub(crate) fn parse_replay_spec(input: &str) -> Option<ReplaySpec> {
    let s = input.trim().to_lowercase();
    if s.is_empty() || s == "all" {
        return Some(ReplaySpec::All);
    }
    if let Ok(n) = s.parse::<usize>() {
        return (n > 0).then_some(ReplaySpec::Last(n));
    }
    let unit = s.chars().last()?;
    let num: i64 = s[..s.len() - unit.len_utf8()].parse().ok()?;
    if num <= 0 {
        return None;
    }
    // `SignedDuration::from_mins/from_hours` panic on overflow, and this input
    // comes straight off an operator prompt — "999999999999d" would take
    // the TUI down inside the alternate screen. `try_*` rejects instead.
    //
    // The MAX_WINDOW bound is the second half: a window that builds a
    // valid Duration can still panic later, when `select_replay_indices`
    // evaluates `now - window` past jiff's ±9,999-year Timestamp
    // range. 100 years is far beyond any real DLQ window.
    //
    // The same two guards as `aws::parse_window_ms`. Not the same
    // grammar: that one also accepts `s` (seconds), which is useful for
    // a log window and meaningless for a DLQ replay.
    const MAX_WINDOW_DAYS: i64 = 100 * 365;
    let window = match unit {
        'm' => jiff::SignedDuration::try_from_mins(num),
        'h' => jiff::SignedDuration::try_from_hours(num),
        'd' => jiff::SignedDuration::try_from_hours(num.checked_mul(24)?),
        _ => return None,
    }?;
    if window > jiff::SignedDuration::from_hours(MAX_WINDOW_DAYS * 24) {
        return None;
    }
    Some(ReplaySpec::Within(window))
}

/// Resolve a [`ReplaySpec`] against the loaded messages, returning the
/// indices to replay, oldest-sent first so the main queue receives them in
/// roughly chronological order. Messages with no `sent_at` are excluded
/// from a `Within` window (their age can't be confirmed).
pub(crate) fn select_replay_indices(
    messages: &[QueueMessage],
    spec: &ReplaySpec,
    now: jiff::Timestamp,
) -> Vec<usize> {
    let mut idx: Vec<usize> = match spec {
        ReplaySpec::All => (0..messages.len()).collect(),
        ReplaySpec::Last(n) => {
            let mut all: Vec<usize> = (0..messages.len()).collect();
            // Newest first; messages without a timestamp rank oldest.
            all.sort_by_key(|&i| std::cmp::Reverse(messages[i].sent_at));
            all.into_iter().take(*n).collect()
        }
        ReplaySpec::Within(window) => {
            let cutoff = now - *window;
            (0..messages.len())
                .filter(|&i| messages[i].sent_at.map(|t| t >= cutoff).unwrap_or(false))
                .collect()
        }
    };
    idx.sort_by_key(|&i| messages[i].sent_at);
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_replay_spec_covers_each_form() {
        assert_eq!(parse_replay_spec(""), Some(ReplaySpec::All));
        assert_eq!(parse_replay_spec("  all "), Some(ReplaySpec::All));
        assert_eq!(parse_replay_spec("20"), Some(ReplaySpec::Last(20)));
        assert_eq!(
            parse_replay_spec("24h"),
            Some(ReplaySpec::Within(jiff::SignedDuration::from_hours(24)))
        );
        assert_eq!(
            parse_replay_spec("30m"),
            Some(ReplaySpec::Within(jiff::SignedDuration::from_mins(30)))
        );
        assert_eq!(
            parse_replay_spec("7d"),
            Some(ReplaySpec::Within(jiff::SignedDuration::from_hours(24 * 7)))
        );
    }

    #[test]
    fn parse_replay_spec_rejects_garbage() {
        assert_eq!(parse_replay_spec("0"), None); // non-positive count
        assert_eq!(parse_replay_spec("0h"), None); // non-positive window
        assert_eq!(parse_replay_spec("12y"), None); // unknown unit
        assert_eq!(parse_replay_spec("abc"), None);
        assert_eq!(parse_replay_spec("h"), None); // no number
    }

    #[test]
    fn parse_replay_spec_rejects_windows_that_would_panic() {
        // `Duration::days` panics past its bounds, and this input comes
        // off an operator prompt — a panic here kills the TUI with the
        // terminal still in the alternate screen.
        assert_eq!(parse_replay_spec("999999999999d"), None);
        assert_eq!(parse_replay_spec("999999999999h"), None);
        assert_eq!(parse_replay_spec("999999999999m"), None);
        // Builds a valid Duration, but `now - window` would overflow.
        assert_eq!(parse_replay_spec("100000000d"), None);
        // And the bound doesn't reject anything an operator would type.
        assert!(parse_replay_spec("90d").is_some());
        assert!(parse_replay_spec("36500d").is_some());
    }

    fn msg(id: &str, mins_ago: Option<i64>, now: jiff::Timestamp) -> QueueMessage {
        QueueMessage {
            id: id.into(),
            receipt_handle: format!("rh-{id}"),
            body: String::new(),
            attributes: Vec::new(),
            receive_count: 1,
            sent_at: mins_ago.map(|m| now - jiff::SignedDuration::from_mins(m)),
            task: None,
        }
    }

    #[test]
    fn select_replay_indices_all_returns_oldest_first() {
        let now = jiff::Timestamp::now();
        let msgs = vec![msg("a", Some(5), now), msg("b", Some(60), now)];
        // `b` is older, so it comes first.
        assert_eq!(
            select_replay_indices(&msgs, &ReplaySpec::All, now),
            vec![1, 0]
        );
    }

    #[test]
    fn select_replay_indices_last_n_picks_newest() {
        let now = jiff::Timestamp::now();
        let msgs = vec![
            msg("old", Some(120), now),
            msg("mid", Some(60), now),
            msg("new", Some(5), now),
        ];
        // Last(2) = the two newest (mid, new), returned oldest-first.
        assert_eq!(
            select_replay_indices(&msgs, &ReplaySpec::Last(2), now),
            vec![1, 2]
        );
    }

    #[test]
    fn select_replay_indices_within_filters_by_age_and_skips_undated() {
        let now = jiff::Timestamp::now();
        let msgs = vec![
            msg("recent", Some(30), now),
            msg("stale", Some(600), now),
            msg("undated", None, now),
        ];
        // Within 1h keeps only `recent`; `undated` is excluded.
        assert_eq!(
            select_replay_indices(
                &msgs,
                &ReplaySpec::Within(jiff::SignedDuration::from_hours(1)),
                now
            ),
            vec![0]
        );
    }
}

/// Which queue the operator is currently inspecting. The DLQ viewer
/// surfaces both the dead-letter queue and the main worker queue via the
/// same UI; `m` toggles between them. The variant gates destructive
/// operations: resend (DLQ → main) and purge are both disabled in
/// `Main` view because purging a working queue is too dangerous.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueueView {
    Dlq,
    Main,
}
