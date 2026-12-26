//! The wire format: commands carry an `id` and a `cmd`, every one is answered
//! by exactly one `reply`, anything unsolicited is an `event`.

use serde::Deserialize;
use serde_json::{json, Value};
use zeroize::Zeroizing;

/// A secret on its way out - password, recovery key. `Zeroizing` wipes the
/// heap copy and `{:?}` prints a placeholder, so neither leak is possible.
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Secret(Zeroizing::new(String::deserialize(deserializer)?)))
    }
}

/// A frame the bridge pulled out of a video, as a file plus its measurements.
/// Without one the event carries no `thumbnail_url` and no client has a preview
/// to draw - the sender's own included.
#[derive(Debug, Default, Deserialize)]
pub struct MediaStill {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub width: u64,
    #[serde(default)]
    pub height: u64,
}

impl MediaStill {
    pub fn is_empty(&self) -> bool {
        self.path.is_empty()
    }
}

/// A command sent from the UI to the core.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd")]
pub enum Command {
    /// Restore a persisted session. `storeKey` hands in a key the core did not
    /// have at start, after the user retried a locked collection.
    #[serde(rename = "session.restore")]
    SessionRestore {
        id: u64,
        #[serde(rename = "storeKey", default)]
        store_key: Option<String>,
    },

    /// Drop the part of the store the next sync rebuilds and restore again. The
    /// way out of `unreadable` and of damage the repair could not take out;
    /// session and crypto store stay.
    #[serde(rename = "session.rebuildStore")]
    SessionRebuildStore { id: u64 },

    /// Begin the OAuth authorization code flow. The reply carries the browser URL;
    /// completion follows as `session.changed` or `login.failed`.
    #[serde(rename = "login.start")]
    LoginStart { id: u64, homeserver: String },

    /// Begin the device-code flow, for devices whose browser cannot render the
    /// authentication pages. The reply carries the URL and the code to show.
    #[serde(rename = "login.deviceCode")]
    LoginDeviceCode { id: u64, homeserver: String },

    /// Signs this device in from one already signed in: shows a QR code, or with
    /// `scanned` (base64 of the code's bytes) uses the one the other device shows.
    #[serde(rename = "login.qr")]
    LoginQr {
        id: u64,
        homeserver: String,
        #[serde(default)]
        scanned: Option<String>,
    },

    /// The two check digits the other device shows, typed where the code was shown.
    #[serde(rename = "qr.checkCode")]
    QrCheckCode { id: u64, code: u8 },

    /// Looks for a QR code in a greyscale camera frame (base64, one byte a pixel).
    #[serde(rename = "qr.decode")]
    QrDecode { id: u64, image: String, width: usize, height: usize },

    /// Lets a new device in: shows a QR code, or uses the scanned one.
    #[serde(rename = "qr.grant")]
    QrGrant {
        id: u64,
        #[serde(default)]
        scanned: Option<String>,
    },

    /// The new device's sign-in was confirmed in the browser.
    #[serde(rename = "qr.continue")]
    QrContinue { id: u64 },

    #[serde(rename = "qr.cancel")]
    QrCancel { id: u64 },

    /// Sign in with `m.login.password`. Only after `login.start` answered
    /// `passwordLogin`, and the core verifies that again before sending it.
    #[serde(rename = "login.password")]
    LoginPassword {
        id: u64,
        homeserver: String,
        user: String,
        password: Secret,
    },

    /// Answer the server's check for a cross-signing setup with the password.
    /// Transit only, like `login.password`.
    #[serde(rename = "crossSigning.setup")]
    CrossSigningSetup { id: u64, password: Secret },

    /// Ask where accounts can be created on `homeserver`.
    #[serde(rename = "login.registrationUrl")]
    LoginRegistrationUrl { id: u64, homeserver: String },

    /// Cancel a login that was started but not completed.
    #[serde(rename = "login.abort")]
    LoginAbort { id: u64 },

