//! A debug toolbar for [Laravel Rust](https://laravel.com/rust) pages, like Laravel Debugbar for
//! PHP.
//!
//! The toolbar sits at the bottom of each page while you develop, and shows what the request did:
//! its log messages and dumps, a timeline, reported errors, database queries with their bindings
//! and where they ran (with duplicates, slow queries, and likely N+1 queries flagged), the request
//! and response, the route, the session, the logged-in user, rendered views, emails, cache
//! operations, outgoing HTTP requests, jobs that ran during the request, and the Inertia page and
//! its props. It follows the page's AJAX requests and Inertia visits, and keeps the most recent
//! requests in memory.
//!
//! This crate targets Laravel Rust 0.4, which is in beta, and may need changes when the framework
//! releases breaking changes.
//!
//! # Installation
//!
//! ```ignore
//! use crenspire_debugbar::DebugbarServiceProvider;
//! use laravel::Application;
//!
//! Application::configure().with_providers(|providers| {
//!     providers.add(DebugbarServiceProvider::new());
//! });
//! ```
//!
//! The debugbar is on when `DEBUGBAR_ENABLED` is true, which it is by default only while
//! `APP_DEBUG` is true and `APP_ENV` isn't `production`. [`DebugbarConfig`] lists every variable;
//! they are the Laravel Go package's too.

#![deny(missing_docs)]

mod collector;
mod config;
mod layer;
mod middleware;
mod redact;
mod routes;
mod store;

use std::fmt;
use std::panic::Location;
use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::http::Request;
use serde::Serialize;
use serde_json::{Map, Value, json};

pub use crate::config::DebugbarConfig;
pub use crate::layer::DebugbarLayer;
pub use crate::middleware::{Collect, RecordUser, Watch};
pub use crate::routes::{index, show};

use crate::collector::{Collector, Kind};
use crate::store::Store;

/// The crate's version, which the toolbar's Config tab shows.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

type Gate = Arc<dyn Fn(&Request) -> bool + Send + Sync>;

/// The package's service, which keeps the recorded requests. Inject it with `Inject<Debugbar>`.
#[derive(Clone)]
pub struct Debugbar {
    inner: Arc<Inner>,
}

struct Inner {
    config: Arc<DebugbarConfig>,
    store: Store,
    gate: Option<Gate>,
    base_path: String,
    app: Value,
    runtime: Value,
}

impl fmt::Debug for Debugbar {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Debugbar")
            .field("config", &self.inner.config)
            .field("stored", &self.inner.store.len())
            .finish_non_exhaustive()
    }
}

impl Debugbar {
    /// The settings the package registered with.
    #[must_use]
    pub fn config(&self) -> &DebugbarConfig {
        &self.inner.config
    }

    /// The kept requests' summaries, newest first, as the toolbar lists them.
    #[must_use]
    pub fn requests(&self) -> Vec<Value> {
        self.inner.store.list()
    }

    /// Everything recorded about one request, as the toolbar reads it, if it is still kept.
    #[must_use]
    pub fn request(&self, id: &str) -> Option<Value> {
        self.inner.store.get(id)
    }

    /// Whether `request` may see the toolbar and read recorded requests.
    #[must_use]
    pub fn allows(&self, request: &Request) -> bool {
        self.inner.gate.as_ref().is_none_or(|gate| gate(request))
    }

    /// The application and the process, for the Config tab.
    fn environment(&self) -> Value {
        let inner = &self.inner;
        json!({
            "app": inner.app,
            "runtime": inner.runtime,
            "debugbar": {
                "Version": VERSION,
                "Stored requests": format!("{} of {}", inner.store.len(), inner.store.capacity()),
                "Path": inner.config.base(),
            },
        })
    }
}

/// The package's service provider. Register it in `src/app.rs`:
///
/// ```no_run
/// use crenspire_debugbar::DebugbarServiceProvider;
/// use laravel::Application;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(DebugbarServiceProvider::new());
/// });
/// ```
#[derive(Clone, Default)]
pub struct DebugbarServiceProvider {
    gate: Option<Gate>,
}

