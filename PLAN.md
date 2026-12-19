# Plan

The rolling window of work. `BACKLOG.md` is the reservoir; this is what
is active now.

**One hard rule: an item lives in exactly one of the two files.** Two
entries describing the same freeze PID-reuse hole appeared in
`BACKLOG.md` and survived several sessions before a grooming pass found
them. Duplication across two files would be worse.

`CLAUDE.md` is the working agreement — how to build, what green means,
what the stop conditions are. This file is only *what to do next*.

---

## How the loop runs

Each session: read this file, work the window top-down, prune and refill
it before finishing. Size the window by "enough that the next session
never idles", not by a fixed period — items get re-scoped as facts
arrive, and a batch committed a week ahead just goes stale. Three items
in flight is usually right; more than six means the window is a wish
list.

### Item classes

The stage set scales with the item. Assign the class when it enters the
window; upgrade it if the work turns out bigger than it looked.

| class | stages |
|---|---|
| **mechanical** — covered by an existing guard, or a test for logic that already works | dev → verify → green → commit |
| **behaviour** — changes what the tool does | analyse → dev → verify → docs → green → commit |
| **architecture** — refactor, new seam, anything touching >3 modules | analyse → design note → dev → verify → **review** → docs → green → commit |

Most items are mechanical. Forcing six stages onto them adds ceremony
and catches nothing: the best work of 2026-08-26 — the DLQ purge gate,
the nine wrong-env guards — went dev → verify → commit in one pass.

### Gates

**Verify-the-claim is its own gate, not part of "test".** Break the code
the test claims to pin, watch it fail, restore. An item is not done
without a `CAUGHT` line in the report.

This is not ceremony. On 2026-08-26, *five* tests covered less than
their names claimed — `field_token`, the `vpc_context` sibling guards,
the `spawn_listener` source anchor, the saved-configs inert set, the
`FORWARDED` cross-check. Every one was caught by re-applying the
mutation. **None** was caught by reading the test.

