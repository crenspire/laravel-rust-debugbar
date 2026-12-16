//! The `tracing` layer that turns the framework's log lines into the toolbar's entries.

use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::{LookupSpan, SpanRef};

use crate::collector::{self, Collector, Kind, SPAN_TARGET, Tracked};
use crate::redact::redact_map;

/// A job span's start, kept in the span's extensions.
struct JobSpan {
    collector: Arc<Collector>,
    name: String,
    queue: Value,
    connection: Value,
    started: Instant,
}

/// The debugbar's `tracing` layer. The service provider adds it to the application's logger, so
/// you only need it in tests that want the toolbar to see `tracing` events:
///
/// ```ignore
/// let _guard = tracing::subscriber::set_default(
///     tracing_subscriber::registry().with(crenspire_debugbar::DebugbarLayer::new()),
/// );
/// ```
#[derive(Clone, Default)]
pub struct DebugbarLayer {
    _private: (),
}

impl DebugbarLayer {
    /// A layer that records into the requests the debugbar is recording.
    #[must_use]
    pub const fn new() -> Self {
        Self { _private: () }
    }
}

impl fmt::Debug for DebugbarLayer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("DebugbarLayer")
    }
}

/// The collector of a span, or of the span it runs in.
fn collector_of<S>(span: &SpanRef<'_, S>) -> Option<Arc<Collector>>
where
    S: for<'a> LookupSpan<'a>,
{
    span.scope()
        .find_map(|span| span.extensions().get::<Tracked>().map(|tracked| Arc::clone(&tracked.0)))
}

impl<S> Layer<S> for DebugbarLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else { return };
        let metadata = attrs.metadata();
        match (metadata.target(), metadata.name()) {
            (SPAN_TARGET, "debugbar") => {
                let mut fields = Fields::default();
                attrs.record(&mut fields);
                if let Some(collector) = collector::take_pending(&fields.string("id")) {
                    span.extensions_mut().insert(Tracked(collector));
                }
            }
            ("laravel::queue", "job") => {
                let found = collector_of(&span).or_else(collector::current_task);
                if let Some(collector) = found.filter(|collector| collector.config.jobs) {
                    let mut fields = Fields::default();
                    attrs.record(&mut fields);
                    let name = ["job", "otel.name", "name"]
                        .iter()
                        .map(|key| fields.string(key))
                        .find(|name| !name.is_empty())
                        .unwrap_or_else(|| "job".to_owned());
                    span.extensions_mut().insert(JobSpan {
                        collector,
                        name,
                        queue: fields.0.get("queue").cloned().unwrap_or(Value::Null),
                        connection: fields.0.get("connection").cloned().unwrap_or(Value::Null),
                        started: Instant::now(),
                    });
                }
            }
            _ => {}
        }
    }

    fn on_close(&self, id: Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(&id) else { return };
        let Some(job) = span.extensions_mut().remove::<JobSpan>() else {
            return;
        };
        let duration = collector::round(job.started.elapsed().as_secs_f64() * 1000.0);
        let mut entry = Map::new();
        entry.insert("name".to_owned(), Value::from(job.name));
        entry.insert("queue".to_owned(), job.queue);
        entry.insert("connection".to_owned(), job.connection);
        entry.insert("outcome".to_owned(), Value::from("ran"));
        entry.insert("duration_ms".to_owned(), Value::from(duration));
        entry.insert("at_ms".to_owned(), Value::from(job.collector.ms(job.started)));
        job.collector.push(Kind::Job, Value::Object(entry));
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let metadata = event.metadata();
        let target = metadata.target();
        if target == SPAN_TARGET {
            return;
        }
        let Some(collector) =
            collector::current_task().or_else(|| ctx.event_span(event).and_then(|span| collector_of(&span)))
        else {
            return;
        };
        let mut fields = Fields::default();
        event.record(&mut fields);
        observe(&collector, target, *metadata.level(), fields);
    }
}

