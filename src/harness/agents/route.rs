//! Which model and provider an agent runs on. An agent inherits its parent's configuration
//! unless its spawn names a route the caller configured, or the caller set a default route for
//! agents. Project data (the repository instructions, every file an agent reads) goes to the
//! agent's provider, so a route to a provider other than the parent's is refused unless that
//! provider was approved for this turn. Nothing falls back silently: a refused route refuses the
//! spawn, and the reason goes to the model.

use std::sync::Arc;

use crate::harness::provider::Provider;

/// The provider, model and reasoning effort an agent runs on.
#[derive(Clone)]
pub struct Config {
    pub provider: Arc<dyn Provider>,
    pub model: String,
    pub effort: Option<String>,
}

fn destination(p: &Arc<dyn Provider>) -> (String, String) {
    (p.name().into(), p.endpoint())
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("provider", &self.provider.name())
            .field("endpoint", &self.provider.endpoint())
            .field("model", &self.model)
            .field("effort", &self.effort)
            .finish()
    }
}

/// A named alternative for an agent.
#[derive(Clone)]
pub struct Route {
    pub name: String,
    pub model: String,
    /// `None` keeps the parent's reasoning effort when the provider is the parent's.
    pub effort: Option<String>,
    /// `None` is the parent's provider.
    pub provider: Option<Arc<dyn Provider>>,
}

#[derive(Clone, Default)]
pub struct Routing {
    routes: Vec<Route>,
    default_route: Option<String>,
    approved: Vec<(String, String)>,
}

#[cfg_attr(not(test), allow(dead_code))] // Configured by the caller that wires agents into the workspace.
impl Routing {
    pub fn route(mut self, route: Route) -> Self {
        self.routes.push(route);
        self
    }

    /// The route agents use unless their spawn names another.
    pub fn default_route(mut self, name: &str) -> Self {
        self.default_route = Some(name.into());
        self
    }

    /// The user approved sending this turn's project data to this provider at this endpoint
    /// (see [`Provider::endpoint`]). Approving a name alone is not enough: another server of the
    /// same kind is another destination.
    pub fn approve_endpoint(mut self, provider: &str, endpoint: &str) -> Self {
        self.approved.push((provider.into(), endpoint.into()));
        self
    }

    pub fn names(&self) -> Vec<&str> {
        self.routes.iter().map(|r| r.name.as_str()).collect()
    }

