// STEP product structure only. Geometry is carried in the original STEP and optional GLB.
use super::*;
use regex::Regex;
use std::{collections::BTreeMap, fs, sync::LazyLock};
use tokio::sync::Semaphore;

const VERSION: &str = "step-product-structure-rust-1";
static SLOTS: LazyLock<Semaphore> =
    LazyLock::new(|| Semaphore::new(limit("CAD_STEP_PARSER_MAX_CONCURRENCY", 2, 8)));
const MAX_NODES: usize = 12000;

#[derive(Default)]
struct Assembly {
    numbers: HashMap<String, String>,
    names: BTreeMap<String, String>,
    children: HashMap<String, Vec<(String, String, u64)>>,
}
static RECORD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)^#([0-9]{1,18})\s*=\s*([a-z0-9_]+)\s*\((.*)\)\s*$").unwrap()
});
static FIELDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"'(?:''|[^'])*'|#[0-9]+|[-+]?[0-9]+(?:\.[0-9]*)?(?:[Ee][-+]?[0-9]+)?").unwrap()
});

// STEP comments may contain quotes and semicolons, while strings may contain literal comment markers.
fn statements(input: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    let mut comment = false;
    let mut prev = '\0';
    let iter = input.split(move |c| {
        if comment {
            if prev == '*' && c == '/' {
                comment = false;
                prev = '\0';
                return false;
            }
        } else if c == '\'' {
            quoted = !quoted
        } else if !quoted && prev == '/' && c == '*' {
            comment = true
        }
        prev = c;
        c == ';' && !quoted && !comment
    });
    iter.map(|s| {
        let mut s = s.trim();
        while let Some(comment) = s.strip_prefix("/*") {
            let Some((_, rest)) = comment.split_once("*/") else {
                break;
            };
            s = rest.trim_start();
        }
        s
    })
}

