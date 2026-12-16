//! What one request does, gathered while it runs.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Instant;

use serde_json::{Map, Value, json};
use tracing_subscriber::Registry;
use tracing_subscriber::registry::LookupSpan;

use crate::config::{DebugbarConfig, MAX_ENTRIES};

tokio::task_local! {
    /// The collector of the request the current task serves.
    static CURRENT: Arc<Collector>;
}

/// The target of the span the debugbar runs each request in.
pub(crate) const SPAN_TARGET: &str = "crenspire_debugbar";

/// Collectors waiting for the debugbar's `tracing` layer to attach them to their request's span,
/// by request ID.
static PENDING: LazyLock<Mutex<HashMap<String, Arc<Collector>>>> = LazyLock::new(Mutex::default);

/// A span's collector, kept in the span's extensions.
pub(crate) struct Tracked(pub(crate) Arc<Collector>);

/// The kinds of entries a request collects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Message,
    Exception,
    Query,
    Cache,
    Http,
    View,
    Job,
    Measure,
}

/// Gathers what one request does.
#[derive(Debug)]
pub(crate) struct Collector {
    pub(crate) id: String,
    pub(crate) config: Arc<DebugbarConfig>,
    started: Instant,
    at: String,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    closed: bool,
    dropped: usize,
    queries_dropped: usize,
    messages: Vec<Value>,
    exceptions: Vec<Value>,
    queries: Vec<Value>,
    cache: Vec<Value>,
    http: Vec<Value>,
    mail: Vec<Value>,
    views: Vec<Value>,
    jobs: Vec<Value>,
    measures: Vec<Value>,
    mail_index: HashMap<String, usize>,
    open_measures: HashMap<String, Instant>,
    route: Option<Value>,
    session: Option<Value>,
    auth: Option<Value>,
}

impl State {
    fn list(&mut self, kind: Kind) -> &mut Vec<Value> {
        match kind {
            Kind::Message => &mut self.messages,
            Kind::Exception => &mut self.exceptions,
            Kind::Query => &mut self.queries,
            Kind::Cache => &mut self.cache,
            Kind::Http => &mut self.http,
            Kind::View => &mut self.views,
            Kind::Job => &mut self.jobs,
            Kind::Measure => &mut self.measures,
        }
    }
}

