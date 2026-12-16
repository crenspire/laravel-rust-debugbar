//! The middleware that records each request and adds the toolbar to HTML pages.

use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use axum::body::Body;
use http_body::Body as _;
use laravel::auth::Authenticatable;
use laravel::http::{HeaderMap, HeaderValue, Middleware, Next, Request, Response, header};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::Debugbar;
use crate::collector::{self, Collector};
use crate::redact::{HIDDEN, HIDDEN_HEADERS, hides, redact, redact_map};

/// How much of a request's body the debugbar reads to show its payload.
const MAX_PAYLOAD_BYTES: u64 = 64 * 1024;
/// The largest response the debugbar reads, to add the toolbar or find the Inertia page.
const MAX_BODY_BYTES: u64 = 16 * 1024 * 1024;

/// Records each request, gives it a collector that its queries, log lines, and other entries
/// join, and adds the toolbar to HTML pages. The service provider prepends it to the global
/// middleware. Remove it with `middleware.remove::<Watch>()` to stop recording requests.
#[derive(Clone)]
pub struct Watch {
    pub(crate) debugbar: Debugbar,
}

impl fmt::Debug for Watch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Watch")
    }
}

/// What the debugbar learns about a request before its handler runs.
struct Incoming {
    method: String,
    uri: String,
    url: String,
    ajax: bool,
    inertia_request: bool,
    inertia_partial: bool,
    request: Value,
}

impl Middleware for Watch {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let config = &self.debugbar.inner.config;
        if config.ignores_path(request.path()) || !self.debugbar.allows(&request) {
            return Ok(next.run(request).await);
        }

        let collector = Collector::new(Arc::clone(config));
        let incoming = self.incoming(&mut request).await;
        let response = collector::scope(Arc::clone(&collector), next.run(request)).await;
        let mut snapshot = collector.finish();
        let response = self.outgoing(response, &mut snapshot, &incoming, &collector.id).await;
        self.debugbar.inner.store.put(Value::Object(snapshot));

        Ok(response)
    }
}

