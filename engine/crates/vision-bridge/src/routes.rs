//! One registry of the shipped bridge routes.
//!
//! The router, body limits, the explicit Python-only 501 table and the
//! compatibility test all read this list, so a new route cannot be added to one
//! place and forgotten in another.

/// A route the Python bridge has shipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteSpec {
    pub method: &'static str,
    pub path: &'static str,
    /// `None` means `vision-bridge` serves it. `Some` names the Python module
    /// the missing implementation belongs to.
    pub python_dependency: Option<&'static str>,
    /// Maximum POST body in bytes; zero for GET routes.
    pub body_limit: usize,
}

impl RouteSpec {
    const fn ported(method: &'static str, path: &'static str, body_limit: usize) -> Self {
        Self {
            method,
            path,
            python_dependency: None,
            body_limit,
        }
    }

    const fn python(
        method: &'static str,
        path: &'static str,
        dependency: &'static str,
        body_limit: usize,
    ) -> Self {
        Self {
            method,
            path,
            python_dependency: Some(dependency),
            body_limit,
        }
    }

    pub fn is_ported(&self) -> bool {
        self.python_dependency.is_none()
    }
}

const ROUTES: &[RouteSpec] = &[
    // State and static routes served by the P2 bridge.
    RouteSpec::ported("GET", "/", 0),
    RouteSpec::ported("GET", "/planner", 0),
    RouteSpec::ported("GET", "/fairy", 0),
    RouteSpec::ported("GET", "/health", 0),
    RouteSpec::ported("GET", "/durability", 0),
    RouteSpec::ported("GET", "/cp-reading", 0),
    RouteSpec::ported("GET", "/cp-plan", 0),
    RouteSpec::ported("GET", "/tool-reader", 0),
    RouteSpec::ported("GET", "/guild-quest", 0),
    RouteSpec::ported("GET", "/stream-state", 0),
    RouteSpec::ported("GET", "/craft-panel-events", 0),
    RouteSpec::ported("GET", "/favicon.ico", 0),
    RouteSpec::ported("POST", "/ack", 4_096),
    RouteSpec::ported("POST", "/show", 4_096),
    // Routes whose answer still needs Python domain code.
    RouteSpec::python("GET", "/stream", "live_grind", 0),
    RouteSpec::python("GET", "/gear/extras", "gear_catalog", 0),
    RouteSpec::python("GET", "/gear/builds", "gear_store", 0),
    RouteSpec::python("GET", "/gear/sweep", "gear_sweep", 0),
    RouteSpec::python("GET", "/prices", "price_book", 0),
    RouteSpec::python("GET", "/timer-earnings", "activity_data+price_book", 0),
    RouteSpec::python("GET", "/grind-session", "activity_data+price_book", 0),
    RouteSpec::python("POST", "/market-prices", "price_book", 250_000),
    RouteSpec::python("POST", "/craft-quotes", "price_book", 16_384),
    RouteSpec::python("POST", "/craft-market", "price_book+craft_economy", 4_096),
    RouteSpec::python("POST", "/craft-model", "craft_economy", 4_096),
    RouteSpec::python(
        "POST",
        "/craft-panel-result",
        "craft_panel_contract",
        16_000,
    ),
    RouteSpec::python("POST", "/grind-command", "live_grind", 4_096),
    RouteSpec::python("POST", "/cp-read", "cp_ocr", 4_096),
    RouteSpec::python("POST", "/workerman", "workerman+cp_planner", 4_096),
    RouteSpec::python("POST", "/gear/ocr", "gear_ocr", 3_500_000),
    RouteSpec::python("POST", "/gear/sweep", "gear_sweep", 900_000),
    RouteSpec::python("POST", "/gear/builds", "gear_store", 300_000),
];

/// Every shipped route and whether the Rust bridge serves it. The integration
/// suite walks this list so the 501 inventory cannot drift.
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
            if route.is_ported() {
                assert_eq!(route.python_dependency, None);
            } else {
                assert!(
                    route
                        .python_dependency
                        .is_some_and(|dependency| !dependency.is_empty()),
                    "route {} names no dependency",
                    route.path
                );
            }
        }
        assert_eq!(
            ROUTES.iter().filter(|route| route.is_ported()).count(),
            14,
            "served-route count changed; update the docs and tests together"
        );
        assert_eq!(
            ROUTES.iter().filter(|route| !route.is_ported()).count(),
            18,
            "Python-only route count changed; update the 501 inventory"
        );
    }

    #[test]
    fn lookups_distinguish_methods_and_unknown_paths() {
        assert!(lookup("GET", "/health").is_some_and(RouteSpec::is_ported));
        assert!(lookup("POST", "/health").is_none());
        assert!(lookup("POST", "/ack").is_some_and(RouteSpec::is_ported));
        assert_eq!(
            lookup("POST", "/craft-model").and_then(|route| route.python_dependency),
            Some("craft_economy")
        );
        assert!(lookup("GET", "/nope").is_none());
    }
}
