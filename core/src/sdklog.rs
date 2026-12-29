//! The SDK's own warnings and errors, scrubbed, as `core.log` events. Without
//! them a failed restore or sync reaches the journal as its last line only.

use std::collections::HashSet;
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex};

use serde_json::json;
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::subscriber::Interest;
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

use crate::protocol::event;
use crate::runtime::Sink;
use crate::text::scrub_ids;

/// Distinct lines per run. A warning repeated on every sync is said once.
const MAX_LINES: usize = 200;

struct SdkLog {
    sink: Arc<Sink>,
    seen: Mutex<HashSet<String>>,
}

/// The SDK's warnings and the core's own `tracing::warn!` lines, scrubbed alike.
fn wanted(metadata: &Metadata<'_>) -> bool {
    let target = metadata.target();
    *metadata.level() <= Level::WARN && (target.starts_with("matrix_sdk") || target.starts_with("xmatic_core"))
}

#[derive(Default)]
struct Line {
    message: String,
    fields: String,
}

impl Line {
    fn record(&mut self, field: &Field, value: fmt::Arguments<'_>) {
        match field.name() {
            "message" => {
                let _ = self.message.write_fmt(value);
            }
            // A routing hint for the SDK's crash reporter, not information.
            "sentry" => {}
            // A verification's state carries the emoji and numbers two people compare.
            "state" | "qr_state" => {}
            name => {
                let _ = write!(self.fields, " {name}={value}");
            }
        }
    }
}

impl Visit for Line {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.record(field, format_args!("{value}"));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.record(field, format_args!("{value:?}"));
    }
}

impl<S: Subscriber> Layer<S> for SdkLog {
    fn register_callsite(&self, metadata: &'static Metadata<'static>) -> Interest {
        if wanted(metadata) {
            Interest::always()
        } else {
            Interest::never()
        }
    }

    fn enabled(&self, metadata: &Metadata<'_>, _: Context<'_, S>) -> bool {
        wanted(metadata)
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::WARN)
    }

    fn on_event(&self, record: &Event<'_>, _: Context<'_, S>) {
        let metadata = record.metadata();
        let mut line = Line::default();
        record.record(&mut line);
        let raw = format!("{}{}", line.message, line.fields);

        // Classified on the raw line, published scrubbed. The other way round the
        // scrubber decided what the latch can see: it replaces a whole word as soon
        // as any part of it looks like an identifier, and `tracing` writes a field
        // as one word without spaces - so `CryptoStoreError(Decode(…host…))` became
        // `<id>` and the latch never closed. Nothing identifying leaves here: `raw`
        // is read and dropped, only `text` is emitted.
        let damaged = crate::storehealth::note_sdk_failure(metadata.target(), &raw);
        let text = scrub_ids(&raw);

        // Before the de-duplication: a store failure that no retry can fix must
        // not be swallowed because the line was seen or the budget is used up.
        if damaged {
            self.sink
                .emit(event("storage.damaged", json!({ "reason": text })));
        }

        {
            let Ok(mut seen) = self.seen.lock() else { return };
            if seen.len() >= MAX_LINES || !seen.insert(text.clone()) {
                return;
            }
        }
        let level = if *metadata.level() == Level::ERROR { "error" } else { "warn" };
        self.sink.emit(event(
            "core.log",
            json!({ "level": level, "target": metadata.target(), "message": text }),
        ));
    }
}

/// Leghorn logs through `log`, not `tracing`. Warnings and errors only: its info
/// lines name the push server.
struct PushLog {
    sink: Arc<Sink>,
    seen: Mutex<HashSet<String>>,
}

impl log::Log for PushLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn && metadata.target().starts_with("leghorn")
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let text = scrub_ids(&record.args().to_string());
        {
            let Ok(mut seen) = self.seen.lock() else { return };
            if seen.len() >= MAX_LINES || !seen.insert(text.clone()) {
                return;
            }
        }
        let level = if record.level() == log::Level::Error { "error" } else { "warn" };
        self.sink.emit(event(
            "core.log",
            json!({ "level": level, "target": record.target(), "message": text }),
        ));
    }

    fn flush(&self) {}
}

/// Once per process: a second core keeps the first one's sink.
pub fn install(sink: Arc<Sink>) {
    let push = PushLog {
        sink: sink.clone(),
        seen: Mutex::new(HashSet::new()),
    };
    if log::set_boxed_logger(Box::new(push)).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    let layer = SdkLog {
        sink,
        seen: Mutex::new(HashSet::new()),
    };
    let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer));
}
