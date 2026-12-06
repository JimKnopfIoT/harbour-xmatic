//! Linking devices by QR code (MSC4108), in both roles and both directions:
//! a new device signs in from one already signed in ("login"), or a signed-in
//! device lets a new one in ("grant"); either side may show or scan the code.
//! Progress goes out as `qr.progress` with the role and a stage.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use futures_util::{FutureExt, StreamExt};
use matrix_sdk::authentication::oauth::qrcode::{
    CheckCodeSender, ContinuationMessageSender, GeneratedQrProgress, GrantLoginProgress,
    LoginProgress, Msc4108IntentData, QRCodeGrantLoginError, QRCodeLoginError, QrCodeData,
    QrCodeIntentData, QrProgress,
};
use matrix_sdk::authentication::oauth::ClientRegistrationData;
use matrix_sdk::Client;
use serde_json::{json, Value};

use crate::protocol::{event, reply_error, reply_ok, Command};
use crate::runtime::Sink;
use crate::text::scrub_ids;

const FEATURE: &str = "org.matrix.msc4108";
/// The largest camera frame decoded, per side: more is only slower.
const MAX_FRAME_SIDE: usize = 1280;

/// Whoever showed the code types the other side's two digits; they go back here.
static CHECK: Mutex<Option<CheckCodeSender>> = Mutex::new(None);
/// A grant waits for the browser confirmation; "continue" resumes it.
static CONTINUE: Mutex<Option<ContinuationMessageSender>> = Mutex::new(None);
/// A shown code the server let expire before anyone scanned it is replaced, this often.
const RENEWALS: usize = 10;

/// The running grant, so it can be cancelled.
static GRANT: Mutex<Option<tokio::task::JoinHandle<()>>> = Mutex::new(None);
/// Raised by every new link and every cancel: a late step of an older one is dropped.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Starts a link: older ones fall silent. Raised before the slots are emptied, so
/// no late step of an older run stores a sender after; a waiting grant's comes back.
fn begin() -> (u64, Option<ContinuationMessageSender>) {
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    CHECK.lock().unwrap_or_else(|p| p.into_inner()).take();
    let waiting = CONTINUE.lock().unwrap_or_else(|p| p.into_inner()).take();
    (generation, waiting)
}

fn current(generation: u64) -> bool {
    GENERATION.load(Ordering::Acquire) == generation
}

/// Stores a waiting sender only for the link still running.
fn hold<T>(slot: &Mutex<Option<T>>, generation: u64, value: T) {
    let mut held = slot.lock().unwrap_or_else(|p| p.into_inner());
    if current(generation) {
        *held = Some(value);
    }
}

fn progress(sink: &Sink, generation: u64, role: &str, stage: &str, extra: Value) {
    if !current(generation) {
        return;
    }
    let mut data = json!({ "role": role, "stage": stage });
    if let (Some(d), Some(e)) = (data.as_object_mut(), extra.as_object()) {
        d.extend(e.clone());
    }
    sink.emit(event("qr.progress", data));
}

/// Whether the homeserver offers the rendezvous a link needs.
async fn offered(client: &Client) -> Result<(), String> {
    let versions = client
        .supported_versions()
        .await
        .map_err(|error| format!("the homeserver could not be asked: {}", scrub_ids(&error.to_string())))?;
    if versions.features.iter().any(|feature| feature.as_str() == FEATURE) {
        Ok(())
    } else {
        Err("this homeserver does not offer linking by QR code".to_owned())
    }
}

/// The QR code as rows of modules, `1` dark: drawn by the page, never an image file.
fn modules(data: &[u8]) -> Option<(usize, String)> {
    let code = qrcode::QrCode::new(data).ok()?;
    let width = code.width();
    let bits = code
        .to_colors()
        .into_iter()
        .map(|color| if color == qrcode::Color::Dark { '1' } else { '0' })
        .collect();
    Some((width, bits))
}

fn show_code(sink: &Sink, generation: u64, role: &str, data: &QrCodeData) {
    match modules(&data.to_bytes()) {
        Some((size, bits)) => progress(sink, generation, role, "code", json!({ "size": size, "modules": bits })),
        None => progress(sink, generation, role, "unrenderable", json!({})),
    }
}

