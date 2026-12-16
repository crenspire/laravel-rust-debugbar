# Debugbar for Laravel Rust

<!-- crenspire:header -->
![Laravel Rust 0.3](https://img.shields.io/badge/Laravel%20Rust-0.3-ff2d20) ![Rust 1.99+](https://img.shields.io/badge/rust-1.99%2B-dea584) [![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Also available for Laravel Go: [crenspire/laravel-go-debugbar](https://github.com/crenspire/laravel-go-debugbar).

<!-- crenspire:docs -->
**Documentation:** [crenspire.github.io/laravel-rust-debugbar](https://crenspire.github.io/laravel-rust-debugbar/)

- [Introduction](#introduction)
- [Installation](#installation)
    - [Showing the logged-in user](#showing-the-logged-in-user)
- [Configuration](#configuration)
    - [Collectors](#collectors)
    - [Who sees the toolbar](#who-sees-the-toolbar)
    - [Opening files in your editor](#opening-files-in-your-editor)
- [The toolbar](#the-toolbar)
- [Messages, dumps, and measures](#messages-dumps-and-measures)
- [AJAX requests and Inertia visits](#ajax-requests-and-inertia-visits)
- [Reading recorded requests](#reading-recorded-requests)
- [Testing](#testing)
- [Limitations](#limitations)

<a name="introduction"></a>
## Introduction

Debugbar adds a toolbar to the bottom of each page of your [Laravel Rust](https://laravel.com/rust) application while you develop, like [Laravel Debugbar](https://github.com/barryvdh/laravel-debugbar) does for PHP. It shows what the request did:

| Tab | What it shows |
| --- | --- |
| Messages | Your `tracing` events and the framework's log lines, and the values you `dump`, with where you dumped them |
| Timeline | The request, its queries, outgoing requests, views, jobs, emails, and your own measures, on one waterfall |
| Exceptions | Each error the request reported, with its location, status, and causes |
| Queries | Each query with its bindings, where it was built, and its duration; duplicates, slow queries, and likely N+1 queries flagged; a copy button |
| Request | The method, URL, headers, query string, payload, cookies, and the response; the route, its handler, and parameters; a "Copy as cURL" button |
| Inertia | The page's component, URL, version, and each prop with its size, so heavy props stand out |
| Session | The session's data |
| Auth | The logged-in user |
| Views | Each rendered view and how long it took |
| Mail | Each email, with an HTML and text preview when `MAIL_MAILER` is `log` |
| Jobs | Each job that ran during the request, such as on the `sync` connection |
| Cache | Each hit, miss, write, and removal, with the hit ratio |
| HTTP client | Each outgoing request, its status, and duration |
| Config | The application, the build, and the debugbar's settings |

The bar itself shows the request's duration and its query count and time, and colors them when they cross a threshold. The toolbar follows your AJAX requests and Inertia visits, and keeps the last 100 requests in memory, so you can go back to the request before a redirect.

The toolbar is built with plain JavaScript in a shadow root, styled like shadcn/ui in light and dark mode, so it never clashes with your page's CSS.

> [!WARNING]
> Debugbar targets Laravel Rust 0.3, which is a beta. It may break with framework releases until Laravel Rust reaches 1.0.

> [!CAUTION]
> The toolbar shows queries, the session, headers, and the logged-in user. It is on by default only while `APP_DEBUG` is `true` and `APP_ENV` isn't `production`. Never turn it on where strangers can reach your application.

<a name="installation"></a>
## Installation

While crenspire's repositories are private, Cargo fetches the crate over SSH. Add it to `Cargo.toml`:

```toml
[dependencies]
crenspire-debugbar = { git = "ssh://git@github.com/crenspire/laravel-rust-debugbar.git", branch = "develop" }
```

And let Cargo use your git, so your SSH key works, in `.cargo/config.toml`:

```toml
[net]
git-fetch-with-cli = true
```

Then register the provider in `src/app.rs`:

```rust
use crenspire_debugbar::DebugbarServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(DebugbarServiceProvider::new());
})
```

That's all. With `APP_DEBUG=true` in your `.env`, every HTML page gets the toolbar.

<a name="showing-the-logged-in-user"></a>
### Showing the logged-in user

The debugbar can't know your user type by itself. Append `RecordUser` to the `web` group with your user model, which must implement `Serialize`:

```rust
use crenspire_debugbar::RecordUser;

Application::configure().with_middleware(|middleware, _| {
    middleware.web(|web| {
        web.append(RecordUser::<User>::new());
    });
})
```

The Auth tab then shows the user's ID, type, and fields, with passwords, tokens, and secrets hidden.

<a name="configuration"></a>
## Configuration

Every setting has a variable, which the Laravel Go package reads too, and a field of `DebugbarConfig` you may change in `with_config`:

```rust
.with_config(|config, _| {
    config.section_mut::<DebugbarConfig>().editor = "cursor".to_owned();
})
```

| Variable | Default | What it does |
| --- | --- | --- |
| `DEBUGBAR_ENABLED` | `APP_DEBUG`, but off in `production` | Turns the debugbar on |
| `DEBUGBAR_INJECT` | `true` | Adds the toolbar to HTML pages. Turn it off to record requests without it |
| `DEBUGBAR_PATH` | `/_debugbar` | Where the toolbar reads recorded requests from |
| `DEBUGBAR_CAPACITY` | `100` | How many requests to keep in memory |
| `DEBUGBAR_SLOW_QUERY_MS` | `100` | Queries at least this slow are marked slow |
| `DEBUGBAR_N_PLUS_ONE_THRESHOLD` | `5` | A select that runs this many times is flagged as a likely N+1 query; `0` turns it off |
| `DEBUGBAR_SLOW_REQUEST_MS` | `1000` | Requests at least this slow show their duration in red |
| `DEBUGBAR_EDITOR` | `vscode` | The editor that file locations open in; see below |
| `DEBUGBAR_EDITOR_BASE_PATH` | The application's base path | Where relative locations start, as your editor sees it |
| `DEBUGBAR_IGNORE_PATHS` | `/up`, `/favicon.ico`, `/build/*`, `/vendor/*`, `/storage/*` | Paths that aren't recorded, separated by commas; `*` matches the rest |
| `DEBUGBAR_HIDDEN_PARAMETERS` | none | More fields to hide, separated by commas. Any field with `password`, `token`, or `secret` in its name is hidden anyway |

<a name="collectors"></a>
### Collectors

Each kind of data can be turned off with its variable, such as `DEBUGBAR_COLLECT_QUERIES=false`: `MESSAGES`, `QUERIES`, `EXCEPTIONS`, `CACHE`, `MAIL`, `HTTP_CLIENT`, `VIEWS`, `JOBS`, `SESSION`, and `INERTIA`.

<a name="who-sees-the-toolbar"></a>
### Who sees the toolbar

While the debugbar is on, every request gets the toolbar. To narrow it down, such as to your own machine, give the provider a gate. Requests it turns away are neither recorded nor shown the toolbar, and the toolbar's routes answer them with `404`:

```rust
providers.add(DebugbarServiceProvider::new().allow(|request| request.ip().is_loopback()));
```

The gate runs before your application logs users in, so it can't check the user.

<a name="opening-files-in-your-editor"></a>
### Opening files in your editor

File locations, such as where a query was built or where you called `dump`, are links that open the file in your editor. Set `DEBUGBAR_EDITOR` to `vscode`, `vscode-insiders`, `cursor`, `windsurf`, `zed`, `sublime`, `phpstorm`, `idea`, `rustrover`, or a URL of your own with `{file}` and `{line}` in it. Set it to `none` for plain text.

If the application runs in a container or a VM, set `DEBUGBAR_EDITOR_BASE_PATH` to the project's folder on your machine.

<a name="the-toolbar"></a>
## The toolbar

Click a tab to open its panel, or click it again to close it. Drag the panel's top edge to resize it. Every panel has a filter box. The button with the request's method and path lists recent requests, and switches between them. The minus button shrinks the toolbar to a small button in the corner, which shows a red dot when the request had errors.

Press <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>D</kbd> to open or close the panel. The toolbar remembers its state, tab, and height in `localStorage`.

The toolbar follows the page's theme: it turns dark when `<html>` has the `dark` class, as the starter kits do, or when your system prefers dark mode.

<a name="messages-dumps-and-measures"></a>
## Messages, dumps, and measures

Every `tracing` event during a request shows in the Messages tab, at every level, even below `LOG_LEVEL`. You may also add messages that only the toolbar shows:

```rust
crenspire_debugbar::info("Applying the discount");
crenspire_debugbar::warning(format!("No stock left for product {}", product.id));
```

`dump` shows any `Serialize` value as a tree you can expand, with where you called it:

```rust
crenspire_debugbar::dump("filters", &filters);
```

Measures add spans of your own to the timeline:

```rust
let report = crenspire_debugbar::measure("Build the report", build_report()).await?;

crenspire_debugbar::start_measure("Render the chart");
// ...
crenspire_debugbar::stop_measure("Render the chart");
```

These functions do nothing outside a recorded request, so calls left in code are harmless in production.

<a name="ajax-requests-and-inertia-visits"></a>
## AJAX requests and Inertia visits

Every recorded response, HTML or not, has an `X-Debugbar-Id` header. The toolbar watches the page's `fetch` and `XMLHttpRequest` calls for it, so when you follow an Inertia link the toolbar switches to the visit's request, with its page and props. Other AJAX requests switch it too while **Follow AJAX** is on, in the recent requests menu; otherwise they wait in that menu with a count.

A redirect, such as after a form submission, leaves its request in the recent requests menu, so you can open the POST that led to the page.

<a name="reading-recorded-requests"></a>
## Reading recorded requests

The toolbar reads two routes, which you may call yourself, such as from a test or a script:

| Route | Answers with |
| --- | --- |
| `GET /_debugbar/requests` | `{"requests": [...]}`, a summary of each kept request, newest first |
| `GET /_debugbar/requests/{id}` | Everything recorded about one request |

In Rust, `Inject<Debugbar>` gives the same with `requests()` and `request(id)`.

Recorded requests live in the process's memory, so a restart, such as when `npm run dev` rebuilds your application, forgets them.

<a name="testing"></a>
## Testing

A test can check what a request did, such as how many queries it ran:

```rust
#[laravel::test]
async fn the_dashboard_runs_few_queries() {
    let app = app::configure().with_env("DEBUGBAR_ENABLED", "true").create();
    let response = app.get("/dashboard").await;
    let debugbar = app.resolve::<Debugbar>().await;
    let snapshot = debugbar.request(response.header("x-debugbar-id").unwrap()).unwrap();
    assert!(snapshot["queries"].as_array().unwrap().len() <= 10);
}
```

Tests have no logger, so the debugbar doesn't see `tracing` events in them unless the test installs its layer:

```rust
let _guard = tracing::subscriber::set_default(tracing_subscriber::registry().with(DebugbarLayer::new()));
```

Queries, errors, dumps, and measures are seen either way. Run the crate's own tests with `cargo test`.

<a name="limitations"></a>
## Limitations

Laravel Rust 0.3 doesn't let a package see everything, so the debugbar doesn't show:

- **The values of most query bindings.** Laravel shows only the types of bound values, except those bound with `bind_visible`.
- **Dispatched events** and **gate checks**, which the framework doesn't trace.
- **Queued jobs that run in a worker.** Jobs on the `sync` connection show in the Jobs tab, without their outcome.
- **The route's name and middleware**, which the matched route doesn't expose.
- **The user** without `RecordUser`; see [Showing the logged-in user](#showing-the-logged-in-user).
- **Memory use**, which Rust has no portable way to measure per request.
- **Streamed responses and files**, which get the `X-Debugbar-Id` header but not the toolbar.

## More packages

This crate is one of crenspire's community packages for Laravel Rust. See them all at [github.com/crenspire](https://github.com/crenspire).

## License

MIT. See [LICENSE](LICENSE).
