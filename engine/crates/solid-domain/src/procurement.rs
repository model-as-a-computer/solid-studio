//! Specifications acknowledged by the operator and bound to member IDs.
//! A geometry heuristic cannot identify a catalog item or a supplier.
use std::collections::BTreeMap;

pub type Specifications = BTreeMap<String, String>;

pub fn valid_spec(value: &str) -> bool {
    value.trim() == value
        && (3..=120).contains(&value.chars().count())
        && !value.starts_with(['=', '+', '-', '@'])
        && !value.chars().any(|c| c.is_control() || c == '|')
        && value.chars().any(|c| c.is_alphanumeric())
        && !matches!(
            value.to_ascii_lowercase().as_str(),
            "tbd"
                | "unknown"
                | "pending"
                | "n/a"
                | "catalog item, verify specification"
                | "采购规格待核"
                | "待确认"
        )
}

pub fn validate(
    specs: &Specifications,
    mut purchased: impl FnMut(&str) -> bool,
) -> Result<(), String> {
    for (id, spec) in specs {
        if !purchased(id) || !valid_spec(spec) {
            return Err(format!(
                "Invalid purchase specification or unknown purchased member {id}"
            ));
        }
    }
    Ok(())
}

pub fn read(settings: &serde_json::Value) -> Result<Specifications, String> {
    match settings.get("purchase_specs") {
        None => Ok(Specifications::new()),
        Some(record) => serde_json::from_value(record.clone()).map_err(|e| e.to_string()),
    }
}

/// Keep the member-to-spec mapping even in grouped procurement rows.
pub fn description(ids: &[String], specs: &Specifications) -> String {
    ids.iter()
        .map(|id| {
            let label = specs
                .get(id)
                .map(String::as_str)
                .unwrap_or("specification pending");
            format!("Item {id} · {label}")
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

#[test]
fn purchase_evidence_is_bound_to_a_single_acknowledged_member() {
    for invalid in [
        "",
        "TBD",
        "=cmd",
        "=1+1",
        "a\nb",
        " abc",
        "未确认 | SKU",
        "采购规格待核",
    ] {
        assert!(!valid_spec(invalid));
    }
    let specs = Specifications::from([("A".into(), "ISO 7089 M3 · A2".into())]);
    assert!(validate(&specs, |id| id == "A").is_ok());
    assert!(validate(&specs, |id| id == "B").is_err());
    assert_eq!(
        description(&["A".into(), "B".into()], &specs),
        "Item A · ISO 7089 M3 · A2 | Item B · specification pending"
    );
}
