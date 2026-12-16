#![allow(dead_code)]

use crenspire_debugbar::DebugbarServiceProvider;
use laravel::Application;
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::http::Json;
use laravel::prelude::*;
use laravel::view::Html;
use serde_json::{Value, json};

/// The test application, with the debugbar on.
pub fn configure() -> ApplicationBuilder {
    with(DebugbarServiceProvider::new())
}

/// The test application with `provider`.
pub fn with(provider: DebugbarServiceProvider) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("DEBUGBAR_ENABLED", "true")
        .with_providers(|providers| {
            providers.add(provider);
        })
        .with_routing(|routing, _| {
            routing
                .web(|route| {
                    route.get("/page", page);
                })
                .api(|route| {
                    route.post("/orders", orders);
                    route.get("/products", products);
                    route.get("/boom", boom);
                });
        })
}

pub fn create() -> Application {
    configure().create()
}

/// `GET /page`: an HTML page that dumps, measures, queries, and writes the session.
pub async fn page(session: Session) -> laravel::Result<Html> {
    crenspire_debugbar::dump("filters", &json!({ "filter": "new" }));
    session.put("theme", "dark");
    session.put("api_token", "abc");
    crenspire_debugbar::measure("Build the page", async { db::table("sqlite_master").count().await }).await?;
    Ok(Html::raw(
        "<!doctype html><html><head></head><body><h1>Hello</h1></body></html>",
    ))
}

/// `POST /api/orders`.
pub async fn orders(Json(order): Json<Value>) -> Json<Value> {
    crenspire_debugbar::info("Placing an order");
    tracing::info!(order = %order, "Order placed");
    Json(json!({ "id": 7 }))
}

/// `GET /api/products`: the same query six times.
pub async fn products() -> laravel::Result<Json<Value>> {
    for _ in 0..6 {
        db::table("sqlite_master").count().await?;
    }
    Ok(Json(json!([])))
}

/// `GET /api/boom`: a server error.
pub async fn boom() -> laravel::Result<String> {
    Err(laravel::Error::msg("the payment gateway timed out"))
}
