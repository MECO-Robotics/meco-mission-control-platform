use super::*;

const TARGETS: [&str; 8] = [
    "SUBSYSTEM",
    "MECHANISM",
    "COMPONENT_ASSEMBLY",
    "PART_DEFINITION",
    "PART_INSTANCE",
    "IGNORE",
    "REFERENCE_GEOMETRY",
    "UNMAPPED",
];

pub(super) fn routes() -> Router<Arc<Store>> {
    let mut api = Router::new()
        .route("/api/cad/import-runs", get(read))
        .route("/api/cad/import-runs/{id}", get(read))
        .route("/api/cad/snapshots", get(read))
        .route("/api/cad/snapshots/{id}", get(read))
        .route("/api/cad/mapping-rules", post(rule))
        .route("/api/cad/mapping-rules/{id}", patch(rule));
    for path in [
        "tree",
        "diff",
        "mappings",
        "hierarchy-review",
        "part-match-proposals",
    ] {
        api = api.route(&format!("/api/cad/snapshots/{{id}}/{path}"), get(read))
    }
    for path in ["finalize", "mappings/apply", "hierarchy-review/apply"] {
        api = api.route(&format!("/api/cad/snapshots/{{id}}/{path}"), post(update))
    }
    api
}

pub(super) fn suggest(rules: &[Value], snapshot: &Value, kind: &str, source: &Value) -> Value {
    let rule = rules.iter().find(|r| {
        r["active"] == true
            && r["projectId"] == snapshot["projectId"]
            && r["sourceKind"] == kind
            && (r["seasonId"].is_null() || r["seasonId"] == snapshot["seasonId"])
            && match text(&r["matchStrategy"]) {
                "STABLE_SIGNATURE" => source["stableSignature"] == r["matchValue"],
                "INSTANCE_PATH" => source["instancePath"] == r["matchValue"],
                "NORMALIZED_NAME" => source["normalizedName"] == r["matchValue"],
                "NORMALIZED_NAME_WITH_PARENT" => {
                    let mut path = text(&source["instancePath"])
                        .rsplit('/')
                        .filter(|s| !s.is_empty());
                    let name = path.next().unwrap_or(text(&source["name"]));
                    let parent = path.next().unwrap_or("root");
                    r["matchValue"] == format!("{}|{}", normalized(name), normalized(parent))
                }
                _ => false,
            }
    });
    let target = match text(&source["inferredType"]) {
        "SUBSYSTEM_CANDIDATE" => "SUBSYSTEM",
        "MECHANISM_CANDIDATE" => "MECHANISM",
        "COMPONENT_ASSEMBLY_CANDIDATE" => "COMPONENT_ASSEMBLY",
        _ if kind == "PART_DEFINITION" => "PART_DEFINITION",
        _ => "UNMAPPED",
    };
    let mut m = json!({"id":id(),"snapshotId":snapshot["id"],"sourceKind":kind,"sourceId":source["id"],
      "mappingRuleId":null,"targetKind":target,"targetId":null,"confidence":"LOW","status":"NEEDS_REVIEW","reviewedBy":null,
      "reviewedAt":null,"createdAt":snapshot["createdAt"],"updatedAt":snapshot["createdAt"]});
    if let Some(rule) = rule {
        for k in ["targetKind", "targetId", "confidence"] {
            m[k] = rule[k].clone()
        }
        m["status"] = json!("PROPOSED");
        m["mappingRuleId"] = rule["id"].clone();
    }
    m
}

fn sources(record: &Value) -> impl Iterator<Item = &Value> {
    ["nodes", "parts", "instances"]
        .into_iter()
        .flat_map(move |k| array(&record[k]))
}

mod matching;
use matching::proposals;

