//! Building the client and keeping the session across restarts.
//! Session file and SQLite stores, both under the app data directory.

use std::path::{Path, PathBuf};

use base64::Engine;
use matrix_sdk::search_index::SearchIndexStoreKind;
use matrix_sdk::{
    authentication::matrix::MatrixSession,
    authentication::oauth::{ClientId, OAuthSession, UserSession},
    cross_process_lock::CrossProcessLockConfig,
    encryption::{BackupDownloadStrategy, EncryptionSettings},
    AuthSession, Client, SqliteStoreConfig, ThreadingSupport,
};
use matrix_sdk_store_encryption::StoreCipher;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

/// The 32-byte store key the front end read from Sailfish Secrets.
/// Wiped on drop.
pub type StoreKey = Zeroizing<[u8; 32]>;

/// Base64 in, 32 bytes out. Any other length is `None` - a truncated
/// key must not silently become a different key.
pub fn decode_key(encoded: &str) -> Option<StoreKey> {
    let mut bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let result = <[u8; 32]>::try_from(bytes.as_slice()).ok().map(Zeroizing::new);
    bytes.zeroize();
    result
}

/// Where the core keeps its state. Derived once from the data directory the
/// front end passes in, so no path is hard-coded here.
#[derive(Debug, Clone)]
pub struct Paths {
    pub store: PathBuf,
    pub session_file: PathBuf,
    /// Downloaded attachments. Separate from the store because it is
    /// disposable — every file in it can be fetched again.
    pub media_cache: PathBuf,
    /// Recorded voice messages. Written and cleared by the Qt side, which owns
    /// the wipe setting - the core never touches them.
    pub voice_cache: PathBuf,
    /// Encrypted lists that name people (see private.rs).
    pub private_file: PathBuf,
    /// The old connector's registration, read once to carry push over to Leghorn.
    pub push_file: PathBuf,
    /// Leghorn's state and the banner record. Deleted at sign-out.
    pub push_state: [PathBuf; 2],
    /// Salted marks of the pushers this installation set. Outlives a sign-out
    /// whose pusher removal failed, so the next session removes them.
    pub push_owned: PathBuf,
    /// Tantivy index per room. Beside the store rather than in the cache:
    /// expensive to rebuild, and it holds message text.
    pub search_index: PathBuf,
    /// Staging for key export and import, 0700, emptied after each run.
    pub key_scratch: PathBuf,
}

impl Paths {
    pub fn new(data_dir: &Path, cache_dir: &Path) -> Self {
        Self {
            store: data_dir.join("store"),
            session_file: data_dir.join("session.json"),
            media_cache: cache_dir.join("media"),
            voice_cache: cache_dir.join("voice"),
            private_file: data_dir.join("private.json"),
            push_file: data_dir.join("push.json"),
            push_state: [
                data_dir.join("leghorn.json"),
                data_dir.join("push-banners.json"),
            ],
            push_owned: data_dir.join("push-pushers.json"),
            search_index: data_dir.join("search"),
            key_scratch: data_dir.join("keyscratch"),
        }
    }

    pub fn prepare(&self) -> Result<(), std::io::Error> {
        std::fs::create_dir_all(&self.store)?;
        std::fs::create_dir_all(&self.search_index)?;
        std::fs::create_dir_all(&self.media_cache)
    }
}

/// OAuth or classic (`m.login.password`), `untagged` so every session
/// file written before the password login keeps parsing.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StoredSession {
    OAuth {
        homeserver: String,
        /// Resolved address: restore without network. Absent in older files.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        homeserver_url: Option<String>,
        client_id: String,
        user: UserSession,
    },
    Matrix {
        homeserver: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        homeserver_url: Option<String>,
        matrix: MatrixSession,
    },
}

impl StoredSession {
    pub fn from_oauth(homeserver: String, homeserver_url: String, session: &OAuthSession) -> Self {
        Self::OAuth {
            homeserver,
            homeserver_url: Some(homeserver_url),
            client_id: session.client_id.as_str().to_owned(),
            user: session.user.clone(),
        }
    }

    pub fn from_matrix(homeserver: String, homeserver_url: String, session: MatrixSession) -> Self {
        Self::Matrix {
            homeserver,
            homeserver_url: Some(homeserver_url),
            matrix: session,
        }
    }

    pub fn homeserver(&self) -> &str {
        match self {
            Self::OAuth { homeserver, .. } | Self::Matrix { homeserver, .. } => homeserver,
        }
    }

