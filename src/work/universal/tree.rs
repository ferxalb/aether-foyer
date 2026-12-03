//! Flat ID references are resolved once, before any native elements are constructed.
use super::*;
use std::collections::{BTreeSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};

impl Surface {
    pub(super) fn parse_tree(v: &Value) -> Result<Self, String> {
        fields(v, &["version", "root", "state", "components"])?;
        let root = text(v, "root")?;
        let items = v["components"]
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 40)
            .ok_or("Expected 1–40 nodes")?;
        let mut leaves = Vec::new();
        let mut extras = Vec::new();
        let mut ids = BTreeSet::new();
        for c in items {
            let id = text(c, "id")?;
            if !ids.insert(id.clone()) {
                return Err("Duplicate component id".into());
            }
            match c["type"].as_str() {
                Some("Column" | "Row" | "Text" | "Heading" | "Chart") => extras.push(c),
                _ => leaves.push(c.clone()),
            }
        }
        // Reuse the exact v1 leaf/control validation, including unique writable paths.
        if leaves.is_empty() {
            return Err("Expected at least one numeric component".into());
        }
        let mut surface = Self::parse_flat(
            &json!({"version":1,"state":v["state"],"components":leaves}),
            true,
        )?;
        for c in &extras {
            let label = text(c, "label")?;
            let kind = match c["type"].as_str().unwrap() {
                "Column" | "Row" => {
                    fields(c, &["id", "type", "label", "children"])?;
                    Kind::Stack {
                        children: Vec::new(),
                        horizontal: c["type"] == "Row",
                    }
                }
                "Chart" => {
                    fields(c, &["id", "type", "label", "values", "max", "unit"])?;
                    let values = c["values"]
                        .as_array()
                        .filter(|a| !a.is_empty() && a.len() <= 32)
                        .ok_or("Expected 1–32 chart samples")?;
                    let mut bindings = Vec::new();
                    for value in values {
                        bindings.push(binding::parse(value, &surface.state, true)?);
                    }
                    let max = number(c, "max")?;
                    if max <= 0. {
                        return Err("Invalid chart maximum".into());
                    }
                    Kind::Chart {
                        values: bindings,
                        max,
                    }
                }
                _ => {
                    fields(c, &["id", "type", "label"])?;
                    Kind::Text {
                        emphasis: c["type"] == "Heading",
                    }
                }
            };
            let unit = if c.get("unit").is_some() {
                text(c, "unit")?
            } else {
                String::new()
            };
            surface.components.push(Component {
                id: text(c, "id")?,
                label,
                unit,
                prominent: false,
                kind,
            });
        }
        let lookup: BTreeMap<_, _> = surface
            .components
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect();
        for c in extras {
            if !matches!(c["type"].as_str(), Some("Row" | "Column")) {
                continue;
            }
            let children = c["children"]
                .as_array()
                .filter(|a| !a.is_empty() && a.len() <= 12)
                .ok_or("Expected 1–12 children")?;
            let resolved = children
                .iter()
                .map(|id| {
                    id.as_str()
                        .and_then(|id| lookup.get(id))
                        .copied()
                        .ok_or("Unknown child id".to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            let Kind::Stack { children, .. } =
                &mut surface.components[*lookup.get(c["id"].as_str().unwrap()).unwrap()].kind
            else {
                unreachable!()
            };
            *children = resolved;
        }
        let root = *lookup.get(&root).ok_or("Unknown root")?;
        let mut visited = BTreeSet::new();
        surface.visit(root, 0, &mut visited)?;
        if visited.len() != surface.components.len() {
            return Err("Unreachable component".into());
        }
        let Kind::Stack {
            children,
            horizontal: false,
        } = &surface.components[root].kind
        else {
            return Err("Root must be a Column".into());
        };
        surface.roots = children.clone();
        for &section in &surface.roots {
            let mut nodes = BTreeSet::new();
            surface.visit(section, 0, &mut nodes)?;
            if nodes.len() > 16 {
                return Err("Section exceeds 16 nodes".into());
            }
        }
        Ok(surface)
    }

    fn visit(&self, index: usize, depth: usize, seen: &mut BTreeSet<usize>) -> Result<(), String> {
        if depth > 6 {
            return Err("Tree exceeds depth 6".into());
        }
        if !seen.insert(index) {
            return Err("Cycle or shared child".into());
        }
        if let Kind::Stack { children, .. } = &self.components[index].kind {
            for &child in children {
                self.visit(child, depth + 1, seen)?;
            }
        }
        Ok(())
    }

    pub fn roots(&self) -> &[usize] {
        &self.roots
    }

    pub fn binding_value(&self, binding: &Binding) -> f64 {
        match binding {
            Binding::Path(p) => self.state[p],
            Binding::Product(a, b) => self.state[a] * self.state[b],
            Binding::Sum(terms) => terms.iter().map(|t| self.binding_value(t)).sum(),
        }
    }

    /// Include only the state used by this virtualized section. Immutable structure is
    /// already keyed by the tool call; unrelated edits do not remeasure this section.
    pub fn revision(&self, index: usize) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash_values(index, &mut h);
        h.finish()
    }

    fn hash_values(&self, index: usize, h: &mut DefaultHasher) {
        match &self.components[index].kind {
            Kind::Stack { children, .. } => {
                for &child in children {
                    self.hash_values(child, h);
                }
            }
            Kind::Chart { values, .. } => {
                for v in values {
                    self.binding_value(v).to_bits().hash(h);
                }
            }
            _ => self.value(&self.components[index]).to_bits().hash(h),
        }
    }
}

pub(super) fn schema() -> Value {
    let mut s = schema_v1();
    s["properties"]["version"] = json!({"const":2});
    s["properties"]["root"] = json!({"type":"string","minLength":1,"maxLength":120});
    s["required"] = json!(["version", "root", "state", "components"]);
    s["properties"]["components"]["maxItems"] = json!(40);
    let base =
        schema_v1()["properties"]["components"]["items"]["oneOf"][1]["properties"]["value"].clone();
    let binding = json!({"oneOf":[base,{"type":"object","properties":{"sum":{"type":"array","minItems":1,"maxItems":8,"items":base}},"required":["sum"],"additionalProperties":false}]});
    s["properties"]["components"]["items"]["oneOf"][1]["properties"]["prominent"] =
        json!({"type":"boolean"});
    for index in [1, 2] {
        s["properties"]["components"]["items"]["oneOf"][index]["properties"]["value"] =
            binding.clone();
    }
    let variants = s["properties"]["components"]["items"]["oneOf"]
        .as_array_mut()
        .unwrap();
    for kind in ["Column", "Row", "Text", "Heading", "Chart"] {
        let mut props = json!({"id":{"type":"string","minLength":1,"maxLength":120},"label":{"type":"string","minLength":1,"maxLength":120},"type":{"const":kind}});
        let mut required = vec!["id", "type", "label"];
        if kind == "Column" || kind == "Row" {
            props["children"] =
                json!({"type":"array","minItems":1,"maxItems":12,"items":{"type":"string"}});
            required.push("children");
        }
        if kind == "Chart" {
            props["values"] = json!({"type":"array","minItems":1,"maxItems":32,"items":binding});
            props["max"] = json!({"type":"number","exclusiveMinimum":0});
            props["unit"] = json!({"type":"string","minLength":1,"maxLength":120});
            required.extend(["values", "max"]);
        }
        variants.push(json!({"type":"object","properties":props,"required":required,"additionalProperties":false}));
    }
    s
}
