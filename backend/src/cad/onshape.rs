use super::*;
use url::Url;
mod oauth;

pub(super) fn routes() -> Router<Arc<Store>> {
    let mut api = Router::new()
        .route("/api/onshape/document-refs", get(read).post(link))
        .route("/api/onshape/import-runs", get(read).post(import))
        .route("/api/onshape/oauth/authorization-url", post(oauth::start))
        .route("/api/onshape/oauth/callback", get(oauth::callback))
        .route("/api/onshape/oauth/refresh", post(oauth::refresh));
    for path in [
        "overview",
        "budget",
        "oauth/health",
        "import-estimate",
        "sync-jobs",
        "sync-jobs/{id}",
        "sync-jobs/{id}/issues",
        "warnings",
        "import-runs/{id}",
        "snapshots",
        "parts",
        "cad-tree",
    ] {
        api = api.route(&format!("/api/onshape/{path}"), get(read));
    }
    api
}

fn parse(raw: &str) -> Result<Value> {
    let bad = || ApiError::bad("Invalid Onshape document URL.");
    let url = Url::parse(raw).map_err(|_| bad())?;
    if url.scheme() != "https"
        || !url
            .host_str()
            .is_some_and(|s| s == "onshape.com" || s.ends_with(".onshape.com"))
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(bad());
    }
    let parts = url.path_segments().ok_or_else(bad)?.collect::<Vec<_>>();
    let after = |s: &str| {
        parts
            .windows(2)
            .find(|v| v[0] == s)
            .map(|v| v[1])
            .filter(|id| {
                !id.is_empty()
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
            })
    };
    let document = after("documents").ok_or_else(bad)?;
    let mode = [("w", "workspace"), ("m", "microversion"), ("v", "version")]
        .into_iter()
        .find(|(k, _)| after(k).is_some())
        .ok_or_else(bad)?;
    let element = after("e");
    let errors = if element.is_none() {
        vec!["Element ID missing. Assembly sync requires an element."]
    } else {
        Vec::new()
    };
    let mut result = json!({"ok":true,"originalUrl":raw,"documentId":document,"elementId":element,"referenceType":mode.1,"errors":errors});
    result[format!("{}Id", mode.1)] = json!(after(mode.0));
    Ok(result)
}

async fn link(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    Json(input): Json<Value>,
) -> Result<(StatusCode, Json<Value>)> {
    mentor(&user)?;
    let parsed = parse(required(&input, "url")?)?;
    let mut item = parsed.clone();
    let time = now();
    let label = input["label"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| parsed["elementId"].as_str())
        .unwrap_or(text(&parsed["documentId"]));
    item["id"] = json!(id());
    item["label"] = json!(label);
    item["createdAt"] = json!(time);
    item["updatedAt"] = json!(time);
    item["parsedUrlJson"] = parsed.clone();
    item["createdBy"] = json!(user.member_id.as_ref().unwrap_or(&user.account_id));
    let result = blocking(move || {
        store.mutate(|d| {
            for (key, table) in [
                ("projectId", "projects"),
                ("seasonId", "seasons"),
                ("subsystemId", "subsystems"),
                ("mechanismId", "mechanisms"),
            ] {
                if !input[key].is_null() {
                    find(&d[table], text(&input[key]))?;
                }
                item[key] = input[key].clone();
            }
            rows(d, "onshapeDocuments").insert(0, item.clone());
            Ok(json!({"item":item,"parse":parsed,"warnings":parsed["errors"]}))
        })
    })
    .await?;
    Ok((StatusCode::CREATED, Json(result)))
}

fn expected(level: &str) -> Result<u32> {
    match level {
        "link_only" => Ok(0),
        "shallow" => Ok(1),
        "bom" => Ok(2),
        "deep_release" => Ok(2),
        _ => Err(ApiError::bad("Invalid Onshape sync level.")),
    }
}

fn cached<'a>(d: &'a Collections, reference: &Value, level: &str) -> Option<&'a Value> {
    if matches!(level, "link_only" | "deep_release") {
        return None;
    }
    d["onshapeSnapshots"].iter().find(|s| {
        s["item"]["onshapeDocumentRefId"] == reference["id"]
            && (level == "shallow" || s["bom"] == true)
            && (reference["referenceType"] != "workspace"
                || s["expires"].as_i64().unwrap_or_default() > Utc::now().timestamp())
    })
}

