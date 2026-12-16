//! Hiding passwords, tokens, and secrets.

use serde_json::{Map, Value};

/// What hidden values are replaced by.
pub(crate) const HIDDEN: &str = "********";

/// Headers whose values are never shown.
pub(crate) const HIDDEN_HEADERS: [&str; 7] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-csrf-token",
    "x-xsrf-token",
    "x-api-key",
];

/// Fields whose values are never shown, besides any whose name contains `password`, `token`, or
/// `secret`.
const HIDDEN_PARAMETERS: [&str; 7] = [
    "_token",
    "api_key",
    "secret",
    "card_number",
    "cvc",
    "cvv",
    "two_factor_recovery_codes",
];

/// Whether the field named `key` is hidden.
pub(crate) fn hides(key: &str, extra: &[String]) -> bool {
    let lower = key.to_ascii_lowercase();
    ["password", "token", "secret"].iter().any(|word| lower.contains(word))
        || HIDDEN_PARAMETERS.contains(&lower.as_str())
        || extra.iter().any(|name| name.eq_ignore_ascii_case(key))
}

/// `value` with the values of hidden fields replaced, at any depth.
pub(crate) fn redact(value: Value, extra: &[String]) -> Value {
    match value {
        Value::Object(object) => Value::Object(redact_map(object, extra)),
        Value::Array(items) => Value::Array(items.into_iter().map(|item| redact(item, extra)).collect()),
        other => other,
    }
}

/// `map` with the values of hidden fields replaced, at any depth.
pub(crate) fn redact_map(map: Map<String, Value>, extra: &[String]) -> Map<String, Value> {
    map.into_iter()
        .map(|(key, value)| {
            let value = if hides(&key, extra) && !value.is_null() && value != Value::from("") {
                Value::from(HIDDEN)
            } else {
                redact(value, extra)
            };
            (key, value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn hidden_fields_are_replaced_at_any_depth() {
        let redacted = redact(
            json!({ "name": "Ann", "password": "x", "nested": { "api_token": "t", "list": [{ "secret": "s" }] } }),
            &["ssn".to_owned()],
        );
        assert_eq!(redacted["name"], "Ann");
        assert_eq!(redacted["password"], HIDDEN);
        assert_eq!(redacted["nested"]["api_token"], HIDDEN);
        assert_eq!(redacted["nested"]["list"][0]["secret"], HIDDEN);
        assert_eq!(redact(json!({ "ssn": "1" }), &["ssn".to_owned()])["ssn"], HIDDEN);
    }
}