fn describe(error: QRCodeLoginError) -> String {
    match error {
        QRCodeLoginError::NotFound => "the QR code has expired; start again".to_owned(),
        QRCodeLoginError::LoginFailure { reason, .. } => {
            scrub_ids(&format!("the other device declined: {reason:?}"))
        }
        other => scrub_ids(&format!("linking failed: {other}")),
    }
}

/// A shown code that expired unscanned is replaced rather than ended.
fn renews(expired: bool, scanned: &AtomicBool, renewals: &mut usize) -> bool {
    let again = expired && !scanned.load(Ordering::Acquire) && *renewals < RENEWALS;
    if again {
        *renewals += 1;
    }
    again
}

/// A host name, not an address literal, `localhost` or `.local`. A name can
/// still resolve into the local network; this only keeps the obvious out.
fn public_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    name.contains('.')
        && !name.ends_with(".local")
        && !name.ends_with(".localhost")
        && name.parse::<std::net::IpAddr>().is_err()
        && !name.contains(['/', '@', ':', '[', ']'])
}

/// Where a scanned code may send this device: a public host name over https.
fn public_https(url: &url::Url) -> bool {
    url.scheme() == "https" && matches!(url.host(), Some(url::Host::Domain(name)) if public_name(name))
}

/// A scanned code, as the page hands it in (base64 of the raw bytes).
pub fn parse(scanned: &str) -> Result<QrCodeData, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(scanned)
        .map_err(|_| "the scanned code is not readable".to_owned())?;
    let data = QrCodeData::from_bytes(&bytes).map_err(|_| "this QR code is not a device link".to_owned())?;
    // A server name may carry a port (`example.org:8448`); the name is what is checked.
    let host = |server: &str| match server.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name.to_owned(),
        _ => server.to_owned(),
    };
    if server_of(&data).is_some_and(|server| !public_name(&host(&server))) {
        return Err("this QR code names a homeserver that is not a public host name".to_owned());
    }
    match data.intent_data() {
        QrCodeIntentData::Msc4108 { rendezvous_url, .. } if public_https(rendezvous_url) => Ok(data),
        QrCodeIntentData::Msc4108 { .. } => Err("this QR code points to a server that is not reached over https".to_owned()),
        QrCodeIntentData::Msc4388 { .. } => {
            Err("this QR code uses a newer kind of device link that xmatic does not speak yet".to_owned())
        }
    }
}

/// The homeserver a code shown by a signed-in device names; the new device signs in there.
pub fn server_of(data: &QrCodeData) -> Option<String> {
    match data.intent_data() {
        QrCodeIntentData::Msc4108 { data: Msc4108IntentData::Reciprocate { server_name }, .. } => {
            Some(server_name.clone())
        }
        _ => None,
    }
}

/// Finds a QR code in a greyscale frame (one byte per pixel, rows of `width`).
pub fn decode(grey: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width > MAX_FRAME_SIDE || height > MAX_FRAME_SIDE {
        return None;
    }
    if grey.len() != width.checked_mul(height)? {
        return None;
    }
    let mut image = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| grey[y * width + x]);
    for grid in image.detect_grids() {
        let mut bytes = Vec::new();
        if grid.decode_to(&mut bytes).is_ok() && !bytes.is_empty() {
            return Some(bytes);
        }
    }
    None
}

/// This device signs in: it shows a code (`scanned` empty) or scans the other's.
pub async fn login(client: &Client, sink: Arc<Sink>, scanned: Option<QrCodeData>) -> Result<(), String> {
    let (generation, waiting) = begin();
    if let Some(waiting) = waiting {
        tokio::spawn(async move {
            let _ = waiting.cancel().await;
        });
    }
    let outcome = login_flow(client, sink, scanned, generation).await;
    if current(generation) {
        CHECK.lock().unwrap_or_else(|p| p.into_inner()).take();
    }
    outcome
}