fn valid_target(d: &Collections, m: &Value, project: &Value) -> bool {
    let kind = text(&m["targetKind"]);
    if !TARGETS.contains(&kind) {
        return false;
    }
    if m["targetId"].is_null() {
        return true;
    }
    let key = text(&m["targetId"]);
    match kind {
        "SUBSYSTEM" => find(&d["subsystems"], key).is_ok_and(|s| &s["projectId"] == project),
        "MECHANISM" | "COMPONENT_ASSEMBLY" => find(&d["mechanisms"], key)
            .and_then(|m| find(&d["subsystems"], text(&m["subsystemId"])))
            .is_ok_and(|s| &s["projectId"] == project),
        "PART_DEFINITION" => find(&d["partDefinitions"], key).is_ok(),
        "PART_INSTANCE" => find(&d["partInstances"], key).is_ok_and(|part| {
            let location = &part["location"];
            let sub = if location["kind"] == "installed" {
                &location["subsystemId"]
            } else {
                &part["intendedSubsystemId"]
            };
            project.is_null()
                || sub.is_null()
                || find(&d["subsystems"], text(sub)).is_ok_and(|s| s["projectId"] == *project)
        }),
        _ => false,
    }
}
fn unresolved(d: &Collections, r: &Value, parts: &[Value]) -> Vec<Value> {
    let mut issues = Vec::new();
    let mut seen = HashSet::new();
    let mut issue = |code: &str, kind: &str, id: &Value, message: &str| {
        if seen.insert((code.to_owned(), text(id).to_owned())) {
            issues.push(json!({"code":code,"severity":"BLOCKING","sourceKind":kind,"sourceId":id,"message":message}));
        }
    };
    let mut confirmed = HashMap::new();
    for m in array(&r["mappings"]) {
        if !valid_target(d, m, &r["item"]["projectId"]) {
            issue(
                "cad_mapping_target_missing",
                text(&m["sourceKind"]),
                &m["sourceId"],
                "The CAD target is missing or belongs to another project.",
            );
        }
        if m["status"] == "CONFIRMED" {
            confirmed.insert(text(&m["sourceId"]), m);
        }
    }
    let nodes: HashMap<_, _> = array(&r["nodes"])
        .iter()
        .map(|v| (text(&v["id"]), v))
        .collect();
    let has_ancestor = |v: &Value, kind: &str| {
        let mut parent = nodes.get(text(&v["parentAssemblyNodeId"]));
        while let Some(node) = parent {
            if confirmed
                .get(text(&node["id"]))
                .is_some_and(|m| m["targetKind"] == kind)
            {
                return true;
            }
            parent = nodes.get(text(&node["parentAssemblyNodeId"]));
        }
        false
    };
    for node in array(&r["nodes"]) {
        let mapping = confirmed
            .get(text(&node["id"]))
            .copied()
            .unwrap_or(&Value::Null);
        let kind = text(&mapping["targetKind"]);
        let depth = node["depth"].as_u64().unwrap_or_default();
        if depth == 1 && !matches!(kind, "SUBSYSTEM" | "REFERENCE_GEOMETRY" | "IGNORE") {
            issue(
                "cad_unresolved_subsystem_layer",
                "ASSEMBLY_NODE",
                &node["sourceId"],
                "Review the subsystem layer.",
            );
        } else if depth > 1
            && !matches!(
                kind,
                "SUBSYSTEM" | "MECHANISM" | "COMPONENT_ASSEMBLY" | "REFERENCE_GEOMETRY" | "IGNORE"
            )
        {
            issue(
                "cad_unresolved_mechanism_layer",
                "ASSEMBLY_NODE",
                &node["sourceId"],
                "Review the mechanism layer.",
            );
        }
        if kind == "COMPONENT_ASSEMBLY"
            && mapping["targetId"].is_null()
            && !has_ancestor(node, "MECHANISM")
        {
            issue(
                "cad_component_assembly_missing_parent",
                "ASSEMBLY_NODE",
                &node["sourceId"],
                "A component assembly needs a parent mechanism.",
            );
        }
    }
    for part in parts {
        let id = &part["cadPartDefinitionId"];
        if part["status"] != "EXACT"
            && !confirmed
                .get(text(id))
                .is_some_and(|m| matches!(text(&m["targetKind"]), "PART_DEFINITION" | "IGNORE"))
        {
            let code = if part["status"] == "AMBIGUOUS" {
                "cad_part_match_ambiguous"
            } else {
                "cad_part_match_missing"
            };
            issue(
                code,
                "PART_DEFINITION",
                id,
                "Review the part definition match.",
            );
        }
    }
    for instance in array(&r["instances"]) {
        if !has_ancestor(instance, "SUBSYSTEM") {
            issue(
                "cad_part_outside_mapped_hierarchy",
                "PART_INSTANCE",
                &instance["partDefinitionId"],
                "A part is outside a mapped subsystem.",
            );
        }
    }
    issues
}