impl fmt::Debug for DebugbarServiceProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DebugbarServiceProvider")
            .field("gate", &self.gate.is_some())
            .finish()
    }
}

impl DebugbarServiceProvider {
    /// A provider that shows the toolbar to every request while the debugbar is on.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Shows the toolbar, and the recorded requests, only to the requests that `allowed` approves,
    /// such as by their IP address. Requests it turns away aren't recorded, and the toolbar's routes
    /// answer them with `404`. It runs before your application logs users in, so it can't check the
    /// user.
    #[must_use]
    pub fn allow<F>(mut self, allowed: F) -> Self
    where
        F: Fn(&Request) -> bool + Send + Sync + 'static,
    {
        self.gate = Some(Arc::new(allowed));
        self
    }
}

impl ServiceProvider for DebugbarServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));
        let config = Arc::new(app.config().section::<DebugbarConfig>().clone());
        let app_config = &app.config().app;
        let enabled = config.is_enabled(app_config.debug, &app_config.env);
        let base_path = config.editor_base_path.clone().unwrap_or_else(|| {
            let base = app_config.base_path.display().to_string();
            if base.is_empty() || base == "." {
                std::env::current_dir()
                    .map(|dir| dir.display().to_string())
                    .unwrap_or_default()
            } else {
                base
            }
        });
        let debugbar = Debugbar {
            inner: Arc::new(Inner {
                store: Store::new(config.capacity),
                gate: self.gate.clone(),
                base_path,
                app: json!({
                    "Name": app_config.name,
                    "Environment": format!("{:?}", app_config.env).to_ascii_lowercase(),
                    "Debug": app_config.debug,
                    "URL": app_config.url,
                    "Base path": app_config.base_path.display().to_string(),
                    "Laravel Cloud": app_config.laravel_cloud,
                }),
                runtime: json!({
                    "Framework": "Laravel Rust 0.4",
                    "OS": format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH),
                    "PID": std::process::id(),
                    "CPUs": std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
                    "Build": if cfg!(debug_assertions) { "debug" } else { "release" },
                }),
                config: Arc::clone(&config),
            }),
        };
        app.instance(debugbar.clone());
        if !enabled {
            return;
        }

        app.routing().assets("debugbar", laravel::embed!("public"));
        let base = config.base();
        app.routing().web(move |route| {
            route.prefix(&base).group(|route| {
                route.get("/requests", routes::index);
                route.get("/requests/{id}", routes::show);
            });
        });
        app.middleware().prepend(Watch {
            debugbar: debugbar.clone(),
        });
        app.middleware().web(|web| {
            web.append(Collect);
        });
        app.logging().layer(DebugbarLayer::new());
        if config.exceptions {
            app.errors().report_all(|error| {
                if let Some(collector) = collector::current() {
                    record_exception(&collector, error);
                }
            });
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let config = app.config().section::<DebugbarConfig>();
        let problems = config.problems();
        if !problems.is_empty() {
            return Err(laravel::abort_with(500, format!("debugbar: {}", problems.join("\n"))));
        }
        let app_config = &app.config().app;
        if config.is_enabled(app_config.debug, &app_config.env) && config.queries {
            laravel::db::listen(record_query);
        }

        Ok(())
    }
}

/// Records a query into the request that ran it: its SQL with placeholders, its bindings (the
/// values of those bound with `bind_visible`, and the types of the rest), where it was built, and
/// how long it took.
fn record_query(query: &laravel::db::QueryInfo) {
    let Some(collector) = collector::current() else { return };
    let config = &collector.config;
    let duration = collector::round(query.elapsed.as_secs_f64() * 1000.0);
    #[allow(clippy::cast_precision_loss, reason = "a threshold in milliseconds")]
    let slow = config.slow_query_ms > 0 && duration >= config.slow_query_ms as f64;
    let bindings: Vec<Value> = query
        .bindings
        .iter()
        .map(|binding| json!({ "type": binding.type_name, "value": binding.value }))
        .collect();
    collector.push(
        Kind::Query,
        json!({
            "sql": query.sql,
            "bindings": bindings,
            "duration_ms": duration,
            "connection": query.connection,
            "location": format!("{}:{}", query.location.file(), query.location.line()),
            "slow": slow,
            "at_ms": collector.started_ms(duration),
        }),
    );
}