    /// Turn on end-to-end encryption in a room. One-way: Matrix has no way
    /// back to an unencrypted room, which is why the front end asks first.
    #[serde(rename = "room.enableEncryption")]
    RoomEnableEncryption {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// End the session and forget the persisted credentials.
    #[serde(rename = "logout")]
    Logout { id: u64 },

    /// Start the sync service and stream the room list.
    #[serde(rename = "roomlist.start")]
    RoomListStart { id: u64 },

    /// Narrow the room list to rooms matching `pattern`; empty shows all.
    #[serde(rename = "roomlist.filter")]
    RoomListFilter { id: u64, pattern: String },

    /// One more page of rooms. The list starts at one page and grows only on
    /// request; the front end asks when it has been scrolled to its end.
    #[serde(rename = "roomlist.more")]
    RoomListMore { id: u64 },

    /// How the front end sorts the chat list. Any order but recency loads every
    /// room into the list, or the sort sees only the first pages.
    #[serde(rename = "roomlist.order")]
    RoomListOrder {
        id: u64,
        #[serde(rename = "byName", default)]
        by_name: bool,
        #[serde(rename = "unreadFirst", default)]
        unread_first: bool,
    },

    /// Stream the joined spaces as their own list. The main room list stays
    /// running; this is a second filtered view over the same rooms.
    #[serde(rename = "spaces.start")]
    SpacesStart { id: u64 },

    /// Stop streaming the space list.
    #[serde(rename = "spaces.stop")]
    SpacesStop { id: u64 },

    /// Stream the rooms that belong to one space. Only one space is open at a
    /// time; opening another one replaces it.
    #[serde(rename = "space.open")]
    SpaceOpen {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Stop streaming the open space's rooms.
    #[serde(rename = "space.close")]
    SpaceClose { id: u64 },

    /// Create a new, empty space with the given name.
    #[serde(rename = "space.create")]
    SpaceCreate { id: u64, name: String },

    /// Leave a space and forget it — the client-side equivalent of deleting.
    #[serde(rename = "space.leave")]
    SpaceLeave {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Add a room to a space (writes an `m.space.child` state event).
    #[serde(rename = "space.addChild")]
    SpaceAddChild {
        id: u64,
        #[serde(rename = "spaceId")]
        space_id: String,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Remove a room from a space.
    #[serde(rename = "space.removeChild")]
    SpaceRemoveChild {
        id: u64,
        #[serde(rename = "spaceId")]
        space_id: String,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Open a room's timeline, one at a time. `focus`: empty for live, `"pinned"`,
    /// or an event id for a permalink jump.
    #[serde(rename = "timeline.open")]
    TimelineOpen {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(default)]
        focus: String,
        /// Track other people's receipts. Off by default: every receipt that moves
        /// updates an item and redraws a row.
        #[serde(default)]
        receipts: bool,
        /// Echoed in every `timeline.diff`, so the front end can drop the diffs
        /// of the view it has just left. Same device as `thread.open`.
        #[serde(default)]
        token: String,
        /// Build the live timeline anew even when it is open: aggregations recomputed.
        #[serde(default)]
        rebuild: bool,
    },

    /// Resolve a room address to a room id, and report whether this account
    /// is in that room. Answering only - joining stays a separate command.
    #[serde(rename = "room.resolve")]
    RoomResolve {
        id: u64,
        address: String,
        /// From another app: no request before the user has said yes.
        #[serde(default)]
        local: bool,
    },

    /// Mark a room read from the list, without opening it.
    #[serde(rename = "room.markRead")]
    RoomMarkRead {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        /// Whether the others may see it. Defaults to *not* telling them: a
        /// privacy flag that goes missing must fall silent, not talk.
        #[serde(default)]
        receipt: bool,
    },

    /// Mark a room unread by hand, the flag other clients set and show.
    #[serde(rename = "room.markUnread")]
    RoomMarkUnread {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Close the open timeline.
    #[serde(rename = "timeline.close")]
    TimelineClose {
        id: u64,
        /// Which view is meant. A close naming another room than the one now
        /// open is ignored: commands are independent tasks.
        #[serde(default, rename = "roomId")]
        room_id: String,
        /// The generation of the view being left. Leaving a room and entering it
        /// again puts two views of one room in flight; the room cannot tell them apart.
        #[serde(default)]
        token: String,
    },

    /// Load a page of older events, or in a slice newer ones (`forwards`).
    #[serde(rename = "timeline.paginate")]
    TimelinePaginate {
        id: u64,
        /// The room this was asked for. The core paginates whatever is open, and
        /// a room switch while the request is in flight made the answer - and the
        /// request itself - belong to the wrong conversation.
        #[serde(rename = "roomId", default)]
        room_id: String,
        #[serde(default)]
        forwards: bool,
    },

    /// The front end's rows no longer match the diffs: ask the view with this
    /// token for a full reset. `thread` names the thread view instead of the room's.
    #[serde(rename = "timeline.resync")]
    TimelineResync {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        token: String,
        #[serde(default)]
        thread: bool,
    },

    /// Send a plain text message to the open room. `mentions` carries the user
    /// ids the picker collected, `@room` among them for the whole room.
    #[serde(rename = "timeline.send")]
    TimelineSend {
        id: u64,
        body: String,
        /// An action ("/me"); so for the reply and the thread.
        #[serde(default)]
        emote: bool,
        #[serde(default)]
        mentions: Vec<String>,
    },

    /// Replace the body of a message that was already sent. `mentions` are those
    /// picked while editing; the original's own are kept where the text still names them.
    #[serde(rename = "timeline.edit")]
    TimelineEdit {
        id: u64,
        #[serde(rename = "eventId")]
        event_id: String,
        body: String,
        #[serde(default)]
        mentions: Vec<String>,
        /// Set where the row belongs to a thread's own view.
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// Reply to an earlier message.
    #[serde(rename = "timeline.reply")]
    TimelineReply {
        id: u64,
        #[serde(default)]
        emote: bool,
        #[serde(rename = "eventId")]
        event_id: String,
        body: String,
        #[serde(default)]
        mentions: Vec<String>,
        /// Set where the row belongs to a thread's own view.
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// Delete a message.
    /// Add or take back our reaction to a message.
    #[serde(rename = "timeline.react")]
    TimelineReact {
        id: u64,
        #[serde(rename = "eventId")]
        event_id: String,
        key: String,
        /// Set where the row belongs to a thread's own view.
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    #[serde(rename = "timeline.redact")]
    TimelineRedact {
        id: u64,
        /// Empty for a message that never reached the server; `txnId` names it
        /// then.
        #[serde(default, rename = "eventId")]
        event_id: String,
        #[serde(default, rename = "txnId")]
        txn_id: String,
        /// Set where the message is deleted from a thread's own view.
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// Send a file as an attachment. `caption` and `replyTo` are decidable only
    /// here - neither can be added to an event that has gone out.
    #[serde(rename = "timeline.sendMedia")]
    TimelineSendMedia {
        id: u64,
        path: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
        #[serde(default)]
        caption: String,
        /// Who the caption mentions, as `timeline.send` carries them.
        #[serde(default)]
        mentions: Vec<String>,
        #[serde(rename = "replyTo", default)]
        reply_to: String,
        /// A recording of one's own goes out marked as a voice message (MSC3245),
        /// which is what other clients draw and what the bridges need.
        #[serde(default)]
        voice: bool,
        /// Its length in milliseconds. Part of the same marking: a voice
        /// message whose length is unknown is treated as a plain audio file.
        #[serde(default)]
        duration: u64,
        /// The picture's measurements, read by the bridge; zero where unknown. They go
        /// into the event so the receiver knows how much room to leave.
        #[serde(default)]
        width: u64,
        #[serde(default)]
        height: u64,
        /// A still out of a video. A video is the one kind the homeserver cannot
        /// make a preview of, so it travels with one or it has none.
        #[serde(default)]
        thumbnail: MediaStill,
        /// The room this was meant for. A video's still is decoded first, so the
        /// command can arrive seconds after the picker closed - by which time the
        /// open timeline may be another room's.
        #[serde(rename = "roomId", default)]
        room_id: String,
        /// The thread's root where it goes into a thread; empty for the room. Checked
        /// against the open thread for the same reason as the room.
        #[serde(rename = "threadRoot", default)]
        thread_root: String,
    },

    /// Send a copy of something to another room.
    #[serde(rename = "room.forward")]
    RoomForward {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        path: String,
        #[serde(rename = "mimeType", default)]
        mime_type: String,
        /// As in `timeline.sendMedia`: a forward re-uploads, so it writes the
        /// same description of the file that a first send does.
        #[serde(default)]
        width: u64,
        #[serde(default)]
        height: u64,
        /// As above: a forward re-uploads, so it needs its own still.
        #[serde(default)]
        thumbnail: MediaStill,
    },

    /// Download an attachment and report where it was stored.
    #[serde(rename = "media.fetch")]
    MediaFetch {
        id: u64,
        source: serde_json::Value,
        #[serde(default)]
        thumbnail: bool,
        /// What the event says the file weighs, zero where it says nothing. A first
        /// gate that costs no download; what arrives is weighed as well.
        #[serde(default)]
        size: u64,
        /// The most this particular fetch may weigh, zero for the general ceiling.
        /// An avatar is not an attachment: it has no declared size to gate on and
        /// is fetched on sight, so it needs a smaller one of its own.
        #[serde(default)]
        limit: u64,
    },

    /// Mark the open room read: the marker always, the receipt only where allowed.
    /// The marker is private data - holding it back only costs this device.
    #[serde(rename = "timeline.markRead")]
    TimelineMarkRead {
        id: u64,
        /// Same rule as above: absent means "do not tell them".
        #[serde(default)]
        receipt: bool,
    },

    /// The encrypted lists that name people. `get` answers with all of them;
    /// `set` replaces one.
    #[serde(rename = "private.get")]
    PrivateGet { id: u64 },

    /// Replaces every list at once. One write, not one per list: two writes
    /// would be two read-modify-writes racing each other.
    #[serde(rename = "private.set")]
    PrivateSet {
        id: u64,
        #[serde(default)]
        lists: std::collections::BTreeMap<String, Vec<String>>,
    },

    /// Who may make this phone ring. Sent at start and on every change of the
    /// privacy page; the core refuses everything else before it rings.
    #[serde(rename = "calls.setPolicy")]
    CallsSetPolicy {
        id: u64,
        #[serde(default)]
        policy: String,
        #[serde(default)]
        groups: bool,
        #[serde(default)]
        video: bool,
        #[serde(default)]
        flood: bool,
        #[serde(default)]
        allowed: Vec<String>,
        #[serde(default)]
        classic: bool,
    },

    /// A matrix.to link to the room: its address where it has one, otherwise
    /// its id plus the servers a stranger can join through.
    #[serde(rename = "room.permalink")]
    RoomPermalink {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Who has read up to the given event, with their names. Asked only when
    /// the "read by" mark is tapped, so the rows themselves stay small.
    #[serde(rename = "timeline.readers")]
    TimelineReaders {
        id: u64,
        #[serde(rename = "eventId")]
        event_id: String,
        /// Set where the row belongs to a thread's own view.
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// Who reacted with this key. Asked on a long press, like the readers: the
    /// rows carry a count, never a list of people.
    #[serde(rename = "timeline.reactors")]
    TimelineReactors {
        id: u64,
        #[serde(rename = "eventId")]
        event_id: String,
        key: String,
        /// Set where the row belongs to a thread's own view.
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// Report the state of key backup and recovery.
    #[serde(rename = "encryption.status")]
    EncryptionStatus { id: u64 },

    /// Whether the local files are encrypted. Needs no client - it looks at the
    /// disk - so the answer exists while signed out.
    #[serde(rename = "storage.status")]
    StorageStatus { id: u64 },

    /// Drop the rows the stores can no longer decode and start the sync again.
    /// One such row fails every sync; the reply counts what went.
    #[serde(rename = "storage.repair")]
    StorageRepair { id: u64 },

    /// What UnifiedPush looks like here; the page asks on every visit. `quiet` is
    /// the start-up question, answered without the bus while push is off.
    /// `legacyWanted`: the setting of 0.45 and before still says push was on.
    #[serde(rename = "push.status")]
    PushStatus {
        id: u64,
        #[serde(default)]
        quiet: bool,
        #[serde(rename = "legacyWanted", default)]
        legacy_wanted: bool,
    },

    /// The distributor to register with, where several are installed. `enable`
    /// turns push on with it.
    #[serde(rename = "push.distributor")]
    PushDistributor {
        id: u64,
        distributor: String,
        #[serde(default)]
        enable: bool,
    },

    /// The woken process's answer to `push.unlock`: the store key, read only
    /// once a push came in. Restores the session; answers like `session.restore`.
    #[serde(rename = "push.unlock")]
    PushUnlock {
        id: u64,
        #[serde(rename = "storeKey", default)]
        store_key: Option<String>,
    },

    /// Register with a distributor and set the pusher.
    #[serde(rename = "push.enable")]
    PushEnable { id: u64 },

    /// Give the registration back, delete the pusher and forget the endpoint.
    /// A pusher left behind keeps a dead endpoint on the server.
    #[serde(rename = "push.disable")]
    PushDisable { id: u64 },

    /// The gateway the user picked: `mode` "server", "public" or "other" (with an
    /// https `gateway`), or "" for none yet. `enable` turns push on with it.
    #[serde(rename = "push.gateway")]
    PushGateway {
        id: u64,
        mode: String,
        #[serde(default)]
        gateway: String,
        #[serde(default)]
        enable: bool,
    },

    /// The woken process: answers the distributor until the pushes are handled,
    /// then replies. Emits `push.banner` per push.
    #[serde(rename = "push.wake")]
    PushWake { id: u64 },

    /// Ends a `push.wake` at once: the app is starting and wants the store.
    #[serde(rename = "push.yield")]
    PushYield { id: u64 },

    /// Fetches the message a push named and answers with what a banner needs: the
    /// push carries only a room and an event id.
    #[serde(rename = "push.notify")]
    PushNotify {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "eventId")]
        event_id: String,
    },

    /// Unlock the key backup with a recovery key or passphrase.
    #[serde(rename = "encryption.recover")]
    EncryptionRecover { id: u64, key: Secret },

    /// A new cross-signing identity; see core/src/identityreset.rs. `confirm`
    /// must carry the page's fixed word, `password` a password account's.
    #[serde(rename = "identity.reset")]
    IdentityReset {
        id: u64,
        confirm: String,
        #[serde(default)]
        password: Option<Secret>,
    },

    /// Stops a reset that waits for the account page's approval.
    #[serde(rename = "identity.resetCancel")]
    IdentityResetCancel { id: u64 },

    /// Join rule, history, addresses, server ACL and what may be changed;
    /// see core/src/roomadmin.rs.
    #[serde(rename = "roomAdmin.load")]
    RoomAdminLoad {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// `rule` as on the wire; `spaces` for the restricted ones.
    #[serde(rename = "roomAdmin.setJoinRule")]
    RoomAdminSetJoinRule {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        rule: String,
        #[serde(default)]
        spaces: Vec<String>,
    },

    #[serde(rename = "roomAdmin.setHistory")]
    RoomAdminSetHistory {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        visibility: String,
    },

    /// A new address on the own server, listed in the room.
    #[serde(rename = "roomAdmin.addAlias")]
    RoomAdminAddAlias {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "localPart")]
        local_part: String,
    },

    #[serde(rename = "roomAdmin.removeAlias")]
    RoomAdminRemoveAlias {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        alias: String,
    },

    #[serde(rename = "roomAdmin.setCanonical")]
    RoomAdminSetCanonical {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        alias: String,
    },

    /// Refused where it would shut out the own server.
    #[serde(rename = "roomAdmin.setServerAcl")]
    RoomAdminSetServerAcl {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        allow: Vec<String>,
        deny: Vec<String>,
        #[serde(default, rename = "allowIpLiterals")]
        allow_ip_literals: bool,
    },

    /// Replaces the room by a new one of `version`; answered with its id.
    #[serde(rename = "roomAdmin.upgrade")]
    RoomAdminUpgrade {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        version: String,
    },

    /// Open requests to join.
    #[serde(rename = "roomAdmin.knocks")]
    RoomAdminKnocks {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Accept invites, decline removes the request.
    #[serde(rename = "roomAdmin.answerKnock")]
    RoomAdminAnswerKnock {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
        accept: bool,
        #[serde(default)]
        reason: Option<String>,
    },

    /// Asks to join a room whose rule is knock; `target` is an id or an address.
    #[serde(rename = "roomAdmin.knock")]
    RoomAdminKnock {
        id: u64,
        target: String,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        via: Vec<String>,
    },

    /// Removes one person's recent messages; never one's own here.
    #[serde(rename = "roomAdmin.redactRecent")]
    RoomAdminRedactRecent {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
        #[serde(default)]
        reason: Option<String>,
    },

    /// Reports an invitation to the own homeserver, then declines it; see
    /// core/src/report.rs.
    #[serde(rename = "report.invite")]
    ReportInvite {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(default)]
        reason: String,
    },

    /// Reports one message to the own homeserver.
    #[serde(rename = "report.event")]
    ReportEvent {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "eventId")]
        event_id: String,
        #[serde(default)]
        reason: String,
    },

    /// Reports a person to the own homeserver.
    #[serde(rename = "report.user")]
    ReportUser {
        id: u64,
        #[serde(rename = "userId")]
        user_id: String,
        #[serde(default)]
        reason: String,
    },

    /// Who sent an invitation, from local state; see core/src/invitation.rs.
    #[serde(rename = "invitation.details")]
    InvitationDetails {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// The rooms shared with whoever sent it, asked of the own homeserver.
    #[serde(rename = "invitation.sharedRooms")]
    InvitationSharedRooms {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Invites with a message; the reply error is an exact code.
    #[serde(rename = "invitation.send")]
    InvitationSend {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
        #[serde(default)]
        reason: String,
    },

    /// Whether the server blocks all invitations; see core/src/inviteblock.rs.
    #[serde(rename = "invites.blockGet")]
    InvitesBlockGet { id: u64 },

    #[serde(rename = "invites.blockSet")]
    InvitesBlockSet { id: u64, blocked: bool },

    /// Servers whose invitations are declined unseen; see core/src/serverblock.rs.
    #[serde(rename = "servers.blockedGet")]
    ServersBlockedGet { id: u64 },

    /// One change against the server's copy: another device's entries survive.
    #[serde(rename = "servers.blockedSet")]
    ServersBlockedSet {
        id: u64,
        #[serde(default)]
        add: Option<String>,
        #[serde(default)]
        remove: Option<String>,
    },

    /// Keeps the unsent text of a room or thread; empty removes it. `seq`
    /// orders saves that race; see core/src/drafts.rs.
    #[serde(rename = "draft.save")]
    DraftSave {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
        text: Secret,
        seq: u64,
    },

    /// The kept unsent text of a room or thread, "" where there is none.
    #[serde(rename = "draft.load")]
    DraftLoad {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// The account's devices; see core/src/devices.rs.
    #[serde(rename = "devices.list")]
    DevicesList { id: u64 },

    /// Signs one other device out. A password account answers the server's
    /// check with `password`; an OAuth account gets its account page instead.
    #[serde(rename = "devices.remove")]
    DevicesRemove {
        id: u64,
        #[serde(rename = "deviceId")]
        device_id: String,
        #[serde(default)]
        password: Option<Secret>,
    },

    /// Write every room key into a new passphrase-encrypted file in
    /// `directory`, named after `stem`; see core/src/roomkeys.rs.
    #[serde(rename = "keys.export")]
    KeysExport { id: u64, passphrase: Secret, directory: String, stem: String },

    /// Read room keys from an export file; newer keys already held stay.
    #[serde(rename = "keys.import")]
    KeysImport { id: u64, passphrase: Secret, path: String },

    /// Set up key backup and return the new recovery key.
    #[serde(rename = "encryption.enableBackup")]
    EncryptionEnableBackup { id: u64 },

    /// Fetch the room keys of one room from the backup.
    #[serde(rename = "encryption.fetchKeys")]
    EncryptionFetchKeys {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Ask another user — or one's own other devices — to verify.
    #[serde(rename = "verification.request")]
    VerificationRequest {
        id: u64,
        #[serde(rename = "userId")]
        user_id: String,
    },

    /// Agree to a verification request that is on screen.
    #[serde(rename = "verification.accept")]
    VerificationAccept { id: u64 },

    /// Confirm that the emoji match on both devices.
    #[serde(rename = "verification.confirm")]
    VerificationConfirm { id: u64 },

    /// Reject a request or abort a running comparison.
    #[serde(rename = "verification.cancel")]
    VerificationCancel { id: u64 },

    /// The emoji did not match: sent as `m.mismatched_sas`, not as an ordinary
    /// cancel.
    #[serde(rename = "verification.mismatch")]
    VerificationMismatch { id: u64 },

    /// Ring the other side of a room with a local session description.
    #[serde(rename = "call.invite")]
    CallInvite {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "partyId")]
        party_id: String,
        sdp: String,
    },

    /// Accept a call.
    #[serde(rename = "call.answer")]
    CallAnswer {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "partyId")]
        party_id: String,
        sdp: String,
    },

    /// Forward locally gathered ICE candidates.
    #[serde(rename = "call.candidates")]
    CallCandidates {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "partyId")]
        party_id: String,
        candidates: Vec<serde_json::Value>,
    },

    /// End a call.
    #[serde(rename = "call.hangup")]
    CallHangup {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "partyId")]
        party_id: String,
    },

    /// Decline a call that was never answered.
    #[serde(rename = "call.reject")]
    CallReject {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "partyId")]
        party_id: String,
    },

    /// Name the answer the caller took.
    #[serde(rename = "call.selectAnswer")]
    CallSelectAnswer {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "partyId")]
        party_id: String,
        #[serde(rename = "selectedPartyId")]
        selected_party_id: String,
    },

    /// Fetch relay credentials for media that cannot travel directly.
    #[serde(rename = "call.turnServers")]
    CallTurnServers { id: u64 },

    /// Open, or create, a direct chat with a user.
    #[serde(rename = "room.directChat")]
    RoomDirectChat {
        id: u64,
        #[serde(rename = "userId")]
        user_id: String,
        /// A message beside the invitation, in the clear; errors are codes then.
        #[serde(default)]
        reason: String,
    },

    /// Join a room by its address, for example `#room:server`.
    #[serde(rename = "room.joinByAlias")]
    RoomJoinByAlias { id: u64, alias: String },

    /// The room at an address or link: joined first where it is not.
    #[serde(rename = "room.open")]
    RoomOpen { id: u64, address: String },

    /// Accept an invitation or join a known room.
    #[serde(rename = "room.join")]
    RoomJoin {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Everything the room-info page shows, read from local state.
    #[serde(rename = "room.info")]
    RoomInfo {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Join the room that replaced a tombstoned one and answer with its id.
    /// `roomId` is the old room's.
    #[serde(rename = "room.followSuccessor")]
    RoomFollowSuccessor {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Create a room. Everything here is decided once, because that is what the
    /// server accepts: encryption, federation, alias, history, power levels.
    #[serde(rename = "room.create")]
    RoomCreate {
        id: u64,
        name: String,
        #[serde(default)]
        topic: String,
        /// Local part of the published address, without `#` and without the
        /// server part — the server appends its own. Empty means no address.
        #[serde(default)]
        alias: String,
        #[serde(default)]
        encrypted: bool,
        #[serde(default)]
        public: bool,
        /// `world_readable`, `shared`, `invited` or `joined`; empty leaves the
        /// preset's own default in place.
        #[serde(rename = "historyVisibility", default)]
        history_visibility: String,
        /// Matrix IDs invited as the room is created.
        #[serde(default)]
        invite: Vec<String>,
        /// False keeps the room on this server (`m.federate`), for good.
        #[serde(default = "default_true")]
        federate: bool,
        /// Only moderators may send messages — an announcement room.
        #[serde(rename = "readOnly", default)]
        read_only: bool,
        /// Everyone invited starts at the creator's power level.
        #[serde(rename = "equalPower", default)]
        equal_power: bool,
    },

    /// Leave a room and forget it. On a room that is only invited, this
    /// declines the invitation.
    #[serde(rename = "room.leave")]
    RoomLeave {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Rooms left or banned from but not forgotten.
    #[serde(rename = "leftRooms.list")]
    LeftRoomsList { id: u64 },

    /// The account's notification level per kind of message.
    #[serde(rename = "pushRules.get")]
    PushRulesGet { id: u64 },

    /// Set one kind to `off`, `on` or `noisy`.
    #[serde(rename = "pushRules.set")]
    PushRulesSet { id: u64, category: String, level: String },

    /// Forget a left room, so the server stops counting it.
    #[serde(rename = "leftRooms.forget")]
    LeftRoomsForget {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Invite a user into a room.
    #[serde(rename = "room.invite")]
    RoomInvite {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
    },

    /// Report the user's own display name and avatar.
    #[serde(rename = "account.get")]
    AccountGet { id: u64 },

    /// Change the user's display name. An empty name removes it.
    #[serde(rename = "account.setDisplayName")]
    AccountSetDisplayName { id: u64, name: String },

    /// Upload a picture from disk and make it the user's avatar.
    #[serde(rename = "account.setAvatar")]
    AccountSetAvatar { id: u64, path: String },

    /// How a room may notify: the account default, everything, mentions and
    /// keywords, or nothing.
    #[serde(rename = "room.setNotifyMode")]
    RoomSetNotifyMode {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        mode: String,
    },

    /// Mark a room as a favourite, or clear the tag. Clears low priority.
    #[serde(rename = "room.setFavourite")]
    RoomSetFavourite {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        favourite: bool,
    },

    /// Mark a room as low priority, or clear the tag. Clears favourite.
    #[serde(rename = "room.setLowPriority")]
    RoomSetLowPriority {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "lowPriority")]
        low_priority: bool,
    },

    /// Pin a message to the room, or unpin it.
    #[serde(rename = "timeline.pin")]
    TimelinePin {
        id: u64,
        #[serde(rename = "eventId")]
        event_id: String,
        pin: bool,
    },

    /// Ask the homeserver what a page says about itself. Always answered `ok`:
    /// `available: false` covers "no preview" and "could not ask" alike.
    #[serde(rename = "link.preview")]
    LinkPreview { id: u64, url: String },

    /// Name, topic, picture, permissions and bridge of a room.
    #[serde(rename = "roomSettings.load")]
    RoomSettingsLoad {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Set the room's name; empty removes it.
    #[serde(rename = "roomSettings.setName")]
    RoomSettingsSetName {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        name: String,
    },

    /// Set the room's topic; empty removes it.
    #[serde(rename = "roomSettings.setTopic")]
    RoomSettingsSetTopic {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        topic: String,
    },

    #[serde(rename = "roomSettings.setAvatar")]
    RoomSettingsSetAvatar {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        path: String,
    },

    #[serde(rename = "roomSettings.removeAvatar")]
    RoomSettingsRemoveAvatar {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Put a poll into the open room.
    #[serde(rename = "poll.start")]
    PollStart {
        id: u64,
        question: String,
        answers: Vec<String>,
        /// Results stay closed until the poll is ended.
        #[serde(default)]
        undisclosed: bool,
        #[serde(default, rename = "maxSelections")]
        max_selections: u64,
    },

    /// Vote in a poll, or change the vote: `answers` is the whole selection.
    #[serde(rename = "poll.vote")]
    PollVote {
        id: u64,
        #[serde(rename = "eventId")]
        event_id: String,
        answers: Vec<String>,
        /// Set where the row belongs to a thread's own view.
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// End a poll. `text` is the fallback other clients show.
    #[serde(rename = "poll.end")]
    PollEnd {
        id: u64,
        #[serde(rename = "eventId")]
        event_id: String,
        #[serde(default)]
        text: String,
        /// Set where the row belongs to a thread's own view.
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// Whether "Call" in this direct chat places a MatrixRTC call; see
    /// core/src/rtc/.
    #[serde(rename = "rtc.pick")]
    RtcPick {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Starts a MatrixRTC call in a direct chat, or answers its ring.
    #[serde(rename = "rtc.start")]
    #[cfg_attr(not(any(target_arch = "aarch64", target_arch = "arm")), allow(dead_code))]
    RtcStart {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(default)]
        answer: bool,
        /// Publish the camera once the front end pushes frames.
        #[serde(default)]
        video: bool,
        /// Muted from the first frame on.
        #[serde(default)]
        muted: bool,
    },

    /// `call` is the id of the `rtc.start` it ends; without it, whatever runs.
    #[serde(rename = "rtc.hangup")]
    RtcHangup {
        id: u64,
        #[serde(default)]
        call: Option<u64>,
    },

    /// Camera on or off during a native call.
    #[serde(rename = "rtc.video")]
    #[cfg_attr(not(any(target_arch = "aarch64", target_arch = "arm")), allow(dead_code))]
    RtcVideo { id: u64, on: bool },

    #[serde(rename = "rtc.mute")]
    #[cfg_attr(not(any(target_arch = "aarch64", target_arch = "arm")), allow(dead_code))]
    RtcMute { id: u64, muted: bool },

    /// Declines a ring without joining (MSC4310).
    #[serde(rename = "rtc.decline")]
    RtcDecline {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "eventId")]
        event_id: String,
    },

    /// The requests a room's send queue parked, first the one blocking the rest.
    #[serde(rename = "queue.stuck")]
    QueueStuck {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Send a parked request again.
    #[serde(rename = "queue.retry")]
    QueueRetry {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "txnId")]
        txn_id: String,
    },

    /// Take a parked request out of the queue.
    #[serde(rename = "queue.discard")]
    QueueDiscard {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "txnId")]
        txn_id: String,
    },

    /// Send a one-off location into the open room.
    #[serde(rename = "location.send")]
    LocationSend {
        id: u64,
        lat: f64,
        lon: f64,
        #[serde(default)]
        accuracy: Option<f64>,
    },

    /// Start a live location share in a room, for `durationMs`.
    #[serde(rename = "location.liveStart")]
    LocationLiveStart {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "durationMs")]
        duration_ms: u64,
    },

    /// One position of a running live share.
    #[serde(rename = "location.beacon")]
    LocationBeacon {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        lat: f64,
        lon: f64,
        #[serde(default)]
        accuracy: Option<f64>,
    },

    /// End the own live share in a room.
    #[serde(rename = "location.liveStop")]
    LocationLiveStop {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// The map tiles around a point; `key` is echoed so the card finds its answer.
    #[serde(rename = "location.tiles")]
    LocationTiles {
        id: u64,
        key: String,
        lat: f64,
        lon: f64,
    },

    /// Search a public directory; an empty pattern lists the popular rooms.
    /// Without `server` the own homeserver, with it that one over federation.
    #[serde(rename = "directory.search")]
    DirectorySearch {
        id: u64,
        pattern: String,
        #[serde(default)]
        server: Option<String>,
    },

    /// Load the next page of the current directory search.
    #[serde(rename = "directory.loadMore")]
    DirectoryLoadMore { id: u64 },

    /// Drop the directory search and its stream.
    #[serde(rename = "directory.stop")]
    DirectoryStop { id: u64 },

    /// Folds what this device already holds into the room's index. Local, no
    /// network: the index otherwise learns of events only as they arrive.
    #[serde(rename = "search.index")]
    SearchIndex {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Searches one room's index, a page per command. `offset` continues, a short
    /// answer means the end. The query never leaves the device.
    #[serde(rename = "search.room")]
    SearchRoom {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        query: String,
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        limit: usize,
    },

    /// Load a room's active members (joined and invited). Results arrive as a
    /// single `members.diff` reset.
    #[serde(rename = "members.load")]
    MembersLoad {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Members (`@…`) or other joined rooms (`#…`) for the picker, filtered by
    /// the typed word. Answered from the store, no request per keystroke.
    #[serde(rename = "mention.candidates")]
    MentionCandidates {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(default)]
        query: String,
    },

    /// Which joined recipients still have unverified devices, so the UI can warn.
    /// Replies `{ roomId, users: [{ userId, name, devices }] }`.
    #[serde(rename = "room.checkRecipients")]
    RoomCheckRecipients {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Remove (kick) a member from a room.
    #[serde(rename = "member.remove")]
    MemberRemove {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
    },

    /// Everything the member-profile page shows about one user in one room,
    /// answered as a single object.
    #[serde(rename = "member.profile")]
    MemberProfile {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
    },

    /// Ban a member from a room.
    #[serde(rename = "member.ban")]
    MemberBan {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
    },

    /// Lift a member's ban.
    #[serde(rename = "member.unban")]
    MemberUnban {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
    },

    /// A room's ban list plus whether this account may ban there.
    /// Replies `{ roomId, canBan, bans: [{ userId, displayName, reason, bannedBy,
    /// bannedByName, sinceMs, canUnban }] }`.
    #[serde(rename = "bans.list")]
    BansList {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Ban by address, member or not, with an optional reason. Replies
    /// `{ roomId, userId, row }`, the row shaped like a `bans.list` entry.
    #[serde(rename = "bans.add")]
    BansAdd {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
        #[serde(default)]
        reason: String,
    },

    /// Lift a ban. Replies `{ roomId, userId }`.
    #[serde(rename = "bans.lift")]
    BansLift {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
    },

    /// Set a member's power level: any integer up to one's own.
    #[serde(rename = "member.setPower")]
    MemberSetPower {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "userId")]
        user_id: String,
        power: i64,
    },

    /// Ignore or unignore a user, account-wide.
    #[serde(rename = "member.setIgnored")]
    MemberSetIgnored {
        id: u64,
        #[serde(rename = "userId")]
        user_id: String,
        ignored: bool,
    },

    /// Withdraw a user's verification after their identity changed.
    #[serde(rename = "member.withdrawVerification")]
    MemberWithdrawVerification {
        id: u64,
        #[serde(rename = "userId")]
        user_id: String,
    },

    /// List the account's ignored users.
    #[serde(rename = "account.ignoredUsers")]
    AccountIgnoredUsers { id: u64 },

    /// Discard the room's outbound group session, so the next message starts
    /// a fresh one and re-shares its key.
    #[serde(rename = "room.resetKeys")]
    RoomResetKeys {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// List a space's linked children from the server's `/hierarchy` API,
    /// including rooms the user has not joined.
    #[serde(rename = "space.hierarchy")]
    SpaceHierarchy {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
    },

    /// Open one thread's timeline next to the room's; updates stream as
    /// `thread.diff`.
    #[serde(rename = "thread.open")]
    ThreadOpen {
        id: u64,
        #[serde(rename = "roomId")]
        room_id: String,
        #[serde(rename = "rootEventId")]
        root_event_id: String,
        /// Echoed in every `thread.diff` so the UI can drop the diffs of an
        /// earlier open of the same thread.
        #[serde(default)]
        token: String,
    },

    /// Close the open thread. `rootEventId` names which: commands are independent
    /// tasks and a close and an open can arrive in either order.
    #[serde(rename = "thread.close")]
    ThreadClose {
        id: u64,
        #[serde(rename = "rootEventId", default)]
        root_event_id: String,
    },

    /// Send a text message into the open thread. `threadRoot` names it; another
    /// open thread refuses, empty means whichever is open.
    #[serde(rename = "thread.send")]
    ThreadSend {
        id: u64,
        #[serde(default)]
        emote: bool,
        body: String,
        #[serde(default)]
        mentions: Vec<String>,
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },

    /// Load older events of the open thread; `threadRoot` as for `thread.send`.
    /// The reply carries the root and `reachedStart`.
    #[serde(rename = "thread.paginate")]
    ThreadPaginate {
        id: u64,
        #[serde(default, rename = "threadRoot")]
        thread_root: String,
    },
}

impl Command {
    /// The commands a teardown serves or that own the session's lifecycle.
    pub fn survives_teardown(&self) -> bool {
        matches!(
            self,
            Command::SessionRestore { .. }
                | Command::SessionRebuildStore { .. }
                | Command::LoginStart { .. }
                | Command::LoginDeviceCode { .. }
                | Command::LoginQr { .. }
                | Command::LoginPassword { .. }
                | Command::LoginRegistrationUrl { .. }
                | Command::LoginAbort { .. }
                | Command::Logout { .. }
                | Command::StorageRepair { .. }
                | Command::PushWake { .. }
                | Command::PushYield { .. }
                | Command::PushUnlock { .. }
        )
    }

    /// The `id` this command must be answered with.
    pub fn id(&self) -> u64 {
        match self {
            Command::SessionRestore { id, .. }
            | Command::SessionRebuildStore { id }
            | Command::LoginStart { id, .. }
            | Command::LoginPassword { id, .. }
            | Command::LoginDeviceCode { id, .. }
            | Command::LoginQr { id, .. }
            | Command::QrCheckCode { id, .. }
            | Command::QrDecode { id, .. }
            | Command::QrGrant { id, .. }
            | Command::QrContinue { id }
            | Command::QrCancel { id }
            | Command::LoginRegistrationUrl { id, .. }
            | Command::LoginAbort { id }
            | Command::CrossSigningSetup { id, .. }
            | Command::RoomEnableEncryption { id, .. }
            | Command::RoomMarkRead { id, .. }
            | Command::RoomMarkUnread { id, .. }
            | Command::RoomResolve { id, .. }
            | Command::Logout { id }
            | Command::RoomListStart { id }
            | Command::RoomListFilter { id, .. }
            | Command::PushStatus { id, .. }
            | Command::PushEnable { id, .. }
            | Command::PushDisable { id, .. }
            | Command::PushGateway { id, .. }
            | Command::PushWake { id }
            | Command::PushYield { id }
            | Command::PushNotify { id, .. }
            | Command::PushDistributor { id, .. }
            | Command::PushUnlock { id, .. }
            | Command::RoomListMore { id }
            | Command::RoomListOrder { id, .. }
            | Command::SpacesStart { id }
            | Command::SpacesStop { id }
            | Command::SpaceOpen { id, .. }
            | Command::SpaceClose { id }
            | Command::SpaceCreate { id, .. }
            | Command::SpaceLeave { id, .. }
            | Command::SpaceAddChild { id, .. }
            | Command::SpaceRemoveChild { id, .. }
            | Command::TimelineOpen { id, .. }
            | Command::TimelineClose { id, .. }
            | Command::TimelinePaginate { id, .. }
            | Command::TimelineResync { id, .. }
            | Command::TimelineSend { id, .. }
            | Command::TimelineMarkRead { id, .. }
            | Command::TimelineReaders { id, .. }
            | Command::TimelineReactors { id, .. }
            | Command::RoomPermalink { id, .. }
            | Command::CallsSetPolicy { id, .. }
            | Command::PrivateGet { id }
            | Command::PrivateSet { id, .. }
            | Command::TimelineReply { id, .. }
            | Command::TimelineEdit { id, .. }
            | Command::TimelineRedact { id, .. }
            | Command::TimelineReact { id, .. }
            | Command::TimelineSendMedia { id, .. }
            | Command::MediaFetch { id, .. }
            | Command::RoomForward { id, .. }
            | Command::RoomJoin { id, .. }
            | Command::RoomFollowSuccessor { id, .. }
            | Command::RoomInfo { id, .. }
            | Command::RoomJoinByAlias { id, .. }
            | Command::RoomDirectChat { id, .. }
            | Command::CallInvite { id, .. }
            | Command::CallAnswer { id, .. }
            | Command::CallCandidates { id, .. }
            | Command::CallHangup { id, .. }
            | Command::CallReject { id, .. }
            | Command::CallSelectAnswer { id, .. }
            | Command::CallTurnServers { id }
            | Command::VerificationRequest { id, .. }
            | Command::VerificationAccept { id }
            | Command::VerificationConfirm { id }
            | Command::VerificationCancel { id }
            | Command::VerificationMismatch { id }
            | Command::EncryptionStatus { id }
            | Command::StorageStatus { id }
            | Command::StorageRepair { id }
            | Command::EncryptionRecover { id, .. }
            | Command::EncryptionEnableBackup { id }
            | Command::EncryptionFetchKeys { id, .. }
            | Command::AccountGet { id }
            | Command::AccountSetDisplayName { id, .. }
            | Command::AccountSetAvatar { id, .. }
            | Command::RoomSetNotifyMode { id, .. }
            | Command::RoomSetFavourite { id, .. }
            | Command::RoomSetLowPriority { id, .. }
            | Command::TimelinePin { id, .. }
            | Command::LinkPreview { id, .. }
            | Command::RoomSettingsLoad { id, .. }
            | Command::RoomSettingsSetName { id, .. }
            | Command::RoomSettingsSetTopic { id, .. }
            | Command::RoomSettingsSetAvatar { id, .. }
            | Command::RoomSettingsRemoveAvatar { id, .. }
            | Command::PollStart { id, .. }
            | Command::RtcPick { id, .. }
            | Command::RtcStart { id, .. }
            | Command::RtcHangup { id, .. }
            | Command::RtcMute { id, .. }
            | Command::RtcVideo { id, .. }
            | Command::RtcDecline { id, .. }
            | Command::KeysExport { id, .. }
            | Command::DevicesList { id }
            | Command::DraftSave { id, .. }
            | Command::IdentityReset { id, .. }
            | Command::IdentityResetCancel { id }
            | Command::RoomAdminLoad { id, .. }
            | Command::RoomAdminSetJoinRule { id, .. }
            | Command::RoomAdminSetHistory { id, .. }
            | Command::RoomAdminAddAlias { id, .. }
            | Command::RoomAdminRemoveAlias { id, .. }
            | Command::RoomAdminSetCanonical { id, .. }
            | Command::RoomAdminSetServerAcl { id, .. }
            | Command::RoomAdminUpgrade { id, .. }
            | Command::RoomAdminKnocks { id, .. }
            | Command::RoomAdminAnswerKnock { id, .. }
            | Command::RoomAdminKnock { id, .. }
            | Command::RoomAdminRedactRecent { id, .. }
            | Command::ReportInvite { id, .. }
            | Command::ReportEvent { id, .. }
            | Command::ReportUser { id, .. }
            | Command::InvitationDetails { id, .. }
            | Command::InvitationSharedRooms { id, .. }
            | Command::InvitationSend { id, .. }
            | Command::RoomOpen { id, .. }
            | Command::InvitesBlockGet { id }
            | Command::InvitesBlockSet { id, .. }
            | Command::ServersBlockedGet { id }
            | Command::ServersBlockedSet { id, .. }
            | Command::DraftLoad { id, .. }
            | Command::DevicesRemove { id, .. }
            | Command::KeysImport { id, .. }
            | Command::PollVote { id, .. }
            | Command::PollEnd { id, .. }
            | Command::QueueStuck { id, .. }
            | Command::QueueRetry { id, .. }
            | Command::QueueDiscard { id, .. }
            | Command::LocationSend { id, .. }
            | Command::LocationLiveStart { id, .. }
            | Command::LocationBeacon { id, .. }
            | Command::LocationLiveStop { id, .. }
            | Command::LocationTiles { id, .. }
            | Command::DirectorySearch { id, .. }
            | Command::DirectoryLoadMore { id }
            | Command::DirectoryStop { id }
            | Command::MembersLoad { id, .. }
            | Command::MentionCandidates { id, .. }
            | Command::RoomCheckRecipients { id, .. }
            | Command::MemberRemove { id, .. }
            | Command::MemberProfile { id, .. }
            | Command::MemberBan { id, .. }
            | Command::MemberUnban { id, .. }
            | Command::BansList { id, .. }
            | Command::BansAdd { id, .. }
            | Command::BansLift { id, .. }
            | Command::MemberSetPower { id, .. }
            | Command::MemberSetIgnored { id, .. }
            | Command::MemberWithdrawVerification { id, .. }
            | Command::AccountIgnoredUsers { id }
            | Command::RoomResetKeys { id, .. }
            | Command::RoomCreate { id, .. }
            | Command::RoomLeave { id, .. }
            | Command::LeftRoomsList { id }
            | Command::PushRulesGet { id }
            | Command::PushRulesSet { id, .. }
            | Command::LeftRoomsForget { id, .. }
            | Command::RoomInvite { id, .. }
            | Command::SpaceHierarchy { id, .. }
            | Command::ThreadOpen { id, .. }
            | Command::ThreadClose { id, .. }
            | Command::ThreadSend { id, .. }
            | Command::ThreadPaginate { id, .. } => *id,
            Command::SearchRoom { id, .. } => *id,
            Command::SearchIndex { id, .. } => *id,
        }
    }
}

/// `#[serde(default)]` for a flag whose absence means yes.
fn default_true() -> bool {
    true
}

/// A successful reply carrying arbitrary payload data.
pub fn reply_ok(id: u64, data: Value) -> Value {
    json!({ "type": "reply", "id": id, "ok": true, "data": data })
}

/// A failed reply. `message` is shown to the user, so it must never contain a
/// token, a full user ID or anything else worth keeping out of a screenshot.
pub fn reply_error(id: u64, message: impl Into<String>) -> Value {
    // The sink, not the source: an SDK error carries the request URL, and that
    // URL carries the room and the user. Ninety-odd places pass through here.
    json!({
        "type": "reply",
        "id": id,
        "ok": false,
        "error": crate::text::scrub_ids(&message.into()),
    })
}

/// One `VectorDiff` as the operation the Qt models apply. Here rather than
/// three times over, or the models drift apart from the core in one of them.
pub fn encode_diff<T: Clone>(
    diff: &matrix_sdk_ui::eyeball_im::VectorDiff<T>,
    encode: impl Fn(&T) -> serde_json::Value,
) -> serde_json::Value {
    use matrix_sdk_ui::eyeball_im::VectorDiff;
    use serde_json::json;

    let all = |values: &matrix_sdk_ui::eyeball_im::Vector<T>| {
        values.iter().map(&encode).collect::<Vec<_>>()
    };
    match diff {
        VectorDiff::Append { values } => json!({ "op": "append", "values": all(values) }),
        VectorDiff::Clear => json!({ "op": "clear" }),
        VectorDiff::PushFront { value } => {
            json!({ "op": "insert", "index": 0, "value": encode(value) })
        }
        VectorDiff::PushBack { value } => {
            json!({ "op": "append", "values": [encode(value)] })
        }
        VectorDiff::PopFront => json!({ "op": "remove", "index": 0 }),
        VectorDiff::PopBack => json!({ "op": "popBack" }),
        VectorDiff::Insert { index, value } => {
            json!({ "op": "insert", "index": index, "value": encode(value) })
        }
        VectorDiff::Set { index, value } => {
            json!({ "op": "set", "index": index, "value": encode(value) })
        }
        VectorDiff::Remove { index } => json!({ "op": "remove", "index": index }),
        VectorDiff::Truncate { length } => json!({ "op": "truncate", "length": length }),
        VectorDiff::Reset { values } => json!({ "op": "reset", "values": all(values) }),
    }
}

pub fn event(name: &str, data: Value) -> Value {
    json!({ "type": "event", "event": name, "data": data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_notify_reads_the_bridge_s_field_names() {
        let raw = r#"{"cmd":"push.notify","id":7,"roomId":"!r:example.org","eventId":"$e"}"#;
        match serde_json::from_str::<Command>(raw).expect("parses") {
            Command::PushNotify { id, room_id, event_id } => {
                assert_eq!((id, room_id.as_str(), event_id.as_str()), (7, "!r:example.org", "$e"));
            }
            _ => panic!("not push.notify"),
        }
    }

    #[test]
    fn push_status_is_loud_unless_asked() {
        let raw = r#"{"cmd":"push.status","id":3}"#;
        assert!(matches!(
            serde_json::from_str::<Command>(raw).expect("parses"),
            Command::PushStatus { id: 3, quiet: false, legacy_wanted: false }
        ));
        let raw = r#"{"cmd":"push.status","id":4,"quiet":true,"legacyWanted":true}"#;
        assert!(matches!(
            serde_json::from_str::<Command>(raw).expect("parses"),
            Command::PushStatus { id: 4, quiet: true, legacy_wanted: true }
        ));
    }

    #[test]
    fn push_unlock_and_distributor_parse() {
        let raw = r#"{"cmd":"push.unlock","id":5,"storeKey":"a2V5"}"#;
        match serde_json::from_str::<Command>(raw).expect("parses") {
            Command::PushUnlock { id: 5, store_key } => assert_eq!(store_key.as_deref(), Some("a2V5")),
            _ => panic!("not push.unlock"),
        }
        let raw = r#"{"cmd":"push.unlock","id":6}"#;
        assert!(matches!(
            serde_json::from_str::<Command>(raw).expect("parses"),
            Command::PushUnlock { id: 6, store_key: None }
        ));
        let raw = r#"{"cmd":"push.distributor","id":7,"distributor":"org.unifiedpush.Distributor.A"}"#;
        assert!(matches!(
            serde_json::from_str::<Command>(raw).expect("parses"),
            Command::PushDistributor { id: 7, enable: false, .. }
        ));
    }

    /// A message in another script has to survive the way in - UTF-8 JSON, a
    /// NUL-terminated C string, serde. Asked after a Cyrillic message was reported.
    #[test]
    fn a_message_keeps_its_script() {
        for body in [
            "Привет, как дела?",
            "Καλημέρα",
            "こんにちは",
            "emoji 🙂 and a zero-width\u{200b}space",
        ] {
            let raw = json!({ "cmd": "timeline.send", "id": 1, "body": body }).to_string();
            let command: Command = serde_json::from_str(&raw).expect("parses");
            match command {
                Command::TimelineSend { body: parsed, .. } => assert_eq!(parsed, body),
                other => panic!("wrong command: {other:?}"),
            }
        }
    }

    /// The same for the way out: a reply carries the text back unchanged.
    #[test]
    fn a_reply_keeps_its_script() {
        let value = reply_ok(7, json!({ "body": "Привет" }));
        let encoded = value.to_string();
        let decoded: Value = serde_json::from_str(&encoded).expect("parses");
        assert_eq!(decoded["data"]["body"], "Привет");
    }
}