struct Tree<'a> {
    children: HashMap<&'a str, Vec<&'a Value>>,
    instances: HashMap<&'a str, Vec<&'a Value>>,
    parts: HashMap<&'a str, &'a Value>,
    mappings: HashMap<&'a str, &'a Value>,
}
impl<'a> Tree<'a> {
    fn build(r: &'a Value) -> Self {
        fn groups(items: &[Value]) -> HashMap<&str, Vec<&Value>> {
            let mut result: HashMap<_, Vec<_>> = HashMap::new();
            for item in items {
                result
                    .entry(text(&item["parentAssemblyNodeId"]))
                    .or_default()
                    .push(item)
            }
            result
        }
        Self {
            children: groups(array(&r["nodes"])),
            instances: groups(array(&r["instances"])),
            parts: array(&r["parts"])
                .iter()
                .map(|p| (text(&p["id"]), p))
                .collect(),
            mappings: array(&r["mappings"])
                .iter()
                .map(|m| (text(&m["sourceId"]), m))
                .collect(),
        }
    }
    fn instances(&self, parent: &str, group: bool) -> Vec<Value> {
        let mut grouped: std::collections::BTreeMap<_, Vec<_>> = std::collections::BTreeMap::new();
        for i in self.instances.get(parent).into_iter().flatten() {
            grouped
                .entry(text(&i[if group { "partDefinitionId" } else { "id" }]))
                .or_default()
                .push(*i);
        }
        grouped
            .values()
            .map(|items| {
                let first = items[0];
                let definition = self.parts[text(&first["partDefinitionId"])];
                let mappings = items
                    .iter()
                    .map(|i| self.mappings[text(&i["id"])])
                    .collect::<Vec<_>>();
                let quantity = items
                    .iter()
                    .filter_map(|i| i["quantity"].as_u64())
                    .sum::<u64>();
                let mut value = first.clone();
                value["partDefinition"] = definition.clone();
                value["mapping"] = mappings[0].clone();
                if group && quantity > 1 {
                    let mixed = mappings.iter().any(|m| {
                        ["targetKind", "targetId", "status"]
                            .iter()
                            .any(|k| m[*k] != mappings[0][*k])
                    });
                    let ids: Vec<_> = items.iter().map(|i| &i["id"]).collect();
                    value["stableSignatures"] = json!(
                        items
                            .iter()
                            .map(|v| &v["stableSignature"])
                            .collect::<Vec<_>>()
                    );
                    value["hasMixedMetadata"] = json!(
                        items
                            .iter()
                            .any(|v| v["metadataJson"] != first["metadataJson"])
                    );
                    value["kind"] = json!("part_instance_group");
                    value["groupId"] = json!(format!("part-instance-group:{}", text(&first["id"])));
                    value["quantity"] = json!(quantity);
                    value["instanceIds"] = json!(ids);
                    value["sourceIds"] = json!(ids);
                    value["instances"] = json!(items);
                    value["instancePaths"] =
                        json!(items.iter().map(|i| &i["instancePath"]).collect::<Vec<_>>());
                    value["representativeInstanceId"] = first["id"].clone();
                    value["displayName"] = definition["name"].clone();
                    value["hasMixedMappings"] = json!(mixed);
                    value["mappings"] = json!(mappings);
                    if mixed {
                        value["mapping"] = Value::Null
                    }
                }
                value
            })
            .collect()
    }

