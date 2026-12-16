//! The package's settings.

use laravel::config::Section;
use laravel::config::app::Environment;

/// The package's settings, read from the same variables as the Laravel Go package.
///
/// | Variable | Field | Default |
/// | --- | --- | --- |
/// | `DEBUGBAR_ENABLED` | [`enabled`](Self::enabled) | on while `APP_DEBUG` is true, but not in production |
/// | `DEBUGBAR_INJECT` | [`inject`](Self::inject) | `true` |
/// | `DEBUGBAR_PATH` | [`path`](Self::path) | `/_debugbar` |
/// | `DEBUGBAR_CAPACITY` | [`capacity`](Self::capacity) | `100` |
/// | `DEBUGBAR_SLOW_QUERY_MS` | [`slow_query_ms`](Self::slow_query_ms) | `100` |
/// | `DEBUGBAR_N_PLUS_ONE_THRESHOLD` | [`n_plus_one_threshold`](Self::n_plus_one_threshold) | `5` |
/// | `DEBUGBAR_SLOW_REQUEST_MS` | [`slow_request_ms`](Self::slow_request_ms) | `1000` |
/// | `DEBUGBAR_EDITOR` | [`editor`](Self::editor) | `vscode` |
/// | `DEBUGBAR_EDITOR_BASE_PATH` | [`editor_base_path`](Self::editor_base_path) | the application's base path |
/// | `DEBUGBAR_IGNORE_PATHS` | [`ignore_paths`](Self::ignore_paths) | `/up`, `/favicon.ico`, `/build/*`, `/vendor/*`, `/storage/*` |
/// | `DEBUGBAR_HIDDEN_PARAMETERS` | [`hidden_parameters`](Self::hidden_parameters) | none besides the built-in ones |
/// | `DEBUGBAR_COLLECT_<NAME>` | one `bool` per collector | `true` |
#[derive(Debug, Clone, Section)]
pub struct DebugbarConfig {
    /// Whether the debugbar records requests and shows its toolbar. Unset, it is on while
    /// `APP_DEBUG` is true and `APP_ENV` isn't `production`; see [`is_enabled`](Self::is_enabled).
    /// Never turn it on where strangers can reach the application.
    #[env("DEBUGBAR_ENABLED")]
    pub enabled: Option<bool>,
    /// Whether HTML pages get the toolbar. Turn it off to keep recording requests without it.
    #[env("DEBUGBAR_INJECT", default = true)]
    pub inject: bool,
    /// Where the toolbar reads recorded requests from. Requests under it are never recorded.
    #[env("DEBUGBAR_PATH", default = "/_debugbar")]
    pub path: String,
    /// How many requests are kept in memory; the oldest go first.
    #[env("DEBUGBAR_CAPACITY", default = 100)]
    pub capacity: usize,
    /// Queries that take at least this many milliseconds are marked slow; 0 turns it off.
    #[env("DEBUGBAR_SLOW_QUERY_MS", default = 100)]
    pub slow_query_ms: u64,
    /// A select that runs this many times in one request is flagged as a likely N+1 query; 0 turns
    /// the hint off.
    #[env("DEBUGBAR_N_PLUS_ONE_THRESHOLD", default = 5)]
    pub n_plus_one_threshold: u32,
    /// Requests that take at least this many milliseconds show their duration in red.
    #[env("DEBUGBAR_SLOW_REQUEST_MS", default = 1000)]
    pub slow_request_ms: u64,
    /// The editor that file locations open in: `vscode`, `vscode-insiders`, `cursor`,
    /// `windsurf`, `zed`, `sublime`, `phpstorm`, `idea`, `rustrover`, `none`, or a URL with
    /// `{file}` and `{line}` in it.
    #[env("DEBUGBAR_EDITOR", default = "vscode")]
    pub editor: String,
    /// The directory relative locations start from, as your editor sees it. Unset, the
    /// application's base path.
    #[env("DEBUGBAR_EDITOR_BASE_PATH")]
    pub editor_base_path: Option<String>,
    /// Request paths not recorded; a path ending in `*` matches every path it starts. Unset, `/up`,
    /// `/favicon.ico`, `/build/*`, `/vendor/*`, and `/storage/*`.
    #[env("DEBUGBAR_IGNORE_PATHS", separator = ",")]
    pub ignore_paths: Vec<String>,
    /// Payload, query string, session, and user fields hidden besides the built-in ones: any field
    /// whose name contains `password`, `token`, or `secret`, `_token`, `api_key`, `card_number`,
    /// `cvc`, and `cvv`.
    #[env("DEBUGBAR_HIDDEN_PARAMETERS", separator = ",")]
    pub hidden_parameters: Vec<String>,
    /// Collects log lines and dumps.
    #[env("DEBUGBAR_COLLECT_MESSAGES", default = true)]
    pub messages: bool,
    /// Collects database queries.
    #[env("DEBUGBAR_COLLECT_QUERIES", default = true)]
    pub queries: bool,
    /// Collects reported errors.
    #[env("DEBUGBAR_COLLECT_EXCEPTIONS", default = true)]
    pub exceptions: bool,
    /// Collects cache hits, misses, writes, and removals.
    #[env("DEBUGBAR_COLLECT_CACHE", default = true)]
    pub cache: bool,
    /// Collects emails, with a preview when `MAIL_MAILER` is `log`.
    #[env("DEBUGBAR_COLLECT_MAIL", default = true)]
    pub mail: bool,
    /// Collects outgoing HTTP requests.
    #[env("DEBUGBAR_COLLECT_HTTP_CLIENT", default = true)]
    pub http_client: bool,
    /// Collects rendered views.
    #[env("DEBUGBAR_COLLECT_VIEWS", default = true)]
    pub views: bool,
    /// Collects jobs that run during the request, such as on the `sync` connection.
    #[env("DEBUGBAR_COLLECT_JOBS", default = true)]
    pub jobs: bool,
    /// Collects the session's data.
    #[env("DEBUGBAR_COLLECT_SESSION", default = true)]
    pub session: bool,
    /// Collects the Inertia page and its props.
    #[env("DEBUGBAR_COLLECT_INERTIA", default = true)]
    pub inertia: bool,
}

