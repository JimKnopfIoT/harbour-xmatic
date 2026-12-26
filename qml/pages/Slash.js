.pragma library

// The commands of the message line. Only what stands at its very start counts.
var COMMANDS = ["me", "invite", "join"]

// Known from other clients: asked about rather than posted into the room.
var FOREIGN = ["addwidget", "ban", "converttodm", "converttoroom", "deop", "devtools",
               "discardsession", "help", "html", "ignore", "kick", "knock", "leave", "msg",
               "myroomavatar", "myroomnick", "nick", "op", "part", "plain", "query",
               "rageshake", "rainbow", "rainbowme", "remakeolm", "remove", "roomavatar",
               "roomname", "roomnick", "shrug", "spoiler", "tableflip", "topic", "unban",
               "unflip", "unignore", "upgraderoom", "verify", "whois"]

/// The commands a half-typed word can still become; none once it is complete.
function matches(text) {
    var typed = /^\/([a-z]*)$/i.exec(text)
    if (!typed) {
        return []
    }
    var start = typed[1].toLowerCase()
    return COMMANDS.filter(function(name) { return name.indexOf(start) === 0 })
}

/// Whether the line invites: the room's own members are no help there.
function invites(text) {
    return /^\/invite(\s|$)/i.test(text)
}

/// What a line means: text, me, invite, join, foreign, or incomplete/bad with
/// the command's name. `picked` maps the picker's labels to room ids.
function parse(text, picked) {
    // The doubled slash posts the command itself.
    var escaped = /^\/\/([a-z]+)(?=\s|$)/i.exec(text)
    if (escaped && known(escaped[1].toLowerCase())) {
        return { "kind": "text", "body": text.substring(1) }
    }
    var word = /^\/([a-z]+)(?=\s|$)/i.exec(text)
    var name = word ? word[1].toLowerCase() : ""
    if (!known(name)) {
        return { "kind": "text", "body": text }
    }
    if (COMMANDS.indexOf(name) < 0) {
        return { "kind": "foreign", "name": "/" + name, "body": text }
    }
    var rest = text.substring(word[0].length).trim()
    if (rest.length === 0) {
        return { "kind": "incomplete", "name": name }
    }
    if (name === "me") {
        return { "kind": "me", "body": rest }
    }
    if (name === "invite") {
        var who = /^(\S+)\s*([\s\S]*)$/.exec(rest)
        if (!/^@[^\s:]+:\S+$/.test(who[1])) {
            return { "kind": "bad", "name": name }
        }
        return { "kind": "invite", "userId": who[1], "reason": who[2] }
    }
    var target = pickedRoom(rest, picked) || rest
    if (!/^(#[^\s:]+:\S+|!\S+|matrix:\S+|https?:\/\/\S+)$/i.test(target)) {
        return { "kind": "bad", "name": name }
    }
    return { "kind": "join", "target": target }
}

function known(name) {
    return COMMANDS.indexOf(name) >= 0 || FOREIGN.indexOf(name) >= 0
}

/// A room chosen in the picker stands in the line by its name, spaces included.
function pickedRoom(rest, picked) {
    for (var label in picked) {
        if (label === rest && picked[label].charAt(0) !== "@") {
            return picked[label]
        }
    }
    return ""
}
