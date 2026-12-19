# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **Timestamps moved from `chrono` to `jiff`.** `chrono` is unmaintained
  (RUSTSEC-2026-0543) and is no longer in the shipped binary. Every
  timestamp ebman writes keeps its exact shape: audit lines, freeze
  records, the cost cache, deploy snapshots and JSON answers still say
  `2026-05-27T10:00:00+00:00`, with a fraction only when there is one,
  and everything written before still reads back. No public library
  item named a `chrono` type, so the API is unchanged.
- **Local times name their zone.** The four places that show local
  time (the Config tab's "updated", and the event, version and DLQ
  message detail views) end in the zone's abbreviation (`BST`, `CET`)
  where they showed the offset (`+01:00`). Drilling into
  a Health-tab event now shows its time in that same shape; it showed
  `2026-05-24 15:30:00.123 +01:00`.

## [0.50.1] - 2026-12-19

### Security

- **`url` 2.5.9 and `serde_json` 1.0.157.** Advisories published since
  0.50.0: a stack overflow in `Url::origin()` on nested `blob:` URLs
  (RUSTSEC-2026-0592), and in `serde_json` a stack overflow parsing
  untrusted input (RUSTSEC-2026-0650, which applies here: the MCP server
  parses what its client sends), `RawValue` skipping validation
  (RUSTSEC-2026-0649) and a non-UTF-8 error message (RUSTSEC-2026-0659).
  `serde` and `pin-project-lite` move off yanked versions. All within
  their existing ranges.
- **`chrono` is unmaintained (RUSTSEC-2026-0543).** An informational
  notice, with no vulnerability and no version to move to. It is
  accepted in `deny.toml` for this release; moving off `chrono` is the
  next piece of work.

### Fixed

- **MCP `recent_logs` returns what it has instead of timing out.** Over
  a wide window, an env's log groups were read one after another with
  only a page cap to stop them, so the call ran past ebman's own 30s
  tool limit and came back with nothing. The groups are now read four
  at a time, and finding and reading them stops 20s into the call,
  answering with the rows found and `complete: false`. When listing the
  groups alone takes that long, the error says to name one with
  `log_group`.

## [0.50.0] - 2026-11-13

### Added

- **`:why` and MCP `why` lead with the environment's own health.**
  Enhanced health's status and the causes behind the console's red
  banner ("38.0 % of the requests are failing with HTTP 5xx"), with the
  request rate, status-code mix and p50/p90/p99 latency over EB's last
  window. ebman read `DescribeEnvironmentHealth` before only for
  instance counts. An env with basic health reporting shows EB's reason
  instead; a figure EB did not report is left out, never shown as 0.
- **A platform branch AWS has deprecated or retired is marked.** From
  `ListPlatformBranches`: `(deprecated)` / `(retired)` beside the
  platform on the fleet row, `branch retired` in Detail's header, and
  `platform_lifecycle` in `ebman envs --json` and MCP
  `list_environments`. New lint rule **EBL021** (Warn deprecated, Error
  retired) in the TUI, `ebman lint` and MCP `lint`; a failed listing is
  reported as lost coverage. EBL008 said a newer version existed in the
  same branch; this says the branch itself is ending. The API gives the
  state, not a retirement date.
- **Managed platform updates: what is scheduled, what happened, and
  apply now.** `:managed-updates` and MCP `managed_updates` show what
  EB has scheduled for an env (and the window each runs in) and the
  last ten it ran, with each failure's type and reason.
  `:managed-apply ACTION_ID` and the MCP write verb
  `apply_managed_action` run a scheduled one now; the MCP plan refuses
  an id EB does not have scheduled, and the confirmation names EB's
  description of what it installs. Gated and audited like every write,
  with no undo (`:abort` stops one in flight).
- **A whole dead-letter queue can be redriven inside SQS.**
  `:dlq-redrive` and the MCP write verb `dlq_redrive` start SQS's
  message move task from a worker env's dead-letter queue back to its
  worker queue, so no message body passes through ebman however many
  there are. `:dlq-redrive status` and `worker_queues` (new `redrive`
  field) report its progress; `:dlq-redrive cancel` stops it. The MCP
  plan refuses an empty queue and one already being redriven. Audited
  with the task handle; no undo, since every message is processed
  again.
- **Rollback, abort, swap and scale on the CLI and MCP.** They were
  TUI-only, so the README's headline `:rollback` could not be scripted
  or proposed by an agent. `ebman action rollback|abort|swap|scale` and
  the MCP write verbs `rollback`, `abort_update`, `swap_cnames` and
  `scale`. A rollback takes `--to`/`to` or the first earlier version in
  the env's events, and audits as a `Deploy`; `abort_update` refuses an
  env that is not updating; a swap gates both environments and refuses
  two applications; scale bounds are checked (0 ≤ min ≤ max ≤ 10000).
  Abort, swap and scale now audit under one shared label on every
  surface (`AbortUpdate`, `SwapCnames`, `Scale`, the TUI's spellings).
- **Following a write, for agents.** MCP `recent_events` takes `since`
  (a window) and `min_severity`, passed to EB; the new read
  `wait_for_env` waits up to 25 seconds for an env to leave Updating,
  Launching or Terminating and says whether it settled. A `deploy` or
  `rollback` plan carries the pre-deploy lint the TUI's confirm runs:
  `lint.issues`, and `lint.not_run` for checks that could not run.
- **Application-version retention.** `:version-lifecycle` shows an
  application's retention policy, version count and the region's version
  quota, sets a max count or age (under the app's own service role) or
  turns retention off, and `undo` restores what the last change in this
  session replaced. New account-level lint rules in `ebman lint` and MCP
  `lint`: **EBL022** (an application keeping every version past 200)
  and **EBL023** (the region's versions at 80% of the quota, Warn; 95%,
  Error) — at the quota, a deploy that creates a version fails.
- **Listener certificate expiry.** `:listeners` lists each certificate
  an HTTPS listener serves with its expiry and ACM renewal state, and
  the new lint rule **EBL024** (TUI, `ebman lint`, MCP `lint`) warns at
  30 days and errors at 7, once expired, or when ACM's renewal failed. A
  certificate that cannot be read is reported as lost coverage.
- **Every region in one read.** `ebman envs --regions all|r1,r2` and a
  `regions` argument on MCP `list_environments`, `lint` and
  `recent_events`: `all` is the home region and the configured
  `extra_regions`. Each row names its region, and a region that does not
  answer is named (`regions_failed` on MCP; a warning and exit 1 from
  `ebman envs`, after the rest print) rather than dropped.
- **`recent_logs` without CloudWatch streaming.** For an env that
  streams no logs, MCP `recent_logs` falls back to EB's own tail of each
  instance (the same capture as the TUI's Logs tab, now one shared
  driver), split by log file. Every answer carries `source`
  (`cloudwatch` or `eb_tail`); tail lines have no timestamp, so the
  window does not apply.

### Changed

- **`ebman action` refuses a flag its verb does not take.** `rollback
  --version v2` used to ignore `--version` and roll back to whatever the
  events named; `deploy --to`, `restart --min` and the like were dropped
  the same way. Each is now a usage error (exit 2).
- **`:region all` order is the same everywhere.** `ebman envs --regions
  all` and MCP `regions: "all"` list the configured extra regions and the
  home region sorted, as `:region all` always has.

### Fixed

- **A rollback no longer picks a version that failed to deploy.** The
  target was the first event version that differed from the current one,
  and a failed deploy's events carry the version that failed: rolling
  back after a failed v3 left on v2 redeployed v3. The TUI's `:undo`
  fallback, `ebman action rollback` and MCP `rollback` now read only
  events saying a deploy or update succeeded, and refuse when there is
  none.
- **`:scale`, `:swap` and `:abort` refuse what the CLI and MCP refuse.**
  `:scale 20000` got past the 10,000-instance cap and `:swap` accepted
  the env itself; one set of checks now serves all three surfaces. (The
  CLI and MCP also refuse `abort` for an env with no update in flight;
  the TUI leaves that to EB, since its row's status can be a refresh
  old.)
- **`:dlq-redrive` refuses an empty dead-letter queue**, as MCP did, and
  `status` lists the recent move tasks rather than one.
- **The retiring-branch marker no longer answers for other regions.**
  Under `:region all` rows elsewhere were marked from the home region's
  branch listing.

- **Two lint rules suggested commands that do not exist.** EBL008
  (stale platform) named `:upgrade-platform` and EBL012 (Green with no
  healthy instances) named `:health`; they now name `:upgrade` and
  `:why`, and a test fails any rule that names a command ebman lacks.

### Security

- **`:batch-set-option` no longer writes a secret value to the audit
  log.** It recorded the value it set, so an env var such as a database
  URL set across a fleet went out to `notify_webhook` once per
  environment and showed in `ebman audit --json`. The value is now
  written `(redacted)` under the same rule as `get_option_settings`
  (env-var values and `DBPassword`), and `ebman audit` withholds one in
  lines written before this release. Single-environment `:set-option`
  never recorded a value. Rotate any secret set this way while a
  webhook was configured.

## [0.49.0] - 2026-11-06

### Security

- **`pin-utils` is out of the build (RUSTSEC-2026-0441, unmaintained).**
  It came in through the AWS SDK's `aws-smithy-http` and
  `aws-smithy-runtime`, whose newer releases dropped it; both moved
  within their compatible ranges, and `deny.toml` is unchanged.

### Added

- **MCP writes can go out under a narrower role**
  (`docs/design/assume-role-elevation.md`). `mcp.role.NAME.role_arn` /
  `.verbs` / `.source_profile` / `.external_id` map MCP write verbs to a
  role. The plan names the role and the confirmation says it; the role
  is assumed at confirm, after the operator's yes, for that write alone,
  as a 900-second session named `ebman-mcp-<client>-<plan>`, and the
  write's audit lines carry `role=` and `session=` so CloudTrail joins
  them. `dlq_undo` re-sends under its delete's session, so a role with
  `dlq_delete` needs `sqs:SendMessage` too. A verb may have a role in
  each account, and the plan takes the one in the environment's account
  (from its ARN, else the identity's): none there refuses
  (`rule=role_wrong_account`), as does an account ebman cannot tell
  (`rule=role_account_unknown`). A role that cannot be assumed, or whose
  session lands in another account or region, refuses the write
  (`rule=role_unassumable`, with `role=`, and `session=` once an
  AssumeRole went out); it is never sent as the base identity.
  `mcp.require_role = true` refuses a verb no role lists
  (`rule=no_role`). A config that cannot be acted on (a verb two roles
  in one account list, an unknown verb, a role with no verbs, a missing
  or malformed ARN) refuses every MCP write
  (`rule=role_config_unreadable`). MCP `doctor` names each role, what
  strict mode closes and what still goes out as the base identity, and
  its `standing_restrictions` count what the role config refuses. `docs/headless.md` has example trust and role
  policies. MCP only: the TUI and the CLI act as you.

### Changed

- **A freeze an agent declared says so.** `freeze_fleet` records the MCP
  client's name in the marker, so a refusal, `ebman freeze --status`
  and the TUI header (`agent freeze`) say an agent declared it rather
  than that you ran `ebman freeze`, and `ebman thaw` names what it
  lifted. The name is the client's own claim: direction overrides and
  control characters are replaced and it is cut at 64 characters.
- **Every freeze takes the same reason.** `ebman freeze`,
  `:freeze-deploys` and `:incident START` now refuse a reason that is
  not one line of at most 200 characters (control characters and
  direction overrides included), as `freeze_fleet` always did: the
  reason is shown wherever the freeze refuses a write. `ebman freeze`
  exits `2` and the TUI says why; nothing is frozen.
- **An agent cannot freeze again straight after you thaw.** For 30
  minutes after `ebman thaw` or `:thaw-deploys` lifts a persistent
  freeze, `freeze_fleet` refuses (an `incident` freeze too) and tells the
  agent to ask you; each try is audited `rule=thawed_recently`. `ebman
  thaw`, `ebman freeze --status` and MCP `doctor` say until when. Your
  own `ebman freeze` or `:freeze-deploys` ends the hold.

- **Every freeze declare is audited the same way.** `ebman freeze`,
  `:freeze-deploys`, `:incident START` and `freeze_fleet` each record
  `via=`, then their own fields, then `reason=` and `persistent=`;
  `:incident START` keeps `headline=` beside `reason=`.

### Fixed

- **Security: redaction missed EB's second copy of every env var.**
  `get_option_settings`, `drift`, `audit_log` and `set_option`'s plan
  withheld the values in `aws:elasticbeanstalk:application:environment`
  but served them in plain text in the `aws:cloudformation:template:parameter`
  `EnvironmentVariables` option, where EB echoes them all as one
  comma-joined `KEY=VALUE` string. That option is now redacted whole;
  the keys stay visible in the env-var namespace. If an agent has read
  option settings from an earlier version, treat the env-var values it
  saw as disclosed.
- Every audit line of one MCP write names the same profile and region,
  so `ebman audit` pairs them. The ask and decline lines wrote
  `profile=-` on a server started under `AWS_PROFILE` while its
  dispatch named the profile; an out-of-scope refusal named no profile;
  and a role-account refusal at plan time, a refusal of a `dlq_undo`,
  and a scope refusal at confirm resolved their region without the
  plan's client, which on an EC2 host answered `-`.
- `cargo test` no longer runs the deploy confirm's health-check probe,
  which sent a real `curl` to the test env's CNAME from the machine
  running the suite.

## [0.48.0] - 2026-10-29

### Added

- **`freeze_fleet`, an MCP tool that declares a fleet freeze.** An agent
  that sees a reason nobody should change the fleet (a bad deploy rolling
  out, an incident starting) can stop every ebman write, the TUI's and
  the CLI's included, in one step with no confirmation: it only takes
  writes away. It is the `ebman freeze` freeze, persistent until you run
  `ebman thaw`, and nothing on the MCP surface lifts it. It needs a
  one-line reason of at most 200 characters, leaves a standing
  `ebman freeze` as you declared it, is on every server, `--read-only`
  included, does nothing on a demo server, and is audited `FreezeDeploys` (or `IncidentStart`)
  with `via=mcp` and the client's name, POSTed to `notify_webhook` from a
  read-only server too.

### Fixed

- **A confirm modal no longer shows a closed modal's pre-flight.** Its
  impact count, recent events, deploy preview, health-check probe,
  unavailability line and lint were matched to their answer by env
  alone, so reopening `:deploy` on the same env with another label
  could show the first label's preview, and a failed second fetch left
  it there. Each answer now lands only in the modal that asked for it.
- **The DLQ viewer no longer brings back a message you just deleted.**
  A refresh still in flight when a delete, resend or purge landed
  answered with the page it read before, and the message reappeared with
  a receipt handle AWS rejects. The viewer now drops what it removed
  from that page, and a purge drops the page. An older refresh of the
  same queue landing after a newer one is dropped too.
- **A freeze declared during `ebman lint --fix --yes` stops the envs
  after it.** The freeze was read once, before the run, so a long
  multi-region fix pass went on changing every env after an incident
  was declared, where an MCP write re-checks after its approval and a
  rollout between regions. It is now read before each env's fix, by the
  shared write gate: each env it stops is refused, named on stderr and
  audited `stage=refused` with that env as the target, the envs before it
  stay fixed, and the run carries on linting. A run frozen from the start
  still refuses up front, without AWS.
- With an unreadable safety config and a freeze, `lint --fix` reports
  the config, as every other write path does; the up-front check
  hard-coded "frozen" and skipped the gate's order.
- **Breaking:** `lint --fix --yes` exits `3` when it refused an env (a
  pin, or that freeze), as `docs/headless.md` and
  `docs/safety-and-privacy.md` already said and every other refused
  write does. It exited `1`, the code for a failed dispatch. A failed
  dispatch or an incomplete run still exits `1`, and outranks a refusal.
  Only an env with a fix to set is refused: a pinned env whose findings
  are all manual is not refused, audited or counted, so a daily
  `--fix --yes` over a permanently pinned env does not exit `3` for a
  write that was never going to happen.
- `lint --fix --quiet` prints a refused env's reason, as it prints a
  failed dispatch: the refusal exits non-zero, and `--quiet` dropped the
  only line saying why.
- A freeze refusal names the env, as every other refusal from the CLI
  gate does (`refusing ENV — fleet freeze active …`); MCP's refusal text
  carries the name too.

## [0.47.1] - 2026-10-24

### Security

- **`crypto-bigint` is no longer in the binary (RUSTSEC-2026-0387,**
  timing variability in operations meant to be constant-time). It came
  in through the AWS SDK's SigV4a signer, whose newest release still
  requires the affected 0.5 line. ebman never signs with SigV4a — its
  S3 writes go to the regional bucket EB's `CreateStorageLocation`
  names, never a Multi-Region Access Point, and STS is plain SigV4 — so
  the `sigv4a` features that came along with the SDK defaults are off,
  taking `crypto-bigint`, `p256`, `ecdsa` and their dependencies out.

## [0.47.0] - 2026-10-24

### Added

- **`ebman freeze [--incident] [REASON…]` and `ebman thaw`: a fleet
  freeze no session owns.** `:freeze-deploys` and `:incident START`
  last as long as the TUI that declared them, so quitting it or losing
  the SSH connection lifted a freeze mid-incident, and nothing without a
  TUI could declare one. `ebman freeze` holds until `ebman thaw` (or
  `:thaw-deploys`); `--status` says what is in force. And a TUI freeze
  that ends with its session is now said rather than swallowed: for a
  day the TUI shows it on startup, `ebman freeze --status` prints it,
  and MCP `doctor` reports it.

### Changed

- **Breaking: every subcommand answers `--help` / `-h`** with its
  usage and exits `0`. They all rejected it as an unknown flag (exit `2`), and
  `ebman ctl --help` tried the control socket. `docs/headless.md` gains
  a per-subcommand exit-code table, which now includes `ebman action`'s
  `4` (wait-for-green timed out) and `5` (auto-rollback fired). Each
  help block's exit codes are pinned to that table.
- **`ebman lint`'s cycle reports instead of printing.** Its warnings,
  fix plan and fix results are typed notes the run renders, with the
  same text, streams and `--quiet` / `--json` behaviour, so each is
  now asserted by a test.
- **Breaking: MCP `fleet_cost` keys `by_env` as `NAME@REGION`** instead
  of the bare name, as one name can be an env in two regions. A client
  reading `by_env["api-prod"]` must read `by_env["api-prod@eu-west-2"]`;
  the write tools take the two parts as `env` and `region`.
- **Breaking: `ebman action rollout` and `ebman action deploy` report a
  usage error before the safety check.** A missing `--version`, a bad
  `--wait-for-green` / `--auto-rollback` / `--staggered` duration or a
  conflicting flag pair on a frozen or pinned fleet now exits `2`
  (usage) where it exited `3` (refused) and wrote a refusal line; with
  no credentials, a malformed deploy now reports the usage error (`2`)
  rather than a credential failure (`1`).
- **CLI failures name their subcommand.** An unreadable audit log, an
  AWS client that cannot be built or an env listing that fails printed
  `Error: …`; it now reads `ebman <subcommand>: …`, with the same exit
  `1`.

### Removed

- **Breaking (library only): `ebman::freeze::clear_marker_if_own`.** A
  freeze is now one file per holder under `freeze.d/`, owned by the
  crate-internal `FreezeStore`, and a TUI session clears its own holder
  on exit. Found by `cargo semver-checks` against 0.46.2; no dependency
  in the public API changed major (tokio 1.53 → 1.54 is the only bump).

### Fixed

- **The stale-platform sign follows the env, not its name.** Under
  `:region all` two same-named envs on different platform versions
  shared one answer, so the twin on the current platform could be
  tinted stale and offered an upgrade in Detail.
- **The cursor comes back on the env it was on.** `state.toml` saved
  the selected env's name, so a session that ended on the eu-west-2
  twin reopened on the home one. It now saves `REGION/NAME`; a bare
  name from an older file still restores by name.
- **The pending-actions panel stamps the row a result belongs to.** It
  matched a result to a row by label and env name, so the same action
  in flight on two same-named envs could mark the wrong one done, and an
  auto-rollback's row (pushed as "Auto-rollback", answered as a Deploy)
  never completed at all. Each row now has an id its result carries.
- **Costs are per env, not per name.** Cost Explorer is account-wide
  and was grouped by the env-name tag alone, so same-named envs in two
  regions showed one summed cost on both rows, in Detail, in `:why` and
  in `:fleet-cost`. It now groups by tag and region. A cost cache
  written by 0.46.2 or earlier reads as stale, so `:cost on` refetches,
  and keeps retrying on `:cost on` until a walk succeeds. Spend Cost
  Explorer files under no region (`global`, `NoRegion`) goes to the env
  when one region holds that name, and is not guessed at between twins.
  Spend filed under a Local Zone (`us-west-2-lax-1a`) counts toward its
  parent region.
- **Detail's tabs show the latest answer, not the last to arrive.**
  Events, instances, queues, tags and env vars were bare loading flags,
  so two `^R`s in a row could land the older answer over the newer and
  clear the loading state while the newer was still out. Each now
  settles by ticket, as the Metrics and App tabs already did, and so
  does the Logs tab's tail: a `^R` mid-tail no longer lets the first
  tail's answer replace the second's.
- **An MCP approval at the end of the ask window still dispatches in
  full.** `confirm_action`'s five minutes covered the ask and the
  dispatch together, so an approval near the end left about 20 seconds
  for the writes; a DLQ batch could be cut off after its deletes went
  out, with no completed audit lines and "timed out" told to the agent.
  The dispatch now gets the usual 30 seconds after the ask's window.
- **Terraform state is matched to envs by region, not just name.** A
  tfstate resource's `arn` names its region, so under `:region all` the
  other region's same-named env was badged terraform-managed and
  `:drift` (and `ebman drift`, MCP `drift`) diffed this resource against
  it. A resource with no `arn` still matches by name.
- **A form takes only its own env's pre-fill and options.** The
  option-settings forms (`:capacity` and the rest), the subnet and
  security-group pickers and `:listener-edit`'s certificates matched
  their answer by env name, so under `:region all` a form closed on one
  twin and opened on the other could be filled with the first one's
  settings, or offered subnets and certificates from the wrong region,
  and Submit would write them.
- **The DLQ viewer takes only its own env's write results.** A purge,
  delete, resend or replay result was matched by env name, so a
  same-named env's late purge cleared this viewer's list and reported
  "DLQ purged" for the wrong env.
- **The header's "Last" refresh reads in human units** (`2m ago`,
  `2d ago`), and the demo's is when the demo started: it showed
  `Last: 10720501s ago`, counted from the fixture's clock.
- **A write's result no longer closes what the operator has open.**
  Every action result closed the action flow and reset the mode, so an
  unattended one (an auto-rollback, a batch member) arriving while the
  operator was in a form or an overlay threw them out of it, leaving
  the form behind with no way to see it.
- **A parallel rollout checks the freeze before its first wave.**
  `ebman action rollout --parallel` re-read the freeze only after each
  region finished, so a freeze declared during the pre-flight still
  reached every region of the first wave — all of them without
  `--max-concurrency`. The sequential path already checked before every
  region.
- **`ebman action rollout --json` is JSON when a freeze stops it before
  any region.** Each skipped row was written with a leading comma, so a
  run halted before its first region printed `"regions":[,{…}]`.
- **A rollout a freeze halted audits the regions it stopped.** It
  wrote the regions that ran and nothing for the rest; each one the
  freeze stopped is now a `stage=refused` line under its own region, so
  the log and the webhook see what never ran.
- **A tag or env-var write refreshes the Detail of the env written.**
  Under `:region all` it refreshed a same-named env's Detail in another
  region instead.
- **`ebman audit replay` refusals reach the notification webhook.** The
  webhook was wired only once the safety check had passed, so a replay
  refused by a pin or a freeze was audited locally and never notified.
- **`--auto-rollback` audits the rollback's completion.** It wrote the
  rollback's `dispatched` line and never its `completed`, which the log
  reads as a write that died mid-way.
- **A TUI honours another TUI's freeze.** The TUI's write gate read
  only its own session's freeze, so a second TUI could deploy through
  the first one's `:incident START`. It now reads the marker every
  surface reads, refuses with the holder's name, and shows
  `WRITES FROZEN` in the header.

## [0.46.2] - 2026-10-23

### Changed

- **`clipboard-win` 5.4.3**, replacing the yanked 5.4.1. Windows only;
  no released binary contained it.

### Security

- **`ctutils` 0.4.5, for RUSTSEC-2026-0385** (non-constant-time mask
  generation and `u128` comparisons). It reaches the binary through
  `digest`/`hmac`, which the AWS SDK signs requests with. The exposure
  is a timing side channel on the operator's own machine; 0.46.1's
  binaries carry 0.4.2.

## [0.46.1] - 2026-10-22

### Fixed

- **The header says when `:region all` lists more than the home
  region.** Its Region field named the home region in every mode, so a
  fan-out read as a single-region session. It now reads
  `us-west-1 +2`, the home region and two others.
- **`:region NAME` while fanned out lists the new home region.** The
  switch kept the fan-out list derived from the old home region, so the
  header could name a region whose envs were not listed. Any context
  switch under `:region all` now derives the list again, as
  `extra_regions` plus the new home region; a switch outside a fan-out
  stays single-region.
- **`:region all` with no `extra_regions` says there is nothing to
  add.** It reported "fanning across 1 regions" and listed exactly what
  single-region mode did; the status line now names the home region and
  points at `extra_regions` in `config.toml`. With nothing added, the
  table no longer shows a REGION column repeating the home region on
  every row.
- **A config edit to `extra_regions` reaches a running `:region all`.**
  The fan-out kept the regions it started with until `:region all` was
  run again; it now lists the new set on the next refresh.
- **Homebrew installs shell completions** for bash, zsh and fish, so
  `ebman --re<Tab>` completes `--read-only`. The formula installed the
  binary only. Shipped to 0.46.0 installs as formula revision 1.
- **The release workflow's crates.io publish no longer fails on its own
  notes check**, which left a file in the checkout that `cargo publish`
  refused. 0.46.0 was published by re-running it.

## [0.46.0] - 2026-10-22

### Added

- **The fleet view shows firing CloudWatch alarms.** An env with an
  alarm in ALARM state looked healthy on the main screen: EB health
  stays Green through most alarms, and alarms were fetched only when an
  env was opened. Each refresh now asks every region the fleet spans
  for its firing alarms (one `DescribeAlarms`, filtered by CloudWatch)
  and assigns them by the same rule as the Health and App tabs
  (`alarm_dimensions`, `app.ENV.alarm_prefix`). A new ALARM column
  shows `⚑N` (`A` with `icons = "ascii"`), is never dropped on a narrow
  terminal, and the row is tinted at least yellow. A failed check keeps the last known count and shows `?`
  rather than reading as no alarms. It does not ring the bell.
  `ebman envs` (an ALARMS column; `-` none, `?` unknown) and its
  `--json`, and so MCP `list_environments`, carry the same as
  `firing_alarms`: the names, or `null` when the check failed. A
  failed check leaves the listing and its exit status alone, with a
  warning on stderr.
  A hand edit to `alarm_prefix` or `alarm_dimensions` reaches the fleet
  view on the next refresh, and `alarm_dimensions` now applies without
  a restart everywhere, MCP included.
- **The PLATFORM column shows EB's platform version** after the
  family (`Node.js 20 6.1.0`), from the solution stack or a custom
  platform's ARN. On a narrow terminal it now outlasts TIER. `ebman
  envs` shows it the same way, and its `--json` (and MCP
  `list_environments`) adds `platform_version`.
- **An App tab in the Detail view: your own metrics, per environment.**
  Name a CloudWatch namespace and metrics under `app.ENV.*` in
  `config.toml` and the tab shows each as a row: latest value, unit, a
  sparkline over the Metrics tab's range, and the value per instance
  when `app.ENV.instance_dimension` is set. `app.ENV.threshold.LABEL`
  colours a value past its warn or critical level, and a value more
  than five minutes old is marked `stale` with its age. RDS instances and
  ElastiCache nodes named in `app.ENV.rds` / `app.ENV.elasticache` get a
  row each (CPU, connections, memory, replica lag or evictions), from
  the same CloudWatch call. Every env's tab, configured or not, lists
  its instances with enhanced health's last window: requests per
  second, p99 latency, 4xx/5xx share and CPU, and an alarm line naming
  any alarm in ALARM. `app.ENV.alarm_prefix` makes alarms whose name
  starts with it the env's as well, on every surface (Health, `:why`,
  `:alarms`, MCP `why`). `app.ENV.log_group` adds top errors: a Logs
  Insights count of ERROR lines by `app.ENV.error_fingerprint` over the
  last 15 minutes, run on `^R` and when the tab opens (reopening it
  keeps an answer under five minutes old), never on the auto-refresh
  tick. The MCP
  `app_metrics` tool returns the same data for agents, reading the
  `app.` lines on each call so an edit needs no server restart; its top
  errors are raw log text and are not redacted. An env with no
  config needs no setup to start: its App tab lists what discovery
  found and previews the resources an env variable names, unsaved.
  `e` on the tab
  edits its config in a form pre-filled by discovery (from the env's
  own log groups, env-var endpoints, alarm names and metrics; RDS is
  offered, never assumed), and hand edits to its `app.` lines apply
  without a restart. A config line that
  cannot be applied is shown on the tab, not skipped, and kept on
  `:settings` save. See `docs/configuration.md`.

### Changed

- **`ebman.log` rotates at startup.** Past 10 MB it moves to
  `ebman.log.1` when ebman next starts, three old files kept, still
  0600; a long-running process grows it until then. It grew without bound,
  though the docs said it rotated.
- **Alarms are listed ALARM first, then INSUFFICIENT_DATA, then OK, by
  name, everywhere.** `:alarms` and the MCP `why` tool listed them in
  API order.
- **`icons = "ascii"` panel chrome is ascii.** Panel borders, the
  cursor marker and field separators now come from tb-tui-common 0.2.2:
  square corners, `>` and `|`. Unicode and Powerline render as before.
- **Pre-deploy snapshots are kept per region.** `state.toml` now saves
  them as `deploy_snapshot.REGION/NAME`. Ones saved by an earlier
  version name no region, so they are dropped once on upgrade rather
  than guessed at; `:rollback` falls back to the env's event history
  for those, as it does for any env without a snapshot. Auto-rollback
  and wait-for-Green watchdogs likewise follow the env in the region
  they were armed in, not a same-named env elsewhere.

### Fixed

- **A command typed in Detail acts on the env Detail shows.** Detail
  can outlive its row's place in the table: when a refresh dropped the
  env (its region failed a fan-out tick, or it terminated), the cursor
  landed on another row, and about thirty commands and the Config tab's
  edits wrote to that env, checked its pins and audited it. They act on
  Detail's env. `:env-edit` likewise applies the edit to the env whose
  vars it opened, not the one on screen when the editor closes, and
  `:undo` reverses the change on the env it was made to, including one
  the current filter hides.
- **SSM sessions open in their env's region.** `aws ssm start-session`
  was always given the home region, so an instance of an env in another
  region was not found, and the audit line named the wrong region. The `:ssh` instance picker now honours read-only, pins and the deploy
  freeze, as `:ssh ID` and Detail's `s` did.
- **Detail and the confirm modal drop another region's answers.** Close
  Detail on `api@us-east-1`, open it on `api@eu-west-1`, and the first
  env's late events, instances, tags and logs filled the second's view;
  the confirm modal's preview, dry run and lint had the same gap.
- **A write's completion is audited across a context switch.** Switching
  `:region`, `:profile` or `:account` while a write was in flight left
  its audit line `dispatched` with no completion.
- **A write stopped at dispatch by a pin set after the confirm** is now
  audited as refused, like every other refusal.
- **The apps action menu acts on the envs it listed when it opened**,
  not on whatever envs of that name exist when it dispatches.
- **The `:why` title reads the health of the env it opened on**, not of a
  same-named env in another region.
- **The App tab editor saves a metric whose name contains `;`.** It
  refused to save that env's config at all.
- **App-tab discovery does not report a failure for an env it cannot
  place** (no row and no Detail snapshot); it does not start.
- **Commands that type an env name pick the right region.** Under
  `:region all`, `:promote-env`, `:diff`, `:config-diff`, `:drift` and
  `:lint` took the first row with that name, so with `api-prod` in two
  regions they could promote, compare or check the wrong one. A name
  listed in two regions is now refused with both regions named;
  `NAME@REGION` (`api-prod@eu-west-2`) picks one. `:swap` and the action
  menu's swap picker only offer envs in the selected env's region, since
  EB swaps CNAMEs within one region. `:config-diff` fetches each side
  from its own row's region.
- **`:set-option`-style writes and `:ssm-run` audit their completion in
  the row's region.** Under `:region all` their dispatch line and the
  write itself used the row's region, but the completion line named the
  home one, so the pair read as an action that started in one region
  and finished in another.
- **A write to an environment whose name is in two regions goes to the
  one it was aimed at.** Under `:region all`, writes found their
  environment by name and took the first match, so with `api-prod` in
  two regions a restart, a deploy or an unattended auto-rollback aimed
  at one could reach the other. Every write, its audit lines and its
  refusals now carry the region of the row it was started on: confirm
  modals, batches, forms, the DLQ viewer, `:undo`, the deploy watchdogs,
  alarms, templates and the log tail. Reads that named an env the same
  way (`:alarms`, `:lineage`, `:changes`, the events panel, the confirm
  modal's preview and lint) read from that region too.
- **Application-level work goes to the region it is about.**
  `:delete-version` deleted from whichever region's copy of the
  application sorted first; it uses the selected row's region, and the
  `:versions` list it refreshes afterwards is fetched from there (it was
  fetched from home). Templates picked in `:saved-configs`, and the
  latest version shown beside each application, come from the home
  region, where the application catalogue is listed, rather than from
  another region's copy. `:config-delete APP` uses the selected row's
  region when that row is in `APP`, else home.
- **Two environments with the same name in two regions are two rows.**
  Under `:region all`, DLQ depth, instance counts, health history (TREND),
  the newly-Red marker and the red-transition audit line were kept by
  name, so whichever region answered last decided both rows: a quiet
  region could erase the other's backlog, and one going Red beside a
  Green twin could be missed. They are kept by region and name.
- **A throttled instance-count check keeps the last counts**, marked
  `?`, instead of blanking the INST cell; an env that leaves the fleet
  drops its DLQ depth, as it already did its alarms; and an older
  refresh's late answer no longer overwrites a newer one.
- **`:cols hide` accepts INST, REGION and COST.** Its list of columns
  never learned them, so they could not be hidden.
- **The App tab editor writes a value back the way it was read.** It
  trimmed an alarm prefix and an error fingerprint the parser takes
  literally, and quoted a value containing `"#` into a form that reads as
  an inline comment. A namespace, instance dimension or log group is now
  read trimmed, as the editor writes it, and a blank one is an error.
- **The Metrics tab drops a superseded answer by request**, not by its
  range: a range changed and changed back, or `^R` twice, could land an
  older answer over a newer one and stop the loading indicator early.
- **On a narrow terminal PLATFORM is dropped rather than
  clipped.** With the version added it clipped to `↑ Node.js 2`, which
  reads as another runtime; it now needs 18 columns, and the ↑ leads.
- **`:config-diff-local` reads a saved config containing `K: {}`.** The
  old YAML parser rejected an inline empty mapping and failed the whole
  file; it now diffs as `{}`. A tagged value (`!tag value`) keeps its
  tag, so two differently-tagged values no longer diff as identical.

### Security

- **Advisories cleared.** rustls 0.23.46 (RUSTSEC-2026-0346 to 0349);
  the AWS SDK's deprecated rustls 0.21 HTTPS client is no longer
  compiled in; `serde_yml` is replaced by `noyalib`
  (RUSTSEC-2026-0333, and the RUSTSEC-2025-0068 waiver is gone).

## [0.45.2] - 2026-09-30

### Changed

- **The MCP server instructions are one short text, whole on every
  client.** Claude Code shows an agent only the first 2048 characters of
  them; 0.45.1 put a must-know digest in front of a long form that ran
  to ~5.5k characters, most of it never seen there and all of it to be
  kept in step with the digest and `doctor`. The long form is gone: the
  instructions are one rule per line, at most ~1.7k characters on any
  combination of grant and client, and now include the three rules only
  the long form had — surface a plan in a line rather than re-arguing
  it, a granted verb you cannot see usually means the client needs a
  restart, and read the tool CAVEATS. `doctor` still carries the full
  host-denial remedy, uncut. A test fails the build if the text outgrows
  the cut.

## [0.45.1] - 2026-09-30

### Fixed

- **A write refused by Claude Code's auto mode is now explained, and
  `mcp setup` names the rule that hands the decision to ebman.** Auto
  mode (Claude Code's default starting mode in recent versions) can
  refuse `confirm_action` before ebman can put the confirmation to you:
  you saw no dialog, and the agent saw only a generic denial. `ebman mcp
  setup` now prints the `permissions.allow` entry
  (`"mcp__ebman__confirm_action"`, named after the server you
  registered), and says when not to add it. The agent is told that such
  a denial never reached ebman, not to work around it with the AWS CLI,
  and what to tell you; `doctor` carries the full remedy. Checked on
  Claude Code 2.1.285 in auto mode: with the rule, `confirm_action`
  reaches ebman and Claude Code shows you the confirmation; left
  unanswered, it times out and nothing is dispatched.

- **The server instructions lead with what an agent must act on.**
  Claude Code shows an agent only the first 2048 characters of them.
  Since 0.42, on every client that can ask — Claude Code's own — the
  "call `doctor` first" pointer and the list of what this surface does
  not expose were past that cut, and so was the auto-mode note above. A
  short must-know digest now comes first on every combination of grant
  and client: the grant, telling you once when writes opened on their
  own, a decline being final, what a host denial means, the one thing
  this surface lacks (a live log tail), and `doctor`. The full text
  follows for clients that show it.

## [0.45.0] - 2026-09-25

### Changed

- **Every surface now writes one audit spelling per verb.** A restart is
  `RestartAppServer` and an option write is `SetOption`, from the TUI,
  the CLI and MCP alike. Before, MCP wrote a restart as `Restart`, and
  TUI forms and deploys wrote option changes as `UpdateOptionSettings`.
  **If you filter the audit log by name, new lines use the new
  spellings;** `ebman audit --action` matches either spelling, so old
  and new lines are found together. An MCP restart plan's `action`
  field now reads `RestartAppServer` too.

### Fixed

- **`ebman explain` evaluates a rule the way `ebman lint` does.** It
  fetched option settings alone and built its own lint context, so
  EBL010, EBL012, EBL018 and EBL020 could never fire through it, and a
  failed fetch read as "no env in scope has issue" (exit 3). It now uses
  the shared assembly, and exits 1 when the rule could not be evaluated
  for some env — EBL008 included: a failed platform listing was a
  warning followed by the clean exit 3.

- **`ebman audit --action RestartAppServer` finds MCP restarts too.**
  Surfaces spell some verbs differently in the audit log — MCP writes
  `Restart` where the TUI and CLI write `RestartAppServer`, and option
  writes are `SetOption` or `UpdateOptionSettings` depending on where
  they came from — and the filter matched exactly, so a search by one
  spelling silently missed the other. Either spelling now finds both.
  What is on disk is unchanged.

- **A pre-deploy lint that could not run now says so in the confirm
  modal.** A failed option fetch — or an unreachable client — became an
  empty issue list, and an empty list renders as nothing, which is also
  how a clean env renders: "could not check" looked like "checked,
  clean" at the moment of the write. The modal now lists the checks that
  could not run, with the reason — including a single rule that lost its
  input: a denied tag fetch (EBL010) or health fetch (EBL012) was
  dropped the same way, when either rule could otherwise have fired, and
  so were the TUI-cached inputs described under `:explain` below.

- **The TUI's `:lint` no longer shows "✓ No issues found" over checks
  that did not run.** It had its own copy of the lint assembly, which
  dropped tag and health failures in silence and never ran the EBL020 /
  EBL018 probes — so the same env linted differently in the TUI and in
  `ebman lint`. It now uses the shared assembly and lists any check that
  could not run.

- **`:explain EBL010` no longer reports missing tags it never read.**
  Its own copy of the lint assembly flattened a failed tag fetch into
  "no tags", so EBL010 fired for every required tag; a failed fetch of
  any other input read as "doesn't fire". `:explain` now uses the same
  assembly as `ebman lint` and the MCP tool, and says when a rule could
  not be evaluated. That covers the two inputs the TUI takes from its
  caches rather than fetching, in `:lint`, `:explain` and the confirm
  modal alike: EBL008 before the platform list has loaded, or naming the
  failure when it could not be fetched; and EBL011 for a worker whose
  queue has not been checked yet, or whose last check failed — lint no
  longer judges on the depth kept from before the failure. The TUI's
  platform list is fetched for the home region only, so under a
  multi-region fan-out an env elsewhere reports EBL008 as not evaluated
  rather than being judged against another region's catalogue.

- **A red transition is audited under the environment's own region.**
  Under a multi-region fan-out the line — which operators wire their own
  notifiers off — carried the home region instead.

- **`lint --fix` audit lines named a region that does not exist.**
  Without `--regions`, every fix — and every refusal of one — was
  recorded as `region=default`. They now carry the region the client
  actually ran in.

- **`:readonly off` is now audited.** It re-enables every destructive
  action in the session and left no trace — so `--read-only`, advertised
  as the audit-friendly posture, could be undone in one keystroke with
  nothing in the log. Each change is now recorded as `stage=event
  kind=read_only state=on|off`.

- **`ebman mcp setup` and `--help` no longer describe a bare MCP
  registration as read-only.** Both said "reads only by default" beside
  `claude mcp add ebman -- ebman mcp serve` — which, on any client that
  can ask the operator (Claude Code can), serves every write verb,
  `terminate` and `dlq_purge` included. They now say so, and print the
  `--read-only` form for anyone who wanted what the old text promised.
  The README no longer claims a confirmation is a person's answer:
  ebman cannot tell an operator from a client answering for itself.

- **CLI and MCP errors now name what AWS refused, as the TUI's do.**
  0.44.0 made AWS failures carry the service's own sentence, but only
  the TUI could see it: the operation name sat in its own outer layer,
  so every CLI and MCP site that printed an error plainly — about sixty
  — showed `DeleteMessage failed` and nothing else, and the audit
  `err=` field recorded the same. The error's plain text is now the
  whole story: `DeleteMessage failed: AccessDenied: User is not
  authorized to perform sqs:DeleteMessage (request id …)` — and for a
  failure that never reached AWS (a timeout, an expired SSO session),
  the cause the SDK reported, such as "unable to load credentials".

- **`lint` and `drift` with `--env NAME --regions a,b` exited 0 when
  NAME existed in no region.** Each region warned "not in region —
  skipping" (silenced by `--quiet`) and nothing checked afterwards that
  NAME had turned up anywhere, so a typo passed a multi-region CI gate
  with "No issues found". It is now a usage error (exit 2), as it
  always was for one region — unless a region could not be listed, when
  the run is degraded (exit 1) instead, because NAME may be there.

- **The MCP `lint` tool reported clean when EBL008 or EBL015 could not
  run.** A failed stack listing became an empty map under a comment
  claiming "same tolerance as the CLI path", false since 0.44; a failed
  EBL015 pass was dropped by `if let Ok`. Both — and per-branch EBL015
  failures — now appear in `skipped_envs`, where the tool description
  tells agents to look. The undocumented `warnings` array that carried
  per-branch failures is gone; they are in `skipped_envs` with the rest.
  In the CLI and MCP alike, a failed stack listing no longer degrades a
  run when EBL008 is disabled, or when no env in scope is on a versioned
  platform (a custom platform has nothing for EBL008 to compare). A
  failed listing is one line for the run — one `skipped_envs` entry, one
  degrade reason naming the region — not one per env. Every
  `skipped_envs` entry now carries
  the `aws sso login` fix when the failure in it was an expired session;
  the per-env coverage warnings and per-branch EBL015 warnings carried
  the raw SDK error.

- **`lint` no longer passes clean when it could not check tags or
  instance health.** A failed `ListTagsForResource` (EBL010) or
  `DescribeEnvironmentHealth` (EBL012) was turned into a silent skip, so
  an IAM denial or throttling exited 0 and `--baseline` adopted the run
  — contradicting the documented "exits 1 when a check could not run".
  Both now degrade the run and name the call, in the CLI and in the MCP
  `lint` tool's `skipped_envs`. Only when the rule could actually have
  fired: EBL010 needs `required_tags`, and EBL012 needs a Ready/Green
  env on enhanced health — `DescribeEnvironmentHealth` is unavailable on
  basic health by design, and treating that as a failure would degrade
  every run on an ordinary configuration.

- **MCP `dlq_undo` could restore the same message repeatedly, and left
  no trace.** It restored from a copy of the held message and never
  removed the original, so calling it N times with one id enqueued N
  copies. The restore — a real `SendMessage` — wrote no audit line, and
  it used the undo call's own profile and region rather than the
  delete's. Each held message is now restored at most once, to where it
  was deleted from; a failed or interrupted restore (the tool timeout
  firing mid-send) keeps it recoverable for the rest of its window — and
  a restore that fails after the window closed says the message is no
  longer held, rather than implying a retry will work; and both halves
  are audited as `action=dlq-undo`.

- **An MCP `dlq_resend` could put the message straight back into the
  dead-letter queue.** The main queue was derived by stripping a `-dlq`
  suffix from the DLQ's url, falling back to the DLQ url itself when
  there was none. EB's own auto-created pair is named
  `…-AWSEBWorkerQueue-…` / `…-AWSEBWorkerDeadLetterQueue-…`, so for
  those the resend re-enqueued the message into the DLQ, deleted the
  original and reported success — the work never reached the worker.
  The resend now goes to the main queue EB reports, as the TUI's always
  did, and is refused at plan time when there isn't one.

- **A partly-failed EBL015 pass no longer exits clean.** When
  `DescribePlatformVersion` failed for one custom-platform branch, the
  branch was skipped with a warning printed to stderr behind `!quiet`
  and nothing else: the cycle stayed undegraded, so `ebman lint` exited
  0, `--watch` did not page, and `--baseline` snapshotted a run whose
  stale-platform check never ran for that branch. `--quiet` erased the
  only evidence it had happened at all.

  Those warnings now go through `CycleReport::degrade`, like every
  other incomplete-coverage reason in the cycle, and name the branch
  and the call that failed.

  This is the same defect 0.44.0 fixed for a *whole* failed EBL015 pass,
  one level down and twenty lines away in the same function: the
  whole-pass path was repaired, the per-branch path beside it was not.
  `every_degrade_goes_through_the_helper` cannot see this class — it
  checks that sites which do degrade use the helper, and is blind to a
  site that should and does not.

## [0.44.0] - 2026-09-22

### Changed

- **A worker environment with no dead-letter queue no longer fails
  discovery.** `describe_worker_queues` derives a `<main>-dlq` name and
  treats "that queue does not exist" as the answer *no DLQ* rather than
  as an error. That swallow was written in 0.29 and, against real AWS,
  never worked: it substring-matched a rendered error chain for
  `NonExistentQueue`, and the SDK's typed `QueueDoesNotExist` variant
  does not render its own wire code. The tests passed because their
  fixtures built the error a different way — producing a variant whose
  rendering *does* contain the code — so the fixture and production
  disagreed about the shape and the test agreed with the fixture.

  Surfaced by the error-context work below, which put the code into the
  chain and made the old check start matching. It now reads the code
  directly instead of searching text, and is tested against the variant
  SQS actually returns.

  Worker envs whose derived DLQ name doesn't exist will stop reporting
  a discovery failure and start reporting `dlq_stats: null` with the
  url still present — which is what the MCP `worker_queues` tool has
  documented all along.

### Fixed

- **Every AWS error said what failed and not why.** `SdkError`'s
  `Display` for a modelled service failure is the literal string
  `service error`, and 78 of 80 call sites finished with a bare `?` or
  a plain `wrap_err` — so the operation name survived and the
  service's own sentence did not. A permissions gap on the main path
  read as

  ```
  AccessDenied: DescribeConfigurationSettings(env) failed
  ```

  naming the *family* of failure and never which permission was
  missing. It now reads

  ```
  AccessDenied: DescribeConfigurationSettings(env) failed: User is not
  authorized to perform elasticbeanstalk:DescribeConfigurationSettings
  ```

  Request ids are surfaced too, so there is something to give AWS
  support. An error whose code ebman does not classify no longer falls
  through to a `Debug` sniff that surfaced nothing — `ReceiptHandle
  IsInvalid` on a DLQ delete now reaches the operator.

  The cause was ergonomic, not an oversight at 78 separate sites:
  `.wrap_err("Op failed")?` was shorter than the correct form. The fix
  makes the correct form the shortest one, and a guard keeps it that
  way.

- **`lint` reported a clean run when the platform listing failed.**
  EBL008's stack-version fetch printed a warning behind `!quiet` and
  carried on with an empty map, which makes every staleness check
  return "nothing to say". So a CI run whose role lacked
  `elasticbeanstalk:ListAvailableSolutionStacks` exited 0 with nothing
  printed, and `--baseline` would snapshot it as good.

  The twin of the EBL015 bug fixed earlier in this release, 45 lines
  away in the same function, and missed by the same pass. The guard
  added alongside that fix could not see it: it matched a single line
  containing both `warning:` and `skipped`, which is how the EBL015
  instance happened to be written and is not how rustfmt writes a
  hundred-character string. The guard now reads statements, and is
  proven against both the one-line and the wrapped form.

- **A dead-letter operation refused by IAM reported `service error`.**
  The DLQ paths were the sharpest case of the above: an operator
  denied a delete or a resend was told the class of the failure and
  nothing else, on the one workflow where the next step depends on
  knowing which permission is missing.

- **Four audit writers could not escape the action they recorded.**
  `dispatched`, `completed`, `skipped` and `undone` interpolated
  `action=` raw. `parse_audit_line` reads an embedded newline as a
  new, replayable entry, so a value carrying one was a forge path into
  `ebman audit replay`. Every action label in the tree is
  AWS-constrained or a literal, so nothing has gone wrong — but
  "impossible by accident" is not the property this needs. Escaping
  now happens in one place that every writer must pass through, rather
  than at each writer's discretion.

  The wire format is unchanged for every real input.

- **A passive health-log line interpolated an EB application name
  raw.** The `stage=event kind=red_transition` line built its own
  string through a lower-level entry point whose documentation made
  escaping the caller's job; the caller escaped nothing. Application
  names are far looser than environment names, which made it the
  widest-charset field on the line. That entry point no longer exists.

- **An EBL015 fetch failure left `lint` reporting clean.** The
  account-level pass printed `warning: EBL015 skipped` behind
  `!quiet` and returned, instead of going through `degrade` like every
  other fetch failure in the cycle. So a run whose account pass never
  happened still exited 0, `lint --baseline` would have snapshotted it
  as a good baseline, and `--quiet` suppressed the only evidence —
  the same pairing that produced the earlier "non-zero exit with an
  empty log" bug, pointed the other way.

  Found by an architecture review reading the file for a refactor,
  not by any guard. `every_degrade_goes_through_the_helper` checks
  that sites which DO degrade use the helper; it cannot see a site
  that should and does not. It now also refuses a `warning: … skipped`
  written straight to stderr, which is the shape this took.

## [0.43.0] - 2026-09-22

### Added

- **An approval left no record that anyone was asked.** A dispatch
  carried `can_ask=true`, which says an ask was *possible* — not that
  one happened, nor what answered it. So a client that declares
  elicitation and routes the question to its own model produced a
  **cleaner** audit trail than an operator at a keyboard, which
  `docs/design/protection-levels.md` names as precisely the wrong
  incentive. That note prescribed `stage=asked` and 0.42.0 shipped
  without it.

  Now recorded: the action, the target, the answer
  (`approved`/`declined`/`unanswered`) and the latency. Latency
  because it is the cheapest discriminator there is between a person
  and a model — someone reading a foreclosure line takes seconds, and
  a twenty-millisecond answer is not reading anything. Evidence, not
  proof: a false attestation still cannot be detected at the time,
  which the design note states as the honest limit. What changes is
  that the two are distinguishable afterwards.

- **`stage=asked` is joined by two more things an agent can act on.**
  `doctor` reports `writes_via` — whether the write surface came from
  an `--allow-writes` grant or from the client declaring it can ask —
  because those imply opposite things to tell a user: a flag means "I
  can act", elicitation means "I can propose this, and someone may
  decline". And a plan's `next` now says the confirmation is a request
  put to a person, on connections where one will actually be asked.

### Changed

- **`terminate` and `dlq_purge` now require the operator to TYPE the
  environment name** into the confirmation dialog, matching the
  strict-typed-name confirms the TUI has always demanded for both.

  Over MCP, `confirm_name` is an argument the *agent* supplies — so
  the human's entire contribution to destroying an environment was one
  click. "Same bargain as the TUI" is the justification for
  writes-by-default, and for these two verbs it was not true. The
  agent's argument binds *it* to the planned environment; typing binds
  *a person* to it. Both checks stay; they defend different things.

  It **fails closed**: a client that cannot render a text field
  returns no content, which does not match, which denies — so those
  two verbs become unusable there rather than quietly one-click. The
  refusal says exactly that, rather than leaving an operator to wonder
  why terminate stopped working, and it is reported as `unconfirmed`
  rather than as a decline, because nobody refused.

  Exact matching, deliberately: trimming whitespace or folding case is
  a convenience that erodes the only thing the step buys, which is
  that somebody read the name and reproduced it. And scoped to these
  two verbs only — a typed confirm on a `restart` is friction that
  teaches operators to type past the ones that matter.

- **An agent is told how WIDE the surface is, not just that it
  exists.** On a bare registration the write tools arrive when the
  client reconnects against a 0.42 build, and that includes
  `terminate`. An agent whose surface came from elicitation rather
  than a flag is now asked to say so once, early — naming what came
  with it, and naming both `--allow-writes=verb,verb` to narrow it
  permanently and `--read-only` to close it. Prompted by an agent on a
  production fleet that worked this out and told its operator before I
  had written anything down.

### Fixed

- **The instructions block taught the very attribution this release
  removes.** `ASK_NOTE`, delivered at connect on every elicit-capable
  connection, said *"A decline is a final answer from a human… Say the
  operator declined, and stop."* — read before any refusal text
  arrives, so an agent was pre-loaded with the claim the decline
  wording had just been rewritten to prevent. The measured headless
  auto-decline would have reproduced verbatim, alongside its own fix.

- **An error reply is not a decline.** A client that cannot present a
  confirmation — an unsupported method, a schema it cannot render —
  answers with a JSON-RPC error, and that mapped to `Declined`. Nobody
  refused. It is now `Unsupported`, and the guidance tells the agent
  to say the client could not show the confirmation rather than that
  someone said no. Still denies; only the label changes, and the label
  is what an agent repeats to a user.

  The previous entry claimed such a client "returns no content", which
  was one of at least two ways it can fail and the only one handled —
  a claim written wider than what was checked.

- **An undeliverable ask is no longer logged as one that was put.**
  `stage=asked` asserts a question reached somebody. It was written
  for every outcome except `NotAsked`, which included a dead channel
  and a failed send — frames that never left ebman. Those are now
  `Undeliverable` and write no line, leaving `elapsed_ms≈0` as
  something nobody has to interpret.

- **`ebman mcp serve` no longer promises a human in the loop** in the
  safety doc's heading, fifteen lines above the bullet explaining that
  ebman cannot know one is there. And `doctor`'s elicitation note was
  double-JSON-encoded, so its text carried literal quote characters —
  valid JSON, garbled content, and the test passed because it matched
  a substring of the raw payload.

- **A resend whose delete half failed reported nothing useful.** Send
  before delete is deliberate — the other order can lose the message,
  this one can at worst duplicate it. But when the delete fails the
  copy IS on the main queue and the original is still dead-lettered,
  and the item reported a bare `ok: false`, inviting the retry that
  mints another copy per attempt. It now says `RESENT BUT NOT
  REMOVED`, that a duplicate exists, and not to resend that id.

- **Nothing claims a person declined a write.** Measured against
  headless `claude -p`: it declares `elicitation: true`, is given the
  full write surface, and auto-declines a confirmation in under a
  second with no human in the session at all. ebman reported *"declined
  by the operator"*, and the agent relayed "the operator simply said
  no" to its user. Nobody had.

  The reason now reads "the confirmation was declined", and the
  guidance tells the agent not to attribute it — naming `-p` runs and
  CI harnesses, because a concrete case is more use than a hedge. The
  flat do-not-retry instruction is unchanged; it is what stops a retry
  loop and the hedging must not weaken it.

  The good news from the same measurement: there is no five-minute
  stall in headless use. The ask is answered immediately. `stage=asked`
  records the latency, which is what makes an auto-decline and a human
  decline distinguishable afterwards.

- **On 0.42, reconnecting a bare registration is the grant — and
  nothing said so.** A live agent found this after the tag. If a
  server is registered `ebman mcp serve` with no `--allow-writes` and
  the client declares elicitation, that registration gains the write
  surface on 0.42 — and the act that applies it is pressing
  **Reconnect**, which operators do for unrelated reasons. During this
  release's own testing the maintainer reconnected twice in an
  afternoon without it meaning anything; on 0.42 the next one would
  have meant something.

  The gate is real — every write is still put to the operator and a
  decline is final. But what used to stand between an agent and
  `dlq_delete` was a config edit they had not made, and now it is a
  button. `docs/headless.md` said the opposite, because it was written
  when the flag was the grant: "upgrading the BINARY does not [need a
  restart] — on a client that can be asked, this whole problem is
  moot."

  Now documented where an operator reads it, and the `instructions`
  block asks the agent to say it once, early, before planning a write
  rather than after — ebman has no channel to the operator except a
  dialog, so the agent is the only way the message reaches them.


## [0.42.0] - 2026-09-19

### Added

- **Writes without the flag, on any client that can ask you.** If your
  MCP client declared elicitation at handshake — it can put a question
  to you mid-request — the write tools are available by default, and
  every `confirm_action` shows you the action and waits for your
  answer. No flag, no config edit, no client restart.

  This is the bargain the TUI already makes. There you press `r`, read
  the confirmation, press `y`. Here the agent proposes, you read the
  same foreclosure line, and you accept or decline. The flag was never
  what made a write safe — a person seeing it was — and once the client
  can show you one, there is nothing left for the flag to carry.

  Clients that cannot be asked are unchanged: `--allow-writes` still
  gates them, because on such a connection nobody is reachable and the
  flag is the only signal of intent there is. `doctor` reports which
  case you are in.

  Two boundaries, both deliberate:

  - **Standing restrictions are untouched.** `safety.read_only`, pins,
    freeze and `deny_write` refuse as before, and no ask appears
    because there is nothing to approve. Config may only say no; there
    is still no config key that grants.
  - **An explicit narrow grant is not widened.**
    `--allow-writes=dlq_delete` is an operator saying "only this", and
    it stays that way on a client that can ask. Elicitation supplies a
    default where none was set; it does not overrule one that was.

  A decline is final — the plan is spent, and the instructions tell the
  agent not to re-plan the same action. Declines and no-answers are
  audited as `rule=not_approved`: a write a person stopped and a write
  nobody attempted otherwise look identical afterwards, and the first
  is the one worth knowing about.

  Design: `docs/design/runtime-grants.md`, steps 3 and 4.

- **`ebman mcp serve --read-only`** refuses writes on that server
  whatever the client can do. `safety.read_only` already refused them
  everywhere — including your own TUI — which left an operator who
  wanted their *agent* read-only with no way to say so once writes
  became available by default. A flag rather than a config key, like
  `--allow-writes`, so the write posture stays visible in the process
  table and `.mcp.json`. Combining the two is refused at startup.

- **Every plan names whose credentials it would use.** The
  confirmation now reads "Terminate on poly-prod, as
  `arn:aws:sts::…:assumed-role/Admin/sess`", and the plan carries an
  `identity` object with the ARN and account.

  A plan said what would happen and not what it would happen *as*, and
  the account number is the part that says which account this is about
  to occur in. That matters more since writes no longer need a flag:
  the ask is the control, and an operator approving a terminate should
  not have to remember which profile the server was started with.

  A denied `sts:GetCallerIdentity` does **not** refuse the plan — a
  policy can deny STS while Elastic Beanstalk works, and that is
  exactly the scoped-IAM setup this is most useful to. It renders as
  `identity: null` *with* an `identity_error`, and the dialog says the
  identity is UNKNOWN and why. The type makes that unskippable: a plan
  that quietly dropped the field would show nothing where there should
  be something, and nothing reads as fine.

- **One confirmation for a set of dead-lettered messages.**
  `dlq_resend` and `dlq_delete` accept `message_ids` — up to 10 — and
  cover them with a single plan and a single ask.

  This is what keeps the ask affordable now that every write asks.
  Without it a ten-message clean-up is ten dialogs, and a person
  answering the same dialog ten times stops reading it: the asking
  costs more safety than it buys, and the tool is worse than the
  console it replaces.

  The confirmation **enumerates** the messages, task and id per line,
  rather than reporting a count. A count is something to agree with; a
  list is something to read, and the cap exists so it stays readable.

  - **Over the cap is refused, never truncated.** Dispatching a subset
    while reporting the whole is the worst outcome available. The
    refusal names the cap and points at `dlq_purge`.
  - **Ambiguous requests are refused rather than guessed.** Both id
    forms at once, an empty array, a duplicated id, a non-string
    element — each fails with a reason. A silently deduplicated list
    would show the operator a count that does not match what happens.
  - **Failure is per message.** One id consumed or redriven between
    plan and confirm fails as an item; the rest still go. The result
    carries `succeeded`, `failed`, and a line per message *including
    the failures* — an absent item reads as a truncated list. If
    nothing succeeded, the whole call is an error, so an agent
    branching on `isError` cannot read a no-op as a delete.

  Each message is audited separately, naming its own id and task. A
  single line for five deletes would record that five messages left an
  environment and leave the log unable to say which — and for a delete
  the log is the only place that answer still exists.

  Design: `docs/design/runtime-grants.md`, step 5.

- **The stale-binary notice says whose job the reconnect is.** It said
  "reconnect (in Claude Code: /mcp, Reconnect) to pick it up" — an
  imperative an agent will attempt and fail, because `/mcp` is a client
  surface it cannot reach. It now says to ask the operator, and why:
  there is no MCP message a server can send to request a respawn, so
  hunting for one is wasted effort.

  This is the same shape as the verb-grant wording fixed in 0.41.0. An
  agent cannot tell "you can't do this" from "nobody told you who can",
  and the second is cheap to fix.

- **Six source-scanning guards were blind to most of their subject.**
  Each hand-rolled `src.split("#[cfg(test)]").next()` to find the
  production half of a file, which stops at the first *inline*
  test-only item rather than at the test module. Measured:
  `cli/mcp/mod.rs` guards saw 253 of 988 production lines,
  `writes.rs` 489 of 1425, `tools.rs` 740 of 1734 — each reporting
  clean over roughly a third of what it claimed to check.

  Now one `scan::production_half` with its own accuracy tests. Widening
  the scan immediately surfaced a real violation that had been
  invisible: `doctor` read the raw safety-pin maps, which the CLI
  write-gate guard exists to forbid.

- **A call that asks a human gets a human's budget.** Every tool call
  was bounded at 30 seconds, which is right for a hung AWS call and
  nonsense for a person deciding whether to delete production data.
  `confirm_action` on a connection that declared elicitation now gets
  five minutes — not unbounded, because an ask nobody will answer must
  still reach a deny.

### Changed

- **A refusal you can hold is a refusal that was recorded.** The MCP
  write surface returned `Result<String, String>`, so a policy refusal
  and a malformed request were the same type and a new gate could
  return `Err("nope".into())` and audit nothing. That happened in 0.40,
  and classifying these sites found it still live: `confirm_action`'s
  scope check refused without a line, while its sibling
  `refuse_out_of_scope` had always recorded `not_granted` for the same
  reason — a client reaching an unadvertised write tool is working
  from a stale tool list or probing, which is worth seeing and
  invisible any other way. **Now audited** as `rule=not_granted`.

  `WriteError` splits `Refused` from `Invalid`. `Refused` carries an
  `Audited`, whose field is private and whose only constructor writes
  the `stage=refused` line — so holding one is proof the line exists.
  `gate_refusal` and the operator-decline path now record through that
  same constructor instead of calling the audit writer by hand.

  It does not make the bug impossible: a new gate can still classify a
  policy refusal as `Invalid`. What it does is turn an invisible
  omission into a visible miscategorisation — the author has to name
  which kind it is, and the wrong choice is a word in the diff rather
  than the absence of one. Every other invariant here works that way;
  none are impossible to violate, all are made visible.


- **A stolen doc comment now fails the build, on the public surface.**
  Inserting an item directly below an existing doc comment attaches
  that doc to the NEW item and leaves the original undocumented. Three
  happened in the 0.40 verb-scope work and three more in 0.42, each
  found by reading a diff rather than by anything mechanical.

  The comment's own shape has no reliable signature — a scan for it
  returns false positives and nothing else against the current tree —
  but the *robbed* half does: the original item ends up with no doc.
  `#![warn(missing_docs)]` plus CI's `-D warnings` turns that into a
  build failure. The 18 public items that lacked docs now have them,
  including module docs for `config` and exit codes on the CLI entry points.

  It narrows the class rather than closing it: `pub(crate)` is most of
  the tree and `missing_docs_in_private_items` is far too noisy to
  enable.


- **`tool_write_plan` split three ways** — 317 lines to 134, with the
  verb-dependent resolution and the dead-letter arm as their own
  functions. They had different reasons to change and read as one
  function only because they were adjacent: a new verb now touches one
  place, and the gates and token window another. The six locals
  threaded through a 200-line match became a returned struct, so "which
  arms set `dlq_url`?" stops being a question you answer by reading all
  of them.

- **The dead-letter peek rule is written once.** Whether a queue can be
  peeked — or planned against — was expressed in four places: the live
  `worker_queues` path, `why`, the demo path, and the write planner.
  Each copy carried a comment claiming to be "the same gate as"
  another one, which is what a policy looks like shortly before it
  diverges. It had already been missed twice: added to the live path,
  found absent from `why`, then found absent from the demo path three
  commits later — where it answered `peeked: true` for a web env with
  no queue at all, on the path agents rehearse against. The fourth copy
  turned up while consolidating the first three.

  Now one `answered_dlq_url`, with a guard that fails if the rule is
  written anywhere else. The guard matches decision syntax rather than
  counting mentions, so it survives a refactor of the helper itself.

### Fixed

- **A timed-out approval left the dialog on screen.** The server gave
  up after the ask window and nothing told the client to withdraw the
  prompt, so the operator was left looking at a live-seeming approval
  for an action that could no longer happen. Pressing it was inert —
  which is safe, and is also the problem: a prompt that does nothing
  teaches that prompts may do nothing, and the next person to see that
  screen has no way to tell it is spent. ebman now sends
  `notifications/cancelled` naming the request. Verified to the wire —
  the frame is emitted with the right shape and id — but whether a
  given client withdraws the dialog on it has not been observed, so
  the claim here is that ebman asks, not that every client complies.

  A late reply is also **dropped** rather than answered. A frame with
  an id and no method is a JSON-RPC *response*, and a response is
  never answered — ebman was replying `-32601`, telling the client its
  well-formed reply named a method that does not exist.

- **An agent could not tell a standing grant from a human gate.**
  `doctor` reported `elicitation: true` and `writes: every verb` as
  adjacent facts and never related them, and the plan's `next` field
  read as a mechanical step — "call confirm_action with the
  confirm_token to dispatch". Both found by an agent exercising a live
  server, which learned a human gate existed only because one of its
  calls happened to time out.

  The two provenances imply opposite things to tell a user: a flag is
  a standing grant, so "I can do this"; elicitation means every action
  waits on a person, so the honest sentence is "I can propose this,
  and someone has to approve it — they may decline, or not answer."
  Rendering the same thing for both over-promises in one of them, and
  an agent that models the confirm as a formality reports a decline as
  an error rather than as a person's decision.

  `doctor` now carries `writes_via`, and a plan says the confirmation
  is a request put to the operator — but only where one will actually
  be asked, since promising a dialog on a client that cannot show one
  is the same lie in the other direction.

- **A timeout told the agent the same thing as a decline.** Found by
  a live run against the shipped build, not by reading the code — both
  ended with "The plan is spent; do not re-plan the same action unless
  the operator asks for it", byte-identical from "The plan is spent"
  onward.

  For a decline that is right. For a timeout it names the operator as
  the only way forward — the one party who demonstrably was not
  there — leaving the agent no legitimate move at all. A timeout now
  says the silence is **not** a refusal, that the operator may never
  have been shown the dialog, and to tell them it expired rather than
  quietly re-plan or report a refusal that nobody made.

  The decline wording is unchanged, and deliberately stays a flat
  prohibition rather than a rationale about intent: the agent that hit
  this reported the pull it felt was task-completion pressure, not
  permission-seeking, and a "respect the refusal" phrasing would not
  have caught that — nobody had refused anything.

- **A dead ask channel denied nothing.** Found by a release review
  panel before tagging. `ask_operator` returned `NotAsked` for three
  different situations — the client never declared elicitation, the
  outbound channel was gone, the send failed — and only the first has
  a `--allow-writes` flag to fall back to. On a connection whose write
  surface exists *because* the client can be asked, the ask **is** the
  gate: a client that crashed or quit mid-confirm left no channel, and
  the write dispatched unapproved with no `not_approved` line.

  `NotAsked` now means only "this client never declared elicitation".
  Every other non-answer is `Unanswered` and denies. A second,
  independent check at the confirm site refuses anything short of an
  explicit approval when the verb is reachable only through
  elicitation, so a future value that is neither approved nor
  "refusing" cannot dispatch either.

- **The operator now sees what they are approving.** `set_option`
  rendered as "SetOption on api-prod" — no namespace, no key, no
  value — while the plan JSON showed the agent the detail. The dialog
  exists precisely because the operator may not be reading the agent's
  transcript, and `set_option` can re-point an environment variable at
  another endpoint. It now enumerates each `namespace:key = value`.
  `dlq_purge` likewise carries the queue depth, and the `set_option`
  foreclosure line no longer says the previous values are "shown
  above" — true of the transcript, false of the dialog.

- **Untrusted text cannot reshape the approval dialog.** A
  dead-lettered message's task name is whatever the application POSTed
  to the queue, and it was interpolated raw into the one sentence a
  human reads before destroying something — so a newline and a bullet
  forged an extra row in a batch list, and a bidi override reversed
  the line around it. Prompt injection aimed at a person rather than a
  model, which the design note's "no agent-supplied prose" rule missed
  because these strings come from AWS, not from the agent. Control and
  bidi characters are now replaced and every foreign field is
  length-capped, at all of them: environment names, version labels,
  task names, message ids and option values.

- **The gates are re-checked after the approval.** They ran before the
  ask, and the dialog can stay open for five minutes — far longer than
  the 60-second token window the original double-check was written
  around. A `:freeze-deploys` declared while a colleague was reading
  the dialog was not honoured, contrary to what
  `safety-and-privacy.md` promises.

- **A demo peek claimed to have looked at a queue that does not
  exist.** `worker_queues --peek` on a web-tier env in demo mode
  answered `peeked: true` beside a null queue — "we looked, it was
  empty" about something that was never there. The live path was fixed
  for exactly this and the demo path kept a second copy of the
  intent, so the fix landed on one of them. Demo now applies the same
  gate. Found by review, three commits after the live fix.

- **`doctor` reported writes as available while every write was
  refused.** `all_writes_refused` was wired to `safety.read_only`
  alone, but `write_gate` refuses everything — first and
  unconditionally — when the safety config cannot be parsed, and also
  while a deploy freeze is active. A freeze is the one restriction that
  changes mid-connection, and an incident is exactly when a triage
  agent calls `doctor`. Both now fold into the field and carry a note.

- **An unknown environment tier was reported as a web tier.**
  `worker_queues`' new `reason` field treated anything not `Worker` as
  web — but EB can omit the tier block entirely, yielding `"?"`. The
  result claimed "there is nothing here to read" about an environment
  whose tier ebman does not know, closing the triage question with an
  unsupportable claim. Now a third case that leaves it open.

- **The `instructions` block named the wrong control when two standing
  refusals held.** It checked `safety.read_only` before parse errors
  while `write_gate` checks the reverse, so an operator with both was
  told to clear the key that was not causing the refusals they saw.

- **`recent_logs` distinguishes a complete scan from a complete
  result.** Field-reported against a live fleet: two hours of nginx
  access log, `limit: 5`, five newest rows back and `complete: true`
  beside them. True about the scan, which walked the whole window — and
  read as "nothing else is in here", which is the opposite of what the
  field exists to warn about.

  `complete` and `truncated_by_limit` are different facts and can both
  be true. The caveat now says which is which, and the result carries
  both.

- **An empty `worker_queues` answer says why it is empty.** All-nulls
  with `peeked: false` is consistent with three different worlds: a web
  tier that has no queues, a failure reading queue configuration, and
  EB not reporting queues for an environment that has them. `peeked`
  correctly said "I did not look"; nothing said why there was nothing
  to look at. A `reason` now does, and distinguishes a web tier (where
  empty is expected) from a worker tier (where it is not).

- **`doctor` reports whether redaction is on.** `get_option_settings`
  and `why` redact environment-variable values unless the server was
  started with `--no-redact`, and an agent could not tell which world
  it was in. That matters in both directions: with redaction on,
  `(redacted)` is a policy rather than an empty value; with it off, the
  agent is receiving real secrets and is itself the leak path, so the
  note says not to quote or summarise them.

  Raised by a session that spotted `redact_default = false` in an
  operator's config and — correctly — did **not** call the tools to
  find out what that meant, because checking would have meant pulling
  the secrets. It turns out that key governs the TUI only and the MCP
  surface redacts regardless, but nothing said so.

## [0.41.0] - 2026-09-19

### Added

- **`dlq_undo` — a deleted message can be put back for 10 minutes.**
  It changes the worst prompt in the tool: `dlq_delete`'s foreclosure
  line now reads *"ebman holds a copy in memory for 600s — `dlq_undo`
  can put it back — and after that nothing can"* rather than *"nothing
  here can return it"*.

  In memory only, never on disk. `mcp.peek_bodies` exists because those
  payloads can carry customer data, and a durable copy would be worse
  than showing one to an agent. It dies with the process, by design.

  Single-phase, unlike every other write: undo is the least destructive
  action here and is reached for under exactly the time pressure that
  makes plan-then-confirm harmful. It rides along with any write grant,
  like `confirm_action`, since it can only reverse a delete that was
  already authorised.

  Honest about its limits. Only a delete captures — a resend leaves the
  message on the main queue, so "restoring" it would enqueue a
  duplicate, and a purge can be thousands where a capped sample would
  put back *some* of what it destroyed. And the restore reports what it
  could not restore: the message id changes, `receive_count` resets to
  0, and the enqueue time becomes now.

- **New MCP tool: `doctor`** — what this connection can and cannot do,
  and why. Reports the ebman build, what your client declared at
  handshake, the write surface in force, and the operator's standing
  restrictions.

  Three things look identical from an agent's side: a feature ebman
  lacks, a feature its *client* lacks, and a thing the operator
  forbade. It cannot tell them apart, and the default assumption —
  "ebman cannot do this" — is the one that gets reported as a bug. The
  `instructions` block now tells agents to call `doctor` before
  reporting any capability as missing.

  It touches neither AWS nor the filesystem, so it answers even when
  everything it describes is broken. A diagnostic that fails for the
  reasons it exists to diagnose is not one.

- **Every write plan now says what it forecloses.** A plan described
  the operation and was silent about the stakes, which is worse than
  vague: it reads as complete, and a prompt that looks complete
  discourages the pause in which you remember what it omits.

  The type specimen is real. A dead-lettered message whose plan named
  the id, the task, the age and the receive count — all correct — and
  which was the only live fixture for a feature shipped an hour
  earlier. No amount of detail about the message would have surfaced
  that. *"The message is destroyed. SQS has no undelete and ebman keeps
  no copy"* might have.

  The variance across verbs is half the value: `restart` says "nothing
  else — no state is lost and nothing here needs undoing", and reading
  the two together teaches the difference without being told. Queue
  depths are reported as SQS's approximate count rather than as fact,
  because "the only message in the queue" is a firmer claim than
  `ApproximateNumberOfMessages` supports.

- **`safety.read_only = true`** — a standing refusal of every write,
  everywhere. The bluntest control there is, and the one to reach for
  if you want ebman to be a viewer.

  It outranks everything: the TUI's own read-only toggle cannot lift
  it, `ebman action` honours it, and the MCP surface refuses before a
  plan is issued. Unset it in the file to lift it — deliberately, and
  not mid-incident by pressing a key.

  First piece of the permission model in `docs/design/runtime-grants.md`:
  **config may only ever say no.** There is a key to forbid writes and
  deliberately none to allow them, because a standing restriction is
  decided calmly and only narrows, while a standing permission has to
  predict what you will need and gets paid for at the worst moment.

  A value that is not a boolean is a parse error, and a `safety.*`
  parse error refuses every write until it is fixed — `safety.read_only
  = ture` fails closed rather than silently meaning false.

### Changed

- **A verb grant says whose job it is.** Field-reported from a session
  that upgraded to 0.40.0, went to scope its own server to
  `--allow-writes=dlq_delete` — the narrowest grant, the exact case the
  feature was built for — and had the edit refused by its client as
  self-modification. The refusal was right; the wasted attempt was
  avoidable. A read-only server's `instructions` block now says
  explicitly that asking is the agent's whole part in it, and
  `docs/headless.md` says the operator makes the edit rather than
  presenting it as a step a reader might delegate. The grant is small
  enough to look routine, and that is exactly what makes people try to
  hand it off.

- **Restart the client after changing the flag, don't just reconnect.**
  Whether a client re-reads its config on reconnect or reuses the argv
  cached at session start is client behaviour ebman cannot see, and we
  have not established it for any specific client. The failure mode if
  it caches is ours by shape: the server returns without the verb,
  `tools/list` omits it, and that reads as "the feature is broken"
  rather than "the flag has not taken effect". A full restart is
  correct under either behaviour. A narrow grant's `instructions` now
  tells the agent to suspect this before concluding a granted verb is
  missing.

### Fixed

- **A read-only refusal named the wrong control.** The remedy an
  operator follows out of a `stage=refused` audit line said "clear
  read-only mode (:readonly off, or restart without --read-only)" —
  correct while the session toggle was the only source of that rung,
  and misleading the moment `safety.read_only` existed. Following it
  toggled the flag and left the refusal exactly where it was. It now
  names both controls, and on the CLI — which has no session toggle —
  it names the config key alone.

- **The MCP `instructions` block described the grant, not the
  reality.** On a server with `safety.read_only` set, it told the agent
  "Writes are ENABLED for every verb" while every write was refused: a
  true statement about the flag and a false one about the server, in
  the one channel an agent is guaranteed to read. A standing refusal
  now outranks the grant and is stated instead of it. The same applies
  to a safety config that fails to parse, which also fails closed.

- **A dead-letter resend was moving a husk.** All three resend paths —
  the MCP `dlq_resend`, the TUI's single resend and its bulk resend —
  sent the message *body* and dropped its custom attributes.

  For a cron-style worker task that is not partial loss, it is total.
  The body is the fixed literal `elasticbeanstalk scheduled job` and
  carries nothing; `beanstalk.sqsd.task_name`, `.path` and
  `.scheduled_time` carry every fact about which task failed — which is
  exactly why the peek asks for them. A resend delivered a message with
  no routing information on it.

  Attributes are now retained verbatim through a peek, including ones
  an application set that ebman knows nothing about, and re-sent with
  the message. `send_message` takes them as an argument, so the old
  shape no longer compiles.

  (What follows for sqsd's behaviour — that it would have had no path
  to route to — is inference. The attribute loss is not.)

- **A dead-letter write now records which message it destroyed.** The
  target of a DLQ write is the environment, so the audit line said a
  message was deleted from `poly-batch` and never which one. For every
  other action that is survivable — you can go and look at the
  environment afterwards. For a delete it is not: the thing the log
  declined to name is exactly the thing that no longer exists. Lines
  now carry `message_id=` and `task=`.

## [0.40.0] - 2026-09-18

### Added

- **Verb-scoped `--allow-writes`** — `--allow-writes=dlq_resend,dlq_delete`
  grants exactly those verbs and nothing else. Until now the flag was
  all-or-nothing: letting an agent clear one dead-lettered message also
  handed it `terminate` over every environment the credentials reach,
  which is a poor trade for the environment holding a demo tomorrow.

  It composes with the existing pins rather than replacing them — a
  narrow grant plus `safety.envs.prod.read_only = true` expresses
  "delete DLQ messages anywhere except prod".

  An ungranted verb is **absent** from `tools/list` and **refused at
  dispatch**, at both the plan and confirm phases. Absent alone would
  leave it reachable by a client holding a tool list cached from a
  wider grant.

  The parse fails closed: `--allow-writes=dlq_delte` is a startup error
  naming the typo and listing the known verbs. Silently granting
  nothing would look exactly like a working narrow grant until the
  first write was refused; silently granting everything would be worse.

  The grant is stated in the `initialize` instructions block, because a
  withheld tool is simply missing from `tools/list` and missing is
  ambiguous — it reads as "ebman cannot do this" when it means "you
  were not granted this". An agent can now say which it is and ask for
  the grant to be widened.

  Bare `--allow-writes` still means every verb, so existing `.mcp.json`
  registrations are unaffected. `ebman mcp setup --allow-writes=a,b`
  prints the matching config. Repeating the flag is an error rather
  than last-wins, since a stray second one would silently widen a
  deliberately narrow grant.

  Refusals are audited as `rule=not_granted` with the flag that would
  grant them, at both the plan and confirm phases — an ungranted verb
  is not advertised, so a client reaching one is working from a stale
  tool list or probing, and that is invisible any other way.

- **`mcp.peek_bodies = false`** — withhold dead-lettered message bodies
  from the MCP surface. `worker_queues` with `peek` and `why` return
  each body verbatim and ebman cannot redact it: redaction is
  namespace-and-key based and a queue body is free text your own
  application wrote. Reported from a fleet whose worker payloads are
  job dispatches for a live staffing platform, where a body can carry
  seller and buyer identifiers.

  Defaults to current behaviour, and deliberately. EB's worker daemon
  sets `beanstalk.sqsd.task_name` / `.path` / `.scheduled_time` on the
  tasks it schedules, and those survive the switch — separate fields on
  the same message. But a message an *application* posted to the queue
  has no such attributes: its identity is in the body or nowhere. On
  those, `false` removes the only diagnostic content there is, so it is
  a choice an operator makes knowingly rather than a default they
  inherit.

  The `body` key is replaced with a marker naming the setting, never
  dropped — an absent key reads as "this message had no body", which is
  a different claim. The `worker_queues` and `why` tool descriptions
  declare the policy when it is active, so an agent can tell a withheld
  body from an empty one and say which. Operator-set only: an agent
  cannot widen its own access, and a TUI `:settings` save cannot
  silently turn bodies back on.

- **`ebman mcp serve` now writes to `~/.cache/ebman/ebman.log`.** Every
  subcommand returns from `main` before logging is initialised — right
  for a flag that prints and exits, wrong for a long-lived daemon
  nobody watches interactively. The entire subcommand surface contained
  exactly one `tracing::` call, and it was the one recording whether a
  connecting MCP client supports elicitation. It had written nothing
  and could not. File-only: `serve` speaks JSON-RPC on stdout, so a
  stdout layer would corrupt the protocol. `ebman mcp setup` is
  unaffected — it is a pure printer that writes no files.

- **A demo peek no longer claims to have looked.** `worker_queues` with
  `peek` against a `--demo` server reported `peeked: true, messages: []`
  beside a dead-letter depth of 12 — an explicit all-clear on a queue
  the server never opened, next to the number contradicting it. Demo has
  no SQS behind it, so `peeked` is now `false`: the field reports
  whether ebman looked, not what was asked for. Third site of one
  defect — `dlq_peek_outcome` and the live path were each fixed for it
  already, and this was the only one with no test.

- **Dead-letter management over MCP** — `dlq_resend`, `dlq_delete` and
  `dlq_purge`, two-phase like every other write and available only under
  `--allow-writes`. Until now ebman could diagnose a worker environment
  held unhealthy by one dead-lettered message and not act on it.

  Resend and delete name one message by `message_id` from a
  `worker_queues` peek, and the plan carries that **id rather than a
  receipt handle**. SQS deletes by handle, and a handle is valid only
  while the message is invisible: the peek uses a 5-second visibility
  timeout while a confirm token lives 60, so a handle captured at plan
  time is dead for 55 of the 60 seconds the plan stays confirmable.
  Confirm re-reads the queue, finds the planned id, and **refuses if it
  is gone** — rather than acting on whatever is at the head of the
  queue, which would remove a different message than the plan named and
  say nothing about it.

  Resend sends before deleting: the other order loses the message
  outright if the send fails, while this one can duplicate it, and a
  duplicate in a worker queue is the recoverable failure.

  `dlq_purge` is annotated as destructively as `terminate` and its
  description says why — an environment can be rebuilt from its
  configuration, and a purged message cannot.


### Fixed

- **`list_environments` reported `region: null` on every row.** The
  field shipped in 0.39.0 and was never populated: `DescribeEnvironments`
  does not return a region, and the helper that stamps one was called
  only by the multi-region fan-out — so every other caller, including
  the MCP tool that advertises the field, got null. Found against a live
  fleet by a client that passed `region` explicitly and got null back.

- **A `lint` result now names the rules it could not check.** The tool
  description said EBL011 never fires there, and that was not enough:
  linting an environment that was Yellow *because of* a dead-lettered
  message returned two unrelated findings and nothing about the queue,
  so the reader sees findings and concludes lint has looked. The result
  now carries `rules_not_checked`, pointing at `worker_queues` — the
  same treatment `skipped_envs` already gets, because a caveat you have
  to go back and look up is a caveat that gets skipped.


## [0.39.1] — 2026-09-18

**A same-day patch.** Two `drift` paths could report against the wrong
state — one silently, on a typo — and a running MCP server had no way to
tell a client its binary had been upgraded underneath it.

### Added

- **`ebman mcp serve` notices when its own binary is replaced.** A
  `brew upgrade` swaps the file underneath a running server, which then
  keeps answering from the old build with nothing to tell a client — and
  `initialize` cannot help, because the handshake already happened. Every
  tool response is now prefixed with a warning naming the version
  actually running and the path that changed, and saying to reconnect.

  This is also what makes a future reload-in-place honest: after a
  re-exec the client's cached `instructions` block would still name the
  OLD version, so the only truthful version an agent sees is the one on
  the response.


### Fixed

- **`ebman drift --tfdir` pointed at a directory that does not exist
  silently used the current directory instead.** Run from anywhere
  holding a `terraform.tfstate`, `drift --tfdir /typo` compared the live
  fleet against whatever state that file describes — a confident drift
  report about the wrong fleet, reached by a typo. It now exits 2 naming
  the flag.

- **MCP `drift` could not discover a tfstate above the server's working
  directory**, though its description said it walks up.
  `Path::new(".").ancestors()` yields only `"."` and `""`, so discovery
  checked one directory and stopped. A project-scoped `.mcp.json`
  launching in the repo root usually got away with it; a server started
  one directory down silently found nothing.

## [0.39.0] — 2026-09-18

**An agent-surface release.** A worker environment went Yellow on one
dead-lettered message, and diagnosing it took three raw `aws sqs` calls
because ebman could say the queue had a message but not which task it
was — while the TUI had had a dead-letter peek all along. Four tools
close that gap, and the `initialize` handshake now tells a client what
this surface does *not* expose, so the next gap is discoverable instead
of invisible.

### Added

- **`worker_queues` MCP tool** — main and dead-letter queue depth for an
  environment, and with `peek` the dead-lettered messages including
  which scheduled task they came from (`beanstalk.sqsd.task_name` /
  `path` / `scheduled_time`). This is the answer to EB's "1 message in
  Dead Letter Queue" health text, which names no task.
  `dead_letter_queue.origin` distinguishes a queue EB *reported* from one ebman derived by the
  `<main>-dlq` convention: a derived URL returning nothing is the
  ordinary case for an env with no DLQ, while a reported one that does
  is a real anomaly.

  `peek` defaults **off**, because a peek increments each returned
  message's `receive_count` — that field counts every receive, ebman's
  own included, and is **not** a retry count.

- **`why` MCP tool** — the TUI's `:why` overlay: events, alarms,
  instances, dead-letter queue with its messages, and recent
  application versions for one environment, in a single call.
  Deliberately not a narrative. A section that failed to fetch comes
  back `null` with its reason in `errors`, never an empty array —
  "could not look" and "nothing there" are opposite conclusions during
  triage.

- **`recent_logs` MCP tool** — the **newest** log lines for an
  environment, with a `complete` flag. `FilterLogEvents` returns matches
  oldest-first, so a naive "last 50" hands back the *first* 50 in the
  window and answers "is this still running?" with evidence from hours
  ago. `complete: false` means the window was truncated and what you
  hold is its oldest part — narrow `since_minutes` rather than trusting
  it. **Not redacted**: log lines are free text and ebman's redaction is
  namespace-and-key based, so anything an application logged reaches the
  client.

- **`terraform.state_path` config key** — where `drift` reads Terraform
  state when no `terraform.tfstate` is discoverable from the current
  directory. This is what makes drift usable on a fleet whose state
  lives in a remote backend (HCP, S3, Consul), which previously had no
  drift at all. ebman does not talk to those backends and holds no token
  for them: `terraform state pull > state.json` and point at the file.
  Precedence is `--tfstate PATH` / the MCP `tfstate_path` argument, then
  an explicit `--tfdir` (the named directory's discovery wins — a flag
  must never lose to a config default), then this key, then discovery
  from the current directory.

- **MCP `initialize` carries an `instructions` block** naming the build
  version and the capabilities ebman has that this surface does not
  expose, with where they live. An MCP client can only see the tool
  list, so a TUI-only capability was indistinguishable from one ebman
  lacks.

- **Dead-letter messages carry their worker task everywhere.** The DLQ
  viewer and the `:why` overlay now show the task name, path and
  scheduled time instead of the message body — for an EB cron task the
  body is the fixed literal `elasticbeanstalk scheduled job` and carries
  nothing.

### Changed

- **`drift` output carries the state it compared** — a `state` block
  with `serial`, `lineage` and the state file's `pulled_at`. A pulled
  `state.json` goes stale silently, and a drift report against a
  six-day-old file looks exactly like one against current state. ebman
  cannot tell whether a serial is the latest, so it names which one it
  used. Additive: existing fields are unchanged.

- **`list_environments` / `ebman envs --json` gained `tier`, `updated`
  and `region`.** All three were already on the record and dropped in
  serialisation, so a consumer could not tell a worker from a web
  environment except by guessing at the name, and had no timestamp to
  tell a sixteen-hour-old condition from a live one. `updated` is EB's
  `DateUpdated` — the environment's last change, **not** a health-since.

- **The DLQ view marks the receive count approximate** — `recv~N` and
  "received N× (incl. reads)". SQS's `ApproximateReceiveCount`
  increments on every receive including ebman's own peeks, so rendered
  bare it read as a retry count and climbed while an operator watched.

### Fixed

- **A failed dead-letter peek reported as an empty queue.** `why` peeked
  with `unwrap_or_default()` and reported `peeked: true, messages: []`
  when the peek was *denied* — reading messages needs
  `sqs:ReceiveMessage`, a different permission from the attributes call
  that produced the depth, so this is an ordinary IAM shape. It now
  records the failure and reports that it did not look.

- **`worker_queues --peek` failed the whole call when an environment had
  no dead-letter queue.** ebman derives a DLQ URL by the `<main>-dlq`
  convention when EB names none, and a derived URL that names no real
  queue is the ordinary case — the depth path treats it as exactly that.
  The peek path did not, so `NonExistentQueue` failed the call and
  discarded the depth answer already in hand. `why` was quieter and
  worse: it recorded a spurious "could not look" for every healthy
  worker environment whose derived guess missed. Both gate on the depth
  result now, and `peeked` reports whether ebman actually looked rather
  than what was asked — `worker_queues` and `why` previously answered
  that differently for the same environment.

- **`recent_logs` could exceed the MCP tool timeout.** The log-group
  fan-out was unbounded and sequential; it is capped at 8 groups and
  reports `complete: false` when it truncates.

## [0.38.0] — 2026-09-16

**Housekeeping.** Test fixtures, documentation examples and configuration
samples now use neutral placeholder names throughout, matching the `poly-*`
convention already used elsewhere in the suite. No functional change — the
only code touched is test data and doc comments, plus a `cargo fmt` reflow
where the shorter names let lines collapse.

**Security.** `rustls` bumped to 0.23.45, picking up the fix for
RUSTSEC-2026-0285 — TLS 1.3 handshake messages were accepted across
encryption level boundaries.

## [0.37.0] — 2026-09-09

**A safety release.** Three things that were meant to protect an
environment were quietly failing open, and a fourth left no evidence
that anything had been stopped. A safety control that fails open is
worse than none, because it is trusted.

### Added

- **MCP tool annotations.** Every tool descriptor now carries
  `readOnlyHint` / `destructiveHint` / `idempotentHint` /
  `openWorldHint`, so an MCP client can tell a read from a destructive
  write without hardcoding tool names or parsing prose descriptions.
  `confirm_action` is annotated at its worst case — it dispatches
  whatever is pending, which may be a terminate. `restart`, `deploy` and
  `set_option` are deliberately not marked destructive: flagging
  everything teaches clients to ignore the flag.

- **MCP audit lines carry `can_ask=<bool>`** — whether the client
  declared support for elicitation (the MCP mechanism for putting a
  question to a human mid-request), captured at `initialize`. **This is
  an audit-log format change**: consumers parsing `via=mcp` lines will
  see a new key. Unknown keys already land in `extras`, so existing
  parsers are unaffected.

- **Refused writes are now audited** (`stage=refused`). A write stopped
  by a safety control previously left no trace at all: the dispatch
  never happened, so no `dispatched`/`completed` pair was written, and
  repeated attempts against a pinned environment were indistinguishable
  from nobody trying. Every refusal now records the rule that fired
  (`rule=safety_config_unreadable` / `env_pinned` /
  `account_pinned` / `frozen` / `global_read_only`)
  and a `remedy=` naming the specific control that would have to change
  — `safety.envs.NAME.read_only`, not "a safety pin". Covers all four
  enforcement funnels: the TUI's `deny_write` / `deny_write_batch`, and
  the shared `cli::write_refusal` behind `ebman action`, `ebman action
  rollout`, `ebman audit replay`, `ebman lint --fix`, and both MCP write
  phases (plan and confirm).

  `stage=refused` is deliberately distinct from `stage=skipped`, which
  means a benign non-dispatch. Demo mode continues to write no audit
  lines: the refusal is real, but the fleet is not. Where a refusal
  happens before any AWS client exists the region is recorded as `-`
  rather than guessed at — the rules are region-independent, and a line
  filed against the wrong region is worse than one that admits it does
  not know.

### Changed

- **A safety line the parser cannot act on now refuses every write,
  instead of being silently ignored.** This is a behaviour change with
  real blast radius, and it is deliberate: previously
  `safety.envs.prod = true` (field omitted), `safety.envs.prod.readonly
  = true` (typo) and `safety.envs.prod.read_only = ture` (bad value)
  were each skipped in silence, leaving the environment **writeable
  while the operator believed it pinned**. A safety control that fails
  open is worse than no safety control, because it is trusted.

  ebman now refuses all writes while any line under `safety.` is
  unreadable, names the offending line in the refusal, and says so in a
  banner that stays up for the whole session (including under
  `--demo`, so a dry run of your pins shows the problem). Reads are
  unaffected.

  It refuses rather than guessing which environment was meant: the guess
  can be wrong, and `:settings` writes config.toml back, so a guessed
  pin would be promoted into a durable one — turning a typo'd `read_only
  = false` into a real `true`.

  A field this version does not recognise is treated the same way, and
  so is a whole family it does not recognise (`safety.env.` for
  `safety.envs.`, or a family only a newer ebman writes): a safety
  control this binary cannot enforce must not read as absent.

  **A `config.toml` that exists but cannot be read at all** — a
  permission change, one non-UTF-8 byte, a failing disk — is treated the
  same way, where it previously loaded silent defaults. Pins may be
  defined in a file we cannot see, and `Config::default()` has none, so
  returning it turned "cannot read the policy" into "there is no
  policy". A *missing* config file remains the ordinary case: no file,
  no pins, nothing to enforce.

  **If ebman starts refusing writes after this upgrade, the banner names
  the line to fix.**

### Fixed

- **A dotted account name now works in `accounts.*` and
  `safety.accounts.*`.** Both split their config key from the left, so
  `accounts.company.prod.role_arn` was read as name `company`, field
  `prod.role_arn`. In `accounts.*` that is an unrecognised field, which
  the parser ignores by design — the AssumeRole spec was silently never
  created and `:account company.prod` reported no such account. AWS
  profile names routinely contain dots. The field is now taken as the
  last segment.

- **A config line the parser cannot use is preserved on save.**
  `:settings` rewrites `config.toml` from the parsed config, and
  unusable `safety.*` / `accounts.*` lines were dropped rather than kept
  — so opening `:settings` deleted them. For a broken safety pin that
  was the whole failure mode returning by another route: the refusal
  sends the operator to `:settings`, the save removes the line, the
  refusal lifts, and the pin is gone.

## [0.36.0] — 2026-08-28

**A narrow-terminal release.** At 80 columns the fleet table did not say
which environment any row was — NAME had been squeezed to nothing while
a sparkline kept its full width. That and six other layout defects are
fixed, and `:update` no longer truncates away the command it exists to
give you.

### Fixed

- **At 80 columns the fleet table did not say which environment each row
  was.** `NAME` was a percentage-width column while `TIER`, `STATUS`,
  `HEALTH`, `INST`, `TREND` and `AGE` were fixed; ratatui satisfies
  fixed widths first, so on a narrow terminal those took ~49 cells and
  `NAME` was squeezed to nothing — while `TREND (5m)` kept its full
  twelve. The column list already said "NAME can never be hidden — it's
  the row identifier"; the layout quietly defeated it.

  The table now sheds genuinely optional columns instead (TREND, then
  CNAME, PLATFORM, INST, TIER, APPLICATION) and says how many it hid, so
  a partial fleet is not read as a complete one.

  **Shedding starts before you would call a terminal narrow.** TREND
  goes at roughly 127 columns, so a 120-column terminal that showed the
  sparkline in 0.35.0 will not in 0.36.0. That is deliberate — the
  alternative is squeezing the columns that identify a row — but it is a
  visible change at a width most operators would not describe as narrow.
  Below about 60 columns the never-dropped set no longer fits either,
  and the table degrades rather than staying legible. `NAME`, `HEALTH`,
  `STATUS`, `VERSION` and `AGE` are never dropped. Column widths are
  computed rather than left to constraint tie-breaking, which also fixes
  `VERSION` rendering `bui` for `build-1`.

- **`:update` truncated the command it exists to give you.** It pinned
  a one-line status message ending in the upgrade command — and on a
  standalone install that command is a 52-character URL, so the line ran
  to ~150 characters and the URL was the part that fell off: cut
  mid-host at 120 columns, gone entirely at 80, leaving "download the
  latest binary" and no hint of where from. It now opens an overlay
  showing the install channel, the running and latest versions, and the
  command on its own line.

- **Overlays wasted a narrow terminal and then wrapped badly.** They are
  sized as a percentage of the screen, so at 80 columns the help overlay
  took 56 cells, left 24 unused, and wrapped the keymap mid-description
  with the continuation losing its indent — no line said which key it
  belonged to. Overlays now have a minimum readable width, and fall back
  to the percentage as soon as the terminal is big enough for it to be
  the larger.

- **The Detail header cut values in half on a narrow terminal** —
  `CNAME: api-pr`, a label promising a value and then clipping it.
  Detail replaces the whole screen and draws no breadcrumb, so that
  header is the only thing on it saying what you are looking at. Whole
  fields are dropped now, and the rows are ordered by priority rather
  than habit: a 70-column terminal used to keep "which application is
  this" and drop "is it healthy", which is backwards for a screen you
  open to answer the second question.

- **The fleet table's NAME column was still being squeezed**, even after
  the width work above: ratatui puts a cell of spacing *between* columns
  and prepends a highlight-symbol gutter, and neither was in the budget.
  The widths summed exactly to the space available, ratatui added seven
  more cells, and squeezed everything back down — so a NAME floor of 18
  rendered at 13. Found by rendering a 40-character environment name
  rather than a short one.

- **The help screen's descriptions wrapped back to the left margin**, so
  on a narrow terminal nothing said which key a continuation line
  belonged to — on the screen someone reads when they do not yet know
  the tool. Continuations now align under the description column.

- **The header's hint panel cut chords in half** (`<:> com`). It cuts
  between hints now, like the footer.

- **The footer key strip clipped mid-hint**, leaving `r region  p` — a
  bare key with its action gone, which reads as a hint for a key that
  does nothing and costs a keystroke to disprove. It now cuts between
  hints.

- **The header showed `Profile:` with no value on a narrow terminal**,
  which reads as an empty profile rather than a clipped one. Whole
  fields are now dropped instead.

### Security

- **Stopped calling `serde_yml`'s serializer**, the half of the crate
  named by RUSTSEC-2025-0068 — its emitter can segfault, the project is
  archived, and no released version fixes it. The one call was in the
  saved-config reader's fallback for a non-scalar option value; it is
  hand-written now, so every remaining use of the crate is parsing,
  which the advisory does not implicate.

  Side effect worth knowing if you use `:config-diff-local`: a
  non-scalar value now renders as `[a, b]` or `{k: v}` on one line,
  where before it was YAML emitted across several lines and then
  trimmed — which left a newline inside a single diff cell. Deeply
  nested values abbreviate with `…` rather than recursing.

### Added

- **The header title now shows the running version and its release
  date** — `ebman 0.35.0 · 2026-08-27`. The date is parsed out of
  `CHANGELOG.md` at build time, so there is no second place to bump and
  it is right for `cargo install` and Homebrew alike. On a narrow
  terminal the title drops the date, then the version, rather than
  truncating either mid-value.
- **A stale-build nudge.** If the running build is more than 90 days
  old, the header suggests `:update`. This is derived from the
  compiled-in release date rather than the network, so it still appears
  when crates.io is unreachable — previously a failed version check
  was indistinguishable from "you are up to date". It stands down
  whenever the crates.io check has named an actual newer version, since
  the UPDATE pill is better information.
- **The version check now repeats every six hours** while a session is
  open, instead of only at startup. ebman is left running for days, and
  a release published an hour after launch used to stay invisible until
  the next restart. See `docs/safety-and-privacy.md` for what the ping
  does and does not send.

## [0.35.0] — 2026-08-27

**If you rely on `:freeze-deploys` or `:incident` as a safety net, this
release matters.** A freeze marker whose timestamp could not be parsed
was treated as stale, deleted, and enforcement stopped — silently, and
by definition during the incident the freeze was declared for. Details
below.

### Added

- `:help <topic>` opens one help topic by name — `global`, `detail`,
  `dlq`, `shell` and the rest — rather than scrolling the full keymap.
  `:help shell` is the only way to read the embedded-shell keys.

### Fixed

- **A fleet freeze could be lifted by a corrupt marker file.** An
  unparseable timestamp in `freeze.marker` fell back to a sentinel that
  overflowed when the reuse window was added to it, so the marker was
  judged pid-reused, deleted, and enforcement stopped — silently, during
  the incident it was declared for. Release builds lifted the freeze;
  debug builds panicked. Found reviewing this release's own lineup.
- **A reused pid could hold a fleet freeze indefinitely.** The marker
  recorded only a pid, so once the OS wrapped its pid counter an
  unrelated process kept a phantom freeze alive. The marker now checks
  process start time as well, and still fails closed when the start time
  cannot be read.
- **A rollout halted by a freeze exited 0**, reporting success for a
  deploy that stopped part-way. It exits 3, and the unattempted regions
  are listed as `skipped (rollout halted)`.
- **A freeze declared mid-rollout did not stop the remaining regions.**
  Both the sequential and parallel dispatch loops now re-check before
  each region.
- **An empty `Select` field panicked the TUI** on a keypress — a
  divide-by-zero in the option cursor when a form offered a choice list
  with nothing in it.
- **`ebman ctl key shift+tab` moved the cursor forwards**, not
  backwards.
- **Four glyphs ignored `icons = "ascii"`** and rendered as unicode: the
  armed-rollback and watching-deploy pills, the header's sort-direction
  arrow, and the HEALTH column label. On a terminal or font without
  those characters they showed as tofu. The guard that was supposed to
  catch this checked a fixed list of two characters; it now checks the
  whole decorative range against a frame with every optional pill turned
  on.

### Documentation

- `docs/headless.md` now spells out that exit `3` covers refused and
  halted writes — a safety pin, read-only mode, an active freeze, or a
  rollout halted mid-run — not only "issues / drift found". CI scripts
  branching on the documented convention were reading a refusal as a
  lint finding.

## [0.34.2] — 2026-08-25

**If you installed 0.34.1 from crates.io, this replaces it.** That
version's published tarball contained 22 `mutants.out/` files that
should never have been packaged, including a `lock.json` carrying the
build machine's hostname and username. 0.34.1 has been yanked; crates.io
is immutable, so the files remain downloadable, but nothing new will
resolve to it. Nothing in ebman itself was affected — no behaviour, no
credentials, no user data. 0.34.0 was clean.

### Fixed

- **The account shown in the header went stale after a credential
  refresh.** `spawn_home_client_refresh` exists so credentials edited on
  disk take effect, but the identity — account id and caller ARN — was
  re-fetched only on an explicit context switch. So the case the feature
  serves, an operator repointing a profile at another account, was the
  case that left the header naming the previous one. Now re-fetched on
  refresh, and deliberately *not* cleared first: the refresh fires on a
  300s TTL for the whole session, and clearing would render `account=-`
  in every audit line written in the window — permanently, if STS is
  throttled while the lazily-built client still succeeds.
- **Rollout audit lines recorded no account or profile.** Every other
  line opens `account= profile= region=`; rollout used `rollout_id=` and
  carried neither — despite being the only command that takes
  `--profile`, being multi-region by construction, and being the biggest
  write the CLI has. `profile=` is now on the line, taken from the
  client that performed the write, and **inserted before `region=`**: a
  key-value reader is unaffected, a positional one shifts by one.
- **An operator-named profile could forge an audit field.** Both audit
  openers interpolated profile names with an escaper that does not quote
  spaces, so a profile called `ops region=us-fake-1` emitted a second
  `region=` token — and `AuditFilter`, the text renderer and `audit
  replay` all take the first match. Both openers now quote.
- **A freeze marker write could fail spuriously under concurrency.**
  `write_marker_at` named its temp file after the process id, so two
  concurrent writers shared one path and the loser's rename got ENOENT —
  a false failure from a function whose contract is that a
  silently-absent marker fails open.

### Added

- Coverage for five guards that existed, were correct, and were held by
  nothing: `:rollback` refusing to target an env the cursor has moved
  to, Terminate's type-the-name confirmation, `AuditFilter`'s selection,
  the deploy watchdog's arming conditions, and the freeze module's real
  path and liveness probe. Found by a whole-tree mutation sweep.

### Packaging

- `mutants.out*` is now gitignored and excluded from the published
  crate. The package is 179 files, down from 271.

### Fixed

- **Rollout audit lines did not record which profile the write went
  through.** Every other audit line opens
  `account=…  profile=…  region=…`; rollout uses `rollout_id=` as its
  opener and went through the raw writer, so it carried neither. Rollout
  is the only CLI command that takes `--profile`, it is multi-region by
  construction, and `cli/action.rs` calls it "the biggest write the CLI
  has" — so the one command where "which account did that land in"
  matters most was the one that didn't say. The profile is now on the
  line, taken from the client that performed the write rather than from
  the flag, and covered by the audit injection guard.

- **A home-client refresh left the account in the header stale.**
  `spawn_home_client_refresh` exists so credentials edited on disk take
  effect, but `apply_client_refresh` deliberately leaves `context`
  alone — and `context` holds `account_id` / `caller_arn`, which a bare
  `AwsClient::with` never populates. `spawn_identity()` was called only
  on an explicit context switch. So the case the feature serves (an
  operator repointing a profile at another account) was exactly the case
  that left the header naming the previous account while every call went
  to the new one. The identity is now cleared and re-fetched on refresh.

  Not a safety bypass — `safety.accounts.*` keys on the profile *name*,
  which does not change — but the header is what tells an operator which
  account they are about to terminate an environment in.

## [0.34.1] — 2026-08-24 — the gates that weren't

A patch, deliberately: 36 source files changed and `cargo public-api`
reports the same 212 items before and after, byte-identical. No
dependency moved either, so the blind spot that made 0.33.0's clean
semver result untrustworthy does not apply here. Privatising four `App`
fields and splitting `lint.rs` would both have been semver events a week
ago — that they are not is what 0.34.0's narrowing bought.

Substantial for a patch, because most of it is tooling. Two gates turned
out not to be doing their job at all.

### Fixed

- **A drift guard was silently defeated, and had been.** Eight guards
  shared a comment-stripper — `line.split("//").next()` — which
  truncates at a `//` *inside a string literal*. `src/util.rs` has
  `Some(format!("https://{}", …))`, so everything after `https:` was
  invisible to all eight, including
  `the_clipboard_is_only_reached_through_yank`, whose entire job is
  stopping the suite writing to the developer's clipboard. Demonstrated:
  an `arboard::Clipboard` call placed after a URL literal passed clean;
  the same call before it failed. All eight now share
  `app/tests/scan.rs`, which has accuracy tests of its own.
- **The nightly mutation job had produced nothing, ever.** One run in
  history, cancelled at the six-hour ceiling, with `continue-on-error`
  so it never went red. The signal this project chose *over*
  coverage-as-a-gate was emitting nothing. Replaced with
  `cargo mutants --in-diff` on PRs (blocking, minutes not hours) plus an
  8-way sharded nightly. On its first real run it found five surviving
  mutants in code from the same day.
- **`release.yml` could build from a commit CI never passed.** The build
  matrix ran `cargo build --release` and nothing else. Now gated on a
  successful `ci.yml` run for the exact tagged SHA.
- **The candor gate grepped three hardcoded rule ids.** A fourth
  violation class or an upstream renumber and it goes green on a real
  violation — the same shape as the two guards above. Now fails on any
  finding, with an empty accept-list and a canary proving the extractor
  works on every run.
- **A swap-target gap, an unreachable help screen, and 21 duplicated
  lines**, all surfaced by the new mutation job. `Action::AbortUpdate`'s
  match arm was byte-identical to the catch-all below it.

### Added

- **`tests/cli.rs`** — process-level tests for the one layer with none:
  argv dispatch, exit codes, every advertised subcommand routing,
  completions, and the non-TTY refusal.
- **Compiler enforcement for ARCHITECTURE rule 5** —
  `deny(print_stdout, print_stderr, dbg_macro)` on `app` and `ui`, where
  the alternate screen swallows output and a stray `println!` corrupts
  the frame. Zero violations existed, so it cost nothing.
- **Doc-drift guards** for config keys and subcommands, closing two more
  of the manual release checklist.

### Changed

- **`#[allow]` → `#[expect]`** throughout, which found five stale
  suppressions and two pieces of genuinely dead code.
- **`lint.rs` split** into framework / rules / tests (3308 lines → 576 /
  1323 / 1441).
- **The cost fields became a type that owns their invariant.** Four
  `App` fields where three had to move together; a truncated Cost
  Explorer walk could populate the map without marking it partial, so
  the first failure's data survived the session while every retry paid
  for twenty metered pages. `Costs::set_partial` now takes no timestamp,
  because a timestamp is what suppresses the retry.
- **`BACKLOG.md` 375KB → 51KB**, open items only.
- **Three `CLAUDE.md` rules**: the definition of "green" was weaker than
  CI's; widening an allowlist to silence a guard is now a stop
  condition; and "mutation-verify every guard" was promoted from a
  private memory file, where it applied to one agent on one machine.

## [0.34.0] — 2026-08-24 — the narrowing

### Breaking

- **The public API is narrowed from 4565 items to 212** — `cargo
  public-api` with no flags, which is what the tool prints if you just
  run it. Excluding auto-derived and blanket impls
  (`--omit auto-derived-impls,auto-trait-impls,blanket-impls`) it is 67.
  Everything the
  library exposed beyond what `src/main.rs` actually consumes is now
  `pub(crate)`. If you were using `ebman` as a library — and crates.io
  reports **0 reverse dependencies**, so this is hypothetical — anything
  outside the list in `src/lib.rs`'s header is gone.

  The number is the point. 0.33.0 shipped a Breaking section enumerating
  38 items that inherited a type-identity change from the ratatui bump,
  and not one of them was something a consumer could plausibly want:
  `App`'s 91 public fields, the mode types, `ViewState`'s internals.
  After this, the set of public items naming a ratatui, crossterm or
  tb-tui-common type is **two** — the `Tui` alias and
  `ControlOp::Key(KeyEvent)` — both irreducible, because `main.rs` owns
  the alt-screen lifecycle and the control channel. The next ratatui
  bump is a one-line changelog entry rather than a forensic audit.

  Where a field had exactly one external reader, it became a named
  accessor rather than staying `pub`: `App::set_read_only` /
  `set_log_reload` / `reload_requested`, and `Config::icons` /
  `set_icons`. Seven methods on `App` instead of 91 fields.

  `pub use tui_common::font_probe` is now
  `pub use tui_common::resolve_icons_setting` — the module re-export put
  `AutoResolved` and two `detect_*` probes in ebman's API to serve a
  single call site, and they are another crate's types.

### Added

- **The mode/state pairing is now enforced.** `Mode::Detail` with
  `detail == None` was representable and silent: input routes by mode
  while the background renders by state, so it showed the envs table
  while keystrokes went to Detail handlers. Now panics in debug and logs
  once per surface in release, covering all six mode/state pairs.

- **`#![warn(unreachable_pub)]`**, which catches the leak an API listing
  cannot show you: a `pub` item inside a `pub(crate)` module, still
  reachable through any public signature that names it. `App::theme`
  was exactly that — `Theme` is `pub` in a crate-private module, so its
  ratatui `Color` fields were publicly readable while the type stayed
  unnameable. It flagged 377 sites; `cargo fix` applied them.

### Fixed

- **`ebman lint --quiet` could exit non-zero with an empty log.** Every
  site that degraded a run gated its explanation on `!quiet` while still
  failing the exit, so a CI step went red with nothing to act on.
  `--quiet` suppresses per-env chatter; it never meant "suppress the
  reason this failed". Degrade reasons now always reach stderr.
- **`ebman lint --json` had no degraded field.** A run where probes were
  skipped on `AccessDenied` emitted byte-identical JSON to a clean one —
  flattening exactly the distinction `ProbeOutcome::Unknown` exists to
  preserve. The payload now carries `degraded` and `degraded_reasons`.
  The `--baseline` format is unchanged.

- **A read-only env could still have its CNAME swapped.** A swap
  rewrites both environments' DNS, so it writes to the target as much as
  the source — but every gate on the path checked the source
  (`open_action_menu` the *selected* env, `open_parameterised_action_on`
  the one it was handed), and the target arrives later from a picker or
  a command argument. So `safety.envs.NAME.read_only` was defeated by
  selecting the other env first. Both entry points were affected: the
  action menu's Swap flow and `:swap TARGET`. Now gated by one
  `deny_swap_target` helper both call, with a test per entry point.

- **Correction to the `Fetch<T>` note in this release's commit history.**
  The commit message for `Fetch<T>` claimed the BACKLOG was wrong to say
  there were 14 `Option` + `loading_*` pairs, and that there were eight.
  The 14 was right: eight in `DetailState`, six in `ConfirmModal`, and I
  had only surveyed the first. The commit's other corrections — that the
  four states are orthogonal rather than redundant, and that
  `LogTailStage` is not a generic `Fetch<T>` — were verified by test and
  stand.

- **A failed Detail fetch was silently erased by an unrelated
  successful one.** `DetailState::error` is one slot shared by four
  fetches that `open_detail` fires concurrently, and every handler
  cleared it on success — so a successful instances fetch wiped a denied
  events fetch and the operator saw a clean panel with no sign anything
  had failed. Which error survived depended on which AWS response landed
  last. Errors now carry the fetch that produced them, and only that
  fetch can clear them.

- **Two methods that were dead in production and only `pub` was hiding
  it.** `ViewState::is_stale` and `ConfigEdit::caret` are called solely
  from `#[cfg(test)]` blocks — `dead_code` cannot see through `pub`, so
  neither had ever been reported. `ConfigEdit::caret`'s own doc claimed
  "used by tests + render split" after the render split stopped calling
  it. Both are now `#[cfg(test)]`, which is what they are.
- **A drift guard that drifted, and a safety guard one edit from going
  silent.** `every_registry_command_is_covered_by_some_test` searched
  source for the literal `"pub const COMMANDS"` and broke the moment
  that became `pub(crate) const`. Worse, the CLI write-gate guard split
  functions on `line.starts_with("pub ")`, which is false for
  `pub(crate) fn` — narrowing one function there would have merged its
  body into its neighbour's and quietly stopped checking the thing it
  exists to check, while still passing. Both now match on structure
  rather than on a visibility keyword.

## [0.33.0] — 2026-08-24

### Breaking

Every breaking change in this release is **inherited from a dependency**
— no ebman-authored signature changed. ratatui 0.29 → 0.30, crossterm
0.28 → 0.29 and `tb-tui-common` 0.1.3 → 0.2.0 are all major bumps, and
38 publicly reachable items name a type from one of them. Those types
keep their spelling (`ratatui::Terminal` either way) while changing
identity, so a downstream crate on ratatui 0.29 stops compiling.

- **`ebman::Tui`** (`src/lib.rs:88`) now denotes a ratatui **0.30**
  `Terminal<CrosstermBackend<Stdout>>`, and **`restore_terminal`**
  (`src/lib.rs:102`), **`splash::draw_splash`** (`src/splash.rs:456`)
  and **`App::run`** (`src/app.rs:1656`) take it.
- **`splash::splash_scene_lines`** (`src/splash.rs:386`) returns
  ratatui 0.30 `Line`s.
- **`control::parse_key_spec`** (`src/control.rs:256`) and
  **`ControlOp::Key`** (`src/control.rs:40`) carry a crossterm **0.29**
  `KeyEvent`; **`control::render_buffer_as_text`** (`src/control.rs:232`)
  takes a ratatui 0.30 `Buffer`.
- **11 public `App` fields** — `table_state`, `app_table_state`,
  `table_area`, `palette_state`, `last_rendered_buffer`, `theme`, and
  the four `TextInput` fields — plus **`ViewState`**'s `new` /
  `filter` / `filter_mut` / `filter_handle_key` / `set_filter` /
  `app_colors`, **`App::handle_shell_key`**, and the `list_state` /
  input fields on `Picker`, `DlqState`, `DetailState`, `LogTail`,
  `TailView`, `ConfirmModal`, `ConfigEdit`, `ActionFlow`, `EventPanel`.
- **`ebman::font_probe`** (`src/lib.rs:58`) and **`util::parse_bool`**
  (`src/util.rs:7`) now resolve to `tb-tui-common` **0.2**. Their
  signatures are unchanged — 0.2.0 altered nothing but its own ratatui
  dependency — so this breaks only by crate identity.

`cargo-semver-checks` reports **"no semver update required"** for all of
the above — `223 checks: 223 pass`, run against a 0.32.0 baseline
verified to have been built with ratatui 0.29.

What was observed, as distinct from what it implies: in the rustdoc JSON
the two versions produce, the `resolved_path` strings are identical
(`ratatui::Terminal` either side), while the canonical paths in that same
file did change — `ratatui::widgets::table::table_state::TableState`
became `ratatui_widgets::table::state::TableState` — and `external_crates`
went from `[crossterm, ratatui, tb_tui_common]` to `[crossterm,
ratatui_core, ratatui_widgets, ratatui_crossterm, tb_tui_common]`. So the
evidence of the break is present in the input the tool reads. Why it
doesn't act on it is an inference from that, not something confirmed
against the tool's source, and its README documents no such limitation.

Either way the practical rule is the same and doesn't depend on the
mechanism: the check that catches this class is "did a dependency with
public-API presence change major?", which is a lockfile question rather
than a semver-checks run. Recorded in `CLAUDE.md`'s release procedure.

Practically the blast radius is nil — crates.io reports **0 reverse
dependencies**, and the binary's CLI surface is untouched. The minor
bump is because the registry index is a permanent claim, not because
anyone is expected to break.

### Fixed

- **Clicking a row in `:view spacious` selected the wrong environment.**
  `draw_table` renders spacious rows two screen lines tall, but
  `select_row_at` and `update_hover` mapped one screen line to one row,
  so a click landed `N/2` rows too far down — and the hover tint moved
  with it, confirming the wrong row rather than revealing the bug. The
  confirm modal naming the environment was the only thing between this
  and a write to the wrong env. Row height is now
  `ViewMode::row_height()`, a single source of truth the renderer and
  both mouse handlers share, and the mapping is a pure, tested
  `table_row_at`. Pre-existing, not from this lineup; found by the
  pre-release review.

### Changed

- **Dependency majors**: `toml` 0.8 → 1.1 (TOML spec 1.1.0), `sha2`
  0.10 → 0.11, `aws-smithy-mocks` 0.2 → 0.3, and the four pinned GitHub
  Actions (`checkout` 4→7, `upload-artifact` 4→7, `download-artifact`
  4→8, `action-gh-release` 2→3).

- **ratatui 0.29 → 0.30.2, crossterm 0.28 → 0.29**, with
  `tb-tui-common` 0.1.3 → 0.2.0 to match. Neither crate needed a code
  change: ratatui 0.30's API is compatible with everything ebman uses,
  and the 85 compile errors an unaligned bump produced were entirely a
  two-versions-in-one-tree clash, not a migration. Verified beyond the
  suite by rendering the same frame on both versions and diffing —
  byte-identical **in the default view mode, which is the mode that was
  actually diffed**. Spacious mode was not covered by that check and
  does differ: ratatui 0.30's `visible_rows` gained "include a partial
  row if there is space", which 0.29 has no equivalent of, so an
  odd-height rows area now shows a clipped half-height row at the bottom
  edge under `:view spacious`. Cosmetic, and stated here because the
  original claim was broader than its evidence.

  One behaviour did change upstream: ratatui 0.30 strips ESC bytes and
  renders the remainder of an escape sequence as literal text, where
  0.29 gave every byte its own cell. OSC 8 hyperlinks remain
  unavailable, now for a different reason — the test that pinned the old
  limitation had said it would "fail loudly and prompt us to revisit"
  if ratatui ever changed here, and it did exactly that.

## [0.32.0] — 2026-08-24 — the review release

A minor rather than a patch because the library's public API narrowed
sharply — see **Breaking** below. The binary is unaffected, and there
are no reverse dependencies on crates.io.

Most of what follows was found by review rather than by use: a
structure-and-tooling review, then four release-panel rounds. Nine of
the fixes are defects that had shipped and nobody had hit yet.

### Breaking (library only)

- **24 of the 33 modules are now crate-private.** Only what the binary
  needs stays public: `app`, `audit`, `cli`, `config`, `control`,
  `freeze`, `project`, `splash`, `util`, plus the `font_probe`
  re-export and the `Tui` / `LogReloadHandle` aliases. `aws`,
  `commands`, `lint`, `ui`, `theme`, `state`, `form`, `llm`,
  `terraform`, `profiles`, `plugins` and the rest are internal.

  The old rationale — integration tests, and a sibling crate sharing
  types with `pgman` — went stale: the tests are inline `#[cfg(test)]`
  and want `pub(crate)`, and pgman consumes the extracted
  `tb-tui-common` instead. What was left was ~500 public items serving a
  `main.rs` that touches twelve, which made adding a field to an
  internal struct a semver event: `Form.banner` in 0.31.0 and
  `WorkerQueues.dlq_origin` in this cycle, neither intended. The binary
  is unaffected.


### Fixed

- **`ebman action rollout --profile X` bypassed
  `safety.accounts.X.read_only`.** It dispatched under `X` while
  resolving the account pin against the ambient `AWS_PROFILE`, so a pin
  on the account the rollout actually ran under was never consulted —
  on a multi-region deploy fan-out, the largest write the CLI performs.
  The gate was correct; it was being handed the wrong account.

- **`:export` could produce invalid JSON.** The "comma unless this is
  the last row" test counted the *filtered* index, which disagrees with
  reality the moment a row is skipped — and rows can be skipped, since a
  cached view index can outlive a mutation of the env list. Skipping the
  last one left a trailing comma on the clipboard.

- **`ebman lint` reported a clean result for checks that never ran.**
  The EBL020 (X-Ray) and EBL018 (WAF) probes returned `Option<bool>`,
  where `None` meant four different things — the rule doesn't apply,
  there's no instance profile, the IAM call failed, or the result was
  empty. So an `AccessDenied` on `iam:SimulatePrincipalPolicy` was
  indistinguishable from a passing check, in output that gates CI and
  that an MCP agent treats as authoritative. The probes now report
  `NotApplicable` / `Checked` / `Unknown`; the rules still skip on a
  failure (a failed probe must never become a false positive) but the
  run says so and exits 1 rather than 0.

  `lint.disable` / `--rules` switch the probe off too, so a rule you
  have opted out of cannot redden the pipeline — and stops paying for
  the IAM and WAF calls. The check lives inside each probe rather than
  at the call site, so a new caller cannot forget it.


- **A stale view cache could panic the TUI instead of drawing a wrong
  frame.** `ViewState`'s rows hold indices into `environments`, which
  `ViewState` doesn't own, so a mutation that forgets `invalidate()`
  leaves them pointing past the end. `assert_fresh` is softened in
  release precisely because "one wrong frame is better than a panic in
  the alternate screen" — but eight sites indexed unchecked, which made
  the wrong frame *be* the panic. They're checked now: a missing row is
  absent for one frame and the next refresh corrects it, which is what
  the softening was asking for.


- **Three paths left the terminal wrecked on the way out.** `App::new`
  failing (an expired SSO session is a realistic trigger, and it runs
  *after* the alternate screen is entered), a splash draw failing, and
  the restore itself — `disable_raw_mode()?` ran before
  `LeaveAlternateScreen`, so a failure in the first meant the second
  never happened. The operator is then looking at a dead alternate
  screen with mouse capture on, typing `reset` blind. The alternate
  screen is now owned by an RAII guard, and the restore attempts every
  step regardless of which one failed.

- **The `$EDITOR` hand-off had the same bug**, and worse consequences:
  it spawned the editor into a terminal still in raw mode and still on
  the alternate screen.

- **A panic in a spawned task left the app running.** The hook restored
  the terminal and printed a backtrace over the display, and then the
  loop carried on waiting for an `AppMsg` that would never arrive — a
  spinner forever, with the real error already scrolled past. Release
  builds abort after the hook runs, so it is a crash report instead.


- **An environment named `throttling-test` could slow the whole fleet
  listing.** Classifying an AWS error meant lowercasing its `Debug`
  dump and substring-matching for "throttling", and the resulting
  message was then substring-matched *again* by the predicate that arms
  the refresh back-off. Any error whose text merely contained the word
  — an `AccessDenied` naming that environment, say — backed the refresh
  off over a permissions problem that backing off cannot fix.

  Errors now carry the code AWS itself reported. Classification happens
  once, at the boundary, where the SDK error is still typed.


- **`:region all` / `:region off` left the previous mode's rows on
  screen.** `spawn_refresh` skips while a listing is already in flight,
  so the mode change was a no-op if it landed mid-refresh — the
  single-region listing then arrived, matched on `generation`, and was
  applied under the new mode's header. It healed on the next 15s tick,
  which is why it survived. The fleet listing now carries the
  `fanout_epoch` it was launched at and a superseded one is dropped and
  refetched immediately.

  Deliberately a separate axis from `generation`: a fan-out change
  doesn't change account or credentials, so bumping `generation` would
  also drop in-flight per-env results that are still valid — including
  the `ActionResult` for a dispatched write, whose `complete_pending`
  would never run, leaving the header's `⏳ N` chip stuck forever.

- **Detail showed no region at all.** It replaces the whole screen and
  draws no breadcrumb, so under a `:region all` fan-out nothing said
  which region the instances, metrics and log groups came from — and
  since 0.30 made per-env work follow the row's region, "probably the
  session's" stopped being safe. The header now names it, resolved
  through the same expression `detail_client` uses, so the label can't
  disagree with the fetch.

- **Running ebman with a non-TTY stdout reported "Device not configured
  (os error 6)"** and exited 1. That is what someone piping it in CI saw
  first, and 1 is the documented code for an AWS-layer error — so a CI
  script branching on it was told AWS had failed. It now says it needs a
  terminal, points at the headless subcommands, and exits **2**, the
  documented usage-error code.

### Fixed

- **`:terminate` armed a confirm modal even under `--deny-write`.**
  `cmd_terminate` opens the action menu and then advances the flow, and
  the advance step has no gate of its own — it is meant to be called
  from inside the menu, which already gated. The menu refused; the next
  line armed the confirm regardless. No terminate could actually be
  dispatched from it (the mode was never switched, so the modal was
  unreachable and undrawn), but the stale state made `?` open the
  Action help instead of the global one.

- **Seven form commands opened under `--deny-write`** and only refused
  on submit, after the operator had filled the whole form in — nine
  fields for `:scaling-triggers`. The writes were always gated, so
  nothing could escape, but `:env-edit` has always refused at open and
  the rest didn't. `:capacity`, `:scaling-triggers`, `:listener-edit`,
  `:rds-attach`, `:subnets`, `:elb-subnets` and `:security-groups` now
  all refuse at open.

### Fixed

- **Two operator-facing messages rendered with a hole punched through
  them** — the `--control-socket` length error (26 spaces) and the
  `:explain` page-budget warning (15 spaces), the latter being a message
  whose entire point is "this table is INCOMPLETE, an action missing
  below was not evaluated". Both were wrapped literals missing their
  `\` continuation, which embeds the newline *and* the source
  indentation.

### Internal

- **The release path no longer downloads unpinned executables.**
  `mcp-publisher` was fetched from `releases/latest` and piped into
  `tar` inside a job holding `id-token: write` — so an unreviewed
  binary got an OIDC token for our registry namespace on every release.
  It's pinned to a version with a checksum now. `cargo-machete`, a
  *required* CI gate, was pinned to `@main`; it's pinned to a commit,
  the same fix the candor lint already had.

- **The TUI no longer clones the whole screen on every frame.**
  `last_rendered_buffer` has exactly one reader — the control socket's
  `screen` op — so without `--control-socket` it was a full-screen
  allocation per frame that nothing read. Now gated on the receiver
  itself rather than a copied flag, since a derived copy is one more
  thing that can disagree with what it stands for. Both sides of that
  op are covered for the first time.

- **Release binaries carry a signed build-provenance attestation**,
  verifiable with `gh attestation verify`. The `*.sha256` files prove
  integrity but say nothing about origin — they're produced by the same
  run that would be compromised. Worth it here specifically because
  ebman is a credentialed AWS tool shipped as a prebuilt binary whose
  Homebrew SHAs are updated by hand.

- **Nightly `cargo-mutants`**, non-blocking, with the surviving-mutant
  report as an artefact. Automated specifically because the hand process
  has failed repeatedly in ways that *look* like success — a `sed`
  written against the pre-`fmt` shape silently no-ops, and a mutation
  that doesn't compile prints no `test result:` line and reads as a
  pass. `scripts/mutate.sh` guards one experiment; this guards the tree.

- **Property tests for the four hand-rolled parsers.** `parse_audit_line`
  is a char scanner with 13 `chars[i]` sites behind a hand-maintained
  `while i < n`, reading a log a crash or a full disk can truncate
  mid-write — including mid-UTF-8. `state::parse`,
  `CustomMetricSpec::parse` and `parse_saved_config` read files ebman
  either doesn't write or doesn't control. "Never panics on arbitrary
  input" is worth asserting there rather than enumerating; verified by
  dropping a bounds guard, which the properties catch immediately.

- **`clippy::unwrap_used` / `expect_used` are denied**, making a rule the
  codebase already followed by discipline into one the compiler checks.
  Measured first: 0 `unwrap` and 2 `expect` in ~82k lines of non-test
  code, both genuinely infallible and now carrying a justification —
  the static-table one is pinned by a test, so the `expect` is honest
  rather than hopeful. Test code is exempt, since a panic in a test *is*
  the failure report; production code is still checked, because
  `--all-targets` compiles the lib without `cfg(test)` too.

- **Two more CI gates**: `cargo-machete` (it found `tokio-stream` and
  `aws-types` on its first run) and `cargo test --doc`, which
  `--all-targets` silently skips — both existing doctests are `ignore`d,
  so nothing was lost, but the gate didn't exist.

- **Dependabot**, with the AWS SDK crates grouped into one PR. They move
  together and share an MSRV floor, so splitting them produces PRs that
  can't pass CI individually. This also makes `deny.toml`'s dated
  advisory waivers self-clearing instead of waiting on someone to
  re-read the file.

- **The test suite no longer mutates the process environment.** Three
  tests set `HOME` / `AWS_CONFIG_FILE` / `AWS_SHARED_CREDENTIALS_FILE`,
  and one never restored `HOME` — so every test that ran after it in the
  same process saw `/tmp/fake-home`, while several production paths read
  `HOME` live. One file serialised itself with a lock; another mutated
  the same variable with no lock, under a `// SAFETY: tests run
  single-threaded by default` comment that was false. `set_var` is also
  `unsafe` under the 2024 env API and a hard error on that edition, so
  this was a migration blocker as well as a latent flake. The pure half
  of each path (`expand_tilde_from`, `aws_file_path`) now takes the
  value as a parameter, and a guard keeps the pattern out.

- **The AWS request id is captured.** It was never recorded anywhere, so
  when AWS support asked for one there was nothing to give them. It now
  rides in the error chain and reaches `ebman.log`.

- `aws::wrap_aws` captures the error code and request id off an
  `SdkError` while it is still typed, as an `AwsErrorMeta` in the eyre
  chain — recoverable by `downcast_ref` precisely because it is our own
  type, which a generic `ProvideErrorMetadata` is not. The fleet listing
  is converted; the `Debug` sniff remains as a fallback for the call
  sites that aren't yet, so behaviour is unchanged where it hasn't been
  improved.


- **The CLI write gate is one function, and a guard keeps it that way.**
  The freeze check and the config-pin check both existed and all four
  write paths called both — so there was no live hole — but each
  composed them by hand, and nothing made a fifth path do it. 0.14.1 was
  a same-day patch for exactly that half-composition. They now converge
  on `cli::write_refusal`, promoted out of the MCP server because it
  already had the right shape (a verdict over inputs passed in, rather
  than a function that exits). A source-scanning guard fails if a CLI
  path reaches for `pin_reason` directly.

- `App::is_read_only_for` was a second copy of `read_only_reason`'s
  four-branch precedence, kept in step by a comment asking a human to do
  it. It delegates now. A disagreement between them would have been
  invisible in both directions: a write that slips through, or a refusal
  with no explanation.

- **A guard for the wrapped-literal bug that actually works.** It had
  shipped three times; the only defence was a helper called from two
  test sites, so it caught the bug solely for messages someone
  remembered to route through it. The new guard scans every literal in
  `src/`. It uses `proc_macro2` to do the lexing after five hand-rolled
  scanners were each wrong differently — `//` inside a URL, `'\"'` char
  literals, the closing half of a continued literal, raw strings, and a
  runaway that flagged 260 lines. Deliberate pre-formatted blocks opt
  out by opening with `"\`, which is already the idiom for them.

- `tokio-stream` and `aws-types` dropped — unused direct dependencies.

- The MSRV job now runs `cargo test`, not just `cargo build`. It gated a
  suite it never compiled against the MSRV.

- `draw_table`'s group-separator arm extracted to `separator_row`: 137
  lines out, 511 → 382. Verified as a pure refactor by diffing the
  rendered frame before and after — byte-identical. The arm had no test
  coverage at all (stubbing it to an empty row left the suite green), so
  a render test went in first.


- **Command-dispatch coverage: 131 of 131.** Same method as the render
  sweep on a second axis — neutralise each registry command, see whether
  the suite notices. It started at 43 of 131. The bulk went in as one
  state-fingerprint test (run the command, assert something an operator
  could see changed), which is a floor rather than a behaviour test, but
  means no command can silently become a no-op. A drift guard now
  requires every registry command to appear in a coverage list with a
  reason, so the next one added can't quietly reopen the gap.

- **Render-coverage sweep over all 41 `draw_*` entry points**: stub each
  with an early return and see whether the suite notices. 13 were
  covered, 28 were not. Six now are — the embedded shell pane, the four
  Detail tabs (events / instances / queue / logs) and the form overlay —
  each verified by stubbing its surface and confirming the test fails.
  `draw_shell` had been recorded twice as needing a real PTY; it does
  not, since `ShellSession` is built to run without a subprocess in
  `--demo`.

  The other 22 followed, and a full re-sweep confirms **41 caught, 0
  uncovered**: every render surface now has a test that fails if it
  stops drawing. Four assertions along the way passed with their
  surface stubbed out because the chrome around it drew the needle —
  all four were caught by mutation-verifying rather than by review.

- **`src/app/tests.rs` split 9,515 lines → 16 modules**, one per surface,
  mirroring the `app/` submodule layout — the same pass `ui.rs` had.
  Shared fixtures live in `support.rs`. Bodies moved unchanged apart
  from re-anchoring `super::` (which meant `crate::app` in the flat
  file and would mean `crate::app::tests` a level deeper). Verified
  per-test: all 422 tests present, none renamed or duplicated, and
  every body byte-identical modulo rustfmt reflow except the two
  source-scanning guards, which were deliberately changed.

- The two drift guards — "the clipboard is only reached through `yank`"
  and "every spawn declares whether it is per-env" — excluded
  themselves by matching the filename `tests.rs`, which stopped being
  true the moment the tests became a directory. Both promptly found
  their own assertion literals and failed. They now skip the whole test
  subtree, which is what they always meant; both were re-verified to
  still fire against a planted violation.

- `cargo-semver-checks` runs on main pushes as well as PRs, gated on
  whether the manifest version is already published. It was PR-only, so
  it never ran on the one commit whose version claim actually ships: the
  release commit. Between tags there is still nothing to check, so this
  adds no noise.

  What it catches is an under-bump — shipping a breaking change as a
  patch. It does **not** enumerate the breaks once the version is
  already at the breaking position, because a declared major bump
  permits everything and all 254 checks skip. Listing them for the
  changelog is a separate `--release-type patch` run, now part of the
  release procedure in `CLAUDE.md`.

## [0.31.0] — 2026-08-23 — gates, and the tail of the region work

A minor rather than a patch because the library's public API changed —
see **Breaking** below. The binary is unaffected.

### Fixed

- **`ebman audit --action` matched only half your history, and
  `audit replay` couldn't replay a TUI restart.** The TUI audits every
  action under its Debug name (`RestartAppServer`) and `ebman action`
  wrote `Restart`, so one operation had two names in one log — and
  replay accepted only the CLI's spelling, which meant the most common
  restart in any log, the one dispatched from the TUI, came back as
  "isn't replayable via the CLI". The CLI writes the canonical name
  now and replay accepts both, because existing logs span the change.

- **`ebman action <unknown-verb>` built an AWS client and ran the
  safety gates before noticing the verb was wrong**, so with no
  credentials it reported a credential failure and on a frozen fleet it
  reported the freeze. A malformed command is malformed whichever state
  the fleet is in; it exits 2 with the usage line now, before any
  side effect.

- **A confirm_token superseded by a newer plan reported "unknown
  confirm_token"** — the same answer a typo gets, though the two want
  different next moves from an MCP agent.

- **`icons = "ascii"` still emitted five unicode glyphs** — the header
  delta arrows, the sort marker and the Metrics anomaly badge, which
  had `▲` baked into its message string.

- **The lint baseline is parsed by a JSON parser.** 0.30.2 corrected
  the LLM response bodies and `terraform.tfstate`; the baseline file
  was the one left, and it is CI input from a previous run. The same
  pass cut `serde_yml` from nine files to two — the two that genuinely
  read YAML.

### Changed

- **The minimum supported Rust version is now 1.94.1**, up from 1.91.
  Not a choice: the AWS SDK crates this release picks up declare it,
  and the old floor was already false — `cargo build` on 1.91 failed
  to resolve. The CI gate that asserts the MSRV is what caught it.

- **An empty or truncated `terraform.tfstate` is no longer valid
  input.** It used to parse as an environment-free state, so
  `ebman drift --exit-code` passed **green** on a broken file. It now
  reports "no terraform.tfstate found".

- **`:settings` resolves its config-file banner once**, at open, rather
  than on every repaint.

### Breaking (library only)

- `ui::series_anomaly_label` takes an `IconStyle` parameter.
- `form::Form` gains a public `banner` field, so struct-literal
  construction without `..Default::default()` no longer compiles.
  Use `Form::banner_for(env_name)` to populate it.
- `ui::event_severity_style`, `ui::visible_window`, `ui::StatusAlert`,
  `ui::format_instance_counts` and `ui::status_alert` are no longer
  publicly reachable. All five were internal render helpers that were
  public by accident; none is used outside the `ui` module. The
  narrowing was a side effect of the module split and is kept
  deliberately.

### Internal

- **Four CI gates added**: `cargo-deny` (advisories, licences — nothing
  had ever checked 61 dependencies against RUSTSEC), `cargo-semver-checks`
  on PRs, the [candor](https://github.com/tombaldwin/candor-rust)
  effect/layer policy in `.candor/policy`, and least-privilege workflow
  permissions (closing four CodeQL alerts).
- `src/ui.rs` split 5,046 → 199 lines across eight modules;
  `draw_table` decomposed 695 → 512 with its column rules extracted and
  tested.
- Test count 1,059 → 1,100.

## [0.30.2] — 2026-08-22 — the fixes 0.30.1 pointed at

### Fixed

- **`:ssm-run` failed outright on environments with more than 50
  instances.** SSM `SendCommand` caps `InstanceIds` at 50 and the whole
  list went in one call — on a triage path reached precisely when a
  large environment is misbehaving. It sends in batches now. A batch
  that fails to send no longer discards the successful ones: those
  instances come back named, as `SendFailed`, and the audit line's
  success count still measures against the full instance list.

- **EBL010 couldn't tell an untagged environment from an unloaded
  one.** A failed `ListTagsForResource` and "this environment has no
  tags" were the same value, so the fetch failure silently disabled the
  rule — and an environment with no tags at all, the case the rule most
  wants to catch, was invisible to it.

- **JSON is parsed by a JSON parser.** Both LLM response bodies and
  `terraform.tfstate` went through a YAML parser on the reasoning that
  JSON is a YAML subset. True, and beside the point: it means every
  YAML feature, anchor expansion included, applied to input ebman
  doesn't control.

- **The breadcrumb named the session's region beside another region's
  environment.** `us-east-1 / poly / api-prod` for an environment
  living in eu-west-2. It was accidentally truthful before 0.30.0,
  when Detail really did show the session region's data.

- **The EC2 console link for a Detail instance pointed at the session's
  region** — deliberately, because Detail's instance list used to come
  from there. 0.30.0 fixed the fetch and left the compensation, so a
  real instance ID resolved to "does not exist".

- **A write could still retarget the session's region.** The confirm
  modal carries only a target name, and a refresh landing during the
  undo window dropped the row. ebman remembers where each environment
  was last seen.

- **`:alarm-create` / `:alarm-delete`** resolved their client from the
  environment on screen while operating on the selected row.

- Plus: the assumed-role client cache 0.30.0 introduced is now actually
  read (the edit routing through it had silently failed);
  `list_environments_for_account` no longer re-assumes per call; and a
  refreshed session client is checked, not assumed, to have resolved
  the same region.

### Changed

- **An empty or truncated `terraform.tfstate` is no longer valid
  input.** It used to parse as an environment-free state, so
  `ebman drift --exit-code` passed green on a broken file. It now
  reports "no terraform.tfstate found", which is a claim an operator
  can act on.

## [0.30.1] — 2026-08-22 — the region fixes, actually applied

Same-day patch. Two post-release review rounds found that one of
0.30.0's fixes never took effect, and that another was only half a fix.

### Fixed

- **The assumed-role client cache was never read.** 0.30.0 added it and
  reported the fix as shipped, but the edit routing `RegionClient`
  through it silently failed and the accompanying test only asserted
  the cache gets *cleared* — which stayed true of a cache nothing read.
  So per-env work under `:account` still re-assumed a role on every
  call. Now routed through it, with a test that pins the read path.

- **`list_environments_for_account` re-assumed per call** — one
  `sts:AssumeRole` per region on every 15-second tick under `:account`
  plus `:region all`, and one per account in `:org-health` /
  `:find-env`. Sessions are the STS one-hour default and the cache TTL
  is five minutes, so a cached client can never outlive its
  credentials.

- **A write could still retarget the home region.** The confirm modal
  carries only a target name, and there is an undo window between the
  operator confirming and the dispatch firing. A refresh landing in
  that window — a terminated environment, or a region whose fetch
  failed under a fan-out — dropped the row, and the dispatch fell back
  to the session's region. Silently, which is the class 0.30.0 is named
  after. ebman now remembers where each environment was last seen; the
  live table still wins, and a context switch clears it.

- **`:alarm-create` / `:alarm-delete` resolved their client from the
  environment on screen while operating on the selected row.** Those
  agree until a refresh reorders the table, after which the alarm went
  to one region and the audit line named another.

- **A refreshed session client is now checked, not assumed, to have
  resolved the same region.** One pointing elsewhere while the header
  disagreed would hand out the session client for the wrong region.

### Performance

- **The per-tick fan-outs went quadratic.** The instance-count column
  and the worker-queue DLQ check iterate the fleet and then looked each
  environment up *by name*, scanning the whole fleet again — every 15
  seconds. They already hold the row.

## [0.30.0] — 2026-08-22 — the region a row actually lives in

Two things: a correctness class that had been wrong since multi-region
landed, and the architecture work that made it visible.

### Fixed

- **Everything about one environment now uses that environment's
  region.** `self.aws` is the *session's* client, and under a
  `:region all` fan-out the selected row is routinely in a different
  region — so roughly sixty spawn sites were doing per-environment work
  against the wrong one. Detail showed another region's instances,
  metrics, events, alarms, logs and queues under the right
  environment's name; `:why` answered "why is this red" with the wrong
  region's evidence; the DLQ viewer peeked, purged and replayed against
  SQS URLs that don't exist there; `:config-diff` compared the
  left-hand env against itself; and the subnet / security-group /
  certificate pickers offered region-scoped IDs that don't exist where
  the form would write them.

  Worst: **every write went to the session's region.** A restart,
  rebuild, terminate, deploy, swap-cnames or scale on a fan-out row
  either failed as "environment not found" or — with a same-named
  environment at home, which is exactly what a fleet with per-region
  copies looks like — dispatched a destructive action against the wrong
  environment, with the audit line recording the wrong region.

  Audit lines now name where the write actually went, and a dispatch
  and its completion always agree so `ebman audit` correlates the pair.
  A test requires any remaining session-client call site to declare why
  account- or region-wide is right for it.

- **`:account NAME` combined with `:region all` never worked** — the
  fan-out passed the account name where a profile was expected, so
  every region failed with "profile not found". It re-assumes per
  region now, and assumed-role clients are cached with a five-minute
  TTL (well inside the session's one-hour cap) so per-row work can't
  turn into an STS AssumeRole storm.

- **Freshly-pasted credentials needed a restart.** The client cache's
  TTL only ever reached the multi-region listing, so a single-region
  operator never touched it. The refresh tick now ages out the session
  client — silently, without the fleet teardown a context switch does.

- **The Detail auto-refresh stacked slow scans.** A scan slower than
  the 15-second tick collected a new companion every tick for as long
  as it ran. Also gives every paginated walk a wall-clock ceiling, so a
  throttled account can't leave an operator on an unbounded spinner
  with no cancel and no partial render.

- **`config.toml` was written world-readable** (umask default), and it
  carries `notify_webhook` — a bearer credential — and
  `accounts.*.external_id`. Everything ebman writes is 0600 now, with
  the mode set on the temp file rather than applied after the rename.

- **Four audit fields interpolated free text raw.** `ebman audit
  replay` re-dispatches parsed entries and the parser treats an
  embedded newline as a new entry, so a raw field was a forge path into
  a destructive command. Nothing had gone wrong because today's inputs
  are AWS-constrained; that is not the same property as escaped.

- **The Detail health panel hid FATAL events** — the filter took ERROR
  and WARN only, so the worst event in the environment was the one it
  would not show, and it then said "no error / warning events".

- **A truncated Cost Explorer walk was terminal** — nothing re-fetched
  it and nothing said how to recover. `:cost on` retries now, and
  `:cost status` no longer describes a partial result as cached.

- **`:explain` gave a confusing failure for a non-simulatable
  principal** (a federated session ARN), blaming the caller's own IAM
  permissions. It refuses locally with the fix named, and accepts a
  pasted assumed-role ARN. A truncated `SimulatePrincipalPolicy` walk
  now says so above the rows, since that is the surface where a missing
  action reads as "that one's fine".

- **`:accounts` failed for organizations over 2,000 accounts** —
  ListAccounts caps page size at 20, so the shared runaway guard was a
  hard ceiling on a walk that refuses partial results.

- Plus roughly twenty further correctness fixes across pagination,
  alarm attribution, multipart abort, semver ordering, STS expiry
  handling, partition-aware ARNs and console links, log-tail
  re-emission and SSM deadlines. Full detail in `BACKLOG.md`.

### Changed

- **`alarm_dimensions` accepts a `-Name` entry** that removes a name
  from the match set — the escape hatch for operators whose non-EB
  alarms carry an `EnvironmentName` dimension of their own. An
  all-removals list falls back rather than blinding the alarm panel.

### Internal

- `src/app.rs` 22,648 → ~3,000 lines and `src/aws.rs` 6,114 → ~700,
  the latter split per service so the Elastic Beanstalk domain is
  separable from the twelve generic AWS modules.
- New `ViewState` makes the stale-view-cache rule structural rather
  than a convention: the derived slices are private, mutating an input
  marks them stale, and reading a stale one trips a `debug_assert`.
- `ARCHITECTURE.md` and `CONTRIBUTING.md` added; the five rules the
  compiler doesn't enforce are written down.
- Tests no longer touch the machine running them — three separate
  escapes are closed (the real cost cache, the real `state.toml`, the
  real clipboard), each with a guard test.

## [0.29.2] — 2026-08-21 — MCP Registry discovery

### Added

- **MCP Registry discovery** — ebman now publishes a `server.json` to the official MCP Registry as `io.github.tombaldwin/ebman` (a `cargo` package), so MCP clients and directories can discover it. Auto-published by CI on release via GitHub OIDC; ownership verified by an `mcp-name:` marker in the crate README. Passive discovery — no "fetch and run" instruction anywhere. (No change to the binary itself vs 0.29.1.)

## [0.29.1] — 2026-08-21 — internal: completion single-source-of-truth

Pure hardening follow-up to 0.29.0's pre-tag review; no feature or behaviour change.

### Changed

- `ebman <unknown-subcommand>` now lists the available subcommands in the error.

### Internal

- Command-bar env-name completion is sourced from the command registry (`CommandSpec::env_arg`) instead of a hardcoded allowlist, and resolves aliases.
- CLI subcommand names are pinned to a single `cli::SUBCOMMANDS` source of truth, with a test that fails if shell-completion drifts from the real CLI (the drift class behind the 0.29.0 `mcp setup` completion miss).

## [0.29.0] — 2026-08-21 — completion & secure agent setup

### Added

- **Shell completion** — `ebman completions <bash|zsh|fish>` prints a completion script (subcommands, global flags, per-subcommand flags/verbs), generated from a single CLI-surface source of truth. Static by design: no live env names in the shell (that'd need an AWS round-trip per Tab).
- **`ebman mcp setup`** — prints the MCP registration commands (`claude mcp add` + a `.mcp.json` snippet + the `AWS_REGION` pin) from the installed binary. The secure way to hand setup to an agent — no remote file to fetch, tamper with, or auto-execute. `--allow-writes` shows the write-enabled form; print-only, never edits a client's config.
- **Command-bar env-name completion** — `Tab` after `:diff` / `:config-diff` / `:rds-detach` now completes the environment name from the loaded fleet (`:diff ENV-A ENV-B` completes the second slot too).

### Fixed

- Command-bar `Tab` completion now lands on the *first* match on the first press (it used to skip to the second candidate).

## [0.28.0] — 2026-08-20 — agents that can act: MCP v2 writes + cross-process freeze

### ⚠ Behavior changes — read before upgrading

- **Cross-process fleet freeze**: `:freeze-deploys` / `:incident START` in a *running* TUI now blocks `ebman action`, `audit replay`, `lint --fix`, and MCP writes from **other** processes/terminals, via a pid-scoped marker at `~/.cache/ebman/freeze.json` (0600). Lift with `:thaw-deploys` / `:incident END` in the owning session, or delete the file. A crashed or cleanly-exited TUI leaves no lingering freeze (the marker is ignored once its pid is gone). This only affects operators who use freeze/incident, and the refusal names the reason, the owning pid, and the exact remedy.
- **New local file**: `~/.cache/ebman/freeze.json` appears while a freeze/incident is active.
- Everything else in 0.28 is inert for existing users — MCP writes are opt-in (see below) and the rest is internal.

### Added — MCP v2 writes + cross-process freeze (0.28 HEADLINE)

### Pre-tag review (2 lenses: bugs+safety, architecture) — 2 Critical + 2 Important + 1 Minor, all fixed before tag

- **C1 — write-surface wedge on cancellation/panic.** `dispatching` was reset in a block AFTER the awaited dispatch; the 30s tool timeout (a normal path) drops that future mid-await, leaving `dispatching=true` forever — every subsequent write refused "another write is in flight" until restart. Fixed: `dispatching` is an `AtomicBool` reset by an RAII guard that runs on unwind. Live-verified 5/5 sequential writes don't wedge.
- **C2 — `lint --fix` had no cross-process freeze gate** (freeze.rs's own doc claimed it did). A freeze set in a TUI blocked MCP, `ebman action`, and `audit replay` but NOT `ebman lint --fix --yes` — the exact cross-process hole the marker exists to close, same class as the 0.14.1 regression. Fixed + live-verified (exit 3 under freeze; `--dry-run` still runs).
- **I1 — freeze reader could delete a fresh valid marker** (TOCTOU): a reader cleaning a dead-pid marker now re-reads and only removes it if the on-disk pid is still the dead one, so it can't drop another session's just-written live freeze.
- **I2 — freeze persist failure failed open with a false toast.** `write_marker` now returns `Result`; a persist failure shows "cross-process marker FAILED — agent/CLI writes are NOT blocked" instead of claiming full coverage.
- **M1 — atomic marker write** (temp + rename) so a concurrent reader never catches a half-written marker.

- **MCP writes are opt-in** — `ebman mcp serve --allow-writes` (flag only) adds two-phase `deploy` / `restart` / `rebuild` / `terminate` / `set_option` (+ `confirm_action`). Without the flag the server is byte-for-byte the 0.27 read-only surface. Writes honor pins, cross-process freeze, and read-only (re-checked at BOTH plan and confirm — the token window can't be used to slip a write past a freshly-declared incident), are serialized one-at-a-time, dispatch-only (poll the read tools for progress), and audit as `via=mcp client=<name>`.

- **`ebman mcp serve --allow-writes`** — five two-phase write tools (`deploy`, `restart`, `rebuild`, `terminate`, `set_option`) + `confirm_action`, present in `tools/list` only under the flag. Each verb returns a transcript-visible plan with a single-use 60s `confirm_token`; `confirm_action` dispatches. `terminate` requires `confirm_name` == env name (strict-typed confirm, one retry/token); `set_option` caps at 10 settings, gates to existing namespaces, and redacts old env-var values in its plan. Pins + a live TUI session's freeze + read-only refuse before a plan issues; writes are serialized server-wide; dispatch-only (poll the read tools); audit lines tagged `via=mcp client=<name>`. Demo mode is synthetic. Rollout is excluded by design (compose from `deploy` + read polling).
- **Cross-process fleet freeze** — the TUI persists `:freeze-deploys` / `:incident START` to a pid-scoped marker (`~/.cache/ebman/freeze.json`, 0600); the MCP write tools AND all three CLI write paths (`ebman action`, `audit replay`, `lint --fix`) now refuse while a live TUI session holds a freeze (fix-the-class — they had the same blind spot). A crashed TUI's marker is ignored and cleaned by the next reader, so it can't phantom-freeze.
- **Registry-unification refactor**: `cli/mcp.rs` split to `cli/mcp/{mod,tools,writes}.rs` (the enabling move the 0.26 architecture review gated on v2 writes).
- Smaller: demo-mode AWS error spam downgraded to debug (`--demo` stub fails by design); Cost Explorer pagination capped at 20 pages. `:custom-platform-create` dropped from the backlog (three-cycle slip, no demand).
- **Live-verification sweep** — the three SDK-compiled-but-unverified lint probes are now confirmed against real AWS resources (us-west-1): EBL020's `simulate_principal_policy` (against a real instance-profile role), EBL015's `describe_platform_version` date read (real timestamp), and EBL018's `web_acl_for_resource` (against a throwaway bare ALB — empty response → `Ok(None)` → rule fires; ALB + security group torn down clean). No lint code changed; the call shapes held.


## [0.27.0] — 2026-08-20 — the hardening release: two max-depth reviews, live-tested, panel-approved

### ⚠ Behavior changes — read before upgrading CI

- **`ebman lint` / `ebman drift` exit `1` on AWS-layer failure** where they silently exited 0 — a pipeline that's been passing green on expired credentials goes red on its first run (it was already lying; now it says so). `lint --baseline` refuses to snapshot a degraded run.
- **`ebman drift` redacts env-var values and `DBPassword` by default** (text and `--json`), matching `get_option_settings` and the MCP tools. Pass `--no-redact` if your tooling consumes raw values; drifted/clean signal and exit codes unchanged. The TUI `:drift` overlay always redacts.
- **`safety.envs.*` / `safety.accounts.*` pins are now enforced by `ebman action`** (all verbs, exit 3) and by the TUI `:rollout`, which also honors `--read-only` and `:incident`/`:freeze-deploys`.
- **`ebman action` verbs now write audit-log entries and fire `notify_webhook`** — expect new posts from headless dispatches.
- **Stricter argument parsing everywhere**: value flags reject a missing value or a following flag (`lint --fix --yes --env` with no value used to auto-fix the *entire fleet*); unknown flags and unknown subcommands exit 2 instead of being ignored or launching the TUI.
- **`~/.cache/ebman/` artifacts are chmod 0600**, including pre-existing files — grant access explicitly if a log shipper reads them.
- **Interactive SSM sessions (`s`, `:ssh`) are treated as writes** — blocked in read-only mode and on pinned envs.


### Fixed / Refactored — max-review round 2 + live app testing (2026-08-20)

Three review lenses over the fix-phase commits plus hands-on testing (CLI matrix against the live fleet, MCP hostile-input battery + 40-call flood, the TUI driven headlessly over the control socket in demo and real-fleet sessions — zero panics). Fixed: the worker-queue error-honesty fix's own two leak paths (primary-error + empty fallback; `queue_stats` errors) with an error-path mock test; one oversized/invalid MCP line no longer kills the session (FramedRead's post-error `None` is resumption, not EOF — verified live); two more webhook-drain bypass exits plus the TUI quit path; the `take_value` class completed (explain/versions/ctl/`--control-socket`, with SUN_LEN validation after a live bind failure was found to be tracing-only); 0600 now migrates pre-existing files (found live on ebman.log); the env-var editor temp file is 0600 and always cleaned up; log-tail boundary-millisecond duplicates deduped by event id; the DLQ chip renders `(stale)` when its depth survived a failed check; DLQ delete-confirm keyed by message id (refresh-safe); form cursor-follow made exact (no wrap); ascii glyph fallbacks completed; the `warnings_to_stderr` gate no longer arms for flag-launched TUIs.

**ui.rs submodule split** — the last deferred architecture item: `ui/overlays.rs` + `ui/detail.rs` + `ui/help.rs` carved out of the 9,400-line root (now ~5,000), app/-pattern, zero call-site churn, render-smoked across every moved draw path.


### Fixed / Changed — the 0.27 queue, retired (max-review remainders, all four phases)

**Phase 1 — error honesty & async correctness:** `describe_worker_queues` errors are errors, not "no queues" (per-env reconcile keeps DLQ depths on fetch failure — AccessDenied/throttle can no longer silently clear an alert); logs-tail follows `FilterLogEvents` pagination with a watermark that only advances past received events (mock-tested — no more silent line drops during spikes); Cost Explorer pagination + non-finite filtering; webhook POSTs drain before one-shot CLI exits (the outcome POST was being cancelled at runtime drop); `AppMsg::Rebuild` carries a spawn epoch so rapid context switches settle on the LAST choice; the events panel cursor-follows (its scroll was dead state); forms scroll to the focused field on small terminals.

**Phase 2 — four batches:** *CLI parity* — the `take_value` guard extended to every subcommand parser, unknown subcommands error with help instead of launching the TUI, `envs` rejects unknown flags, `versions --json` emits `created:null`, project-config parse failures warn instead of silently dropping profile pins, `ctl` rejects newlines, rollout regions deduped, `audit --tail` re-reads torn lines, watch interval is start-to-start. *Security hygiene* — 0600 on audit.log / ebman.log / crash reports / explain cache; control.sock gains SO_PEERCRED same-uid checks (closes the chmod race); audit free-text fields auto-quote (injection round-trip test); the bug-report scrubber stops mojibake-ing multibyte text. *TUI-UX* — DLQ fresh loads select row 0, `p` purge gated to DLQ view, DLQ fetches carry queue identity (an `m`-toggle mid-fetch can't show the wrong queue), watchdogs disarm honestly when an env leaves the fleet, help-restore ghost states cleared on context switch, Detail Logs scroll bounded, saved-configs windows budget for group headers, ascii icon-mode covers the straggler glyphs. *MCP protocol* — batch arrays/scalars answer `-32600`, `id:null` is a notification, stdin line-capped at 16MB via LinesCodec, **drift redaction now covers `ebman drift` (`--no-redact` opts out) and the TUI `:drift` overlay**, EBL015 warnings surface in MCP lint results.

**Phase 3 — architecture:** new `src/probe.rs` (health-check probe helpers out of app.rs); `rewrite_credential_error` relocated to aws.rs; MCP `append_string_array` generalization. Deferred with reasons: ui.rs submodule split (own session), MCP registry unification (gated on v2 `--allow-writes`). Wontfix by decision: unicode display-width column math, serde_yml alias hardening in llm.rs, `audit --tail` batch-vs-stream text alignment.


## [0.26.1] — 2026-08-20 — same-day patch: the max-depth review's Critical fixes

### Fixed — 0.26 max-depth review (6 parallel lenses over the whole codebase, post-release)

Eight Critical-class findings, all fixed:

- **TUI `:rollout` bypassed the entire safety stack** — no `deny_write`, so it dispatched multi-region deploys during `:incident` freezes, in read-only sessions, and against pinned envs (remotely scriptable via `ebman ctl`) — and wrote no audit lines. Now gated at plan time + re-checked per-region dispatch, with the CLI's dispatched/completed audit pair. The continuation also no longer dispatches to regions that failed pre-flight.
- **DLQ single-message delete (`x`) had no write gate** — now `deny_write`-gated like every sibling DLQ op (and its toast no longer claims a "resend").
- **`ebman action` ignored safety pins entirely** — rebuild/restart/terminate/deploy/rollout now refuse pinned targets (exit 3, the shared `pin_reason` check) and write dispatched/completed audit lines (headless dispatches were invisible to the audit log and webhook).
- **The MCP `audit_log` tool served exact secret values** (`value=` extras from `:set-option` / `lint --fix` lines) — now redacted under the same contract as `get_option_settings`, keys visible.
- **The SSO-expiry warning never fired for AWS CLI v2 users** — the cache scan counted 90-day client-*registration* blobs as session expiry; only access-token blobs count now.
- **`ebman lint` / `ebman drift` exited 0 on AWS-layer errors** — a fully-failed run (expired creds in CI) passed green. Degraded runs now exit 1 (issues still win at 3), and `--baseline` refuses to snapshot a degraded run (previously grandfathering whatever the outage hid).
- **DLQ list view panicked on multi-byte message bodies** (byte-slice at 80) — char-safe truncation, mid-incident TUI crash gone.
- **Context switches left forms and batch selections alive** — a `^S` after `:region`/`:account` could dispatch a write against a same-named env in the new account. `apply_rebuild` now clears forms, multi-select, DLQ state, and the per-env caches.

Important fixes in the same pass: `--interval 60s` (the docs' own example) now parses — `parse_window_ms` gained a seconds unit, overflow rejection (`999999999999d` panicked in debug / silently filtered everything in release, including via the MCP `since` arg, which left the request unanswered forever), and a chrono-safe bound; lint's value-flags reject missing/flag values (a forgotten `--env` value on `--fix --yes` silently widened scope to the whole fleet; `--rules --json` silently disabled the CI gate); watch-mode Ctrl-C is no longer lost mid-cycle; `--fix` output respects `--json`/`--quiet`; interactive SSM sessions (`s`, `:ssh`) are write-gated like `:ssm-run`; drift discovery skips remote-backend pointer files (`.terraform/terraform.tfstate` with no resources parsed as "zero envs" → false all-clear in CI, shadowing real state); `:upgrade`'s compatible-platform filter matches again (ARN-order bug + `begins_with`); SSM AccessDenied no longer masquerades as instance timeout; the MCP server survives invalid-UTF-8 stdin (was: silent exit 0), bounds its writer channel and frame-level concurrency, stops on closed stdout, and drift degrades per-env like lint; the dead-but-documented `]`/`[` saved-view binding works; tail `g` no longer leaves `j` dead for ~63k presses; the per-frame overlay deep-clone (up to 2000 events per draw) matches by reference; the Detail/Events search highlight uses theme tokens; `lint --fix --dry-run` on a pinned env no longer exits 1; the `[explain] enabled` config shape in the refusal message/help matched a form the parser can't read — corrected to dotted; docs corrected (outbound-HTTP list, `notify_webhook` un-trimmed, inline-comment warning, pin-enforcement scope).

Deferred to 0.27 with reasons (each needs live-AWS verification or its own design pass): Cost Explorer pagination (+24h cache of partial data), logs-tail `next_token` follow (silent line drops under load), worker-queue error conflation (AccessDenied reads as "no queues", blinding DLQ alerting), webhook-POST drain before CLI exit (fire-and-forget races `process::exit`), rebuild-epoch ordering for rapid context switches, events-panel cursor follow, form scrolling on small terminals, control.sock chmod-race, 0600 cache files, ascii icon-mode stragglers, `.candor` report sweep of remaining minors recorded in BACKLOG.

## [0.26.0] — 2026-08-20 — the MCP server: ebman's read surface as agent tools

Theme: **agent access + lint completion.** The MCP server was spec'd, built, live-dogfooded against the real fleet, and hardened by review in one cycle — and the dogfooding itself surfaced the demand for EBL018 (a real fleet's health flapping traced to unfiltered scanner traffic) plus a Critical redaction gap the pre-tag review caught before it ever shipped.

### Added — `ebman mcp serve`: the MCP server (0.26 HEADLINE)

- **Stdio MCP server exposing ebman's read surface as agent tools** — `claude mcp add ebman -- ebman mcp serve` and Claude Code can query fleet state first-class. Hand-rolled JSON-RPC 2.0 (five methods, `serde_json` parse + house-style emit; no SDK dep), pinned `protocolVersion` with golden `initialize`/`tools/list` frame tests, concurrent `tools/call` bounded at 30s (a slow lint fan-out can't starve `ping` — verified live), stdout protocol-only.
- **Eight read tools**, each output-capped and carrying its coverage caveats in the description (EBL011/016/020 can't fire in the `lint` tool and the description says so): `list_environments` (the `envs --json` schema verbatim), `lint`, `get_option_settings` (**env-var values + DBPassword redacted by default**, `--no-redact` opts out), `drift`, `audit_log`, `recent_events`, `list_versions`, `fleet_cost` (cache-only — never calls Cost Explorer).
- **`--demo` is the zero-AWS e2e harness**: the synthetic fixture fleet served through the real tool layer, with a planted EBL014 finding and a fake secret so demo lint and redaction both demonstrate something. 9 new tests + a live stdio smoke.
- Expired-credential tool errors surface as the `aws sso login --profile X` hint via a new shared `rewrite_credential_error` (extracted from the TUI's `format_aws_error` — signal lists now live once).
- v1 is **reads-only**; writes (`--allow-writes`) remain a spec'd v2 with their own safety review.

### Added — lint completion: EBL018 + EBL015 (the 0.25 holds, demand surfaced)

- **EBL018 — prod env's ALB has no WAF WebACL** (Warn, Manual fix). Probe-gated like EBL020: for prod-named envs (`prod`/`production`/`prd`, case-insensitive; escape hatch `lint.disable`) with `LoadBalancerType=application`, a `wafv2:GetWebACLForResource` probe (new `aws-sdk-wafv2` dep, lazily-built client) checks the env's ALB; no association fires the rule. Classic ELBs are structurally out of scope (WAFv2 can't attach to them). Demand surfaced 2026-08-20: live dogfooding traced two days of enhanced-health flapping to unfiltered `.env`/path-traversal scanner sweeps 500-ing against Tomcat — exactly the traffic a WebACL absorbs. Registry 18 → 19.
- **EBL015 — custom platform with no versions published in 180+ days** (Info). **The first account-level rule**: a pure `stale_custom_platform_issues` pass outside the per-env registry (dates come from per-platform `DescribePlatformVersion` via new `AwsClient::latest_platform_version_date`), firing with `env_name: None` — the fleet-wide slot the `Issue` struct reserved from day one. Skipped when lint is scoped to a single `--env`; honours `lint.disable` at its call sites; runs in both `ebman lint` and the MCP `lint` tool.
- The lint-rules roadmap is now empty — every spec'd rule ships.

### Changed — MCP server follow-ups from live dogfooding

- **The `lint` tool fans out per-env input fetches concurrently** (order-preserved) — serial cost was ~2s/env, which brushed the 30s tool bound on large fleets.
- **`fleet_cost` no longer renders `-0.00`** for an empty cost cache (f64's `Sum` folds from `-0.0`; normalised + regression-tested).
- The `lint` tool description stopped claiming EBL020 can't fire there — the shared assembly path has run the X-Ray probe since the decomposition landed; caveats now state exactly EBL011 + EBL016.
- `docs/headless.md` documents the region-resolution gotcha (a shell-exported `AWS_REGION` beats profile config; pin with `claude mcp add --env AWS_REGION=...`).

### Refactored — TailView extraction (the queued 4-module cut)

- **New `src/app/tail.rs`**: `TailView` (shared scroll/follow/regex-filter state embedded in both tail overlays), `handle_tail_key` (the shared key surface — `handle_log_tail_key` and `handle_event_tail_key` are now thin wrappers; LogTail keeps only its Tab group-switcher), `reap_tail_task` (the abort+session-bump teardown contract, previously copy-pasted at six sites), and `tail_window_start` (the follow/scroll window math both renderers duplicated). 5 new tests on the extracted surface.
- `ui.rs`: the two tail renderers share `draw_tail_overlay_chrome` (popup, windowing, filter/error/hints footer, titled paragraph); each keeps only its line formatting and title.
- Net: ~240 duplicated lines retired; behaviour pinned by the existing reap/session regression tests, which pass unchanged.

### Pre-tag review (2 agents: architecture, bugs) — 1 Critical + 3 Important + 6 Minor, all addressed

- **Critical: the MCP `drift` tool leaked the secrets `get_option_settings` redacts** — tf configs routinely pin env-var values, and a drifted secret shipped both its tf and live values to the MCP client despite the server's redaction default. Drift reports now pass through the same redaction contract (the drifted signal survives; `--no-redact` disables); regression test proves no secret reaches the payload.
- **MCP `lint` no longer all-or-nothing**: env input-fetch failures skip that env and surface in a `skipped_envs` array (the CLI's degraded-cycle tolerance, in tool-result shape) instead of discarding every successful env; the tool description tells the agent to check it. Fan-outs (lint + the previously-serial `drift`) are now bounded at 4 concurrent fetches so a large fleet can't provoke AWS throttling.
- **EBL015 assembly extracted** to a shared `fetch_stale_platform_issues` (was duplicated across CLI and MCP with drift-prone gate conditions); `EnvLintInputs::bare` retires the three all-`None` literals.
- Minors: demo fleet-wide `recent_events` globally sorted newest-first before the cap; `audit_log` tool returns a JSON array (was JSON Lines, uniquely among the tools) and floors `limit: 0`; `list_versions` gains a cap (200); id-less JSON-RPC frames are treated as notifications and never answered (no more `"id": null` responses); a doc-comment fusion in cli/lint.rs untangled.
- Deferred to 0.27 with reasons (architecture agent's queue): relocating `rewrite_credential_error` + probe helpers out of app.rs (~30 min, mechanical), the ui.rs submodule split (next UI-heavy cycle), MCP tool-registry unification (gated on v2 `--allow-writes`), per-tool client-construction dedup (config resolution is network-free — milliseconds).

### Refactored — 0.25 review queue (3 of 5)

- **`Config::pin_reason`** — the safety-pin check's three copies (audit replay, lint `--fix`, and the spec'd MCP v2) collapsed into one tested home in config.rs. TUI keeps its richer session-gate composite by design.
- **`cli/lint.rs run()` decomposition** — per-env input fetch + context assembly extracted into `fetch_env_lint_inputs` / `build_lint_context` / `run_rules_for_env`, shared verbatim by the MCP `lint` tool (the reason this was the MCP prerequisite).
- **Replay split** — `ebman audit replay` moved to `cli/audit_replay.rs` (~470 lines out of the log reader it started in); dispatch unchanged.
- The `TailView` extraction landed later in the same cycle (see above), making it 4 of 5; the LintContext probe-fields note stays recorded in BACKLOG (no code change until ~6-8 probe fields).

## [0.25.0] — 2026-07-15 — incident operations: :incident mode + :event-tail + audit replay + lint completion

Theme: **incident operations** — the 0.25 lineup. The three big items serve the same operator moment (something's on fire across the fleet) and compose with machinery that already existed.

### Added — incident story

- **`:event-tail`** (alias `:tail-events`) — live cross-fleet EB event stream: every env in the current context merged into one overlay, the console's flat event firehose in-app. First batch shows the fleet's most recent events; a 5s poll with a `start_time` watermark ships only what's new (DescribeEvents is throttle-sensitive, hence slower than logs-tail's 2s). Ring-buffered at 1000 events; `j`/`k`/`g`/`G` scroll/follow, `/` regex filter over env + application + severity + message, ERROR/WARN rows tinted. Same session-id + generation guards as `:logs-tail`; torn down on context switch. 5 new tests including a styled render assertion.
- **`:incident START "headline"` / `:incident END`** — incident mode as one gesture: START freezes deploys fleet-wide (the same session-scoped lock as `:freeze-deploys`, reason = the headline), pins a red `🚨 INCIDENT` header banner with a running clock, and writes an `IncidentStart` audit line; END thaws, clears the banner, and writes `IncidentEnd` with the duration. Re-issuing START updates the headline without resetting the clock. Freeze refusal toasts point at `:incident END` (not `:thaw-deploys`) while an incident is active. Deliberately minimal — auto-`:why` / auto-logs-tail can grow onto START if the composite earns use. 5 new tests.
- **`ebman audit replay LINE_ID [--yes]`** — re-dispatch a previously-audited action for incident review. `LINE_ID` is a prefix of the line's RFC3339 timestamp (the first `ebman audit` column); ambiguous prefixes refuse with candidates listed. Supported: Rebuild / Restart / Deploy (needs `version=` on the line) / Terminate (needs `--yes`, exit 3). Replays against the line's original profile + region. **Safety pins (`safety.envs.*` / `safety.accounts.*`) are enforced** — the first `ebman action`-shaped CLI path to do so — and the replay writes its own `replay_of=`-tagged dispatched/completed audit lines. 10 new tests.

### Added — lint completion

- **EBL014** — ASG scaling on the legacy default network metric (`aws:autoscaling:trigger MeasureName=NetworkOut/NetworkIn`) while the ASG genuinely scales (`MaxSize > MinSize`). Warn, Manual fix. (Reshaped from the roadmap's "deprecated CW namespace" framing — EB's trigger namespace has no CW-namespace key; the honest checkable signal is the legacy measure itself.)
- **EBL016** — live health-check probe failing, behind **`ebman lint --probe-live`** (CLI-only; one curl HEAD per env with the Deploy confirm modal's probe helpers, too slow for default lint). A failed probe (non-2xx / timeout / connect) fires; a failed *probe run* skips — never a false positive.
- **EBL020** — X-Ray enabled but the instance-profile role can't write traces: an `iam:SimulatePrincipalPolicy` probe of `xray:PutTraceSegments` (CLI-only, run only when `XRayEnabled=true` so the common path pays no IAM calls) came back denied. New `AwsClient::instance_profile_role_arn` resolves the EB option value (name or ARN) to the simulatable role principal — SDK-compiled, call shape unverified live (same status the ACM fetch shipped with).
- **`ebman lint --watch --webhook URL`** — POST findings through the existing `notify_webhook` body shape when the issue set *changes* between cycles (keyed by `lint::issue_identity`, the baseline key) — no re-paging the channel with the same warnings every interval, and the dirty→clean transition sends an explicit all-clear. Requires `--watch`; 3 new arg-parse/summary tests.
- Rule registry: 15 → 18 (EBL014 / EBL016 / EBL020). EBL015 (stale custom platform) and EBL018 (prod without WAF) stay on the roadmap with recorded reasons — each needs new AWS surface (`DescribePlatformVersion` dates / an `aws-sdk-wafv2` dependency) that can't be verified here.

### Pre-tag review (2 agents: architecture, bugs) — 3 Important + 6 Minor findings, all addressed

- **Event-tail first batch no longer clamps its watermark to local `now()`** — events landing between the server-side snapshot and the local clock (eventual consistency / clock skew) were permanently skipped by the second poll. Watermark is now newest-event+1ms.
- **`lint --watch --webhook` no longer posts a false all-clear during an AWS outage** — a cycle that skipped any region/env on a fetch failure is marked degraded: no page, baseline unchanged, next full cycle compares against the last good state.
- **`audit replay` account-pin bypass closed** — lines written under default creds (`profile=-`) are now pin-checked against the ambient `AWS_PROFILE` the dispatch will actually run under (same fallback `lint --fix` uses).
- Minors: incident pill glyph is ascii-safe (`!!` fallback) and its headline capped at 60 chars (a longer one evicted every lower-priority pill); `:incident END` says "deploys were already thawed" when a mid-incident `:thaw-deploys` beat it; replaying an `outcome=err` line prints a note; EBL016's volatile failure reason moved out of `fields` so it can't churn baselines/webhook identity; webhook delivery failures reach stderr in CLI mode (opt-in flag — TUI stays tracing-only); event-tail title shows `shown/held` counts while filtered.
- Architecture verdict: nothing tag-blocking; five refactor candidates recorded in BACKLOG for 0.26 (shared `TailView` extraction, `Config::pin_reason` helper, `cli/lint.rs run()` decomposition, replay module split, LintContext probe-fields note).

### Fixed

- **Tail pollers no longer outlive their overlay.** Opening another overlay on top of `:logs-tail` (and the new `:event-tail`) without closing it first used to leave the polling task running invisibly — hitting CW Logs / DescribeEvents until a context switch. The next poll result now reaps the orphaned task and bumps the session so queued messages drop. The `:logs-tail` half is a fix for behavior that shipped in 0.9. +2 regression tests.
- Four stale BACKLOG checkboxes (lint input caching → shipped 0.21; `:diff --ignore-keys` ×2 → 0.23; ARM64 tarball → 0.23) corrected with annotations.

## [0.24.0] — 2026-06-08 — cursor-aware text editing everywhere + tb-tui-common is its own crate + structural refactors

The headline is operator-facing: **every text-input prompt is now cursor-aware**. The rest is structural — the shared TUI crate moved out into its own repo, and three long-deferred refactors landed — plus a two-layer render-test harness so the UI's visual invariants are now test-covered.

### Added — cursor-aware text editing in every prompt

- **The `/` filter, `:` command line, `^K` palette, `'` name-jump, pickers, Detail/Logs search, and type-to-confirm fields all share one cursor-aware single-line editor.** Insert mid-string, `←`/`→` to move, `Home`/`End` (or `^A`/`^E`) to jump, `^W` word-delete, `Backspace`/`Delete` — instead of the old append-only buffers. The caret renders at the real cursor column (search/filter footers keep a caret-at-end glyph). The widget lives in the shared `tb-tui-common` crate (below), so the same editor backs pgman too.

### Changed — `tb-tui-common` extracted to its own repository

- The shared TUI helpers (font probe, overlay sizing, theme contrast, splash, atomic-write, and the new `TextInput` widget) moved out of the ebman monorepo into **[github.com/tombaldwin/tb-tui-common](https://github.com/tombaldwin/tb-tui-common)** (history preserved). ebman and pgman both depend on it from crates.io, so a fix to the shared layer lands in both. No behaviour change for ebman users.

### Refactored — three deferred structural cleanups

- **`App.cfg: ResolvedConfig`** — the dozen config-derived mirror fields (required_tags, accounts, runbooks, safety pins, command aliases, …) collapsed into one nested struct (deferred 4× since 0.16).
- **Typed audit helpers** — the remaining hand-rolled `append_raw` action sites moved to typed `append_action_skipped` / `append_action_undone` / `append_dlq_op` helpers (wire format byte-preserved). Only the passive red-transition event stays raw.
- **DLQ handler extraction** — the `Mode::Dlq` control flow moved to `src/app/mode_dlq_handlers.rs`, completing the `spawn_*` cut.

### Added — styled render-test harness

- A `TestBackend`-backed `render_buf` + cell-style helpers let tests assert on **colour, not just text** — health-tier dots, the cost-column red tint, the DLQ amber pill, redaction blocks, and caret placement are now regression-covered. Six new render tests; `tb-tui-common` published 0.1.1 → 0.1.3.

### Fixed

- **Super/Cmd-modified chars were typed as text** into every input after the migration (the shared `handle_key` checked only Ctrl/Alt). `tb-tui-common 0.1.3` restores the `CONTROL|ALT|SUPER` guard the old code enforced. Caught by the pre-tag code review.
- **A configured project (`.ebman`) / EB-CLI filter prefill could render the first frame unfiltered** — `App::new` set the filter after the initial `rebuild_view()` with no follow-up; now rebuilds. (Benign in practice; fixed for robustness.)

## [0.23.0] — 2026-06-04 — `:diff --ignore-keys` + filter-rebuild fix + ARM64 Linux + IRONWOOD demo reskin

A small features-and-polish release: one operator-facing command flag, a real view-staleness bug fix, an ARM64 Linux build target, and a reskin of the `--demo` fixture used for the README hero gif.

### Added — `:diff --ignore-keys "k1,k2"`

- **The env-metadata `:diff` now takes the same `--ignore-keys` flag `:config-diff` already had**, suppressing matching rows so the comparison shows only what you care about. Matches the field labels case-insensitively (`name`, `application`, `tier`, `status`, `health`, `platform`, `version`, `cname`, `updated`); `version_label` also matches the `version` row for parity with `:config-diff`. Works with both `:diff ENV` and `:diff ENV-A ENV-B`. The dispatch moved into a `cmd_diff` helper (mirrors `cmd_config_diff`); excess positionals are now rejected rather than silently dropped. Pure helper `diff_field_ignored` + tests.

### Fixed — stale view when re-opening filter mode

- **Pressing `/` to start a new filter while one was already active left the old filtered subset on screen** until the next keystroke. `/` cleared `self.filter` without rebuilding the cached view (violating the house rule that filter mutations call `rebuild_view()`). Now rebuilds immediately, so the full fleet is back the moment filter mode opens. Surfaced while rendering the demo gif's closing reveal; +1 regression test.

### Added — ARM64 Linux release artifact

- **`aarch64-unknown-linux-gnu` added to the release matrix**, built natively on a `ubuntu-24.04-arm` runner (no cross-compile). Homebrew picks it up via a new `OS.linux? && Hardware::CPU.arm?` branch; `scripts/update-formula.sh` fills its sha at release time. Operators on Graviton / ARM Linux no longer have to `cargo install` from source. (First build runs on this tag — if it needs adjustment the draft release simply won't cut, nothing partial ships.)

### Changed — `--demo` fixture reskinned to the PROJECT IRONWOOD world

- The synthetic `--demo` fleet behind the README hero gif moved from `ledgerly` to `poly` (a nod to the ARG hidden in the Polymorphism website), including a Grey/health-unknown `ironwood` environment on a deliberately-divergent platform. No behavioural change to ebman — fixture data + the canned SSM-session text only. Demo gif re-rendered.

### Docs

- Documented `:fleet-cost` and `:promotions` in `docs/commands.md` (shipped in 0.20.0, never added — caught by the release docs audit).

## [0.22.0] — 2026-06-01 — CLI test coverage + batch safety-pin fix + webhook→reqwest + spawn_* refactor finished

A hardening release: no new operator-facing features, but a real safety fix, the first test coverage for the CLI surface, and the completion of the long-deferred `spawn_*` cluster refactor (the remaining 5-of-6 from 0.21).

### Fixed — batch ops bypassed per-env / per-account safety pins

- **`:batch-rebuild` / `:batch-restart` / `:batch-deploy` / `:batch-tag` / `:batch-untag` / `:batch-set-option` now honour per-env and per-account read-only pins.** Previously the batch entry points gated only on the global `read_only` flag, so an env pinned via `safety.envs.NAME.read_only = true` (or a `safety.accounts.PROFILE` lock, or an active `:freeze-deploys`) could still be batch-written — the single-env write paths already gated correctly via `deny_write`/`is_read_only_for`, but the batch paths didn't, and `spawn_batch_*` carry no gate of their own. New `App::deny_write_batch` refuses the **whole** batch if any selected env is locked (refuse-all, not skip-some — a pin shouldn't be silently routed around for the unpinned remainder), naming the locked envs so the operator can deselect them; the env-independent gates (global / `--demo` / freeze) keep their familiar whole-fleet message. Found in a code-review pass; +4 tests.

### Added — CLI subcommand test coverage

- **First arg-parse tests across `src/cli/*.rs`** (previously zero). Each subcommand's inline argv parsing — which called `std::process::exit` directly, the reason it had been untestable — was extracted into a pure `parse_*_args() -> Result<…>`, with `run()` mapping the error to `eprintln` + `exit`. Covers `versions`, `drift`, `action` (incl. the destructive→exit-3 gate as distinct from usage-2), `lint` (the full cross-flag validation matrix + `--interval` grammar + the value-flag `--baseline --json` trap), `audit` (deterministic `--since`→window), `ctl`, `explain`. +42 tests, all behaviour-preserving.

### Added — lint robustness

- **Lint `fix()` payload invariant test.** `rules_satisfy_trait_invariants` now also asserts that when a rule fires and offers a fix, the `FixAction` payload is well-formed (no empty namespace/name/value/description on `SetOption`, no empty `Manual` instructions) — guarding the `UpdateEnvironment` write path against a future malformed-fix rule.
- **`audit::append_extras` wire-format golden pin** confirmed in place (the `key=value` / `key="..."` encoding downstream audit consumers depend on).

### Changed — webhook transport

- **`notify_webhook` audit fan-out migrated from a `curl` shell-out to the async `reqwest::Client`** already used by `llm.rs` (no new dependency; `rustls` backend already wired). 10s timeout; non-2xx and transport errors log a structured `tracing::warn` (parity with the old curl stderr path). The log-tail S3 fetcher still uses `curl`, so the Homebrew `depends_on "curl"` stays.

### Internal — `spawn_*` cluster refactor finished (5 of 6)

- **The remaining four clusters moved out of `app.rs`** into their own modules, completing the refactor begun with `spawn_why_red` in 0.21: `spawn_batch` (4 methods), `spawn_dlq` (5, leaving the interleaved `handle_dlq_key` in place), `spawn_rollout` (2), and `spawn_detail` (10, gathered from six scattered locations). Pure relocations (`fn` → `pub(super)`); each landed as its own build+clippy+test-green commit. `app.rs` is now 21,657 lines, down from 22,410 at the start of the sweep. The adhoc spawn singletons (`spawn_action`, `spawn_confirm_lint`, `spawn_refresh`, …) stay inline — they don't form a cohesive module. Closes the refactor deferred from 0.15–0.20.

### Internal — backlog hygiene

- Backlog triaged against the actual source: marked stale-shipped entries done with file:line proof (EBL013/017/019, `:fleet-cost`, `:promotions`, `ebman versions`, the lint docs, the append_extras golden), withdrew a redundant entry (`ebman lint --explain`, already covered by `ebman explain`), and corrected an over-claim (`:diff --ignore-keys` is genuinely pending — `--ignore-keys` shipped on `:config-diff` only).

## [0.21.0] — 2026-05-29 — Lint input caching + audit migration finish + rule-dev guide + spawn_* cluster move (1 of 6)

The 0.19/0.20 push left ResolvedConfig and the rest of the spawn_* cluster moves as the last big refactors. 0.21 does Part 1: lint input caching (real latency win, ~200ms per repeated modal-open), the remaining standard-shape `append_raw` migrations in `src/app.rs`, the `docs/rule-development.md` extensibility guide, and the first spawn_* cluster move (`spawn_why_red_*`, 6 methods) as a proof of pattern for the remaining 5 clusters.

### Added — lint input caching

- **`App.env_tag_cache` + `App.env_health_cache`** with a 60s TTL. `spawn_confirm_lint` reads from cache before kicking the inline `list_tags` + `fetch_env_instance_counts` fetches; cache hits skip the corresponding fetches entirely. Modal-open latency drops from `max(t_opts, t_tags, t_health)` to `t_opts` when both inputs are cached (the typical case for repeated modal-opens against the same env). Cache writes go via a new `AppMsg::LintInputsCached` side-channel emitted after fresh fetches land. Caches cleared on context switch (same env-keyed cleanup as `worker_dlq_depths`). 0.18 review item.

### Changed — audit migration

- **10 more `append_raw` sites in `src/app.rs` migrated to `append_action_dispatched`**: SsmSession (2 sites: instance-id from cmd_ssm + picker, plus 1 from cmd_ssh), AutoRollback, UpdateOptionSettings (2 sites, deduped via replace_all), ConfigApply, ConfigDelete, DeployFromS3, batch-Deploy, TerminateInstance. Wire-format change for these sites: the `key=value` extras are now in the typed extras slice rather than the hand-rolled detail string, so values containing whitespace or quotes are properly escaped by `append_extras`. Behaviour-compatible for the operator-visible audit log.
- **Remaining `append_raw` sites kept deliberate.** DLQ ops (`dlq-resend`, `dlq-purge`, `dlq-replay`, `sqs-delete`), `stage=event kind=red_transition`, `stage=skipped` / `stage=undone` — these don't have a natural "completed" stage and the existing shape is the right one. Tracked as a 0.22+ follow-up if/when typed helpers for those non-action shapes (`audit::append_dlq_op`, `audit::append_event`, etc.) prove worth the surface area.

### Added — docs

- **`docs/rule-development.md`** — Full "how to add a new lint rule" guide. Walks through the `Rule` trait, the `LintContext` builder pattern, `FixAction` variants, test conventions, house conventions (pure detection, applies/fix consistency, stable field names), and the four lint call sites that need updating when a rule needs new external inputs. Closes the loop on the rule engine being a developer-extensible surface.

### Internal — `spawn_*` cluster refactor (1 of 6)

- **`spawn_why_red_*` cluster moved** to `src/app/spawn_why_red.rs` (6 methods: `queues`, `dlq_peek`, `events`, `alarms`, `instances`, `deploys`). Pattern is clean — each method is a `spawn_aws`-or-demo-fixture shape with a typed `AppMsg::WhyRed*` message. New file is ~150 lines; `app.rs` shrinks by the same amount. This is the proof-of-pattern for the remaining 5 clusters; doing more in one session compounds the risk of subtle compile breaks I'd need to chase down. **Tracked for 0.22**: `spawn_detail_*` (10 methods), `spawn_dlq_*` (4), `spawn_batch_*` (4), `spawn_rollout_*` (2), `spawn_logs_*` + adhoc spawns.

### Honestly-still-deferred

- **`App.cfg_resolved: ResolvedConfig` sub-struct** — 30+ field-access rewrites with subtle Vec/Option borrow patterns. Genuinely needs focused human review at each site. The refactor is "boring but risky" — one missed site or wrong-borrow can silently change behaviour. Tracked for 0.22 as the headline item with dedicated time.
- **Remaining 5 `spawn_*` clusters** — same pattern as `spawn_why_red_*`, just 30-45 min each with build/test verification in between. Tracked for 0.22.
- **`ebman audit replay <line-id>`** — the audit-line → CLI subcommand dispatch mapping is sprawling (each `action=X` needs its own dispatch arm). Cleaner shape: print the equivalent `ebman action ...` command as a copy-paste line, no automatic dispatch. Even that is its own design surface. Tracked for 0.22.
- **EBL014/015/016/018/020** — each rule needs detection-shape verification against a live EB env. Shipping with a guess would either over-fire (false-positive against legit envs) or under-fire (miss real cases). Held until a live verification cycle.

### Tests

780 tests green (no new tests this release — the changes are refactor / migration / caching, all behaviour-preserving on the operator-visible surface). Build + clippy clean.

## [0.20.0] — 2026-05-29 — Two new lint rules + fleet-cost + promotion lineage + rule docs

Continuation of the 0.19 candidates push. Bigger refactors (ResolvedConfig, spawn_* clusters, finish app.rs audit migration, lint input caching, ebman audit replay) remain deferred for focused review — each has enough surface that landing them in an autonomous-mode burst is the wrong shape. This release ships the medium-scope items that have clear designs and verifiable detection.

Theme: **rule engine depth + small operator surfaces.**

### Added — lint rules

- **EBL013 — Launch configuration ASG (legacy)** (Warn, Manual fix). Detection: any non-empty option in the `aws:autoscaling:launchconfiguration` namespace. AWS is sunsetting EC2 launch configurations (no new account onboardings since 2024-12-31); EB envs on the legacy shape will face migration friction. Fix=Manual (migration needs an env rebuild + capacity-loss planning). +3 tests.
- **EBL019 — AllAtOnce on multi-subnet env** (Warn, `SetOption DeploymentPolicy=Rolling` fix). Stronger version of EBL001: detection is EBL001's condition (`AllAtOnce` + `MaxSize>1`) AND `aws:ec2:vpc:Subnets` has 2+ subnets. The subnet heuristic is the cheapest proxy for "multi-AZ" — EB doesn't expose AZ mapping in option settings, so we infer from subnet count. False-positive possible on the rare case where two subnets live in the same AZ; operators can `lint.disable = ["EBL019"]` to suppress. +4 tests + 1 helper test (`parse_csv_value`).

### Added — operator features

- **`:fleet-cost`** — One-screen overlay summarising `App.costs` (populated by `:cost on`) across the fleet: total $/mo, broken down by application, tier, and health. Reads the existing 24h-cached Cost Explorer data; no AWS calls. Flags stale cache (>24h) and uncovered envs (no cost data yet). +4 tests for the pure `render_fleet_cost` helper.
- **Promotion lineage tracking + `:promotions` overlay** — When `:promote-env SOURCE TARGET` runs, the SOURCE → TARGET → version triple is captured in `App.promotion_history`. The `:promotions` overlay surfaces the chain newest-first: useful for post-mortem "this version was promoted from staging → uat → prod (at T)" lineage tracing. In-memory only (cleared on context switch alongside the other env-keyed state); state.toml persistence is a 0.21+ follow-up since the hand-rolled state parser needs schema migration. +1 test for the pure `render_promotions` helper.

### Added — docs

- **`docs/lint-rules.md`** — Single-page reference for every lint rule. Includes detection logic, fix shape, why-it-matters, and per-rule examples. Linked from `docs/commands.md`'s `:lint` entry. Source-of-truth for ops teams writing their `lint.disable` config. Mirrors the clippy lint docs structure.

### Tests

780 tests green (up from 767 in 0.19.0). 13 new tests:
- 3 EBL013 tests (fires on legacy namespace / doesn't fire on launch-template / doesn't fire on empty option)
- 4 EBL019 tests (fires on AllAtOnce multi-subnet / doesn't fire single-subnet / doesn't fire Rolling / doesn't fire MaxSize=1)
- 1 `parse_csv_value` helper test (padded entries, empty values)
- 4 `render_fleet_cost` tests (breakdown / uncovered envs / stale cache / no-freshness-line)
- 1 `render_promotions` test (newest-first ordering + version label)

### Deferred to 0.21 / later (each warrants focused review)

- `App.cfg_resolved: ResolvedConfig` sub-struct — touches 30+ read sites
- `spawn_*` clusters → `src/app/spawn_*.rs` grouping — 61+ methods, mechanical but invasive
- Remaining ~20 `append_raw` sites in `src/app.rs` — needs new typed helpers for SSM / DLQ / CW Logs shapes
- Lint input caching on `App` (env_tag_cache + env_health_cache) — needs new AppMsg variant + careful TTL handling at 3 spawn sites
- `ebman audit replay <line-id>` — the audit→CLI dispatch mapping is sprawling; needs design
- EBL014/015/016/018/020 — each needs live-EB verification of the exact detection shape
- `docs/rule-development.md` — better as a focused docs cycle after a few more rules ship

## [0.19.0] — 2026-05-29 — Test pinning + new lint rule + small operator wins

Autonomous slice through the 0.19 candidates list. The big foundation
refactors (ResolvedConfig sub-struct, spawn_* clusters, finish app.rs
audit migration) deserve focused human review and stay deferred to
0.19.1/0.20. This release is the polish-and-ship slice: 4 new tests
that pin invariants the codebase had been relying on by convention,
1 new lint rule, 3 operator features.

Theme: **polish the rule engine + close two CLI parity gaps.**

### Added — operator features

- **`ebman versions --env NAME [--json]`** — CLI mirror of the TUI `:versions` overlay. Useful for CI scripts validating a candidate label exists before `ebman action deploy`, or surfacing the candidate's description / age in a Slack notify. Default text mode marks the currently-deployed label with `*`; `--json` emits one object per version with `{label, deployed, created (RFC3339), description}`.
- **`:config-diff ENV --ignore-keys "k1,k2"`** — Suppresses noise in config-diffs. Operators routinely want to exclude `version_label` / `EC2KeyName` / etc. from the diff output. Match is case-insensitive; both bare names (`MinSize`) and namespace-qualified forms (`aws:autoscaling:asg:MinSize`) are supported. Pure helpers `parse_ignore_keys` + `filter_config_diffs` with 4 tests.

### Added — lint engine

- **EBL017 — Managed Platform Updates disabled** (Info). Detection: `aws:elasticbeanstalk:managedactions.ManagedActionsEnabled` is not `"true"` (or the setting is absent — EB defaults to disabled on most modern platforms). Op-sec gap: env doesn't receive automatic security patches during the configured maintenance window. Fix=Manual (operator may have a deliberate reason to disable). +4 tests covering the firing matrix (explicit-false / absent / explicit-true / mixed case).

### Changed — confirm-modal lint render

- **Lint issues now sort by severity DESC then rule_id ASC.** When 3+ warnings fire in a confirm modal, the `Error` ones land at the top so operators see them first. Was a 0.18 review item.

### Added — test pinning

- **`audit::append_extras` wire-format golden** — Pins the exact `key=value` / `key="..."` encoding so a future quoting-policy change becomes a deliberate decision rather than silent breakage for downstream audit consumers. Same pattern as the 0.18 `issue_identity_hash` golden.
- **`Action::label()` exhaustiveness extended** — Now includes `Action::Capacity` (missing since 0.6, caught by the 0.17.4 review). Exhaustive on all 15 variants with an explicit count assertion so future additions can't skip the distinctness check.
- **`Rule` trait invariants on the entire registry** — For every rule in `default_rules`: `id()` non-empty, `severity()` doesn't panic, and **consistency**: if `applies(ctx) == None`, then `fix(ctx) == None` (the inverse — `applies=Some, fix=None` — is allowed for non-auto-fixable rules). Catches the failure mode where `cmd_lint_fix` would propose a fix for an issue that doesn't exist. Pins the registry size at 13 rules.

### Deferred to 0.19.1 / 0.20

The 0.19 candidates list had 29 items; this release ships the polish + small-feature slice. The bigger items each warrant focused review beyond autonomous mode:

- `App.cfg_resolved: ResolvedConfig` sub-struct — touches 30+ read sites, deserves a dedicated cleanup commit
- `spawn_*` clusters → `src/app/spawn_*.rs` grouping — 61+ methods, mechanical but invasive
- Remaining ~20 `append_raw` sites in `src/app.rs` → typed helpers — needs new typed helpers for SSM / DLQ / CW Logs shapes
- Lint input caching on `App` (env_tag_cache + env_health_cache) — touches refresh tick + multiple lint sites
- `:fleet-cost`, `ebman audit replay`, Promotion lineage tracking — each ~2 hr operator features
- `ebman lint --baseline-regenerate` — **redundant** (existing `--baseline PATH` already overwrites unconditionally)
- `ebman lint --explain` — **redundant** (the existing `ebman explain ISSUE_ID` already does this since 0.14)
- EBL013-016, EBL018-020 — each needs live-EB verification of the exact detection shape
- `docs/lint-rules.md` / `docs/rule-development.md` — better as a focused docs cycle

### Tests

767 tests green (up from 757 in 0.18.0). 10 new tests:
- `action_labels_are_distinct_and_non_empty` extended (+1 variant + count assertion)
- `append_extras_golden_wire_shape` (golden pin)
- `rules_satisfy_trait_invariants` (registry-wide consistency)
- `parse_ignore_keys_splits_and_lowercases` + `filter_config_diffs_*` (4 tests for the new pure helpers)
- `ebl017_*` (4 tests for the new rule)

### Docs

- `docs/headless.md` — `ebman versions --env NAME` entry
- `print_help()` — `versions` subcommand entry

## [0.18.0] — 2026-05-28 — Live the stubs + audit migration + test pinning

The 0.17 series shipped EBL008/010/011/012 as code but several rules
couldn't fire because their inputs weren't plumbed from `App`. 0.18
closes that gap — all four rules now fire in both the TUI and the
CLI (modulo a small CLI-side gap on EBL011 where the worker DLQ
isn't polled). Plus an audit-shape consistency pass on the cmd_*
files, and golden-pinned identity-hash tests so operators'
`--baseline` files don't silently break.

Theme: **"live the stubs."** No new operator-facing surface — the
rules + plumbing + tests that were sitting in code as "would fire
if wired" are now actually firing in production.

### Added — lint plumbing (the stubs now fire)

- **EBL011 (worker DLQ depth > 100) fires in production.** TUI sites
  (`spawn_confirm_lint`, `cmd_explain_issue`, `:lint`) plumb
  `App.worker_dlq_depths` through `LintContext::with_dlq_depth(...)`.
  CLI side intentionally left unwired (worker-queue polling isn't a
  CLI flow); the TUI is where operators see DLQ-stuck envs.
- **EBL010 (missing required tags) fires in production.** The
  `env_tag_keys` precondition is now fetched inline via
  `list_tags(env.arn)` at all four lint sites (3 TUI + 1 CLI),
  running in parallel with the existing option-settings fetch via
  `tokio::join!` so the modal-open latency stays at
  `max(t_opts, t_tags, t_health)` rather than the sum.
- **EBL012 (Green-but-0-instances divergence) fires in production.**
  `fetch_env_instance_counts` runs in parallel with the tags fetch
  above; `healthy` is plumbed through `LintContext::with_healthy_count`.
- **CLI EBL008 (newer-stack) wiring landed.** Per-region `list_solution_stacks`
  fetch + `aws::latest_stack_versions(&s)` builds the family map; the
  `:lint` overlay was already wired in 0.17.3 — `ebman lint` now
  matches.

### Changed — audit-shape consistency

- **`cmd_*.rs` files migrated from `append_raw` → typed
  `append_action_dispatched` / `append_action_completed`.** 11 sites
  across `cmd_alarms`, `cmd_misc`, `cmd_config_template`. **Wire
  format change**: completed-stage lines for `AlarmCreate`,
  `AlarmDelete`, `DeleteCustomPlatform`, `ConfigSave`/`Delete`/`Apply`
  now write `outcome=ok` / `outcome=err err="..."` (matching every
  other typed-action site) instead of the previous trailing `ok` /
  `err="..."` shape. Audit consumers grepping for that specific suffix
  need to update.
- ~20 remaining `append_raw` sites in `src/app.rs` stay un-migrated for
  now — most are SSM / DLQ / CW Logs operations that don't have a
  natural "completed" stage and the migration would force a synthetic
  one. Tracked for 0.19.

### Added — test pinning

- **Golden-pinned `issue_identity_hash`** with two pin points (one
  with env, one without). Catches future field-shape / separator /
  truncation changes that would silently invalidate every operator's
  `--baseline` file. Failing the golden requires a deliberate decision
  about whether the breaking change is worth shipping.
- **`Action::wants_preflight()` exhaustiveness test** parallels the
  0.17.4 `Action::destructive()` extension — every variant gets an
  explicit assertion so future accidental flips are caught.

### Internal — testing

757 tests green (up from 754 in 0.17.4). 3 new tests:
`action_wants_preflight_covers_all_variants`,
`issue_identity_hash_golden_pin`,
`issue_identity_hash_golden_pin_no_env`. The migrated audit sites
all compile against the typed `append_action_*` shape — no new
test for the wire format itself, since `audit.rs`'s existing tests
already cover `append_extras` encoding.

### Deferred to 0.19

- `App.cfg_resolved: ResolvedConfig` sub-struct — touches every read
  site of 12 migrated fields, deserves a dedicated cleanup release.
- `spawn_*` clusters → `src/app/spawn_*.rs` grouping — deferred from
  0.15/0.16/0.17/0.18. 61+ methods now; doing this without a focused
  release was the right call but it should land in 0.19.
- Remaining ~20 `append_raw` sites in `src/app.rs`. SSM / DLQ / CW
  Logs paths need new typed audit helpers for their non-action shapes.
- CLI subcommand unit tests — needs `aws-smithy-mocks` integration
  setup that's bigger than a 0.18 feature.

## [0.17.4] — 2026-05-28 — Patch: max-effort code review findings (15 fixes)

`/code-review max everything` against the 0.17.x patch series surfaced 15 findings — 5 Important + 10 Minor. User asked to bundle all into one patch.

### Fixed — Important

- **`spawn_deploy_from_local` + `spawn_terminate_instance` bypassed the `--demo` gate** (src/app.rs:9222, 10287). Both called `is_read_only_for` directly instead of `deny_write`, so `--demo` mode could still write `stage=dispatched action=DeployFromLocal` / `action=TerminateInstance` audit lines to the real audit log. Switched to `deny_write` — picks up the demo gate alongside read-only / safety pins.
- **`profiles::load_profiles()` ignored `AWS_CONFIG_FILE` / `AWS_SHARED_CREDENTIALS_FILE`**. 0.17.2's new `:profile NAME` pre-check (and the `p` picker) refused legitimate profiles defined in custom config paths — broke aws-vault / corp-env / work-vs-personal-split users. Added `config_file_path()` + `credentials_file_path()` helpers that mirror the AWS SDK provider chain. `cmd_profile` / `cmd_account` error messages now surface the actual path being checked.
- **`Action::SsmRun` audit-log identifier drift** (3 different names across stages). Dispatched / completed lines in `spawn_ssm_run_impl` used literal `"SsmRunCommand"`; cancelled lines from `cancel_pending_dispatch` used `format!("{action:?}")` = `"SsmRun"`. Broke `grep action=` correlation across audit-log stages. Canonicalized on `"SsmRun"` (Debug format) to match every other Action variant's convention. **Audit-log consumers that grepped for `"SsmRunCommand"` need to switch to `"SsmRun"`.**
- **`apply_rebuild` leaked stale `self.detail` + `pending_shell_target` + `action_flow` + `picker` across context switch.** Most severe: `cmd_ssm_run` resolved env name + instance IDs from `self.detail`, so after `:profile X` switched the AwsClient, a `:ssm-run "cmd"` against a same-named env in the new context would dispatch against OLD instance IDs (from the previous account) using the NEW AwsClient. Cross-context silent dispatch. Now: detail / pending shell target / open modals / open pickers all cleared on rebuild, and the mode resets from Detail / Dlq / Action / Picker → Normal so the UI doesn't render stale overlays.
- **`apply_rebuild` nulled `pending_dispatch` but left stale `"X dispatches in 5s — press U to undo"` `status_message`.** Now: status_message is cleared alongside pending_dispatch so the bar stops lying about a queued state we just cancelled.

### Fixed — Minor

- **`cmd_account` fallback path bypassed `cmd_profile`'s new validation** (src/app/cmd_nav.rs:62). Now validates against `load_profiles()` and surfaces a concrete "account/profile 'X' not in {config_path} or accounts.*" toast on typos.
- **`Action` enum was a SemVer-major break in 0.17.3 (added `SsmRun` variant)**. Added `#[non_exhaustive]` so future variant additions are non-breaking for downstream consumers.
- **Scale-to-zero modal rendered red body text on non-red modal accent** (visual hierarchy lied). Now: `Action::Scale` with `min == 0 && max == 0` renders the full destructive styling (red border, red env-name highlight) — matches the SCALE-TO-ZERO body copy. `Action::Scale.destructive()` stays false at the type level so routine scales don't get the alarming accent.
- **`:ssm-run` 5s undo-window delay on fast probes.** 0.17.3 routed SsmRun through `queue_action_dispatch` which arms a 5s pending_dispatch cancel-window. Fast probes like `:ssm-run "uptime"` waited 5s before reaching the SDK. Now: `queue_action_dispatch` short-circuits to `spawn_action` for SsmRun — immediate dispatch after Y. Other destructive actions keep the cancel window for the "I just pressed Y, oh no" rescue path.
- **`format_aws_error`: pinned arm ordering inline** so future cleanups don't reorder the SSO arm AFTER the InvalidClientTokenId arm (the SSO arm's generic "unable to load credentials" tokens can mask real SSO-expired errors that ALSO carry InvalidClientTokenId).
- **SsmRun's modal fired `compute_traffic_warning`** even though operators frequently run diagnostic shells ON Red envs (it's how they diagnose Red). Now: SsmRun skips the warning so the modal doesn't suggest "env is Red, don't dispatch" against the very command being used to investigate.
- **`deny_write` demo-mode toast masked safety-pin diagnostics.** Operators iterating on `safety.envs.*` config in `--demo` couldn't tell whether their pin was wired correctly — every refusal said "demo mode". Now: when both demo_mode AND a safety pin apply, the toast appends `— would also refuse: safety.envs.X.read_only`.
- **`action_destructive_*` test omitted Capacity + 7 other variants.** Extended to all 15 Action variants so a future accidental `destructive()` flip is caught.

### Deliberate non-fix

- **SsmRun bypasses `push_pending` (header `⏳` chip)** — by design. The 60s wall-clock cap + full-screen TextOverlay landing is the operator's completion signal; the pending pill exists for "what writes are in-flight against the EB fleet" and SsmRun doesn't touch EB state. Strengthened the rationale comment in `spawn_ssm_run_impl`'s docstring so future reviewers don't re-find this.

### Tests

5 new pure-logic tests:
- `profiles::config_file_path` / `credentials_file_path` honor + HOME fallback (3 tests, env-var-touching mutex-serialized)
- `deny_write_demo_mode_composes_pin_reason_in_toast` (1)
- `action_destructive_covers_terminate_and_ssm_run` extended to all 15 variants (1 — same test, more coverage)

Suite at 754 tests, all green.

## [0.17.3] — 2026-05-28 — Patch: `:ssm-run` Y/N confirm

The remaining item from the 0.17 bug-hunt — `:ssm-run` Y/N confirm —
deferred from 0.17.2 with the reason "needs new `Action::SsmRun`
variant + modal-flow plumbing, outside patch scope". User asked
to do the refactor anyway. Touches 4 modules (`mode_action.rs`,
`app.rs`, `ui.rs`, `docs/commands.md`); contained because the new
variant flows through every existing `ConfirmModal` site naturally.

### Added

- **`Action::SsmRun` variant + Y/N pre-confirm for `:ssm-run`.** Pre-fix, `:ssm-run "<cmd>"` dispatched immediately — operators had no Y/N gate on a command that fans shell exec across N instances. Now it routes through the standard `open_parameterised_action` confirm flow with a modal showing the command, fan-out count, and env: `SSM-RUN: \`<cmd>\` on N instance(s) of '<env>' (treat as write)`. Same Y/N + cancel-window UX the rest of the destructive actions use. Operator can `U` to cancel within the deadline.
- `Action::SsmRun` is **destructive** (modal renders in red — operator-explicit shell exec is treat-as-write even when the command is a read-only probe like `uptime`, because the visual prominence beats the false-positive risk).
- `Action::SsmRun` **opts out of preflight** (no instance-count / events fetch — the operator already chose the instance set by opening Detail/Instances).
- Not added to the `:a` actions menu (`ACTIONS` const) — `:ssm-run` is command-only; no menu entry surfaces it.

### Internal — refactor

- **`ConfirmModal` + `ParameterisedAction` gained `ssm_run_command: Option<String>` + `ssm_run_instances: Option<Vec<String>>`.** Five existing `ConfirmModal {...}` construction sites updated with `None` defaults — same shape the previous `swap_with` / `deploy_version` etc. fields use.
- **`spawn_action` short-circuits to `spawn_ssm_run_impl`** before its standard `tokio::spawn` body. SsmRun's SDK call returns per-instance rows that surface in a `TextOverlay`, not the `Result<(), String>` shape every other action uses; the short-circuit keeps the standard pipeline clean.
- `spawn_ssm_run_impl` carries the SsmRunCommand audit "dispatched" + "completed" lines (same `("instances", N)` + `("cmd", trimmed)` extras the previous `cmd_ssm_run` body emitted, so audit-log consumers see the same shape).
- `cmd_ssm_run` rewritten as a parse + resolve + `open_parameterised_action_on(env, Action::SsmRun, ParameterisedAction { ssm_run_command, ssm_run_instances, .. })` shape. ~90 lines → ~35.

### Tests

3 new tests for `Action::SsmRun` (`destructive() == true` regression suite, `wants_preflight() == false`, label + glyph completeness across the three icon styles). `action_labels_are_distinct_and_non_empty` extended to include the new variant. Suite at 750 tests, all green.

### Docs

- `docs/commands.md` `:ssm-run` entry updated with the 0.17.3 Y/N modal note and the "treat-as-write" gating reference.

## [0.17.2] — 2026-05-28 — Patch: bug-hunt polish (Minors + UX)

Continuation of the 0.17 bug-hunt — Minors and UX items the 0.17.1
patch left for follow-up.

### Fixed

- **`compute_traffic_warning` / `Action::Scale` confirm modal didn't flag scale-to-zero.** `:scale 0` and `:stop` both open the standard confirm modal but the modal copy didn't surface "this drops all instances". Now: scale-to-zero gets explicit all-caps "SCALE TO ZERO" copy with the `:start` recovery hint. (`src/ui.rs`)
- **`:profile NAME` typos surfaced as deep SDK errors.** Previously `:profile prod-readonl` (missing y) kicked a rebuild that failed somewhere in the SDK; now `cmd_profile` pre-checks against the parsed profile list and surfaces a concrete "profile 'X' not in ~/.aws/{config,credentials}" with remediation (`p` to pick, or `aws configure --profile X`). (`src/app/cmd_nav.rs`)
- **`--demo` mode no longer dispatches destructive writes.** Pre-fix, a fat-fingered `:rebuild` / `:deploy` / `:terminate` during a demo / screencast would hit the synthetic AwsClient (silently fail at SDK layer) AND still write `stage=dispatched` lines to the real audit log. Now gated at three sites: `spawn_action` (modal path), `deny_write` (the central guard covering option-settings / SSM / tag writes), and `tick_pending_dispatch` (batch path bypasses spawn_action). Operator sees a yellow toast: "demo mode — writes are inert; press q to exit". (`src/app.rs`)
- **`format_aws_error` now routes `InvalidClientTokenId` / `SignatureDoesNotMatch` to a concrete remediation.** Pre-fix these flattened to "context switch failed: \<long CRT message\>" with no hint at what to do. Now: "credentials invalid for profile 'X' — run: aws configure --profile X (or press `p` to pick a different profile)". Distinct from the existing expired-token arm (which still routes to `aws sso login`). (`src/app.rs`)

### Internal — polish

- **"no env selected" toast now includes a hint** at 45 call sites: "press 1-9, click a row, or type \`'\` to jump by name". Operators discoverability win — the picker keys aren't obvious from the bare error. (`src/app.rs`, `src/app/cmd_*.rs`)
- **`apply_view` / `encode_filter_only_view` doc accuracy.** The previous comment claimed `apply_view` "ignores missing fields" but `app.filter` was always set (snapshot semantics — defaults to empty when `filter=` is absent). Docstrings now match the actual contract: sort/grouped/scope no-op when absent, filter restores (including to empty). (`src/app.rs`)
- **`docs/keys.md`** now has the `U` row (cancel pending dispatch / deploy countdown). Shipped in the help overlay since 0.11 but missing from the docs page. (`docs/keys.md`)

### Deferred (skip-and-continue per the autonomous-mode rules)

- **`:ssm-run` Y/N pre-confirm.** Adding a typed `Action::SsmRun(String)` variant + modal flow touches `Action` / `open_parameterised_action` / `spawn_action` — outside the patch scope. `deny_write` already gates it under read-only locks and the demo guard; the missing UX is the per-command confirm. Tracked for 0.18.

### Tests

5 new pure-logic tests covering `format_aws_error` (InvalidClientTokenId arm, SignatureDoesNotMatch arm, ExpiredToken regression) and `deny_write` (demo-mode gate, allow-path). Suite at 748 tests, all green.

## [0.17.1] — 2026-05-28 — Patch: bug-hunt review fixes (3 Important)

Post-0.17 bug + UX hunt surfaced three operator-visible Important
bugs. This patch fixes them; the smaller polish items from the
same review land in 0.17.2.

### Fixed

- **`pending_actions` queue not cleared on context switch.** `apply_rebuild` cleared `armed_watchdogs`, `watching_deploys`, `deploy_snapshots`, `undo_history`, and the other env-keyed state — but missed `pending_actions` and `pending_dispatch`. Spawned tasks from the previous profile/region get dropped at the generation guard in `msg.rs`, so their `complete_pending` never ran. Symptom: dispatch any write (`:rebuild`, `:deploy`, `:tag`) then run `:profile X` before completion → header `⏳ N` chip and `:pending` overlay show the previous-context op forever. Fix: clear both fields alongside the other env-keyed state.
- **`ebman lint` CLI didn't plumb `required_tags` (EBL010 precondition).** TUI's `:lint` overlay chained `.with_required_tags(...)` on the `LintContext`; the CLI built the context raw. Operator-visible CLI/TUI behaviour drift on `LintContext` construction. Fix: plumb `config::load().required_tags` through `LintContext::for_env(...).with_required_tags(...)` in the CLI. Note: EBL010 still won't fire from CLI in 0.17.1 because `env_tag_keys` plumbing is the other half of the precondition — that's deferred to 0.18 (same `DescribeTags` fetch that gates EBL010 from the TUI's lint command). This patch closes the CLI-side half so 0.18 only needs to wire the env-tags fetch. (`latest_stacks` plumbing — for EBL008 newer-stack — likewise needs a `ListAvailableSolutionStacks` fetch and stays deferred to 0.18.)
- **`ebman action rollout --parallel` misattributed join failures.** Loop used `joinset.join_next()`; when a `JoinHandle` failed (panic / cancel) the closure couldn't return its region, so the outcome was keyed by `""`. The "skipped (rollout halted)" calc at the bottom of `run_rollout` then matched the empty key against no input region — the *actual* affected region was then re-printed as "skipped (rollout halted)". Operators in the parallel path got a misleading failure report. Fix: switch to `join_next_with_id()` + a `HashMap<task::Id, String>` tracker, so a failed join still attributes back to its launched region.



0.16 shipped EBL007-010 but EBL008 (stale platform) and
EBL010 (required tags) silently no-op'd in production —
their context fields weren't plumbed from `App`. 0.17
plumbs them (EBL008 fully TUI-live, EBL010 implementation
landed pending env-tag-keys wiring), adds two more high-
signal rules built on the same context shape (EBL011 worker
DLQ stuck, EBL012 Green-but-0-instances divergence), and
ships `ebman lint --baseline` / `--against-baseline` so
teams adopting lint on a noisy fleet can grandfather
existing issues without declaring bankruptcy.

Theme: "Make the stubs live + lint adoption ergonomics."

Two-agent code review caught one Critical (EBL008 plumbing
sent the wrong shape — version token vs full stack name —
making the rule false-positive on every env) plus several
Minors. Critical + selected Minors fixed in `7b8d4ac`
before tag.

### Added — smart features

- **`ebman lint --baseline FILE` + `--against-baseline FILE`.** CI adoption pattern. `--baseline` snapshots today's issues to JSON (exit 0 regardless). `--against-baseline` diffs against the snapshot — exit 3 only on NEW issues; CLEARED issues are informational. Identity is `(rule_id, env_name, sorted_fields)` — title / detail / suggestion can drift across releases without churning the diff. Hand-rolled JSON output (consistent with the project's "no serde_json" convention). New `lint::issue_identity_hash` / `lint::issue_identity` / `lint::parse_baseline` / `lint::BaselineIssue` helpers; round-trip pinned by `parse_baseline_identity_matches_issue_identity`. (`b6fdf4b` + `7b8d4ac` arg-parse fix)
- **EBL011 — Worker env with DLQ depth > 100 (Warn).** Catches stuck SQS consumers — the headline failure mode for worker envs. Scoped to `ctx.env.tier == "Worker"`. Threshold hard-coded (`EBL011_DLQ_THRESHOLD = 100`) for v1; future config-tunable if operators ask. Fix=Manual (operator triages via DLQ sampling + worker logs before redrive/purge/scale). (`e5d8e24`)
- **EBL012 — `status=Ready + health=Green/Ok` with 0 healthy instances (Error).** Classic ELB-vs-EB health-check divergence: EB reports Green but ALB target-group reports no healthy targets → traffic failing silently. Skips during Updating (deploy-in-flight is not the divergence pattern) and when health is non-Green (EBL003 handles long-Red). Fix=Manual (operator drills into Detail/Health). (`e5d8e24`)
- **EBL008 now fires in the TUI.** Plumbed via `aws::newer_stack_version(&env.solution_stack, &app.latest_stacks)` at three call sites (`:lint`, `:explain`, confirm-modal). The Critical bug caught in review was here: pre-fix, the plumbing passed a version token while the rule compared against a full stack name → unconditional false-positive. Fix routes through the existing version-tuple helper. CLI `ebman lint` + `ebman explain` still no-op for EBL008 (no `App`); tracked for 0.18. (`dbb1d80` + `7b8d4ac` fix)
- **EBL010 implementation landed.** Rule now fires when `required_tags` is populated AND `env_tag_keys` is populated AND any required key is missing (case-insensitive). The `env_tag_keys` wiring is the 0.18 follow-up — needs a `DescribeTags` fetch per call site. (`dbb1d80`)

### Internal — refactors

- **`LintContext::for_env(env, opts)` + `.with_*()` builder pattern.** Pre-fix, the context was built in 6 places with identical skeleton — adding a new field meant editing all six. Now: `for_env` is the minimal constructor; `.with_events()`, `.with_cost()`, `.with_newer_stack_available()`, `.with_required_tags()`, `.with_env_tag_keys()`, `.with_dlq_depth()`, `.with_healthy_count()` populate optional fields. Six call sites collapsed to one-liners. Three new fields (`required_tags`, `env_tag_keys`, `dlq_depth`, `healthy_instance_count`) added without editing every site. (`1e6558e`)

### Internal — polish

- **`:undo` discoverability toast.** Successful option-settings writes now append `· press U to undo` to the toast — operators discover the session-scoped undo ring without reading help. Suppressed when `undo_history` is empty (e.g. immediately after a context switch). (`a400f4b`)
- **First-run identity_warning routing.** Pre-fix, a fresh-creds user (no SSO login, expired creds) hit a RED error banner — that's the EXPECTED state, not an error. Post-fix routes to `status_message` (yellow informational) + pinned + adds `aws sso login` / `:profile NAME` hints. Plugin-startup warnings still land in `error_message` (those ARE user misconfigurations). (`a400f4b`)
- **`run_inline_ssm` dead code removed.** ~90 lines of `#[allow(dead_code)]` reference impl at app.rs:2683-2763 with three `println!` calls that violated the no-stdout-in-TUI convention. Kept "as a reference" since 0.7 but never re-enabled — `open_embedded_shell` has served every SSM session since. Reference recoverable from git history if needed. (`2029d9e`)
- **docs/configuration.md: `command_aliases` section backfilled.** Shipped in 0.11 but only had an inline source comment. (`105c49c`)
- **docs/commands.md: `:lint` entry updated with EBL011/012 + --baseline/--against-baseline.** (`1902523`)

### Internal — review fixes (`7b8d4ac`)

- **Critical**: EBL008 false-positive on every env with a known family. Plumbing was passing version token to a field the rule compared against full stack name. Routed through `aws::newer_stack_version` + renamed `LintContext.latest_stack_version` → `newer_stack_available` to make the Some/None semantic explicit ("Some means fire").
- **Important**: `--baseline` and `--against-baseline` silently consumed the next arg without an error guard. Added the null-check + flag-prefix-check pattern.
- **Minor**: three "EBL010 fires" comments rewritten to reflect that `env_tag_keys` is unwired (0.18 follow-up).

### Deferred to 0.18

- Plumb `App.worker_dlq_depths` → `LintContext.dlq_depth` (makes EBL011 fire in production).
- Plumb env-tags fetch → `LintContext.env_tag_keys` (makes EBL010 fire). Needs a `DescribeTags` fetch per call site or a cached `App.env_tags`.
- Plumb instance-count → `LintContext.healthy_instance_count` (makes EBL012 fire).
- CLI EBL008 wiring (needs its own `ListAvailableSolutionStacks` fetch).
- Hash-value pinning test for `issue_identity_hash` (golden test to catch future `fields` shape changes that would silently invalidate operators' baselines).
- Migrate the ~22 remaining dispatched-only `append_raw` sites.
- `spawn_*` clusters → `src/app/spawn_*.rs` grouping (deferred since 0.15 — third time).
- `ResolvedConfig` sub-struct (deferred from 0.16's review).

### Internal — testing

- 723 lib + 17 tui-common + 3 bin tests green (up from 700 / 17 / 3 in 0.16.0).
- fmt + clippy clean. No new deps; no behavioural change to existing operator surface beyond the bug fix (which changed a noisy false-positive into the intended diagnostic).

## [0.16.0] — 2026-05-28 — Smart features depth + rollout deepening + cleanup continuation

Mixed-shape release. Three tiers landed:

**SUPPORT** — continuation cleanup from 0.15: the
architecture review's "For 0.16" list shipped (audit
writer migration to typed APIs, splash relocation, JSON-
escape unification, decide_poll shared between CLI + TUI).

**HEADLINE** — smart features grow: `ebman lint --watch`
closes the CLI-charter monitoring-loop feature; four new
lint rules (EBL007 ELB without HTTPS, EBL008 stale
platform, EBL009 missing ASG health-check grace period,
EBL010 missing required tags) extend the diagnostic
surface from 6 to 10 rules.

**HEADLINE** — rollout deepening: `:rollout --parallel
[--max-concurrency N]`, `--continue-on-fail`, and
`--staggered Nm` give operators the three operational
shapes deferred from 0.13 / 0.14. All compose with
`--wait-for-green`.

Two-agent code review per the CLAUDE.md release procedure
caught zero Critical, two Importants, and several Minors —
all addressed in `f9109dc` before tag (parallel output
ordering was non-deterministic; EBL008 silently no-ops in
production and now has explicit ship-note + pinning test).

### Added — smart features

- **`ebman lint --watch [--interval 60s]`** — locked-charter monitoring loop. Polls the lint engine at `--interval` (default 60s, accepts seconds `30` or duration `5m / 1h`) until Ctrl-C. Each cycle emits a `--- {rfc3339} ---` header line + the full issue list. `--json` emits one `{issues:[...]}` blob per cycle for ingestion pipelines. Exit code reflects the LAST cycle's state (0 clean / 3 issues). Canonical monitoring shape: `ebman lint --watch --interval 5m --severity warn --json > alerts.jsonl`. Mutex with `--fix`. (`4cbd590`)
- **Four new lint rules (EBL007-010).** EBL007 ELB without HTTPS listener — fires on HTTP-only fleets; mixed HTTP+HTTPS (redirect-only) doesn't false-positive. EBL008 stale platform version — compares against `LintContext.latest_stack_version`; production wiring tracked for 0.17, pinned by `ebl008_currently_stub_does_not_fire_in_cli`. EBL009 ASG missing HealthCheckGracePeriod — fires on LoadBalanced envs with grace < 60s; auto-fix sets it to 300s. EBL010 missing required tags — registered stub (the `required_tags` wiring into LintContext is the 0.17 follow-up). 11 new unit tests. (`aae66f7`)

### Added — rollout deepening

- **`:rollout --parallel [--max-concurrency N]`** — concurrent fan-out via `tokio::JoinSet`. Default unlimited concurrency; `--max-concurrency N` caps the inflight wave. Implicit `--continue-on-fail` since in-flight regions can't be cancelled server-side. Same `rollout_id` correlation across audit lines. (`bd4d06b`)
- **`:rollout --continue-on-fail`** — sequential mode variant: attempt every region (no halt on first failure). Composes with `--parallel` (where it's implicit). (`bd4d06b`)
- **`:rollout --staggered Nm`** — wait Nm between regions in sequential mode (canary pattern). Requires `--wait-for-green` (staggering is timed from each region's Green observation). Mutex with `--parallel`. (`bd4d06b`)

### Internal — refactors (continuation from 0.15)

- **Audit writers: 6 outcome-pair sites migrated to typed `append_action_*`.** GetSecretValue, SsmRunCommand, UpdateOptionSettings (x2), DeleteAppVersion, UpdateTags, DeployFromLocal. `append_action_dispatched` / `append_action_completed` extended with `extras: &[(&str, &str)]` slice so callers can attach per-action context (summary, cmd, label) without falling back to hand-rolled detail strings. Wire-format identical except UpdateTags (was emitting unstructured "tag k1,k2" inline; now `summary="tag k1,k2"`). ~24 dispatched-only sites stay on `append_raw` for future migration. (`96ea83c`)
- **JSON-escape helpers unified.** 6 variants across `audit.rs` / `cli/mod.rs` / `lint.rs` / `app.rs` / `llm.rs` collapsed to `util::json_escape` (no quotes) + `util::json_string` (wrapped quotes). Modules import via `use crate::util::...`; legacy names like `cli_esc` / `json_str` re-exported locally to keep call sites unchanged. YAML-round-trip test validates spec compliance. (`75513d3`)
- **`draw_splash` + `hsl_to_rgb` moved out of `main.rs`** into `src/splash.rs` alongside the existing scene helpers. `main.rs`: 698 → 494 lines (-29%). (`495a22a`)
- **`decide_poll` + `PollDecision` shared via `src/deploy_poll.rs`.** Pre-0.16 lived in `cli/mod.rs` (CLI-only); TUI's `App::spawn_rollout_dispatch` re-implemented the wait-for-green case inline with a deadline-only loop. Promoted to a sibling lib module; both paths now share one state machine. Future `--auto-rollback` per region wiring is a 4-line change instead of a re-implementation. (`5896abf`)

### Internal — review fixes (`f9109dc`)

- **Important**: `:rollout --parallel` output ordering — outcomes now sorted by input regions order before emission (CI consumers get deterministic JSON ordering regardless of dispatch mode).
- **Important**: EBL008 ship-note acknowledgment + pinning test — flags the rule as a stub in production until `App.latest_stacks` is plumbed into LintContext.
- **Minor**: EBL007 doc comment fixed (previously contradicted its own code).
- **Minor**: `dispatch_one_region`'s dead `wait_timeout_emitted` binding removed; literal `false` passed inline.
- **Minor**: `splash::hsl_to_rgb` visibility tightened from `pub` to `pub(crate)` (no external callers).

### Deferred to 0.17

- Plumb `App.latest_stacks` → `LintContext.latest_stack_version` so EBL008 fires in production.
- Plumb `Config.required_tags` → `LintContext` so EBL010 fires.
- Migrate the ~24 remaining dispatched-only `append_raw` sites (continues the 0.15/0.16 consolidation; some still emit bare-trailing-`ok` which lossy-parses to a corrupted `target` field on historical `ebman audit --env NAME` filters).
- Extract `util::parse_duration_secs` to dedupe the `--interval` / `--wait-for-green` / `--staggered` / `--auto-rollback` parsing logic.
- `append_extras` quoting heuristic add `c.is_control()`.
- `spawn_*` clusters → `src/app/spawn_*.rs` grouping (BONUS deferred from 0.15).

### Internal — testing

- 701 lib + 17 tui-common + 3 bin tests green (up from 689 / 17 / 3 in 0.15.0).
- fmt + clippy clean. No new deps; no behavioural change to existing operator surface.

## [0.15.0] — 2026-05-27 — Foundation pass: audit consolidation, App.explain_settings, CLI split

Pure structural cleanup driven by the 0.14.0 architecture
review. No new operator-facing features — the surface is
byte-identical. `src/app.rs` is at ~22k lines and
`src/main.rs` was 2,600+; both have been cooking since
0.10. This release pays down the debt before 0.16 ships
new feature work on top of cleaner foundations.

The user codified the code-review-before-tagging step in
0.14.1; this release's review (two parallel agents,
architecture + correctness) caught a stale docstring,
some pub-visibility nits, an unused-disk-read on
flag-only launches, and one config-round-trip wart — all
acted on in `4d5d70f` before the tag. No bugs.

### Internal — refactors

- **Audit-line writers consolidated into `src/audit.rs`.** Three pre-0.15 writer entry points (`write_audit_outcome` in app.rs, `write_rollout_audit_line` + `write_lint_fix_audit_line` in main.rs) collapsed into four typed public APIs (`audit::append_action_dispatched` / `append_action_completed` / `append_rollout` / `append_lint_fix`) plus `audit::append_raw` for ad-hoc sites. Writers + parser now co-located closes the format-drift risk that the 0.14.1 patch surfaced. Plus `audit::init_from_config_disk()` called from CLI dispatch (action + lint subcommands only) so audit lines emitted by `ebman lint --fix` / `ebman action rollout` reach the configured `notify_webhook` — pre-0.15 CLI audit lines never fanned out. (`260ec41`)
- **`App.explain_settings: llm::Settings` replaces six discrete fields.** `App.explain_enabled` / `explain_provider` / `explain_model` / `explain_api_key_env` / `explain_ollama_url` / `explain_max_tokens` (added in 0.14, all three-site-mirror copies) collapse into one. New `Settings::write_to_config` is the reverse of `from_config` — used by `current_config_snapshot` to write the resolved settings back. Sets the template for the next `[section]` block. (`545e935`)
- **`src/main.rs` 2,609 → 698 lines (-73%).** Seven inline `run_*_cli` async functions split into `src/cli/{action,audit,ctl,drift,envs,explain,lint}.rs`, each exposing `pub async fn run(args: &[String]) -> Result<()>`. Shared CLI helpers (`PollDecision`, `decide_poll`, `json_string`, `cli_esc`) live in `src/cli/mod.rs`. main.rs is now argv parse + dispatch + TUI lifecycle + crash report + logging init. (`b290e03`)

### Internal — review fixes (`4d5d70f`)

- Stale docstrings in `audit.rs` updated (referenced functions that moved during consolidation).
- `init_from_config_disk()` moved INSIDE the cli-dispatch match arms so flag-only launches (`--read-only`, `--demo`, `--version`, `--help`) don't read config.toml.
- `FIX_DISPATCH_FAILED` static moved from `cli/mod.rs` into `cli/lint.rs` (its sole reader/writer).
- `decide_poll` / `PollDecision` / `json_string` / `cli_esc` tightened from `pub` to `pub(crate)`.
- New test `config_with_explicit_defaults_collapses_on_round_trip` pins the operator-UX wart that an explicit `explain.provider = "anthropic"` (the default value) gets collapsed on `:settings save`. Behaviour preserved; flagged for revisit if operators complain.

### Deferred to 0.16

- Migrate ~30 hand-rolled `stage=dispatched action=X target=Y` call sites from `audit::append_raw` to the typed `audit::append_action_*` APIs (continues the consolidation that 0.15 started).
- `draw_splash` + `hsl_to_rgb` move from `main.rs` to `splash.rs`.
- `decide_poll` TUI sharing (currently re-implemented in `spawn_rollout_dispatch`).
- Unify the 6 JSON-escape helper variants across modules.
- `spawn_*` clusters → `src/app/spawn_*.rs` grouping (BONUS deferred from 0.15 scope).

### Verified — pinned by experiment

- **Audit-line wire-format equivalence** — all three new `append_*` paths produce byte-identical lines to the pre-0.15 writers. Verified by the correctness review.
- **CLI audit lines now reach `notify_webhook`** — `init_from_config_disk` registers the URL before any `audit::append_*` fires under action/lint subcommands. OnceLock first-wins shape means App's later `set_notify_webhook` is a harmless no-op when both fire (impossible in practice; CLI dispatch returns before App::new).

### Internal — testing

- 683 lib + 6 bin + 17 tui-common tests green (up from 672 + 14 + 17 in 0.14.1; the gain is migration tests for the new APIs).
- fmt + clippy clean. No new deps; no behavioural change to the operator surface.

## [0.14.1] — 2026-05-27 — 0.14 code review: 2 Critical + 4 Important fixes

Same-day patch for 0.14.0. A full code review of the
shipped lineup surfaced two real bugs (a safety-pin
bypass in `lint --fix` and silent failure-loss in the
rollout audit) plus four important correctness fixes
(LLM cache poisoning across envs, newline corruption
in audit-log error strings, residual pre-0.14 bare-`ok`
call sites that corrupt the `target` field, and the
missing `stage=completed` line for rollouts). Bundled
as one patch since they share the same workflow surface
(audit-log integrity + `--fix` safety).

### Fixed — Critical

- **`ebman lint --fix` now honours `safety.envs.NAME.read_only` and `safety.accounts.NAME.read_only` pins.** The TUI's `App::deny_write` (`app.rs:8229`) gates every destructive action against these pins; the CLI was re-implementing the dispatch and skipping the check. An operator who pinned `safety.envs.prod.read_only = true` in `config.toml` (the standard way to lock production against destructive TUI actions) was still seeing writes when they ran `ebman lint --fix --yes`. New behaviour: per-env safety-pin check + per-account safety-pin check (using `AWS_PROFILE` env var, same source the SDK consults) before the `update_env_option_settings` dispatch; refusal goes to stderr with the pinning reason, and `FIX_DISPATCH_FAILED` is set so the CLI exits 1.
- **`ebman action rollout` now emits audit entries for failed regions.** `write_rollout_audit_line` was only called on the success branch — failed regions left no trail in `~/.cache/ebman/audit.log`. Now: `stage=dispatched` is written up front (before the AWS call) so the trail exists even if dispatch itself fails, and `stage=completed action=Rollout target=ENV outcome=ok|err` is written at the end of every iteration. Operators doing post-mortem `grep rollout_id=` now find the full per-region timeline.

### Fixed — Important

- **`llm::cache_key` now includes `env_name`.** `build_prompt` embeds the env name in the LLM prompt (so the model may personalise its response — "for prod-api, set MinSize to 4 because…"). The cache key didn't include env_name, so two envs hitting the same rule with the same `fields` (e.g. EBL005 single-instance on `dev-a` AND `dev-b`) would share a cache entry; the first env's personalised advice leaked to the second. Fix: env_name is part of the SHA256 input.
- **Audit-log writers now sanitize newlines + tabs in error strings.** Multi-line AWS errors (`InvalidRequest: …\n  caused by: …`) wrote a literal `\n` mid-line; the parser reads line-by-line, so the embedded newline corrupted the next entry. New centralised `audit::escape_value` helper (`"` → `'`, `\n`/`\r`/`\t` → ` `) used by every writer (`write_audit_outcome`, `write_rollout_audit_line`, `write_lint_fix_audit_line`).
- **Residual pre-0.14 bare-trailing-`ok` call sites migrated to `outcome=ok`.** Seven sites in `app.rs` (GetSecretValue, SsmRunCommand, UpdateOptionSettings ×2, DeleteAppVersion, UpdateTags, DeployFromLocal) still emitted bare `ok` after the detail. That format made the parser extend the `target` value to include ` ok`, breaking `ebman audit --env NAME` against historical entries. All migrated to `outcome=ok` / `outcome=err err="..."` shape, matching 0.14's `write_audit_outcome` convention.
- **`App.lint_fix_disable` dropped (was dead).** Never read in the TUI; `ebman lint --fix` reads via `config::load_lint_fix_disables()` directly. `App::current_config_snapshot` now re-reads from disk so `:settings save` preserves the existing `lint.fix_disable` line.

### Fixed — Minor

- **`ebman explain` consent-gate error wording is provider-aware** — points at API-key env var for Anthropic, points at Ollama URL for Ollama.
- **`audit::escape_value` is char-based** to avoid clippy's `consecutive_str_replace_calls` warning + run in one pass.

### Verified — pinned by experiment

- **Cache key cross-env collision regression test** (`cache_key_differs_by_env_name`) — pins the new env_name behaviour so future cache-key changes that drop it will fail the test.
- **`escape_value` round-trip test** — pins the newline / tab / quote sanitisation.

### Internal

- 672 lib + 17 tui-common + 14 main tests (up from 669 + 17 + 14 at 0.14.0).
- Same fmt + clippy clean. No new deps.

## [0.14.0] — 2026-05-27 — From diagnostic to remediation: explain, lint --fix, audit CLI

0.12 surfaced issues (`:lint` rule engine, `:drift`
terraform drift detection). 0.13 made every read
fleet-wide (`--regions r1,r2,r3` on every smart-feature
subcommand + `:rollout` cross-region deploy). 0.14 makes
the output **actionable** — LLM-backed explanations turn
the structured `Issue` shape into operator-readable next
steps for any rule that fires; opt-in auto-remediation
dispatches the obvious-correct-answer fixes through the
existing undo machinery; the audit log gets a first-class
CLI for monitoring / Slack-bot integration so operators
stop shell-parsing it themselves.

### Added — explain

- **`ebman explain EBL###` CLI + `:explain EBL###` TUI dispatch.** New `src/llm.rs` module ships a `Provider` trait with Anthropic and Ollama implementations. Anthropic uses `POST /v1/messages` (default model `claude-haiku-4-5` — ~$0.001 per explanation, <2s p50); Ollama uses `POST /api/generate` against the local server for operators on locked-down corporate networks. Both providers consume the same prompt template (`build_prompt`), so swapping providers doesn't materially change response quality. Backward-compat with the existing IAM AccessDenied `:explain` — dispatch arms on the `EBL\d+` prefix. CLI flags: `--env NAME` / `--json` / `--dry-run` / `--no-cache`. Responses cached by SHA256(rule_id || sorted fields) → 16-hex key at `~/.cache/ebman/explain/`; CI loops running `ebman lint --json | jq | xargs explain` don't burn API calls on identical issues. (`22904d9`)
- **Explicit consent gate.** `[explain] enabled = true` required in `config.toml`. Off by default. Presence of `ANTHROPIC_API_KEY` is NOT implicit consent — security-conscious orgs that export API keys for other tools shouldn't have ebman silently start making outbound calls. The error message points the operator at the config edit + env var when invoked without consent. (`22904d9`)
- **HTTP via `reqwest` with rustls-tls** — reuses the rustls aws-sdk already pulls in (no openssl dependency added). `json` feature deliberately off; request bodies are short + fixed, hand-rolled to match the project's existing JSON convention. Response parsing uses `serde_yml` (JSON is a YAML subset; already a dep). (`22904d9`)

### Added — lint --fix

- **Opt-in auto-remediation: `ebman lint --fix --yes` + `--dry-run`.** Each `Rule` grows an optional `fix(&LintContext) -> Option<FixAction>` method (default `None` preserves the report-only shape). v1 auto-fix set: EBL001 (DeploymentPolicy: AllAtOnce → Rolling), EBL004 (BatchSize → MaxSize), EBL006 (Cooldown → 360s). v1 Manual fixes: EBL002 (path is app-specific), EBL005 (capacity is workload-specific). EBL003 (env Red >4h) has no fix — it's a state, not a config issue. (`5cb2ab8`)
- **Safety + audit + per-rule opt-out.** `--fix` requires explicit `--yes` (or `--dry-run` to preview); `--yes` + `--dry-run` mutex. Only rules whose issue passed the `--severity` / `--rules` filters are eligible for fix dispatch — `--rule EBL001 --fix` won't apply EBL004's fix even if both fire. Each dispatched fix writes an audit line tagged `stage=fix action=SetOption rule_id=ID` so `ebman audit --rule EBL001` returns clean per-rule history. Per-rule opt-out via `lint.fix_disable = "EBL004"` in `config.toml` (or `fix_disable = ["EBL004"]` in project-local `.ebman/ebman.toml`). Exit-code regime differs from `--no-fix`: `--fix` mode exits 0 on success / 1 on AWS dispatch failure, NOT 3 — operator's intent is "fix the issues", so a clean apply is exit 0. (`5cb2ab8`)

### Added — audit CLI

- **`ebman audit [--tail] [--since DUR] [--env NAME] [--rule ID] [--action NAME] [--json]`.** First-class scriptable surface for the existing `~/.cache/ebman/audit.log`. Default text mode renders pretty columns (TS / REGION / STAGE / ACTION / TARGET / OUTCOME); `--json` emits JSONL one entry per line. `--tail` polls the file at 1s intervals from EOF (Ctrl-C to exit); rotation detected by file shrink (resets offset). `--since 1h` filters to entries within the duration window. New `src/audit.rs` module with `AuditEntry` typed fields + `parse_audit_line` parser handling both the normal-action shape and the rollout-line shape uniformly via a `parse_kv_pairs` tokenizer (quoted values + naked spaces in unquoted values both supported). (`dda731d`)
- **Audit-line format change: `outcome=ok` as explicit key=value pair** instead of bare trailing `ok`. Pre-0.14 entries stay parseable but lossy (target value extends to include the trailing token); pinned in `parse_audit_line_pre_0_14_bare_ok_lossy_but_parses` so the soft-regression is documented. (`dda731d`)

### Internal

- **`reqwest` + `sha2` added as direct deps.** reqwest with `default-features = false, features = ["rustls-tls"]` to reuse the rustls already in the tree; ~1MB binary growth. sha2 was already transitive via aws-sdk; promoted to a direct dep so `src/llm.rs` can use it for cache keys.
- **Tests: 669 lib + 17 tui-common (up from 628 + 17 in 0.13).** +18 audit-parser tests, +8 lint fix() coverage tests, +13 llm prompt/cache/dispatch tests, +2 config round-trip tests for the new `[explain]` block, +1 project-local `lint.fix_disable` parse test, +2 `lint_fix_disable` round-trip tests. `cargo test` runtime unchanged (~3s on M1).

## [0.13.0] — 2026-05-27 — Multi-region everything: cross-region rollout + fleet-wide reads

ebman now treats the fleet as a unit. A new sequential
cross-region deploy primitive — `ebman action rollout` for
CI and `:rollout` for the TUI — pre-flights every region
(env existence, current version label) before dispatching,
shows a plan, then drives each region through Updating →
Ready+Green with a `decide_poll` state machine, halting on
the first failure with a single `rollout_id` correlating
every audit-log line. The smart-feature reads from 0.12
(`lint`, `drift`) gain matching `--regions r1,r2,r3` flags
for the same fan-out shape. Docs catch up with shipped
code: README gets an inline TOC + Install above the fold,
`docs/` gets an end-to-end review pass against the
`commands.rs` registry, and CLAUDE.md locks in a docs
audit as part of the release procedure so the drift
doesn't reaccumulate.

### Added — multi-region

- **`ebman action rollout` CLI — sequential cross-region deploy.** New top-level subcommand follows the 0.12 CLI charter (`action <verb>` for writes; `--regions r1,r2,r3` fan-out; `--yes` required; structured exit codes). Pre-flight phase builds a per-region `AwsClient::with(profile, Some(region))`, fetches the target env, records its current version label, and refuses to dispatch if any region fails the pre-flight (env-not-found, AWS error, profile mismatch). Plan rendered to stdout as a table (REGION / ENV / CURRENT → TARGET / STATUS). Dispatch phase drives each region in order: `UpdateEnvironmentRequest{version_label}`, then `decide_poll(status, health, elapsed, wait_for_green_secs, auto_rollback_secs)` state machine waits for `status=Ready AND health=Green|Ok` (closes the brief Updating+Green transition window — see 0.12 audit). Halts on first failure. Audit lines all share a single `rollout_id = rollout-YYYYMMDDTHHMMSSZ`. Headless surface for git-tag-triggered deploy automation. (`ee789db`)
- **`:rollout` TUI surface — plan overlay + state machine.** New `ActionFlow::Rollout(RolloutFlow)` variant in `mode_action.rs` drives the same engine from inside the TUI. `Planning` runs preflight in parallel across regions; `AwaitingConfirm` renders the plan table inline in the action modal (REGION / ENV / CURRENT / TARGET / STATUS columns via a `pad_right` helper, errors rendered on `↳` continuation lines so an early-return doesn't abandon later rows — bug caught in self-review of first cut); `Dispatching { next_index }` walks the regions sequentially with the same `decide_poll` state machine the CLI uses; `Done` shows the final outcomes. Operator can review the plan and `y` to dispatch, or `Esc` to bail before the first write. (`b9ad597`)
- **`ebman lint --regions` + `ebman drift --regions` — fleet-wide reads.** Both subcommands gain a `--regions r1,r2,r3` flag with the same fan-out shape as `action rollout`: per-region `AwsClient::with(...)`, iterate, tag the originating region into each `Issue.fields` map for JSON consumers, prefix the region into the text-mode output. Drift mode pairs the multi-region live read against a single tfstate (cross-region terraform workspaces). Empty `--regions ""` refused with exit code 2. The same engine that drove the 0.12 TUI overlay + single-region CLI now drives fleet-wide reads — no parallel implementations. (`73861fe`)

### Added — docs

- **README inline TOC + Install above the fold.** Hero section trimmed to lift the Install block within ~50 lines of the top so new visitors land on `brew install` / `cargo install` before the feature tour. Inline TOC anchors the workflow + reference sections so the README stays a navigable single-page entry-point even at its current scope. (`c8d5e65`)
- **`docs/` end-to-end review against shipped code.** Audit pass against the `src/commands.rs` registry caught: ~30 commands shipped without docs (mostly batch-* and config-*), a malformed `[lint]\ndisable = [...]` TOML example, a fabricated `ebman ctl reload` reference, stale wording from the 0.12 saved-views unification. All five `docs/*.md` reference pages updated to match shipped behaviour. (`3c652e2`)

### Internal

- **Release procedure: docs audit at tag time.** New CLAUDE.md section codifies the docs walk as a release-time check, enumerating which files to audit against which source (`commands.rs` ↔ `docs/commands.md`, every new `ebman <sub>` in `main.rs` against `docs/headless.md`, every new config key against `docs/configuration.md`, TOML examples must actually parse). Closes the only-caught-during-review-pass class of drift. The 0.13 audit found one `docs/headless.md` gap (`action rollout` + `--regions` not documented); fixed before tagging. (`0b627d0`)

## [0.12.0] — 2026-05-27 — Smart features: lint engine, terraform drift, workspace polish

ebman now understands your fleet. A rule-based diagnostic
engine surfaces operator-actionable issues (`:lint` TUI
overlay + `ebman lint` CLI for git hooks / CI / monitoring);
terraform integration detects drift between tfstate and live
EB state (`:drift` overlay + `ebman drift` CLI + `ⓣ` badge
in the env-name column + confirm-modal warning on writes
against tf-managed envs); confirm modals run all of the
above at write time so the operator sees rule-keyed risk
before authorising. Workspace polish: saved views unified
into a single store (`]`/`[` cycles full filter+sort+group
snapshots, not just filter strings); `:batch-set-option`
captures undo entries (closes a multi-env safety gap from
0.11); README split into hero + `docs/` so new visitors hit
"Install" inside ~100 lines instead of past ~350.

### Added — smart features

- **Rule-based diagnostic engine + `:lint` TUI + `ebman lint` CLI.** New `src/lint.rs` module with a `Rule` trait, structured `Issue` output (rule_id / severity / title / detail / suggestion / fields map), and 6 v1 rules: `EBL001` AllAtOnce on multi-instance env (downtime risk); `EBL002` Web tier with empty `/` health-check URL; `EBL003` env Red >4h (operational hygiene); `EBL004` Fixed `BatchSize > MaxSize` (deploy math broken); `EBL005` `MinSize=MaxSize=1` (no redundancy, Info); `EBL006` ASG `Cooldown < 60s` (thrashing, Info). Three surfaces share the engine: `:lint [ENV]` TUI overlay; `ebman lint [--env --json --severity --rules --quiet]` CLI with exit codes 0/1/2/3 (non-zero on issues for CI gating); confirm-modal warning lines at write time. Operator-tunable disables in both `~/.config/ebman/config.toml` (`lint.disable = "EBL001"`) and project-local `.ebman/ebman.toml` (`[lint]\ndisable = [...]`) — project disables extend the global set. Issue shape designed for an eventual `ebman explain ISSUE_ID` LLM call (out of 0.12 scope). (`6a96bb6` + `33ad2ee` + `f415526`)
- **Terraform integration: `:drift` TUI + `ebman drift` CLI + `ⓣ` badge.** New `src/terraform.rs` reads `terraform.tfstate` JSON directly (no shell-out to the `terraform` binary needed). Walks up from cwd for `.terraform/terraform.tfstate` (preferred — post-init location for S3 / Terraform Cloud backends) or a local `terraform.tfstate` (same discovery shape as `.ebman/` and `.elasticbeanstalk/`). Pure `compute_drift` compares tf-declared option_settings + version_label against live EB state, returns a structured `Vec<DriftField>` sorted deterministically (version_label first, then option_settings by ns+name). Direction-aware semantics: pairs PRESENT IN TF are compared; live-only settings aren't drift (could be EB defaults or operator-set additions); empty tf version_label skips the version drift check (operators using a deploy pipeline don't want drift alerts every deploy). Three surfaces: `:drift [ENV|refresh]` TUI overlay; `ebman drift [--env --tfstate --tfdir --json --quiet]` CLI; `ⓣ` (U+24E3) badge in the env-name column for tf-managed envs (O(1) `HashSet` lookup per row, refreshed on context switch + manual `:drift refresh`); confirm-modal yellow warning line on destructive actions against tf-managed envs (`⚠ env is terraform-managed — changes will drift on next plan/apply`). (`ba02e75` + `7bd6415` + `c7b4ff8`)
- **Confirm-modal lint hooks at write time.** Every confirm modal now runs the lint engine against the env's pre-write state and renders Warn+ issues as inline yellow warning lines. Generalises the health-check probe + unavailability pill pattern — same modal shows ALL relevant risks before the operator confirms, not just the two specialised ones. Same Issue shape `:lint` and `ebman lint` already render. Operator-tunable disables apply here too. (`6607ba8`)

### Added — workspace polish

- **Saved views unified.** Closed a long-deferred BACKLOG item: `App.named_filters` (filter-only) and `App.saved_views` (full filter+sort+group+scope) collapsed into a single store. `]` / `[` now cycles FULL views — sort + group apply alongside filter, the gh-dash-style "tabs" the BACKLOG had been promising since 2026-05-24. Chip bar reads from `saved_views`. `:filter NAME` / `:save NAME` / `:drop NAME` / `:filters` and `:save-view NAME` / `:view NAME` / `:view-drop NAME` / `:views` all operate on the unified store with different encodings (filter-only vs full snapshot). Legacy `filter.NAME = "..."` lines in `state.toml` auto-promote into `saved_views` on first load using the filter-only encoding; explicit `view.NAME` wins on collision. First save after upgrade drops the legacy output. (`bb7547b`)
- **`:batch-set-option` captures undo entries.** Closed the multi-env undo gap from 0.11 — `spawn_batch_set_option` now does the same pre-write `DescribeConfigurationSettings` read + `build_undo_entry` + `AppMsg::UndoCaptured` dispatch as its single-env sibling, so each env in a batch contributes its own undo entry. Repeated `:undo` walks the batch backwards. Self-review caught a context-switch race (env terminated mid-batch); guarded with an upfront fleet-presence check + audit-logged skip. (`76e54b6`)
- **README + `docs/` split.** 448-line README trimmed to ~103: hero + triage workflow + key highlights + install + quickstart + documentation index. Reference moved to topic-grouped files under `docs/` (keys / commands / configuration / fonts / headless / safety+privacy / development). New visitors hit "Install" inside ~100 lines instead of past ~350 of reference tables. (`166f42b`)

### Verified — pinned by experiment

- **OSC 8 terminal hyperlinks not viable in ratatui 0.29.** Re-attempted (vs the 0.11 assumption-based skip) with a real experiment in `ui::tests::osc8_in_span_is_split_into_per_byte_cells_ratatui_0_29_limitation`. Confirmed: each byte of an OSC 8 escape sequence gets its own 1-cell-wide printing cell — a 24-byte opener consumes 24 cells of layout space, pushing the visible text past the buffer width. The regression test pins the broken behavior so a future ratatui upgrade that adds zero-width control handling will fail it and prompt us to revisit. (`4c717ad`)

### Internal

- **CLI charter doc in BACKLOG.** Locked conventions for top-level CLI shape (flat verbs for reads, `action <verb>` for writes, `ctl` control plane, `mcp serve` reserved for server-mode futures), per-command flags (`--env`, `--json`, `--quiet`, `--watch`, `--regions`, duration grammar), exit-code matrix (0/1/2/3/4/5). New `ebman lint` and `ebman drift` subcommands follow it; future commands stay symmetric. (`3bd681d`)

## [0.11.0] — 2026-05-26 — Triage ergonomics: freeze, undo, aliases, capacity preview

Small but focused minor — picks up where 0.10 left off and
extends the safety-net + observability themes into day-to-day
config edits and incident triage. Every option-settings write
is now reversible via `:undo`; mid-incident operators can lock
the fleet with `:freeze-deploys "incident #N"`; the Deploy
confirm modal grew a fourth signal (capacity impact) alongside
the inline preview + health-check probe; and `alias.NAME = "…"`
entries in `config.toml` let daily-driver shortcuts shrink to
one keypress.

### Added

- **`:undo` for the last option-settings write.** Automatic
  before-state capture on every `spawn_option_settings_update`
  dispatch (covers `:set-option` / `:keypair` /
  `:deployment-policy` / `:rolling-update` / `:health-check-url`
  / `:env-edit` / `:capacity` / `:scaling-triggers` /
  `:listener-edit` and the form-driven equivalents). 10-entry
  ring buffer (`App.undo_history`); `:undo` pops the back and
  re-dispatches the reverse-action via the same spawn — which
  captures ITS own undo, so `:undo`+`:undo` is redo for free.
  Empty-string-prior values reverse via `to_remove` (not empty
  `to_set`) since EB doesn't distinguish unset from empty.
  Cross-context cleared on `apply_rebuild`. Refuses cleanly when
  the captured env is terminated OR filtered out of the current
  view (in the latter case the entry is put back on the deque so
  the operator can retry after clearing the filter). Pure
  `build_undo_entry` helper unit-tested across the four
  reverse-action shapes. (`aa253bd`, follow-up display-row-index
  fix `7516200`)
- **`:freeze-deploys [reason]` / `:thaw-deploys`.** Session-
  scoped fleet-wide write-lock with an operator-supplied reason,
  layered above the per-env / per-account `safety.*` pins in
  `is_read_only_for`. Refusal toast surfaces reason + age
  (`"deploys frozen (3m ago): incident #1234 — :thaw-deploys to
  unfreeze"`). Audit-logged. Re-issue updates the reason in
  place. Not persisted to `state.toml` (intentional — durable
  pins use the existing `safety.*` mechanism). Useful during
  incident triage to prevent accidental deploys mid-investigation.
  (`f51168b`)
- **Pre-deploy "estimated unavailability" line in the confirm
  modal.** Fourth confirm-time signal alongside the impact
  preview, version metadata, and health-check probe. Renders
  `deploy plan: POLICY → max N/M instances unavailable` (yellow
  if any unavailability, green if none) computed from the env's
  deployment policy + batch settings + ASG max-size. Pure
  `compute_unavailability_count` + `compute_batch_count` +
  `format_unavailability_line` helpers covering all five EB
  deployment policies (AllAtOnce / Rolling /
  RollingWithAdditionalBatch / Immutable / TrafficSplitting)
  plus an unknown-policy worst-case fallback. Skipped in
  `--demo` mode. (`f1b5b2c`)
- **Custom command aliases in `config.toml`.**
  `alias.dp = "deploy --auto-rollback 5m"` entries expand on
  command-bar entry before the dispatch match — `:dp build-900`
  becomes `:deploy --auto-rollback 5m build-900`. Single-level
  expansion only (no transitive chaining → no infinite-loop
  footgun, no cycle-detection complexity). Pure
  `expand_command_alias(line, aliases)` helper unit-tested.
  Named `command_aliases` on Config + App to disambiguate from
  the existing `:alias <env> <label>` env-rename feature (which
  is state.toml-persisted and unaffected). (`c70c862`)

### Fixed

- **`:undo` table_state index mismatch under active filter or
  grouping.** Code-review caught: `cmd_undo` set
  `table_state.select(Some(idx))` using
  `environments.iter().position(...)` — the env's index in the
  unfiltered fleet vec — but `selected_env()` reads from
  `display_rows()` (filtered + grouped view). The two index
  spaces diverge whenever a filter is active or grouping
  inserts separators, so the dispatch could target the wrong
  env or hit out-of-bounds. Fix: look up the target in
  `display_rows()` space. Also split "env not in view" into
  two clearer refusals (terminated vs filtered out, with
  the entry put back on the deque in the filtered-out case).
  +2 regression tests. (`7516200`)

### Skipped on purpose

- **OSC 8 terminal hyperlinks.** ratatui 0.29 has no OSC 8
  support — its cell-based buffer mis-handles escape sequences
  and breaks width calculations. Workaround would require a
  custom widget that bypasses ratatui's diff renderer per-line
  (brittle). Design trade-off with no obvious winner. Revisit
  if upstream ratatui adds native support.
- **`:config-diff --at 1h|24h|7d`** (point-in-time config diff).
  Re-audit caught a false premise in the BACKLOG entry: EB's
  event API only carries free-text messages (`"Environment
  configuration was updated successfully"`), no structured
  before/after option-settings deltas. The "replay backward"
  mechanic isn't implementable against EB's API surface. The
  honest reshape (a `--window` flag on existing `:changes`)
  duplicates 80% of `:changes` for marginal value.

## [0.10.0] — 2026-05-26 — Deploy story complete: safety nets, observability, CI parity

This release completes the deploy story 0.9.0 started: every step
of "ship a build" is now operator-observable, composable, and has
a safety net. The auto-rollback watchdog (0.9.0) is joined by a
wait-for-green watcher, an operator-named rollback target, an
explicit abort, a header countdown pill, and a non-interactive
CLI surface for CI/CD pipelines. Two more guardrails fire at
confirm-time before a deploy commits: an inline version preview
and a live health-check probe. Promotion across envs ships as
`:promote-env STAGING PROD` so the daily staging→prod gesture is
one dispatch. Outbound notifications fan audit lines to a
Slack-shaped webhook; the EB CLI's `.elasticbeanstalk/config.yml`
slots in as a config source so existing EB CLI users get
working-context discovery for free.

### Added — confirm-modal safety net

- **Pre-deploy health-check probe.** Every `:deploy` confirm modal now fetches the env's `Application Healthcheck URL` option-setting, composes a probe URL against the env's CNAME, and HEADs it via curl (`-L --max-time 2 -I`) at confirm time — not dispatch. Silence on 2xx (modal stays clean); yellow `⚠ health-check probe: <reason>` line on non-2xx / timeout / transport error, plus a muted hint `(deploy will proceed; consider --auto-rollback Nm if this matters)`. Catches the canonical auto-rollback footgun (new version doesn't have the configured `/health` endpoint → instant Red after deploy) BEFORE the operator commits. Pure helpers `build_health_check_probe_url` + `classify_health_check_status` unit-tested across the path-normalisation + status-code matrix. Skipped in `--demo` mode so synthetic CNAMEs don't pollute screencasts. (`04e4eac`)
- **Pre-deploy preview inline in the confirm modal.** Every `:deploy LABEL` confirm modal now auto-fetches `list_application_versions` and renders the existing `format_deploy_preview` body (candidate label / age / description / rollback-warning when candidate is older than current) inside the modal — no separate `:deploy LABEL --preview` round-trip required. Loading placeholder while the fetch is in flight; failures inline as `version preview unavailable: <reason>` rather than leaving the slot blank. (`5ef0a97`)

### Added — deploy story

- **`:promote-env SOURCE TARGET [--auto-rollback Nm] [--wait-for-green Nm]`** — one-command staging→prod promotion. Takes SOURCE's current `version_label`, opens the deploy confirm on TARGET (not the selected env), threads both watchdog flags. Routes through a new `open_parameterised_action_on(env, …)` escape hatch so the destination is named, not inferred from the table cursor. Refuses if SOURCE has no version, source==target, or SOURCE's version is already on TARGET. Config-options promotion (copying operator-set option-settings deltas alongside the version) is a deeper follow-on; today operators run `:config-diff SOURCE` first if they need to verify alignment. (`a1f3b7b`)
- **`:deploy LABEL --wait-for-green Nm`** — pure-observability companion to `--auto-rollback`. Arms a watcher at dispatch; `apply_refresh` pins success (`✓ deploy reached Green: ENV`) when the env reaches Green or pins a timeout error if the deadline elapses while still non-Green. Different glyph + colour (`👁 watching ENV REMAINING`, theme.title) from the `⏱ rollback` pill so the operator can tell at a glance which kind of in-flight observer is on the env. Composes with `--auto-rollback` — both flags can be set on the same deploy. (`2328c83`)
- **`:rollback --to LABEL [--auto-rollback Nm]`** — operator-named rollback target. Skips the snapshot/event-scan detection and routes straight to the deploy confirm with the named label. Composes with `--auto-rollback Nm` so the operator can dispatch "roll back to build-820, auto-roll-forward to build-823 if Green doesn't land within Nm" in one command. Validates non-empty target + refuses idempotent same-version rollbacks. (`021127c`)
- **`:abort-rollback [ENV]`** — explicit disarm. No-arg drains every armed watchdog in the current context; with an env name, just that one. Audit-logged. (`0293fd3`)
- **Armed-watchdog visibility.** Header countdown pill (`⏱ rollback prod-api in 4m22s`) plus `:rollbacks-armed` (alias `:rb-armed`) overlay listing every armed watchdog with env / target / armed-ago / deadline-in. Pure renderers covered by tests. (`3a81329`)

### Added — CI / CD ergonomics

- **`ebman action deploy --env X --version Y [--wait-for-green Nm] [--auto-rollback Nm]`** — non-interactive CLI parity with the typed-command `:deploy`. Polls EB every 5s for Green/timeout/rollback resolution; pure decision helper `decide_poll()` is unit-tested across the full four-state matrix. Distinct exit codes for CI branching: 0 = ok, 1 = AWS error, 2 = usage error, 4 = wait-for-green timeout, 5 = auto-rollback dispatched. Same duration grammar as the TUI path (`5m` / `30m` / `1h`). Refuses upfront if `--auto-rollback` is set but the env has no prior version to roll back to. (`fa6ba36`)
- **`notify_webhook` outbound integration.** New opt-in `config.toml` setting `notify_webhook = "https://..."` (or `""` to disable) arms a fire-and-forget POST on every audit-log line. Body is Slack-incoming-webhook-shaped — a top-level `text` field renders the audit line for human-readable Slack channels, with structured sibling keys (`at`, `account`, `profile`, `region`, `detail`) for routing / filtering by other consumers. Shells out to `curl` (10s cap, same approach as `fetch_url_text`) so we don't add an HTTP-client dep. Webhook failures log via `tracing::warn!` but never alarm the operator — the local `audit.log` remains the source of truth. (`71f4bd3`)
- **EB CLI `.elasticbeanstalk/config.yml` reader.** New `eb_cli` module walks up from cwd looking for the EB CLI's project-config marker directory and parses `config.yml` for default `profile` / `default_region` / `application_name`. Most EB CLI users already maintain this file; reading it lets ebman pick up the working context without forcing a duplicate `.ebman/ebman.toml` entry. Precedence: `.ebman/ebman.toml` > `.elasticbeanstalk/config.yml` > persisted `state.toml`. `application_name` fills in as a soft filter prefill when `.ebman/` hasn't set one. Parse errors / null values / unknown keys all silently fall back to defaults — a corrupt EB CLI file can't refuse to launch ebman. (`d8376e2`)

### Fixed

- **`Updating`+`Green` false-positive in deploy watchers.** EB briefly leaves `health=Green` while `status` flips to `Updating` right after `UpdateEnvironment`. Three watchers were checking health alone and false-positiving during that window: the auto-rollback watchdog (disarm before deploy rolled — safety net evaporates), the wait-for-green watcher (premature "✓ reached Green" pin), and the CLI `decide_poll` (exit 0 before deploy started — CI gates passing on rolling deploys). Fix: new pure `deploy_settled_green(status, health)` requiring BOTH `status=Ready` AND `health=Green/Ok`; all three sites now route through it. (`e705d54`)

## [0.9.0] — Pre-deploy snapshot + auto-rollback

Headline addition is `:deploy LABEL --auto-rollback Nm` — a
canary-style safety net for production deploys. Every `:deploy`
captures the env's pre-deploy `version_label` into a persisted
snapshot; the `--auto-rollback Nm` flag arms a watchdog that
redeploys that snapshot if the env hasn't reached Green by the
deadline. Eliminates the "operator dispatched a bad version,
walked away, came back to a Red prod" failure mode. Also folds
in a code-review pass + an `:about`-overlay sizing fix that
0.8.1 users would otherwise have to wait for.

### Added
- **`:deploy LABEL --auto-rollback Nm`** — arms a per-env watchdog after dispatch. Two outcomes: env reaches Green by the deadline → watchdog disarms with a `pin_status` toast; env still Red / Yellow at deadline → ebman automatically redeploys the captured snapshot's previous version. Same duration grammar as `:logs-insights --window` (`5m` / `30m` / `1h`). The auto-rollback respects per-env / per-account read-only safety pins (`safety.envs.NAME.read_only`) — if the operator pinned the env to read-only mid-window, the watchdog disarms with an error pointing at the lock rather than punching through. Audit-logged as `action=AutoRollback target=ENV version=LABEL health=HEALTH`. (`9392f25` + follow-ons)
- **Pre-deploy snapshots persist to `state.toml`.** Every `:deploy` captures the env's current `version_label` into `App.deploy_snapshots` (in-memory) AND serialises to `state.toml` as `deploy_snapshot.ENV = "label|RFC3339-ts"` lines. Cross-session `:rollback` falls back to this snapshot (much more reliable than the event-history scan which has a 100-event window cap). Snapshots are dropped on context switch (account / region change) so a same-named env in another context can't trigger a stale-target rollback. (`8a877f2` + `6b1e339`)
- **Early-disarm on Green refresh.** The watchdog used to wait the full N minutes even if the env recovered at minute 1. New `apply_refresh` decision pass drains the watchdog the moment the env crosses Green, with a `pin_status` disarm toast. Operator sees recovery acknowledged in real-time. (`204903c`)
- **AWS-mock tests for new 0.8/0.9 SDK calls.** `fetch_alarm_history` (CloudWatch `DescribeAlarmHistory`) + `run_shell_command` (SSM `SendCommand` + `GetCommandInvocation` polling loop) both have mocked-AWS coverage now. The SSM polling-loop test uses `#[tokio::test(start_paused = true)]` so the 2 s poll interval doesn't actually sleep. (`60bfe25`)

### Fixed
- **`:about` overlay no longer wraps text mid-word.** The Stacked layout sized the popup at `ABOUT_SCENE_W + 6 = 46` cols, but the text lines were designed for `ABOUT_TEXT_W = 58`. "Polymorphism Ltd builds operations tools..." wrapped to "operations tools f / Hire u / what's missing — happ" with everything truncated. Popup now sizes to `max(scene, text) + 6 = 64`; the layout-picker threshold bumps accordingly. +3 regression tests. (`a10c913`)
- **`armed_watchdogs` + `deploy_snapshots` no longer leak across context switches.** `apply_rebuild` (the account / region switch handler) now `.clear()`s both alongside the other context-scoped state. Previously a same-named env in the new context could be seen as "still armed" by the early-disarm pass, and the late deadline tokio — even though the generation guard drops it — could in principle have triggered a spurious rollback if timing aligned. (`6b1e339`)
- **Same-tick race between deadline message + refresh result.** Earlier shape had `handle_auto_rollback_check` dispatching inline using cached health. If the deadline message landed before the refresh result, the handler read stale (Red) health and dispatched — even though the refresh would have shown Green. Inverted: deadline message now just kicks a manual refresh; `apply_refresh` is the single decision point and reads the freshly-applied health. Trade-off: up to one refresh-roundtrip of extra latency past the deadline before dispatch, well below the human-noticeable threshold. (`ac95d58`)
- **`DeploySnapshot::parse_persisted` failures now emit a `tracing::warn!`.** Malformed state.toml entries were silently dropped before — confusing UX when the operator then ran `:rollback` and got "no snapshot" without knowing the file had one. (`6b1e339`)

### Changed
- **`:rollback` prefers the captured snapshot when one exists.** Snapshot lookup is O(1) in the in-memory map and more reliable than the existing event-history scan (which has a 100-event window cap that can miss the actual previous version on chatty envs). Falls back to the event scan when no snapshot exists. (`9392f25`)
- **`AwsClient::stub()` / `AwsClient::for_tests()` / `App::for_tests()`** tightened from `pub` to `pub(crate)`. Every caller lives in this crate (test code + `App::new_demo`); no need to expose to downstream consumers. SemVer hygiene. (`6b1e339`)
- **`DeploySnapshot` + `ArmedWatchdog`** are now `pub(crate)`. Used only as internal App state. (`6b1e339`)
- **`run_shell_command` uses `tokio::time::Instant`** for the deadline so paused-clock tests can exercise the timeout branch. Production behaviour unchanged. (`60bfe25`)

### Internal
- **New `dispatch_auto_rollback(env_name, health)` helper** in app.rs — shared between `apply_refresh`'s expired-deadline path and (formerly) the inline handler. Single source of truth for the rollback dispatch shape. (`ac95d58`)
- **New `pin_error(msg)` helper** symmetric to `pin_status`. Used by `dispatch_auto_rollback`'s "no snapshot" branch so the warning survives `apply_refresh`'s same-tick auto-clear. (`ac95d58`)
- **Pre-commit hook tightened** to run `cargo clippy --all-targets -- -D warnings` (was `cargo fmt --check` only). Catches the doc-lint class that bounced CI on the f60ba3c push. (`b240d4f`)

### Test foundation
- 491 tests + 16 in tb-tui-common. New since 0.8.1: 4 AWS-mock tests for SSM + CW (`run_shell_command_collects_per_instance_result_on_success`, `run_shell_command_synthesises_local_timeout_when_deadline_passes`, `fetch_alarm_history_extracts_kind_and_summary`, `fetch_alarm_history_tolerates_missing_optional_fields`); 5 auto-rollback tests covering the decision matrix (disarm-on-Green, dispatch-on-deadline-non-Green, no-snapshot error path, keep-armed-before-deadline, noop-when-no-watchdog); 1 context-switch clear test; 2 persistence round-trip tests; 3 :about overlay-sizing regression tests.

## [0.8.1] — Demo mode, hero gif, terminal title

A small point release on top of 0.8.0. Headline addition is
`--demo` — a synthetic-fleet runtime that backs the README's
animated demo gif and gives new users a no-AWS-required first
launch. Also folds in a code-review fix from a real data-loss bug
the demo mode would otherwise have introduced, plus the terminal-
title polish that mirrors what k9s and lazygit do.

### Added
- **`ebman --demo`** — runs against a hand-crafted six-env `ledgerly` fleet (Web + Worker envs across Green / Yellow / Red / Updating health tiers; one Worker with a 12-deep DLQ) with no AWS calls, no disk reads. The whole UI surface stays usable: filter, sort, `:why` overlay, drill into Detail (Health / Events / Instances / Queue tabs are all fixture-populated), and `s` on Detail/Instances opens a fake SSM session whose canned content (banner + `uptime` + `tail` on the EB engine log) types itself out at ~60 cps. Spawn-site gates in `aws.rs` short-circuit every `list_*` / `describe_*` / `:why` fetch to fixture data so nothing falls through to the stub AwsClient. New `src/demo_fixture.rs` carries the data; new `App::new_demo(config)` + `App.demo_mode: bool` carry the runtime state.
- **Terminal window title set to `ebman` on TUI entry.** Single OSC 2 escape via crossterm's `SetTitle` in `enter_tui()`. Honoured by xterm / iTerm2 / Terminal.app / Ghostty / Alacritty / WezTerm / VS Code's terminal; ignored silently by terminals that don't.
- **`demo.gif` rendered into the README hero slot.** Captured via VHS against `--demo`; the `demo.tape` script lives next to it so future renders are one `vhs demo.tape` away.
- **`scripts/update-formula.sh`** Homebrew bumper (already in 0.8.0; explicitly noted here because it now drives every release with no manual SHA fiddling).

### Fixed
- **`--demo` no longer clobbers `~/.config/ebman/state.toml` on exit.** The fixture sets a synthetic profile, region, env names, and `cost_enabled = true`. Pre-fix, `main.rs:122`'s `persist_state()` would unconditionally write that to the operator's real state file. Now `persist_state()` early-returns when `App.demo_mode` is true. +1 regression test.
- **`:ssh` and `:ssm-run` now write to the audit log.** Other write-class commands (deploy / terminate / DLQ purge / alarm CRUD) already write `stage=dispatched` + `stage=completed` lines to `~/.cache/ebman/audit.log`. SSM Session Manager and Run Command are also write-class (a shell command can mutate state), and they're now in the log too — including the per-instance ok=N/total summary for `:ssm-run`.
- **README L211's stale `:diff NAME` description** updated to advertise the post-0.8 two-arg form + the other 0.8 inspection commands (`:config-diff-local`, `:lineage`, `:alarm-history`, `:ssh`, `:ssm-run`).

### Internal
- **Pre-commit hook tightened** to also run `cargo clippy --all-targets -- -D warnings` (was: `cargo fmt --all -- --check` only). Caught the `+ producing output` doc-lint that bounced CI on the f60ba3c → f8ebc33 push and would otherwise have bounced future commits too. Lives at `.git/hooks/pre-commit` (local-only).
- **`AwsClient::stub()` + `AwsClient::for_tests()`** lose their `#[cfg(test)]` gates — `App::new_demo` needs them at runtime.
- **Cargo.toml workspace comment** updated to describe the shipped surface + the `tb-tui-common` rename + the pgman consumption path (was: "more migrations coming in 0.8" — anachronistic post-release).
- **Status-line config** (`.claude/settings.local.json`) for a `ebman <version>` claude-code status line, untracked + maintainer-local.

## [0.8.0] — Workspace refactor, eight new commands, per-env safety pins

Architecture: the bin became a lib+bin so a sibling `tui-common`
workspace crate can share splash / theme / overlay / font-probe / util
modules with another k9s-style TUI in the same shape (`pgman`). Operator
features: eight new commands (`:diff ENV-A ENV-B`, `:lineage`,
`:alarm-history`, `:ssh`, `:ssm-run`, `:config-diff-local`, and `]` / `[`
cycle for the saved-filter chip bar), plus a cost-aware `:why` /
Detail/Health view when `:cost on` is enabled. Safety: per-env /
per-account read-only pins via `safety.envs.NAME.read_only` and
`safety.accounts.NAME.read_only` in `config.toml`, swept across ~20
destructive sites via a new `deny_write(env, verb)` helper, plus a
project-local `.ebman/ebman.toml` so a repo can pin its working
profile / region / filter without leaking credentials.

### Added
- **`:diff ENV-A ENV-B`** — extends the existing single-arg `:diff` to also accept two explicitly-named envs, so an operator can compare `staging` ↔ `prod` without first selecting one of them. Reuses the existing `Overlay::Diff` renderer; same-env-twice and unknown-env get clear errors. (`9f76333`)
- **`:lineage`** — deploy-only chronological timeline for the selected env. Where `:changes` mixes deploys with config-change events, `:lineage` filters to events that carry a `version_label`, collapses consecutive same-label events into one row (a deploy emits multiple events: started / instance OK / completed), and shows the deploy's span (`took`) plus the gap to the next-older deploy (`Δ since previous`). Pure `build_lineage` + `format_lineage`. (`235d135`)
- **`:alarm-history NAME`** — recent CloudWatch alarm transition timeline. Fetches up to 50 entries via `cw:DescribeAlarmHistory`, surfaces them as a TextOverlay newest-first with timestamp + kind (`StateUpdate` / `ConfigurationUpdate` / `Action`) + summary. Empty result shows the 90-day-retention hint so the operator isn't left wondering whether the fetch succeeded. (`dc416b3`)
- **`:ssh [i-abc]`** — SSM Session Manager from the command bar. With an arg, targets the named EC2 instance directly (validated to start with `i-`); without, opens a picker over cached `Detail.instances` (same source as `:resources` and the `s` keybind on Detail/Instances). Routes through the existing `pending_shell_target → open_embedded_shell` machinery — same TUI-suspend/resume + alt-screen dance the existing instance-tab `s` keybind uses. Requires the AWS CLI + `session-manager-plugin` on PATH. (`39f0de7`)
- **`:ssm-run "<shell-command>"`** — fan a shell command across the env's instances via SSM Run Command (`AWS-RunShellScript`). Targets are read from cached `Detail.instances`; the result lands as a TextOverlay with per-instance `─── id [status, exit=N] ───` headers and stdout/stderr blocks (50-line + 200-char-per-line truncation so verbose output doesn't blow out the overlay). 60s wall-clock cap; instances still running past the deadline get a synthetic `TimedOut(local)` row. Gated by `deny_write` — SSM can mutate state, treat it as a write. New `aws-sdk-ssm` dependency. (`7a56316`)
- **`:config-diff-local [NAME]`** — diff the deployed env's current option settings against a local EB CLI saved config (`.elasticbeanstalk/saved_configs/<NAME>.cfg.yml`). No arg auto-picks the lone file; with multiple, lists names. Bridges EB CLI users into ebman: answers "is what I committed still what's deployed" without rerunning `eb config get` and eyeballing the YAML. New `src/saved_config.rs` module with `parse_saved_config` (coerces YAML scalars — `true` / `4` / `'4'` all become `"4"`), `discover_saved_configs`, `saved_config_name`. New `serde_yml` dependency. (`46a41f6`)
- **Cost in `:why` + Detail/Health** — when `:cost on` has populated `app.costs` from Cost Explorer, the `:why` overlay shows a new top-of-overlay `cost  $NN/mo` row right after the runbook line, and Detail/Health appends a `cost: $NN/mo` chip to its status line. Same green/muted/red bucket palette as the COST column. Both sites no-op when cost tracking isn't enabled — operators who don't care see no layout change. (`351bd7b`)
- **`]` / `[` cycles through saved-filter chips on the main view** — the chip bar above the env table has shown active named-filter membership since `named_filters` landed; the missing piece was a keybind to flip between them. `]` / `[` (guarded by `detail.is_none() && !named_filters.is_empty()` so Detail/Metrics' existing bindings keep working) now cycles through `named_filters` in BTreeMap sort order. (`b240d4f`)
- **Per-env / per-account read-only safety pins.** `config.toml` `safety.envs.NAME.read_only = true` and `safety.accounts.NAME.read_only = true` parse + round-trip; lifted onto `App.safety_envs` / `App.safety_accounts`. New `App.is_read_only_for(env_name)` resolves global → per-env → per-account-by-profile-name; `App.deny_write(env_name, verb) -> bool` sets the toast + returns the gate in one call. Wired into ~20 destructive sites (lifecycle, deploy, config edits, DLQ resend/purge/replay, tags, delete-app-version, option-settings updates, alarm create/delete, config-template apply/save, custom-platform-delete). The four batch-op sites in `cmd_write.rs` still gate on the global flag — refuse-some-keep-others inside the dispatch loop is a deeper refactor and stays on the BACKLOG. (`7a23333` + `9257d0a`)
- **Project-local `.ebman/ebman.toml`** — walks up from cwd looking for a `.ebman/` directory, reads `ebman.toml` if found. Schema: `profile`, `region`, `application` (filter prefill), `filter`, and `[runbooks]`. Profile / region win over persisted state so a repo pins its working context; runbook entries merge with the user-level map with project-wins-on-collision. Commit-into-the-repo design (no credentials in the file). Used to wire SSO-via-multi-account workflows where every repo wants a specific working context. (`5a8d35c`)
- **`scripts/update-formula.sh vX.Y.Z`** — long-promised Homebrew formula bump helper. Downloads the three release tarballs via `gh release download`, computes SHA-256s, rewrites both `Formula/ebman.rb` files (this repo + sibling `tombaldwin/homebrew-tap` clone) idempotently. Bash-3.2-safe (macOS default). Closes the recurring "remember to bump the SHA256s on each release" footgun. (`9ef1b15`)

### Changed
- **Splash holds on the final frame for ~2s before wrapping** — the new beanstalk-growing animation reaches a stable "bud" frame as its terminal state, but the splash was cycling back to frame 0 too aggressively, giving the impression the animation hadn't finished. `FINAL_FRAME_HOLD_TICKS = 67` (≈2 s at 30 fps) holds the bud frame so it reads as the closing pose rather than a fleeting in-between. (`867932c`)

### Internal
- **Lib+bin refactor.** New `src/lib.rs` declares every `pub mod` + the `Tui` + `LogReloadHandle` type aliases. Splash code (446 lines + 14 frame consts + 6 tests) lifted out of `main.rs` into its own `src/splash.rs`. `main.rs` is now a thin bin: argv parsing, TUI lifecycle (enter_tui / leave_tui / panic hook), the three subcommand handlers (envs / action / ctl), logging setup. Unblocks the `tui-common` workspace crate. Test count preserved: 443 = 436 lib + 7 bin. (`b582bc2`)
- **`tui-common` workspace crate.** Root `Cargo.toml` has `[workspace] members = ["tui-common"]` + `default-members = [".", "tui-common"]`; the `tui-common/` crate is `version = 0.1.0, publish = false` with minimal deps (crossterm + ratatui + tracing). Five modules migrated (16 tests across them): `font_probe` (Powerline probe), `overlay` (`OverlaySize` + centred-rect helpers), `util` (`parse_bool` + `write_atomic`), `theme` (`IconStyle` + `contrast_text_for` WCAG picker), `splash` (pixel-art `render_frame` loop with palette closure). All re-exported from ebman so existing call sites stay unchanged. Sibling `pgman` can `path-dep` on this for local dev. (`d9cefca` → `ec0621c`)
- **Mode handler split.** The six inline `Mode::X => match key.code { … }` blocks in `handle_key` (Filter / Help / Command / Palette / QuickJump / Picker) are now one-liners delegating to `handle_X_key(key)` in a new `src/app/mode_keys.rs` (203 lines, follows the `cmd_*` split pattern). `app.rs` 16,394 → 16,211 lines. (`fbb5bb6`)
- **`project.rs` migrated to serde + toml (proof of concept).** The hand-rolled parser is gone; `toml::from_str` does the work, with `#[serde(default)]` for forward-compat against new schema fields. Empty-string→None preserved via a small `deserialize_non_empty` adapter. `state.rs` / `config.rs` deferred — format-collision issues (`filter = "foo"` vs `filter.NAME = "..."` in state, CSV-in-string fields in config) need their own focused session. (`0cac196`)
- **Integration test coverage.** 5 new `App::for_tests` golden-path workflows (`space_toggles_multi_select_and_esc_clears_it`, `filter_mode_text_input_and_backspace_round_trips`, `esc_in_filter_mode_clears_the_filter`, `star_toggles_pinned_set_for_selected_env`, `picker_workflow_open_filter_enter_dispatches_choice`). Coverage 7 → 12 demo workflows. (`6fc6dc5`)
- **`release.yml` `workflow_dispatch` trigger.** Manual re-run of the crates.io job when the secret was missing on the first `release.published` fire; takes a `tag` input so the checkout pulls the right ref. (`ca83586`)
- **Homebrew tap caught up to 0.7.0.** `tombaldwin/homebrew-tap` had been stuck at 0.3.5 since first set up — 0.4.x / 0.5.x / 0.6.x / 0.7.0 never made it across. Bumped + verified end-to-end (`brew tap tombaldwin/tap && brew install ebman` resolves, installs, `ebman --version` reports `0.7.0`). The new bump script keeps future tags in sync.

### Test foundation
- 470 tests (was 443 at 0.7.0 → 0.8.0 opener). New: 3 per :diff two-arg, 3 per :lineage (build + format + edge cases), 2 per :alarm-history, 3 per :ssh dispatch, 5 per :ssm-run (renderer + edge cases + dispatch), 7 per saved_config (parse + discover + name extraction), 3 per cycle_named_filter (wrap forward / backward / empty). Plus integration tests above and tui-common's 16 sub-crate tests.

## [0.7.0] — Streaming bundle upload, automated publish, webhook trim

A short release focused on operator hygiene — lifts the 5 GiB deploy ceiling
without holding the bundle in RAM, automates the manual `cargo publish` step
that lapsed twice in the 0.4.x line, and trims the half-built single-URL
webhook in favour of a tracing + audit-log signal operators can wire to
whatever notifier they want.

### Added
- **`:deploy --from` streams from disk and uses multipart above 64 MiB.** The previous path read the whole bundle into RAM via `std::fs::read` and used a single `PutObject` capped at 5 GiB. Now `AwsClient::upload_bundle` streams via `ByteStream::from_path` below the threshold and switches to multipart in 16 MiB chunks above it (`CreateMultipartUpload → UploadPart×N → CompleteMultipartUpload`), with `AbortMultipartUpload` on every failure path so S3 doesn't accumulate orphaned parts. Peak RAM is one part regardless of bundle size; the 5 GiB ceiling becomes 10,000 × 16 MiB = 160 GiB headroom, well above S3's 5 TiB object cap. Pure helpers `should_multipart` + `plan_part_lengths`; a mocked-AWS happy-path test exercises the three multipart calls, and a separate abort-on-failure test pins the orphan-prevention invariant.
- **`cargo publish` runs from the release workflow.** A new `crates_io` job in `.github/workflows/release.yml` fires on the `release: published` event (not tag push) so the maintainer still reviews the draft GitHub Release before crates.io is updated — once published, crates.io can't be unpublished, so the human gate matters. Gated on the `CARGO_REGISTRY_TOKEN` secret; skipped on forks. Tag-push runs build the matrix + attach the draft release as before. Closes the recurring "forgot to `cargo publish`" gap that left 0.4.0 / 0.4.1 GitHub-only.

### Removed (breaking)
- **`webhook_url` removed.** The single-URL POST on Red transitions had been flagged as "too rigid for real ops workflows" in the BACKLOG; replacing it with a proper Slack block-kit integration would have been a whole new feature, while the audit log + `tracing::warn!` already carry the same data with timestamps. The `webhook_url = "…"` config key is now silently ignored (no warning — the parser drops unknown keys); the `:settings` form no longer surfaces the field; the `fire_webhook` curl shell-out and `build_webhook_payload` JSON encoder are gone. Replacement: a `stage=event kind=red_transition env=… application=… health=…` line written to `~/.cache/ebman/audit.log` for every Red transition, plus a structured `tracing::warn!` with env / application / health / region fields. Tail the audit log to drive a Slack / PagerDuty / pager notifier of your own.
- **`:minimap` removed.** The corner mini-map overlay (one coloured cell per env, driven by health) was operationally redundant — every signal it carried was already in the main table. `App.show_minimap`, the `:minimap on|off` command, and the `draw_minimap` renderer (50 lines) are gone. The setting is silently ignored if a saved state.toml has `show_minimap = true`.
- **Custom keybindings (`keys.toml`) removed.** `~/.config/ebman/keys.toml` parsed F1-F12 and uppercase-letter aliases to `:commands`, but the underlying need (discoverable per-key dispatch) is served by `Ctrl-K` palette + per-context help. The `src/keys.rs` module, the `App.custom_keys` field, the `lookup_custom_key` hook in `handle_event`, and the README's keys.toml example + storage-list entry are gone. If a `keys.toml` exists it's silently ignored.

### Added
- **`:envs-by-version LABEL`** — fleet-wide blast-radius lookup for a version label. Fans out across every `~/.aws/{config,credentials}` profile plus every `accounts.NAME` AssumeRole entry; filters by exact `version_label == LABEL` match. Each hit shows source / env / app / health / status. Operational use: bad build in prod, need to know everywhere it's deployed in one call. Reuses the existing `:org-health` / `:find-env` fan-out machinery.
- **`INST` column on the main env table** — shows `healthy/total` instance counts per env (e.g. `3/3`, `0/1`). Populated by a fan-out of `DescribeEnvironmentHealth` calls on every refresh tick (same shape as the existing Worker DLQ check; Terminated / Terminating / Launching envs skipped). Cell colour tiers by ratio: all healthy → green, partial → yellow, zero healthy with instances present → red, empty env → muted, no data yet → muted em-dash. Sits between `●` (health dot) and `TREND` in the default column order; honoured by the existing `:cols hide INST` machinery for operators who don't want it. Pure helpers `summarise_instance_health` (SDK summary → `(healthy, total)`) and `format_instance_counts` (counts → coloured text) with tests for every tier.
- **`:logs-insights [--window WINDOW] QUERY`** — CloudWatch Logs Insights query against the env's discovered log groups. `--window` accepts the same grammar as the DLQ replay prompt: `30m` / `1h` / `6h` / `24h` / `7d`; default is the last 1 hour. Multi-group is supported by Insights natively, so we pass every discovered group — no picker needed. Results land as a column-aligned `TextOverlay` with the per-row scan stats footer (`matched: N / scanned: M`) so the operator can see the cost of broad queries. Long values truncate at 60 chars with a `…` marker; the synthetic `@ptr` field is filtered out. Closes the real-EB-operator gap that `:logs-tail` doesn't (regex on a live stream isn't enough for "p99 latency for /checkout over the last 6h, grouped by path").

### Internal
- **Centralised overlay sizing.** Single `OverlaySize` enum (`Small` / `Picker` / `Text` / `Wide`) with a `centered_overlay(category, frame)` helper replaces 19 independent `centered_rect(W, H)` call sites. Size table lives in one place (`overlay_dims()`), so re-tuning every overlay is a one-line change. Visually the action confirm / picker / palette / form / log-tail / why-red / etc. now read with consistent proportions. Two tests pin the category invariants (size ordering, legal percent range).
- **Mocked-AWS coverage for previously-untested services.** Added request-shape mocked tests for `list_secrets` (Secrets Manager — field mapping + last-changed-desc sort), `list_certificates` (ACM — `Issued`-status filter + domain extraction), `list_org_accounts` (Organizations — Active-first then-by-name sort), and `fetch_env_costs` (Cost Explorer — Monthly granularity + UnblendedCost metric + tag-key prefix split). Pins the load-bearing field mappings against a future SDK rename. Added the `test-util` feature flag to `aws-sdk-acm` / `aws-sdk-organizations` / `aws-sdk-costexplorer` / `aws-sdk-secretsmanager` so the `mock_client!` macro can build against them.

### Fixed
- **`DescribeApplicationVersions` now paginates.** Orgs with hundreds of historical versions per app saw truncated `:versions` lists and broken `:rollback` against labels that fell past the first page. `list_application_versions` now loops on `next_token` matching the existing pattern. Mocked-AWS test `list_application_versions_pages_through_next_token` covers the two-page case.
- **Theme-correctness sweep — ~10 hardcoded `Color::Black` / `Color::White` foregrounds in `ui.rs` replaced with `theme.contrast_text(bg)`.** Filter chip, scope pill, group banner, Worker/Web tier pills, Ready / Updating / Terminating status pills, AUTO badge, and active-tab labels were rendering unreadable text on light + high-contrast themes (the corresponding `theme.title_alt` / `theme.title` / `theme.border_active` are dark colours in those themes). Pure rendering fix.

### Internal
- **`return Err(e).wrap_err_with(...)?` cleanup** in the multipart abort path — the `?` already short-circuits the function, so the explicit `return` was dead.
- **Existing deploy-from-path test migrates to a tempfile** so the same chain-of-stages assertions apply to the new streaming API.

### Test foundation
- 426 tests. New: `should_multipart_crosses_threshold`, `plan_part_lengths_exact_multiple` / `_partial_last_part` / `_zero_and_under_one_part`, `upload_bundle_uses_multipart_when_size_meets_threshold`, `upload_bundle_aborts_multipart_on_upload_part_failure`, `list_application_versions_pages_through_next_token`. Removed: `webhook_payload_escapes_quotes_and_backslashes` / `_handles_missing_account` (feature gone); 4 `keys.rs` parse tests (module gone).

## [0.6.0] — Interactive triage and form-driven config

User-facing: an interactive `:why` overlay (cursor + drill into every
section), three new modal forms over the long-tail config namespaces
(`:rds-attach` / `:listener-edit` / `:scaling-triggers`), a safe-ify
`:rds-detach`, time-windowed DLQ replay, a per-env runbook hint in
`:why`, and a STATUS pill that tells the truth about an env's health.
Internal: the form-submit path now safely round-trips pre-filled edit
forms so a blank field doesn't clobber an existing setting.

### Added
- **`:why` is interactive.** Cursor + drill across every section: ↑↓ / j k navigate the events / alarms / instances / deploys / queues / DLQ-peek rows; `Enter` drills in. Events, alarms, instances, and deploys pop open `Overlay::Describe` with formatted detail (full event text, alarm reason, instance health + causes, version description); queue / DLQ rows jump straight to the DLQ viewer (examine / `r` resend / `R` replay / `x` delete / `p` purge). `d` remains a shortcut for the DLQ drill. The overlay title now matches health — `why is X red?` for Red/Severe, `why is X amber?` for Yellow/Warning/Degraded, `X — recent activity` otherwise.
- **`R` in the DLQ viewer: time-windowed replay.** A spec prompt accepts `all`, a count (`20`), or a window (`30m` / `1h` / `24h` / `7d`); `spawn_dlq_replay_batch` sends each selected message to the main queue then deletes it from the DLQ, oldest-first, counting partial failures and refetching on completion. Scope-honest: "all" means all currently-peeked messages — SQS has no cheap full-queue enumeration, so a deep DLQ replays a page at a time.
- **`:rds-attach`** — modal form over `aws:rds:dbinstance` (engine / instance class / storage / master user+password / deletion policy / Multi-AZ). Pre-fills if a DB is already attached, so it doubles as an edit form: a field left blank is dropped from the update (see `Form::to_option_settings`), so editing the instance class without retyping the password is safe.
- **`:rds-detach ENV`** — typed-name confirm; sets `DBDeletionPolicy = Snapshot` so the database survives env termination (EB takes a final snapshot then). Honest about what it isn't: EB has no decoupling operation, and the command's help + toast say so.
- **`:listener-edit PORT`** — modal cert-rotation form for an ALB listener. A single MultiSelect loads live ACM certificates (new `aws-sdk-acm` dependency + `acm:ListCertificates`), pre-selected with the listener's current `SSLCertificateArns`; submit writes the new set through the option-settings path.
- **`:scaling-triggers`** — 9-field modal form over `aws:autoscaling:trigger`: metric / statistic / unit / period / breach duration / lower+upper thresholds / scale increments. Pre-fills with the env's current trigger; blank fields are kept as-is so the operator can tune one knob.
- **Per-env runbook hint.** `config.toml` `runbooks.ENV = "https://…"` lines parse into a map round-tripped through `Form::to_option_settings`; the `:why` overlay shows a bold `runbook <url>` line at the very top so the responder sees it first.
- **Stale-platform surfacing.** Envs running a superseded solution stack are flagged amber with an `↑` glyph in the `PLATFORM` column (and on the Detail Health tab). Driven by a one-shot `ListAvailableSolutionStacks` lookup; the comparison is precomputed in `rebuild_view` so the render path stays O(1) per row.

### Changed
- **`STATUS` pill colour-tiers by alert level.** `Ready` is EB's *operational* state ("no lifecycle op in flight"), not a health verdict, so the bright green pill on a Red-tinted row read as "everything fine" when it wasn't. New pure `status_alert(health, dlq)` returns `Red` (health Red/Severe), `Yellow` (health Yellow/Warning/Degraded or worker DLQ > 0), or `None`; `Ready` now renders in the health colour for the alerting tiers. `Updating` / `Terminating` are unchanged — they already carry their own strong signal.

### Internal
- **`Form::to_option_settings` drops empty text fields.** Previously only empty `allow_empty` integers were skipped; a blank text field would send an empty value to EB. Critical for pre-filled edit forms — EB redacts secrets like `DBPassword`, so they pre-fill blank and would be clobbered without this. A genuinely-required field left blank is still caught: EB rejects with a clear "option required". Fixes a real footgun in the `:rds-attach` edit path.
- Drill-in Describe text no longer duplicates the close hint — `draw_describe`'s title already says it.

### Test foundation
- 425 tests. New coverage: DLQ replay parsing + index selection (+5), `runbooks.ENV` config parse + serialize round-trip (+2), the empty-text form skip (+1), `why_overlay_title` health framing (+1), `status_alert` tiering (+1).

## [0.5.0] — Rollback, config drift, and a structural cleanup

The user-facing additions are config-drift and rollback tooling
(`:rollback`, `:config-diff`, `:changes`) plus a stale-platform nag and
an animated splash. Under the hood, a large decomposition of `app.rs` —
the generation guard, the message-handling layer, the spawn helpers, and
the `App` struct itself.

### Added
- **`:rollback`** — redeploys the environment's previously-deployed version label. Scans the env's recent events for the prior label, then opens the standard deploy-confirm modal so the operator sees + confirms the target and the 5-second undo window applies.
- **`:config-diff ENV`** — compares the selected environment's operator-set option settings against `ENV`'s, listing every namespace/key whose value differs (the two configs are fetched in parallel; `unset` is normalised so absent-vs-empty doesn't read as a diff).
- **`:changes`** — a newest-first deploy + configuration-change timeline for the selected env, drawn from `DescribeEvents` with routine health/scaling noise filtered out.
- **Config-tab key rename** — `r` on the Config tab edits a tag / env-var *key* in place; commit dispatches set-new + remove-old in one `UpdateOptionSettings` / `UpdateTags` call, carrying the value across.
- **Stale-platform surfacing** — environments running a superseded solution stack are flagged amber with an `↑` glyph in the `PLATFORM` column (and on the Detail Health tab), driven by a `ListAvailableSolutionStacks` lookup. The AWS console nags about this; ebman was previously silent.
- **Animated splash screen** — an 8-bit pixel-art scene (an angry giant chomping a beanstalk, four-frame animation) replaces the plain boot banner, and also appears on the About screen. The layout degrades gracefully on small terminals.

### Changed
- **Detail footer key strip** — restructured lazygit-style: keys render bold/bright against muted labels with a thin `·` separator, and the global keys (`tab` / `?` / `esc`) are appended consistently on every tab instead of being listed ad-hoc per tab.

### Internal
- **`app.rs` decomposition.** The stale-result generation guard is centralised — `AppMsg::generation()` is checked once in `handle_msg` instead of 39 hand-copied `if gen != self.generation` blocks. The ~1,140-line `handle_msg` is split into a thin router plus one `handle_*` method per variant in a new `app/msg.rs`. A generic `spawn_aws` helper absorbs the clone / spawn / map-err / send boilerplate of 23 single-call spawn helpers. 16 `App` fields are grouped into three sub-structs (`CompletionState`, `HelpState`, `EventPanel`).
- Stale-platform staleness is precomputed in `rebuild_view` (cached `env → newer version`) rather than re-parsed per row per frame.

### Test foundation
- 415 tests. New coverage: solution-stack family/version parsing + the stale comparison, the Detail key-strip builder, `AppMsg::generation()`, the `:rollback` previous-version scan, and the `:config-diff` namespace comparison.

## [0.4.1] — Config-editor polish

Two fixes from a post-0.4.0 code review of the Config-tab editor.

### Fixed
- **Config cursor no longer strands past the end of the list.** Deleting the last tag / env-var row left `config_cursor` pointing past the (now shorter) list, so the `▶` marker vanished until the next `j`/`k`. `DetailState::clamp_config_cursor` is now called when a tags / env-vars refetch lands, pulling the cursor back into range.
- **`:secret` now audit-logs completion.** It logged only `stage=dispatched`; the spawned fetch task now also writes a `stage=completed action=GetSecretValue … ok|err` line, matching the dispatched/completed pairing of the write paths.

### Also
- The Config-tab add-a-row editor scroll-follows correctly — on a long tag/env-var list the new-row line is brought into view instead of being typed blind below the fold. (Shipped just after 0.4.0; folded in here.)

## [0.4.0] — Console-parity push: discovery, diagnosis, and in-place config editing

A large feature release built on top of 0.3.5. The throughline is
closing the gap with the AWS console: surfacing the configuration
vocabulary operators didn't know to ask for, diagnosing failures
ebman previously just reported, and — the headline — editing an
environment's config without leaving the TUI.

### Added — discovery & diagnosis
- **`:options [NAMESPACE]`** — the full settable-option vocabulary for the env's platform, with current value / default / type / constraints / enum choices, grouped by namespace. Closes the biggest config-discoverability gap vs. the console.
- **`:explain`** — diagnoses the last `AccessDenied` via `iam:SimulatePrincipalPolicy` (`:explain ARN ACTION` for explicit pairs). Surfaces the matched/missing statement and flags SCP / permissions-boundary blockers.
- **`:resources`** — environment resources as an indented ASG → instances → ELB → target-group tree (was a flat dump).
- **`:listeners`** / **`:rds`** — read-only overlays for the env's ALB listener and RDS dbinstance option settings (`DBPassword` always redacted).
- **`:secrets [FILTER]`** / **`:secret NAME`** — region-scoped Secrets Manager browser. `:secrets` lists metadata only (never values); `:secret` is the opt-in value reveal, JSON pretty-printed, redaction-aware, CloudTrail- + audit-logged.
- **`:apps-info`** — app metadata overlay (description / created / updated / template count / env list).
- **`:cost on|off`** — opt-in COST column ($/month per env via Cost Explorer; 24h on-disk cache).
- **`:report-bug`** — scrubbed bug-report overlay (no outbound HTTP; PII redacted; copy-to-clipboard or pre-filled GitHub issue).

### Added — config editing
- **`:env-edit`** — bulk env-var editor: opens the current vars in `$EDITOR` as `KEY=VALUE`, diffs on save, dispatches the delta.
- **Editable Config tab** — `j`/`k`/arrows move a cursor over the tags + env-var rows; `enter` edits a value in place (full text-field caret: Left/Right/Home/End, Backspace/Delete); `n` adds a new row (`KEY=VALUE`); `x` deletes the selected row (with `y` confirm). All changes dispatch through the existing `UpdateOptionSettings` / `UpdateTags` paths — audit log, in-flight pill, and auto-refetch included. The body scroll-follows the cursor.

### Added — events & ergonomics
- **`:event-time` / `T`** — event timestamps switchable between UTC (default), local, and relative age; persists.
- **Events-tab filters** — `L` cycles a minimum-severity floor (`all → info+ → warn+ → error`); `w` cycles a time window (`all → 1h → 6h → 24h → 7d`). Events-tab scrolling is now clamped so `j`/`k` can't run off the bottom.
- **`:` Tab autocompletion** — Tab / Shift-Tab cycle command-registry matches in the command bar.
- **"Did you mean?"** — Levenshtein suggestion on an unknown command.
- **First-run nudge** — a one-time footer hint (`?` / `:` / `Ctrl-K`) when no `state.toml` exists yet.
- **Apps scope** — `space` multi-select, `*` pin (pinned apps sort to the top, persisted).

### Changed
- The 5-second undo window now also covers the batch operations (`:batch-rebuild` / `:batch-deploy` / `:batch-tag` / …), not just single-env confirms.

### Test foundation
- 309 → 392 tests. New coverage spans the option-vocabulary merge, IAM-simulation rendering, the env-var diff, secret scrubbing + JSON pretty-printer, event filters, and the Config-tab editor (cursor, caret, `KEY=VALUE` parse, scroll-follow).

## [0.3.5] — Undo: 5-second cancel window after action dispatch

Safety feature called out by the v0.3.0 UX review. After authorising
an action (Y on Y/N confirm, or typing the env name on a typed-name
confirm), the AWS call no longer fires immediately — ebman holds the
dispatch for 5 seconds in a cancel window. Pressing `U` in Normal
mode aborts before the deadline. After the deadline, the SDK call
goes out as before.

### Added
- **`U` keybind in Normal mode** — aborts the pending dispatch within the cancel window. Capital U so it can't be hit accidentally (lowercase `u` is unbound).
- **Pending-dispatch pill** in the header chain — red bg, format `Rebuild env Ns — U undo`. Re-renders every 100ms via the existing `anim` ticker so the countdown is smooth.
- **`PendingDispatch` struct + `pending_dispatch: Option<PendingDispatch>` field** on `App`. Holds the captured `ConfirmModal` + deadline `Instant` + cached action / env labels for the toast.
- **Audit-log line for undone actions** — `stage=undone action=… target=…`. So an operator who aborted mid-incident can find the breadcrumb later.

### Changed
- **Y / TypeName confirm path no longer calls `spawn_action` directly** — routes through `queue_action_dispatch` which closes the action flow and queues the modal. `tick_pending_dispatch` (called from the main loop) fires `spawn_action` when the deadline passes.
- **`anim` ticker gate** extended to wake when `pending_dispatch.is_some()` so the per-frame countdown stays accurate even with the operator idle.
- **Only one pending dispatch at a time**. A second Y-confirm while one is mid-dispatch errors out with "press U to undo or wait".

### Removed
- **`ActionFlow::Running` variant** + its render code. Used to show a "dispatching…" modal between Y-confirm and the SDK call landing. The pending-dispatch pill subsumes the signal; no operator-facing change but ~30 lines of UI deleted.

### Test foundation
- 5 new tests (`queue_action_dispatch_holds_action_for_cancel_window`, `cancel_pending_dispatch_clears_field_and_emits_status`, `second_queue_attempt_errors_while_first_pending`, `tick_pending_dispatch_fires_after_deadline`, `capital_u_cancels_pending_dispatch_in_normal_mode`). 304 → 309 total.

## [0.3.4] — Terminology sweep: env vs environment

Pure-text sweep — no behaviour changes. The v0.3.0 UX review flagged
30+ user-facing strings mixing `env` and `environment` inconsistently
(pills + scope tab + `:env` command all use `env`; error messages,
confirm-modal copy, and the action menu used `environment`). This
commit picks `env` as canonical and sweeps every user-facing string.

### Changed
- **Error / status messages** — `"no environment selected"` → `"no env selected"` (32 sites), plus `"no environments in this account / region"` → `"no envs in this account / region"`, `"no environments match the active view"` → `"no envs match the active view"`, etc.
- **Confirm modal copy** — `"Rebuild environment 'X'?"` → `"Rebuild env 'X'?"`; same for `"TERMINATE environment 'X'..."`, `"Restart app server on environment 'X'?"`, `"Deploy version 'Y' to environment 'X'?"`.
- **Action menu labels** (`Action::label()`) — `"Rebuild environment"` → `"Rebuild env"`, `"Terminate environment"` → `"Terminate env"`, `"Clone environment"` → `"Clone env"`.
- **Detail-view header** — `"environment: {name}"` → `"env: {name}"`.
- **Empty-state hints** — `"no DLQ for this environment"` → `"no DLQ for this env"`, `"no CloudWatch alarms reference this environment"` → `"no CloudWatch alarms reference this env"`, etc.

### Kept as-is
- **AWS namespace strings** (`aws:elasticbeanstalk:environment`, `aws:elasticbeanstalk:application:environment`) — these are EB API identifiers, not display copy.
- **AWS console URL paths** (`...environment/dashboard?environmentName=...`).
- **AWS CLI command examples** (`aws elasticbeanstalk describe-environments --environment-names ...`) — the CLI itself expects that spelling.
- **AWS SDK type names / function names** (`Environment`, `list_environments`, `environmentnotfound` classifier token).
- **AWS event-message test fixtures** (`"Updating environment to use version label 'build-142'."`, `"Adding instance 'i-abc123' to environment."`) — these are literal AWS API outputs ebman parses, must stay verbatim.

No new tests; the existing 304 still pass.

## [0.3.3] — Apps scope as a real surface

Builds out the previously-half-finished Apps scope that the v0.3.0 UX
review flagged as undersold. `Tab` into Apps view now has its own
operational rollup, its own action menu, and its own browser-open
keybinding — the scope is a real mental model now, not a vestigial
table.

### Added
- **Apps table rollup columns** — ENVS / RED / UPDATING replace the previous CREATED column. Counts walk the live env list every refresh; RED merges EB-reported Red health with worker-DLQ-depth alerts so an env where the DLQ is filling up but EB still calls it healthy counts as alerting. Red / Updating cells render bold in the corresponding severity colour when non-zero.
- **Apps-scope `a` opens a per-app action menu**. Five items (`Drill into envs` / `Rebuild all N envs` / `Restart all N envs` / `Deploy version label to all N envs` / `Open application in AWS console`); j/k navigates; Enter dispatches; esc closes. Batch actions seed `multi_selected` with the app's envs and route through the existing `cmd_batch_*` helpers so audit log + pending pill + toasts all work the same way the env-scope batch ops do.
- **Apps-scope `b`** — opens the EB applications-page console URL in the browser. Mirrors envs-scope `b` but for the application overview, not a specific env.
- **Help screen "Apps-scope keys" section** — documents `enter` / `a` / `b` / `j-k-g-G` so the keys aren't discovered by accident.
- **`app_rollup(envs, app_name, dlq_depths)`** pure helper — testable rollup of env count / red count / updating count / worker-DLQ alerts. Three new tests covering happy path, worker-DLQ-only alerting, and the empty / unknown-app case.

### Changed
- **Apps table CREATED column dropped** to make room for ENVS / RED / UPDATING. `Application::date_created` field kept (still populated by the SDK conversion) but marked `#[allow(dead_code)]` — re-surface in a future `:apps-info` overlay if an operator asks.

### Test foundation
- 3 new tests (`app_rollup_*`). 301 → 304 total.

## [0.3.2] — Command registry

Internal-only refactor; no user-visible behaviour changes. Pulls the
`:command` metadata into a single `src/commands.rs` registry so the
palette (`Ctrl-K`), the global help screen (`?`), and the plugin-collision
detector all read from the same list. Adding a new command now means
one entry in `commands.rs` plus the dispatch arm — the help and palette
update automatically.

### Changed
- **New `src/commands.rs` module** with `pub const COMMANDS: &[CommandSpec]` carrying every built-in `:command`'s name, aliases, one-line help, category, and palette behaviour (`ZeroArg` vs `Prefill`).
- **`build_palette_items`** (palette source) iterates `COMMANDS` instead of the two hand-maintained `zero_arg_cmds` / `prefill_cmds` lists. ~150 lines deleted from `app.rs`.
- **`draw_help`** (global `?` screen) iterates `COMMANDS` grouped by `Category::ORDER` instead of the 100+ hand-written `help_line(...)` calls. ~100 lines deleted from `ui.rs`.
- **`app::BUILTIN_COMMANDS`** const replaced with `app::builtin_commands()` fn that flattens `COMMANDS` (names + aliases). Same callers, same data, single source.

### Test foundation
- **`commands::tests::registry_covers_every_dispatch_arm`** — parses `app.rs::execute_command` at test time and asserts every `"name" =>` arm appears in `COMMANDS` (as name or alias). Fails fast if someone adds a dispatch arm without a registry entry.
- **`commands::tests::every_registry_name_has_a_dispatch_arm`** — reverse direction. Fails if a registry entry has no real dispatch.
- **`commands::tests::every_name_is_unique`** — no duplicate name/alias collisions across the registry.
- **`commands::tests::every_command_has_nonempty_help`** — every entry has a one-line description.

Five new tests, 296 → 301 total. The agent's "three sources of truth for what `?` should say" pattern of concern from the v0.3.0 UX review — keybindings in `app.rs`, dispatch in `cmd_*.rs`, help in `ui.rs` — is now a single source of truth backed by CI.

## [0.3.1] — UX punch list

Twelve UX fixes + supporting plumbing surfaced by a critical post-0.3.0
review. No new features; everything addresses rough edges that operators
actually hit.

### Added
- **Multi-select active pill** in the header chain — persistent `▶ N selected` while `multi_selected` is non-empty. Replaces the one-tick status-message hint that disappeared on the next refresh.
- **`Action::Capacity` in the `a` action menu** — `Capacity (min/max/instance/cooldown)` entry that opens the modal form. Previously command-bar-only (`:capacity`).
- **Detail-Health tab now renders alarms + recent deploys** to match `:why` — the default Detail-view landing tab was missing two of the four sections the `:why` overlay showed. Triage surfaces no longer disagree.

### Changed
- **`Esc` clears multi-select in Normal mode** — the status message after `space`-selecting has always said "esc = clear", but Normal mode had no Esc handler. Silent footgun for operators who multi-selected and walked away. Now actually clears.
- **`:swap TARGET` routes through `open_parameterised_action`** — was building `ActionFlow::Confirm` directly with `loading_dryrun: false`, skipping the impact-preview + last-3-events preflight that `a → Swap` runs.
- **`Action::wants_preflight()`** in `mode_action.rs` is now the single source of truth for the "show preflight" decision. Replaces three duplicated allow-lists (`open_parameterised_action`, `advance_action_flow::Terminate`, `advance_action_flow::Rebuild`).
- **Pill foreground colours go through `Theme::contrast_text(bg)`** — WCAG-luminance black/white picker. The chain hardcoded `Color::Black` (with one `Color::White` outlier for alerts) which broke light + high-contrast themes. Now readable on every theme.
- **Pill chain elides under width pressure** — `prune_pills_to_width` drops trailing low-priority pills and marks the survivor with `+N` so elision isn't silent. Pill order: alerts > pending > multi-select > read-only > update > SSO > frozen > redact > grouped > view-mode.
- **ASCII glyph fallbacks** for `⚠` / `💡` / `▎` / `⏳` / `▶` (twelve sites across form errors, footer hints, toast stripe, traffic warnings, DLQ confirm, tag policy, header pills). `icons = "ascii"` no longer renders box-tofu.
- **`FROZEN` pill turns yellow + reads `FROZEN (stale)` after 5 min staleness** — frozen auto-refresh during an incident is operationally important to not forget.
- **Global help (`?`) gained ~40 commands across 7 new sections** (Multi-account, Lifecycle actions, Env config, Versions/configs/alarms/platforms, Bulk ops, Setup/discovery, Detail-tab keys). Was stale by half the v0.3.0 surface — the footer was advertising `:help` but help didn't know about `:why`, `:capacity`, `:account`, `:accounts`, `:find-env`, `:org-health`, `:settings`, `:about`, `:update`, `:metric`, `:notify`, `:managed-window`, `:logs-stream`, `:set-option`, `:tag`, `:env`, etc.
- **Context-aware footer hint** at `app.alerts > 0` points at `:why` (v0.3.0 triage tool) instead of the stale `:alarms` / `:org-health`.
- **`flatten_err_to_string` classifies AccessDenied / NotFound / Conflict / ExpiredToken** SDK errors with clean prefixes. Was throttling-only; operators bouncing profiles hit AccessDenied constantly — clean prefix instead of a buried SDK Debug chain.

### Fixed
- **Empty-state hint at "no envs match the active view"** referenced a nonexistent `views` keybind; corrected to `:views` command.
- **`tracing::info!` on `persist_state` downgraded to `debug!`** — fires every state-changing keystroke; INFO-level telemetry on each one was too noisy in `~/.cache/ebman/ebman.log`.

### Test foundation
- 14 new tests covering: `prune_pills_to_width` (3), the ASCII glyph helpers (3), `Theme::contrast_text` luminance picker (3), `flatten_err_to_string` error-code classifiers (5). 282 → 296 total.

## [0.3.0] — Red-env triage, multi-account, bulk ops, default Health tab

### Added
- **Red-env diagnostic overlay** — `:why` (or `!` on any env row) opens a four-section overlay aggregating recent events, alarms, instance health, and recent deploys for the selected env. Worker envs also get a main + DLQ peek so an env that's Red because the DLQ is filling up surfaces the queue depth + most-recent message metadata without bouncing through the Queue tab.
- **Health tab as default Detail landing** — `Enter` on an env now opens to a Health rollup tab summarising the same data as `:why`, with `j`/`k` to walk items and `Enter` to drill into the source tab (Events / Instances / Queue). Existing tabs (Events / Instances / Metrics / Queue / Logs / Config) all still reachable via `Tab` / `Shift-Tab`.
- **Updating-state classification** — `Updating` envs are now labelled with the kind of update in flight (deploy / config / scale) so an in-flight deploy is visually distinct from a routine option-settings push. Alert-aware Ready pill: an env with active CW alarms no longer renders as a plain green "Ready".
- **Worker DLQ feeds Red alerts** — Worker envs go Red when their DLQ depth > 0 even if EB itself reports the env healthy.
- **AssumeRole account switcher** — `accounts.NAME.role_arn` entries in `config.toml` define cross-account targets; `:account NAME` switches via `sts:AssumeRole` from a base profile. Fresh `SdkConfig` carries only the assumed-role identity so source-profile creds never leak into request signing. `:account NAME` falls back to `:profile NAME` aliasing when the name has no `accounts.` entry.
- **AWS Organizations discovery** — `:accounts` overlay calls `organizations:ListAccounts` against the active profile and lists child accounts; rows with a matching `accounts.NAME` entry get a `:account NAME` switch hint.
- **Multi-account `:org-health`** — fans across configured AWS profiles **and** AssumeRole accounts in parallel; aggregated env / red counts per identity.
- **Cross-account `:find-env`** — substring scan across every profile in `~/.aws/{config,credentials}` plus every configured AssumeRole account; hits in AssumeRole accounts are annotated.
- **Bulk write commands** — `space` multi-select now drives more than `:batch-rebuild` / `:batch-restart`: added `:batch-deploy LABEL`, `:batch-tag KEY VALUE`, `:batch-untag KEY`, `:batch-set-option NAMESPACE OPTION VALUE`. Each fans out in parallel with per-env audit + pending pill rows.
- **Deploy preview** — `:deploy LABEL --preview` opens a side-by-side overlay of the currently-deployed version vs the candidate (label, description, S3 source, timestamp), with a rollback hint and traffic warning when the env is mid-deploy or recently changed.
- **`:capacity` form** — one modal that edits Min / Max / Instance type / Cooldown in a single shot, pre-filled from `DescribeConfigurationSettings`.
- **Per-profile theme override** — `profile_themes = "prod:high-contrast,staging:dark"` in `config.toml` pins a theme per AWS profile so a glance at the screen says "you're in prod" without reading the breadcrumb.
- **`:about` / `:credits` overlay** — version, license, attributions.
- **`:update`** — surfaces (and yanks) the right upgrade command for the install channel that's live (Homebrew cellar / cargo-bin / tarball).
- **Apps scope** — `Tab` / `Shift-Tab` cycle the main table between Envs and Apps view; Apps view shows per-application rollup (env count, red count, latest version, latest activity).
- **Relative refresh time in header** — header age says "12s ago" instead of an absolute timestamp.
- **Age-column tinting** — AGE cell colour-graded by bucket so stale envs (>7d) stand out.

### Changed
- **`execute_command` refactor** — the previously-monolithic dispatch match in `src/app.rs` is now split across ten category sub-modules (`src/app/cmd_*.rs`) totalling 2,160 lines; `app.rs` shrank by ~1,800 lines. Dispatch site is pure one-liner routing. No operator-facing behaviour changed.
- **AWS error context preserved across the chain** — every `map_err(|e| eyre!(...))` site was migrated to `wrap_err(...)` so the SDK's `ProvideErrorMetadata` chain (`ThrottlingException` codes, etc.) reaches `is_throttling_error` and the SSO-login hint correctly. Throttling-detection test added.
- **`tracing::info!` → `tracing::debug!`** on `persist_state` — state writes happen on every meaningful interaction; INFO-level telemetry on each one was too noisy in `~/.cache/ebman/ebman.log`. Bump `RUST_LOG=debug` to recover.
- **Splash screen** — Powerline mode gets a cloud icon + tagline; version chip rendered as a Nerd-Font tab pill; the N glyph in the logo gets proper diagonal wedges.
- **Header pill chain** — refresh / account / region / profile pills resized + colour-graded against the active theme.
- **Lazy `app-versions` fetch** — `:versions` and the deploy-version dropdown only call `DescribeApplicationVersions` when the operator asks; startup no longer pays for it.
- **Logs tab `:logs-tail`** — when the env has multiple log groups and `:logs-tail` is called without an explicit group, a picker opens instead of silently auto-selecting.

### Test foundation
- **UI integration test harness** — `App::for_tests(aws, cfg)` + `AwsClient::stub()` give synchronous, no-network, no-disk construction of the full `App` state so UI behaviour can be exercised at the keystroke level. 282 tests pass against the harness + mocked AWS layer.
- **CW metric batching test** — covers the `GetMetricData` request shape + multi-series response demuxing.
- **Mocked-AWS error-path coverage** — every spawn_* helper now has at least one error-path test asserting the error label that reaches `AppMsg::*Result` callers.



### Added
- **`:settings` modal form** to edit `~/.config/ebman/config.toml` interactively. Pre-fills from the live config; submit writes the file back and live-applies what it can (theme, icons, refresh interval). Fields: theme, icons, refresh interval, redact-by-default, group-by-app-by-default, notification bell, required tags, extra regions, webhook URL.
- **`icons = "auto"` config value** that probes the terminal at startup with a one-cell Powerline triangle (`U+E0B0`) and picks `powerline` if the font renders it in a single cell, `unicode` otherwise. The probe runs before the alt-screen is entered, so the glyph never reaches user scrollback.
- **`:subnets` / `:elb-subnets` / `:security-groups` MultiSelect pickers** — `FieldKind::MultiSelect` in the modal-form abstraction. Pre-fills with the env's current selection, lists available subnets / SGs from the env's VPC, submits via the shared option-settings update path.
- **Action-menu glyphs** — each entry in `:a` leads with an icon-style-aware glyph (Nerd Font / unicode / single-letter ascii).
- **Group-banner sub-totals** — `xi · 3 envs · 2 web · 1 worker · 1 red` summary in the APPLICATION column when grouped.
- **Newly-added env marker** — transient `+` glyph on the NAME cell for envs that first appeared on the current refresh.
- **Health-transition pulse** — rightmost sparkline cell pulses BOLD + SLOW_BLINK on a Red transition.
- **Pending pill inline summary** — `⏳ rebuild ×2, deploy` instead of `⏳ 3`.
- **Context-aware footer hints** — `💡` suggests `:alarms` / `:pending` / `aws sso login` etc. when the status slot is empty.
- **Form-field validation marker** — invalid fields show a trailing `✗` next to the value.
- **Confirm-modal env highlight** — destructive confirms render the env name in a red chip.

### Changed
- **Powerline lead-in arrow** now uses `U+E0B2` (left-pointing) so the pill's coloured base sits flush, mirroring the trailing `U+E0B0`.
- **Theme-correct colours** — every footer / kv() / DLQ overlay / action menu / confirm modal / Detail tab / help screen foreground now resolves through the theme; ~100 hardcoded `Color::Yellow/Cyan/Gray/Red/White` removed.
- **Splash screen** stays for a minimum 3 s.
- **Cursor marker** swaps to `U+E0B0` in Powerline mode.
- **Caret glyph** swaps `_` to `U+258E` (thin vertical block) in unicode + Powerline modes.
- **Toast notifications** gained a severity glyph in title + body and a chunky `▎` accent stripe on the left edge.

### Fixed
- **Region persistence on restart** — `persist_state` now writes the operator's intent (`override_region`) with `context.region` as a fallback, and runs from `main.rs` after `run()` regardless of Ok / Err so a cargo-watch SIGTERM-driven shutdown can't drop the latest state.
- **Loading-indicator flicker** — once the `loading…` indicator becomes visible, it stays for at least 500 ms. The rendering slot is fixed-width so line 2 no longer jumps horizontally on transitions.

### Test foundation
- **`aws-smithy-mocks`** wired into the test build. `AwsClient::for_tests` constructor; 9 mocked-AWS tests covering the worker-queue auto-create regression, peek_messages loop + dedupe, EC2 subnet / SG listing, VPC-context pre-fill, and the `update_env_option_settings` write path (request shape, empty-input guard, error propagation).

## [0.1.1] — post-release fixes

### Fixed
- **Wedged terminal after cargo-watch restart (or any `kill <pid>`)**. ebman now traps SIGINT / SIGTERM / SIGHUP and runs the normal cleanup path (`leave_tui`) before exiting, instead of being killed abruptly by the default OS handler with raw mode + alt-screen still set. Previously the parent shell ended up with broken `\r\n` translation and only `pkill` from another terminal could unstick it.
- **Action menu and Y/N confirm modal now accept `q` to cancel**, not just `Esc`. Brings them in line with every other overlay; `TypeName` confirms (Terminate) and the SwapTarget filter intentionally stay `Esc`-only since `q` can appear in user-typed input.

### Changed
- **Instances tab cursor row gets a full-row background highlight**, matching the main env table instead of only marking the row with `▶` + an ID colour change.
- **Detail mode now has per-tab footer key strips.** Each tab advertises its real keys (Instances: `s ssm shell · i info · y yank · x terminate · b … in browser`; Metrics: `[ / ] range`; Logs: `^R snapshot · s live-stream`; etc.) instead of the generic one-size-fits-all line.
- **Enter on an instance opens a non-intrusive info overlay** (id / type / AZ / health / causes / launched + uptime). The previous behaviour — launching the EC2 console in a browser — moved to `b`. `i` is also wired as an Enter alias for symmetry with other modes.

## [0.1.0] — first public release

Initial public release. Headline surface:

### Listing & inspection
- Live environment table with sort / filter / group-by-app, health sparkline (auto-labelled trend window), severity tints, mouse support.
- Per-env drill-down: Events (regex search), Instances (with health causes + embedded SSM shell), Metrics (CloudWatch with custom-metric overlay), Queue (Worker tier; main + DLQ), Logs (snapshot or live CW Logs tail), Config (tags, env vars, cost estimate).
- DLQ viewer with peek / resend / strict-typed purge / bulk delete.
- Side-by-side env diff (`:diff`).
- CloudWatch alarms list (`:alarms`).
- Application versions list + delete (`:versions`, `:delete-version`).
- Saved-configurations interactive overlay (`:saved-configs`) with apply / inspect / delete / create-from-env.
- Custom platforms list + delete.
- Cross-account search (`:find-env`) and org-wide health (`:org-health`).

### Write surface
- Action menu: Rebuild / Restart / Swap CNAMEs / Terminate / Deploy / Upgrade platform / Clone / Scale / Abort.
- Deploy from local zip or `s3://` source (`:deploy --from PATH | s3://bucket/key`).
- Env-var editor (`:env list|set|unset`).
- Tag editor (`:tag` / `:untag`).
- CloudWatch alarms create / delete (`:alarm-create`, `:alarm-delete`).
- Per-option commands: `:notify`, `:managed-window`, `:logs-stream`, `:instance-type`, `:keypair`, `:service-role`, `:instance-profile`, `:public-ip`, `:elb-scheme`, `:deployment-policy`, `:rolling-update`, `:health-check-url`.
- Generic option-settings escape hatch: `:set-option NAMESPACE OPTION VALUE` / `:unset-option`.

### Safety
- `--read-only` CLI flag + `:readonly on|off`.
- Strict-typed confirms for Terminate and DLQ purge.
- Pre-flight dry-run + last-3-events preview in confirm modals.
- Traffic warnings for active-deploy / recent-change / currently-Red envs.
- Audit log (`~/.cache/ebman/audit.log`) with rotation.
- Crash reports (`~/.cache/ebman/crash-*.log`) with 30-day TTL.

### Power-user
- Fuzzy command palette (`Ctrl-K`).
- Named filters, saved views, custom keybindings (`keys.toml`), plugin commands (`commands.toml`).
- Local env aliases (`:alias NAME LABEL`).
- Saved configurations as a structured overlay.
- Multi-select + batch actions (`:batch-rebuild`, `:batch-restart`).
- TSV / JSON / Markdown export of the filtered view.

### Multi-account / multi-region
- `:region all` fans across configured regions in parallel.
- Cross-profile env search (`:find-env`) and org health (`:org-health`).

### Headless / scriptable
- `--control-socket PATH` exposes a Unix-socket interface (key / cmd / screen / state).
- `ebman ctl <op>` one-shot client.
- Non-interactive CLI: `ebman envs [--json]`, `ebman action rebuild --env NAME`.

### Distribution
- GitHub Actions CI (Linux + macOS, fmt / clippy / MSRV gate).
- Release workflow attaches binaries for `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`, `x86_64-apple-darwin` to draft GH releases on `v*` tags.
- Published to crates.io as `ebman`.
- Homebrew tap at `tombaldwin/homebrew-tap`.

[Unreleased]: https://github.com/tombaldwin/ebman/compare/v0.50.1...HEAD
[0.50.1]: https://github.com/tombaldwin/ebman/compare/v0.50.0...v0.50.1
[0.50.0]: https://github.com/tombaldwin/ebman/compare/v0.49.0...v0.50.0
[0.39.1]: https://github.com/tombaldwin/ebman/compare/v0.39.0...v0.39.1
[0.39.0]: https://github.com/tombaldwin/ebman/compare/v0.38.0...v0.39.0
[0.38.0]: https://github.com/tombaldwin/ebman/compare/v0.37.0...v0.38.0
[0.37.0]: https://github.com/tombaldwin/ebman/compare/v0.36.0...v0.37.0
[0.36.0]: https://github.com/tombaldwin/ebman/compare/v0.35.0...v0.36.0
[0.35.0]: https://github.com/tombaldwin/ebman/compare/v0.34.2...v0.35.0
[0.34.2]: https://github.com/tombaldwin/ebman/compare/v0.34.1...v0.34.2
[0.34.1]: https://github.com/tombaldwin/ebman/compare/v0.34.0...v0.34.1
[0.34.0]: https://github.com/tombaldwin/ebman/compare/v0.33.0...v0.34.0
[0.33.0]: https://github.com/tombaldwin/ebman/compare/v0.32.0...v0.33.0
[0.32.0]: https://github.com/tombaldwin/ebman/compare/v0.31.0...v0.32.0
[0.31.0]: https://github.com/tombaldwin/ebman/compare/v0.30.2...v0.31.0
[0.30.2]: https://github.com/tombaldwin/ebman/compare/v0.30.1...v0.30.2
[0.30.1]: https://github.com/tombaldwin/ebman/compare/v0.30.0...v0.30.1
[0.30.0]: https://github.com/tombaldwin/ebman/compare/v0.29.2...v0.30.0
[0.29.2]: https://github.com/tombaldwin/ebman/compare/v0.29.1...v0.29.2
[0.29.1]: https://github.com/tombaldwin/ebman/compare/v0.29.0...v0.29.1
[0.29.0]: https://github.com/tombaldwin/ebman/compare/v0.28.0...v0.29.0
[0.28.0]: https://github.com/tombaldwin/ebman/compare/v0.27.0...v0.28.0
[0.27.0]: https://github.com/tombaldwin/ebman/compare/v0.26.1...v0.27.0
[0.26.1]: https://github.com/tombaldwin/ebman/compare/v0.26.0...v0.26.1
[0.26.0]: https://github.com/tombaldwin/ebman/compare/v0.25.0...v0.26.0
[0.25.0]: https://github.com/tombaldwin/ebman/compare/v0.24.0...v0.25.0
[0.24.0]: https://github.com/tombaldwin/ebman/compare/v0.23.0...v0.24.0
[0.23.0]: https://github.com/tombaldwin/ebman/compare/v0.22.0...v0.23.0
[0.22.0]: https://github.com/tombaldwin/ebman/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/tombaldwin/ebman/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/tombaldwin/ebman/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/tombaldwin/ebman/compare/v0.18.0...v0.19.0
[0.18.0]: https://github.com/tombaldwin/ebman/compare/v0.17.4...v0.18.0
[0.17.4]: https://github.com/tombaldwin/ebman/compare/v0.17.3...v0.17.4
[0.17.3]: https://github.com/tombaldwin/ebman/compare/v0.17.2...v0.17.3
[0.17.2]: https://github.com/tombaldwin/ebman/compare/v0.17.1...v0.17.2
[0.17.1]: https://github.com/tombaldwin/ebman/compare/v0.17.0...v0.17.1
[0.17.0]: https://github.com/tombaldwin/ebman/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/tombaldwin/ebman/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/tombaldwin/ebman/compare/v0.14.1...v0.15.0
[0.14.1]: https://github.com/tombaldwin/ebman/compare/v0.14.0...v0.14.1
[0.14.0]: https://github.com/tombaldwin/ebman/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/tombaldwin/ebman/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/tombaldwin/ebman/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/tombaldwin/ebman/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/tombaldwin/ebman/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/tombaldwin/ebman/compare/v0.8.1...v0.9.0
[0.8.1]: https://github.com/tombaldwin/ebman/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/tombaldwin/ebman/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/tombaldwin/ebman/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/tombaldwin/ebman/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/tombaldwin/ebman/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/tombaldwin/ebman/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/tombaldwin/ebman/compare/v0.3.5...v0.4.0
[0.3.5]: https://github.com/tombaldwin/ebman/compare/v0.3.4...v0.3.5
[0.3.4]: https://github.com/tombaldwin/ebman/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/tombaldwin/ebman/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/tombaldwin/ebman/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/tombaldwin/ebman/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/tombaldwin/ebman/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/tombaldwin/ebman/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/tombaldwin/ebman/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/tombaldwin/ebman/releases/tag/v0.1.0
