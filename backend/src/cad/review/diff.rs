use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Quantity<'a> {
    count: u64,
    paths: BTreeSet<&'a str>,
    parent_name: &'a str,
    part_name: &'a str,
}

struct Index<'a> {
    ids: HashMap<&'a str, &'a Value>,
    signatures: HashMap<&'a str, &'a Value>,
    mappings: HashMap<&'a str, &'a Value>,
    quantities: BTreeMap<(&'a str, &'a str), Quantity<'a>>,
}
impl<'a> Index<'a> {
    fn build(r: &'a Value) -> Self {
        let ids: HashMap<_, _> = sources(r).map(|v| (text(&v["id"]), v)).collect();
        let signatures = ids
            .values()
            .map(|v| (text(&v["stableSignature"]), *v))
            .collect();
        let mappings = array(&r["mappings"])
            .iter()
            .map(|v| (text(&ids[text(&v["sourceId"])]["stableSignature"]), v))
            .collect();
        let mut quantities = BTreeMap::new();
        for v in array(&r["instances"]) {
            let parent = ids[text(&v["parentAssemblyNodeId"])];
            let part = ids[text(&v["partDefinitionId"])];
            let key = (
                text(&parent["stableSignature"]),
                text(&part["stableSignature"]),
            );
            let group = quantities.entry(key).or_insert_with(Quantity::default);
            group.parent_name = text(&parent["name"]);
            group.part_name = text(&part["name"]);
            group.count += v["quantity"].as_u64().unwrap_or(1);
            group.paths.insert(text(&v["instancePath"]));
        }
        Self {
            ids,
            signatures,
            mappings,
            quantities,
        }
    }
    fn parent(&self, v: &Value) -> &Value {
        self.ids
            .get(text(&v["parentAssemblyNodeId"]))
            .copied()
            .unwrap_or(&Value::Null)
    }
}

pub(super) fn diff(d: &Collections, r: &Value) -> Value {
    let previous =
        find(&d["cadSnapshots"], text(&r["item"]["previousSnapshotId"])).unwrap_or(&Value::Null);
    let old = Index::build(previous);
    let new = Index::build(r);
    let mut result = json!({"previousSnapshotId":previous["id"],"warnings":r["warnings"]});
    for (source, label) in [
        ("nodes", "Assemblies"),
        ("parts", "Parts"),
        ("instances", "PartInstances"),
    ] {
        for (action, left, right) in [("added", r, &old), ("removed", previous, &new)] {
            result[format!("{action}{label}")]=Value::Array(array(&left[source]).iter().filter(|v|!right.signatures.contains_key(text(&v["stableSignature"]))).map(|v|{
                if source=="instances"{return v.clone()}
                let field=if source=="parts"{"partNumber"}else{"instancePath"};
                json!({"id":v["id"],"sourceId":v["sourceId"],"name":v["name"],"stableSignature":v["stableSignature"],(field):v[field]})
            }).collect());
        }
        if source == "parts" {
            continue;
        }
        result[format!("moved{label}")]=Value::Array(array(&r[source]).iter().filter_map(|v|{
            let prior=old.signatures.get(text(&v["stableSignature"]))?;
            let before=old.parent(prior);
            let after=new.parent(v);
            if before["stableSignature"]==after["stableSignature"]{return None}
            Some(if source=="nodes"{json!({"sourceId":v["sourceId"],"name":v["name"],"previousParentSourceId":prior["parentSourceId"],"currentParentSourceId":v["parentSourceId"]})}
                else{json!({"sourceId":v["sourceId"],"previousParentAssemblyName":before["name"],"currentParentAssemblyName":after["name"]})})
        }).collect());
    }
    result["quantityChangedPartGroups"]=Value::Array(new.quantities.iter().filter_map(|(key,after)|{
        let before=old.quantities.get(key)?;
        (before.count!=after.count).then(||json!({"parentAssemblyName":after.parent_name,"partName":after.part_name,"previousQuantity":before.count,"currentQuantity":after.count,
            "addedInstancePaths":after.paths.difference(&before.paths).collect::<Vec<_>>(),"removedInstancePaths":before.paths.difference(&after.paths).collect::<Vec<_>>() }))
    }).collect());
    result["mappingChanges"]=Value::Array(array(&r["mappings"]).iter().filter_map(|m|{
        if previous.is_null(){return None}
        let key=text(&new.ids[text(&m["sourceId"])]["stableSignature"]);
        match old.mappings.get(key){
            Some(p) if p["targetKind"]!=m["targetKind"]||p["targetId"]!=m["targetId"]=>Some(json!({"type":"mapping_target_changed","sourceKind":m["sourceKind"],"sourceId":m["sourceId"],"previousTargetKind":p["targetKind"],"previousTargetId":p["targetId"],"currentTargetKind":m["targetKind"],"currentTargetId":m["targetId"]})),
            None if m["targetKind"]=="UNMAPPED"=>Some(json!({"type":"new_unmapped_candidate","sourceKind":m["sourceKind"],"sourceId":m["sourceId"]})),
            _=>None,
        }
    }).collect());
    result
}
