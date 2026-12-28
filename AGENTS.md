<!-- canon:begin -->

## Canon

Features in this repo are managed with canon. Start with `canon status`,
and run `canon skills get canon` for the full guide before you change a
feature.

Your role guide's Commands block lists every argument of every operation the role uses; run `canon schema <operation> --json` only for an operation it does not list, or after an `INPUT_INVALID` refusal. Pass
`--json` and read `error.code` and `error.hint` when a command fails.

Roles: if you were spawned as one (planner, implementer, reviewer, orchestrator), set `CANON_ROLE` (or pass `--as`) and run `canon skills get role-<role>` for what the role does; with no role, follow `canon status`.

Before you start something, look whether it exists or somebody has it: `canon works search <word>`, then `canon works open <item>` (`canon skills get canon-works`).

The loop:

1. Brief: for a new subject or a scope change, write the PRD brief in the change's `.canon/changes/<slug>/brief.md` (intent, outcome, user flow `F1`, `F2`, …, step detail, acceptance, questions and assumptions, out of scope), in the `language:` of `canon.yaml` (unset: the request's language, with "which language?" in the questions). Run `canon briefs check` until it has no blockers, then show it to the human in that language with `canon briefs get <slug> --body` (their own view, never retyped) and ask with the harness question tool (`ask` in omp, `AskUserQuestion` in Claude Code, otherwise in the chat): build and attest nothing for that scope until the human answers. The approval is never assumed, even when the human said they cannot answer until you show it. Only an explicit approval counts; a question or a condition is a revision request, and no answer records nothing. One human answer approves the brief, and with the first one the policy (a policy changed since its approval takes `canon policy approve`); record it in one call: `canon briefs approve <slug> --approver <their name> --note "<their words>" --relayed-via <the question tool> --relay-ref <source> --actor <your actor id>` (or the human runs the call themselves, or approves on `canon dashboard`); never unset your role (`env -u CANON_ROLE`, no `--as`) to run it yourself. Never approve without a human answer. The one exception is a repository whose `.canon/policy.yaml` holds a `delegation:` grant for your role: once another session's independent `canon reviews brief` of the brief as it stands now ended in `approve` and no `blocker` finding is open, approve with `canon briefs approve <slug> --delegated`; a reviewer records its P0 and P1 findings as `blocker`. Where the grant says `requires: approver-reading`, no plan review is needed: a session of the granted role that wrote no version of the brief reads it and approves with `canon briefs approve <slug> --delegated --note "<its own words>"`. An approval holds until its change ends: an edit after it is a warning, and only a changed user flow, out of scope or kind of a brief a person approved, or a risk added to `touches` that the delegation keeps for a person, needs a new answer.
2. Subject: `canon subjects create`, then `canon changes create` for the change (`--change-kind chore` for a refactor, dependency, build, CI or infra change that alters no behavior: short brief, no scenarios, the suite run again with `canon evidence add-all`, then one change-level review with `canon reviews change <slug>`; behavior-changing work is never a chore); it writes the brief skeleton `.canon/changes/<slug>/brief.md`. A change from an external plan (a superpowers plan document) gets its brief there too: a `brief.md` whose `Source: <path>` line points at the plan; canon never edits the plan.
3. Scenarios: `canon scenarios create --flow <F-id>`, one per behavior of a flow step, failure paths included (`--case failure`).
4. Units: split the work; one actor id and session per unit.
5. Implement: tests named by scenario id.
6. Evidence: `canon evidence add` (it promotes itself under `write: { promote: auto }`; only under `write.promote: manual` run `canon gate promote` after it).
7. Independent review: a different session (a separate process with its own session id, never this session under another label; without a subagent tool, start one), one that can run the checks it signs off, records `canon reviews scenario` (or `canon reviews change` for a chore) and `canon findings create`, on every change; a reviewer that cannot run the tests says so and does not sign off.
8. Transition: `canon subjects move`, with `canon gate check` clean; move to `shipped` yourself once its guard passes, unless the brief says the human ships. The ship guard and `canon evidence add` refuse while the brief is unapproved or an edit of it needs a new answer, and shipping also needs every flow step covered by a scenario with a failure case; they are backstops, the stop is at step 1.

Done when `canon gate check` exits 0 and `canon status` names no next step for the subject (`canon subjects get <id>` reads where it stands).

Inside an approved scope, never stop for a human: fixes, follow-ups and review rounds stay in the approved change, never `canon changes create` (a new change is a new scope), and go straight to scenario, implement, evidence and review; a corrected brief keeps its approval, and only a follow-up that adds or changes a flow step of a brief a person approved needs a new answer. `tasks.md` is an optional work note nothing gates on. When no human can answer one of the brief's questions, write your assumption into the brief and proceed on it; that covers the brief's questions and work inside an approved scope, never the approval. `.canon/policy.yaml` is what the gate grades against.
<!-- canon:end -->
