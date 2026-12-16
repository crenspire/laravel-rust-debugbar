//! The routes the toolbar reads recorded requests from.

use laravel::container::Inject;
use laravel::http::{HeaderValue, Json, Request, Response, header};
use laravel::routing::Params;
use serde_json::json;

use crate::Debugbar;

/// `GET {DEBUGBAR_PATH}/requests`: the kept requests' summaries, newest first.
///
/// # Errors
///
/// Fails with `404` for requests the gate keeps out.
pub async fn index(debugbar: Inject<Debugbar>, request: Request) -> laravel::Result<Response> {
    if !debugbar.allows(&request) {
        return Err(laravel::abort(404));
    }
    Ok(no_store(Response::new(Json(
        json!({ "requests": debugbar.inner.store.list() }),
    ))))
}

/// `GET {DEBUGBAR_PATH}/requests/{id}`: everything recorded about one request.
///
/// # Errors
///
/// Fails with `404` for requests the gate keeps out, and for a request that is no longer kept.
pub async fn show(
    Params(id): Params<String>,
    debugbar: Inject<Debugbar>,
    request: Request,
) -> laravel::Result<Response> {
    if !debugbar.allows(&request) {
        return Err(laravel::abort(404));
    }
    let Some(snapshot) = debugbar.inner.store.get(&id) else {
        return Err(laravel::abort(404));
    };
    Ok(no_store(Response::new(Json(snapshot))))
}

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