async fn login_flow(client: &Client, sink: Arc<Sink>, scanned: Option<QrCodeData>, generation: u64) -> Result<(), String> {
    offered(client).await?;
    let metadata = crate::login::client_metadata().map_err(|error| format!("client metadata: {error}"))?;
    let registration = ClientRegistrationData::new(metadata);
    let oauth = client.oauth();
    let outcome = match scanned {
        None => {
            let mut renewals = 0;
            loop {
                let scanned = Arc::new(AtomicBool::new(false));
                let flow = oauth.login_with_qr_code(Some(&registration)).generate();
                let mut steps = flow.subscribe_to_progress();
                let sink = sink.clone();
                let seen = scanned.clone();
                let forward = tokio::spawn(async move {
                    while let Some(step) = steps.next().await {
                        match step {
                            LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(data)) => {
                                show_code(&sink, generation, "login", &data)
                            }
                            LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(sender)) => {
                                seen.store(true, Ordering::Release);
                                hold(&CHECK, generation, sender);
                                progress(&sink, generation, "login", "scanned", json!({}));
                            }
                            other => login_step(&sink, generation, other.map_q()),
                        }
                    }
                });
                let outcome = flow.await;
                forward.abort();
                if renews(matches!(outcome, Err(QRCodeLoginError::NotFound)), &scanned, &mut renewals) {
                    continue;
                }
                break outcome;
            }
        }
        Some(data) => {
            let flow = oauth.login_with_qr_code(Some(&registration)).scan(&data);
            let mut steps = flow.subscribe_to_progress();
            let sink = sink.clone();
            let forward = tokio::spawn(async move {
                while let Some(step) = steps.next().await {
                    match step {
                        LoginProgress::EstablishingSecureChannel(QrProgress { check_code }) => {
                            progress(&sink, generation, "login", "check", json!({ "code": format!("{check_code:02}") }))
                        }
                        other => login_step(&sink, generation, other.map_q()),
                    }
                }
            });
            let outcome = flow.await;
            forward.abort();
            outcome
        }
    };
    outcome.map_err(describe)
}

/// The steps both login ways share.
fn login_step(sink: &Sink, generation: u64, step: LoginProgress<()>) {
    match step {
        LoginProgress::WaitingForToken { user_code } => {
            progress(sink, generation, "login", "waiting", json!({ "userCode": user_code }))
        }
        LoginProgress::SyncingSecrets => progress(sink, generation, "login", "syncing", json!({})),
        LoginProgress::Starting | LoginProgress::Done | LoginProgress::EstablishingSecureChannel(()) => {}
    }
}

trait WithoutChannel {
    fn map_q(self) -> LoginProgress<()>;
}

impl<Q> WithoutChannel for LoginProgress<Q> {
    fn map_q(self) -> LoginProgress<()> {
        match self {
            LoginProgress::Starting => LoginProgress::Starting,
            LoginProgress::EstablishingSecureChannel(_) => LoginProgress::EstablishingSecureChannel(()),
            LoginProgress::WaitingForToken { user_code } => LoginProgress::WaitingForToken { user_code },
            LoginProgress::SyncingSecrets => LoginProgress::SyncingSecrets,
            LoginProgress::Done => LoginProgress::Done,
        }
    }
}

/// This signed-in device lets a new one in: shows a code (`scanned` empty) or
/// scans the new device's. Runs as its own task; the end is a `done` or `failed` stage.
pub fn grant(client: Client, sink: Arc<Sink>, scanned: Option<QrCodeData>) {
    // One lock over cancel, start and store: two grants at once leave no orphan.
    let mut running = GRANT.lock().unwrap_or_else(|p| p.into_inner());
    let (generation, old_waiting) = begin();
    // Chained, not cut: an older grace still tells its device, and a cancel waits for all.
    let older = RETIRING.lock().unwrap_or_else(|p| p.into_inner()).take();
    let old_task = running.take();
    let retiring = tokio::spawn(async move {
        finish(old_task, old_waiting).await;
        if let Some(older) = older {
            let _ = older.await;
        }
    });
    *RETIRING.lock().unwrap_or_else(|p| p.into_inner()) = Some(retiring);
    *running = Some(tokio::spawn(async move {
        let outcome = std::panic::AssertUnwindSafe(run_grant(&client, &sink, scanned, generation))
            .catch_unwind()
            .await
            .unwrap_or_else(|_| Err("linking failed".to_owned()));
        match outcome {
            Ok(()) => progress(&sink, generation, "grant", "done", json!({})),
            Err(message) => progress(&sink, generation, "grant", "failed", json!({ "message": message })),
        }
        if current(generation) {
            CHECK.lock().unwrap_or_else(|p| p.into_inner()).take();
            CONTINUE.lock().unwrap_or_else(|p| p.into_inner()).take();
        }
    }));
}