/// The paths ignored when `DEBUGBAR_IGNORE_PATHS` is unset.
pub(crate) const DEFAULT_IGNORED_PATHS: [&str; 5] = ["/up", "/favicon.ico", "/build/*", "/vendor/*", "/storage/*"];

/// Caps how many of each kind of entry one request keeps, so a loop can't fill memory.
pub(crate) const MAX_ENTRIES: usize = 500;

impl DebugbarConfig {
    /// Whether the debugbar is on in an application with this `debug` setting and environment:
    /// `DEBUGBAR_ENABLED`, or else `debug` outside production.
    #[must_use]
    pub fn is_enabled(&self, debug: bool, env: &Environment) -> bool {
        self.enabled.unwrap_or(debug && !matches!(env, Environment::Production))
    }

    /// The toolbar's path, with one leading slash and no trailing one.
    #[must_use]
    pub fn base(&self) -> String {
        format!("/{}", self.path.trim_matches('/'))
    }

    /// Whether requests to `path` aren't recorded: the toolbar's own, its assets', and
    /// [`ignore_paths`](Self::ignore_paths).
    #[must_use]
    pub fn ignores_path(&self, path: &str) -> bool {
        let base = self.base();
        if path == base || path.starts_with(&format!("{base}/")) || path.starts_with("/vendor/debugbar/") {
            return true;
        }
        if self.ignore_paths.is_empty() {
            return matches(path, DEFAULT_IGNORED_PATHS.iter().copied());
        }
        matches(path, self.ignore_paths.iter().map(String::as_str))
    }

    /// The URL template of the editor, with `{file}` and `{line}`, or `None`.
    #[must_use]
    pub fn editor_url(&self) -> Option<String> {
        editor_url(&self.editor)
    }

    /// The settings that can't work, as messages.
    pub(crate) fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.base() == "/" {
            problems.push(
                "the toolbar's data can't be served at /: set DEBUGBAR_PATH to a path such as /_debugbar".to_owned(),
            );
        }
        if self.capacity == 0 {
            problems.push("can't keep 0 requests: set DEBUGBAR_CAPACITY to 1 or more".to_owned());
        }
        if self.n_plus_one_threshold == 1 {
            problems.push(
                "the N+1 threshold 1 would flag every query: set DEBUGBAR_N_PLUS_ONE_THRESHOLD to 2 or more, or 0 to turn the hint off"
                    .to_owned(),
            );
        }
        let editor = self.editor.trim().to_ascii_lowercase();
        if !editor.is_empty() && editor != "none" && self.editor_url().is_none() {
            problems.push(format!(
                "{:?} isn't an editor the debugbar knows: set DEBUGBAR_EDITOR to vscode, cursor, windsurf, zed, sublime, phpstorm, idea, rustrover, none, or a URL with {{file}} and {{line}}",
                self.editor
            ));
        }
        problems
    }
}

/// Whether `name` is one of `patterns`, where a pattern ending in `*` matches every name it starts.
fn matches<'a>(name: &str, mut patterns: impl Iterator<Item = &'a str>) -> bool {
    patterns.any(|pattern| match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == pattern,
    })
}

/// The URL template of a named editor, the template itself when it has `{file}` in it, or `None`.
fn editor_url(editor: &str) -> Option<String> {
    let url = match editor.trim().to_ascii_lowercase().as_str() {
        "" | "none" => return None,
        "vscode" => "vscode://file/{file}:{line}",
        "vscode-insiders" => "vscode-insiders://file/{file}:{line}",
        "cursor" => "cursor://file/{file}:{line}",
        "windsurf" => "windsurf://file/{file}:{line}",
        "zed" => "zed://file/{file}:{line}",
        "sublime" => "subl://open?url=file://{file}&line={line}",
        "phpstorm" => "phpstorm://open?file={file}&line={line}",
        "idea" => "idea://open?file={file}&line={line}",
        "rustrover" => "rustrover://open?file={file}&line={line}",
        _ if editor.contains("{file}") => return Some(editor.to_owned()),
        _ => return None,
    };
    Some(url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editors_have_url_templates() {
        assert_eq!(editor_url("vscode").as_deref(), Some("vscode://file/{file}:{line}"));
        assert_eq!(editor_url("none"), None);
        assert_eq!(editor_url("notepad"), None);
        assert_eq!(
            editor_url("myeditor://{file}#{line}").as_deref(),
            Some("myeditor://{file}#{line}")
        );
    }

    #[test]
    fn patterns_match_by_prefix() {
        assert!(matches("/build/app.js", ["/build/*"].into_iter()));
        assert!(matches("/up", ["/up"].into_iter()));
        assert!(!matches("/upload", ["/up"].into_iter()));
    }
}