The other gates are `CLAUDE.md`'s: `cargo fmt --all`, `cargo clippy
--all-targets -- -D warnings`, `cargo test`, docs updated, backlog
updated.

### Outcomes

An item leaves the window as one of:

- **done** — gates passed.
- **re-scoped** — the work is real but different from what was written.
- **killed by evidence** — the premise was wrong. A legitimate outcome,
  and one to record rather than quietly drop: on 2026-08-26 the rule-3
  entry ("nothing sweeps for a handler that forgot the check") described
  a guard that would have looked for something that isn't there, the
  rollout freeze's "conscious choice" did not survive contact with the
  exposure window, and "widening the confirmation guard is not obviously
  mechanical" was simply false.
- **skipped** — a stop condition fired. Record which, in one line.

### Parallelism

Fan out **read-only** work freely: surveys, reviews, "which files touch
X". Concurrent *edits* to one checkout are a different matter — the
duplicate backlog entries above are what that looks like. Independent
dev items go in isolated worktrees; edits to `PLAN.md` and
`BACKLOG.md` stay on the main line.

### Measurement

Track **reachable** survivors from the nightly sweep, never the headline
percentage. `aws/eb.rs` at 86 survivors is 11 reachable and 75 SDK seam,
and quoting the raw number flatters the tree by counting 75 mutants no
test can kill.

### Architecture review — triggered, not scheduled

Periodic reviews get skipped; triggered ones do not. Fire one when any
holds:

- a function passes ~300 lines (`cli/lint.rs::run` at 622 would have
  tripped this long ago),
- a code review finds more than two defects,
- three releases have elapsed since the last one.

---

## Current window

*Refilled 2026-10-29: the CLI body paths, the injection and ticket
seams and the MCP freeze tool are done (archived verbatim, "PLAN.md
items done 2026-10-29"); three BACKLOG items moved in. Refreshed
2026-10-24, after 0.47.1. The 2026-09-25 window moved
verbatim to `docs/backlog/archive.md` ("PLAN.md window, retired
2026-10-24"): `run_cycle`'s side channel and the App tab are done, and
both items still open there needed the maintainer at a real account,
so they are one item here. `lint --fix`'s mid-run freeze was ruled
(skip and finish) and is done, along with the precedence item behind
it.*

### Now

1. **Live checks against a real account** *(measurement — needs Tom at
   the keyboard, ~10 min)*

   Two claims rest on tests alone:

   - **`stage=asked` has never landed in the real audit log.** The
     step records how long an MCP write waited for its approval, and
     the "Not scheduled" latency ruling rests on it. `--demo` writes no
     audit lines, and the dev registration is `--demo`, so it needs a
     non-demo MCP connection on a build of 0.43.0 or later (Homebrew is
     0.49.0). One confirm, even a decline, settles it.
   - **The App tab against AWS.** Discovery has run on a real fleet;
     the SEARCH expression and its dynamic instance label, metric math
     over it, the Logs Insights `parse`/`stats` query and
     `CacheClusterId` naming for Redis nodes have not. One configured
     env, opened in the TUI and called through `app_metrics`, settles
     all four.

2. **Assume-role elevation for MCP writes** *(architecture — design
   note first)* (`runtime-grants.md` layer four / step 6).
   `sts:AssumeRole` is the time-boxed grant done properly: STS enforces
   the TTL, the role policy is the ceiling, and CloudTrail audits it
   independently of ebman — so the record does not depend on ebman
   being honest about itself. Attribution is the sleeper benefit:
   writes land as the assumed role rather than the operator's own
   identity, so "what did the agent do" is answerable from CloudTrail
   alone.

   `AwsClient::assume_role` already exists for cross-account
   switching. Buys nothing for a setup running as admin. The maintainer
   asked for it designed first and rolled out in a release soon after.
   The note decides whether it replaces part of runtime-grants stage 5
   or builds on it, so neither is designed twice. **Drafted
   2026-10-24, accepted 2026-10-29 with all three contested calls as
   written:** `docs/design/assume-role-elevation.md`. Next: its five
   slices, in order. **Slices 1–4 done** (2026-10-29, 2026-10-30,
   2026-10-31, 2026-11-02: the config and gate; the plan names the role;
   the role is assumed at confirm, after the yes, for that write alone;
   `dlq_undo` re-sends under its delete's session). Multi-account
   roles were ruled in on 2026-10-31 (one role per account for a verb,
   picked by the env's account at plan time and carried to confirm).
   Slice 5 done 2026-11-02 but for one call: `doctor` names each role
   from config and the operator docs carry example policies, but D7's
   AssumeRole probe from `doctor` waits on the maintainer, because MCP
   `doctor` is AWS-free by contract (its description says "Reads no
   AWS"). Then the live check against a real account. **Shipped in
   0.49.0 (2026-11-06);** what is left is that `doctor` ruling, the
   expired-session undo ruling (BACKLOG) and the live check.
   It builds on the shipped ask
   (stage 5 was killed on 2026-09-25, so there is nothing to replace)
   and splits into five slices. Its three contestable calls are listed
   at its foot.

### Next

*Refilled 2026-11-13 from the 0.50.0 release reviews: what they found
and the release deferred. Items 7–16 of the previous window shipped
(archived in `docs/backlog/archive.md`).*

3. **Two rulings for the maintainer** *(design — Tom's call)*
   - **A deploy-mapped MCP role does not cover `rollback`.** Roles are
     keyed by tool name (`role.rs`), and a rollback audits as `Deploy`,
     so a role listing `deploy` leaves `rollback` under the base identity
     unless `require_role` is set. Map `rollback` to `deploy`'s role, or
     keep tools separate and say so in the role docs?
   - **A freeze blocks `:dlq-redrive cancel` and `abort`**, the two writes
     that reduce damage mid-incident. Exempt them from the freeze, or
     keep the freeze total?

4. **`deny_write` takes the audit label** *(refactor, M — ~25 call sites)*
   `REFUSAL_ACTION_LABELS` maps a toast verb to its dispatch label and
   falls back to the toast text when a verb is missing, and only one
   direction of the table is guarded: `managed-apply` and `dlq-redrive`
   shipped unmapped this cycle. Passing the label (or a `Verb`) at the
   call deletes the table and the gap. Touches more than three modules,
   which is why the release did not take it mid-run.

5. **Write preconditions in their own module** *(refactor, S)*
   `scale_bounds`, `abort_allowed`, `swap_allowed`, `redrive_tier` and
   `redrive_queues` are pure write rules living in `aws/eb.rs`, the SDK
   adapter; `src/preconditions.rs` beside `write_gate.rs` is their home
   (not `write_gate.rs` itself, whose wording is deliberately unshared).

6. **`resolve_plan_details` per verb** *(refactor, M)* — one 389-line
   match filling a ten-`Option` `PlanDetails`; a per-verb enum and one
   function per verb, with `plan_extra` built by `json!`.

7. **Split `src/cli/mcp/tools.rs` by family** *(refactor, M)* — +610
   lines this cycle; the region fan-out and the logs/events tools are the
   first moves out.

8. **One platform-branch lookup** *(refactor, S)* — `envs.rs`
   `branch_state` and `aws::platform_lifecycle` both look the branch up;
   the second becomes "any state" with the deprecated/retired filter on
   top.

### Released

**0.50.1 (2026-12-19)**: `recent_logs` answers with partial rows and
`complete: false` instead of timing out over a wide window (a field
report from a production fleet); `url` and `serde_json` past this
month's advisories; `chrono`'s unmaintained notice accepted in
`deny.toml` until the move off it, which is next.

**0.50.0 (2026-11-13)**: ten features from the Fable review, as one
release: env health in `why`, platform lifecycle (EBL021), managed
updates, whole-DLQ redrive, rollback/abort/swap/scale on the CLI and
MCP, event cursor and `wait_for_env`, version retention (EBL022/023),
listener certificate expiry (EBL024), every region in one read, and an
EB-tail fallback for `recent_logs`. Two release reviews ran three
rounds; the fixes include a rollback that could redeploy a failed
version and a `:version-lifecycle` pin bypass.

**0.49.0 (2026-11-06)**: MCP writes can go out under a narrower role
(`mcp.role.*`), with `role=` and `session=` in the audit lines; redaction
covers EB's `EnvironmentVariables` template echo, reported from a Demo
read that leaked real values; `pin-utils` out of the build
(RUSTSEC-2026-0441). The per-push mutants verdict found seven survivors
on the diff before tagging; all now have tests.

**0.48.0 (2026-10-29)**: `freeze_fleet`, an MCP tool that declares a
persistent fleet freeze with no confirmation (on every server,
`--read-only` included); a confirm modal's pre-flight answers matched
to the modal that asked; the DLQ viewer no longer resurrects a message
a refresh read before it was removed; `lint --fix` re-reads the freeze
before each env. Breaking: `lint --fix --yes` exits `3` on a refusal.
Cleared by a three-agent release panel (all GO).

**0.47.1 (2026-10-24)**: rebuild without the AWS SDK's SigV4a signer,
which ebman never used and which carried `crypto-bigint` 0.5
(RUSTSEC-2026-0387, no fixed 0.5 release). It landed upstream after
0.47.0's CI and failed cargo-deny on the next push.

**0.47.0 (2026-10-24)**: a fleet freeze no session owns (`ebman freeze`
/ `ebman thaw`, one file per holder under `freeze.d/`, `freeze.json`
kept as a mirror for older readers); costs, Detail, forms, the DLQ
viewer, the pending panel, the saved cursor and terraform matched per
env rather than per name under `:region all`; every CLI subcommand
behind a testable body, with `--help` and a pinned exit-code table; and
the two release reviews' fixes. Breaking: MCP `fleet_cost` keys
`NAME@REGION`, `--help` exits 0, usage before refusal in `action
deploy` / `rollout`, `freeze::clear_marker_if_own` removed.

**0.46.2 (2026-10-23)**: lockfile-only rebuild for RUSTSEC-2026-0385
(`ctutils` 0.4.5, reached through the SDK's `digest`/`hmac`) and the
yanked `clipboard-win` 5.4.1. Both landed upstream after 0.46.1's CI
and failed cargo-deny on the next push.

**0.46.1 (2026-10-23)**: the header shows `+N` under `:region all`;
`:region NAME` and a config edit to `extra_regions` re-derive a running
fan-out; `:region all` with no extras says so and drops the REGION
column; Homebrew installs shell completions; the release workflow's
notes scan no longer dirties the checkout. Not live-checked against
real AWS before the tag; the fan-out paths are covered by tests only.

**0.46.0 (2026-10-22)**: firing alarms and the platform version on the
fleet view (and in `ebman envs` / `list_environments`); the App tab with
in-UI editing and discovery; writes, audit lines and Detail routed by
`EnvKey`, so a name in two regions is two envs. The first crates.io
publish failed on the new notes scan leaving `notes.md` in the checkout;
fixed in `release.yml` and re-run from `main`. Not live-checked against
real AWS before the tag.

**0.45.2 (2026-09-30)**: the MCP server instructions are one text,
pinned whole under Claude Code's 2048-character cut (longest 1693); the
long form is gone and its rules folded in. `requiresUserInteraction`
decided against (archived).

**0.45.1 (2026-09-30)**: MCP writes under Claude Code's auto mode. The
instructions now lead with a digest that survives Claude Code's
2048-character cut, and the allow-rule path was verified live on 2.1.285.
Open decisions from it are in BACKLOG.md (`requiresUserInteraction`, the
three copies of the guidance).

**0.45.0 (2026-09-25)** carries everything the window above marked done,
plus the release review's fixes: the lint assembly shared by every
surface (`lint::inputs` + `app::tui_lint`), coverage gaps that say what
could not be checked instead of reading clean, and the typed verb
vocabulary. Deferred review findings are open items in BACKLOG.md.

### Later — the remaining protection-levels stages

*Stages 1–4 and 4b are done (archived). Each stage must be
independently shippable and useful even if the next one never
happens; if that stops being true, the stage is wrong. Item 3 above
decides what stage 5 still is.*

5. ~~**Levels, and the decision type they need**~~ — **killed by
   evidence 2026-09-25** (see item 3 above); only the verb vocabulary
   survives, as item 3′. Kept below for the reasoning, and because the
   headless-CLI case is the one thing that would reopen it.

   *Original entry:*

   Named rungs over the decision function, per principal, effective
   level = minimum of matching entries.

   This now also carries what stage 4 deferred: `Decision { outcome,
   obligations, refusal }`, and the correlation id that ties a refusal
   to the retry that followed it. Both get real producers here —
   `guarded` is precisely "allow with an obligation" — so they can be
   built against a consumer rather than guessed at. pgman's shipped
   `Decision` (`wrap_in_tx`, `read_only_escape`) stays the evidence for
   the shape.

   ~~Requires the config parser to **fail closed**~~ — **done
   2026-09-09**, ahead of the levels themselves, because the fail-open
   was live: `safety.envs.prod = true`, `.readonly`, and a non-boolean
   value were each skipped in silence, leaving the env writeable while
   the operator believed it pinned. Now a line under `safety.` that
   cannot be acted on refuses every write, with the offending line named
   at startup and in the refusal. Five mutations CAUGHT.

   The levels inherit this: a typo'd level name refuses rather than
   granting the default.

   Ship with `ebman safety explain`, or the preset is unauditable and
   Principle 6 is violated by its own implementation.

6. **Extract the shared engine** *(architecture — only after 1–5 settle)*

   And treat pgman as a **migration**: it has a shipped engine, a
   different ladder shape (a per-category vector, not a scalar), and a
   config file with users. The open question is config compatibility,
   not adoption.

   **Do not start this early.** An engine extracted from one consumer is
   a guess about the second.

### Not scheduled

- **Refusing an implausibly fast answer.** `stage=asked` records how
  long a confirmation took, and a sub-second answer is not somebody
  reading a foreclosure line — headless `claude -p` auto-declines in
  well under the 22 seconds its whole session took, against minutes
  for a human on the same dialog. **Ruled 2026-09-20: record it, do
  not gate on it.**

  Two reasons, and the second decides it. A threshold does not stop
  anyone who means it — a client that auto-answers can sleep two
  seconds first, one line — so it catches only accidents, at the cost
  of refusing a fast human who already knows what a purge does. And
  the case measured is an auto-*decline*, which is fail-safe; the
  dangerous shape is an auto-*approve*, which no known client does. A
  magic number defending an unobserved threat while misfiring on
  observed behaviour is the wrong trade.

  This also keeps the design honest about its own limit: a false
  attestation is not detectable at the time, and latency does not
  change that — it makes it reviewable afterwards, which is the
  smaller and true claim.

  **What reopens it:** a client observed auto-*approving*. Then
  surface it in the result first (dispatch, but say "answered in
  180ms") and only gate if it proves common — at which point the
  threshold is chosen from the latency distribution already in the
  log, not guessed. That is the argument for logging now: it is what
  generates the evidence any gate would need.

- **Hierarchical resources.** Cedar's entity ancestry is the known
  answer; ebman's flat env/account pins do not need it. A namespaced
  tool would.
- **Time-based preconditions** (no Friday deploys). Wants a clock in the
  decision context, which is a testability question worth settling on
  its own.
- **A policy language.** Declining this remains the best decision in the
  design note.