    pub fn homeserver_url(&self) -> Option<&str> {
        match self {
            Self::OAuth { homeserver_url, .. } | Self::Matrix { homeserver_url, .. } => {
                homeserver_url.as_deref()
            }
        }
    }

    /// The SDK session to restore, whichever auth API owns it.
    pub fn into_auth_session(self) -> AuthSession {
        match self {
            Self::OAuth {
                client_id, user, ..
            } => AuthSession::OAuth(
                OAuthSession {
                    client_id: ClientId::new(client_id),
                    user,
                }
                .into(),
            ),
            Self::Matrix { matrix, .. } => AuthSession::Matrix(matrix),
        }
    }
}

/// Whether the stores were created under the key. Opening a plaintext
/// store with one mints a fresh cipher and turns it into garbage. An error is
/// "could not look", never "not encrypted".
pub fn store_marked_encrypted(paths: &Paths) -> std::io::Result<bool> {
    paths.store.join(".encrypted").try_exists()
}

/// Stores and session file are separate facts: the marker never changes
/// side, the session file follows whatever key exists at each write.
pub struct StorageState {
    /// The SQLite stores (state, crypto, event cache) are encrypted. `None`:
    /// the marker could not be read.
    pub store_encrypted: Option<bool>,
    /// A session file exists.
    pub session_present: bool,
    /// That session file is an encryption envelope rather than plaintext.
    pub session_encrypted: bool,
    /// A store key is available in this process. False means the secrets
    /// service could not deliver one, so nothing can be encrypted right now.
    pub key_available: bool,
}

impl StorageState {
    /// Everything on disk encrypted. No session file yet counts as
    /// encrypted - there is nothing else to protect.
    pub fn fully_encrypted(&self) -> bool {
        self.store_encrypted == Some(true) && (!self.session_present || self.session_encrypted)
    }

    /// Only a store known to be plaintext may be offered the way over.
    pub fn can_encrypt(&self) -> bool {
        self.key_available && self.store_encrypted == Some(false)
    }
}

/// Reads the storage state without opening anything.
pub fn storage_state(paths: &Paths, key: Option<&StoreKey>) -> StorageState {
    let (session_present, session_encrypted) = match std::fs::read(&paths.session_file) {
        Ok(mut bytes) => {
            // Only the shape is looked at, and the buffer goes away right
            // after: it holds an access token either way.
            let encrypted = serde_json::from_slice::<EncryptedEnvelope>(&bytes).is_ok();
            bytes.zeroize();
            (true, encrypted)
        }
        // "Could not read" is not "not there": an unreadable file counts as
        // present and not known to be encrypted.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (false, false),
        Err(_) => (true, false),
    };

    StorageState {
        store_encrypted: store_marked_encrypted(paths).ok(),
        session_present,
        session_encrypted,
        key_available: key.is_some(),
    }
}

/// Open under the key, open an existing plaintext store, or refuse.
/// Every doubtful case takes the answer that changes nothing on disk.
fn store_plan<'a>(paths: &Paths, key: Option<&'a StoreKey>) -> Result<Option<&'a StoreKey>, String> {
    let marked = store_marked_encrypted(paths)
        .map_err(|error| format!("whether the local store is encrypted could not be read: {}", error.kind()))?;
    if marked {
        // The SDK does *not* refuse a missing key: with `None` it opens
        // cipherless and writes plaintext beside the ciphertext. So this does.
        let key = key.ok_or("the local store is encrypted and its key is not available")?;
        return Ok(Some(key));
    }

    let fresh = match std::fs::read_dir(&paths.store) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    };
    if !fresh {
        return Ok(None);
    }

    let key = key.ok_or("no store key: the local store is not created unencrypted")?;
    // Marker before the store exists: losing it flips the store back to "open
    // without key". The directory may not be there yet.
    std::fs::create_dir_all(&paths.store)
        .map_err(|error| format!("the store directory could not be created: {error}"))?;
    std::fs::write(paths.store.join(".encrypted"), b"xmatic store key v1\n")
        .map_err(|error| format!("the store could not be marked as encrypted: {error}"))?;
    Ok(Some(key))
}

/// A name to discover, or an address already resolved (no network).
pub enum Target<'a> {
    Discover(&'a str),
    Resolved(&'a str),
}

/// Why no client: only `Store` is about the data.
pub enum BuildFailure {
    /// `store_plan` refused.
    Refused(String),
    /// The local stores did not open.
    Store(String),
    /// Everything else: discovery, the network, an unparsable address.
    Unreachable(String),
}

impl std::fmt::Display for BuildFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(message) => f.write_str(message),
            Self::Store(message) => write!(f, "the local data could not be opened: {message}"),
            Self::Unreachable(message) => write!(f, "homeserver unreachable: {message}"),
        }
    }
}

