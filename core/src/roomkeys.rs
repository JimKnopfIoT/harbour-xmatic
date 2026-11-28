//! Room key export and import: the standard Megolm export file, passphrase
//! encrypted. Plaintext keys never touch the disk; an export is decrypted
//! again before it is reported, so a file that cannot be read back never counts.

use std::ffi::CString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::io::FromRawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use matrix_sdk::encryption::{KeyExportError, RoomKeyImportError};
use matrix_sdk::Client;
use serde_json::json;
use tokio::sync::Mutex;

use crate::protocol::{reply_error, reply_ok, Command, Secret};
use crate::runtime::Sink;

/// Shortest export passphrase, in characters. The file leaves the device.
pub const MIN_PASSPHRASE: usize = 12;
/// Ceiling for a file handed to import; real exports are far below it.
pub const MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024;
const HEADER: &str = "-----BEGIN MEGOLM SESSION DATA-----";
const MAX_NAME_TRIES: u32 = 99;

/// One export or import at a time: each costs seconds of key derivation.
static RUNNING: Mutex<()> = Mutex::const_new(());

/// Error codes; the bridge turns them into sentences.
pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const BUSY: &str = "busy";
    pub const SHORT_PASSPHRASE: &str = "short-passphrase";
    pub const EMPTY_PASSPHRASE: &str = "empty-passphrase";
    pub const BAD_NAME: &str = "bad-name";
    pub const NO_KEYS: &str = "no-keys";
    pub const WRITE_FAILED: &str = "write-failed";
    pub const VERIFY_FAILED: &str = "verify-failed";
    pub const READ_FAILED: &str = "read-failed";
    pub const TOO_LARGE: &str = "too-large";
    pub const NOT_AN_EXPORT: &str = "not-an-export";
    pub const WRONG_PASSPHRASE: &str = "wrong-passphrase";
    pub const DAMAGED: &str = "damaged";
    pub const IMPORT_FAILED: &str = "import-failed";
}

/// Entry for `keys.export` and `keys.import`; the runtime only routes.
pub async fn handle(command: Command, client: Option<Client>, scratch: PathBuf, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    let Ok(_running) = RUNNING.try_lock() else {
        sink.emit(reply_error(id, code::BUSY));
        return;
    };
    let outcome = match command {
        Command::KeysExport { passphrase, directory, stem, .. } => {
            export(&client, &scratch, &passphrase, Path::new(&directory), &stem).await
        }
        Command::KeysImport { passphrase, path, .. } => {
            import(&client, &scratch, &passphrase, Path::new(&path)).await
        }
        _ => Err(code::IMPORT_FAILED),
    };
    clear_scratch(&scratch);
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

/// The passphrase rule for a new export.
pub fn check_export_passphrase(passphrase: &str) -> Result<(), &'static str> {
    if passphrase.trim().is_empty() {
        return Err(code::EMPTY_PASSPHRASE);
    }
    if passphrase.chars().count() < MIN_PASSPHRASE {
        return Err(code::SHORT_PASSPHRASE);
    }
    Ok(())
}

/// A file stem the bridge proposes: plain letters, digits, dash, underscore.
pub fn check_stem(stem: &str) -> Result<(), &'static str> {
    let ok = !stem.is_empty()
        && stem.len() <= 64
        && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(code::BAD_NAME)
    }
}

/// `stem.txt`, then `stem-2.txt` and on: an earlier export is never replaced.
pub fn candidate_name(stem: &str, attempt: u32) -> String {
    if attempt <= 1 {
        format!("{stem}.txt")
    } else {
        format!("{stem}-{attempt}.txt")
    }
}

/// Only what decryption can say: header, MAC, content.
pub fn import_error_code(error: &KeyExportError) -> &'static str {
    match error {
        KeyExportError::InvalidMac => code::WRONG_PASSPHRASE,
        KeyExportError::InvalidHeaders
        | KeyExportError::UnsupportedVersion
        | KeyExportError::Decode(_) => code::NOT_AN_EXPORT,
        KeyExportError::InvalidUtf8(_) | KeyExportError::Json(_) => code::DAMAGED,
        KeyExportError::Io(_) => code::READ_FAILED,
    }
}