fn parse(input: &str) -> Result<Assembly> {
    let input = input.trim_start_matches('\u{feff}').trim();
    let mut entities = statements(input);
    if !entities
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("ISO-10303-21"))
        || !entities.any(|s| s.eq_ignore_ascii_case("DATA"))
    {
        return Err(ApiError::bad("Expected a STEP exchange file."));
    }
    let mut ended = false;
    let mut seen = HashSet::new();
    let mut numbers = HashMap::new();
    let mut products = BTreeMap::new();
    let mut formations = HashMap::new();
    let mut definitions = BTreeMap::new();
    let mut measures = HashMap::new();
    let mut edges = Vec::new();
    for statement in entities {
        if statement.eq_ignore_ascii_case("END-ISO-10303-21") {
            ended = true;
            break;
        }
        let Some((_, rhs)) = statement.split_once('=') else {
            continue;
        };
        // Most of a STEP file is geometry. Skip it before matching large argument lists.
        if !matches!(
            rhs.trim_start()
                .as_bytes()
                .first()
                .map(u8::to_ascii_uppercase),
            Some(b'P' | b'N' | b'A' | b'Q' | b'M' | b'C')
        ) {
            continue;
        }
        let Some(c) = RECORD.captures(statement) else {
            continue;
        };
        let kind = c[2].to_ascii_uppercase();
        if !kind.starts_with("PRODUCT") && !kind.contains("USAGE") && !kind.contains("MEASURE") {
            continue;
        }
        let args = FIELDS
            .find_iter(&c[3])
            .take(32)
            .map(|m| m.as_str())
            .collect::<Vec<_>>();
        let refs = args
            .iter()
            .filter_map(|v| v.strip_prefix('#'))
            .collect::<Vec<_>>();
        let key = c[1].to_owned();
        if !seen.insert(key.clone()) || seen.len() > MAX_NODES * 8 {
            return Err(ApiError::bad("Duplicate or excessive STEP entities."));
        }
        match kind.as_str() {
            "PRODUCT" => {
                let name = args
                    .iter()
                    .take(2)
                    .filter_map(|v| v.strip_prefix('\'')?.strip_suffix('\''))
                    .filter(|s| !s.trim().is_empty())
                    .next_back()
                    .unwrap_or("Part");
                if let Some(number) = args
                    .first()
                    .map(|s| s.trim_matches(char::from(39)).trim())
                    .filter(|s| !s.is_empty() && *s != name && s.len() <= 256)
                {
                    numbers.insert(key.clone(), number.replace("''", "'"));
                }
                products.insert(
                    key,
                    name.trim()
                        .chars()
                        .take(256)
                        .collect::<String>()
                        .replace("''", "'"),
                );
            }
            "PRODUCT_DEFINITION" | "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS"
                if !refs.is_empty() =>
            {
                definitions.insert(key, refs[0].to_owned());
            }
            s if s.starts_with("PRODUCT_DEFINITION_FORMATION") && !refs.is_empty() => {
                formations.insert(key, refs[0].to_owned());
            }
            "NEXT_ASSEMBLY_USAGE_OCCURRENCE"
            | "ASSEMBLY_COMPONENT_USAGE"
            | "QUANTIFIED_ASSEMBLY_COMPONENT_USAGE"
            | "PROMISSORY_USAGE_OCCURRENCE"
                if refs.len() >= 2 =>
            {
                edges.push((
                    key,
                    refs[0].to_owned(),
                    refs[1].to_owned(),
                    if kind == "QUANTIFIED_ASSEMBLY_COMPONENT_USAGE" {
                        args.last().map(|v| v.to_string())
                    } else {
                        None
                    },
                ));
            }
            s if s.contains("MEASURE") => {
                if let Some(n) = args
                    .iter()
                    .find_map(|v| v.parse::<f64>().ok())
                    .filter(|n| *n >= 1. && *n <= 1_000_000.)
                {
                    measures.insert(key, n as u64);
                }
            }
            _ => (),
        }
        if products.len() + formations.len() + definitions.len() + edges.len() + measures.len()
            > MAX_NODES * 8
        {
            return Err(ApiError::bad("STEP entity limit exceeded."));
        }
    }
    if !ended {
        return Err(ApiError::bad("Incomplete STEP exchange file."));
    }
    let mut graph = Assembly::default();
    for (key, formation) in definitions {
        if let Some(name) = formations
            .get(&formation)
            .and_then(|product| products.get(product))
        {
            if let Some(number) = numbers.get(&formations[&formation]) {
                graph.numbers.insert(key.clone(), number.clone());
            }
            graph.names.insert(key, name.clone());
        }
    }
    if graph.names.is_empty() {
        graph.numbers = numbers;
        graph.names = products
    }
    if graph.names.is_empty() {
        return Err(ApiError::bad("STEP contains no readable products."));
    }
    for (key, parent, child, measure) in edges {
        if !graph.names.contains_key(&parent) || !graph.names.contains_key(&child) {
            return Err(ApiError::bad("STEP references an unknown product."));
        }
        let qty = match measure {
            Some(m) => m
                .strip_prefix('#')
                .and_then(|key| measures.get(key).copied())
                .or_else(|| {
                    m.parse::<f64>()
                        .ok()
                        .filter(|q| q.fract() == 0. && *q >= 1. && *q <= 1_000_000.)
                        .map(|q| q as u64)
                })
                .ok_or(ApiError::bad("Invalid STEP occurrence quantity."))?,
            None => 1,
        };
        graph
            .children
            .entry(parent)
            .or_default()
            .push((key, child, qty));
    }
    Ok(graph)
}

#[derive(Default)]
struct Model {
    nodes: Vec<Value>,
    parts: Vec<Value>,
    instances: Vec<Value>,
    part_ids: HashMap<String, String>,
    depth: usize,
    seen: HashSet<String>,
    counts: HashMap<String, usize>,
}

impl Model {
    fn add(
        &mut self,
        graph: &Assembly,
        product: &str,
        occurrence: &str,
        parent: Option<&str>,
        path: &str,
        depth: usize,
        quantity: u64,
    ) -> Result<()> {
        let name = &graph.names[product];
        let path = format!("{path}/{name}");
        if self.nodes.len() + self.instances.len() >= MAX_NODES || depth > 40 || path.len() > 2048 {
            return Err(ApiError::bad(
                "STEP assembly exceeds nesting or occurrence limits.",
            ));
        }
        self.seen.insert(product.to_owned());
        self.depth = self.depth.max(depth);
        let kind = if graph.children.contains_key(product) {
            "node"
        } else {
            "instance"
        };
        // IDs are local to each STEP export. Give repeated occurrences a stable ordinal.
        let ordinal = self.counts.entry(format!("{kind}:{name}")).or_default();
        *ordinal += 1;
        let stable = sha(format!("{kind}:{name}:{ordinal}").as_bytes());
        if let Some(children) = graph.children.get(product) {
            let uid = id();
            let kind = match depth {
                0 => "ROOT",
                1 => "SUBSYSTEM_CANDIDATE",
                2 => "MECHANISM_CANDIDATE",
                _ => "COMPONENT_ASSEMBLY_CANDIDATE",
            };
            self.nodes.push(json!({"id":uid,"name":name,"normalizedName":normalized(name),"parentAssemblyNodeId":parent,"parentSourceId":occurrence.rsplit_once('/').map(|p|p.0),
                "instancePath":path,"sourceId":occurrence,"depth":depth,"inferredType":kind,"stableSignature":stable}));
            for (usage, child, qty) in children {
                let count = quantity
                    .checked_mul(*qty)
                    .filter(|q| *q <= 1_000_000)
                    .ok_or(ApiError::bad("Invalid STEP occurrence quantity."))?;
                self.add(
                    graph,
                    child,
                    &format!("{occurrence}/{usage}"),
                    Some(&uid),
                    &path,
                    depth + 1,
                    count,
                )?;
            }
        } else {
            let part=self.part_ids.entry(product.to_owned()).or_insert_with(||{
                let ordinal=self.counts.entry(format!("part:{name}")).or_default();
                *ordinal+=1;
                let uid=id();
                self.parts.push(json!({"id":uid,"name":name,"normalizedName":normalized(name),"partNumber":graph.numbers.get(product),"material":null,
                    "sourceId":product,"stableSignature":sha(format!("part:{name}:{ordinal}").as_bytes())}));
                uid
            });
            self.instances.push(json!({"id":id(),"sourceId":occurrence,"parentAssemblyNodeId":parent,"partDefinitionId":part,"instancePath":path,
                "quantity":quantity,"stableSignature":stable}));
        }
        Ok(())
    }