    fn visit(
        &self,
        parent: &str,
        group: bool,
        review: Option<&HashMap<&str, &Value>>,
    ) -> Vec<Value> {
        self.children.get(parent).into_iter().flatten().map(|node|{
            let key=text(&node["id"]);
            let mut record=(*node).clone();
            let m=self.mappings[key];
            record["mapping"]=m.clone();
            record["children"]=json!(self.visit(key,group,review));
            let items=self.instances(key,group);
            if let Some(proposals)=review{
                let mut total=0u64;
                let mut resolved=0;
                let mut new_parts=0;
                let mut ambiguous=0;
                let mut unresolved=0;
                let groups=items.into_iter().map(|i|{
                    let key=text(&i["partDefinitionId"]);
                    let part=self.mappings[key];
                    let proposal=proposals[key];
                    total+=i["quantity"].as_u64().unwrap_or(1);
                    let status=i["mapping"]["status"].as_str().unwrap_or("NEEDS_REVIEW");
                    let target=if part["status"]=="CONFIRMED" && part["targetKind"]=="PART_DEFINITION" && !part["targetId"].is_null(){&part["targetId"]}
                        else if proposal["status"]=="EXACT"{&proposal["recommendedPartDefinitionId"]}else{&Value::Null};
                    if !target.is_null(){resolved+=1;}else if status!="CONFIRMED"{unresolved+=1;}
                    match text(&proposal["status"]){
                        "SUGGESTED"|"AMBIGUOUS"=>ambiguous+=1,"NO_MATCH"=>new_parts+=1,_=>()
                    }
                    json!({"name":i["partDefinition"]["name"],"quantity":i["quantity"],"cadPartDefinitionId":key,
                        "cadPartDefinitionSourceId":i["partDefinition"]["sourceId"],"instanceIds":i.get("instanceIds").cloned().unwrap_or_else(||json!([i["id"]])),
                        "status":status,"resolvedPartDefinitionId":target,"matchStatus":proposal["status"]})
                }).collect::<Vec<_>>();
                record["partSummary"]=json!({"groups":groups,"totalQuantity":total,"rawInstanceCount":total,"groupedPartCount":groups.len(),"matchedExistingDefinitionCount":resolved,"proposedNewDefinitionCount":new_parts,"ambiguousMatchCount":ambiguous,"unresolvedCount":unresolved});
                record["proposedClassification"]=if node["depth"]==0{json!("ROOT")}else{m["targetKind"].clone()};
                record["status"]=m["status"].clone();record["confidence"]=m["confidence"].clone();
                for (field,kind) in [("resolvedSubsystemId","SUBSYSTEM"),("resolvedMechanismId","MECHANISM"),("resolvedComponentAssemblyId","COMPONENT_ASSEMBLY"),("resolvedPartDefinitionId","PART_DEFINITION")]{
                    record[field]=if m["targetKind"]==kind{m["targetId"].clone()}else{Value::Null};
                }
            }else{record["partInstances"]=json!(items)}
            record
        }).collect()
    }
}

mod diff;
use diff::diff;

