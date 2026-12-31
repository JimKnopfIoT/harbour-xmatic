const test = require("node:test")
const assert = require("node:assert")
const { load, plain } = require("./load.js")

const Links = load("MatrixLinks.js")
const Body = load("MessageBody.js", { qsTranslate: (context, text) => text })
const anchors = (html) => [...html.matchAll(/<a href="([^"]*)">([\s\S]*?)<\/a>/g)].map((m) => [m[1], m[2]])

test("where a link leads", () => {
    const room = (id) => ({ kind: "room", id })
    const cases = [
        ["https://matrix.to/#/%23a:example.org", room("#a:example.org")],
        ["https://matrix.to/#/!a:example.org/$event?via=example.org", room("!a:example.org")],
        ["https://matrix.to/#/@a:example.org", { kind: "user", id: "@a:example.org" }],
        ["matrix:r/a:example.org", room("#a:example.org")],
        ["matrix:roomid/a:example.org?via=x", room("!a:example.org")],
        ["matrix:u/a:example.org", { kind: "user", id: "@a:example.org" }],
        ["xmatic:#a:example.org", room("#a:example.org")],
        ["https://example.org/", { kind: "web", id: "https://example.org/" }],
        // The host has to be matrix.to, not contain it.
        ["https://example.org/?u=https://matrix.to/#/#a:example.org",
         { kind: "web", id: "https://example.org/?u=https://matrix.to/#/#a:example.org" }],
    ]
    for (const [link, target] of cases) {
        assert.deepStrictEqual(plain(Links.decide(link)), target, link)
    }
})

test("nothing but http and https reaches a browser", () => {
    for (const link of ["javascript:alert(1)", "file:///etc/passwd", "tel:110", "sms:1", "intent://x",
                        "data:text/html,x", "", "matrix:x/y", "matrix:r"]) {
        assert.strictEqual(Links.decide(link).kind, "none", link)
    }
})

test("a broken escape does not throw", () => {
    assert.strictEqual(Links.safeDecode("%zz"), "%zz")
    assert.deepStrictEqual(plain(Links.parse("https://matrix.to/#/%zz")), null)
})

test("addresses that deceive are refused", () => {
    for (const url of ["https://example.org@evil.example/", "https://ex\u0430mple.org/",
                       "https://example.org/\u200b", "https://example.org/\"onclick", "https://a b"]) {
        assert.strictEqual(Body.safeHref(url), "", url)
    }
    // An "@" in the path is no user name.
    assert.strictEqual(Body.safeHref("https://example.org/@name"), "https://example.org/@name")
})

test("a sender's markup stays text", () => {
    const html = Body.linkify('<img src="http://evil.example/x"> <a href="https://evil.example">ok</a>', true)
    assert.ok(!/<img/.test(html))
    for (const [href, shown] of anchors(html)) {
        assert.strictEqual(href, shown)
    }
    assert.strictEqual(html.replace(/<a href="[^"<>]*">|<\/a>/g, "").indexOf("<"), -1)
})

test("what a link shows is where it goes", () => {
    assert.deepStrictEqual(anchors(Body.linkify("see https://example.org/a?b=1&c=2.", true)),
                           [["https://example.org/a?b=1&c=2", "https://example.org/a?b=1&amp;c=2"]])
    assert.deepStrictEqual(anchors(Body.linkify("Https://example.org", true))[0][0], "https://example.org")
    assert.deepStrictEqual(anchors(Body.linkify("(https://example.org/x)", true))[0][0], "https://example.org/x")
    assert.deepStrictEqual(anchors(Body.linkify("https://example.org/a_(b)", true))[0][0], "https://example.org/a_(b)")
})

test("bare hosts link, file names and mail addresses do not", () => {
    assert.deepStrictEqual(anchors(Body.linkify("go to example.org/x now", true)),
                           [["https://example.org/x", "example.org/x"]])
    for (const text of ["README.md", "main.rs", "setup.py", "a@example.org", "1.2.3", "end.Next"]) {
        assert.deepStrictEqual(anchors(Body.linkify(text, true)), [], text)
    }
})

test("with web links off only Matrix addresses stay tappable", () => {
    assert.deepStrictEqual(anchors(Body.linkify("https://example.org example.net", false)), [])
    assert.deepStrictEqual(anchors(Body.linkify("#a:example.org", false)),
                           [["xmatic:#a:example.org", "#a:example.org"]])
    assert.strictEqual(anchors(Body.linkify("https://matrix.to/#/#a:example.org", false)).length, 1)
})

test("a preview asks for nothing the setting forbids", () => {
    const text = "see https://example.org/x."
    assert.strictEqual(Body.previewUrl(text, "never", false), "")
    assert.strictEqual(Body.previewUrl(text, "unencrypted", true), "")
    assert.strictEqual(Body.previewUrl(text, "unencrypted", false), "https://example.org/x")
    assert.strictEqual(Body.previewUrl(text, "always", true), "https://example.org/x")
    assert.strictEqual(Body.previewUrl("https://example.org@evil.example/", "always", false), "")
})

test("a long run of letters is walked in time", () => {
    const start = Date.now()
    Body.linkify("a.".repeat(100000), true)
    Body.linkify("a".repeat(200000), true)
    assert.ok(Date.now() - start < 2000)
})