/// Where the browser may be sent: the own account server's host, over https.
async fn own_hosts(client: &Client) -> Result<Vec<String>, String> {
    let metadata = client
        .oauth()
        .server_metadata()
        .await
        .map_err(|error| format!("the account server could not be asked: {}", scrub_ids(&error.to_string())))?;
    let mut hosts: Vec<String> = [Some(&metadata.issuer), metadata.device_authorization_endpoint.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|url| url.host_str().map(str::to_owned))
        .collect();
    hosts.dedup();
    Ok(hosts)
}

async fn run_grant(client: &Client, sink: &Arc<Sink>, scanned: Option<QrCodeData>, generation: u64) -> Result<(), String> {
    // The new device's sign-in is confirmed on the account server: a password session has none.
    if client.oauth().full_session().is_none() {
        return Err("linking a new device needs a session signed in through the account server, not a password".to_owned());
    }
    offered(client).await?;
    let hosts = Arc::new(own_hosts(client).await?);
    let refused = Arc::new(AtomicBool::new(false));
    let oauth = client.oauth();
    let outcome = match scanned {
        None => {
            let mut renewals = 0;
            loop {
                let scanned = Arc::new(AtomicBool::new(false));
                let flow = oauth.grant_login_with_qr_code().generate();
                let mut steps = flow.subscribe_to_progress();
                let (sink, seen, hosts, refused) = (sink.clone(), scanned.clone(), hosts.clone(), refused.clone());
                let forward = tokio::spawn(async move {
                    while let Some(step) = steps.next().await {
                        match step {
                            GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(data)) => {
                                show_code(&sink, generation, "grant", &data)
                            }
                            GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(sender)) => {
                                seen.store(true, Ordering::Release);
                                hold(&CHECK, generation, sender);
                                progress(&sink, generation, "grant", "scanned", json!({}));
                            }
                            other => grant_step(&sink, generation, &hosts, &refused, other).await,
                        }
                    }
                });
                let outcome = flow.await;
                forward.abort();
                if renews(matches!(outcome, Err(QRCodeGrantLoginError::NotFound)), &scanned, &mut renewals) {
                    continue;
                }
                break outcome;
            }
        }
        Some(data) => {
            let flow = oauth.grant_login_with_qr_code().scan(&data);
            let mut steps = flow.subscribe_to_progress();
            let (sink, hosts, refused) = (sink.clone(), hosts.clone(), refused.clone());
            let forward = tokio::spawn(async move {
                while let Some(step) = steps.next().await {
                    match step {
                        GrantLoginProgress::EstablishingSecureChannel(QrProgress { check_code }) => {
                            progress(&sink, generation, "grant", "check", json!({ "code": format!("{check_code:02}") }))
                        }
                        other => grant_step(&sink, generation, &hosts, &refused, other).await,
                    }
                }
            });
            let outcome = flow.await;
            forward.abort();
            outcome
        }
    };
    if refused.load(Ordering::Acquire) {
        return Err("the new device named a confirmation page outside your account server; the link was refused".to_owned());
    }
    outcome.map_err(|error| scrub_ids(&format!("linking failed: {error}")))
}

/// The confirmation page comes from the new device: only the own account
/// server's page over https is opened, anything else ends the link.
async fn grant_step<Q>(sink: &Sink, generation: u64, hosts: &[String], refused: &AtomicBool, step: GrantLoginProgress<Q>) {
    match step {
        GrantLoginProgress::WaitingForAuth { verification_uri, continuation_sender } => {
            if !own_page(&verification_uri, hosts) {
                refused.store(true, Ordering::Release);
                let _ = continuation_sender.cancel().await;
                return;
            }
            let host = verification_uri.host_str().unwrap_or_default().to_owned();
            hold(&CONTINUE, generation, continuation_sender);
            progress(sink, generation, "grant", "auth", json!({ "url": verification_uri.to_string(), "host": host }));
        }
        GrantLoginProgress::SyncingSecrets => progress(sink, generation, "grant", "syncing", json!({})),
        GrantLoginProgress::Starting
        | GrantLoginProgress::Done
        | GrantLoginProgress::EstablishingSecureChannel(_) => {}
    }
}

