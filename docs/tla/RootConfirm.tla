------------------------------- MODULE RootConfirm -------------------------------
(* Root confirmation of a change (prototype; relaunchd src/confirm.rs and
   relaunchctl src/confirm.rs). A change waits in relaunchd (pending). Root's
   program fetches it once and shows it in full (shown). The user answers; the
   program confirms with the digest of what it showed, and relaunchd signs the
   waiting document only if that digest is its own. A waiting change can end
   (disconnect, expiry) and another take its place while a window still shows
   the old one. Digests are modelled as the documents themselves.

   Assumed, not modelled: Show puts the whole document in front of the
   person, and a Yes comes from the person after Show. The program makes
   them hold as far as it can (docs/design/signing.md, "Root review of a
   change"); a process that owns the user's terminal breaks both and is
   outside the boundary.

   Bug: a CONSTANT that switches on one known bug, for the mutation runs.
     "refetch"       - the program confirms a document fetched again after the
                       one it showed
     "noDigestCheck" - relaunchd signs the waiting document whatever digest
                       comes with the Yes *)
EXTENDS FiniteSets

CONSTANTS NONE, Docs, Bug

VARIABLES pending, shown, signed

vars == <<pending, shown, signed>>

Init ==
  /\ pending = NONE
  /\ shown = NONE
  /\ signed = {}

Prepare(d) ==
  /\ pending = NONE
  /\ pending' = d
  /\ UNCHANGED <<shown, signed>>

End ==
  /\ pending # NONE
  /\ pending' = NONE
  /\ UNCHANGED <<shown, signed>>

Show ==
  /\ pending # NONE
  /\ shown' = pending
  /\ UNCHANGED <<pending, signed>>

Confirm ==
  /\ shown # NONE
  /\ pending # NONE
  /\ LET sent == IF Bug = "refetch" THEN pending ELSE shown
     IN Bug = "noDigestCheck" \/ sent = pending
  /\ signed' = signed \cup {<<shown, pending>>}
  /\ pending' = NONE
  /\ shown' = NONE

Refuse ==
  /\ shown # NONE
  /\ shown' = NONE
  /\ UNCHANGED <<pending, signed>>

Next == \/ \E d \in Docs : Prepare(d)
        \/ End \/ Show \/ Confirm \/ Refuse

Spec == Init /\ [][Next]_vars

TypeOK ==
  /\ pending \in Docs \cup {NONE}
  /\ shown \in Docs \cup {NONE}
  /\ signed \subseteq Docs \X Docs

(* Root signs only what the user saw: every signature is of the document the
   window showed when the user said yes. *)
SignsWhatWasShown == \A p \in signed : p[1] = p[2]

(* Sanity: each must be violated, showing the state is reachable. *)
Reachable_Signed == signed = {}
Reachable_StaleWindow == ~(shown # NONE /\ pending # NONE /\ shown # pending)
=============================================================================
