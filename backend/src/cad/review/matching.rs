use super::*;

fn tokens(s: &str) -> HashSet<&str> {
    s.split('-').filter(|s| !s.is_empty()).collect()
}

struct Catalog<'a> {
    by_number: HashMap<String, Vec<&'a Value>>,
    by_name: HashMap<String, Vec<&'a Value>>,
    words: HashMap<String, Vec<usize>>,
    entries: Vec<(&'a Value, String)>,
}
impl<'a> Catalog<'a> {
    fn new(d: &'a Collections) -> Self {
        let mut catalog = Self {
            by_number: HashMap::new(),
            by_name: HashMap::new(),
            words: HashMap::new(),
            entries: Vec::new(),
        };
        for p in d["partDefinitions"]
            .iter()
            .filter(|p| p["isArchived"] != true)
        {
            let number = text(&p["partNumber"]).to_ascii_lowercase();
            if !number.is_empty() {
                catalog.by_number.entry(number).or_default().push(p);
            }
            let name = normalized(text(&p["name"]));
            catalog.by_name.entry(name.clone()).or_default().push(p);
            for w in tokens(&name) {
                catalog
                    .words
                    .entry(w.into())
                    .or_default()
                    .push(catalog.entries.len());
            }
            catalog.entries.push((p, name));
        }
        catalog
    }

    fn candidates(&self, p: &Value) -> Vec<Value> {
        let mut ranked = Vec::new();
        if let Some(matches) = self
            .by_number
            .get(&text(&p["partNumber"]).to_ascii_lowercase())
        {
            for part in matches {
                ranked.push((1.0, "EXACT_PART_NUMBER", "HIGH", *part))
            }
        } else if let Some(matches) = self.by_name.get(text(&p["normalizedName"])) {
            for part in matches {
                ranked.push((
                    0.95,
                    "EXACT_NORMALIZED_NAME",
                    if matches.len() == 1 { "HIGH" } else { "MEDIUM" },
                    *part,
                ))
            }
        } else {
            let words = tokens(text(&p["normalizedName"]));
            let mut overlap = HashMap::new();
            for word in &words {
                for index in self.words.get(*word).into_iter().flatten() {
                    *overlap.entry(*index).or_insert(0usize) += 1;
                }
            }
            let stock = words.iter().any(|s| {
                matches!(
                    *s,
                    "rivet"
                        | "bolt"
                        | "screw"
                        | "nut"
                        | "washer"
                        | "bearing"
                        | "tube"
                        | "extrusion"
                        | "plate"
                        | "stock"
                        | "spacer"
                )
            });
            for (idx, count) in overlap {
                let (part, name) = &self.entries[idx];
                let score = count as f64 / words.len().max(tokens(name).len()) as f64;
                if stock
                    && score >= 0.45
                    && (part["isHardware"] == true
                        || matches!(
                            text(&part["type"]).to_ascii_lowercase().as_str(),
                            "hardware" | "stock"
                        ))
                {
                    ranked.push((score, "STOCK_OR_FASTENER_NAME", "MEDIUM", *part));
                } else if score >= 0.66 {
                    ranked.push((
                        score,
                        "FUZZY_NAME",
                        if score >= 0.82 { "MEDIUM" } else { "LOW" },
                        *part,
                    ));
                }
            }
        }
        ranked.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| text(&a.3["name"]).cmp(text(&b.3["name"])))
                .then_with(|| text(&a.3["id"]).cmp(text(&b.3["id"])))
        });
        ranked.into_iter().take(10).map(|(score,strategy,confidence,item)|json!({
            "id":item["id"],"partDefinitionId":item["id"],"name":item["name"],"partNumber":item["partNumber"],
            "label":format!("{} - {}",text(&item["partNumber"]),text(&item["name"])),"strategy":strategy,"confidence":confidence,
            "score":score,"reason":strategy.to_ascii_lowercase().replace('_'," ")
        })).collect()
    }
}

pub(super) fn proposals(d: &Collections, r: &Value) -> Vec<Value> {
    let nodes: HashMap<_, _> = array(&r["nodes"])
        .iter()
        .map(|v| (text(&v["id"]), &v["name"]))
        .collect();
    let mut counts = HashMap::new();
    for i in array(&r["instances"]) {
        let parent = nodes.get(text(&i["parentAssemblyNodeId"])).copied();
        counts
            .entry(text(&i["partDefinitionId"]))
            .or_insert((0u64, parent))
            .0 += i["quantity"].as_u64().unwrap_or(1);
    }
    let catalog = Catalog::new(d);
    array(&r["parts"]).iter().map(|p|{
        let candidates=catalog.candidates(p);
        let status=match candidates.as_slice(){
            []=>"NO_MATCH",
            [first,second,..] if first["score"]==second["score"]=>"AMBIGUOUS",
            [first,..] if first["confidence"]=="HIGH"=>"EXACT",
            _=>"SUGGESTED"
        };
        let (count,parent)=counts.get(text(&p["id"])).copied().unwrap_or_default();
        json!({"id":format!("part-match:{}",text(&p["id"])),"cadPartDefinitionId":p["id"],"hierarchyNodeId":p["id"],
        "cadPartDefinitionSourceId":p["sourceId"],"cadPartName":p["name"],"sourcePartName":p["name"],"cadPartNumber":p["partNumber"],
        "parentHierarchyName":parent,"instanceQuantity":count,"status":status,
        "recommendedPartDefinitionId":if matches!(status,"EXACT"|"SUGGESTED"){&candidates[0]["id"]}else{&Value::Null},"candidates":candidates})
    }).collect()
}