/// Builds a client for `server` - server name or full URL. `store_plan`
/// decides the store; a new one is never created without a key.
pub async fn build_client(
    server: &str,
    paths: &Paths,
    key: Option<&StoreKey>,
) -> Result<Client, String> {
    build_client_at(Target::Discover(server), paths, key)
        .await
        .map_err(|failure| failure.to_string())
}

/// A client without a store, for questions asked before any sign-in.
pub async fn build_storeless_client(server: &str) -> Result<Client, String> {
    Client::builder()
        .server_name_or_homeserver_url(server)
        .respect_login_well_known(false)
        .build()
        .await
        .map_err(|error| crate::text::scrub_ids(&error.to_string()))
}

/// Set in the woken process: one attempt per request, no retry, no server-named
/// wait. A token refresh is a request of its own; the yield's abort ends the rest.
pub static BOUNDED_REQUESTS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// One HTTP attempt; under `pushcmd::YIELD_FINISH`.
pub const BOUNDED_REQUEST: std::time::Duration = std::time::Duration::from_secs(6);

/// The SDK's own default, which a client of ours does not inherit.
const REQUEST: std::time::Duration = std::time::Duration::from_secs(30);

/// The SDK's own client pings every 10 s and hangs up after 5: an upload on a slow uplink
/// holds the answer back longer than that. Measured: cut after 15 s at 1 Mbit/s.
/// `limit` holds for what carries none itself: the SDK's token requests.
fn http_client(limit: std::time::Duration) -> Result<reqwest::Client, BuildFailure> {
    reqwest::Client::builder()
        .timeout(limit)
        .user_agent("matrix-rust-sdk")
        .tls_version_min(reqwest::tls::Version::TLS_1_2)
        .http2_keep_alive_interval(std::time::Duration::from_secs(30))
        .http2_keep_alive_timeout(std::time::Duration::from_secs(120))
        .http2_keep_alive_while_idle(true)
        .build()
        .map_err(|error| BuildFailure::Refused(crate::text::scrub_ids(&error.to_string())))
}

pub async fn build_client_at(
    target: Target<'_>,
    paths: &Paths,
    key: Option<&StoreKey>,
) -> Result<Client, BuildFailure> {
    let store_key = store_plan(paths, key).map_err(BuildFailure::Refused)?;
    let store_config =
        SqliteStoreConfig::new(&paths.store).key(store_key.map(|key| key.as_slice()));

    // Search index follows the store's decision, password is the key in
    // base64: same directory, same key, so deriving one buys nothing.
    let search_store = match store_key {
        Some(key) => SearchIndexStoreKind::EncryptedDirectory(
            paths.search_index.clone(),
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &**key),
        ),
        None => SearchIndexStoreKind::UnencryptedDirectory(paths.search_index.clone()),
    };

    let builder = match target {
        Target::Discover(server) => Client::builder().server_name_or_homeserver_url(server),
        Target::Resolved(url) => Client::builder().homeserver_url(url),
    };
    let bounded = BOUNDED_REQUESTS.load(std::sync::atomic::Ordering::SeqCst);
    let builder = if bounded {
        builder.request_config(
            // `retry_limit(1)` is the SDK's "one attempt": it counts the first.
            matrix_sdk::config::RequestConfig::new()
                .timeout(BOUNDED_REQUEST)
                .retry_limit(1),
        )
    } else {
        builder
    };
    let client = builder
        .http_client(http_client(if bounded { BOUNDED_REQUEST } else { REQUEST })?)
        .search_index_store(search_store)
        // The homeserver stays what discovery decided. The SDK would otherwise
        // take `well_known` from the login answer, unchecked, http included.
        .respect_login_well_known(false)
        .sqlite_store_with_config_and_cache_path(store_config, None::<&Path>)
        .handle_refresh_tokens()
        // SingleProcess, and `src/instancelock.cpp` is what makes it true.
        // The multi-process lease costs ~50 fsyncs/s while the app idles.
        .cross_process_store_config(CrossProcessLockConfig::SingleProcess)
        // Threading on, or a thread is an empty page: the event cache keeps a
        // thread's events only behind this flag.
        .with_threading_support(ThreadingSupport::Enabled { with_subscriptions: false })
        // `AfterDecryptionFailure`, never `OneShot`: that one downloads once,
        // logs its failure and still reports the backup as enabled.
        .with_encryption_settings(EncryptionSettings {
            auto_enable_cross_signing: false,
            backup_download_strategy: BackupDownloadStrategy::AfterDecryptionFailure,
            auto_enable_backups: false,
        })
        .build()
        .await
        .map_err(|error| {
            let message = crate::text::scrub_ids(&error.to_string());
            match error {
                matrix_sdk::ClientBuildError::SqliteStore(_) => BuildFailure::Store(message),
                _ => BuildFailure::Unreachable(message),
            }
        });

    // The SDK creates its databases with the process umask. They hold the
    // device identity and the room keys.
    if client.is_ok() {
        restrict_store(paths);
    }
    // Before anything can load a room into the new client's event cache.
    if let Ok(client) = &client {
        crate::leftrooms::purge_forgotten_caches(client).await;
    }
    client
}