impl Collector {
    pub(crate) fn new(config: Arc<DebugbarConfig>) -> Arc<Self> {
        Arc::new(Self {
            id: laravel::str::uuid7().to_string(),
            config,
            started: Instant::now(),
            at: laravel::time::Timestamp::now().to_string(),
            state: Mutex::default(),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Milliseconds from the request's start to `at`.
    pub(crate) fn ms(&self, at: Instant) -> f64 {
        round(at.saturating_duration_since(self.started).as_secs_f64() * 1000.0)
    }

    /// Milliseconds from the request's start to now.
    pub(crate) fn now_ms(&self) -> f64 {
        self.ms(Instant::now())
    }

    /// Milliseconds from the request's start to `duration_ms` before now, when something that
    /// took that long started.
    pub(crate) fn started_ms(&self, duration_ms: f64) -> f64 {
        round((self.now_ms() - duration_ms).max(0.0))
    }

    /// Adds an entry, unless the request has finished or already has the most entries of its kind.
    pub(crate) fn push(&self, kind: Kind, entry: Value) {
        let mut state = self.state();
        if state.closed {
            return;
        }
        if state.list(kind).len() >= MAX_ENTRIES {
            state.dropped += 1;
            if kind == Kind::Query {
                state.queries_dropped += 1;
            }
            return;
        }
        state.list(kind).push(entry);
    }

    /// Merges `fields` into the email with `id`, which the framework logs over several lines.
    pub(crate) fn mail(&self, id: &str, fields: Map<String, Value>) {
        let at = self.now_ms();
        let mut state = self.state();
        if state.closed {
            return;
        }
        let index = match state.mail_index.get(id) {
            Some(index) if !id.is_empty() => *index,
            _ => {
                if state.mail.len() >= MAX_ENTRIES {
                    state.dropped += 1;
                    return;
                }
                state.mail.push(json!({ "id": id, "at_ms": at }));
                let index = state.mail.len() - 1;
                state.mail_index.insert(id.to_owned(), index);
                index
            }
        };
        if let Some(Value::Object(mail)) = state.mail.get_mut(index) {
            mail.extend(fields);
        }
    }

    pub(crate) fn start_measure(&self, label: &str) {
        let mut state = self.state();
        if !state.closed {
            state.open_measures.insert(label.to_owned(), Instant::now());
        }
    }

    pub(crate) fn stop_measure(&self, label: &str) {
        let now = Instant::now();
        let started = self.state().open_measures.remove(label);
        if let Some(started) = started {
            let entry = self.measure_entry(label, started, now);
            self.push(Kind::Measure, entry);
        }
    }

    fn measure_entry(&self, label: &str, started: Instant, ended: Instant) -> Value {
        json!({
            "label": label,
            "start_ms": self.ms(started),
            "duration_ms": round(ended.saturating_duration_since(started).as_secs_f64() * 1000.0),
        })
    }

    pub(crate) fn set_route(&self, route: Value) {
        self.state().route = Some(route);
    }

    pub(crate) fn set_session(&self, session: Value) {
        self.state().session = Some(session);
    }

    pub(crate) fn set_auth(&self, auth: Option<Value>) {
        self.state().auth = auth;
    }

    /// Closes the collector and returns what it gathered, as the snapshot's JSON fields.
    pub(crate) fn finish(&self) -> Map<String, Value> {
        let now = Instant::now();
        let mut state = self.state();
        state.closed = true;
        let open: Vec<(String, Instant)> = state.open_measures.drain().collect();
        for (label, started) in open {
            let entry = self.measure_entry(&label, started, now);
            state.measures.push(entry);
        }
        let config = &self.config;
        let mut out = Map::new();
        out.insert("id".to_owned(), Value::from(self.id.clone()));
        out.insert("version".to_owned(), Value::from(1));
        out.insert("at".to_owned(), Value::from(self.at.clone()));
        out.insert("duration_ms".to_owned(), Value::from(self.ms(now)));
        let mut list = |key: &str, on: bool, entries: &mut Vec<Value>| {
            out.insert(
                key.to_owned(),
                if on {
                    Value::Array(std::mem::take(entries))
                } else {
                    Value::Null
                },
            );
        };
        list("messages", config.messages, &mut state.messages);
        list("exceptions", config.exceptions, &mut state.exceptions);
        list("queries", config.queries, &mut state.queries);
        list("cache", config.cache, &mut state.cache);
        list("http", config.http_client, &mut state.http);
        list("mail", config.mail, &mut state.mail);
        list("views", config.views, &mut state.views);
        list("jobs", config.jobs, &mut state.jobs);
        list("measures", true, &mut state.measures);
        out.insert("route".to_owned(), state.route.take().unwrap_or(Value::Null));
        out.insert("session".to_owned(), state.session.take().unwrap_or(Value::Null));
        out.insert("auth".to_owned(), state.auth.take().unwrap_or(Value::Null));
        if state.dropped > 0 {
            out.insert("dropped".to_owned(), Value::from(state.dropped));
        }
        if state.queries_dropped > 0 {
            out.insert("queries_dropped".to_owned(), Value::from(state.queries_dropped));
        }
        out
    }
}

/// Runs `work` as the request that `collector` gathers: code it runs, and the `tracing` events and
/// spans it emits, find the collector with [`current`].
pub(crate) async fn scope<F: Future>(collector: Arc<Collector>, work: F) -> F::Output {
    use tracing::Instrument;

    PENDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(collector.id.clone(), Arc::clone(&collector));
    let span = tracing::info_span!(target: SPAN_TARGET, "debugbar", id = %collector.id);
    // Without the debugbar's layer, in tests, nothing takes the collector from the waiting list.
    PENDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&collector.id);
    CURRENT.scope(collector, work.instrument(span)).await
}

/// Takes the collector waiting for the request with `id`.
pub(crate) fn take_pending(id: &str) -> Option<Arc<Collector>> {
    PENDING.lock().unwrap_or_else(PoisonError::into_inner).remove(id)
}

/// The collector of the request the current task serves, if it is recorded.
pub(crate) fn current_task() -> Option<Arc<Collector>> {
    CURRENT.try_with(Arc::clone).ok()
}

/// The collector of the request the current code runs for, if it is recorded: the current task's,
/// or else the current span's, for work the request spawned with its span.
pub(crate) fn current() -> Option<Arc<Collector>> {
    if let Some(collector) = current_task() {
        return Some(collector);
    }
    tracing::Span::current()
        .with_subscriber(|(id, dispatch)| {
            let registry = dispatch.downcast_ref::<Registry>()?;
            let span = registry.span(id)?;
            span.scope()
                .find_map(|span| span.extensions().get::<Tracked>().map(|tracked| Arc::clone(&tracked.0)))
        })
        .flatten()
}

/// Rounds milliseconds to two decimals.
pub(crate) fn round(ms: f64) -> f64 {
    (ms * 100.0).round() / 100.0
}