/// Records the entry a log line stands for.
fn observe(collector: &Collector, target: &str, level: Level, mut fields: Fields) {
    let config = &collector.config;
    let message = fields.take_message();
    match target {
        "laravel::cache" if message.starts_with("Cache ") => {
            if config.cache {
                let operation = match message.as_str() {
                    "Cache hit" => "hit",
                    "Cache missed" => "missed",
                    "Cache key written" => "written",
                    "Cache key forgotten" => "forgotten",
                    _ => "flushed",
                };
                let mut entry = Map::new();
                entry.insert("op".to_owned(), Value::from(operation));
                entry.insert("key".to_owned(), fields.0.remove("key").unwrap_or(Value::Null));
                entry.insert("store".to_owned(), fields.0.remove("store").unwrap_or(Value::Null));
                entry.insert("at_ms".to_owned(), Value::from(collector.now_ms()));
                collector.push(Kind::Cache, Value::Object(entry));
            }
        }
        "laravel::mail" => {
            if !config.mail {
                return;
            }
            let id = fields.string("id");
            let mut entry = Map::new();
            match message.as_str() {
                "Mail sent" => {
                    entry.insert("mailer".to_owned(), Value::from(fields.string("mailer")));
                }
                "Mail logged" => {
                    for key in ["from", "to", "cc", "bcc", "subject", "text"] {
                        let value = fields.string(key);
                        if !value.is_empty() {
                            entry.insert(key.to_owned(), Value::from(value));
                        }
                    }
                    entry.insert("mailer".to_owned(), Value::from("log"));
                }
                "Mail logged HTML" => {
                    entry.insert("html".to_owned(), Value::from(fields.string("html")));
                }
                _ => return,
            }
            collector.mail(&id, entry);
        }
        "laravel::http::client" => {
            if config.http_client {
                let mut parts = message.split(' ');
                let method = parts.next().unwrap_or_default().to_owned();
                let url = parts.next().unwrap_or_default().to_owned();
                let duration = fields.number("duration_ms");
                let mut entry = Map::new();
                entry.insert("method".to_owned(), Value::from(method));
                entry.insert("url".to_owned(), Value::from(url));
                entry.insert("status".to_owned(), fields.0.remove("status").unwrap_or(Value::Null));
                entry.insert("error".to_owned(), fields.0.remove("error").unwrap_or(Value::Null));
                entry.insert("duration_ms".to_owned(), Value::from(duration));
                entry.insert("at_ms".to_owned(), Value::from(collector.started_ms(duration)));
                collector.push(Kind::Http, Value::Object(entry));
            }
        }
        "laravel::view" => {
            if config.views {
                let duration = fields.number("duration_ms");
                let mut entry = Map::new();
                entry.insert("name".to_owned(), Value::from(fields.string("view")));
                entry.insert("duration_ms".to_owned(), Value::from(duration));
                entry.insert("at_ms".to_owned(), Value::from(collector.started_ms(duration)));
                collector.push(Kind::View, Value::Object(entry));
            }
        }
        // The request's summary line, which the debugbar's middleware records itself.
        "laravel::request" => {}
        // Reported errors, which the error reporter records with their type and location.
        target if target.starts_with("laravel::errors") => {}
        _ => {
            if config.messages {
                let mut entry = Map::new();
                entry.insert("level".to_owned(), Value::from(level_name(level)));
                entry.insert("message".to_owned(), Value::from(message));
                entry.insert("label".to_owned(), Value::from(target));
                entry.insert(
                    "context".to_owned(),
                    Value::Object(redact_map(fields.0, &config.hidden_parameters)),
                );
                entry.insert("at_ms".to_owned(), Value::from(collector.now_ms()));
                collector.push(Kind::Message, Value::Object(entry));
            }
        }
    }
}

/// Names a level the way the toolbar colors it.
pub(crate) fn level_name(level: Level) -> &'static str {
    match level {
        Level::ERROR => "error",
        Level::WARN => "warning",
        Level::INFO => "info",
        Level::DEBUG => "debug",
        Level::TRACE => "trace",
    }
}

/// A log line's or span's fields, as JSON.
#[derive(Default)]
struct Fields(Map<String, Value>);

impl Fields {
    fn string(&self, name: &str) -> String {
        match self.0.get(name) {
            Some(Value::String(value)) => value.clone(),
            Some(Value::Null) | None => String::new(),
            Some(value) => value.to_string(),
        }
    }

    fn number(&self, name: &str) -> f64 {
        match self.0.get(name) {
            Some(Value::Number(number)) => number.as_f64().unwrap_or_default(),
            Some(Value::String(text)) => text.trim_end_matches("ms").parse().unwrap_or_default(),
            _ => 0.0,
        }
    }

    fn take_message(&mut self) -> String {
        match self.0.remove("message") {
            Some(Value::String(message)) => message,
            Some(other) => other.to_string(),
            None => String::new(),
        }
    }
}

impl Visit for Fields {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        let value = u64::try_from(value).map_or_else(|_| Value::from(value.to_string()), Value::from);
        self.0.insert(field.name().to_owned(), value);
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.0.insert(field.name().to_owned(), Value::from(value.to_string()));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0
            .insert(field.name().to_owned(), Value::from(format!("{value:?}")));
    }
}