/// Encrypted `session.json`: a fresh `StoreCipher` per write, exported
/// under the store key. The same cipher the SDK's stores use.
#[derive(Serialize, Deserialize)]
struct EncryptedSession {
    cipher: String,
    data: String,
}

#[derive(Serialize, Deserialize)]
struct EncryptedEnvelope {
    encrypted: EncryptedSession,
}

/// Whether a plaintext write may replace what is at `path`: nothing there, or
/// plaintext. Unreadable counts as encrypted - refusing changes nothing.
fn replaceable_without_key(path: &Path) -> bool {
    match std::fs::read(path) {
        Ok(mut bytes) => {
            let encrypted = serde_json::from_slice::<EncryptedEnvelope>(&bytes).is_ok();
            bytes.zeroize();
            !encrypted
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Writes the session to disk with owner-only permissions, encrypted under the
/// store key. Plaintext only beside a legacy store: never over an encrypted file.
pub fn store(
    session: &StoredSession,
    path: &Path,
    key: Option<&StoreKey>,
) -> Result<(), std::io::Error> {
    let invalid = |error: String| std::io::Error::new(std::io::ErrorKind::InvalidData, error);

    let json = if let Some(key) = key {
        let cipher = StoreCipher::new().map_err(|error| invalid(error.to_string()))?;
        let engine = base64::engine::general_purpose::STANDARD;
        let envelope = EncryptedEnvelope {
            encrypted: EncryptedSession {
                cipher: engine.encode(
                    cipher
                        .export_with_key(&**key)
                        .map_err(|error| invalid(error.to_string()))?,
                ),
                data: engine.encode(
                    cipher
                        .encrypt_value(session)
                        .map_err(|error| invalid(error.to_string()))?,
                ),
            },
        };
        serde_json::to_vec_pretty(&envelope).map_err(|error| invalid(error.to_string()))?
    } else {
        if !replaceable_without_key(path) {
            return Err(invalid("the session is encrypted and its key is not available".to_owned()));
        }
        serde_json::to_vec_pretty(session).map_err(|error| invalid(error.to_string()))?
    };

    // Temp file, restricted, then renamed. `write` truncates in place, and
    // a short session file reads as `Locked`.
    write_private(path, &json)
}

/// Writes bytes to a private file the same way the session is written: temp
/// file at 0600, synced, renamed over the old one.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    let temporary = temporary_for(path);
    let written = (|| {
        use std::io::Write;
        let mut file = create_private(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    std::fs::rename(&temporary, path)?;
    restrict_permissions(path)
}

/// Creates a file only this user can read, without a moment at 0644 in
/// between.
#[cfg(unix)]
fn create_private(path: &Path) -> Result<std::fs::File, std::io::Error> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private(path: &Path) -> Result<std::fs::File, std::io::Error> {
    std::fs::File::create(path)
}

/// 0600 on everything in the store directory: matrix-sdk-sqlite creates
/// its databases with the process umask.
pub fn restrict_store(paths: &Paths) {
    let Ok(entries) = std::fs::read_dir(&paths.store) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let _ = restrict_permissions(&path);
        }
    }
}


/// What the session file amounts to. `Locked` may never be mistaken for
/// `None` - `None` is the one outcome a fresh login resets the store on.
pub enum LoadOutcome {
    /// No session file.
    None,
    /// A readable session.
    Session(StoredSession),
    /// An encrypted session that the available key (if any) does not open.
    Locked,
    /// Envelope in an unknown format, most likely from a newer build.
    Newer,
}

/// Reads the stored session. Both shapes load whatever key is at hand; a
/// plaintext file is rewritten encrypted after the next successful restore.
pub fn load(path: &Path, key: Option<&StoreKey>) -> LoadOutcome {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        // Only "no file" is "no session". Every other read error is a failed
        // look, and answering that with `None` costs the crypto store.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return LoadOutcome::None;
        }
        Err(_) => return LoadOutcome::Locked,
    };
    if let Ok(session) = serde_json::from_slice::<StoredSession>(&bytes) {
        return LoadOutcome::Session(session);
    }

    let Ok(envelope) = serde_json::from_slice::<EncryptedEnvelope>(&bytes) else {
        // Neither shape: locked rather than absent. Nothing here may lead to a
        // reset the user did not ask for.
        return LoadOutcome::Locked;
    };
    let Some(key) = key else {
        return LoadOutcome::Locked;
    };
    let engine = base64::engine::general_purpose::STANDARD;
    let decoded_cipher = match engine.decode(envelope.encrypted.cipher) {
        Ok(bytes) => bytes,
        Err(_) => return LoadOutcome::Locked,
    };
    // Wrong key: decryption fails. Unknown shape: fails before.
    let cipher = match StoreCipher::import_with_key(key.as_slice(), &decoded_cipher) {
        Ok(cipher) => cipher,
        Err(matrix_sdk_store_encryption::Error::Deserialization(_)) => return LoadOutcome::Newer,
        Err(_) => return LoadOutcome::Locked,
    };
    let decoded_data = match engine.decode(envelope.encrypted.data) {
        Ok(bytes) => bytes,
        Err(_) => return LoadOutcome::Locked,
    };
    match cipher.decrypt_value(&decoded_data) {
        Ok(session) => LoadOutcome::Session(session),
        Err(matrix_sdk_store_encryption::Error::Version(..)) => LoadOutcome::Newer,
        Err(_) => LoadOutcome::Locked,
    }
}

/// Removes the stored session. Missing files are not an error.
pub fn forget(path: &Path) {
    let _ = std::fs::remove_file(path);
    // A write that failed or died before its rename leaves its copy behind;
    // the second name is where the lists' copy went before.
    let _ = std::fs::remove_file(temporary_for(path));
    let _ = std::fs::remove_file(path.with_extension("new"));
}

/// Where a write goes before it is renamed into place.
fn temporary_for(path: &Path) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    path.with_file_name(name)
}

