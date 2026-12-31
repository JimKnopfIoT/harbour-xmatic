const test = require("node:test")
const assert = require("node:assert")
const { load, plain } = require("./load.js")

const Slash = load("Slash.js")
const parse = (text, picked) => plain(Slash.parse(text, picked || {}))

test("ordinary text stays text", () => {
    for (const text of ["hello", "", "/", "/usr/bin/env", "/unheardof thing", " /me waves", "1/2"]) {
        assert.deepStrictEqual(parse(text), { kind: "text", body: text })
    }
})

test("a doubled slash posts the command itself", () => {
    assert.deepStrictEqual(parse("//me waves"), { kind: "text", body: "/me waves" })
    assert.deepStrictEqual(parse("//unheardof"), { kind: "text", body: "//unheardof" })
})

test("/me carries its text", () => {
    assert.deepStrictEqual(parse("/me waves"), { kind: "me", body: "waves" })
    assert.deepStrictEqual(parse("/ME waves\nand goes"), { kind: "me", body: "waves\nand goes" })
})

test("/invite takes an address and a message", () => {
    assert.deepStrictEqual(parse("/invite @a:example.org"),
                           { kind: "invite", userId: "@a:example.org", reason: "" })
    assert.deepStrictEqual(parse("/invite @a:example.org:8448 come in\nplease"),
                           { kind: "invite", userId: "@a:example.org:8448", reason: "come in\nplease" })
    for (const who of ["alice", "@alice", "a@example.org", "#a:example.org"]) {
        assert.deepStrictEqual(parse("/invite " + who), { kind: "bad", name: "invite" })
    }
})

test("/join takes an address, a link or a room from the picker", () => {
    for (const target of ["#a:example.org", "!abc:example.org", "matrix:r/a:example.org",
                          "https://matrix.to/#/%23a:example.org"]) {
        assert.deepStrictEqual(parse("/join " + target), { kind: "join", target: target })
    }
    assert.deepStrictEqual(parse("/join My Room", { "My Room": "!x:example.org" }),
                           { kind: "join", target: "!x:example.org" })
    assert.deepStrictEqual(parse("/join Alice", { "Alice": "@a:example.org" }), { kind: "bad", name: "join" })
    assert.deepStrictEqual(parse("/join somewhere"), { kind: "bad", name: "join" })
})

test("a command without its argument is never sent as text", () => {
    for (const name of ["me", "invite", "join"]) {
        assert.deepStrictEqual(parse("/" + name), { kind: "incomplete", name: name })
        assert.deepStrictEqual(parse("/" + name + "  "), { kind: "incomplete", name: name })
    }
})

test("commands of other clients are asked about", () => {
    assert.deepStrictEqual(parse("/ban @a:example.org"),
                           { kind: "foreign", name: "/ban", body: "/ban @a:example.org" })
})

test("the picker offers what a half-typed word can become", () => {
    assert.deepStrictEqual(plain(Slash.matches("/")), ["me", "invite", "join"])
    assert.deepStrictEqual(plain(Slash.matches("/J")), ["join"])
    assert.deepStrictEqual(plain(Slash.matches("/join ")), [])
    assert.strictEqual(Slash.invites("/invite @a"), true)
    assert.strictEqual(Slash.invites("/invited"), false)
})