    fn build(mut graph: Assembly, label: &str) -> Result<Self> {
        let referenced: HashSet<_> = graph
            .children
            .values()
            .flatten()
            .map(|(_, child, _)| child)
            .collect();
        let mut roots = graph
            .names
            .keys()
            .filter(|k| !referenced.contains(k))
            .cloned()
            .collect::<Vec<_>>();
        if roots.is_empty() {
            return Err(ApiError::bad("Cyclic STEP assembly."));
        }
        if roots.len() > 1 || !graph.children.contains_key(&roots[0]) {
            graph.children.insert(
                "root".into(),
                roots.into_iter().map(|k| (k.clone(), k, 1)).collect(),
            );
            graph.names.insert("root".into(), label.to_owned());
            roots = vec!["root".into()];
        }
        let mut model = Self::default();
        model.add(&graph, &roots[0], &roots[0], None, "", 0, 1)?;
        if model.seen.len() != graph.names.len() {
            return Err(ApiError::bad("Unreachable STEP assembly."));
        }
        Ok(model)
    }

    fn summary(&self) -> Value {
        json!({"assemblyCount":self.nodes.len(),"partDefinitionCount":self.parts.len(),"partInstanceCount":self.instances.len(),"maxDepth":self.depth,
         "parserVersion":VERSION,"actualParserVersion":VERSION,"configuredParserMode":"step_text","parserUsedPlaceholder":false,"warningCodes":[],"warningCount":0,"rootName":self.nodes[0]["name"]})
    }
}

struct Upload {
    meta: Value,
    source: Vec<u8>,
    preview: Option<Vec<u8>>,
}
fn max_bytes() -> usize {
    limit("CAD_STEP_UPLOAD_MAX_BYTES", 32 << 20, 64 << 20)
}
impl Upload {
    async fn extract(req: Request) -> Result<Self> {
        let (mut meta, mut source, mut preview) = (json!({}), Vec::new(), None);
        let bad = || ApiError::bad("Invalid STEP upload.");
        if req
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|s| s.as_bytes().starts_with(b"multipart/form-data"))
        {
            let mut form = Multipart::from_request(req, &()).await.map_err(|_| bad())?;
            while let Some(field) = form.next_field().await.map_err(|_| bad())? {
                let name = field.name().unwrap_or("").to_owned();
                match name.as_str() {
                    "file" => {
                        if !source.is_empty() {
                            return Err(bad());
                        }
                        meta["fileName"] = json!(field.file_name().ok_or_else(bad)?);
                        source = field.bytes().await.map_err(|_| bad())?.to_vec();
                    }
                    "optimizedModel" => {
                        if preview.is_some()
                            || field.content_type() != Some("model/gltf-binary")
                            || !field
                                .file_name()
                                .is_some_and(|s| s.to_ascii_lowercase().ends_with(".glb"))
                        {
                            return Err(bad());
                        }
                        let bytes = field.bytes().await.map_err(|_| bad())?;
                        if bytes.len() < 20
                            || bytes.len() > max_bytes()
                            || !bytes.starts_with(b"glTF")
                            || bytes[4..8] != 2u32.to_le_bytes()
                            || bytes[8..12] != (bytes.len() as u32).to_le_bytes()
                            || &bytes[16..20] != b"JSON"
                        {
                            return Err(bad());
                        }
                        preview = Some(bytes.to_vec());
                    }
                    "projectId" | "seasonId" | "label" => {
                        meta[name] = json!(field.text().await.map_err(|_| bad())?)
                    }
                    _ => (),
                }
            }
        } else {
            meta = Json::<Value>::from_request(req, &())
                .await
                .map_err(|_| bad())?
                .0;
            let Value::String(file) = meta.get_mut("fileText").ok_or_else(bad)?.take() else {
                return Err(bad());
            };
            source = file.into_bytes();
        }
        let name = required(&meta, "fileName")?.to_ascii_lowercase();
        if name.len() > 255
            || (!name.ends_with(".step") && !name.ends_with(".stp"))
            || source.len() > max_bytes()
            || text(&meta["label"]).len() > 255
        {
            return Err(bad());
        }
        for key in ["projectId", "seasonId", "label"] {
            if !meta[key].is_null() && text(&meta[key]).is_empty() {
                return Err(bad());
            }
        }
        Ok(Self {
            meta,
            source,
            preview,
        })
    }
}