async fn read(
    State(store): State<Arc<Store>>,
    uri: Uri,
    key: Option<Path<String>>,
    Query(q): Query<Params>,
) -> Result<Json<Value>> {
    let ws = store.read()?;
    blocking(move||{
        let d=&ws.data;
        let runs=uri.path().starts_with("/api/cad/import-runs");
        let Some(Path(key))=key else{
            let items=d[if runs{"cadRuns"}else{"cadSnapshots"}].iter().map(|v|if runs{v}else{&v["item"]}).filter(|v|
            ["projectId","seasonId","source","status"].iter().all(|k|q.get(*k).is_none_or(|s|v[*k]==*s))).collect::<Vec<_>>();
            return Ok(Json(json!({"items":items})))
        };
        if runs{
            let run=find(&d["cadRuns"],&key)?;
            let snapshot=d["cadSnapshots"].iter().find(|r|r["item"]["importRunId"]==key);
            return Ok(Json(json!({"item":run,"snapshot":snapshot.map(|r|&r["item"]),"warnings":snapshot.map(|r|array(&r["warnings"])).unwrap_or_default()})))
        }
        let r=find(&d["cadSnapshots"],&key)?;
        let group=q.get("groupInstances").is_none_or(|s|s!="false");
        let path=uri.path().rsplit('/').next().unwrap_or("");
        Ok(Json(match path{
            "tree"=>json!({"snapshotId":key,"rootNodes":Tree::build(r).visit("",group,None)}),
            "hierarchy-review"=>{
                let parts=proposals(d,r);
                let index=parts.iter().map(|p|(text(&p["cadPartDefinitionId"]),p)).collect::<HashMap<_,_>>();
                let roots=Tree::build(r).visit("",true,Some(&index));
                json!({"snapshotId":key,"root":roots.first(),"roots":roots,"partMatchProposals":parts,"unresolved":unresolved(d,r,&parts),"warnings":r["warnings"]})
            }
            "part-match-proposals"=>json!({"snapshotId":key,"items":proposals(d,r)}),
            "diff"=>diff(d,r),
            "mappings"=>{
                let by_id:HashMap<_,_>=sources(r).map(|s|(text(&s["id"]),s)).collect();
                let mut groups=Vec::new();
                let mut skip=HashSet::new();
                if group {
                    let tree=Tree::build(r);
                    for node in array(&r["nodes"]){
                        for row in tree.instances(text(&node["id"]),true){
                            if row["kind"]!="part_instance_group"{continue}
                            for key in array(&row["instanceIds"]){skip.insert(text(key).to_owned());}
                            let mut item=row["mappings"][0].clone();
                            item["id"]=row["groupId"].clone();
                            item["sourceName"]=row["displayName"].clone();
                            item["parentAssemblyName"]=node["name"].clone();
                            for k in ["kind","sourceIds","instanceIds","quantity","instancePaths","representativeInstanceId","hasMixedMappings","hasMixedMetadata","stableSignatures","mappings"]{item[k]=row[k].clone();}
                            if row["hasMixedMappings"]==true{
                                item["warning"]=json!("Repeated instances have mixed mappings. Review before finalizing.");
                                item["warningCode"]=json!("cad_instance_group_mixed_mappings");
                                item["targetKind"]=json!("UNMAPPED");
                                item["status"]=json!("NEEDS_REVIEW");
                                item["confidence"]=json!("LOW");
                                item["mappingRuleId"]=Value::Null;
                                item["targetId"]=Value::Null;
                            }
                            item["rule"]=json!(find(&d["cadRules"],text(&item["mappingRuleId"])).ok());
                            item["source"]=row;
                            groups.push(item);
                        }
                    }
                }
                let mut items=array(&r["mappings"]).iter().filter(|m|!skip.contains(text(&m["sourceId"]))).map(|m|{
                    let source=by_id[text(&m["sourceId"])];
                    let mut item=m.clone();
                    item["source"]=source.clone();
                    item["sourceName"]=if source["name"].is_null(){source["instancePath"].clone()}else{source["name"].clone()};
                    item["parentAssemblyName"]=json!(by_id.get(text(&source["parentAssemblyNodeId"])).map(|p|&p["name"]));
                    item["rule"]=json!(find(&d["cadRules"],text(&m["mappingRuleId"])).ok());
                    item
                }).collect::<Vec<_>>();
                items.extend(groups);
                json!({"items":items})
            }
            _=>json!({"item":r["item"],"summary":r["summary"]}),
        }))
    }).await
}