fn estimate(d: &Collections, reference: &Value, level: &str) -> Result<Value> {
    let calls = expected(level)?;
    let mut warnings = Vec::new();
    let immutable = reference["referenceType"] != "workspace";
    if !immutable && calls > 0 {
        warnings.push("workspace_reference_not_immutable")
    }
    if reference["elementId"].is_null() {
        warnings.push("missing_element_id")
    }
    let cache = if calls == 0 {
        "not_required"
    } else if cached(d, reference, level).is_some() {
        "hit"
    } else {
        "miss"
    };
    Ok(
        json!({"documentRefId":reference["id"],"syncLevel":level,"callsEstimated":calls,"allowCached":level!="deep_release","requireFresh":level=="deep_release","immutableReference":immutable,
        "referenceType":reference["referenceType"],"cacheStatus":cache,"perSyncSoftBudget":25,"budgetAllowsSync":true,"warnings":warnings}),
    )
}

fn budget(d: &Collections) -> Value {
    let mut value=d["onshapeBudget"].first().cloned().unwrap_or_else(||json!({"id":"onshape","organizationId":null,"planType":"unknown","annualCallBudget":null,"monthlyCallBudget":null,"dailySoftBudget":100,"perSyncSoftBudget":25,
        "callsUsedToday":0,"callsUsedThisMonth":0,"callsUsedThisYear":0,"warningThresholdPercent":70,"hardStopThresholdPercent":90,"lastRateLimitRemaining":null,"lastResetAt":null,"createdAt":now(),"updatedAt":now()}));
    let date = now();
    for (field, prefix) in [
        ("callsUsedToday", 10),
        ("callsUsedThisMonth", 7),
        ("callsUsedThisYear", 4),
    ] {
        if !text(&value["updatedAt"]).starts_with(&date[..prefix]) {
            value[field] = json!(0);
        }
    }
    value
}

async fn read(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    uri: Uri,
    key: Option<Path<String>>,
    Query(q): Query<Params>,
) -> Result<Json<Value>> {
    let ws = store.read()?;
    blocking(move||{
        let d=&ws.data;
        let path=uri.path().trim_start_matches("/api/onshape/");
        let docs=&d["onshapeDocuments"];
        let runs=&d["onshapeRuns"];
        let snapshots=&d["onshapeSnapshots"];
        let applies=|r:&Value|q.get("documentRefId").is_none_or(|s|r["onshapeDocumentRefId"]==*s);
        let latest=snapshots.iter().find(|s|applies(&s["item"])&&q.get("snapshotId").is_none_or(|v|s["id"]==*v));
        let part=|k:&str|latest.map(|s|array(&s[k])).unwrap_or_default();
        let field=|k:&str|runs.iter().map(|r|&r[k]).filter(|r|applies(r)&&q.get("status").is_none_or(|v|r["status"]==*v)).collect::<Vec<_>>();
        let listed=snapshots.iter().map(|s|&s["item"]).filter(|s|applies(s)).collect::<Vec<_>>();
        let warnings=||runs.iter().filter(|r|q.get("importRunId").is_none_or(|id|r["id"]==*id)&&q.get("syncJobId").is_none_or(|id|r["job"]["id"]==*id)).flat_map(|r|array(&r["warnings"])).filter(|r|q.get("severity").is_none_or(|v|r["severity"]==*v)&&q.get("snapshotId").is_none_or(|v|r["snapshotId"]==*v)).collect::<Vec<_>>();
        let result=match path{
            "overview"=>{
                let health=oauth::health(d,&user);
                json!({"connection":{"authMode":"oauth","baseUrl":oauth::base(),"configured":health["connected"]==true||health["clientConfigured"]==true,"credentialReference":setting("ONSHAPE_CREDENTIAL_REFERENCE"),"oauth":health,"lastError":null},
                "documentRefs":docs.as_ref(),"importRuns":field("item"),"syncJobs":field("job"),"snapshots":listed,"latestSnapshot":listed.first(),
                "assemblyNodes":part("nodes"),"partDefinitions":part("parts"),"partInstances":part("instances"),"warnings":warnings(),"budget":budget(d)})
            }
            "budget"=>json!({"item":budget(d)}),
            "oauth/health"=>json!({"item":oauth::health(d,&user)}),
            "document-refs"=>json!({"items":docs.as_ref()}),
            "import-estimate"=>{
                let document=find(docs,q.get("documentRefId").ok_or(ApiError::bad("Missing document reference."))?)?;
                json!({"item":estimate(d,document,q.get("syncLevel").map(String::as_str).unwrap_or(""))?})
            }
            "import-runs"=>json!({"items":field("item")}),
            "sync-jobs"=>json!({"items":field("job")}),
            "snapshots"=>json!({"items":listed}),
            "cad-tree"=>json!({"snapshotId":latest.map(|s|&s["id"]),"items":part("nodes")}),
            "parts"=>json!({"snapshotId":latest.map(|s|&s["id"]),"partDefinitions":part("parts"),"partInstances":part("instances")}),
            "warnings"=>json!({"items":warnings()}),
            _=>{
                let Path(key)=key.ok_or(ApiError::Missing)?;
                let is_job=path.starts_with("sync-jobs/");
                let field=if is_job{"job"}else{"item"};
                let run=runs.iter().find(|r|r[field]["id"]==key).ok_or(ApiError::Missing)?;
                let related=listed.iter().filter(|s|s["id"]==run["item"]["rawSummaryJson"]["snapshotId"]).collect::<Vec<_>>();
                if path.ends_with("/issues"){
                    json!({"items":array(&run["warnings"]).iter().filter(|w|q.get("severity").is_none_or(|s|w["severity"]==*s)).collect::<Vec<_>>()})
                }else{
                    json!({"item":run[field],"importRun":run["item"],"issues":run["warnings"],"warnings":run["warnings"],"requestLogs":run["logs"],"snapshots":related})
                }
            }
        };
        Ok(Json(result))
    }).await
}