impl Watch {
    /// The request's method, URI, headers, payload, and cookies.
    async fn incoming(&self, request: &mut Request) -> Incoming {
        let config = &self.debugbar.inner.config;
        let hidden = &config.hidden_parameters;
        let uri = redacted_uri(request, hidden);
        let inertia_request = request.header("x-inertia").is_some();
        let cookies: Vec<String> = request
            .header(header::COOKIE.as_str())
            .map(|cookies| {
                let mut names: Vec<String> = cookies
                    .split(';')
                    .filter_map(|pair| pair.split('=').next())
                    .map(|name| name.trim().to_owned())
                    .filter(|name| !name.is_empty())
                    .collect();
                names.sort();
                names
            })
            .unwrap_or_default();
        let query: Map<String, Value> = request
            .uri()
            .query()
            .map(|query| {
                form_urlencoded::parse(query.as_bytes())
                    .map(|(key, value)| {
                        let value = if hides(&key, hidden) { HIDDEN.into() } else { value };
                        (key.into_owned(), Value::from(value.into_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let payload = payload(request, hidden).await;
        let request_info = json!({
            "ip": request.ip().to_string(),
            "id": request.id(),
            "headers": headers(request.headers()),
            "query": if query.is_empty() { Value::Null } else { Value::Object(query) },
            "payload": payload,
            "cookies": cookies,
        });

        Incoming {
            method: request.method().as_str().to_owned(),
            url: format!("{}{uri}", request.origin()),
            uri,
            ajax: inertia_request || request.ajax() || request.header("sec-fetch-mode") == Some("cors"),
            inertia_request,
            inertia_partial: request.header("x-inertia-partial-data").is_some()
                || request.header("x-inertia-partial-except").is_some(),
            request: request_info,
        }
    }

    /// Fills in the response, adds the `X-Debugbar-Id` header and the toolbar, and finds the
    /// Inertia page.
    async fn outgoing(
        &self,
        mut response: Response,
        snapshot: &mut Map<String, Value>,
        incoming: &Incoming,
        id: &str,
    ) -> Response {
        let config = &self.debugbar.inner.config;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let media_type = content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let html = media_type == "text/html";
        let inertia_json = media_type == "application/json" && response.headers().contains_key("x-inertia");
        let inject = config.inject && html && !incoming.inertia_request && !(300..400).contains(&status);
        let find_page = config.inertia && (html || inertia_json);
        if let Ok(value) = HeaderValue::from_str(id) {
            response.headers_mut().insert("x-debugbar-id", value);
        }

        let mut size = response.body().size_hint().exact().or_else(|| {
            response
                .headers()
                .get(header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok()?.parse().ok())
        });
        let mut page = Value::Null;
        if (inject || find_page) && size.is_some_and(|size| size > 0 && size <= MAX_BODY_BYTES) {
            let (mut parts, body) = response.into_http().into_parts();
            let bytes = match axum::body::to_bytes(body, usize::try_from(MAX_BODY_BYTES).unwrap_or(usize::MAX)).await {
                Ok(bytes) => bytes.to_vec(),
                Err(error) => {
                    tracing::warn!(target: collector::SPAN_TARGET, %error, "The debugbar couldn't read the response");
                    Vec::new()
                }
            };
            if find_page {
                page = inertia_page(&bytes, html, &config.hidden_parameters);
            }
            let bytes = if inject { self.inject(bytes, id) } else { bytes };
            size = u64::try_from(bytes.len()).ok();
            parts.headers.remove(header::CONTENT_LENGTH);
            response = Response::from_http(axum::http::Response::from_parts(parts, Body::from(bytes)));
        }

        let location = response
            .headers()
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(ToOwned::to_owned);
        snapshot.insert("method".to_owned(), Value::from(incoming.method.clone()));
        snapshot.insert("uri".to_owned(), Value::from(incoming.uri.clone()));
        snapshot.insert("url".to_owned(), Value::from(incoming.url.clone()));
        snapshot.insert("status".to_owned(), Value::from(status));
        snapshot.insert("ajax".to_owned(), Value::from(incoming.ajax));
        snapshot.insert("inertia_request".to_owned(), Value::from(incoming.inertia_request));
        snapshot.insert("inertia_partial".to_owned(), Value::from(incoming.inertia_partial));
        snapshot.insert("request".to_owned(), incoming.request.clone());
        snapshot.insert(
            "response".to_owned(),
            json!({
                "status": status,
                "content_type": content_type,
                "size": size,
                "location": location,
                "headers": headers(response.headers()),
            }),
        );
        snapshot.insert("inertia".to_owned(), page);
        snapshot.insert(
            "thresholds".to_owned(),
            json!({
                "slow_query_ms": config.slow_query_ms,
                "n_plus_one": config.n_plus_one_threshold,
                "slow_request_ms": config.slow_request_ms,
            }),
        );
        if let Some(url) = config.editor_url() {
            snapshot.insert(
                "editor".to_owned(),
                json!({ "url": url, "base_path": self.debugbar.inner.base_path }),
            );
        }
        snapshot.insert("environment".to_owned(), self.debugbar.environment());

        response
    }

    /// The page with the toolbar's script before its closing `</body>` tag.
    fn inject(&self, bytes: Vec<u8>, id: &str) -> Vec<u8> {
        let lower = bytes.to_ascii_lowercase();
        let Some(end) = find_last(&lower, b"</body>") else {
            return bytes;
        };
        let version = crate::VERSION;
        let base = escape(&self.debugbar.inner.config.base());
        let id = escape(id);
        let tag = format!(
            "<script src=\"/vendor/debugbar/debugbar.js?v={version}\" data-debugbar-id=\"{id}\" data-debugbar-base=\"{base}\" data-debugbar-css=\"/vendor/debugbar/debugbar.css?v={version}\" defer></script>\n"
        );
        let mut out = Vec::with_capacity(bytes.len() + tag.len());
        out.extend_from_slice(&bytes[..end]);
        out.extend_from_slice(tag.as_bytes());
        out.extend_from_slice(&bytes[end..]);
        out
    }
}

/// Records the matched route and the session. The service provider appends it to the `web`
/// group, where the session has started and the route is known.
#[derive(Debug, Clone, Copy, Default)]
pub struct Collect;

impl Middleware for Collect {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(collector) = collector::current() else {
            return Ok(next.run(request).await);
        };
        if let Some(route) = request.current_route() {
            let uri = route.uri().to_owned();
            let params: Map<String, Value> = param_names(&uri)
                .into_iter()
                .filter_map(|name| route.param(&name).map(|value| (name, Value::from(value))))
                .collect();
            collector.set_route(json!({
                "uri": uri,
                "handler": route.handler(),
                "domain": route.domain(),
                "params": params,
            }));
        }
        let session = if collector.config.session {
            request.session().ok().cloned()
        } else {
            None
        };

        let response = next.run(request).await;

        if let Some(session) = session {
            collector.set_session(Value::Object(redact_map(
                session.all(),
                &collector.config.hidden_parameters,
            )));
        }
        Ok(response)
    }
}

/// Shows the logged-in user of type `U` in the toolbar's Auth tab. Append it to the `web` group
/// after the session has started, in your application's `with_middleware`:
///
/// ```ignore
/// use crenspire_debugbar::RecordUser;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         web.append(RecordUser::<User>::new());
///     });
/// });
/// ```
///
/// The user's fields come from its `Serialize` implementation, with passwords, tokens, and secrets
/// hidden.
pub struct RecordUser<U>(PhantomData<fn() -> U>);

impl<U> RecordUser<U> {
    /// Returns the middleware.
    #[must_use]
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<U> Default for RecordUser<U> {
    fn default() -> Self {
        Self::new()
    }
}

impl<U> Clone for RecordUser<U> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl<U> fmt::Debug for RecordUser<U> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RecordUser")
    }
}

impl<U: Authenticatable + Serialize + Send + Sync + 'static> Middleware for RecordUser<U> {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(collector) = collector::current() else {
            return Ok(next.run(request).await);
        };
        // A user the request can't load, such as with a broken session, is left out rather than
        // failing the request.
        if let Ok(Some(user)) = request.user::<U>().await {
            let fields = serde_json::to_value(&user).unwrap_or(Value::Null);
            let id = match fields.get("id") {
                Some(Value::String(id)) => Value::from(id.clone()),
                Some(Value::Null) | None => Value::Null,
                Some(other) => Value::from(other.to_string()),
            };
            collector.set_auth(Some(json!({
                "id": id,
                "type": std::any::type_name::<U>(),
                "user": redact(fields, &collector.config.hidden_parameters),
            })));
        }
        Ok(next.run(request).await)
    }
}

/// `headers` as JSON, with credentials' values replaced.
fn headers(headers: &HeaderMap) -> Value {
    let mut out = Map::new();
    for (name, value) in headers {
        let value = if HIDDEN_HEADERS.contains(&name.as_str()) {
            HIDDEN.to_owned()
        } else {
            String::from_utf8_lossy(value.as_bytes()).into_owned()
        };
        match out.get_mut(name.as_str()) {
            Some(Value::String(existing)) => {
                existing.push_str(", ");
                existing.push_str(&value);
            }
            _ => {
                out.insert(name.as_str().to_owned(), Value::from(value));
            }
        }
    }
    Value::Object(out)
}

/// The request's path and query string, with hidden fields' values replaced.
fn redacted_uri(request: &Request, hidden: &[String]) -> String {
    let uri = request.uri();
    let Some(query) = uri.query() else {
        return uri.path().to_owned();
    };
    let query: String = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form_urlencoded::parse(query.as_bytes()).map(|(key, value)| {
            let value = if hides(&key, hidden) { HIDDEN.into() } else { value };
            (key, value)
        }))
        .finish();
    format!("{}?{query}", uri.path())
}