async fn rule(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    key: Option<Path<String>>,
    Json(mut body): Json<Value>,
) -> Result<(StatusCode, Json<Value>)> {
    mentor(&user)?;
    let status = if key.is_some() {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let result = blocking(move || {
        store.mutate(|d| {
            if let Some(Path(key)) = key {
                let row = rows(d, "cadRules")
                    .iter_mut()
                    .find(|r| r["id"] == key)
                    .ok_or(ApiError::Missing)?;
                for k in ["active", "supersededByRuleId", "notes"] {
                    if let Some(v) = body.get(k) {
                        row[k] = v.clone()
                    }
                }
                return Ok(row.clone());
            }
            let snapshot = find(
                &d["cadSnapshots"],
                required(&body, "createdFromSnapshotId")?,
            )?;
            required(&body, "matchValue")?;
            if !matches!(
                text(&body["matchStrategy"]),
                "STABLE_SIGNATURE"
                    | "INSTANCE_PATH"
                    | "NORMALIZED_NAME"
                    | "NORMALIZED_NAME_WITH_PARENT"
                    | "MANUAL_ONLY"
            ) || !matches!(
                text(&body["sourceKind"]),
                "ASSEMBLY_NODE" | "PART_DEFINITION" | "PART_INSTANCE"
            ) || required(&body, "projectId")? != snapshot["item"]["projectId"]
                || !valid_target(d, &body, &body["projectId"])
            {
                return Err(ApiError::bad("Invalid CAD rule."));
            }
            body["id"] = json!(id());
            body["createdBy"] = json!(user.email);
            body["createdAt"] = json!(now());
            body["active"] = json!(true);
            rows(d, "cadRules").insert(0, body.clone());
            Ok(body)
        })
    })
    .await?;
    Ok((status, Json(json!({"item":result}))))
}

async fn update(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    Path(key): Path<String>,
    uri: Uri,
    Json(body): Json<Value>,
) -> Result<Json<Value>> {
    mentor(&user)?;
    blocking(move||store.mutate(|d|{
        let index=d["cadSnapshots"].iter().position(|r|r["id"]==key).ok_or(ApiError::Missing)?;
        let mut record=std::mem::take(&mut rows(d,"cadSnapshots")[index]);
        if record["item"]["status"]=="finalized"{return Err(ApiError::Conflict("Snapshot is already finalized."))}
        let finalize=uri.path().ends_with("/finalize");
        let timestamp=now();
        let mut updated=Vec::new();
        let mut rules=Vec::new();
        if !finalize{
            let sources:HashMap<String,Value>=sources(&record).map(|s|(text(&s["id"]).to_owned(),s.clone())).collect();
            let has_project=!record["item"]["projectId"].is_null();
            let list=record["mappings"].as_array_mut().ok_or(ApiError::Internal)?;
            let mut positions=HashMap::new();
            for (i,m) in list.iter().enumerate(){
                for k in ["id","sourceId"]{positions.insert(text(&m[k]).to_owned(),i);}
                positions.insert(text(&sources[text(&m["sourceId"])]["sourceId"]).to_owned(),i);
            }
            for field in ["updates","decisions","assemblyDecisions","partMatchConfirmations"]{
                for decision in array(&body[field]){
                    let mut refs=array(&decision["sourceIds"]).iter().collect::<Vec<_>>();
                    if refs.is_empty(){refs.push(["mappingId","nodeId","sourceId","cadPartDefinitionSourceId"].iter().find_map(|k|decision.get(*k)).ok_or(ApiError::bad("Missing CAD source."))?)}
                    for reference in refs{
                        let pos=positions.get(text(reference)).ok_or(ApiError::Missing)?;
                        let m=&mut list[*pos];
                        let confirmation=field=="partMatchConfirmations";
                        if (confirmation && m["sourceKind"]!="PART_DEFINITION") || (field=="assemblyDecisions"&&m["sourceKind"]!="ASSEMBLY_NODE")
                            || decision.get("sourceKind").is_some_and(|expected|*expected!=m["sourceKind"]){
                            return Err(ApiError::bad("CAD decision and source kind disagree."));
                        }
                        m["targetKind"]=if confirmation{json!("PART_DEFINITION")}else{decision["targetKind"].clone()};
                        m["targetId"]=if m["targetKind"]=="COMPONENT_ASSEMBLY"&&!decision["parentMechanismId"].is_null(){
                            decision["parentMechanismId"].clone()
                        }else{decision[if confirmation{"targetPartDefinitionId"}else{"targetId"}].clone()};
                        m["status"]=decision.get("status").cloned().unwrap_or_else(||json!("CONFIRMED"));
                        m["confidence"]=decision.get("confidence").cloned().unwrap_or_else(||json!("MANUAL"));
                        if !matches!(text(&m["status"]),"CONFIRMED"|"PROPOSED"|"REJECTED"|"NEEDS_REVIEW")||!matches!(text(&m["confidence"]),"HIGH"|"MEDIUM"|"LOW"|"MANUAL"){return Err(ApiError::bad("Invalid mapping review."))}
                        m["reviewedBy"]=json!(user.email);m["reviewedAt"]=json!(timestamp);m["updatedAt"]=json!(timestamp);
                        if decision["applyToFuture"]==true&&has_project{
                            let source=&sources[text(&m["sourceId"])];
                            let rule=json!({"id":id(),"createdAt":timestamp,"createdBy":user.email,"createdFromSnapshotId":key,"sourceKind":m["sourceKind"],
                                "matchStrategy":"STABLE_SIGNATURE","matchValue":source["stableSignature"],"active":true,
                                "targetKind":m["targetKind"],"targetId":m["targetId"],"confidence":m["confidence"]});
                            m["mappingRuleId"]=rule["id"].clone();rules.push(rule);
                        }
                        updated.push(m.clone());
                    }
                }
            }
            if updated.is_empty(){return Err(ApiError::bad("No mapping updates."))}
            for rule in &mut rules{
                rule["projectId"]=record["item"]["projectId"].clone();rule["seasonId"]=record["item"]["seasonId"].clone();
                rows(d,"cadRules").insert(0,rule.clone());
            }
        }
        let issues=unresolved(d,&record,&proposals(d,&record));
        if issues.iter().any(|i|i["code"]=="cad_mapping_target_missing")||finalize&&!issues.is_empty()&&body["allowUnresolved"]!=true{return Err(ApiError::Conflict("CAD mapping issues need review."))}
        let snapshot=&mut record["item"];
        let state=if finalize{"finalized"}else if issues.is_empty(){"mapped"}else{"mapping_review"};
        snapshot["status"]=json!(state);
        if finalize{snapshot["finalizedBy"]=json!(user.email);snapshot["finalizedAt"]=json!(timestamp);audit(d,&user,"update","cad_snapshot",snapshot)}
        let run=rows(d,"cadRuns").iter_mut().find(|r|r["id"]==snapshot["importRunId"]).ok_or(ApiError::Missing)?;
        run["status"]=json!(state.to_ascii_uppercase());run["updatedAt"]=json!(timestamp);
        let output=if finalize{json!({"item":snapshot,"importRun":run,"warnings":issues})}else{json!({"updated":updated,"mappingRules":rules,"lifecycle":{"snapshot":snapshot,"importRun":run}})};
        rows(d,"cadSnapshots")[index]=record;
        Ok(output)
    })).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_targets_follow_installed_or_intended_subsystem_project() {
        let mut data = Collections::from([
            ("subsystems".to_owned(), Arc::default()),
            ("partInstances".to_owned(), Arc::default()),
        ]);
        rows(&mut data, "subsystems").extend([
            json!({"id":"a","projectId":"p1"}),
            json!({"id":"b","projectId":"p2"}),
        ]);
        let part = json!({"id":"part","intendedSubsystemId":"a","location":{"kind":"installed","subsystemId":"b"}});
        rows(&mut data, "partInstances").push(part);
        let mapping = json!({"targetKind":"PART_INSTANCE","targetId":"part"});
        assert!(!valid_target(&data, &mapping, &json!("p1")));
        assert!(valid_target(&data, &mapping, &json!("p2")));
        rows(&mut data, "partInstances")[0]["location"] = json!({"kind":"inventory"});
        assert!(valid_target(&data, &mapping, &json!("p1")));
        assert!(!valid_target(&data, &mapping, &json!("p2")));
    }

    #[test]
    fn confirmed_component_needs_a_mechanism_and_depth_one_requires_a_subsystem() {
        let mut record = json!({
            "nodes":[{"id":"sub","sourceId":"1","depth":1},{"id":"component","sourceId":"2","parentAssemblyNodeId":"sub","depth":2}],
            "mappings":[{"sourceId":"sub","targetKind":"SUBSYSTEM","status":"CONFIRMED"},{"sourceId":"component","targetKind":"COMPONENT_ASSEMBLY","status":"CONFIRMED"}]
        });
        let d = Collections::new();
        assert_eq!(
            unresolved(&d, &record, &[])[0]["code"],
            "cad_component_assembly_missing_parent"
        );
        record["mappings"][0]["targetKind"] = json!("MECHANISM");
        let issues = unresolved(&d, &record, &[]);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0]["code"], "cad_unresolved_subsystem_layer");
    }
}
