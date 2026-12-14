//! One registry of the shipped bridge routes.
//!
//! The router, body limits and compatibility tests all read this list, so a
//! new route cannot be added to one place and forgotten in another. Every
//! route in this table is native and has a handler; there is no Python-only
//! fallback to register against.

/// A route the shipped bridge serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteSpec {
    pub method: &'static str,
    pub path: &'static str,
    /// Maximum POST body in bytes; zero for GET routes.
    pub body_limit: usize,
}

impl RouteSpec {
    const fn served(method: &'static str, path: &'static str, body_limit: usize) -> Self {
        Self {
            method,
            path,
            body_limit,
        }
    }
}

const ROUTES: &[RouteSpec] = &[
    // State and static routes served by the P2 bridge.
    RouteSpec::served("GET", "/", 0),
    RouteSpec::served("GET", "/planner", 0),
    RouteSpec::served("GET", "/app", 0),
    RouteSpec::served("GET", "/app.css", 0),
    RouteSpec::served("GET", "/app.js", 0),
    RouteSpec::served("GET", "/app-state", 0),
    RouteSpec::served("GET", "/fairy", 0),
    RouteSpec::served("GET", "/health", 0),
    RouteSpec::served("GET", "/durability", 0),
    RouteSpec::served("GET", "/cp-reading", 0),
    RouteSpec::served("GET", "/cp-plan", 0),
    RouteSpec::served("GET", "/tool-reader", 0),
    RouteSpec::served("GET", "/guild-quest", 0),
    RouteSpec::served("GET", "/stream-state", 0),
    RouteSpec::served("GET", "/craft-panel-events", 0),
    RouteSpec::served("GET", "/favicon.ico", 0),
    RouteSpec::served("POST", "/ack", 4_096),
    RouteSpec::served("POST", "/show", 4_096),
    // P3 local domain contracts. `/craft-quotes` and `/craft-market` read
    // cached provider details or bridge-written base quotes; `/craft-market`
    // reports its missing IDs, and a cache miss answers 503. They never fetch
    // or invent a price.
    RouteSpec::served("GET", "/prices", 0),
    RouteSpec::served("GET", "/timer-earnings", 0),
    RouteSpec::served("GET", "/grind-session", 0),
    RouteSpec::served("GET", "/big-drops", 0),
    RouteSpec::served("GET", "/gear/extras", 0),
    RouteSpec::served("GET", "/gear/builds", 0),
    RouteSpec::served("POST", "/market-prices", 250_000),
    RouteSpec::served("POST", "/craft-quotes", 16_384),
    RouteSpec::served("POST", "/craft-market", 4_096),
    RouteSpec::served("POST", "/craft-model", 4_096),
    RouteSpec::served("POST", "/craft-panel-result", 16_000),
    RouteSpec::served("POST", "/workerman", 4_096),
    RouteSpec::served("POST", "/gear/builds", 300_000),
    // Explicit live readers and capture jobs. Every one validates the same
    // inputs and publishes only a verified/unknown result; none answers 501.
    RouteSpec::served("GET", "/stream", 0),
    RouteSpec::served("GET", "/gear/sweep", 0),
    RouteSpec::served("POST", "/grind-command", 4_096),
    RouteSpec::served("POST", "/cp-read", 4_096),
    RouteSpec::served("POST", "/gear/ocr", 3_500_000),
    RouteSpec::served("POST", "/gear/sweep", 900_000),
];

/// Every shipped route. The integration suite walks this list so the router,
/// body limits and compatibility tests cannot drift apart.
pub fn route_specs() -> &'static [RouteSpec] {
    ROUTES
}

pub(crate) fn lookup(method: &str, path: &str) -> Option<&'static RouteSpec> {
    ROUTES
        .iter()
        .find(|route| route.method == method && route.path == path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn route_specs_are_unique_and_body_limits_are_complete() {
        let mut seen = HashSet::new();
        for route in ROUTES {
            assert!(
                seen.insert((route.method, route.path)),
                "duplicate route {} {}",
                route.method,
                route.path
            );
            assert!(
                matches!(route.method, "GET" | "POST"),
                "unexpected method {}",
                route.method
            );
            if route.method == "GET" {
                assert_eq!(route.body_limit, 0, "GET {} has a body limit", route.path);
            } else {
                assert!(
                    route.body_limit > 0,
                    "POST {} has no body limit",
                    route.path
                );
            }
        }
        assert_eq!(
            ROUTES.len(),
            37,
            "route count changed; update the docs and tests together"
        );
    }

    #[test]
    fn lookups_distinguish_methods_and_unknown_paths() {
        assert!(lookup("GET", "/health").is_some());
        assert!(lookup("POST", "/health").is_none());
        assert!(lookup("POST", "/ack").is_some());
        assert!(lookup("POST", "/craft-model").is_some());
        assert!(lookup("POST", "/gear/ocr").is_some());
        assert!(lookup("POST", "/cp-read").is_some());
        assert!(lookup("GET", "/nope").is_none());
    }
}
