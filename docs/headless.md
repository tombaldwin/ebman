# Headless interface

ebman ships two scriptable surfaces: a **control socket** for driving a running TUI, and **non-interactive subcommands** that don't need a running instance.

## `ebman ctl` — drive a running TUI

Launch ebman with `--control-socket PATH` to expose a Unix-socket interface. The `ebman ctl <op>` subcommand is the one-shot client (defaults to `~/.cache/ebman/control.sock`; override with `--socket PATH`).

```bash
ebman ctl state                   # JSON: mode, profile, region, account, envs, selected, ...
ebman ctl screen                  # plain-text dump of the current frame
ebman ctl key Down                # synthesise a keypress
ebman ctl key Ctrl+R              # … or a combo
ebman ctl cmd ':region eu-west-2' # run a : command (leading : optional)
```

Useful for integration tests, screenshot capture, scripted workflows.

### `ctl key` spec vocabulary

Pieces are joined with `+` and are case-insensitive. Modifiers may appear
in any order and combine; the last key name in the spec wins.

| kind | accepted |
|---|---|
| modifiers | `ctrl` / `control` / `^`, `shift`, `alt` / `meta` / `option` |
| arrows | `up`, `down`, `left`, `right` |
| editing | `enter` / `return`, `esc` / `escape`, `tab`, `backtab`, `backspace`, `delete` / `del`, `space` |
| navigation | `home`, `end`, `pageup`, `pagedown` |
| function | `f1` … `f12` |
| character | any single character (case-sensitive: `J` ≠ `j`), or `Char(x)` to be explicit |

`shift+tab` is `backtab` — the two are the same key, and the TUI binds
BackTab to *reverse* field/tab/scope cycling, so they have to agree.

A spec naming no key (`ctrl` alone), an unknown name, or an out-of-range
function key (`f13`) is rejected rather than guessed at.

## Non-interactive subcommands

These don't need a running TUI — they connect to AWS, do their thing, and exit. CI-friendly.

```bash
ebman envs                                                                 # env table; ALARMS is comma-joined for reading (names may contain commas: split --json instead)
ebman envs --json                                                          # print env list as JSON (incl. firing alarms)
ebman envs --regions all                                                   # every region: home + `extra_regions`, or a list (r1,r2); each row names its region (a trailing REGION column in the table), and a region that does not answer fails the run (exit 1) after the rest print
ebman action rebuild --env myenv --yes                                     # dispatch a rebuild
ebman action terminate --env myenv --yes                                   # terminate: --yes is the confirmation here (no typed name; pins and freezes still refuse)
ebman action rollback --env myenv [--to LABEL]                             # redeploy the previous version (from events unless --to); deploy's --wait-for-green / --auto-rollback apply
ebman action abort --env myenv                                             # cancel the update in flight; EB rolls back
ebman action swap --env blue --with green                                  # swap CNAMEs; both envs pass the pins and freezes
ebman action scale --env myenv --min 2 --max 6                             # auto-scaling min / max (0 <= min <= max <= 10000)
ebman action rollout --version LABEL --env NAME --regions r1,r2,r3 --yes   # sequential cross-region deploy
ebman action rollout ... --parallel [--max-concurrency N]                  # fan-out variant; implies --continue-on-fail
ebman action rollout ... --continue-on-fail                                # sequential but attempt every region
ebman action rollout ... --staggered 5m --wait-for-green 10m               # canary: wait Nm between regions
ebman lint   [--env NAME] [--regions r1,r2,r3] [--json]                    # rule-engine diagnostics; exit 3 on issues
ebman lint   --fix (--yes | --dry-run) [--rules ID1,ID2] [--env NAME]      # opt-in auto-remediation (EBL001/004/006/009/019 ship with fixes)
ebman lint   --watch [--interval 60s] [--json] [--severity warn]           # cron-friendly monitoring loop; Ctrl-C to exit
ebman lint   --watch --webhook URL                                          # POST findings to a webhook when the issue set changes
ebman lint   --probe-live                                                   # enable EBL016: live HTTP probe of each env's health-check URL
ebman lint   --baseline FILE                                                # snapshot today's issues for CI grandfathering
ebman lint   --against-baseline FILE [--json]                              # diff vs snapshot; exit 3 only on NEW issues
ebman drift  [--env NAME] [--regions r1,r2,r3] [--tfstate PATH] [--json]   # terraform drift report; exit 3 on drift
ebman drift  --no-redact                                                    # show drifted env-var values verbatim (redacted by default, 0.27+)
ebman audit  [--tail] [--since DUR] [--env NAME] [--action NAME] [--json]  # surface ~/.cache/ebman/audit.log for scripts
ebman audit replay LINE_ID [--yes]                                          # re-dispatch an audited action (timestamp-prefix ID)
ebman explain EBL### [--env NAME] [--json] [--dry-run] [--no-cache]        # LLM-backed explanation of a lint issue (opt-in)
ebman versions --env NAME [--json]                                          # application versions for env's app, newest-first
ebman completions <bash|zsh|fish>                                           # print a shell completion script to stdout (no AWS)
ebman freeze [--incident] [--] [REASON…]                                    # freeze every ebman write until `ebman thaw` (no AWS); `--` before a reason starting with `-`
ebman freeze --status                                                       # what freeze is in force, and any that ended with its session
ebman thaw                                                                  # lift a freeze declared with `ebman freeze`
```

Exit-code convention (CI scripts can branch on these): `0` clean, `1` AWS-layer error, `2` usage error, `3` issues / drift found. Every subcommand answers `--help` (or `-h`) with its usage and exits `0`.

Each subcommand's codes in full (pinned to the source by a test):

