---------------------------- MODULE BootCorrelate ----------------------------
(* How boot (relaunch-anchor src/boot.rs) decides which window is a launch's.

   Windows open before boot (Pre) belong to processes that predate it. During
   boot, windows of the pinned class may appear (New): each belongs to one
   launch's process or to a stranger. Boot reads the window list before the
   first launch, retrying a failed read; once a read succeeds, every window it
   lists is known and never taken. If no read succeeds, a launch takes only a
   window whose pid is its own. A taken window joins known.

   One class throughout: every window here is of the pinned class, which is
   the case where taking the wrong one can happen.

   Bug: a CONSTANT that switches on one known bug, for the mutation runs.
     "noBaseline"  - a failed first read is taken as "no windows" and matching
                     stays by class (the code before the B3 fix)
     "knownStale"  - a taken window is not added to known *)
EXTENDS Naturals, FiniteSets

CONSTANTS NONE, Pre, New, Launches, MaxFails, Bug

Owners == Launches \cup {"stranger", "old"}

VARIABLES phase, fails, known, byPid, open, owner, claim, moved

vars == <<phase, fails, known, byPid, open, owner, claim, moved>>

Init ==
  /\ phase = "before"
  /\ fails = 0
  /\ known = {}
  /\ byPid = FALSE
  /\ open = Pre
  /\ owner \in {f \in [Pre \cup New -> Owners] :
                  /\ \A w \in Pre : f[w] = "old"
                  /\ \A w \in New : f[w] /= "old"}
  /\ claim = [l \in Launches |-> NONE]
  /\ moved = {}

ReadFails ==
  /\ phase = "before"
  /\ fails < MaxFails
  /\ fails' = fails + 1
  /\ UNCHANGED <<phase, known, byPid, open, owner, claim, moved>>

ReadSucceeds ==
  /\ phase = "before"
  /\ phase' = "running"
  /\ known' = open
  /\ UNCHANGED <<fails, byPid, open, owner, claim, moved>>

GiveUp ==
  /\ phase = "before"
  /\ IF Bug = "noBaseline" THEN fails >= 1 ELSE fails = MaxFails
  /\ phase' = "running"
  /\ byPid' = (Bug /= "noBaseline")
  /\ UNCHANGED <<fails, known, open, owner, claim, moved>>

Appear(w) ==
  /\ phase = "running"
  /\ w \in New \ open
  /\ open' = open \cup {w}
  /\ UNCHANGED <<phase, fails, known, byPid, owner, claim, moved>>

Take(l, w) ==
  /\ phase = "running"
  /\ claim[l] = NONE
  /\ w \in open \ known
  /\ byPid => owner[w] = l
  /\ claim' = [claim EXCEPT ![l] = w]
  /\ moved' = moved \cup {w}
  /\ known' = IF Bug = "knownStale" THEN known ELSE known \cup {w}
  /\ UNCHANGED <<phase, fails, byPid, open, owner>>

Next ==
  \/ ReadFails \/ ReadSucceeds \/ GiveUp
  \/ \E w \in New : Appear(w)
  \/ \E l \in Launches, w \in Pre \cup New : Take(l, w)

Spec == Init /\ [][Next]_vars

TypeOK ==
  /\ phase \in {"before", "running"}
  /\ fails \in 0..MaxFails
  /\ known \subseteq Pre \cup New
  /\ open \subseteq Pre \cup New
  /\ moved \subseteq open
  /\ claim \in [Launches -> Pre \cup New \cup {NONE}]

(* A window open before boot is never moved by it. *)
NoPreexistingMoved == moved \cap Pre = {}
(* No window is given to two launches. *)
OneWindowOneLaunch ==
  \A l1, l2 \in Launches : l1 /= l2 /\ claim[l1] /= NONE => claim[l1] /= claim[l2]
(* Without a first read, a launch takes only its own process's window. *)
ByPidOwnOnly ==
  byPid => \A l \in Launches : claim[l] /= NONE => owner[claim[l]] = l

(* Sanity: each must be violated, showing the state is reachable. *)
Reachable_GaveUp == ~byPid
Reachable_TakenByPid == ~(byPid /\ \E l \in Launches : claim[l] /= NONE)
Reachable_TakenAfterRetry ==
  ~(fails > 0 /\ ~byPid /\ phase = "running" /\ \E l \in Launches : claim[l] /= NONE)
Reachable_BothTaken == ~(\A l \in Launches : claim[l] /= NONE)
(* The accepted limit: with a first read, matching is by class, so a
   stranger's window that appears during boot can be taken. *)
Reachable_StrangerTaken ==
  ~(\E l \in Launches : claim[l] /= NONE /\ owner[claim[l]] = "stranger")
=============================================================================
