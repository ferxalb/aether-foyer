//! A bounded declarative catalog. Model data selects native components; it cannot name
//! actions, tools, URLs, code or containers. Local edits replace one state path. Expressions
//! are deliberately non-recursive and revisions depend only on a component's bindings.
use serde_json::{Value, json};
use std::collections::BTreeMap;
mod demo;
mod tree;
#[cfg(test)]
mod tree_tests {
    include!("universal/tests.rs");
}
pub use demo::frame_budget;

#[derive(Clone, Debug, PartialEq)]
pub enum Binding {
    Path(String),
    Product(String, String),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Stack {
        children: Vec<usize>,
        horizontal: bool,
    },
    Text {
        emphasis: bool,
    },
    Chart {
        values: Vec<Binding>,
        max: f64,
    },
    Number {
        path: String,
        min: f64,
        max: f64,
        step: f64,
    },
    Metric {
        value: Binding,
    },
    Bar {
        value: Binding,
        max: f64,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub id: String,
    pub label: String,
    pub unit: String,
    pub kind: Kind,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub components: Vec<Component>,
    state: BTreeMap<String, f64>,
    roots: Vec<usize>,
}

fn fields(v: &Value, allowed: &[&str]) -> Result<(), String> {
    let m = v.as_object().ok_or("Expected an object")?;
    if m.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err("Unknown Universal Render field".into());
    }
    Ok(())
}
fn text(v: &Value, k: &str) -> Result<String, String> {
    v[k].as_str()
        .filter(|s| !s.is_empty() && s.len() <= 120 && !s.chars().any(char::is_control))
        .map(str::to_owned)
        .ok_or_else(|| format!("Invalid {k}"))
}
fn number(v: &Value, k: &str) -> Result<f64, String> {
    v[k].as_f64()
        .filter(|n| n.is_finite() && n.abs() <= 1e12)
        .ok_or_else(|| format!("Invalid {k}"))
}
fn path(s: &str) -> bool {
    s.starts_with('/')
        && s.len() > 1
        && s.len() <= 64
        && s[1..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
impl Surface {
    pub fn parse(v: &Value) -> Result<Self, String> {
        if v.to_string().len() > 16 * 1024 {
            return Err("Visualization exceeds 16 KiB".into());
        }
        if v["version"].as_u64() == Some(2) {
            return Self::parse_tree(v);
        }
        fields(v, &["version", "state", "components"])?;
        if v["version"].as_u64() != Some(1) {
            return Err("Unsupported visualization version".into());
        }
        let data = v["state"]
            .as_object()
            .filter(|m| !m.is_empty() && m.len() <= 16)
            .ok_or("Expected 1–16 state values")?;
        let mut state = BTreeMap::new();
        for (key, value) in data {
            if !path(key) {
                return Err("Invalid state path".into());
            }
            state.insert(
                key.clone(),
                value
                    .as_f64()
                    .filter(|n| n.is_finite() && n.abs() <= 1e12)
                    .ok_or("Invalid state value")?,
            );
        }
        let items = v["components"]
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 24)
            .ok_or("Expected 1–24 components")?;
        let mut components: Vec<Component> = Vec::new();
        let binding = |v: &Value| -> Result<Binding, String> {
            if let Some(p) = v.as_str().filter(|p| state.contains_key(*p)) {
                return Ok(Binding::Path(p.into()));
            }
            fields(v, &["multiply"])?;
            let a = v["multiply"]
                .as_array()
                .filter(|a| a.len() == 2)
                .ok_or("Expected two multiply paths")?;
            let get = |i: usize| {
                a[i].as_str()
                    .filter(|p| state.contains_key(*p))
                    .map(str::to_owned)
                    .ok_or("Unknown binding path".to_string())
            };
            Ok(Binding::Product(get(0)?, get(1)?))
        };
        for c in items {
            let id = text(c, "id")?;
            if components.iter().any(|c| c.id == id) {
                return Err("Duplicate component id".into());
            }
            let label = text(c, "label")?;
            let unit = match c.get("unit") {
                None => String::new(),
                Some(_) => text(c, "unit")?,
            };
            let kind = match c["type"].as_str() {
                Some("Number") => {
                    fields(
                        c,
                        &["id", "type", "label", "unit", "path", "min", "max", "step"],
                    )?;
                    let path = text(c, "path")?;
                    let (min, max, step) =
                        (number(c, "min")?, number(c, "max")?, number(c, "step")?);
                    let n = *state.get(&path).ok_or("Unknown control path")?;
                    if min >= max
                        || step <= 0.
                        || step > max - min
                        || n < min
                        || n > max
                        || (max - min) / step > 10000.
                    {
                        return Err("Invalid control range".into());
                    }
                    if components
                        .iter()
                        .any(|c| matches!(&c.kind, Kind::Number { path: p, .. } if *p == path))
                    {
                        return Err("Duplicate control path".into());
                    }
                    Kind::Number {
                        path,
                        min,
                        max,
                        step,
                    }
                }
                Some("Metric") => {
                    fields(c, &["id", "type", "label", "unit", "value"])?;
                    Kind::Metric {
                        value: binding(&c["value"])?,
                    }
                }
                Some("Bar") => {
                    fields(c, &["id", "type", "label", "unit", "value", "max"])?;
                    let max = number(c, "max")?;
                    if max <= 0. {
                        return Err("Invalid bar maximum".into());
                    }
                    Kind::Bar {
                        value: binding(&c["value"])?,
                        max,
                    }
                }
                _ => return Err("Unsupported native component".into()),
            };
            components.push(Component {
                id,
                label,
                unit,
                kind,
            });
        }
        let roots = (0..components.len()).collect();
        Ok(Self {
            components,
            state,
            roots,
        })
    }
    pub fn value(&self, c: &Component) -> f64 {
        let get = |p: &String| self.state[p];
        match &c.kind {
            Kind::Stack { .. } | Kind::Text { .. } | Kind::Chart { .. } => 0.,
            Kind::Number { path, .. } => get(path),
            Kind::Metric { value } | Kind::Bar { value, .. } => match value {
                Binding::Path(p) => get(p),
                Binding::Product(a, b) => get(a) * get(b),
            },
        }
    }
    pub fn accepts(&self, id: &str, value: f64) -> bool {
        self.components.iter().any(|c| {
            c.id == id
                && match &c.kind {
                    Kind::Number { path, min, max, .. } => {
                        value.is_finite()
                            && value >= *min
                            && value <= *max
                            && self.state[path] != value
                    }
                    _ => false,
                }
        })
    }
    pub(super) fn change(&mut self, id: &str, value: f64) {
        if let Some(Component {
            kind: Kind::Number { path, .. },
            ..
        }) = self.components.iter().find(|c| c.id == id)
        {
            self.state.insert(path.clone(), value);
        }
    }
}

fn schema_v1() -> Value {
    let string = json!({"type":"string", "maxLength":120});
    let binding = json!({"oneOf":[{"type":"string"},{"type":"object","properties":{"multiply":{"type":"array","items":{"type":"string"},"minItems":2,"maxItems":2}},"required":["multiply"],"additionalProperties":false}]});
    let component = |kind: &str, extra: Value, required: &[&str]| {
        let mut props = json!({"id":string,"type":{"const":kind},"label":string,"unit":string});
        props
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let required: Vec<_> = ["id", "type", "label"]
            .into_iter()
            .chain(required.iter().copied())
            .collect();
        json!({"type":"object","properties":props,"required":required,"additionalProperties":false})
    };
    json!({"type":"object","properties":{
        "version":{"const":1},"state":{"type":"object","minProperties":1,"maxProperties":16,"additionalProperties":{"type":"number"}},
        "components":{"type":"array","minItems":1,"maxItems":24,"items":{"oneOf":[
            component("Number",json!({"path":string,"min":{"type":"number"},"max":{"type":"number"},"step":{"type":"number"}}), &["path","min","max","step"]),
            component("Metric",json!({"value":binding}), &["value"]),
            component("Bar",json!({"value":binding,"max":{"type":"number"}}), &["value","max"])
        ]}}},"required":["version","state","components"],"additionalProperties":false})
}

pub fn schema() -> Value {
    json!({"oneOf":[schema_v1(), tree::schema()]})
}

/// Deterministic transport fixture used by the actual provider loop and regression tests.
pub fn fixture() -> Value {
    json!({"version":1,"state":{"/hours":20,"/rate":75},"components":[
        {"id":"hours","type":"Number","label":"Hours per week","path":"/hours","min":0,"max":40,"step":5},
        {"id":"rate","type":"Number","label":"Hourly rate","unit":"USD","path":"/rate","min":25,"max":150,"step":25},
        {"id":"total","type":"Metric","label":"Weekly estimate","unit":"USD","value":{"multiply":["/hours","/rate"]}},
        {"id":"budget","type":"Bar","label":"Against a 3,000 USD budget","unit":"USD","value":{"multiply":["/hours","/rate"]},"max":3000}
    ]})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn universal_catalog_rejects_unbounded_or_ambiguous_specs() {
        let mutations: Vec<Box<dyn Fn(&mut Value)>> = vec![
            Box::new(|v| v["version"] = json!(2)),
            Box::new(|v| v["state"]["/hours"] = json!(100)),
            Box::new(|v| v["state"]["/nested/path"] = json!(1)),
            Box::new(|v| v["components"][1]["id"] = json!("hours")),
            Box::new(|v| v["components"][0]["step"] = json!(0)),
            Box::new(|v| v["components"][0]["step"] = json!(0.00001)),
            Box::new(|v| v["components"][0]["label"] = json!("x".repeat(121))),
            Box::new(|v| v["components"][2]["value"] = json!({"multiply":["/hours"]})),
            Box::new(|v| {
                v["components"][2]["value"] =
                    json!({"multiply":["/hours", {"multiply":["/rate","/hours"]}]})
            }),
            Box::new(|v| v["components"][3]["max"] = json!(0)),
            Box::new(|v| v["components"] = json!(vec![v["components"][0].clone(); 25])),
            Box::new(|v| v["components"][0]["type"] = json!("WebView")),
        ];
        for mutate in mutations {
            let mut v = fixture();
            mutate(&mut v);
            assert!(Surface::parse(&v).is_err(), "accepted {v}");
        }
    }
}