#[derive(Default)]
struct Graph {
    nodes: Vec<Value>,
    parts: Vec<Value>,
    instances: Vec<Value>,
    definitions: HashMap<String, String>,
}
fn property_value<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    fn scalar(v: &Value) -> &Value {
        if v.is_object() {
            for key in ["value", "displayValue", "computedValue", "name"] {
                if !v[key].is_null() {
                    return &v[key];
                }
            }
        }
        v
    }
    for bag in [
        v,
        &v["properties"],
        &v["values"],
        &v["cells"],
        &v["otherProperties"],
        &v["itemSource"],
        &v["partSource"],
        &v["source"],
    ] {
        for key in keys {
            if let Some(value) = bag
                .get(*key)
                .map(scalar)
                .filter(|v| !v.is_null() && *v != "")
            {
                return value;
            }
        }
        for cell in array(bag) {
            let label = ["columnId", "propertyId", "key", "name", "label", "header"]
                .into_iter()
                .find_map(|k| cell[k].as_str())
                .unwrap_or_default();
            if keys.iter().any(|k| k.eq_ignore_ascii_case(label)) {
                return scalar(scalar(cell));
            }
        }
    }
    &Value::Null
}

fn property<'a>(v: &'a Value, keys: &[&str]) -> &'a str {
    text(property_value(v, keys))
}

// Flat native assemblies reference their parent by instance ID and may arrive out of order.
fn normalize_root(mut root: Value) -> Result<Value> {
    if !array(&root["instances"])
        .iter()
        .any(|v| v["parentId"].is_string())
    {
        return Ok(root);
    }
    let items = root["instances"].take();
    let mut children: HashMap<&str, Vec<&Value>> = HashMap::new();
    let mut ids = HashSet::new();
    let input = array(&items);
    if input.len() > 12000 {
        return Err(ApiError::bad("Onshape row limit exceeded."));
    }
    for item in input {
        if let Some(id) = item["id"].as_str()
            && !ids.insert(id)
        {
            return Err(ApiError::bad("Duplicate Onshape instance."));
        }
    }
    for item in input {
        let parent = text(&item["parentId"]);
        children
            .entry(if ids.contains(parent) { parent } else { "" })
            .or_default()
            .push(item);
    }
    fn nest(
        parent: &str,
        groups: &mut HashMap<&str, Vec<&Value>>,
        depth: usize,
    ) -> Result<Vec<Value>> {
        if depth > 40 {
            return Err(ApiError::bad("Onshape assembly too deep."));
        }
        let mut nodes = Vec::new();
        for item in groups.remove(parent).unwrap_or_default() {
            let mut node = item.clone();
            let key = text(&node["id"]);
            if !key.is_empty() && groups.contains_key(key) {
                node["children"] = Value::Array(nest(key, groups, depth + 1)?);
            }
            nodes.push(node);
        }
        Ok(nodes)
    }
    root["instances"] = Value::Array(nest("", &mut children, 0)?);
    if !children.is_empty() {
        return Err(ApiError::bad("Cyclic Onshape parent chain."));
    }
    Ok(root)
}

