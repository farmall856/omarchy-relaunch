------------------------------ MODULE RelaunchTxn ------------------------------
(***************************************************************************)
(* Model 1: one change to the signed boot list, end to end.               *)
(*                                                                         *)
(*   panel (TxnLifecycle.js + Panel.qml action queue)                      *)
(*     -> engine propose (reads the installed config.json as its base)     *)
(*     -> relaunchctl commit (driver.rs run_commit)                        *)
(*     -> relaunchd (engine.rs prepare / authorize phases 1-3, store.rs)   *)
(*     -> panel fx.install -> queued `install-signed` (writes config.json) *)
(*                                                                         *)
(* Abstractions                                                            *)
(* - A list's content is a set of edits. Every action here is an          *)
(*   expanding edit (capture / import / set-exec): proposal =             *)
(*   base.content \cup {edit}. Reduce and Purge are left out of Model 1.   *)
(* - relaunchd verifies the base by generation only: a base whose gen is  *)
(*   not the committed one is treated as empty (verified_base). It signs  *)
(*   the PROPOSAL'S content, not base+diff.                                *)
(* - Panel cancel = resolve + SIGTERM of the helper (TxnLifecycle.cancel ->*)
(*   fx.terminate). The helper's exit reaches relaunchd later as a         *)
(*   NameOwnerChanged disconnect (invalidate_sender).                      *)
(* - polkit success and phase 3 (relock, recheck, publish_gen) are one    *)
(*   atomic step: phase 3 runs under the per-uid lock.                     *)
(* - The lease can expire at any time (180 s is long, but not unbounded). *)
(* - Timing is not modelled: any queued install-signed can run late.      *)
(*   In the real panel it runs late only if actionProc was already busy   *)
(*   (e.g. a `list --json`), or while its own process is still running.   *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS NONE,         \* a model value: compares unequal to any record
          Edits,        \* e.g. {"e1", "e2"}
          MaxAttempts,  \* bound on user actions
          MaxQueue      \* bound on actionProc's queue length

Doc(g, c) == [gen |-> g, content |-> c]
\* What a helper emitted, or what relaunchd answered: a tag and, for
\* "committed", the signed document.
Out(t, d) == [tag |-> t, doc |-> d]
NoOut == Out("none", Doc(0, {}))
Attempts == 1..MaxAttempts

VARIABLES
  store,          \* relaunchd's committed state: public.json gen + what it signed
  installed,      \* ~/.config/omarchy-relaunch/config.json (what the anchor boots)
  pending,        \* relaunchd's one slot for this uid: NONE or a txn record
  srv,            \* relaunchd authorize thread: [pc, att, result]
  ctl,            \* the relaunchctl helper of the current attempt
  disconnects,    \* helper exits not yet seen by relaunchd's disconnect watcher
  queue,          \* Panel actionProc FIFO: [kind |-> "install"|"list", doc]
  running,        \* the job actionProc is running now, or NONE
  attempt, committing, resolved, panelPc, editOf, lastOutcome,
  cancelled,      \* attempts the user cancelled
  committedAtts,  \* attempts whose change relaunchd committed
  signedAfterCancel

vars == <<store, installed, pending, srv, ctl, disconnects, queue, running, attempt,
          committing, resolved, panelPc, editOf, lastOutcome, cancelled,
          committedAtts, signedAfterCancel>>

CtlRunning == ctl.pc \in {"preparing", "await", "authorizing"}

Init ==
  /\ store = Doc(0, {})
  /\ installed = Doc(0, {})
  /\ pending = NONE
  /\ srv = [pc |-> "idle", att |-> 0, result |-> NoOut]
  /\ ctl = [pc |-> "none", att |-> 0, base |-> Doc(0, {}), content |-> {},
            decision |-> "none", out |-> NoOut]
  /\ disconnects = {}
  /\ queue = <<>>
  /\ running = NONE
  /\ attempt = 0
  /\ committing = FALSE
  /\ resolved = TRUE
  /\ panelPc = "idle"
  /\ editOf = [a \in Attempts |-> NONE]
  /\ lastOutcome = "none"
  /\ cancelled = {}
  /\ committedAtts = {}
  /\ signedAfterCancel = FALSE

(* ---------------------------- panel ----------------------------------- *)

\* Panel.run: with actionProc idle the first job starts at once
\* (startRequest); otherwise everything waits in the FIFO.
Enqueue(jobs) ==
  IF running = NONE /\ queue = <<>>
    THEN /\ running' = Head(jobs) /\ queue' = Tail(jobs)
    ELSE /\ queue' = queue \o jobs /\ UNCHANGED running

\* TxnLifecycle.start: refused while `committing`.
Start(e) ==
  /\ ~committing
  /\ attempt < MaxAttempts
  /\ attempt' = attempt + 1
  /\ editOf' = [editOf EXCEPT ![attempt + 1] = e]
  /\ committing' = TRUE
  /\ resolved' = FALSE
  /\ panelPc' = "proposing"
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, queue, running,
                 lastOutcome, cancelled, committedAtts, signedAfterCancel>>

\* The engine edit (propose / import / set-exec) reads config.json as its
\* base and builds the whole proposed list; proposeEnded spawns relaunchctl.
Propose ==
  /\ panelPc = "proposing"
  /\ ~resolved
  /\ ctl' = [pc |-> "preparing", att |-> attempt, base |-> installed,
             content |-> installed.content \cup {editOf[attempt]},
             decision |-> "none", out |-> NoOut]
  /\ panelPc' = "committing"
  /\ UNCHANGED <<store, installed, pending, srv, disconnects, queue, running, attempt,
                 committing, resolved, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

\* TxnLifecycle.authorize: only with a review up and no decision sent yet.
Authorize ==
  /\ panelPc = "review"
  /\ ~resolved
  /\ ctl.att = attempt /\ ctl.pc = "await" /\ ctl.decision = "none"
  /\ ctl' = [ctl EXCEPT !.decision = "authorize"]
  /\ panelPc' = "authorizing"
  /\ UNCHANGED <<store, installed, pending, srv, disconnects, queue, running, attempt,
                 committing, resolved, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

\* TxnLifecycle.cancel (button, Escape, panel closing): resolve, SIGTERM.
Cancel ==
  /\ committing /\ ~resolved
  /\ resolved' = TRUE
  /\ lastOutcome' = "cancelled"
  /\ cancelled' = cancelled \cup {attempt}
  /\ panelPc' = "idle"
  /\ IF CtlRunning /\ ctl.att = attempt
       THEN /\ ctl' = [ctl EXCEPT !.pc = "exited", !.out = Out("killed", Doc(0, {}))]
            /\ disconnects' = disconnects \cup {attempt}
       ELSE UNCHANGED <<ctl, disconnects>>
  /\ UNCHANGED <<store, installed, pending, srv, queue, running, attempt, committing,
                 editOf, committedAtts, signedAfterCancel>>

\* The panel reads the helper's events (commitLine). A `prepared` event puts
\* the review up; a final event resolves the attempt and, for `committed`,
\* queues install-signed (fx.install). Ignored once the attempt is resolved.
SeeReview ==
  /\ panelPc = "committing" /\ ~resolved
  /\ ctl.att = attempt /\ ctl.pc = "await"
  /\ panelPc' = "review"
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, queue, running,
                 attempt, committing, resolved, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

SeeEnd ==
  /\ ~resolved
  /\ ctl.att = attempt /\ ctl.pc = "exited"
  /\ resolved' = TRUE
  /\ panelPc' = "idle"
  /\ CASE ctl.out.tag = "committed" ->
            /\ lastOutcome' = "committed"
            /\ Enqueue(<<[kind |-> "install", doc |-> ctl.out.doc],
                          [kind |-> "list", doc |-> Doc(0, {})]>>)
       [] ctl.out.tag = "nothing" ->
            /\ lastOutcome' = "nothing" /\ UNCHANGED <<queue, running>>
       [] OTHER ->
            /\ lastOutcome' = "error" /\ UNCHANGED <<queue, running>>
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, attempt,
                 committing, editOf, cancelled, committedAtts,
                 signedAfterCancel>>

\* childEnded: ownership is released once resolved AND the helper is gone.
Reap ==
  /\ committing /\ resolved
  /\ ~(CtlRunning /\ ctl.att = attempt)
  /\ committing' = FALSE
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, queue, running,
                 attempt, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

\* Panel.run: anything (a refresh, a boot-flag change, fx.install) is queued
\* behind the running job. `list` (now a full window capture, 4748b47) can
\* take arbitrarily long: ListDone is just another step that may come late.
RequestList ==
  /\ Len(queue) < MaxQueue
  /\ Enqueue(<<[kind |-> "list", doc |-> Doc(0, {})]>>)
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects,
                 attempt, committing, resolved, panelPc, editOf, lastOutcome,
                 cancelled, committedAtts, signedAfterCancel>>

\* settle(): the next queued job starts once the running one has finished.
StartJob ==
  /\ running = NONE /\ queue /= <<>>
  /\ running' = Head(queue)
  /\ queue' = Tail(queue)
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, attempt,
                 committing, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

\* The job ends. install-signed writes config.json byte for byte (it checks
\* the envelope's shape, not the generation); list writes nothing.
FinishJob ==
  /\ running /= NONE
  /\ installed' = IF running.kind = "install" THEN running.doc ELSE installed
  /\ running' = NONE
  /\ UNCHANGED <<store, pending, srv, ctl, disconnects, queue, attempt,
                 committing, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

(* ------------------------- relaunchctl + relaunchd -------------------- *)

\* run_commit -> Prepare. Busy if the slot is held; empty diff -> nothing.
Prepare ==
  /\ ctl.pc = "preparing"
  /\ IF pending /= NONE
       THEN /\ ctl' = [ctl EXCEPT !.pc = "exited", !.out = Out("busy", Doc(0, {}))]
            /\ UNCHANGED pending
       ELSE LET baseC == IF ctl.base.gen = store.gen THEN ctl.base.content ELSE {}
            IN IF ctl.content = baseC
                 THEN /\ ctl' = [ctl EXCEPT !.pc = "exited", !.out = Out("nothing", Doc(0, {}))]
                      /\ UNCHANGED pending
                 ELSE /\ pending' = [att |-> ctl.att, baseGen |-> store.gen,
                                     content |-> ctl.content, st |-> "Prepared"]
                      /\ ctl' = [ctl EXCEPT !.pc = "await"]
  /\ UNCHANGED <<store, installed, srv, disconnects, queue, running, attempt, committing,
                 resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

\* The decision arrives; Authorize phase 1 claims the txn under the lock.
AuthorizePhase1 ==
  /\ ctl.pc = "await" /\ ctl.decision = "authorize"
  /\ srv.pc = "idle"
  /\ IF pending /= NONE /\ pending.att = ctl.att /\ pending.st = "Prepared"
       THEN /\ pending' = [pending EXCEPT !.st = "Authorizing"]
            /\ srv' = [pc |-> "challenge", att |-> ctl.att, result |-> NoOut]
            /\ ctl' = [ctl EXCEPT !.pc = "authorizing"]
       ELSE /\ ctl' = [ctl EXCEPT !.pc = "exited", !.out = Out("stale", Doc(0, {}))]
            /\ UNCHANGED <<pending, srv>>
  /\ UNCHANGED <<store, installed, disconnects, queue, running, attempt, committing,
                 resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

\* polkit answers. Success runs phase 3 atomically: the txn must still be
\* this one, Authorizing, and the committed gen still its base gen.
PolkitDone(ok) ==
  /\ srv.pc = "challenge"
  /\ LET mine == pending /= NONE /\ pending.att = srv.att
     IN IF ok /\ mine /\ pending.st = "Authorizing" /\ store.gen = pending.baseGen
          THEN /\ store' = Doc(store.gen + 1, pending.content)
               /\ pending' = NONE
               /\ srv' = [srv EXCEPT !.pc = "replied", !.result = Out("committed", store')]
               /\ committedAtts' = committedAtts \cup {srv.att}
               /\ signedAfterCancel' = (signedAfterCancel \/ srv.att \in cancelled)
          ELSE /\ pending' = IF mine THEN NONE ELSE pending
               /\ srv' = [srv EXCEPT !.pc = "replied", !.result = Out("err", Doc(0, {}))]
               /\ UNCHANGED <<store, committedAtts, signedAfterCancel>>
  /\ UNCHANGED <<installed, ctl, disconnects, queue, running, attempt, committing,
                 resolved, panelPc, editOf, lastOutcome, cancelled>>

\* The helper gets the reply and emits it (committed / error), then exits.
\* A helper already killed never hears it.
CtlReply ==
  /\ srv.pc = "replied"
  /\ IF ctl.pc = "authorizing" /\ ctl.att = srv.att
       THEN ctl' = [ctl EXCEPT !.pc = "exited", !.out = srv.result]
       ELSE UNCHANGED ctl
  /\ srv' = [srv EXCEPT !.pc = "idle", !.result = NoOut]
  /\ UNCHANGED <<store, installed, pending, disconnects, queue, running, attempt,
                 committing, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

\* NameOwnerChanged reaches relaunchd: invalidate_sender drops that
\* helper's txn and cancels its polkit check, if still in flight.
Disconnect(a) ==
  /\ a \in disconnects
  /\ disconnects' = disconnects \ {a}
  /\ pending' = IF pending /= NONE /\ pending.att = a THEN NONE ELSE pending
  /\ srv' = IF srv.pc = "challenge" /\ srv.att = a
              THEN [srv EXCEPT !.pc = "replied", !.result = Out("err", Doc(0, {}))]
              ELSE srv
  /\ UNCHANGED <<store, installed, ctl, queue, running, attempt, committing, resolved,
                 panelPc, editOf, lastOutcome, cancelled, committedAtts,
                 signedAfterCancel>>

\* The lease runs out.
Expire ==
  /\ pending /= NONE
  /\ pending' = NONE
  /\ UNCHANGED <<store, installed, srv, ctl, disconnects, queue, running, attempt,
                 committing, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel>>

Next ==
  \/ \E e \in Edits : Start(e)
  \/ Propose \/ Authorize \/ Cancel \/ SeeReview \/ SeeEnd \/ Reap
  \/ RequestList \/ StartJob \/ FinishJob
  \/ Prepare \/ AuthorizePhase1 \/ \E ok \in BOOLEAN : PolkitDone(ok)
  \/ CtlReply \/ \E a \in Attempts : Disconnect(a) \/ Expire

Spec == Init /\ [][Next]_vars

(* ---------------------------- properties ------------------------------ *)

\* Lead A: an edit relaunchd committed, and the user was not told was
\* cancelled, is never lost from the committed list. (A cancelled attempt
\* that commits anyway is lead B; losing it later matches what the user
\* asked for.)
NoLostUpdate == {editOf[a] : a \in committedAtts \ cancelled} \subseteq store.content

\* Lead B (spec 5.2): nothing is signed for an attempt the user cancelled.
NoSignAfterCancel == ~signedAfterCancel

\* Lead B, as the user sees it: once everything has settled, the boot list
\* the anchor will read is the committed one, unless the panel said "error".
Settled == ~committing /\ queue = <<>> /\ running = NONE /\ srv.pc = "idle" /\ disconnects = {}
           /\ ~CtlRunning
InstalledMatchesCommitted ==
  Settled => (installed.gen = store.gen \/ lastOutcome = "error")

\* Sanity.
InstalledNeverAhead == installed.gen <= store.gen
OneTxn == pending /= NONE => pending.st \in {"Prepared", "Authorizing"}
GenMonotone == [][store.gen' >= store.gen]_store
=============================================================================
