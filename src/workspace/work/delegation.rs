//! Which models the agents of a turn may run on, read from `routes.conf` beside the work
//! history. A turn's agents inherit the turn's provider, model and effort; this file names
//! cheaper alternatives the model may pick with `spawn_agent {route}`. One tab-separated line each:
//!
//! ```text
//! route <name> <model> [effort] [base url]
//! consent <base url>
//! ```
//!
//! A route without a base url stays on the turn's provider (same destination, no consent
//! needed). A route with one sends the project's data to that server, so it is used only if a
//! `consent` line names the same server: the runtime refuses it otherwise and says why. Servers
//! that need a key (anything but this computer) cannot be routed to: Foyer holds no key for them,
//! so the route is dropped and listed in `notes`. Nothing here is ever sent anywhere.

use std::path::Path;
use std::sync::Arc;

use crate::harness::agents::{Route, Routing};
use crate::harness::openai::{OpenAi, OpenAiConfig};
use crate::harness::provider::{Provider, origin};

/// A route as written: name, model, effort, base url.
type RouteLine = (String, String, Option<String>, Option<String>);

#[derive(Debug, Default, PartialEq)]
pub(super) struct Parsed {
    routes: Vec<RouteLine>,
    consents: Vec<String>,
    pub notes: Vec<String>,
}

/// At most this many routes are read; the rest are ignored (and noted).
const MAX_ROUTES: usize = 8;

pub(super) fn parse(text: &str) -> Parsed {
    let mut out = Parsed::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let field = |i: usize| f.get(i).map(|s| s.trim()).filter(|s| !s.is_empty());
        match (f[0], field(1), field(2)) {
            ("route", Some(name), Some(model)) if out.routes.len() < MAX_ROUTES => {
                if out.routes.iter().all(|r| r.0 != name) {
                    let effort = field(3).map(str::to_owned);
                    let url = field(4).map(str::to_owned);
                    out.routes.push((name.into(), model.into(), effort, url));
                } else {
                    out.notes
                        .push(format!("line {}: route `{name}` is repeated", n + 1));
                }
            }
            ("consent", Some(url), _) => out.consents.push(url.into()),
            _ => out
                .notes
                .push(format!("line {}: not understood, ignored", n + 1)),
        }
    }
    out
}

impl Parsed {
    /// The routing for a turn, and what was left out. A route's server is built here but
    /// reached only if an agent is actually routed to it, and only with consent.
    pub fn routing(&self) -> (Routing, Vec<String>) {
        let mut routing = Routing::default();
        let mut notes = self.notes.clone();
        for (name, model, effort, url) in &self.routes {
            let provider: Option<Arc<dyn Provider>> = match url {
                None => None,
                Some(url) => match local_server(url) {
                    Ok(p) => Some(p),
                    Err(why) => {
                        notes.push(format!("route `{name}` dropped: {why}"));
                        continue;
                    }
                },
            };
            if let Some(p) = &provider
                && self.consents.iter().any(|c| origin(c) == p.endpoint())
            {
                routing = routing.approve_endpoint(p.name(), &p.endpoint());
            }
            routing = routing.route(Route {
                name: name.clone(),
                model: model.clone(),
                effort: effort.clone(),
                provider,
            });
        }
        (routing, notes)
    }
}

/// An OpenAI-compatible server on this computer, the only kind that needs no saved key.
fn local_server(url: &str) -> Result<Arc<dyn Provider>, String> {
    let config = OpenAiConfig::compatible(url, None);
    config.request_url()?;
    if !config.key_optional() {
        return Err(
            "Foyer has no key for that server (only servers on this computer are used)".into(),
        );
    }
    Ok(Arc::new(OpenAi::new(config)))
}

/// `routes.conf` in `dir`, if there is one. A missing or unreadable file means no routes.
pub(super) fn load(dir: Option<&Path>) -> Parsed {
    dir.and_then(|d| std::fs::read_to_string(d.join("routes.conf")).ok())
        .map(|text| parse(&text))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: &str = "http://127.0.0.1:11434/v1";

    #[test]
    fn lines_are_parsed_and_bad_ones_are_noted_not_trusted() {
        let text = format!(
            "# routes\nroute\tfast\tsmall\tlow\nroute\tfast\tother\nroute\tlocal\tllama\t\t{LOCAL}\nconsent\t{LOCAL}\nnonsense\n"
        );
        let p = parse(&text);
        assert_eq!(p.routes.len(), 2);
        assert_eq!(
            p.routes[0],
            ("fast".into(), "small".into(), Some("low".into()), None)
        );
        assert_eq!(p.routes[1].3.as_deref(), Some(LOCAL));
        assert_eq!(p.consents, [LOCAL]);
        assert_eq!(p.notes.len(), 2, "{:?}", p.notes);
    }

    #[test]
    fn a_remote_server_is_never_routed_to() {
        let text = "route\tcloud\tbig\t\thttps://models.example.test/v1\nconsent\thttps://models.example.test\n";
        let (routing, notes) = parse(text).routing();
        assert!(routing.names().is_empty());
        assert!(notes.iter().any(|n| n.contains("no key")), "{notes:?}");
    }

    #[test]
    fn a_local_route_is_offered_with_or_without_consent() {
        let (routing, notes) = parse(&format!("route\tlocal\tllama\t\t{LOCAL}\n")).routing();
        assert_eq!(routing.names(), ["local"]);
        assert!(notes.is_empty());
        // Consent is enforced by the runtime when the route is used (see `agents::route`).
        let text = format!("route\tlocal\tllama\t\t{LOCAL}\nconsent\thttp://127.0.0.1:11434\n");
        assert_eq!(parse(&text).routing().0.names(), ["local"]);
    }

    #[test]
    fn a_missing_file_means_no_routes() {
        assert!(load(None).routing().0.names().is_empty());
        let nowhere = Path::new("/nonexistent-foyer-dir");
        assert!(load(Some(nowhere)).routing().0.names().is_empty());
    }
}