    /// The configuration of an agent started by one running on `parent`.
    pub fn resolve(&self, parent: &Config, wanted: Option<&str>) -> Result<Config, String> {
        let Some(wanted) = wanted.or(self.default_route.as_deref()) else {
            return Ok(parent.clone());
        };
        let Some(route) = self.routes.iter().find(|r| r.name == wanted) else {
            return Err(if self.routes.is_empty() {
                format!(
                    "there is no route `{wanted}`: none are configured, and the agent would inherit yours"
                )
            } else {
                format!(
                    "there is no route `{wanted}` (available: {})",
                    self.names().join(", ")
                )
            });
        };
        let same = route.provider.as_ref().is_none_or(|p| {
            Arc::ptr_eq(p, &parent.provider) || destination(p) == destination(&parent.provider)
        });
        if same {
            return Ok(Config {
                provider: parent.provider.clone(),
                model: route.model.clone(),
                effort: route.effort.clone().or_else(|| parent.effort.clone()),
            });
        }
        let provider = route
            .provider
            .clone()
            .expect("a different provider is named");
        let (name, endpoint) = destination(&provider);
        if !self
            .approved
            .iter()
            .any(|(n, e)| *n == name && *e == endpoint)
        {
            return Err(format!(
                "route `{wanted}` would send this project's data to {name} at {endpoint}, which \
                 was not approved for this turn"
            ));
        }
        Ok(Config {
            provider,
            model: route.model.clone(),
            effort: route.effort.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::scripted::Scripted;

    fn config(p: &Arc<dyn Provider>) -> Config {
        Config {
            provider: p.clone(),
            model: "big".into(),
            effort: Some("high".into()),
        }
    }

    fn provider() -> Arc<dyn Provider> {
        Arc::new(Scripted::new(Vec::new()))
    }

    fn route(name: &str, provider: Option<Arc<dyn Provider>>) -> Route {
        Route {
            name: name.into(),
            model: "small".into(),
            effort: None,
            provider,
        }
    }

    #[test]
    fn an_agent_inherits_unless_a_route_is_named_or_defaulted() {
        let p = provider();
        let parent = config(&p);
        let none = Routing::default();
        let c = none.resolve(&parent, None).unwrap();
        assert_eq!(
            (c.model.as_str(), c.effort.as_deref()),
            ("big", Some("high"))
        );
        assert!(
            none.resolve(&parent, Some("fast"))
                .unwrap_err()
                .contains("none are configured")
        );
        let routing = Routing::default().route(route("fast", None));
        let c = routing.resolve(&parent, Some("fast")).unwrap();
        assert_eq!(
            (c.model.as_str(), c.effort.as_deref()),
            ("small", Some("high"))
        );
        assert!(Arc::ptr_eq(&c.provider, &p));
        let err = routing.resolve(&parent, Some("slow")).unwrap_err();
        assert!(err.contains("available: fast"), "{err}");
        let c = routing
            .clone()
            .default_route("fast")
            .resolve(&parent, None)
            .unwrap();
        assert_eq!(c.model, "small");
    }

    /// A provider named "scripted" that lives at `endpoint`.
    struct At(&'static str);

    impl Provider for At {
        fn name(&self) -> &'static str {
            "scripted"
        }

        fn endpoint(&self) -> String {
            self.0.into()
        }

        fn stream(
            &self,
            _: &crate::harness::provider::ModelRequest,
            _: &crate::harness::provider::Cancel,
            _: &mut dyn FnMut(crate::harness::provider::StreamEvent),
        ) {
        }
    }

    fn at(endpoint: &'static str) -> Arc<dyn Provider> {
        Arc::new(At(endpoint))
    }

    #[test]
    fn approval_is_for_one_endpoint_not_for_a_provider_name() {
        let home = at("https://home.test");
        let elsewhere = at("https://other.test");
        let routing = Routing::default().route(route("elsewhere", Some(elsewhere.clone())));
        let err = routing
            .resolve(&config(&home), Some("elsewhere"))
            .unwrap_err();
        assert!(err.contains("scripted at https://other.test"), "{err}");
        let defaulted = routing.clone().default_route("elsewhere");
        assert!(
            defaulted.resolve(&config(&home), None).is_err(),
            "a default route is no consent"
        );
        let wrong = routing
            .clone()
            .approve_endpoint("scripted", "https://home.test");
        assert!(
            wrong.resolve(&config(&home), Some("elsewhere")).is_err(),
            "same name, other server"
        );
        let named_only = routing
            .clone()
            .approve_endpoint("other", "https://other.test");
        assert!(
            named_only
                .resolve(&config(&home), Some("elsewhere"))
                .is_err()
        );
        let approved = routing.approve_endpoint("scripted", "https://other.test");
        let c = approved.resolve(&config(&home), Some("elsewhere")).unwrap();
        assert!(Arc::ptr_eq(&c.provider, &elsewhere));
        assert_eq!(
            c.effort, None,
            "an effort of one provider is not assumed valid for another"
        );
    }

    #[test]
    fn another_instance_at_the_same_endpoint_is_the_same_destination() {
        let a = at("https://home.test");
        let b = at("https://home.test");
        let routing = Routing::default().route(route("again", Some(b.clone())));
        let c = routing.resolve(&config(&a), Some("again")).unwrap();
        assert_eq!(c.model, "small");
        assert_eq!(
            c.effort.as_deref(),
            Some("high"),
            "same destination keeps the effort"
        );
    }

    #[test]
    fn origins_drop_paths_and_credentials() {
        use crate::harness::provider::origin;
        assert_eq!(
            origin("HTTPS://Api.Test:8443/v1/x?k=1"),
            "https://api.test:8443"
        );
        assert_eq!(origin("https://user:pw@host.test/v1"), "https://host.test");
        assert_eq!(origin("nonsense"), "");
    }
}