/// Records a reported error into the request that reported it.
fn record_exception(collector: &Collector, error: &laravel::Error) {
    let chain: Vec<String> = error.chain().map(ToString::to_string).collect();
    collector.push(
        Kind::Exception,
        json!({
            "class": error.type_name(),
            "message": error.to_string(),
            "location": error.location().map(ToString::to_string),
            "status": error.status().as_u16(),
            "chain": chain,
            "at_ms": collector.now_ms(),
        }),
    );
}

/// Adds a message to the request's Messages tab, at `level`: `debug`, `info`, `notice`, `warning`,
/// or `error`. It does nothing outside a recorded request, so calls may stay in code that also runs
/// in production. Your `tracing` events show up in the Messages tab too; this adds lines that only
/// the toolbar shows.
#[track_caller]
pub fn message(level: &str, message: impl Into<String>) {
    let location = Location::caller();
    add(level, message.into(), None, location);
}

/// Adds a debug message to the request's Messages tab. See [`message`].
#[track_caller]
pub fn debug(message: impl Into<String>) {
    add("debug", message.into(), None, Location::caller());
}

/// Adds an info message to the request's Messages tab. See [`message`].
#[track_caller]
pub fn info(message: impl Into<String>) {
    add("info", message.into(), None, Location::caller());
}

/// Adds a warning to the request's Messages tab. See [`message`].
#[track_caller]
pub fn warning(message: impl Into<String>) {
    add("warning", message.into(), None, Location::caller());
}

/// Adds an error message to the request's Messages tab. It doesn't report an error; see
/// [`message`].
#[track_caller]
pub fn error(message: impl Into<String>) {
    add("error", message.into(), None, Location::caller());
}

/// Shows `value` in the request's Messages tab, as a tree you can expand, with where `dump` was
/// called:
///
/// ```ignore
/// crenspire_debugbar::dump("filters", &filters);
/// ```
///
/// It does nothing outside a recorded request.
#[track_caller]
pub fn dump<T: Serialize + ?Sized>(label: &str, value: &T) {
    let location = Location::caller();
    if collector::current().is_none() {
        return;
    }
    let value = serde_json::to_value(value).unwrap_or_else(|error| Value::from(format!("(can't be shown: {error})")));
    add("dump", label.to_owned(), Some(value), location);
}

fn add(level: &str, message: String, value: Option<Value>, location: &Location<'_>) {
    let Some(collector) = collector::current() else { return };
    if !collector.config.messages {
        return;
    }
    let mut entry = Map::new();
    entry.insert("level".to_owned(), Value::from(level));
    entry.insert("message".to_owned(), Value::from(message));
    if let Some(value) = value {
        entry.insert(
            "value".to_owned(),
            redact::redact(value, &collector.config.hidden_parameters),
        );
    }
    entry.insert(
        "location".to_owned(),
        Value::from(format!("{}:{}", location.file(), location.line())),
    );
    entry.insert("at_ms".to_owned(), Value::from(collector.now_ms()));
    collector.push(Kind::Message, Value::Object(entry));
}

/// Starts timing a span of the request, which the Timeline tab shows once [`stop_measure`] stops
/// it, or the request ends.
pub fn start_measure(label: &str) {
    if let Some(collector) = collector::current() {
        collector.start_measure(label);
    }
}

/// Stops timing the span that [`start_measure`] started with `label`.
pub fn stop_measure(label: &str) {
    if let Some(collector) = collector::current() {
        collector.stop_measure(label);
    }
}

/// Times `work` as a span of the request's timeline, and returns its output:
///
/// ```ignore
/// let report = crenspire_debugbar::measure("Build the report", build_report()).await?;
/// ```
pub async fn measure<F: Future>(label: &str, work: F) -> F::Output {
    start_measure(label);
    let output = work.await;
    stop_measure(label);
    output
}