fn own_page(url: &url::Url, hosts: &[String]) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(|host| hosts.iter().any(|own| own == host))
}

/// How long a cancelled grant may take to tell the new device before it is cut off.
const CANCEL_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// Ends a grant. Only one waiting for the browser gets a grace, to tell the new
/// device; past that step nothing is told any more, and the secrets would follow.
async fn finish(task: Option<tokio::task::JoinHandle<()>>, waiting: Option<ContinuationMessageSender>) {
    let Some(task) = task else { return };
    // Whatever ends this, the grant ends with it: a dropped handle would not stop it.
    let _cut_on_drop = CutOnDrop(task.abort_handle());
    let Some(waiting) = waiting else {
        task.abort();
        let _ = task.await;
        return;
    };
    let _ = waiting.cancel().await;
    let cut = task.abort_handle();
    if tokio::time::timeout(CANCEL_GRACE, task).await.is_err() {
        cut.abort();
    }
}

struct CutOnDrop(tokio::task::AbortHandle);

impl Drop for CutOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The grace of a grant replaced by a new one; a cancel waits for it too.
static RETIRING: Mutex<Option<tokio::task::JoinHandle<()>>> = Mutex::new(None);

/// Cancels a grant and waits until it is over, or cut off after the grace.
pub async fn cancel_grant() {
    let (task, waiting, retiring) = {
        let mut running = GRANT.lock().unwrap_or_else(|p| p.into_inner());
        let (_, waiting) = begin();
        (running.take(), waiting, RETIRING.lock().unwrap_or_else(|p| p.into_inner()).take())
    };
    finish(task, waiting).await;
    if let Some(retiring) = retiring {
        let _ = retiring.await;
    }
}

/// The `qr.*` commands; `client` is the session's, for a grant.
pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let reply = match command {
        Command::QrCheckCode { code, .. } => check_code(code).await.map(|()| json!({})).map_err(str::to_owned),
        Command::QrContinue { .. } => continue_grant().await.map(|()| json!({})).map_err(str::to_owned),
        Command::QrCancel { .. } => {
            cancel_grant().await;
            Ok(json!({}))
        }
        Command::QrDecode { image, width, height, .. } => {
            // A busy worker must not stall the core's two: decoding is CPU work.
            let found = tokio::task::spawn_blocking(move || {
                base64::engine::general_purpose::STANDARD
                    .decode(image)
                    .ok()
                    .and_then(|grey| decode(&grey, width, height))
            })
            .await
            .ok()
            .flatten()
            .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes));
            Ok(json!({ "data": found }))
        }
        Command::QrGrant { scanned, .. } => match (scanned.as_deref().map(parse).transpose(), client) {
            (Err(message), _) => Err(message),
            (Ok(_), None) => Err("not signed in".to_owned()),
            (Ok(parsed), Some(client)) => {
                grant(client, sink.clone(), parsed);
                Ok(json!({}))
            }
        },
        _ => Err("not a QR link command".to_owned()),
    };
    sink.emit(match reply {
        Ok(data) => reply_ok(id, data),
        Err(message) => reply_error(id, message),
    });
}

/// The two digits the other device shows, typed on the one that showed the code.
pub async fn check_code(code: u8) -> Result<(), &'static str> {
    let sender = CHECK
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .ok_or("no QR link is waiting for a check code")?;
    sender.send(code).await.map_err(|_| "the check code could not be passed on")
}

/// The sign-in was confirmed in the browser: the grant goes on.
pub async fn continue_grant() -> Result<(), &'static str> {
    let sender = CONTINUE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()
        .ok_or("no QR link is waiting for the browser")?;
    sender.confirm().await.map_err(|_| "the link could not go on")
}

#[cfg(test)]
mod tests {
    use super::{decode, modules, own_page, parse, public_https, server_of};
    use base64::Engine as _;
    use matrix_sdk::authentication::oauth::qrcode::{Msc4108IntentData, QrCodeData};
    use matrix_sdk_base::crypto::vodozemac::Curve25519PublicKey;