impl Graph {
    fn add(
        &mut self,
        ref_id: &Value,
        node: &Value,
        parent: Option<&str>,
        path: &str,
        depth: usize,
    ) -> Result<()> {
        if depth > 40 || self.nodes.len() + self.instances.len() > 12000 || path.len() > 2048 {
            return Err(ApiError::bad("Onshape graph exceeded limits."));
        }
        let uid = id();
        let name = property(
            node,
            &[
                "name",
                "Name",
                "partName",
                "Part Name",
                "partId",
                "elementId",
            ],
        );
        let name = if name.is_empty() {
            "Onshape assembly"
        } else {
            name
        };
        let path = format!("{path}/{name}");
        let scope = |key: &str| {
            property_value(node, &[key])
                .as_str()
                .unwrap_or(text(&ref_id[key]))
        };
        let document = scope("documentId");
        let element = scope("elementId");
        let version = scope("versionId");
        let micro = property_value(node, &["microversionId", "documentMicroversion", "mvid"])
            .as_str()
            .unwrap_or(text(&ref_id["microversionId"]));
        let occurrence = property(node, &["occurrenceId", "instanceId", "itemId", "id"]);
        let source = if occurrence.is_empty() {
            format!("{path}:{}", self.nodes.len() + self.instances.len())
        } else {
            occurrence.to_owned()
        };
        let mut row = json!({"id":uid,"sourceId":source,"documentId":document,"elementId":element,"instancePath":path,
            "assemblyInstanceId":source,"parentAssemblyNodeId":parent,"name":name,"normalizedName":name.to_lowercase(),"createdAt":now(),"metadataJson":{}});
        let children = ["children", "instances", "items", "rows"]
            .iter()
            .find_map(|key| node[*key].as_array());
        if depth == 0
            || children.is_some_and(|c| !c.is_empty())
            || property(node, &["type", "partType"]).eq_ignore_ascii_case("assembly")
        {
            row["inferredType"] = json!(if depth == 0 {
                "master_assembly"
            } else {
                "subassembly"
            });
            self.nodes.push(row);
            for child in children.into_iter().flatten() {
                self.add(ref_id, child, Some(&uid), &path, depth + 1)?
            }
        } else {
            let part_id = property(node, &["partId", "partNumber", "Part Number", "id"]);
            let identity = format!(
                "part:{document}:{element}:{version}:{micro}:{}:{}",
                if part_id.is_empty() { name } else { part_id },
                property(node, &["configuration"])
            );
            let definition=self.definitions.entry(identity.clone()).or_insert_with(||{
                let key=id();
                self.parts.push(json!({"id":key,"sourceId":identity,"documentId":document,"elementId":element,"versionId":version,"microversionId":micro,
                    "name":name,"normalizedName":name.to_lowercase(),"partNumber":property(node,&["partNumber","Part Number"]),"material":property(node,&["material","Material"]),
                    "partId":part_id,"configuration":node["configuration"],"customPropertiesJson":node["properties"],"createdAt":now()}));
                key
            });
            row["cadPartDefinitionId"] = json!(definition);
            row["partId"] = json!(part_id);
            let quantity = property_value(node, &["quantity", "Quantity", "qty", "Qty", "QTY"]);
            row["quantity"] = json!(
                quantity
                    .as_u64()
                    .or_else(|| text(quantity).parse().ok())
                    .unwrap_or(1)
                    .max(1)
            );
            row["suppressed"] = node["suppressed"].clone();
            row["configuration"] = node["configuration"].clone();
            row["transformJson"] = node["transform"].clone();
            self.instances.push(row);
        }
        Ok(())
    }
}

