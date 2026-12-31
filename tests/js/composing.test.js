const test = require("node:test")
const assert = require("node:assert")
const { load, plain } = require("./load.js")

const Composing = load("Composing.js")
const trusting = (...ids) => ({ recipientTrusted: (id) => ids.indexOf(id) >= 0 })
const alice = { userId: "@alice:example.org", devices: 2, reason: "devices" }
const bob = { userId: "@bob:example.org", devices: 0, reason: "identity" }

test("everybody not waved through stands in the way", () => {
    assert.deepStrictEqual(plain(Composing.pendingUnverified([alice, bob], trusting())), [alice, bob])
    assert.deepStrictEqual(plain(Composing.pendingUnverified([alice, bob], trusting(alice.userId))), [bob])
    assert.deepStrictEqual(plain(Composing.pendingUnverified([], trusting())), [])
})

test("a changed identity warns again, whoever was waved through before", () => {
    const changed = { userId: alice.userId, devices: 0, reason: "violation" }
    assert.deepStrictEqual(plain(Composing.pendingUnverified([changed], trusting(alice.userId))), [changed])
})

test("only a changed identity cannot be waved through", () => {
    assert.strictEqual(Composing.canRemember({ reason: "violation" }), false)
    for (const reason of ["identity", "devices", "ownDevice"]) {
        assert.strictEqual(Composing.canRemember({ reason: reason }), true, reason)
    }
})

test("a mention goes to the page of its own room that takes one", () => {
    const pages = [
        { takesMentions: true, roomId: "!other:example.org" },
        { roomId: "!room:example.org" },
        { takesMentions: true, roomId: "!room:example.org" },
    ]
    const stack = { find: (match) => pages.find(match) || null }
    assert.strictEqual(Composing.mentionHost(stack, "!room:example.org"), pages[2])
    assert.strictEqual(Composing.mentionHost(stack, "!none:example.org"), null)
})