| subcommand | exit codes |
|---|---|
| `ebman envs` | 0 ok · 1 AWS error · 2 usage |
| `ebman action` | 0 dispatched · 1 AWS error · 2 usage · 3 refused or halted · 4 `--wait-for-green` timed out · 5 `--auto-rollback` fired |
| `ebman lint` | 0 clean, or with `--fix` every fix applied · 1 AWS error, a check could not run, or a `--fix` dispatch failed · 2 usage · 3 issues found, or with `--fix --yes` a fix refused (a pin, or a freeze up front or mid-run; an env with nothing to set is not refused) |
| `ebman drift` | 0 no drift · 1 AWS error · 2 usage · 3 drift found |
| `ebman audit` | 0 ok · 1 error · 2 usage |
| `ebman audit replay` | 0 dispatched · 1 AWS error · 2 usage · 3 refused |
| `ebman explain` | 0 explained · 1 provider error or rule not evaluated · 2 usage · 3 issue not found |
| `ebman versions` | 0 ok · 1 AWS error · 2 usage |
| `ebman completions` | 0 ok · 2 usage |
| `ebman ctl` | 0 ok · 1 socket or command error · 2 usage |
| `ebman mcp` | 0 ok · 2 usage |
| `ebman freeze` | 0 declared or status printed · 1 not written, NOT frozen · 2 usage |
| `ebman thaw` | 0 lifted or nothing to lift · 2 usage · 3 still frozen: a live TUI session holds it (refused, or ours lifted and theirs not) |

`ebman audit --action NAME` matches every spelling of one operation. Since 0.45 every surface writes one spelling per verb (`RestartAppServer`, `SetOption`), but older logs also carry `Restart` and `UpdateOptionSettings`; either name finds both.

`ebman explain` exits `3` when no env in scope has the issue, and `1` — not `3` — when the rule could not be evaluated for some env (an input fetch or probe failed), because that is not a clean result. When it finds the issue on some envs and could not evaluate others, it explains the ones it found and exits `0`, as `lint` lets a finding outrank lost coverage; the envs it could not evaluate are listed on stderr as `warning:` lines. `1` is also the exit for a failed LLM call.

An `--env NAME` that matches no environment is a usage error (`2`) for `lint` and `drift`, across `--regions` too — unless a region could not be listed, in which case NAME may be there and the run exits `1` as degraded instead.

`3` also covers **refused and halted writes**, which is worth spelling
out because a script branching on "issues found" will otherwise
misread them:

- A write refused before it started — a `safety.envs.*` / `safety.accounts.*`
  pin, read-only mode, an active `:freeze-deploys` / `:incident` marker
  from a live TUI session, or a freeze declared with `ebman freeze`.
  Nothing was dispatched; the reason goes to stderr.
- An `ebman action` whose precondition does not hold, checked live
  before anything is dispatched: `abort` on an env with no update in
  flight, `swap` across two applications, `rollback` when the recent
  events name no earlier successful version or the target is already
  deployed. (An env, or a rollback version, that is not there is a
  usage error, `2`.)
- `ebman thaw` refusing to lift a live TUI session's freeze, which only
  that session may lift — or lifting the `ebman freeze` freeze while a
  session's still holds, so the fleet is still frozen.
- A `rollout` **halted part-way** by a freeze declared while it was
  running. Regions already dispatched stay dispatched; the rest are not
  attempted. This exits `3` even though no region *failed*, because the
  rollout did not complete and reporting success would be a lie.

  The unattempted regions are listed on **stdout** alongside the ones
  that ran — `REGION\tskipped (rollout halted)` in text mode, or a row
  with `"ok":false,"err":"skipped (rollout halted)"` in `--json`. Only
  the halt *reason* goes to stderr. So a script can recover exactly
  which regions still need deploying from the normal output, without
  parsing stderr.
