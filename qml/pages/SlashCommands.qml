import QtQuick 2.0
import Sailfish.Silica 1.0
import "Slash.js" as Slash
import "MatrixLinks.js" as MatrixLinks

// Runs the message line's commands for the room and the thread. The line keeps
// its text until a command went through, so a refusal costs no typing.
Item {
    id: slash

    property Item page
    property Item composer
    property string roomId

    /// A foreign command the user chose to post as it stands.
    property string confirmed: ""
    /// Under way: the address asked for, and the line it came from.
    property string joining: ""
    property string inviting: ""
    property string reason: ""
    property string line: ""

    visible: false

    /// Takes the line where it is a command of its own. False leaves it to the send.
    function take() {
        var text = composer.text
        if (slash.confirmed.length > 0 && slash.confirmed === text) {
            return false
        }
        var command = Slash.parse(text, composer.mentionsPicked)
        if (command.kind === "text" || command.kind === "me") {
            return false
        }
        if (command.kind === "incomplete" || command.kind === "bad") {
            page.showNotice(slash.usage(command.name))
        } else if (command.kind === "foreign") {
            slash.askForeign(command)
        } else if (slash.joining.length > 0 || slash.inviting.length > 0) {
            page.showNotice(qsTr("Still waiting for the last command"))
        } else if (command.kind === "invite") {
            slash.askInvite(command, text)
        } else {
            slash.join(command.target, text)
        }
        return true
    }

    /// What the send carries: the text without its command, and whether it is an action.
    function outgoing() {
        var text = composer.text
        var asIs = slash.confirmed.length > 0 && slash.confirmed === text
        slash.confirmed = ""
        if (asIs) {
            return { "body": text, "emote": false }
        }
        var command = Slash.parse(text, ({}))
        return command.kind === "me" ? { "body": command.body, "emote": true }
             : { "body": command.kind === "text" ? command.body : text, "emote": false }
    }

    function usage(name) {
        if (name === "me") {
            return qsTr("Write what you are doing after /me")
        }
        return name === "invite" ? qsTr("It goes like this: %1").arg("/invite @name:server")
                                 : qsTr("It goes like this: %1").arg("/join #room:server")
    }

    function askForeign(command) {
        var text = command.body
        var dialog = pageStack.push(Qt.resolvedUrl("ConfirmDialog.qml"), {
            question: qsTr("Send this as a message?"),
            subject: text,
            explanation: qsTr("xmatic does not know the command %1. Everyone in the room would read this text.").arg(command.name),
            acceptLabel: qsTr("Send"),
            plainCancel: true
        })
        dialog.accepted.connect(function() {
            slash.confirmed = text
            resubmit.restart()
        })
    }

    // The send may open a page of its own, which a stack still popping swallows.
    Timer {
        id: resubmit

        interval: 60
        repeat: true
        onTriggered: {
            if (page.status === PageStatus.Active && !pageStack.busy) {
                stop()
                page.submit()
            }
        }
    }

    function askInvite(command, text) {
        var notes = []
        if (matrix.roomDirect) {
            notes.push(qsTr("This is a direct chat. The person joins your conversation."))
        }
        var note = command.reason.length > 0 && !settings.inviteTextNoted
        if (note) {
            notes.push(qsTr("The message with an invitation is not encrypted. The servers involved can read it."))
        }
        if (page.encrypted) {
            notes.push(qsTranslate("InviteToRoomDialog", "In an encrypted room the person also gets the keys to the earlier messages, unless the room hides its history from new members."))
        }
        if (notes.length === 0) {
            slash.invite(command, text)
            return
        }
        var dialog = pageStack.push(Qt.resolvedUrl("InvitePersonDialog.qml"), {
            userId: command.userId,
            message: command.reason,
            explanation: notes.join("\n\n"),
            offerNewChat: matrix.roomDirect
        })
        dialog.accepted.connect(function() {
            if (note) {
                settings.inviteTextNoted = true
            }
            slash.invite(command, text)
        })
        // The line moved into the other dialog.
        dialog.newChatChosen.connect(function() {
            slash.line = text
            slash.done()
        })
    }

    function invite(command, text) {
        slash.inviting = command.userId
        slash.reason = command.reason
        slash.line = text
        matrix.invitations.invite(slash.roomId, command.userId, command.reason)
    }

    function join(target, text) {
        var address = target
        if (/^(matrix:|https?:)/i.test(target)) {
            var link = MatrixLinks.parse(target)
            if (!link || link.kind !== "room") {
                page.showNotice(slash.usage("join"))
                return
            }
            address = link.id
        }
        slash.joining = address
        slash.line = text
        page.showNotice(qsTr("Opening the room…"))
        matrix.joins.open(address)
    }

    /// Empties the line, unless something else was typed meanwhile.
    function done() {
        if (composer.text === slash.line) {
            composer.clearField()
            composer.clearMentions()
        }
        slash.line = ""
    }

    // Refused joins are named by the main window, wherever they were started.
    Connections {
        target: matrix.joins
        onOpened: {
            if (slash.joining.length === 0 || address !== slash.joining) {
                return
            }
            slash.joining = ""
            slash.done()
            if (roomId === slash.roomId) {
                page.showNotice(qsTr("You are in this room already"))
            } else if (page.status === PageStatus.Active && !pageStack.busy) {
                pageStack.push(Qt.resolvedUrl("RoomPage.qml"), { roomId: roomId, roomName: "" })
            }
        }
        onOpenFailed: {
            if (address === slash.joining) {
                slash.joining = ""
            }
        }
    }

    Connections {
        target: matrix.invitations
        onInvited: {
            if (roomId === slash.roomId && userId === slash.inviting) {
                slash.inviting = ""
                slash.done()
                page.showNotice(qsTr("Invitation sent to %1").arg(userId))
            }
        }
        onDoubted: {
            if (roomId !== slash.roomId || userId !== slash.inviting) {
                return
            }
            slash.inviting = ""
            var reason = slash.reason
            var line = slash.line
            // Dropped, the line still stands as it was typed.
            app.pushWhenSettled("pages/AddressDialog.qml", {
                typed: userId,
                suggestions: suggestions,
                invite: function(address) {
                    slash.invite({ "userId": address, "reason": reason }, line)
                }
            })
        }
        onInviteFailed: {
            if (roomId === slash.roomId && userId === slash.inviting) {
                slash.inviting = ""
                page.showNotice(message)
            }
        }
    }
}