/// The request's JSON or form body with hidden fields replaced, a note for a body the debugbar
/// doesn't read, or `null` for none.
async fn payload(request: &mut Request, hidden: &[String]) -> Value {
    let media_type = request
        .header(header::CONTENT_TYPE.as_str())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let json = media_type == "application/json" || media_type.ends_with("+json");
    let form = media_type == "application/x-www-form-urlencoded";
    if media_type.is_empty() {
        return Value::Null;
    }
    if !json && !form {
        return Value::from(format!("({media_type} body not shown)"));
    }
    let length = request
        .header(header::CONTENT_LENGTH.as_str())
        .and_then(|value| value.parse::<u64>().ok());
    if !length.is_some_and(|length| length <= MAX_PAYLOAD_BYTES) {
        return Value::from("(body without a length or over 64 KiB not shown)");
    }
    // The handler reads the same buffered input, so loading it here changes nothing for it. A body
    // that fails to load fails the same way when the handler reads it.
    if request.load_input().await.is_err() {
        return Value::Null;
    }
    let Some(body) = request.content() else {
        return Value::Null;
    };
    if form {
        let mut fields = Map::new();
        for (key, value) in form_urlencoded::parse(body) {
            let value = if hides(&key, hidden) {
                HIDDEN.to_owned()
            } else {
                value.into_owned()
            };
            fields.insert(key.into_owned(), Value::from(value));
        }
        return Value::Object(fields);
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(value) => redact(value, hidden),
        Err(_) => Value::from("(malformed JSON body)"),
    }
}