    fn code(rendezvous: &str, intent: Msc4108IntentData) -> String {
        let key = Curve25519PublicKey::from_bytes([7u8; 32]);
        let data = QrCodeData::new_msc4108(key, url::Url::parse(rendezvous).unwrap(), intent);
        base64::engine::general_purpose::STANDARD.encode(data.to_bytes())
    }

    #[test]
    fn a_code_is_square_and_binary() {
        let (size, bits) = modules(b"MATRIX\x02\x03example").expect("encodable");
        assert_eq!(bits.len(), size * size);
        assert!(bits.chars().all(|c| c == '0' || c == '1'));
    }

    #[test]
    fn what_is_drawn_reads_back() {
        let payload = b"MATRIX\x02\x03\x00\xffbinary payload";
        let (size, bits) = modules(payload).expect("encodable");
        // Four modules of quiet zone, four pixels a module, as a camera would see it.
        let scale = 4;
        let side = (size + 8) * scale;
        let mut grey = vec![255u8; side * side];
        for (i, bit) in bits.chars().enumerate() {
            if bit == '1' {
                let (mx, my) = (i % size + 4, i / size + 4);
                for dy in 0..scale {
                    for dx in 0..scale {
                        grey[(my * scale + dy) * side + mx * scale + dx] = 0;
                    }
                }
            }
        }
        assert_eq!(decode(&grey, side, side).as_deref(), Some(&payload[..]));
        assert_eq!(decode(&grey, side, side + 1), None);
    }

    #[test]
    fn a_link_server_is_a_public_name_over_https() {
        let ok = |s: &str| public_https(&url::Url::parse(s).unwrap());
        assert!(ok("https://rendezvous.example.org/abc"));
        assert!(!ok("http://rendezvous.example.org/abc"));
        assert!(!ok("https://192.168.1.10/abc"));
        assert!(!ok("https://[::1]/abc"));
        assert!(!ok("https://localhost/abc"));
        assert!(!ok("https://printer.local/abc"));
        assert!(!ok("https://printer.local./abc"));
        assert!(!ok("https://127.0.0.1:8448/abc"));
    }

    #[test]
    fn a_scanned_code_is_held_to_its_server_and_its_rendezvous() {
        let shown = code("https://rendezvous.example.org/x", Msc4108IntentData::Reciprocate { server_name: "example.org".into() });
        let parsed = parse(&shown).expect("a well-formed code");
        assert_eq!(server_of(&parsed).as_deref(), Some("example.org"));
        let new_device = parse(&code("https://rendezvous.example.org/x", Msc4108IntentData::Login)).expect("login intent");
        assert_eq!(server_of(&new_device), None);
        assert!(parse(&code("http://rendezvous.example.org/x", Msc4108IntentData::Login)).is_err());
        assert!(parse(&code("https://10.0.0.1/x", Msc4108IntentData::Login)).is_err());
        assert!(parse(&code("https://rendezvous.example.org/x", Msc4108IntentData::Reciprocate { server_name: "192.168.0.2".into() })).is_err());
        assert!(parse(&code("https://rendezvous.example.org/x", Msc4108IntentData::Reciprocate { server_name: "example.org:8448".into() })).is_ok());
        assert!(parse(&code("https://rendezvous.example.org/x", Msc4108IntentData::Reciprocate { server_name: "192.168.0.2:8448".into() })).is_err());
    }

    #[test]
    fn the_confirmation_page_must_be_the_own_servers() {
        let hosts = vec!["auth.example.org".to_owned()];
        let page = |s: &str| own_page(&url::Url::parse(s).unwrap(), &hosts);
        assert!(page("https://auth.example.org/link?code=AB12"));
        assert!(page("https://auth.example.org:8443/link"));
        assert!(!page("http://auth.example.org/link"));
        assert!(!page("https://auth.example.org.evil.net/link"));
        assert!(!page("https://auth.example.org@evil.net/link"));
        assert!(!page("tel:+123"));
    }

    #[test]
    fn foreign_input_is_refused_not_panicked_on() {
        assert!(parse("not base64 !").is_err());
        assert!(parse("").is_err());
        assert!(parse("TUFUUklY").is_err());
    }
}