fn persist(store: &Store, user: &Identity, upload: Upload, mut model: Model) -> Result<Value> {
    let base = require_external(store)?.join("cad");
    let name = required(&upload.meta, "fileName")?;
    let label = upload.meta["label"].as_str().unwrap_or(name);
    let project = &upload.meta["projectId"];
    let mut season = upload.meta["seasonId"].clone();
    let asset = id();
    let source = base.join(&asset);
    let preview = base.join(format!("{asset}.glb"));
    let timestamp = now();
    let hash = sha(&upload.source);
    let snapshot = id();
    let run = id();
    let mut summary = model.summary();
    fs::create_dir_all(&base)?;
    let result=store.mutate(|d|{
        if !project.is_null(){
            let owner=find(&d["projects"],text(project))?;
            if season.is_null(){season=owner["seasonId"].clone()}
            if season!=owner["seasonId"]{return Err(ApiError::bad("Project and season disagree."))}
        }
        if !season.is_null(){find(&d["seasons"],text(&season))?;}
        let previous=d["cadSnapshots"].iter().find(|v|v["item"]["projectId"]==*project&&v["item"]["seasonId"]==season).map(|v|v["id"].clone());
        let item=json!({"id":snapshot,"label":label,"projectId":project,"seasonId":season,"importRunId":run,"source":"STEP_UPLOAD","uploadedFileId":asset,"uploadedFileHash":hash,"previousSnapshotId":previous,"status":"mapping_review","createdBy":user.email,"createdAt":timestamp,"finalizedAt":null,"finalizedBy":null,"notes":null});
        let mut mappings=Vec::new();
        for (kind,records) in [("ASSEMBLY_NODE",&mut model.nodes),("PART_DEFINITION",&mut model.parts),("PART_INSTANCE",&mut model.instances)]{
            for record in records{
                record["createdAt"]=json!(timestamp);record["snapshotId"]=json!(snapshot);record["metadataJson"]=json!({});
                mappings.push(review::suggest(&d["cadRules"],&item,kind,record));
            }
        }
        summary["mappingCount"]=json!(mappings.len());
        summary["originalFilename"]=json!(name);
        summary["importRunCreatedAt"]=json!(timestamp);
        let import=json!({"id":run,"projectId":project,"seasonId":season,"source":"STEP_UPLOAD","status":"MAPPING_REVIEW","originalFilename":name,"uploadedFileId":asset,"uploadedFileHash":hash,"parserVersion":VERSION,"parseStartedAt":timestamp,"parseCompletedAt":timestamp,"requestedBy":user.email,"errorMessage":null,"rawSummaryJson":summary,"createdAt":timestamp,"updatedAt":timestamp});
        fs::write(&source,&upload.source)?;
        if let Some(bytes)=&upload.preview{fs::write(&preview,bytes)?}
        rows(d,"cadAssets").insert(0,json!({"id":asset,"name":name,"projectId":project,"seasonId":season,"preview":upload.preview.is_some()}));
        rows(d,"cadRuns").insert(0,import.clone());
        rows(d,"cadSnapshots").insert(0,json!({"id":snapshot,"item":item,"summary":summary,"nodes":model.nodes,"parts":model.parts,"instances":model.instances,"mappings":mappings,"warnings":[]}));
        Ok(json!({"importRun":import,"snapshot":item,"summary":summary,"warnings":[]}))
    });
    if result.is_err() {
        let _ = fs::remove_file(source);
        let _ = fs::remove_file(preview);
    }
    result
}

