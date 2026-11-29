// The panel half of the two interleavings TLA Model 1 found
// (relauncher-design-archive/tla/RelaunchTxn.tla): a cancel racing a signed
// list (B), and a next change built before the last one is installed (A).
// Run: node --test tests/txn-races.test.js
"use strict"
const test = require("node:test")
const assert = require("node:assert/strict")
const path = require("node:path")
const { create } = require(path.join(__dirname, "..", "TxnLifecycle.js"))

function harness() {
  const log = []
  const pending = []
  const t = create({
    render() {},
    spawnPropose: (a, args) => log.push(["spawnPropose", a, args]),
    spawnCommit: (a) => log.push(["spawnCommit", a]),
    writeCommit: (a, text) => log.push(["write", a, text]),
    terminate: (a, kind) => log.push(["terminate", a, kind]),
    install: (config, okText, mode, done) => { log.push(["install", config]); pending.push(done) }
  })
  return { t, s: t.state, log, count: (op) => log.filter((e) => e[0] === op).length,
    installDone: (ok = true, error = "") => pending.shift()(ok, error) }
}
const capture = { started: true, exitCode: 0, stderr: "",
  stdout: JSON.stringify({ ok: true, kind: "commit", base: "{}", proposalJson: "{}" }) }
const line = (o) => JSON.stringify(o)

function toAuthorizing(h) {
  h.t.startSave()
  const a = h.s.attempt
  h.t.proposeEnded(a, capture)
  h.t.commitStarted(a)
  h.t.commitLine(a, line({ event: "prepared", summary: "s", diff: "d" }))
  h.t.authorize()
  return a
}

// B: relaunchd signs while the user cancels. The signed list is installed
// and the user is told, never "Cancelled." over a committed change.
test("B: a cancel racing a signed list still installs it and says so", () => {
  const h = harness()
  const a = toAuthorizing(h)
  h.t.cancel()
  h.t.commitLine(a, line({ event: "committed", config: "SIGNED-GEN-2" }))
  h.t.commitEnded(a, { started: true, stderr: "" })
  assert.deepEqual(h.log.filter((e) => e[0] === "install"), [["install", "SIGNED-GEN-2"]])
  assert.equal(h.s.outcome, "committed")
  assert.notEqual(h.s.status, "Cancelled.")
})

// B: the helper is not killed after Authorize (its kill dropped the result).
test("B: a cancel after Authorize does not terminate the helper", () => {
  const h = harness()
  toAuthorizing(h)
  h.t.cancel()
  h.t.cancel()
  assert.equal(h.count("terminate"), 0)
  assert.equal(h.s.committing, true)
})

// A: the next change cannot start, and so cannot read config.json, until
// install-signed has written the last committed list.
test("A: the next change waits for the last one to be installed", () => {
  const h = harness()
  const a = toAuthorizing(h)
  h.t.commitLine(a, line({ event: "committed", config: "SIGNED-GEN-2" }))
  h.t.commitEnded(a, { started: true, stderr: "" })
  assert.equal(h.t.startSave(), false)
  h.installDone()
  assert.equal(h.s.committing, false)
  assert.equal(h.t.startSave(), true)
})

// A failed install still releases the panel (the next `list` shows the
// list as out of date); a straggling completion from an old attempt is inert.
test("A: an install completion from an earlier attempt changes nothing", () => {
  const h = harness()
  let a = toAuthorizing(h)
  h.t.commitLine(a, line({ event: "committed", config: "SIGNED-GEN-2" }))
  h.t.commitEnded(a, { started: true, stderr: "" })
  h.installDone()
  a = toAuthorizing(h)
  h.t.commitLine(a, line({ event: "committed", config: "SIGNED-GEN-3" }))
  h.t.commitEnded(a, { started: true, stderr: "" })
  assert.equal(h.s.committing, true)
  h.installDone()
  assert.equal(h.s.committing, false)
})

// A crash between commit and install: the list on disk is signed forward
// again through the ordinary review, Authorize and install.
test("Restore signs the installed list forward and installs it", () => {
  const h = harness()
  assert.equal(h.t.startRestore(), true)
  const a = h.s.attempt
  assert.deepEqual(h.log[0], ["spawnPropose", a, ["propose", "--restore", "--json"]])
  assert.match(h.s.hint, /Every app shows as added/)
  h.t.proposeEnded(a, capture)
  h.t.commitStarted(a)
  h.t.commitLine(a, line({ event: "prepared", summary: "s", diff: "d" }))
  h.t.authorize()
  h.t.commitLine(a, line({ event: "committed", config: "SIGNED-GEN-4" }))
  h.t.commitEnded(a, { started: true, stderr: "" })
  assert.deepEqual(h.log.filter((e) => e[0] === "install"), [["install", "SIGNED-GEN-4"]])
  assert.equal(h.s.status, "Restored your last saved list.")
  h.installDone()
  assert.equal(h.s.committing, false)
})

// The engine refuses a restore when there is nothing to recover; the user
// sees why, and nothing is sent to relaunchd.
test("Restore with nothing to recover reports the engine's reason", () => {
  const h = harness()
  h.t.startRestore()
  h.t.proposeEnded(h.s.attempt, { started: true, exitCode: 1, stderr: "",
    stdout: JSON.stringify({ ok: false, error: "Your boot list is up to date: there is no unsaved change to recover from." }) })
  assert.equal(h.count("spawnCommit"), 0)
  assert.equal(h.s.outcome, "error")
  assert.match(h.s.notice, /^Restore last saved list failed: Your boot list is up to date/)
  assert.equal(h.s.committing, false)
})

const reduction = { started: true, exitCode: 0, stderr: "",
  stdout: JSON.stringify({ ok: true, kind: "reduce", base: "{}", reduceJson: "{}" }) }

// A reduce has no Authorize: relaunchd may sign it as soon as it is sent.
test("a cancel after a reduce was sent neither kills the helper nor drops the list", () => {
  const h = harness()
  h.t.start(["drop"], "", "", "Removed.")
  const a = h.s.attempt
  h.t.proposeEnded(a, reduction)
  h.t.commitStarted(a)
  h.t.cancel()
  assert.equal(h.count("terminate"), 0)
  assert.equal(h.s.resolved, false)
  h.t.commitLine(a, line({ event: "committed", config: "SIGNED" }))
  h.t.commitEnded(a, { started: true, stderr: "" })
  assert.deepEqual(h.log.filter((e) => e[0] === "install"), [["install", "SIGNED"]])
  h.installDone()
  assert.equal(h.s.committing, false)
})

test("a cancel before a reduce is sent still stops it", () => {
  const h = harness()
  h.t.start(["drop"], "", "", "Removed.")
  const a = h.s.attempt
  h.t.proposeEnded(a, reduction)
  h.t.cancel()
  assert.equal(h.s.outcome, "cancelled")
  h.t.commitStarted(a)
  assert.equal(h.count("write"), 0)
})

test("a failed install is an error, never the success text, and releases the panel", () => {
  const h = harness()
  const a = toAuthorizing(h)
  h.t.commitLine(a, line({ event: "committed", config: "SIGNED" }))
  h.t.commitEnded(a, { started: true, stderr: "" })
  h.installDone(false, "disk full")
  assert.equal(h.s.outcome, "error")
  assert.equal(h.s.statusIsError, true)
  assert.match(h.s.status, /signed but could not be saved here: disk full/)
  assert.match(h.s.notice, /disk full/)
  assert.equal(h.s.noticeIsError, true)
  assert.equal(h.s.committing, false)
})