- A `lint --fix --yes` that **refused some envs**: a pin, or a freeze
  declared while the run was under way (the freeze is read again before
  each env's fix). Envs fixed before it stay fixed; each refused env is
  named on stderr as `ebman lint --fix: refusing ENV — …` and audited
  `stage=refused`, and the run carries on linting. A failed dispatch or
  an incomplete run outranks a refusal and exits `1`. Through 0.47 a
  refused env exited `1`, and a freeze declared mid-run did not stop
  the envs after it.

For a refused write, stderr names the cause, so a script that needs to
tell a pin from a freeze should read it rather than infer from the
code.

`ebman lint` exits `1` when a check could not run — for example an
`AccessDenied` on `iam:SimulatePrincipalPolicy`, which EBL020 needs.
The rule skips rather than firing a false positive, but the run is not
clean and does not claim to be: the reason goes to stderr. If a rule
isn't for you, `lint.disable` (or `--rules`) switches it off and its
probe stops running, so it can't affect the exit code.

### A freeze that outlives the session (`ebman freeze`, 0.47+)

`:freeze-deploys` and `:incident START` last as long as the TUI that
declared them: quitting it, or losing the SSH connection, lifts them.
`ebman freeze [--incident] [REASON…]` declares one that belongs to no
session and holds until `ebman thaw` (or `:thaw-deploys` in a TUI).
Every surface honours it: the TUI, `ebman action` / `audit replay` /
`lint --fix`, and the MCP write tools. It writes no AWS and needs no
credentials; the declaration and the lift are audit lines
(`persistent=true via=cli`). The reason is one line of at most 200
characters, with no control characters or direction overrides, as for
every way of declaring a freeze: it is shown wherever the freeze refuses
a write. Anything else exits `2` with nothing frozen.

Each holder has its own file, so a TUI's `:incident END` never lifts an
`ebman freeze`, and `ebman thaw` never lifts a TUI session's freeze.
When a TUI freeze does end with its session, the next reader records
it, and for a day (while no freeze holds) the TUI says so on startup, `ebman freeze --status`
prints it, and MCP `doctor` reports it, so the next person learns the
freeze ended by accident rather than by decision.

`ebman freeze` exits `1` when it could not write the marker: the fleet
is **not** frozen, and it says so. An MCP server or CLI older than 0.47
also refuses writes under a persistent freeze; its refusal names the
wrong remedy (`:thaw-deploys` in pid 1), so lift it with `ebman thaw`.

### Shell completion (`ebman completions`)

`ebman completions <bash|zsh|fish>` prints a completion script to stdout — subcommands, global flags, and each subcommand's flags / verbs. It's static (no AWS round-trip), so it does **not** complete live environment names; that lives in the TUI command bar (`Tab` after `:diff` / `:config-diff` / `:rds-detach`). Install:

```bash
# zsh — drop it on $fpath, then restart the shell
ebman completions zsh  > "${fpath[1]}/_ebman"
# bash
ebman completions bash > ~/.local/share/bash-completion/completions/ebman
# fish
ebman completions fish > ~/.config/fish/completions/ebman.fish
```

### `ebman lint --json`, and knowing when a run was incomplete

The payload is `{"issues": [...], "degraded": bool, "degraded_reasons": [...]}`.

`degraded` is the field to check in CI. A probe that cannot run — an
`AccessDenied` on `iam:SimulatePrincipalPolicy`, a region that fails to
list — makes its rule **skip** rather than report a false positive,
which is the right call but means an incomplete run can otherwise look
like a clean one. `degraded_reasons` says which checks did not happen.

A degraded run exits non-zero, and the reasons are printed to stderr
**even under `--quiet`**. `--quiet` suppresses per-env chatter; it does
not suppress the reason a run failed, because a CI step that exits
non-zero with an empty log is the one outcome nobody can act on.
The same holds for `--fix`: a failed dispatch and a refused env are
printed under `--quiet` too.

`--baseline` refuses to snapshot a degraded run outright: adopting one
would grandfather whatever the outage hid.

## MCP server (`ebman mcp serve`)

Every tool response is prefixed with a warning when the binary on disk
is no longer the one this server is running — what `brew upgrade` does
to a server already in flight. The handshake carries the version, but
the handshake has already happened, so `initialize` cannot tell a client
about an upgrade that came later. The notice names the running version
and says to reconnect (in Claude Code: `/mcp`, Reconnect), which
re-spawns the child from the current binary and re-runs the handshake.

The `initialize` response carries an `instructions` block: the build
version, the write surface this connection has and the rules for it,
the one capability ebman has that this surface does **not** expose (a
live, streaming log tail, which is in the TUI), and a pointer to
`doctor` before reporting anything else as missing. An agent can only
see the tool list, so without that a TUI-only capability is
indistinguishable from one ebman lacks; on a real incident that sent the
diagnosis out into raw `aws sqs` calls while ebman had a DLQ peek all
along. A test fails if a tool ships that makes the block stale, and
another if the block outgrows the 2048 characters Claude Code shows.

The block also opens with the running build's version. That is **not**
redundant with `serverInfo.version`: a client consumes the handshake and
need not pass server identity on to the agent — Claude Code does not —
so authored content is the only version signal an agent is guaranteed to
see. The same distinction applies to anything added here: *the client
can see X* and *the agent can see X* are different claims, and the gap
is invisible from the server side. Tool annotations are the deliberate
exception, since they are aimed at the client.


A stdio MCP server exposing ebman's read surface as tools, so Claude Code (or any MCP client) can query fleet state first-class:

```bash
claude mcp add ebman -- ebman mcp serve          # register with Claude Code
ebman mcp serve --demo                            # synthetic fleet, zero AWS — try the protocol
ebman mcp serve --no-redact                       # disable env-var redaction in get_option_settings, drift and audit_log
```

### Wiring it up (`ebman mcp setup`)

Not sure how to register it? Run `ebman mcp setup` — it prints the exact commands (the `claude mcp add` line, a `.mcp.json` snippet for other clients, and the `AWS_REGION` pin) from the installed binary. It's the secure way to hand setup to an agent: the instructions come from the signed binary you already installed, so there's no remote file to fetch, tamper with, or auto-execute. `--allow-writes` prints the write-enabled form; `--allow-writes=dlq_resend,dlq_delete` prints a narrow one. It's print-only — it never edits a client's config.

```bash
ebman mcp setup                    # reads-only registration instructions
ebman mcp setup --allow-writes     # the write-enabled form
ebman mcp setup --allow-writes=dlq_resend,dlq_delete   # only these two verbs
```

### Discovery (MCP Registry)

ebman is published to the official [MCP Registry](https://registry.modelcontextprotocol.io) as `io.github.tombaldwin/ebman`, so MCP clients and directories can discover it. The manifest is [`server.json`](../server.json) (a `cargo` package pointing at the crate); the `release.yml` `mcp_registry` job auto-publishes it on each release via GitHub OIDC, after the crate is live on crates.io (the registry verifies ownership via the `mcp-name:` marker in the crate README). Discovery is passive — nothing tells an agent to fetch and run anything.

The server resolves profile/region through the standard AWS chain (env vars beat
profile config) and deliberately does **not** read ebman's own `state.toml` — so a
shell-exported `AWS_REGION` pointing at another project's region silently wins. If
your shell exports one, pin the region at registration:

```bash
claude mcp add ebman --env AWS_REGION=us-west-1 -- ebman mcp serve
```


Every tool carries the standard MCP `annotations` — `readOnlyHint`,
`destructiveHint`, `idempotentHint`, `openWorldHint` — so a client can
tell a read from a destructive write and prompt accordingly without
parsing the description. `confirm_action` is annotated at its **worst
case** (destructive, non-idempotent): it dispatches whatever is pending,
which may be a terminate, and its token is single-use.

These are hints. They are there so a client asks the right question, not
as a control — the boundary is IAM. What actually gates the write
surface is the operator's answer to the confirmation dialog, or on a
client that cannot be asked, the `--allow-writes` flag.

Whether the write tools appear depends on your client: one that can put a question to you mid-request gets them by default, one that cannot needs `--allow-writes`. Either way no write dispatches without a confirmation — see [Writes](#writes) below. Tools (all take optional `profile` / `region`):

| Tool | Returns | Notes |
|---|---|---|
| `drift` | tf-vs-live comparison | resolves state as `tfstate_path` arg → `terraform.state_path` in config → discovery from cwd. For a remote backend (HCP, S3, Consul), `terraform state pull > state.json` and set the config key — ebman reads state files and does not talk to backends. The report carries a `state` block (`serial`, `lineage`, `pulled_at`) because a pulled file goes stale silently: a drift report against a six-day-old `state.json` looks exactly like one against current state. ebman cannot tell whether a serial is the latest, so it names which one it compared |
| `why` | everything bearing on one env's health in one call: `health` (enhanced health's status, the console's banner causes, request rate, status-code mix, p50/p90/p99 over EB's ~10s window), events, alarms, instances, dead-letter queue + messages, recent versions | the TUI's `:why` overlay. Deliberately **not** a narrative — adjacent facts, conclusion left to the reader. A section that failed to fetch is `null` with its reason in `errors`, never an empty array: "could not look" and "nothing there" are opposite conclusions. `health` is `null` (with EB's reason) on an env with basic health reporting; a figure EB did not report is `null`, never 0 |
| `recent_logs` | the **newest** log lines for an env, with `complete`. **Not redacted** — log lines are free text and ebman's redaction is namespace-and-key based | `FilterLogEvents` returns matches oldest-first, so a truncated window hands back the OLDEST lines and answers "is this still running?" with evidence from hours ago. `complete: false` means exactly that — narrow `since_minutes` rather than trusting the result. The call finds and reads the groups, four at a time, within 20s, so a wide window answers with `complete: false` rather than running out the 30s tool limit; if just listing the groups takes that long, the error says to name one with `log_group`. It also goes false when an env has more than 8 log groups and the fan-out was capped, since a dropped group might hold the newest lines. `source` is `cloudwatch`, or `eb_tail` for an env that streams no logs: ebman asks EB for its own tail of each instance (`RequestEnvironmentInfo`, which changes nothing on the env), waits up to 8s for a sample and 15s to fetch it, and returns each file's last lines with `timestamp: null` (`group` is the file, `stream` the instance; `since_minutes` does not apply, `filter` is a substring, `limit` is per instance) |
| `dlq_undo` | put back a message THIS server deleted, within 10 minutes | single-phase, no plan/confirm — it is the least destructive action here and is reached for under time pressure. Rides along with any write grant, like `confirm_action`, since it can only ever undo a delete that was already authorised. CAVEATS: held in memory by this server only, so a restart loses them and nothing deleted by another process is there; a purge is never recoverable; and the restore is a re-send, so the message id changes, `receive_count` resets to 0 and the enqueue time becomes now. Body and attributes return verbatim. Each message can be restored once, to the region and profile it was deleted from, and under the delete's role session if it had one; a failed restore leaves it recoverable. Audited as `action=dlq-undo` |
| `dlq_resend` / `dlq_delete` / `dlq_purge` | dead-letter management, two-phase, write surface only | resend and delete name messages by id from a `worker_queues` peek — `message_id` for one, or `message_ids` for up to 10 in a single plan and a single confirmation. Over 10 is refused rather than truncated: the cap is what keeps the list readable in the dialog, and dispatching a subset while reporting the whole is the worst outcome available. Each message is dispatched and audited separately, and the result reports per message — one that vanished between plan and confirm is a failed item among successes, not a failed batch. If *nothing* succeeded the call is an error, so an agent branching on `isError` cannot read a no-op as a delete. The plan carries the **id**, not a receipt handle — a handle expires with the peek's 5s visibility timeout while a confirm token lives 60s, so confirm re-reads the queue, finds that id, and refuses if it is gone rather than acting on whatever is at the head. `dlq_purge` is the bluntest: arguably more destructive than `terminate`, since an environment can be rebuilt from its configuration and a purged message cannot |
| `rollback` / `abort_update` / `swap_cnames` / `scale` | lifecycle writes, two-phase, write surface only | `rollback` redeploys the previous version — `to`, or the first earlier label in the env's recent events, named in the plan as `target_from` — and audits as a `Deploy`. `abort_update` refuses an env that is not updating. `swap_cnames` takes `with`, refuses two applications, and gates **both** environments at plan and at confirm. `scale` takes `min` and `max` (0 ≤ min ≤ max ≤ 10000). The same four are `ebman action rollback|abort|swap|scale` on the CLI |
| `dlq_redrive` | the whole dead-letter queue back to its source queue, two-phase, write surface only | SQS's message move task: no body passes through ebman or the agent, however many messages. The plan names the queue, the destination and the depth, and refuses an empty queue or one already being redriven. No undo — every message is processed again — but the TUI's `:dlq-redrive cancel` stops a running one; `worker_queues` reports its progress. Needs `sqs:StartMessageMoveTask` and `sqs:ListMessageMoveTasks` plus the move's own permissions (receive and delete on the dead-letter queue, send on the source) |
| `worker_queues` | main + dead-letter queue depth for one env; with `peek`, the dead-lettered messages and their `beanstalk.sqsd.*` task attributes | answers EB's "1 message in Dead Letter Queue", which names no task. `dead_letter_queue.origin` distinguishes a queue EB reported from one derived by the `<main>-dlq` convention. A peek is non-destructive but increments each returned message's `receive_count`, which counts every receive and is **not** a retry count. `redrive` is the newest move task off the dead-letter queue (`status`, `moved`, `to_move`, `in_progress`), `null` when none has run; a failed check adds `redrive_error` |
| `list_environments` | env list | same schema as `ebman envs --json`: `name`, `application`, `tier` (Web/Worker), `status`, `health`, `platform`, `platform_version` (EB's, e.g. `6.1.0`; empty when the env reports none), `cname`, `version_label`, `updated` (EB's `DateUpdated`, RFC3339 or null), `region` (or null), `firing_alarms` (names of the CloudWatch alarms in ALARM state that belong to the env, by the same rule as the TUI's Health tab; **`null` when the alarm check failed, which is not `[]`**), `platform_lifecycle` (the env's platform branch state from `ListPlatformBranches`: `Supported`, `Beta`, `Deprecated` or `Retired`; `null` when the listing failed or names no branch for the env, such as a custom platform). **`updated` is the environment's last change, NOT a health-since** — an env that went Yellow on its own still reports the last config change, so do not read it as when the health moved. |
| `lint` | rule findings | EBL011 never fires here (no queue polling) and EBL016 doesn't run (no live HTTP probe) — stated in the tool description. The EBL020 X-Ray probe, the EBL018 WAF probe, and the EBL015 account-level pass all run (EBL015 only when not scoped to one env) |
| `get_option_settings` | one env's resolved options | env-var **values** + `DBPassword` redacted by default (keys visible), and so is the `aws:cloudformation:template:parameter` `EnvironmentVariables` option, whole: EB echoes every env var there as one `KEY=VALUE,…` string |
| `doctor` | what THIS connection can and cannot do | reports the ebman build, what your client declared at handshake (elicitation), the write surface in force, **why** it is in force (`writes_via`: a standing `--allow-writes` grant, or client elicitation meaning every write is sent to your client to put to the operator — the client's word, not proof a person sees it), the operator's standing restrictions, and each role MCP writes go out under (from the config: it does not try to assume them). The provenance matters to what an agent should tell a user: a flag means it can act, elicitation means it can only propose. Call it before reporting a capability as missing: a feature ebman lacks, a feature your CLIENT lacks, and a thing the operator forbade all look identical from the agent's side. Touches no AWS, and on disk reads only ebman's own freeze records (the marker, a freeze that ended with its session, a recent thaw), so it answers even when what it describes is broken |
| `freeze_fleet` | declare a fleet freeze: every ebman write refuses, the TUI's and the CLI's included, until you run `ebman thaw` | one step, no plan and no confirm, because it only takes writes away. On every server, `--read-only` included and with no write grant: it is the one tool that changes something without one, because the only thing it can change is to take writes away. `reason` is required (a line, at most 200 characters) and shown wherever the freeze refuses; `incident: true` declares it as one. Persistent: it outlives the connection, as `ebman freeze` does, and nothing on this surface lifts it. With an `ebman freeze` already standing it changes nothing and answers `already: true` with that freeze's reason, so it never rewrites yours. The reason is one line: control characters, line separators and direction overrides are refused. If an earlier freeze had lifted with its TUI session, declaring clears that note, so the answer carries it as `ended_before` for you to pass on. Does not stop changes made outside ebman. The freeze records your client's name (as it sent it at initialize, sanitised and cut at 64 characters), so a refusal, `ebman freeze --status` and `ebman thaw` say an agent declared it. For 30 minutes after the operator lifts a freeze (`ebman thaw`, `:thaw-deploys`) it refuses, `incident: true` included, so it cannot reverse that decision: the error says until when and to ask the operator, who can still `ebman freeze`; each refusal is audited `stage=refused rule=thawed_recently`, and `doctor` notes the hold while it lasts. An operator's own freeze ends the hold. Audited `FreezeDeploys` / `IncidentStart` with `via=mcp`. Declared by an exclusive hard link, so on a cache directory whose filesystem has no hard links (exFAT, some network or FUSE mounts) it cannot declare and says the fleet is NOT frozen, while `ebman freeze` still can. A demo server freezes nothing |
| `audit_log` | local audit entries | this machine's log only; default 100, cap 500 |
| `recent_events` | EB events, newest first (`regions`: see below) | default 50, cap 200. `since` (a window, e.g. `5m`) and `min_severity` (`TRACE`…`FATAL`, this and above) narrow it — the cursor after a write |
| `wait_for_env` | waits for one env to leave Updating / Launching / Terminating: its status, health, version, `settled`, `waited_secs` | `timeout_secs` default 20, cap 25 (inside the 30s each call gets). Not settled is not a failure: call again. Settled means the operation ended, not that it succeeded — read `health` and `version_label` |
| `managed_updates` | one env's managed platform updates: what EB has scheduled (id, type, status, window) and the last ten it ran, with each failure's type and reason | `apply_managed_action` takes a scheduled id. A half that could not be read is `null` with its reason in `errors`; `scheduled: []` with managed updates off means nothing will be scheduled |
| `list_versions` | app versions for an env's app | default 50 |
| `app_metrics` | the TUI's App tab for one env: your own metrics and the RDS / ElastiCache resources named under `app.ENV.*` (latest, `latest_at`, min, max, and each instance's latest), enhanced health per instance, the env's alarms ALARM first, and with `top_errors: true` the Logs Insights top errors | reads only what config names, so `configured: false` (and empty `metrics`) means no config, not a clean bill. Reads go to the `region` argument, not the env's own region: a wrong region answers with empty series (`latest: null`), not an error. A metric is only as fresh as the app publishes it: read `latest_at`. `top_errors` is **not redacted** (each fingerprint is the raw text of the app's ERROR lines), is billed per GB scanned, and runs only when asked AND `app.ENV.log_group` is set. The sections run concurrently (the fleet listing a prefix needs is part of the alarms section); the query is bounded at 20s inside the 30s call and stopped on the server past it, failing only its own section. A failed section is `null` with its reason in `errors`; `notes` carries a short CloudWatch answer; `config_errors` the env's config lines that did not apply. The `app.` lines are read from `config.toml` on each call, so an edit (by hand or in the TUI's App tab editor) is answered for without restarting the server; `why`'s alarm match reads them the same way |
| `fleet_cost` | cached $/month per env, keyed `NAME@REGION` | cache-only; never calls Cost Explorer |

**Exit codes.** `serve` exits 0 when stdin closes, and 2 on any usage
error — an unknown flag, a `--allow-writes` value naming a verb that
does not exist, `--allow-writes=` with no verbs after it,
`--allow-writes` or `--read-only` given more than once, or
`--read-only` combined with `--allow-writes`. All are refused at startup
rather than at first use, so a bad registration fails when you make it
rather than the first time an agent tries to write. `setup` is the
same: 0, or 2 on a usage error.

Tool calls run concurrently with a 30s bound — except `confirm_action` on a client that can be asked, which gets five minutes for the person to answer and then the usual 30s to dispatch what they approved; expired-credential errors surface as the `aws sso login --profile X` hint so the agent can relay it. Failures come back as `isError` tool results, not protocol errors.

### Writes

#### If your client can ask you (0.42+)

If your client declared **elicitation** at handshake — it can put a
question to you in the middle of a request — the write tools are
available with no flag and no restart, and every `confirm_action` sends
the action to your client to show you, and waits for the answer.

That is the same bargain as the TUI. There, you press `r`, read the
confirmation, and press `y`. Here your agent proposes the action, you
read the same foreclosure line, and you accept or decline. The flag was
never what made a write safe; a person seeing it was, and once the
client can show you one there is nothing left for the flag to carry.

A decline is final. The plan is spent, and the instructions tell the
agent not to re-plan the same action — a tool that lets an agent retry
a refusal until you tire of reading it is worse than one that never
asked.

Run `doctor` to see which case you are in: it reports what your client
declared and what this connection may do.

**What it does not change.** Standing restrictions are untouched:
`safety.read_only`, pins, a freeze and `--read-only` all still refuse, and
the ask never appears because there is nothing to approve. An operator
who has said no in config has said no, and no dialog overrides it.
Config may only say no — there is deliberately no config key that
grants.

**An explicit narrow grant is not widened.** `--allow-writes=dlq_delete`
is you saying "only this", so it stays that way even on a client that
can ask. Elicitation supplies the default where you set none; it does
not overrule one you set.

#### When your client refuses first (Claude Code auto mode)

Your client can have a permission layer of its own, and it runs
*before* ebman. Claude Code's auto mode (its default starting mode in
recent versions) sends tool calls to a classifier, which can refuse
`confirm_action`. The call never reaches ebman: you see no
confirmation, nothing is dispatched, and nothing is audited. The agent
sees only a generic denial.

To hand that decision to ebman's own confirmation, allow the one tool
in your Claude Code settings. The part after `mcp__` is the name you
registered the server under; a rule for another name allows nothing:

```json
{ "permissions": { "allow": ["mcp__ebman__confirm_action"] } }
```

The rule only stops the classifier deciding first. ebman still sends
every write to Claude Code to put to you as a confirmation, and
terminate and purge still ask you to type the environment name.
Checked on Claude Code 2.1.285 in auto mode (2026-09-30): with the
rule, the call reaches ebman and Claude Code shows the confirmation;
left unanswered, it times out and nothing is dispatched. (A client can
declare it will ask and then answer for itself, as headless `claude -p`
does, so ebman still cannot check this per call.) **Do not add this rule on a client that cannot
ask:** with nothing to put the write to you, it would let every
confirmation through unseen. For a single call, approve the denied
action instead from `/permissions` → **Recently denied**. A plan's
token lasts 60 seconds, so the agent will usually have to plan again
by the time you have.

`dlq_undo` runs in one step and never asks, on any client, so under
auto mode the classifier is its only gate. Allowing it permanently
lets every undo run unasked; approving the one denied call is the
narrow fix. Its window is 10 minutes from the delete, and once it
closes the message is gone.

MCP gives a server no signal for the client's permission mode, so
`doctor` cannot tell you which mode you are in; it names the layer and
the remedy. Claude Code shows an agent only the first 2048 characters
of the server instructions, so ebman keeps the whole text under that —
one rule per line, including that a host denial never reached ebman
and must not be routed around with the AWS CLI, which would skip the
pins, the audit line and the undo.

#### Several messages, one confirmation (0.42+)

Every write asks, so a ten-message clean-up would be ten dialogs — and
a person answering the same dialog ten times stops reading it, which
costs more safety than the asking bought. So `dlq_resend` and
`dlq_delete` take `message_ids` (an array, up to 10) and cover the set
with **one** plan and **one** confirmation:

```json
{"env": "poly-batch", "message_ids": ["d3b0…0001", "5d41…0002"]}
```

**`terminate` and `dlq_purge` require you to TYPE the environment
name** into the confirmation dialog, matching the strict-typed-name
confirms the TUI demands for both. The agent's `confirm_name` argument
binds *it* to the planned environment; typing binds *you* to it, and
neither replaces the other. It fails closed — a client that cannot
render a text field cannot confirm those two verbs at all, so use the
TUI, or `--allow-writes` on a client that can be asked.

Every confirmation also names the identity the write would go out
under — `as arn:aws:sts::123456789012:assumed-role/Admin/sess` — and
the plan carries it as an `identity` object. If `sts:GetCallerIdentity`
is denied the plan is not refused: `identity` is null, `identity_error`
says why, and the dialog says the identity is UNKNOWN. A policy can
deny STS while Elastic Beanstalk works.

The confirmation **enumerates** them — task and id per line — rather
than saying "2 messages". A count is something to agree with; a list is
something to read.

Three rules worth knowing before you hit them:

- **Over 10 is refused, never truncated.** Dispatching a subset while
  reporting the whole is the worst available outcome. Name fewer, or
  use `dlq_purge` if the intent is to empty the queue — that is one
  deliberate action with one honest foreclosure line.
- **Ambiguous requests are refused, not guessed.** `message_id` and
  `message_ids` together, an empty array, or the same id twice all
  fail with a reason. A silently deduplicated list would show you a
  count that does not match what happens.
- **Failure is per message.** One id consumed or redriven between plan
  and confirm is reported as that item failing; the rest still go. The
  result carries `succeeded`, `failed`, and a line per message
  including the ones that did not work — an absent item would be
  indistinguishable from a truncated list. If nothing succeeded the
  whole call is an error.

Every message gets its own audit line naming its own id and task. For
a delete that log is the only place the answer still exists.

#### Writes under a role

When the verb is listed by an `mcp.role.NAME.verbs` (see
`docs/configuration.md`), the plan carries a `role` object (`config`,
`arn`, `account`, `name`, `assumed`) and the confirmation names the role
after the identity; for any other verb `role` is `null`. The role is
assumed at confirm, after the operator approves and for that write
alone (`assumed` is `true`), from its `source_profile` or the call's own
credentials; the dialog names the role and where it is assumed from. A
role that cannot be assumed, or whose session lands in another account,
refuses the write (`rule=role_unassumable`): nothing is dispatched and
it is never sent as the base identity; the refusal line carries `role=`,
and `session=` once an AssumeRole went out under that name, so a failed
call in CloudTrail joins to it. A declined ask assumes nothing.
The write's audit lines carry `role=` and `session=`
(`ebman-mcp-<client>-<plan>`, the plan as a digest of its token).
`dlq_undo` assumes nothing of its own: it re-sends under the session
its `dlq_delete` went out under, kept in memory beside the message for
the undo window (inside the session's 900 seconds), so CloudTrail files
a delete and its undo under one session name and an undo works while
STS does not. The delete's role must therefore allow `sqs:SendMessage`
as well as `sqs:DeleteMessage`; a restore it denies says so, names the
role and session, and leaves the message held. The window counts time
the machine is awake and the session does not, so after a sleep the
session can expire first: the listing then marks the message
`session_expired`, and an undo says it cannot restore it, since the
undo assumes no role of its own; it stays listed until its window
closes.

A verb may have a role in each account; the plan takes the one in the
environment's account, read from the environment's ARN, or failing that
from the identity, before anything else about the write is read. With
no role for the verb in that account, the plan refuses, naming the
roles and the environment's account (`rule=role_wrong_account`). With
neither the ARN nor the identity saying which account the environment
is in, the plan refuses (`rule=role_account_unknown`) rather than go
ahead unchecked. The role the plan picked is the one confirm uses.

`doctor` names each role: its ARN, account and verbs, where it is
assumed from, what `mcp.require_role` closes on the connection, and the
verbs that still go out as the identity the server runs as. It reads no
AWS, so it does not say whether a role can be assumed: the plan checks
the environment's account, the confirm assumes the role, and each
refuses rather than fall back.

**What a role does not do.** It is not a boundary against an agent that
can reach a shell while the base identity is admin: that agent can use
the base credentials without going through ebman. In that setup the
role is a ceiling for every write that does go through ebman, plus
attribution in CloudTrail, and nothing more.

**What CloudTrail records.** The AssumeRole, and every Elastic
Beanstalk write and `sqs:PurgeQueue`, are management events, logged by
default under the session name. `sqs:ReceiveMessage`, `DeleteMessage`
and `SendMessage` are data events, which CloudTrail logs only for a
trail with an SQS data-event selector (`resources.type` =
`AWS::SQS::Queue`). Without one, CloudTrail shows that a `dlq_delete`,
`dlq_resend` or `dlq_undo` session was assumed but not what it did, and
ebman's audit log is the record of that.

**Example policies.** Account 111122223333 is where ebman's own
identity lives and 123456789012 is where the environments are; in a
single-account setup they are the same account. The trust policy lets
the identity the role is assumed from (its `source_profile`, or else
the credentials of the write's own call: its `profile`, or the server's
ambient ones) assume the role, and only under a session name ebman
gives it. Keep the `sts:ExternalId` condition only if you set
`external_id`:

```json
{
  "Version": "2012-10-17",
  "Statement": [{
    "Effect": "Allow",
    "Principal": {"AWS": "arn:aws:iam::111122223333:role/OpsBase"},
    "Action": "sts:AssumeRole",
    "Condition": {
      "StringLike": {"sts:RoleSessionName": "ebman-mcp-*"},
      "StringEquals": {"sts:ExternalId": "your-external-id"}
    }
  }]
}
```

The role policy lists exactly the calls ebman makes under the session.
For the dead-letter verbs, on the dead-letter queue unless said
otherwise:

- `dlq_delete`: `sqs:ReceiveMessage` (it reads the queue again, since
  the plan's receipt handles have expired), then `sqs:DeleteMessage`.
- `dlq_resend`: `sqs:ReceiveMessage`, then `sqs:SendMessage` to the
  worker queue, then `sqs:DeleteMessage`.
- `dlq_purge`: `sqs:PurgeQueue`.
- `dlq_undo`: `sqs:SendMessage`, under its delete's session, which is
  why a role with `dlq_delete` needs it too.

A queue encrypted with a customer-managed KMS key also needs
`kms:Decrypt` for every receive and send, and `kms:GenerateDataKey`
for every send, on that key.

```json
{
  "Version": "2012-10-17",
  "Statement": [{
    "Effect": "Allow",
    "Action": ["sqs:ReceiveMessage", "sqs:DeleteMessage", "sqs:SendMessage"],
    "Resource": "arn:aws:sqs:*:123456789012:*"
  }]
}
```

Narrow `Resource` to your worker queues and their dead-letter queues;
add `sqs:PurgeQueue` only to a role that lists `dlq_purge`.

For the Elastic Beanstalk verbs, ebman makes one call each:
`restart` is `elasticbeanstalk:RestartAppServer`, `rebuild` is
`RebuildEnvironment`, `terminate` is `TerminateEnvironment`, and
`deploy` and `set_option` are `UpdateEnvironment`. That is not the
whole policy. Elastic Beanstalk carries out an update, a rebuild or a
terminate with the caller's permissions, through CloudFormation, Auto
Scaling, EC2, Elastic Load Balancing and the S3 bucket holding the
source bundle, so a role with only the `elasticbeanstalk:` actions is
refused, either at the call (`InsufficientPrivilegesException`) or
partway through, in the environment's events. Start that role from AWS's managed
`AdministratorAccess-AWSElasticBeanstalk` policy and narrow it against
a real write, reading the environment's events after each. A role for
`restart` alone is the narrowest place to start; check it with one
restart before relying on it:

```json
{
  "Version": "2012-10-17",
  "Statement": [{
    "Effect": "Allow",
    "Action": "elasticbeanstalk:RestartAppServer",
    "Resource": "arn:aws:elasticbeanstalk:*:123456789012:environment/*/*"
  }]
}
```

#### Turning it off: `--read-only` (0.42+)

If you want your agent read-only regardless of what its client can do:

```bash
claude mcp add ebman -- ebman mcp serve --read-only
```

The write tools are absent, exactly as they are on a client that
cannot be asked and has no flag. One tool that changes something stays:
`freeze_fleet`, because the only thing it can do is take writes away;
lifting a freeze stays with you (`ebman thaw`). This is a **server** control, so it
does not touch your TUI — `safety.read_only` in `config.toml` is the
one that refuses writes everywhere, including your own hands.

`--read-only` together with `--allow-writes` is refused at startup.
Picking a winner silently would hand you a posture you did not choose,
whichever way it went.

#### If it cannot: `--allow-writes` (0.28+)

Clients without elicitation work exactly as before. Start the server
with `--allow-writes` (flag only — never a config key, so write
capability is visible in the process table and `.mcp.json`) and the
write tools plus `confirm_action` appear in `tools/list`. Without the
flag they're absent entirely. Nobody can be asked on such a connection,
so the flag is the only signal of intent available and it still carries
the whole grant.

```bash
claude mcp add ebman -- ebman mcp serve --allow-writes
```

#### Granting only some verbs (0.40+)

`--allow-writes=verb,verb` grants exactly those and nothing else:

```bash
claude mcp add ebman -- ebman mcp serve --allow-writes=dlq_resend,dlq_delete
```

An agent triaging a red environment can then clear the dead-lettered
message holding it red, without also holding `terminate` over every
environment the credentials reach. It composes with the pins: a narrow
grant plus `safety.envs.prod.read_only = true` is "delete DLQ messages
anywhere except prod".

**You make this edit, not your agent.** The grant is small enough to
look like a routine change you could hand off, and that is exactly the
trap: the party that benefits from a grant is not the party that makes
it. It is also enforced rather than merely discouraged — an agent in
Claude Code that tries to add this flag to its own MCP config has the
edit refused outright, classified as self-modification. Not a prompt it
can accept; a denial. (Reported first-hand from one client; treat the
principle as general and the specific behaviour as that client's.)

So the instruction is: **operator edits the config, operator restarts
the client.** Never "ask your agent to add `--allow-writes=…`" — in at
least one major client that describes something which cannot happen.

**Changing the FLAG needs a client restart; upgrading the BINARY does
not.** Two different questions, and conflating them sends people the
long way round.

> **Upgrading to 0.42 changes what a reconnect does.** If your server
> is registered bare — `ebman mcp serve`, no `--allow-writes` — and
> your client declares elicitation, then on 0.42 that registration
> gains the write surface. The binary swap alone changes nothing; a
> running server keeps the build it started with. **Pressing Reconnect
> is what applies it.**
>
> So on 0.42 a reconnect is not the neutral maintenance action it used
> to be: for a bare registration it is the grant. Every write is still
> sent to your client to put to you, and nothing dispatches unless it
> comes back accepted — the gate is real — but the thing that used to
> stand between an agent
> and `dlq_delete` was a config edit you had not made, and now it is a
> button you press for unrelated reasons.
>
> Reconnect deliberately, or pass `--read-only` first if you want the
> old posture kept. `doctor`'s `writes_via` tells you which side of
> this you are on.

A stdio MCP server is a child process, so a reconnect terminates and
respawns it, which re-executes `ebman` and picks up whatever is now on
PATH. A version upgrade therefore needs only `brew upgrade` and a
reconnect.

**Measured, 2026-09-19**, in Claude Code: a session running ebman
0.38.0 upgraded to 0.39.0 on disk, the operator ran `/mcp` Reconnect,
and the `instructions` block afterwards read `ebman 0.39.0`. No client
restart at any point.

Whether that respawn uses NEW argv, or the spawn command cached at
session start, is the part nobody has established.
The failure mode if it caches matters: the server comes back without
the verb, `tools/list` omits it, and that reads as "the feature does
not work" rather than "the flag has not taken effect yet". A full
client restart is correct under either behaviour, so prefer it. If a
verb you granted is missing from `tools/list`, restart before
concluding anything.

The nameable verbs are `deploy`, `restart`, `rebuild`, `terminate`,
`set_option`, `dlq_resend`, `dlq_delete`, `dlq_purge`, `dlq_redrive`,
`apply_managed_action`, `rollback`, `abort_update`, `swap_cnames`,
`scale`. `confirm_action`
is not one — it is the second phase of every write and rides along with
any grant.

An ungranted verb is **absent** from `tools/list` and **refused** at
dispatch, at both the plan and confirm phases. Absent alone would leave
it callable by a client holding a list cached from a wider grant.

Calling one anyway returns a refusal naming the flag that would grant
it — **not** `unknown tool`, which would tell the agent ebman lacks the
verb. The attempt is audited as `rule=not_granted`: a client reaching
an unadvertised verb is working from a stale list or probing, and that
is invisible any other way. A name that is not a verb at all is still a
`-32602` protocol error.

An unknown verb is a startup error naming the typo and listing what is
known — `--allow-writes=dlq_delte` fails rather than silently granting
nothing (which would look exactly like a working narrow grant until the
first write) or silently granting everything.

Bare `--allow-writes` still means every verb, so existing registrations
are unaffected. The `initialize` instructions block states the grant, so
an agent can tell "not granted" from "ebman can't do this" and ask you
to widen it rather than reporting a capability gap.

`ebman mcp setup --allow-writes=dlq_resend,dlq_delete` prints the
matching `.mcp.json`.

**Several regions in one read.** `list_environments`, `lint` and `recent_events` take `regions`: `"all"` (the server's region and the configured `extra_regions`) or a comma list. The tool runs once per region and the answers merge into an object — `envs` / `issues` / `events`, each row carrying its `region`; `regions` (what was asked); `regions_failed` (`{region, error}` for each that did not answer, never silently dropped); and for `lint`, `skipped_envs` prefixed with the region and `rules_not_checked` as one region gives it. For `lint` with `env`, `env_not_in` lists the regions that do not hold it (absence, not failure; none holding it is an error); `recent_events` and `list_environments` simply answer empty for such a region. Regions are asked together, each given 25s, and one that does not answer in time is in `regions_failed`. Merged events are newest first and capped at `max`. On `--demo` the fleet lives in `us-east-1` and other regions answer empty.

**Every write is two-phase.** The verb tool (`deploy` / `restart` / `rebuild` / `terminate` / `set_option` / `dlq_resend` / `dlq_delete` / `dlq_purge` / `dlq_redrive` / `apply_managed_action` / `rollback` / `abort_update` / `swap_cnames` / `scale`) validates and returns a plan — it dispatches nothing:

```json
{"pending":true,"confirm_token":"…","expires_in_secs":60,
 "plan":{"action":"Deploy","env":"prod","current_version":"2026-31.0","target_version":"2026-32.0","health":"Green","recent_events":[…]},
 "next":"call confirm_action with the confirm_token to dispatch"}
```

The agent surfaces the plan (that's the point — a human reading the transcript sees what's about to happen), then calls `confirm_action` with the token to dispatch. Tokens are single-use with a 60s TTL; expired/reused/unknown → `isError` "re-plan required".

- **`terminate`** additionally requires `confirm_name` equal to the env name on `confirm_action` (the MCP strict-typed confirm; one retry per token).
- **`set_option`** caps at 10 settings, refuses namespaces not already in the env's config, and its plan shows old→new (old env-var values redacted).
- **Safety**: pins (`safety.envs.*` / `safety.accounts.*`), a live TUI session's `:freeze-deploys` / `:incident` (via the cross-process marker), read-only — all refuse before a plan is issued. Writes are serialized server-wide (one in flight). **Dispatch-only**: no wait-for-green in the write itself; `wait_for_env` waits for the env to settle and `recent_events` with `since` reads what happened. A `deploy` or `rollback` plan carries the pre-deploy lint the TUI's confirm runs (`lint.issues`, and `lint.not_run` for checks that could not run). Every dispatch writes audit lines tagged `via=mcp client=<name> can_ask=<bool>` (the last records whether the client declared MCP elicitation support) and fires the configured webhook. Every *refusal* writes a `stage=refused` line naming the rule and the remedy, at both the plan and confirm phases — so an agent repeatedly attempting a pinned environment is visible rather than silent.
- **Excluded by design**: rollout (compose from `deploy` per region + read polling — more inspectable in a transcript). Demo mode plans and "dispatches" synthetically — no AWS, no audit, no webhook.