async fn upload(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    req: Request,
) -> Result<Response> {
    mentor(&user)?;
    let debug = req.uri().path().ends_with("/debug-parse");
    if !debug {
        require_external(&store)?;
    }
    let slot = SLOTS
        .try_acquire()
        .map_err(|_| ApiError::Conflict("STEP parser is busy."))?;
    let upload = Upload::extract(req).await?;
    blocking(move || {
        let _slot = slot;
        let raw = String::from_utf8_lossy(&upload.source);
        let model = Model::build(parse(&raw)?, required(&upload.meta, "fileName")?)?;
        if debug {
            let mut summary = model.summary();
            summary["rawStats"] = summary.clone();
            summary["warnings"] = json!([]);
            return Ok(Json(summary).into_response());
        }
        Ok((
            StatusCode::CREATED,
            Json(persist(&store, &user, upload, model)?),
        )
            .into_response())
    })
    .await
}

async fn file(
    State(store): State<Arc<Store>>,
    key: Option<Path<String>>,
    Query(q): Query<Params>,
) -> Result<Response> {
    blocking(move || {
        let ws = store.read()?;
        let items = &ws.data["cadAssets"];
        let (row, ext, mime) = if let Some(Path(key)) = key {
            (find(items, &key)?, "", "application/step")
        } else {
            let item = items
                .iter()
                .find(|r| {
                    r["preview"] == true
                        && ["seasonId", "projectId"]
                            .iter()
                            .all(|k| q.get(*k).is_none_or(|v| r[*k] == *v))
                })
                .ok_or(ApiError::Missing)?;
            (item, ".glb", "model/gltf-binary")
        };
        let uid = Uuid::parse_str(text(&row["id"])).map_err(|_| ApiError::Missing)?;
        let bytes = fs::read(
            require_external(&store)?
                .join("cad")
                .join(format!("{uid}{ext}")),
        )?;
        let filename = url::form_urlencoded::byte_serialize(text(&row["name"]).as_bytes())
            .collect::<String>()
            .replace('+', "%20");
        Ok((
            [
                (header::CONTENT_TYPE.as_str(), mime.to_owned()),
                ("x-cad-source-name", filename.clone()),
                (
                    "content-disposition",
                    format!("attachment; filename*=UTF-8''{filename}"),
                ),
            ],
            bytes,
        )
            .into_response())
    })
    .await
}

pub(super) fn routes() -> Router<Arc<Store>> {
    Router::new()
        .route("/api/cad/step-imports", post(upload))
        .route("/api/cad/step-imports/debug-parse", post(upload))
        .route("/api/cad/assets/{id}/source", get(file))
        .route("/api/cad/optimized-preview", get(file))
        .layer(DefaultBodyLimit::max(max_bytes() * 2 + 65536))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exported_products_and_quantities_are_resolved() {
        let raw = "ISO-10303-21;DATA;/* Supplier's BOM; metric */ #1=PRODUCT('PN1','Drive', '',());#2=PRODUCT('PN2','Nut; M3', '',());#3=PRODUCT_DEFINITION_FORMATION('','',#1);#4=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('','',#2,.MADE.);#5=PRODUCT_DEFINITION('','',#3,#9);#6=PRODUCT_DEFINITION('','',#4,#9);#7=QUANTIFIED_ASSEMBLY_COMPONENT_USAGE('','','',#5,#6,$,#8);#8=MEASURE_WITH_UNIT(COUNT_MEASURE(5.E0),#10);ENDSEC;END-ISO-10303-21;";
        let model = Model::build(parse(raw).unwrap(), "Drive").unwrap();
        assert_eq!(model.instances[0]["quantity"], 5);
        assert_eq!(model.parts[0]["name"], "Nut; M3");
        assert!(parse(&raw.replace("#2=PRODUCT", "#1=PRODUCT")).is_err());
    }
    #[test]
    fn step_repeated_subassemblies_keep_distinct_occurrences() {
        let fixture = "ISO-10303-21;DATA;#1=PRODUCT('Robot','');#2=PRODUCT('Base','');#3=PRODUCT('Wheel','');#4=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#1,#2);#5=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#1,#2);#6=NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#2,#3);ENDSEC;END-ISO-10303-21;";
        let model = Model::build(parse(fixture).unwrap(), "assembly").unwrap();
        assert_eq!(model.parts.len(), 1);
        assert_eq!(model.instances.len(), 2);
        assert_ne!(
            model.instances[0]["sourceId"],
            model.instances[1]["sourceId"]
        );
        assert_ne!(
            model.instances[0]["parentAssemblyNodeId"],
            model.instances[1]["parentAssemblyNodeId"]
        );
    }
}
