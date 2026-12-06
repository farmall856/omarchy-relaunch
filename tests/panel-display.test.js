// The panel shows a launch's command and folder exactly as the engine wrote
// them (execText, cwdText): the same characters root's authorize-changes
// window shows. QML never quotes, escapes or reformats them.
"use strict"
const { test } = require("node:test")
const assert = require("node:assert/strict")
const fs = require("node:fs")
const path = require("node:path")

const panel = fs.readFileSync(path.join(__dirname, "..", "Panel.qml"), "utf8")

function uses(field) {
  return panel.split("\n").map((l) => l.trim()).filter((l) => l.includes(field))
}

test("the edit field's text is execText, verbatim", () => {
  assert.deepEqual(uses("modelData.execText"), [
    'readonly property string saved: relaunchRow.modelData.execText || ""',
  ])
  assert.match(panel, /function revert\(\) \{ text = saved \}/)
})

test("the folder is cwdText, verbatim, as plain text", () => {
  assert.deepEqual(uses("modelData.cwdText"), [
    'text: "folder: " + (relaunchRow.modelData.cwdText || "")',
  ])
})

test("a command that would not save back unchanged is read-only", () => {
  assert.deepEqual(uses("execEditable"), [
    "readOnly: relaunchRow.modelData.execEditable === false",
  ])
})
