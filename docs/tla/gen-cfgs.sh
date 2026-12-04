#!/usr/bin/env bash
# Write the TLC configs for RelaunchAuthority.tla and BootCorrelate.tla: per
# spec, one Safety config with every invariant, one per sanity property, one
# per mutation. expected.txt holds the
# verdict each must give; tests/tla.sh checks them.
set -euo pipefail
cd "$(dirname "$0")"
spec=RelaunchAuthority
rm -f "$spec"_*.cfg
consts() { # $1 = bug
  printf 'SPECIFICATION Spec\nCONSTANTS\n  NONE = NONE\n  Conns = {c1, c2}\n  Apps = {a1, a2}\n  MaxGen = 3\n  MaxEnroll = 2\n  MaxCrashes = 1\n  Bug = "%s"\n' "$1"
}
{
  consts none
  for inv in NoLostUpdate NoPromptForStale NoCommitAfterWatch NoPurgeAfterWatch OneSlot PendingIsLive EnrollFresh; do
    printf 'INVARIANT %s\n' "$inv"
  done
  printf 'PROPERTY GenMonotone\n'
} >"${spec}_Safety.cfg"
for inv in Reachable_Committed Reachable_SecondCommit Reachable_Authorizing Reachable_StaleRefused \
           Reachable_ReduceOverOther Reachable_Reenrolled Reachable_GoneWhileChallenged \
           Reachable_StalePurgeRecord Reachable_CommitForGone Reachable_PurgeForGone; do
  { consts none; printf 'INVARIANT %s\n' "$inv"; } >"${spec}_${inv}.cfg"
done
# Mutations: each known bug against the invariant that must catch it.
mut() { { consts "$1"; printf 'INVARIANT %s\n' "$2"; } >"${spec}_Mut_${1}_${2}.cfg"; }
mut noPhase3Check NoLostUpdate
mut noPhase1Check NoPromptForStale
mut disconnectKeepsTxn PendingIsLive
mut disconnectKeepsTxn NoCommitAfterWatch
mut purgeIgnoresRecord NoPurgeAfterWatch

# BootCorrelate.tla: boot's window matching (B3).
spec=BootCorrelate
rm -f "$spec"_*.cfg
bconsts() { # $1 = bug
  printf 'SPECIFICATION Spec\nCONSTANTS\n  NONE = NONE\n  Pre = {p1, p2}\n  New = {n1, n2, n3}\n  Launches = {l1, l2}\n  MaxFails = 2\n  Bug = "%s"\n' "$1"
}
{ bconsts none; for inv in TypeOK NoPreexistingMoved OneWindowOneLaunch ByPidOwnOnly; do printf 'INVARIANT %s\n' "$inv"; done; } >"${spec}_Safety.cfg"
for inv in Reachable_GaveUp Reachable_TakenByPid Reachable_TakenAfterRetry Reachable_BothTaken Reachable_StrangerTaken; do
  { bconsts none; printf 'INVARIANT %s\n' "$inv"; } >"${spec}_${inv}.cfg"
done
bmut() { { bconsts "$1"; printf 'INVARIANT %s\n' "$2"; } >"${spec}_Mut_${1}_${2}.cfg"; }
bmut noBaseline NoPreexistingMoved
bmut knownStale OneWindowOneLaunch