async fn import(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    Json(input): Json<Value>,
) -> Result<(StatusCode, Json<Value>)> {
    mentor(&user)?;
    require_external(&store)?;
    let ws = store.read()?;
    let reference = find(
        &ws.data["onshapeDocuments"],
        required(&input, "documentRefId")?,
    )?
    .clone();
    let level = required(&input, "syncLevel")?.to_owned();
    let estimate = estimate(&ws.data, &reference, &level)?;
    let prior = cached(&ws.data, &reference, &level).map(|s| s["id"].clone());
    let hit = prior.is_some();
    let run = id();
    let started = now();
    let mut logs = vec![];
    let mut graph = Graph::default();
    let mut failure = None;
    let mut label = reference["label"].clone();
    if level != "link_only" {
        let document = required(&reference, "documentId")?;
        let mut endpoints = vec![format!("/api/v10/documents/{document}")];
        if level != "shallow" {
            let element = required(&reference, "elementId")?;
            let (mode, key) = match text(&reference["referenceType"]) {
                "version" => ("v", "versionId"),
                "workspace" => ("w", "workspaceId"),
                _ => ("m", "microversionId"),
            };
            endpoints.push(format!(
                "/api/v10/assemblies/d/{document}/{mode}/{}/e/{element}/bom",
                text(&reference[key])
            ));
        }
        for endpoint in endpoints {
            let before = now();
            let result = if hit {
                Ok(Value::Null)
            } else {
                oauth::fetch(store.clone(), &endpoint).await
            };
            logs.push(json!({"id":id(),"importRunId":run,"endpoint":endpoint,"method":"GET","usedCache":hit,"requestStartedAt":before,"requestCompletedAt":now(),
                "statusCode":if result.is_ok(){200}else{502},"responseHeadersJson":{}}));
            let Ok(data) = result else {
                failure = Some("Onshape sync failed. Check the connection and document access.");
                break;
            };
            if hit {
                continue;
            }
            if endpoint.ends_with("/bom") {
                let root = data
                    .get("rootAssembly")
                    .or_else(|| data.get("bomTable"))
                    .unwrap_or(&data);
                if !["children", "instances", "items", "rows"]
                    .iter()
                    .any(|k| root[*k].is_array())
                {
                    failure = Some("Onshape returned an unsupported assembly structure.");
                    break;
                }
                if normalize_root(root.clone())
                    .and_then(|root| graph.add(&reference, &root, None, "", 0))
                    .is_err()
                {
                    failure = Some("Onshape returned an invalid assembly graph.");
                    break;
                }
            } else if let Some(name) = data["name"]
                .as_str()
                .or_else(|| data["document"]["name"].as_str())
            {
                label = json!(name)
            }
        }
    }
    let code = if failure.is_some() {
        StatusCode::BAD_GATEWAY
    } else {
        StatusCode::CREATED
    };
    let result=blocking(move||store.mutate(|d|{
        let finished=now();
        let calls=if hit{0}else{logs.len()};
        let mut usage=budget(d);
        for key in ["callsUsedToday","callsUsedThisMonth","callsUsedThisYear"]{usage[key]=json!(usage[key].as_u64().unwrap_or(0)+calls as u64)}
        usage["updatedAt"]=json!(finished);
        *rows(d,"onshapeBudget")=vec![usage];
        let mut snapshot=prior;
        if !hit&&level!="link_only"&&failure.is_none(){
            let uid=id();
            let mut item=json!({"id":uid,"onshapeDocumentRefId":reference["id"],"importRunId":run,"label":label,
                "source":if level=="deep_release"{"manufacturing_release"}else{"manual_snapshot"},"createdBy":user.account_id,"createdAt":finished,"notes":null,
                "previousSnapshotId":d["onshapeSnapshots"].iter().find(|s|s["item"]["onshapeDocumentRefId"]==reference["id"]).map(|s|&s["id"])});
            for key in ["documentId","workspaceId","versionId","microversionId","elementId","projectId","seasonId","subsystemId","mechanismId"]{item[key]=reference[key].clone()}
            for row in graph.nodes.iter_mut().chain(&mut graph.parts).chain(&mut graph.instances){row["snapshotId"]=json!(uid)}
            rows(d,"onshapeSnapshots").insert(0,json!({"id":uid,"item":item,"bom":level!="shallow","expires":Utc::now().timestamp()+300,"nodes":graph.nodes,"parts":graph.parts,"instances":graph.instances}));
            snapshot=Some(json!(uid));
        }
        let saved=snapshot.as_ref().and_then(|uid|d["onshapeSnapshots"].iter().find(|s|s["id"]==*uid));
        let count=|key:&str|saved.map_or(0,|s|array(&s[key]).len());
        let status=if failure.is_some(){"failed"}else{"completed"};
        let actor=user.member_id.as_ref().unwrap_or(&user.account_id);
        let job=id();
        let mut warnings:Vec<_>=array(&estimate["warnings"]).iter().map(|w|json!({"id":id(),"code":w,"title":"Onshape reference","message":text(w).replace('_'," "),"severity":"warning","importRunId":run,"snapshotId":snapshot,"createdAt":finished})).collect();
        if let Some(message)=failure{warnings.push(json!({"id":id(),"severity":"error","code":"sync_failed","message":message,"title":"Import failed","importRunId":run,"createdAt":finished}))}
        let result=json!({"importRunId":run,"syncJobId":job,"snapshotId":snapshot,"status":status,"callsUsed":calls,"assemblyNodeCount":count("nodes"),"partDefinitionCount":count("parts"),"partInstanceCount":count("instances"),"warningCount":warnings.len(),"stoppedReason":failure,"syncLevel":level,"linkOnly":level=="link_only"});
        let item=json!({"id":run,"onshapeDocumentRefId":reference["id"],"status":status,"syncLevel":level,"requestedBy":actor,"callsUsed":calls,
            "callsEstimated":estimate["callsEstimated"],"startedAt":started,"createdAt":started,"completedAt":finished,"errorMessage":failure,"stoppedReason":failure,"rawSummaryJson":result});
        let job_record=json!({"id":job,"importRunId":run,"onshapeDocumentRefId":reference["id"],"actor":actor,"sourceReferenceJson":reference,"status":status,
            "startedAt":started,"createdAt":started,"completedAt":finished,"errorMessage":failure,"summaryJson":result});
        audit(d,&user,"create","cad_import",&item);
        rows(d,"onshapeRuns").insert(0,json!({"id":run,"item":item,"job":job_record,"logs":logs,"warnings":warnings}));
        Ok(result)
    })).await?;
    Ok((code, Json(json!({"result":result}))))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_bom_retains_parent_columns_and_revision() {
        let root=normalize_root(json!({"instances":[
            {"id":"screw","parentId":"drive","partSource":{"partId":"M4","documentMicroversion":"v2"},"cells":[{"label":"Qty","value":4},{"label":"Part Name","displayValue":"Screw"}]},
            {"id":"drive","name":"Drive","type":"Assembly"}]})).unwrap();
        let mut graph = Graph::default();
        graph.add(&json!({}), &root, None, "", 0).unwrap();
        assert_eq!(graph.parts[0]["name"], "Screw");
        assert_eq!(graph.parts[0]["microversionId"], "v2");
        assert_eq!(graph.instances[0]["quantity"], 4);
        assert_eq!(
            graph.instances[0]["parentAssemblyNodeId"],
            graph.nodes[1]["id"]
        );
    }
    #[test]
    fn reference_and_graph_preserve_repeated_parts() {
        let reference = parse("https://cad.onshape.com/documents/test/v/rev/e/master").unwrap();
        assert_eq!(reference["versionId"], "rev");
        assert!(parse("https://cad.onshape.com.invalid/documents/test/v/rev").is_err());
        let mut graph = Graph::default();
        graph.add(&reference,&json!({"name":"Robot","children":[{"partId":"plate","quantity":2},{"partId":"plate"}]}),None,"",0).unwrap();
        assert_eq!(
            (graph.nodes.len(), graph.parts.len(), graph.instances.len()),
            (1, 1, 2)
        );
        assert_eq!(graph.instances[0]["quantity"], 2);
    }
}