/// The Inertia page of a response: the JSON of an Inertia visit, or the page embedded in a first
/// load's HTML, in a `<script data-page>` element or a `data-page` attribute.
fn inertia_page(bytes: &[u8], html: bool, hidden: &[String]) -> Value {
    let raw: Option<String> = if html {
        let text = String::from_utf8_lossy(bytes);
        script_page(&text).or_else(|| attribute_page(&text))
    } else {
        Some(String::from_utf8_lossy(bytes).into_owned())
    };
    let Some(raw) = raw else {
        return Value::Null;
    };
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Object(mut page)) if page.contains_key("component") => {
            if let Some(props) = page.remove("props") {
                page.insert("props".to_owned(), redact(props, hidden));
            }
            Value::Object(page)
        }
        _ => Value::Null,
    }
}

/// The JSON in `<script data-page="app" type="application/json">…</script>`.
fn script_page(text: &str) -> Option<String> {
    let start = text.find("<script data-page=")?;
    let rest = &text[start..];
    let open = rest.find('>')?;
    let body = &rest[open + 1..];
    let end = body.find("</script>")?;
    Some(body[..end].to_owned())
}

/// The JSON in `<div id="app" data-page="…">`, with its HTML entities decoded.
fn attribute_page(text: &str) -> Option<String> {
    let start = text.find("data-page=\"")? + "data-page=\"".len();
    let end = text[start..].find('"')?;
    Some(
        text[start..start + end]
            .replace("&quot;", "\"")
            .replace("&#039;", "'")
            .replace("&#39;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}

/// The names of a route pattern's parameters, such as `user` in `/users/{user}`.
fn param_names(uri: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = uri;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        let name: String = rest[open + 1..open + close]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            names.push(name);
        }
        rest = &rest[open + close + 1..];
    }
    names
}

/// The index of the last `needle` in `haystack`.
fn find_last(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|window| window == needle)
}

/// Escapes text for an HTML attribute.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_parameters_are_named() {
        assert_eq!(param_names("/users/{user}/posts/{post?}"), ["user", "post"]);
        assert!(param_names("/dashboard").is_empty());
    }

    #[test]
    fn the_inertia_page_is_found_in_either_form() {
        let script = r#"<body><script data-page="app" type="application/json">{"component":"Home","props":{"password":"x"},"url":"/"}</script><div id="app"></div></body>"#;
        let page = inertia_page(script.as_bytes(), true, &[]);
        assert_eq!(page["component"], "Home");
        assert_eq!(page["props"]["password"], HIDDEN);

        let attribute =
            r#"<div id="app" data-page="{&quot;component&quot;:&quot;Users&quot;,&quot;props&quot;:{}}"></div>"#;
        assert_eq!(inertia_page(attribute.as_bytes(), true, &[])["component"], "Users");
        assert_eq!(inertia_page(b"<p>plain</p>", true, &[]), Value::Null);
    }

    #[test]
    fn the_last_closing_body_tag_is_found() {
        assert_eq!(find_last(b"<body></body></body>", b"</body>"), Some(13));
        assert_eq!(find_last(b"<p>", b"</body>"), None);
    }
}