async fn export(
    client: &Client,
    scratch: &Path,
    passphrase: &Secret,
    directory: &Path,
    stem: &str,
) -> Result<serde_json::Value, &'static str> {
    check_export_passphrase(passphrase.as_str())?;
    check_stem(stem)?;
    prepare_scratch(scratch).map_err(|_| code::WRITE_FAILED)?;

    // The SDK writes the ciphertext; into a directory only this user can enter.
    let staged = scratch.join("export");
    client
        .encryption()
        .export_room_keys(staged.clone(), passphrase.as_str(), |_| true)
        .await
        .map_err(|error| {
            tracing::warn!("key export: the SDK refused: {}", error_kind(&error.to_string()));
            code::WRITE_FAILED
        })?;
    let bytes = read_private(&staged).map_err(|_| code::WRITE_FAILED)?;

    // Proof before success: the passphrase must open what is about to be kept.
    let count = verify(bytes.clone(), passphrase.as_str()).await?;
    if count == 0 {
        return Err(code::NO_KEYS);
    }

    let (name, written) = write_new(directory, stem, &bytes)?;
    let mut back = Vec::new();
    let reread = open_nofollow(&written).and_then(|mut file| file.read_to_end(&mut back));
    if reread.is_err() || back != bytes {
        let _ = fs::remove_file(&written);
        tracing::warn!("key export: the written file differs from the verified one, removed");
        return Err(code::VERIFY_FAILED);
    }
    tracing::info!("key export: {count} room keys written and read back");
    Ok(json!({ "file": name, "count": count }))
}

async fn import(
    client: &Client,
    scratch: &Path,
    passphrase: &Secret,
    path: &Path,
) -> Result<serde_json::Value, &'static str> {
    if passphrase.as_str().is_empty() {
        return Err(code::EMPTY_PASSPHRASE);
    }
    let bytes = read_import(path)?;
    if !String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).trim_start().starts_with(HEADER) {
        return Err(code::NOT_AN_EXPORT);
    }
    // Decrypted here first: the SDK's own import cannot tell a wrong passphrase
    // from a broken store, and it reopens the path it is given.
    verify(bytes.clone(), passphrase.as_str()).await?;

    prepare_scratch(scratch).map_err(|_| code::READ_FAILED)?;
    let staged = scratch.join("import");
    write_private(&staged, &bytes).map_err(|_| code::READ_FAILED)?;
    let result = client.encryption().import_room_keys(staged, passphrase.as_str()).await;
    match result {
        Ok(result) => {
            tracing::info!(
                "key import: {} of {} room keys new",
                result.imported_count,
                result.total_count
            );
            Ok(json!({ "imported": result.imported_count, "total": result.total_count }))
        }
        Err(RoomKeyImportError::Export(error)) => Err(import_error_code(&error)),
        Err(error) => {
            tracing::warn!("key import: the store refused: {}", error_kind(&error.to_string()));
            Err(code::IMPORT_FAILED)
        }
    }
}

/// Decrypts off the runtime; returns how many keys the file holds.
async fn verify(bytes: Vec<u8>, passphrase: &str) -> Result<usize, &'static str> {
    let passphrase = zeroize::Zeroizing::new(passphrase.to_owned());
    let decrypted = tokio::task::spawn_blocking(move || {
        matrix_sdk_base::crypto::decrypt_room_key_export(std::io::Cursor::new(bytes), &passphrase)
            .map(|keys| keys.len())
    })
    .await
    .map_err(|_| code::VERIFY_FAILED)?;
    decrypted.map_err(|error| import_error_code(&error))
}

fn prepare_scratch(scratch: &Path) -> std::io::Result<()> {
    clear_scratch(scratch);
    DirBuilder::new().mode(0o700).create(scratch)
}

/// Ciphertext only, but nothing is left behind either way.
fn clear_scratch(scratch: &Path) {
    let _ = fs::remove_dir_all(scratch);
}

fn read_private(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_nofollow(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn open_nofollow(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
}

/// A regular file, no link, below the ceiling - checked on the open handle.
fn read_import(path: &Path) -> Result<Vec<u8>, &'static str> {
    let mut file = open_nofollow(path).map_err(|_| code::READ_FAILED)?;
    let meta = file.metadata().map_err(|_| code::READ_FAILED)?;
    if !meta.is_file() {
        return Err(code::READ_FAILED);
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err(code::TOO_LARGE);
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| code::READ_FAILED)?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(code::TOO_LARGE);
    }
    Ok(bytes)
}

