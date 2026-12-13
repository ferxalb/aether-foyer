use super::*;

/// At most one sum of eight path/product terms; expressions never recurse arbitrarily.
pub(super) fn parse(
    v: &Value,
    state: &BTreeMap<String, f64>,
    sums: bool,
) -> Result<Binding, String> {
    if let Some(p) = v.as_str().filter(|p| state.contains_key(*p)) {
        return Ok(Binding::Path(p.into()));
    }
    if sums && v.get("sum").is_some() {
        fields(v, &["sum"])?;
        let terms = v["sum"]
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 8)
            .ok_or("Expected 1–8 sum terms")?;
        return Ok(Binding::Sum(
            terms
                .iter()
                .map(|t| parse(t, state, false))
                .collect::<Result<_, _>>()?,
        ));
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
}