/// Throws away state and crypto stores. They belong to one device: kept
/// across a logout, the next login fails on the device ID.
pub fn reset_store(paths: &Paths) -> Result<(), std::io::Error> {
    if paths.store.exists() {
        std::fs::remove_dir_all(&paths.store)?;
    }
    // The search index goes with them: built from what the store held, and
    // the one place message text lives outside it.
    if paths.search_index.exists() {
        std::fs::remove_dir_all(&paths.search_index)?;
    }
    // And the push registration - it names a device about to stop existing
    // and its endpoint is a secret anyone holding it can push with.
    for file in std::iter::once(&paths.push_file).chain(&paths.push_state) {
        if file.exists() {
            std::fs::remove_file(file)?;
        }
    }
    crate::push::remove_registration(&paths.push_state[0])?;
    paths.prepare()
}

/// The sliding sync position lives in the crypto store, which a rebuild spares -
/// so it outlives one. It hangs off the connection's name.
fn sync_connection_file(paths: &Paths) -> PathBuf {
    paths.store.join(".sync-connection")
}

fn sync_generation(paths: &Paths) -> u32 {
    std::fs::read_to_string(sync_connection_file(paths))
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .unwrap_or(1)
}

/// The name this store syncs under. The first generation keeps the SDK's own
/// name, so a store that never needed a rebuild syncs on as it always did.
pub fn sync_connection_id(paths: &Paths) -> String {
    match sync_generation(paths) {
        1 => "room-list".to_owned(),
        generation => format!("room-list-{generation}"),
    }
}

/// Moves to the next connection, so the next sync starts from nothing.
pub fn advance_sync_connection(paths: &Paths) -> Result<(), std::io::Error> {
    let next = sync_generation(paths).saturating_add(1);
    std::fs::write(sync_connection_file(paths), next.to_string())
}