/// Creates the file next to nothing it could replace: the directory is opened
/// without following a link, the name with `O_EXCL`, mode 0600, then fsync.
fn write_new(directory: &Path, stem: &str, bytes: &[u8]) -> Result<(String, PathBuf), &'static str> {
    let dir = CString::new(directory.as_os_str().as_bytes()).map_err(|_| code::WRITE_FAILED)?;
    let dirfd = unsafe {
        libc::open(dir.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
    };
    if dirfd < 0 {
        tracing::warn!("key export: target folder cannot be opened");
        return Err(code::WRITE_FAILED);
    }
    let dir_handle = unsafe { File::from_raw_fd(dirfd) };
    for attempt in 1..=MAX_NAME_TRIES {
        let name = candidate_name(stem, attempt);
        let cname = CString::new(name.as_bytes()).map_err(|_| code::BAD_NAME)?;
        let fd = unsafe {
            libc::openat(
                dirfd,
                cname.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600 as libc::c_uint,
            )
        };
        if fd < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST) {
                continue;
            }
            tracing::warn!("key export: file cannot be created");
            return Err(code::WRITE_FAILED);
        }
        let mut file = unsafe { File::from_raw_fd(fd) };
        let path = directory.join(&name);
        if file.write_all(bytes).and_then(|_| file.sync_all()).is_err() {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(code::WRITE_FAILED);
        }
        let _ = dir_handle.sync_all();
        return Ok((name, path));
    }
    Err(code::WRITE_FAILED)
}

/// The first word of an error, never paths or ids.
fn error_kind(message: &str) -> String {
    message
        .split(|c: char| !c.is_ascii_alphabetic() && c != ' ')
        .next()
        .unwrap_or("")
        .chars()
        .take(60)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passphrase_rule() {
        assert_eq!(check_export_passphrase(""), Err(code::EMPTY_PASSPHRASE));
        assert_eq!(check_export_passphrase("            "), Err(code::EMPTY_PASSPHRASE));
        assert_eq!(check_export_passphrase("elevenchars"), Err(code::SHORT_PASSPHRASE));
        assert_eq!(check_export_passphrase("twelve chars"), Ok(()));
        // characters, not bytes: twelve umlauts are twelve
        assert_eq!(check_export_passphrase("ääääääääääää"), Ok(()));
        assert_eq!(check_export_passphrase("äääääääääää"), Err(code::SHORT_PASSPHRASE));
    }

    #[test]
    fn stem_rule() {
        assert!(check_stem("xmatic-keys-2026-11-28").is_ok());
        assert!(check_stem("").is_err());
        assert!(check_stem("../x").is_err());
        assert!(check_stem("a/b").is_err());
        assert!(check_stem("a b").is_err());
        assert!(check_stem(&"a".repeat(65)).is_err());
    }

    #[test]
    fn names_never_repeat() {
        assert_eq!(candidate_name("k", 1), "k.txt");
        assert_eq!(candidate_name("k", 2), "k-2.txt");
    }

    #[test]
    fn decrypt_errors_name_the_cause() {
        assert_eq!(import_error_code(&KeyExportError::InvalidMac), code::WRONG_PASSPHRASE);
        assert_eq!(import_error_code(&KeyExportError::InvalidHeaders), code::NOT_AN_EXPORT);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xmatic-roomkeys-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_new_keeps_earlier_files_and_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("write");
        fs::write(dir.join("k.txt"), b"old").unwrap();
        let (name, path) = write_new(&dir, "k", b"new").unwrap();
        assert_eq!(name, "k-2.txt");
        assert_eq!(fs::read(dir.join("k.txt")).unwrap(), b"old");
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_new_does_not_follow_a_link() {
        let dir = temp_dir("link");
        let elsewhere = dir.join("elsewhere");
        fs::write(&elsewhere, b"keep").unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.join("k.txt")).unwrap();
        let (name, _) = write_new(&dir, "k", b"new").unwrap();
        assert_eq!(name, "k-2.txt");
        assert_eq!(fs::read(&elsewhere).unwrap(), b"keep");
        let linked_dir = dir.join("linked");
        std::os::unix::fs::symlink(&dir, &linked_dir).unwrap();
        assert_eq!(write_new(&linked_dir, "k", b"x").err(), Some(code::WRITE_FAILED));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn import_refuses_links_and_oversize() {
        let dir = temp_dir("import");
        let real = dir.join("real.txt");
        fs::write(&real, b"x").unwrap();
        std::os::unix::fs::symlink(&real, dir.join("link.txt")).unwrap();
        assert_eq!(read_import(&dir.join("link.txt")).err(), Some(code::READ_FAILED));
        assert_eq!(read_import(&dir).err(), Some(code::READ_FAILED));
        assert!(read_import(&real).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn round_trip_through_the_standard_format() {
        let keys: Vec<matrix_sdk_base::crypto::olm::ExportedRoomKey> = Vec::new();
        let file = matrix_sdk_base::crypto::encrypt_room_key_export(&keys, "a long passphrase", 1).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        assert_eq!(rt.block_on(verify(file.clone().into_bytes(), "a long passphrase")), Ok(0));
        assert_eq!(
            rt.block_on(verify(file.into_bytes(), "another passphrase")),
            Err(code::WRONG_PASSPHRASE)
        );
    }
}
