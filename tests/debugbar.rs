mod common;

use crenspire_debugbar::{Debugbar, DebugbarLayer, DebugbarServiceProvider};
use laravel::Application;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use tracing_subscriber::layer::SubscriberExt;

/// What the debugbar recorded for a response.
async fn snapshot(app: &Application, id: Option<&str>) -> Value {
    let id = id.expect("the response has no X-Debugbar-Id header");
    app.resolve::<Debugbar>()
        .await
        .request(id)
        .unwrap_or_else(|| panic!("no recorded request {id}"))
}

#[laravel::test(app = common::create)]
async fn an_html_page_gets_the_toolbar_and_its_request_is_recorded(app: Application) {
    let response = app.get("/page").await;
    response.assert_ok();

    let id = response.header("x-debugbar-id").map(ToOwned::to_owned);
    let body = response.text();
    let id = id.expect("no X-Debugbar-Id header");
    assert!(
        body.contains(&format!("data-debugbar-id=\"{id}\"")),
        "no toolbar in:\n{body}"
    );
    assert!(body.find("debugbar.js") < body.find("</body>"));

    let snapshot = snapshot(&app, Some(&id)).await;
    assert_eq!(snapshot["method"], "GET");
    assert_eq!(snapshot["uri"], "/page");
    assert_eq!(snapshot["status"], 200);
    assert_eq!(snapshot["route"]["uri"], "/page");

    let dump = snapshot["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["level"] == "dump")
        .expect("no dump");
    assert_eq!(dump["message"], "filters");
    assert_eq!(dump["value"]["filter"], "new");
    assert!(dump["location"].as_str().unwrap().contains("common/mod.rs"));

    let queries = snapshot["queries"].as_array().unwrap();
    assert!(!queries.is_empty(), "no queries");
    assert!(queries[0]["sql"].as_str().unwrap().contains("sqlite_master"));
    assert!(
        queries[0]["location"]
            .as_str()
            .is_some_and(|location| !location.is_empty())
    );

    assert_eq!(snapshot["measures"][0]["label"], "Build the page");
    assert_eq!(snapshot["session"]["theme"], "dark");
    assert_eq!(snapshot["session"]["api_token"], "********");
}

#[laravel::test(app = common::create)]
async fn a_json_response_is_recorded_without_the_toolbar_and_with_secrets_hidden(app: Application) {
    // Tests have no logger, so the test installs the debugbar's layer to see `tracing` events.
    let _guard = tracing::subscriber::set_default(tracing_subscriber::registry().with(DebugbarLayer::new()));

    let response = app
        .post("/api/orders?api_key=k")
        .header("authorization", "Bearer abc")
        .json(json!({ "item": "book", "password": "hunter2", "nested": { "access_token": "t" } }))
        .await;
    response.assert_ok().assert_dont_see("debugbar");

    let snapshot = snapshot(&app, response.header("x-debugbar-id")).await;
    assert_eq!(snapshot["request"]["headers"]["authorization"], "********");
    assert_eq!(snapshot["request"]["payload"]["item"], "book");
    assert_eq!(snapshot["request"]["payload"]["password"], "********");
    assert_eq!(snapshot["request"]["payload"]["nested"]["access_token"], "********");
    assert!(!snapshot["uri"].as_str().unwrap().contains("api_key=k"));

    let messages: Vec<&str> = snapshot["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|message| message["message"].as_str())
        .collect();
    assert!(messages.contains(&"Placing an order"), "got {messages:?}");
    assert!(messages.contains(&"Order placed"), "got {messages:?}");
}

#[laravel::test(app = common::create)]
async fn repeated_queries_are_all_recorded(app: Application) {
    let response = app.get("/api/products").await;
    response.assert_ok();

    let snapshot = snapshot(&app, response.header("x-debugbar-id")).await;
    let queries = snapshot["queries"].as_array().unwrap();
    assert_eq!(queries.len(), 6);
    assert_eq!(queries[0]["sql"], queries[5]["sql"]);
    assert_eq!(snapshot["thresholds"]["n_plus_one"], 5);
}

#[laravel::test(app = common::create)]
async fn reported_errors_are_recorded(app: Application) {
    let response = app.get("/api/boom").await;
    response.assert_status(500);

    let snapshot = snapshot(&app, response.header("x-debugbar-id")).await;
    let exceptions = snapshot["exceptions"].as_array().unwrap();
    assert_eq!(exceptions.len(), 1, "got {exceptions:?}");
    assert!(exceptions[0]["message"].as_str().unwrap().contains("payment gateway"));
}

#[laravel::test(app = common::create)]
async fn the_toolbar_reads_recorded_requests(app: Application) {
    let first = app
        .get("/api/products")
        .await
        .header("x-debugbar-id")
        .map(ToOwned::to_owned)
        .unwrap();
    let second = app
        .get("/api/boom")
        .await
        .header("x-debugbar-id")
        .map(ToOwned::to_owned)
        .unwrap();

    let list = app.get("/_debugbar/requests").await;
    list.assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_header_missing("x-debugbar-id");
    let requests = list.json()["requests"].clone();
    assert_eq!(requests.as_array().unwrap().len(), 2);
    assert_eq!(requests[0]["id"], second.as_str());
    assert_eq!(requests[1]["id"], first.as_str());
    assert_eq!(requests[0]["exceptions"], 1);

    app.get(format!("/_debugbar/requests/{first}"))
        .await
        .assert_ok()
        .assert_json_path("uri", "/api/products");
    app.get("/_debugbar/requests/missing").await.assert_not_found();
}

#[laravel::test]
async fn the_oldest_requests_are_forgotten() {
    let app = common::configure().with_env("DEBUGBAR_CAPACITY", "2").create();

    let first = app
        .get("/api/products")
        .await
        .header("x-debugbar-id")
        .map(ToOwned::to_owned)
        .unwrap();
    app.get("/api/products").await.assert_ok();
    app.get("/api/products").await.assert_ok();

    let debugbar = app.resolve::<Debugbar>().await;
    assert!(debugbar.request(&first).is_none());
    assert_eq!(debugbar.requests().len(), 2);
}

#[laravel::test]
async fn the_gate_hides_the_toolbar_and_the_recorded_requests() {
    let app =
        common::with(DebugbarServiceProvider::new().allow(|request| request.header("x-developer") == Some("yes")))
            .create();

    let response = app.get("/page").await;
    response
        .assert_ok()
        .assert_header_missing("x-debugbar-id")
        .assert_dont_see("debugbar.js");
    app.get("/_debugbar/requests").await.assert_not_found();

    let response = app.get("/page").header("x-developer", "yes").await;
    assert!(response.header("x-debugbar-id").is_some());
}

#[laravel::test]
async fn the_debugbar_can_be_turned_off() {
    let app = common::configure().with_env("DEBUGBAR_ENABLED", "false").create();

    let response = app.get("/page").await;
    response
        .assert_ok()
        .assert_header_missing("x-debugbar-id")
        .assert_dont_see("debugbar.js");
    app.get("/_debugbar/requests").await.assert_not_found();
}

#[laravel::test]
async fn injecting_can_be_turned_off() {
    let app = common::configure().with_env("DEBUGBAR_INJECT", "false").create();

    let response = app.get("/page").await;
    response.assert_ok().assert_dont_see("debugbar.js");
    assert!(response.header("x-debugbar-id").is_some());
}

#[laravel::test(app = common::create)]
async fn messages_outside_a_request_are_ignored(_app: Application) {
    crenspire_debugbar::info("No request");
    crenspire_debugbar::dump("value", &1);
    crenspire_debugbar::stop_measure("never started");
}
