--------------------------- MODULE RelaunchAuthority ---------------------------
(***************************************************************************)
(* Model 2: relaunchd's per-uid authority, at the code's own atomicity.   *)
(* Several bus connections of one user call Prepare, Authorize, Reduce,   *)
(* Purge; connections disconnect; leases expire; relaunchd crashes.       *)
(*                                                                         *)
(* Action -> code (core/crates/relaunchd/src)                              *)
(*   Prepare        engine.rs Engine::prepare (one lock hold)              *)
(*   AuthPhase1     engine.rs Engine::authorize, phase 1 (lock)            *)
(*   AuthAnswer     the polkit check returns (phase 2, NO lock)            *)
(*   AuthDenied     authorize: a false/failed answer -> Engine::invalidate *)
(*   AuthPhase3     authorize phase 3 + commit (lock held through          *)
(*                  store.publish_gen, engine.rs commit)                   *)
(*   Reduce         engine.rs Engine::reduce (one lock hold, commit inside)*)
(*   PurgeStart     engine.rs Engine::purge, first lock hold               *)
(*   PurgeAnswer    the purge polkit check returns (NO lock)               *)
(*   PurgeFinish    purge, second lock hold + store.rs Store::purge        *)
(*   Leave          a client process exits (its bus name goes)             *)
(*   Watch          main.rs run_disconnect_watcher sees NameOwnerChanged,  *)
(*                  then spawn_blocking(invalidate_sender): a later step   *)
(*   Expire         txn.rs expired_at: the 180 s lease runs out            *)
(*   PurgeDeadline  engine.rs PURGE_DEADLINE: a check's record goes stale  *)
(*   Crash          relaunchd exits or dies: memory is lost, store kept    *)
(*                                                                         *)
(* Abstractions                                                            *)
(* - A list is a set of apps; a proposal is any set. Reduce drops one app *)
(*   from the current, verified list (a stale base is refused by the      *)
(*   signature/generation check and changes nothing, so it is left out).  *)
(* - The store's writes are single renames (store.rs write_public_durable,*)
(*   Store::purge's tombstone rename), so each store change is atomic.    *)
(*   Enrollment's two writes are covered by ensure_enrolled's recovery of *)
(*   a key-only state and are not modelled.                               *)
(* - The cancellation Reduce/Disconnect fires for a polkit check only     *)
(*   makes that check answer "no" sooner; the answer is free here anyway. *)
(* - One transaction per connection at a time: a txid is named by its     *)
(*   connection (the panel runs one helper per change).                    *)
(* - Bus unique names are never reused: a disconnected conn is gone.      *)
(* Bug: a CONSTANT that switches on one known bug, for the mutation runs. *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS NONE, Conns, Apps, MaxGen, MaxEnroll, MaxCrashes, Bug

VARIABLES
  store,      \* [eid |-> 0 (not enrolled) or an enrollment, gen, content]
  enrolls,    \* enrollments made so far (eids are fresh)
  pending,    \* the uid's one slot: NONE or [conn, baseGen, baseEid, content, st, exp]
  purgeRec,   \* the open Purge check's record: NONE or [conn, old]
  az,         \* per conn: the Authorize call: "idle" | "challenge" | "yes" | "no"
  pz,         \* per conn: the Purge call:     "idle" | "challenge" | "yes" | "no"
  gone,       \* conns whose process has left the bus
  watched,    \* gone conns the disconnect watcher has invalidated
  crashes,
  \* history flags, for the invariants
  staleCommit,      \* signed over a store that moved since Prepare
  askedForStale,    \* a credential was asked for a change already stale
  commitForGone,    \* signed a change whose connection had left
  commitAfterWatch, \* ... after the watcher had invalidated it
  purgeForGone,     \* deleted the key for a connection that had left
  purgeAfterWatch,  \* ... after the watcher had invalidated it
  staleRefused,     \* phase 3 refused a change because the store moved
  reduceOverOther   \* a Reduce committed while another conn's change waited

vars == <<store, enrolls, pending, purgeRec, az, pz, gone, watched, crashes, staleCommit,
          askedForStale, commitForGone, commitAfterWatch, purgeForGone, purgeAfterWatch,
          staleRefused, reduceOverOther>>
flags == <<staleCommit, askedForStale, commitForGone, commitAfterWatch, purgeForGone,
           purgeAfterWatch, staleRefused, reduceOverOther>>

Init ==
  /\ store = [eid |-> 0, gen |-> 0, content |-> {}]
  /\ enrolls = 0
  /\ pending = NONE
  /\ purgeRec = NONE
  /\ az = [c \in Conns |-> "idle"]
  /\ pz = [c \in Conns |-> "idle"]
  /\ gone = {} /\ watched = {}
  /\ crashes = 0
  /\ staleCommit = FALSE /\ askedForStale = FALSE /\ commitForGone = FALSE
  /\ commitAfterWatch = FALSE /\ purgeAfterWatch = FALSE
  /\ purgeForGone = FALSE /\ staleRefused = FALSE /\ reduceOverOther = FALSE

Live(c) == c \notin gone
Current(p) == p.baseGen = store.gen /\ p.baseEid = store.eid
Mine(c) == pending /= NONE /\ pending.conn = c

\* commit (engine.rs commit): enrol on first use, then publish gen + 1.
Commit(content) ==
  IF store.eid = 0
    THEN /\ enrolls' = enrolls + 1
         /\ store' = [eid |-> enrolls + 1, gen |-> 1, content |-> content]
    ELSE /\ store' = [store EXCEPT !.gen = store.gen + 1, !.content = content]
         /\ UNCHANGED enrolls
CanCommit == store.gen < MaxGen /\ (store.eid = 0 => enrolls < MaxEnroll)

(* ------------------------------ Prepare -------------------------------- *)
Prepare(c, s) ==
  /\ Live(c) /\ az[c] = "idle" /\ (~Mine(c) \/ (pending /= NONE /\ pending.exp))
  /\ IF pending /= NONE /\ ~pending.exp
       THEN UNCHANGED pending                                  \* Busy
       ELSE IF s = (IF store.eid = 0 THEN {} ELSE store.content)
         THEN pending' = NONE                                  \* empty diff
         ELSE pending' = [conn |-> c, baseGen |-> store.gen, baseEid |-> store.eid,
                          content |-> s, st |-> "Prepared", exp |-> FALSE]
  /\ UNCHANGED <<store, enrolls, purgeRec, az, pz, gone, watched, crashes, flags>>

(* ----------------------------- Authorize ------------------------------- *)
AuthPhase1(c) ==
  /\ Live(c) /\ az[c] = "idle" /\ Mine(c) /\ pending.st = "Prepared"
  /\ IF pending.exp
       THEN /\ pending' = NONE /\ UNCHANGED <<az, askedForStale>>       \* Stale
       ELSE IF ~Current(pending) /\ Bug /= "noPhase1Check"
         THEN /\ pending' = NONE /\ UNCHANGED <<az, askedForStale>>     \* Stale
         ELSE /\ pending' = [pending EXCEPT !.st = "Authorizing"]
              /\ az' = [az EXCEPT ![c] = "challenge"]
              /\ askedForStale' = (askedForStale \/ ~Current(pending))
  /\ UNCHANGED <<store, enrolls, purgeRec, pz, gone, watched, crashes, staleCommit,
                 commitForGone, commitAfterWatch, purgeForGone, purgeAfterWatch,
                 staleRefused, reduceOverOther>>

\* polkit answers; a gone caller's check may still answer either way.
AuthAnswer(c, ok) ==
  /\ az[c] = "challenge"
  /\ az' = [az EXCEPT ![c] = IF ok THEN "yes" ELSE "no"]
  /\ UNCHANGED <<store, enrolls, pending, purgeRec, pz, gone, watched, crashes, flags>>

AuthDenied(c) ==
  /\ az[c] = "no"
  /\ pending' = IF Mine(c) THEN NONE ELSE pending
  /\ az' = [az EXCEPT ![c] = "idle"]
  /\ UNCHANGED <<store, enrolls, purgeRec, pz, gone, watched, crashes, flags>>

AuthPhase3(c) ==
  /\ az[c] = "yes"
  /\ az' = [az EXCEPT ![c] = "idle"]
  /\ IF Mine(c) /\ pending.st = "Authorizing" /\ ~pending.exp
       THEN /\ pending' = NONE
            /\ IF (Current(pending) \/ Bug = "noPhase3Check") /\ CanCommit
                 THEN /\ Commit(pending.content)
                      /\ staleCommit' = (staleCommit \/ ~Current(pending))
                      /\ commitForGone' = (commitForGone \/ c \in gone)
                      /\ commitAfterWatch' = (commitAfterWatch \/ c \in watched)
                      /\ UNCHANGED staleRefused
                 ELSE /\ UNCHANGED <<store, enrolls, staleCommit, commitForGone, commitAfterWatch>>
                      /\ staleRefused' = (staleRefused \/ ~Current(pending))
       ELSE /\ pending' = IF Mine(c) THEN NONE ELSE pending
            /\ UNCHANGED <<store, enrolls, staleCommit, commitForGone, commitAfterWatch,
                           staleRefused>>
  /\ UNCHANGED <<purgeRec, pz, gone, watched, crashes, askedForStale, purgeForGone, purgeAfterWatch,
                 reduceOverOther>>

(* ------------------------------- Reduce -------------------------------- *)
Reduce(c, a) ==
  /\ Live(c) /\ store.eid /= 0 /\ a \in store.content /\ CanCommit
  /\ Commit(store.content \ {a})
  /\ pending' = IF Mine(c) THEN NONE ELSE pending
  /\ reduceOverOther' = (reduceOverOther \/ (pending /= NONE /\ ~Mine(c)))
  /\ UNCHANGED <<purgeRec, az, pz, gone, watched, crashes, staleCommit, askedForStale,
                 commitForGone, commitAfterWatch, purgeForGone, purgeAfterWatch, staleRefused>>

(* ------------------------------- Purge --------------------------------- *)
PurgeStart(c) ==
  /\ Live(c) /\ pz[c] = "idle"
  /\ (purgeRec = NONE \/ (purgeRec /= NONE /\ purgeRec.old))
  /\ purgeRec' = [conn |-> c, old |-> FALSE]
  /\ pz' = [pz EXCEPT ![c] = "challenge"]
  /\ UNCHANGED <<store, enrolls, pending, az, gone, watched, crashes, flags>>

PurgeAnswer(c, ok) ==
  /\ pz[c] = "challenge"
  /\ pz' = [pz EXCEPT ![c] = IF ok THEN "yes" ELSE "no"]
  /\ UNCHANGED <<store, enrolls, pending, purgeRec, az, gone, watched, crashes, flags>>

PurgeFinish(c) ==
  /\ pz[c] \in {"yes", "no"}
  /\ pz' = [pz EXCEPT ![c] = "idle"]
  /\ LET ours == purgeRec /= NONE /\ purgeRec.conn = c
     IN /\ purgeRec' = IF ours THEN NONE ELSE purgeRec
        /\ IF pz[c] = "yes" /\ (ours \/ Bug = "purgeIgnoresRecord")
             THEN /\ pending' = NONE
                  /\ store' = [eid |-> 0, gen |-> 0, content |-> {}]
                  /\ purgeForGone' = (purgeForGone \/ c \in gone)
                  /\ purgeAfterWatch' = (purgeAfterWatch \/ c \in watched)
             ELSE UNCHANGED <<pending, store, purgeForGone, purgeAfterWatch>>
  /\ UNCHANGED <<enrolls, az, gone, watched, crashes, staleCommit, askedForStale,
                 commitForGone, commitAfterWatch, staleRefused, reduceOverOther>>

(* ---------------------------- environment ------------------------------ *)
Leave(c) ==
  /\ Live(c)
  /\ gone' = gone \cup {c}
  /\ UNCHANGED <<store, enrolls, pending, purgeRec, az, pz, watched, crashes, flags>>

Watch(c) ==
  /\ c \in gone \ watched
  /\ watched' = watched \cup {c}
  /\ IF Bug = "disconnectKeepsTxn" THEN UNCHANGED pending
     ELSE pending' = IF Mine(c) THEN NONE ELSE pending
  /\ purgeRec' = IF purgeRec /= NONE /\ purgeRec.conn = c THEN NONE ELSE purgeRec
  /\ UNCHANGED <<store, enrolls, az, pz, gone, crashes, flags>>

Expire ==
  /\ pending /= NONE /\ ~pending.exp
  /\ pending' = [pending EXCEPT !.exp = TRUE]
  /\ UNCHANGED <<store, enrolls, purgeRec, az, pz, gone, watched, crashes, flags>>

PurgeDeadline ==
  /\ purgeRec /= NONE /\ ~purgeRec.old
  /\ purgeRec' = [purgeRec EXCEPT !.old = TRUE]
  /\ UNCHANGED <<store, enrolls, pending, az, pz, gone, watched, crashes, flags>>

\* relaunchd dies: in-memory state and every call in flight are lost (each
\* caller gets an error); public.json and the key survive. Its connections
\* stay, the next call re-activates it.
Crash ==
  /\ crashes < MaxCrashes
  /\ crashes' = crashes + 1
  /\ pending' = NONE /\ purgeRec' = NONE
  /\ az' = [c \in Conns |-> "idle"] /\ pz' = [c \in Conns |-> "idle"]
  /\ UNCHANGED <<store, enrolls, gone, watched, flags>>

Next ==
  \/ \E c \in Conns :
       \/ \E s \in SUBSET Apps : Prepare(c, s)
       \/ AuthPhase1(c) \/ AuthDenied(c) \/ AuthPhase3(c)
       \/ \E ok \in BOOLEAN : AuthAnswer(c, ok) \/ PurgeAnswer(c, ok)
       \/ \E a \in Apps : Reduce(c, a)
       \/ PurgeStart(c) \/ PurgeFinish(c) \/ Leave(c) \/ Watch(c)
  \/ Expire \/ PurgeDeadline \/ Crash

Spec == Init /\ [][Next]_vars

(* ------------------------------ invariants ----------------------------- *)
\* A change is signed only over the list it was reviewed against: no
\* removal, commit or purge since its Prepare is overwritten.
NoLostUpdate == ~staleCommit
\* Nobody is asked for a credential for a change that can no longer commit.
NoPromptForStale == ~askedForStale
\* Once relaunchd has seen a connection leave, nothing is signed or
\* deleted on its behalf. (Before it has seen it, a check that already
\* answered can still finish: Reachable_CommitForGone, the documented
\* T1 window of RelaunchTxnFixed.tla.)
NoCommitAfterWatch == ~commitAfterWatch
NoPurgeAfterWatch == ~purgeAfterWatch
\* One change at a time, and it belongs to a live connection unless its
\* lease or the disconnect watcher has yet to clear it.
OneSlot == pending /= NONE => pending.st \in {"Prepared", "Authorizing"}
PendingIsLive == pending /= NONE => pending.conn \notin watched
\* Within one enrollment the generation only rises; a purge ends it.
GenMonotone == [][store'.eid = store.eid => store'.gen >= store.gen]_store
EnrollFresh == store.eid <= enrolls

(* ----------------- sanity: each must be VIOLATED ----------------------- *)
Reachable_Committed == store.gen < 1
Reachable_SecondCommit == store.gen < 2
Reachable_Authorizing == ~(pending /= NONE /\ pending.st = "Authorizing")
Reachable_StaleRefused == ~staleRefused
Reachable_ReduceOverOther == ~reduceOverOther
Reachable_Reenrolled == enrolls < 2
Reachable_GoneWhileChallenged == ~(\E c \in gone : az[c] = "challenge" \/ pz[c] = "challenge")
Reachable_StalePurgeRecord == ~(purgeRec /= NONE /\ purgeRec.old)
Reachable_CommitForGone == ~commitForGone
Reachable_PurgeForGone == ~purgeForGone
================================================================================