/// A damaged store cannot be told from a healthy one, so every store older than
/// this file moves on once and pays one full sync. A new one has nothing to carry.
pub fn migrate_sync_connection(paths: &Paths) -> Result<(), std::io::Error> {
    if sync_connection_file(paths).exists() {
        if sync_epoch(paths) < SYNC_EPOCH {
            advance_sync_connection(paths)?;
        }
    } else {
        let generation = if paths.store.join("matrix-sdk-state.sqlite3").exists() {
            2
        } else {
            1
        };
        std::fs::write(sync_connection_file(paths), generation.to_string())?;
    }
    std::fs::write(sync_epoch_file(paths), SYNC_EPOCH.to_string())
}

/// Raised when an SDK update empties the event cache under a kept position.
const SYNC_EPOCH: u32 = 3;

fn sync_epoch_file(paths: &Paths) -> PathBuf {
    paths.store.join(".sync-epoch")
}

fn sync_epoch(paths: &Paths) -> u32 {
    std::fs::read_to_string(sync_epoch_file(paths))
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .unwrap_or(1)
}

/// Drops what the next sync rebuilds: rooms, timelines and the search built
/// from them. Session, crypto store and the key marker stay - and because the
/// position lives in the store that stays, the next sync is told to forget it.
pub fn rebuild_store(paths: &Paths) -> Result<(), std::io::Error> {
    for database in ["matrix-sdk-state.sqlite3", "matrix-sdk-event-cache.sqlite3"] {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            match std::fs::remove_file(paths.store.join(format!("{database}{suffix}"))) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    if paths.search_index.exists() {
        std::fs::remove_dir_all(&paths.search_index)?;
    }
    paths.prepare()?;
    advance_sync_connection(paths)
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> Result<(), std::io::Error> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> Result<(), std::io::Error> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The SDK sends its token requests on the bare client: a silent server must not hold them.
    #[tokio::test]
    async fn the_own_http_client_gives_up_on_a_silent_server() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", silent.local_addr().unwrap());
        let Ok(client) = http_client(std::time::Duration::from_millis(200)) else {
            panic!("no client");
        };
        let asked = tokio::time::timeout(std::time::Duration::from_secs(10), client.get(address).send()).await;
        assert!(asked.expect("ended by itself").unwrap_err().is_timeout());
    }

    /// A directory of its own per test, removed at the end.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let mut path = std::env::temp_dir();
            path.push(format!(
                "xmatic-test-{name}-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("sandbox");
            Sandbox(path)
        }

        fn paths(&self) -> Paths {
            Paths::new(&self.0, &self.0)
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn a_key() -> StoreKey {
        Zeroizing::new([7u8; 32])
    }

    #[test]
    fn a_new_store_is_never_created_without_a_key() {
        let sandbox = Sandbox::new("fresh");
        let paths = sandbox.paths();
        assert!(store_plan(&paths, None).is_err());
        assert!(!paths.store.join(".encrypted").exists());
    }

    #[test]
    fn a_new_store_is_marked_before_it_exists() {
        let sandbox = Sandbox::new("marked");
        let paths = sandbox.paths();
        let key = a_key();
        assert!(store_plan(&paths, Some(&key)).expect("plan").is_some());
        assert!(paths.store.join(".encrypted").exists());
    }

    #[test]
    fn a_rebuild_keeps_the_device() {
        let sandbox = Sandbox::new("rebuild");
        let paths = sandbox.paths();
        std::fs::create_dir_all(&paths.store).expect("store");
        let kept = [
            ".encrypted",
            "matrix-sdk-crypto.sqlite3",
            "matrix-sdk-crypto.sqlite3-wal",
            "matrix-sdk-media.sqlite3",
        ];
        let gone = [
            "matrix-sdk-state.sqlite3",
            "matrix-sdk-state.sqlite3-wal",
            "matrix-sdk-state.sqlite3-shm",
            "matrix-sdk-event-cache.sqlite3",
        ];
        for name in kept.iter().chain(gone.iter()) {
            std::fs::write(paths.store.join(name), b"x").expect("file");
        }
        std::fs::write(&paths.session_file, b"x").expect("session");
        std::fs::create_dir_all(paths.search_index.join("room")).expect("index");

        rebuild_store(&paths).expect("rebuild");

        for name in kept {
            assert!(paths.store.join(name).exists(), "{name} must stay");
        }
        for name in gone {
            assert!(!paths.store.join(name).exists(), "{name} must go");
        }
        assert!(paths.session_file.exists());
        assert!(paths.search_index.exists() && !paths.search_index.join("room").exists());
        // The position lives in the crypto store, which stayed - so the next sync
        // runs under a name that has none.
        assert_eq!(sync_connection_id(&paths), "room-list-2");
        rebuild_store(&paths).expect("rebuild again");
        assert_eq!(sync_connection_id(&paths), "room-list-3");
    }

    #[test]
    fn a_store_that_was_never_rebuilt_keeps_the_sdks_own_connection() {
        let sandbox = Sandbox::new("connection");
        let paths = sandbox.paths();
        std::fs::create_dir_all(&paths.store).expect("store");
        assert_eq!(sync_connection_id(&paths), "room-list");
    }

    #[test]
    fn an_existing_store_moves_on_once_and_a_new_one_does_not() {
        let sandbox = Sandbox::new("migrate-existing");
        let paths = sandbox.paths();
        std::fs::create_dir_all(&paths.store).expect("store");
        std::fs::write(paths.store.join("matrix-sdk-state.sqlite3"), b"x").expect("state");

        migrate_sync_connection(&paths).expect("migrate");
        assert_eq!(sync_connection_id(&paths), "room-list-2");
        // Once, not on every start.
        migrate_sync_connection(&paths).expect("migrate again");
        assert_eq!(sync_connection_id(&paths), "room-list-2");

        let fresh = Sandbox::new("migrate-fresh");
        let fresh_paths = fresh.paths();
        std::fs::create_dir_all(&fresh_paths.store).expect("store");
        migrate_sync_connection(&fresh_paths).expect("migrate");
        assert_eq!(sync_connection_id(&fresh_paths), "room-list");
    }

    #[test]
    fn a_connection_from_before_the_epoch_moves_on_once() {
        let sandbox = Sandbox::new("epoch");
        let paths = sandbox.paths();
        std::fs::create_dir_all(&paths.store).expect("store");
        std::fs::write(paths.store.join(".sync-connection"), b"2").expect("connection");

        migrate_sync_connection(&paths).expect("migrate");
        assert_eq!(sync_connection_id(&paths), "room-list-3");
        migrate_sync_connection(&paths).expect("migrate again");
        assert_eq!(sync_connection_id(&paths), "room-list-3");
    }

    #[test]
    fn an_existing_plaintext_store_keeps_opening_in_the_clear() {
        let sandbox = Sandbox::new("legacy");
        let paths = sandbox.paths();
        std::fs::create_dir_all(&paths.store).expect("store");
        std::fs::write(paths.store.join("matrix-sdk-state.sqlite3"), b"x").expect("db");
        let key = a_key();
        // Neither with a key nor without it may the marker appear over data
        // that was written without one.
        assert!(store_plan(&paths, Some(&key)).expect("plan").is_none());
        assert!(store_plan(&paths, None).expect("plan").is_none());
        assert!(!paths.store.join(".encrypted").exists());
    }

    #[test]
    fn a_marked_store_without_its_key_is_refused() {
        let sandbox = Sandbox::new("locked");
        let paths = sandbox.paths();
        std::fs::create_dir_all(&paths.store).expect("store");
        std::fs::write(paths.store.join(".encrypted"), b"x").expect("marker");
        assert!(store_plan(&paths, None).is_err());
        let key = a_key();
        assert!(store_plan(&paths, Some(&key)).expect("plan").is_some());
    }

    #[test]
    fn an_unreadable_marker_is_not_a_plaintext_store() {
        let sandbox = Sandbox::new("marker");
        let paths = sandbox.paths();
        std::fs::create_dir_all(&paths.store).expect("store");
        std::fs::write(paths.store.join("matrix-sdk-state.sqlite3"), b"x").expect("db");
        // A link to itself: there, and not to be read, for root as well.
        std::os::unix::fs::symlink(".encrypted", paths.store.join(".encrypted")).expect("link");
        let key = a_key();
        assert!(store_marked_encrypted(&paths).is_err());
        assert!(store_plan(&paths, Some(&key)).is_err());
        assert!(store_plan(&paths, None).is_err());
        let state = storage_state(&paths, Some(&key));
        assert!(!state.fully_encrypted());
        assert!(!state.can_encrypt());
    }

    #[test]
    fn a_missing_session_file_is_none_and_an_unreadable_one_is_locked() {
        let sandbox = Sandbox::new("load");
        let paths = sandbox.paths();
        assert!(matches!(load(&paths.session_file, None), LoadOutcome::None));
        // A directory where a file is expected: readable metadata, unreadable
        // content - the shape a failed look has.
        std::fs::create_dir_all(&paths.session_file).expect("dir");
        assert!(matches!(load(&paths.session_file, None), LoadOutcome::Locked));
    }

    fn a_matrix_session() -> MatrixSession {
        serde_json::from_value(serde_json::json!({
            "user_id": "@someone:example.org",
            "device_id": "DEVICE",
            "access_token": "access",
            "refresh_token": "refresh",
        }))
        .expect("session")
    }

    #[test]
    fn a_session_file_without_the_resolved_address_still_loads() {
        let sandbox = Sandbox::new("no-url");
        let paths = sandbox.paths();
        let old = serde_json::json!({
            "homeserver": "example.org",
            "matrix": serde_json::to_value(a_matrix_session()).expect("json"),
        });
        std::fs::write(&paths.session_file, old.to_string()).expect("write");
        let LoadOutcome::Session(stored) = load(&paths.session_file, None) else {
            panic!("an old session file must load");
        };
        assert_eq!(stored.homeserver(), "example.org");
        assert_eq!(stored.homeserver_url(), None);
    }

    #[test]
    fn the_resolved_address_survives_the_encrypted_round_trip() {
        let sandbox = Sandbox::new("url");
        let paths = sandbox.paths();
        let key = a_key();
        let stored = StoredSession::from_matrix(
            "example.org".to_owned(),
            "https://matrix.example.org/".to_owned(),
            a_matrix_session(),
        );
        store(&stored, &paths.session_file, Some(&key)).expect("store");
        let LoadOutcome::Session(loaded) = load(&paths.session_file, Some(&key)) else {
            panic!("the session must load under its key");
        };
        assert_eq!(loaded.homeserver_url(), Some("https://matrix.example.org/"));
    }

    #[test]
    fn no_key_never_turns_an_encrypted_session_into_plaintext() {
        let sandbox = Sandbox::new("downgrade");
        let paths = sandbox.paths();
        let key = a_key();
        let stored = StoredSession::from_matrix(
            "example.org".to_owned(),
            "https://matrix.example.org/".to_owned(),
            a_matrix_session(),
        );
        store(&stored, &paths.session_file, Some(&key)).expect("store");
        let before = std::fs::read(&paths.session_file).expect("read");
        assert!(store(&stored, &paths.session_file, None).is_err());
        assert_eq!(std::fs::read(&paths.session_file).expect("read"), before);
        assert!(matches!(load(&paths.session_file, Some(&key)), LoadOutcome::Session(_)));
    }

    #[test]
    fn forgetting_takes_a_stranded_copy_along() {
        let sandbox = Sandbox::new("stranded");
        let paths = sandbox.paths();
        std::fs::write(&paths.session_file, b"{}").expect("session");
        let copy = temporary_for(&paths.session_file);
        std::fs::write(&copy, b"tokens").expect("copy");
        forget(&paths.session_file);
        assert!(!paths.session_file.exists());
        assert!(!copy.exists());
    }

    #[test]
    fn no_key_still_writes_beside_a_legacy_plaintext_session() {
        let sandbox = Sandbox::new("legacy");
        let paths = sandbox.paths();
        let stored = StoredSession::from_matrix(
            "example.org".to_owned(),
            "https://matrix.example.org/".to_owned(),
            a_matrix_session(),
        );
        store(&stored, &paths.session_file, None).expect("fresh");
        store(&stored, &paths.session_file, None).expect("over plaintext");
        assert!(matches!(load(&paths.session_file, None), LoadOutcome::Session(_)));
    }

    #[test]
    fn a_wrong_key_is_locked_and_an_unknown_format_is_newer() {
        let sandbox = Sandbox::new("newer");
        let paths = sandbox.paths();
        let key = a_key();
        let stored = StoredSession::from_matrix(
            "example.org".to_owned(),
            "https://matrix.example.org/".to_owned(),
            a_matrix_session(),
        );
        store(&stored, &paths.session_file, Some(&key)).expect("store");
        let other: StoreKey = Zeroizing::new([9u8; 32]);
        assert!(matches!(load(&paths.session_file, Some(&other)), LoadOutcome::Locked));

        // An unparsable export: what a later format looks like.
        let engine = base64::engine::general_purpose::STANDARD;
        let foreign = serde_json::json!({
            "encrypted": {
                "cipher": engine.encode(rmp_serde::to_vec(&"a later format").expect("rmp")),
                "data": engine.encode(b"irrelevant"),
            }
        });
        std::fs::write(&paths.session_file, foreign.to_string()).expect("write");
        assert!(matches!(load(&paths.session_file, Some(&key)), LoadOutcome::Newer));
        // Never a way into a fresh login.
        assert!(!matches!(load(&paths.session_file, None), LoadOutcome::None));
    }
}
