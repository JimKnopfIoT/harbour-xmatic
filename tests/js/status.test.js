const test = require("node:test")
const assert = require("node:assert")
const { load } = require("./load.js")

const Status = load("SecurityStatus.js")
const Strings = load("Strings.js")
const good = { recovery: "enabled", backupEnabled: true, backupOnServer: true, crossSigned: true }
const matrix = (encryption, storage) => ({
    encryptionStatus: Object.assign({}, good, encryption),
    storageStatus: Object.assign({ encrypted: true, keyAvailable: true }, storage),
})

test("all in order is green and interrupts nobody", () => {
    assert.strictEqual(Status.overall(matrix()), "green")
    assert.strictEqual(Status.needsAttention(matrix()), false)
})

test("a question the server did not answer is unknown, never red", () => {
    const asked = matrix({ backupEnabled: false, backupOnServer: null })
    assert.strictEqual(Status.backupLevel(asked), "unknown")
    assert.strictEqual(Status.needsAttention(asked), false)
    assert.strictEqual(Status.crossSigningLevel(matrix({ crossSigned: null })), "unknown")
    assert.strictEqual(Status.recoveryLevel(matrix({ recovery: "unknown" })), "unknown")
    assert.strictEqual(Status.overall({ encryptionStatus: {}, storageStatus: {} }), "unknown")
})

test("what is missing is red, what can be cleared is orange", () => {
    assert.strictEqual(Status.backupLevel(matrix({ backupEnabled: false, backupOnServer: false })), "red")
    assert.strictEqual(Status.backupLevel(matrix({ backupEnabled: false })), "orange")
    assert.strictEqual(Status.storageLevel(matrix({}, { encrypted: false })), "orange")
    assert.strictEqual(Status.storageLevel(matrix({}, { encrypted: false, keyAvailable: false })), "red")
    assert.strictEqual(Status.recoveryLevel(matrix({ recovery: "neverheardof" })), "orange")
})

test("the overall level is the worst one", () => {
    assert.strictEqual(Status.overall(matrix({ crossSigned: false })), "orange")
    assert.strictEqual(Status.overall(matrix({ crossSigned: false, recovery: "disabled" })), "red")
})

test("a name that looks like a placeholder stays a name", () => {
    assert.strictEqual(Strings.fill("%1 invited %2", ["%2", "Bob"]), "%2 invited Bob")
    assert.strictEqual(Strings.fill("%1 and %3", ["a"]), "a and %3")
})
