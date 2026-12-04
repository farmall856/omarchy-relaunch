------------------------------ MODULE RelaunchTxnFixed ------------------------------
(***************************************************************************)
(* Model 1, FIXED (fix/txn-races) plus Crash and Restore.                 *)
(* Changes from RelaunchTxn.tla:                                           *)
(* - engine gate: an edit on a base behind relaunchd's gen is refused.    *)
(* - Cancel after Authorize only asks; the helper runs to its outcome.    *)
(* - `committing` is released only after install-signed finishes.        *)
(* - Crash: quickshell dies; queue, helper and panel state are lost.      *)
(*   The attempt in flight is the one consciously lost (lostAtts).        *)
(* - Restore: propose --restore signs config.json's list forward.         *)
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
          MaxQueue,     \* bound on actionProc's queue length
          MaxCrashes,   \* bound on quickshell crashes
          TimingT1      \* see Start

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
  signedAfterCancel,
  cancelAsked,    \* a cancel after Authorize: the outcome decides
  installing,     \* this attempt's install-signed has not finished
  crashes,
  lostAtts        \* attempts in flight when quickshell crashed

vars == <<store, installed, pending, srv, ctl, disconnects, queue, running, attempt,
          committing, resolved, panelPc, editOf, lastOutcome, cancelled,
          committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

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
  /\ cancelAsked = FALSE
  /\ installing = FALSE
  /\ crashes = 0
  /\ lostAtts = {}

(* ---------------------------- panel ----------------------------------- *)

\* Panel.run: with actionProc idle the first job starts at once
\* (startRequest); otherwise everything waits in the FIFO.
Enqueue(jobs) ==
  IF running = NONE /\ queue = <<>>
    THEN /\ running' = Head(jobs) /\ queue' = Tail(jobs)
    ELSE /\ queue' = queue \o jobs /\ UNCHANGED running

\* TxnLifecycle.start: refused while `committing`.
\* Timing assumption T1 (TimingT1 = TRUE): a crashed shell's helper exits
\* with it, and relaunchd sees that disconnect (milliseconds, cancelling its
\* polkit check) before a restarted shell's first change (seconds). With
\* TimingT1 = FALSE, TLC finds the residual: polkit answers in that gap,
\* and a new edit gated before the commit signs over the lost change.
Start(e) ==
  /\ TimingT1 => disconnects = {}
  /\ ~committing
  /\ attempt < MaxAttempts
  /\ attempt' = attempt + 1
  /\ editOf' = [editOf EXCEPT ![attempt + 1] = e]
  /\ committing' = TRUE
  /\ resolved' = FALSE
  /\ panelPc' = "proposing"
  /\ cancelAsked' = FALSE
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, queue, running,
                 lastOutcome, cancelled, committedAtts, signedAfterCancel, installing, crashes, lostAtts>>

\* The engine edit (propose / import / set-exec) reads config.json as its
\* base and builds the whole proposed list; proposeEnded spawns relaunchctl.
\* FIXED: require_current refuses an edit while config.json is behind
\* relaunchd (committed_gen > 0 and different). propose --restore is allowed
\* only then, and proposes config.json's own list.
OutOfDate == store.gen > 0 /\ installed.gen /= store.gen
Propose ==
  /\ panelPc = "proposing"
  /\ ~resolved
  /\ LET restore == editOf[attempt] = "restore"
     IN IF (restore /\ ~OutOfDate) \/ (~restore /\ OutOfDate)
          THEN /\ resolved' = TRUE
               /\ lastOutcome' = "error"
               /\ panelPc' = "idle"
               /\ UNCHANGED ctl
          ELSE /\ ctl' = [pc |-> "preparing", att |-> attempt, base |-> installed,
                          content |-> IF restore THEN installed.content
                                      ELSE installed.content \cup {editOf[attempt]},
                          decision |-> "none", out |-> NoOut]
               /\ panelPc' = "committing"
               /\ UNCHANGED <<resolved, lastOutcome>>
  /\ UNCHANGED <<store, installed, pending, srv, disconnects, queue, running, attempt,
                 committing, editOf, cancelled,
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

\* TxnLifecycle.authorize: only with a review up and no decision sent yet.
Authorize ==
  /\ panelPc = "review"
  /\ ~resolved
  /\ ctl.att = attempt /\ ctl.pc = "await" /\ ctl.decision = "none"
  /\ ctl' = [ctl EXCEPT !.decision = "authorize"]
  /\ panelPc' = "authorizing"
  /\ UNCHANGED <<store, installed, pending, srv, disconnects, queue, running, attempt,
                 committing, resolved, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

\* TxnLifecycle.cancel (button, Escape, panel closing): resolve, SIGTERM.
\* FIXED: after Authorize was sent, Cancel only asks (cancelAsked).
CancelAsk ==
  /\ committing /\ ~resolved /\ panelPc = "authorizing" /\ ~cancelAsked
  /\ cancelAsked' = TRUE
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, queue, running,
                 attempt, committing, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel, installing, crashes, lostAtts>>

Cancel ==
  /\ committing /\ ~resolved /\ panelPc /= "authorizing"
  /\ resolved' = TRUE
  /\ lastOutcome' = "cancelled"
  /\ cancelled' = cancelled \cup {attempt}
  /\ panelPc' = "idle"
  /\ IF CtlRunning /\ ctl.att = attempt
       THEN /\ ctl' = [ctl EXCEPT !.pc = "exited", !.out = Out("killed", Doc(0, {}))]
            /\ disconnects' = disconnects \cup {attempt}
       ELSE UNCHANGED <<ctl, disconnects>>
  /\ UNCHANGED <<store, installed, pending, srv, queue, running, attempt, committing,
                 editOf, committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

\* The panel reads the helper's events (commitLine). A `prepared` event puts
\* the review up; a final event resolves the attempt and, for `committed`,
\* queues install-signed (fx.install). Ignored once the attempt is resolved.
SeeReview ==
  /\ panelPc = "committing" /\ ~resolved
  /\ ctl.att = attempt /\ ctl.pc = "await"
  /\ panelPc' = "review"
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, queue, running,
                 attempt, committing, resolved, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

SeeEnd ==
  /\ ~resolved
  /\ ctl.att = attempt /\ ctl.pc = "exited"
  /\ resolved' = TRUE
  /\ panelPc' = "idle"
  /\ CASE ctl.out.tag = "committed" ->
            /\ lastOutcome' = "committed"
            /\ installing' = TRUE
            /\ Enqueue(<<[kind |-> "install", doc |-> ctl.out.doc],
                          [kind |-> "list", doc |-> Doc(0, {})]>>)
            /\ UNCHANGED cancelled
       [] ctl.out.tag = "nothing" ->
            /\ lastOutcome' = "nothing" /\ UNCHANGED <<queue, running, installing, cancelled>>
       [] cancelAsked ->
            \* nothing signed: the cancel the user asked for is what happened
            /\ lastOutcome' = "cancelled" /\ cancelled' = cancelled \cup {attempt}
            /\ UNCHANGED <<queue, running, installing>>
       [] OTHER ->
            /\ lastOutcome' = "error" /\ UNCHANGED <<queue, running, installing, cancelled>>
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, attempt,
                 committing, editOf, committedAtts,
                 signedAfterCancel, cancelAsked, crashes, lostAtts>>

\* childEnded: ownership is released once resolved AND the helper is gone.
Reap ==
  /\ committing /\ resolved /\ ~installing
  /\ ~(CtlRunning /\ ctl.att = attempt)
  /\ committing' = FALSE
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, queue, running,
                 attempt, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

\* Panel.run: anything (a refresh, a boot-flag change, fx.install) is queued
\* behind the running job. `list` (now a full window capture, 4748b47) can
\* take arbitrarily long: ListDone is just another step that may come late.
RequestList ==
  /\ Len(queue) < MaxQueue
  /\ Enqueue(<<[kind |-> "list", doc |-> Doc(0, {})]>>)
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects,
                 attempt, committing, resolved, panelPc, editOf, lastOutcome,
                 cancelled, committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

\* settle(): the next queued job starts once the running one has finished.
StartJob ==
  /\ running = NONE /\ queue /= <<>>
  /\ running' = Head(queue)
  /\ queue' = Tail(queue)
  /\ UNCHANGED <<store, installed, pending, srv, ctl, disconnects, attempt,
                 committing, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

\* The job ends. install-signed writes config.json byte for byte (it checks
\* the envelope's shape, not the generation); list writes nothing.
FinishJob ==
  /\ running /= NONE
  /\ installed' = IF running.kind = "install" THEN running.doc ELSE installed
  /\ installing' = IF running.kind = "install" THEN FALSE ELSE installing
  /\ running' = NONE
  /\ UNCHANGED <<store, pending, srv, ctl, disconnects, queue, attempt,
                 committing, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel, cancelAsked, crashes, lostAtts>>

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
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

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
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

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
                 resolved, panelPc, editOf, lastOutcome, cancelled,
                 cancelAsked, installing, crashes, lostAtts>>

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
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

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
                 signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

\* The lease runs out.
Expire ==
  /\ pending /= NONE
  /\ pending' = NONE
  /\ UNCHANGED <<store, installed, srv, ctl, disconnects, queue, running, attempt,
                 committing, resolved, panelPc, editOf, lastOutcome, cancelled,
                 committedAtts, signedAfterCancel, cancelAsked, installing, crashes, lostAtts>>

(* ------------------------------ crash --------------------------------- *)

\* quickshell dies (or restarts): the panel's state, its action queue and its
\* helper go. install-signed is atomic, so a running one either finished
\* (FinishJob) or wrote nothing. The attempt in flight, if its list was not
\* yet installed, is the one consciously lost.
Crash ==
  /\ crashes < MaxCrashes
  /\ crashes' = crashes + 1
  /\ lostAtts' = IF committing /\ ~(resolved /\ ~installing)
                   THEN lostAtts \cup {attempt} ELSE lostAtts
  /\ queue' = <<>> /\ running' = NONE
  /\ committing' = FALSE /\ resolved' = TRUE /\ panelPc' = "idle"
  /\ installing' = FALSE /\ cancelAsked' = FALSE
  /\ lastOutcome' = "crashed"
  /\ IF CtlRunning
       THEN /\ ctl' = [ctl EXCEPT !.pc = "exited", !.out = Out("killed", Doc(0, {}))]
            /\ disconnects' = disconnects \cup {ctl.att}
       ELSE UNCHANGED <<ctl, disconnects>>
  /\ UNCHANGED <<store, installed, pending, srv, attempt, editOf, cancelled,
                 committedAtts, signedAfterCancel>>

Next ==
  \/ \E e \in Edits \cup {"restore"} : Start(e)
  \/ Propose \/ Authorize \/ CancelAsk \/ Cancel \/ SeeReview \/ SeeEnd \/ Reap \/ Crash
  \/ RequestList \/ StartJob \/ FinishJob
  \/ Prepare \/ AuthorizePhase1 \/ \E ok \in BOOLEAN : PolkitDone(ok)
  \/ CtlReply \/ \E a \in Attempts : Disconnect(a) \/ Expire

Spec == Init /\ [][Next]_vars

(* ---------------------------- properties ------------------------------ *)

\* Lead A: an edit relaunchd committed, and the user was not told was
\* cancelled, is never lost from the committed list. (A cancelled attempt
\* that commits anyway is lead B; losing it later matches what the user
\* asked for.)
\* FIXED model: modulo the attempts in flight at a crash (lostAtts), which
\* the user is told about and recovers from with Restore.
NoLostUpdate ==
  {editOf[a] : a \in committedAtts \ (cancelled \cup lostAtts)} \cap Edits \subseteq store.content

\* Lead B (spec 5.2): nothing is signed for an attempt the user cancelled.
NoSignAfterCancel == ~signedAfterCancel

\* Lead B, as the user sees it: once everything has settled, the boot list
\* the anchor will read is the committed one, unless the panel said "error".
Settled == ~committing /\ queue = <<>> /\ running = NONE /\ srv.pc = "idle" /\ disconnects = {}
           /\ ~CtlRunning
\* Without a crash, a settled list is the committed one unless the panel
\* said "error". After a crash it is out of date (and shown so) until a
\* change commits; every committed change, a Restore included, leaves the
\* installed list current once settled.
InstalledMatchesCommitted ==
  Settled /\ crashes = 0 => (installed.gen = store.gen \/ lastOutcome = "error")
CommittedIsInstalled ==
  Settled /\ lastOutcome = "committed" => installed.gen = store.gen
\* The lost change is never overwritten silently: the engine refuses every
\* edit while the list is out of date, so the only change that can replace
\* the lost list is a Restore, which the user chose after being told.
LossOnlyByRestore ==
  \A a \in lostAtts \cap committedAtts :
    editOf[a] \in store.content
    \/ \E r \in committedAtts : editOf[r] = "restore"
\* Restore is reachable and works: this must be VIOLATED (a witness trace).
NoRecoveryAfterCrash ==
  ~(crashes > 0 /\ lostAtts /= {} /\ Settled /\ lastOutcome = "committed"
    /\ \E a \in Attempts : editOf[a] = "restore" /\ a \in committedAtts)

\* Sanity.
InstalledNeverAhead == installed.gen <= store.gen
OneTxn == pending /= NONE => pending.st \in {"Prepared", "Authorizing"}
GenMonotone == [][store.gen' >= store.gen]_store
=============================================================================
