use crate::{
    ApiError, Result,
    scope::{Selection, TaskIndex},
};
use axum::body::Bytes;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::Path,
    sync::{Arc, LazyLock, Mutex, RwLock},
};

pub(crate) type Collections = BTreeMap<String, Arc<Vec<Value>>>;
const CONTRACT: &str = include_str!("../../contracts/platform/bootstrap/v1/contract.json");
// Auxiliary state is deliberately separate from the client bootstrap contract.
const PRIVATE: &[&str] = &[
    "taskOperations",
    "taskTravelers",
    "reviewClock",
    "physicalCounts",
    "stockCuts",
    "machineQualifications",
    "machinePairings",
    "eventSpares",
    "pitLoans",
    "fabricationReleases",
    "revisionChanges",
    "shopAppointments",
    "packingManifests",
    "attachments",
    "driveEvidenceReviews",
    "grantApplications",
    "sponsorAgreements",
    "outreachEvidence",
    "awardPackets",
    "studentHandoffs",
    "batteryPacks",
    "scoutCoverage",
    "scoutingSheets",
    "observationReviews",
    "pitInterviews",
    "allianceSelections",
    "matchBriefs",
    "scoutingForms",
    "matchTurnarounds",
    "pitAssistance",
    "robotConfigurations",
    "robotFaults",
    "retrospectiveActions",
    "cadAssets",
    "cadSnapshots",
    "cadRules",
    "cadRuns",
    "onshapeDocuments",
    "onshapeRuns",
    "onshapeSnapshots",
    "onshapeOAuth",
    "onshapeBudget",
    "mediaQuota",
];
pub fn is_private(name: &str) -> bool {
    PRIVATE.contains(&name)
}
pub fn rows<'a>(d: &'a mut Collections, key: &str) -> &'a mut Vec<Value> {
    Arc::make_mut(d.get_mut(key).expect("registered collection"))
}
static COMMANDS: LazyLock<BTreeMap<String, jsonschema::Validator>> = LazyLock::new(|| {
    let doc: Value = serde_json::from_str(CONTRACT).expect("embedded contract");
    doc["x_commands"]
        .as_object()
        .expect("command registry")
        .iter()
        .map(|(key, schema)| {
            let validator = jsonschema::options()
                .should_validate_formats(true)
                .build(schema)
                .expect("embedded command schema");
            (key.clone(), validator)
        })
        .collect()
});

pub fn validate_command(name: &str, value: &Value) -> Result<()> {
    let validator = COMMANDS.get(name).ok_or(ApiError::Internal)?;
    if validator.is_valid(value) {
        Ok(())
    } else {
        Err(ApiError::bad("Invalid command payload."))
    }
}

pub fn audit(
    d: &mut Collections,
    who: &crate::auth::Identity,
    operation: &str,
    kind: &str,
    record: &Value,
) {
    let label = ["name", "title", "summary", "id"]
        .iter()
        .find_map(|k| record[*k].as_str())
        .unwrap_or(kind);
    let action = json!({"id":uuid::Uuid::new_v4(),"timestamp":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis,true),
        "operation":operation,"entityType":kind,"entityId":record["id"].as_str().unwrap_or(kind),"entityLabel":label,
        "message":format!("{operation} {kind}"),"changedFields":[],"requestId":null,"projectId":if kind=="project"{&record["id"]}else{&record["projectId"]},
        "projectIds":crate::records::arr(&record["projectIds"]),
        "taskId":if kind=="task"{&record["id"]}else{&record["taskId"]},
        "subsystemId":if kind=="subsystem"{&record["id"]}else{&record["subsystemId"]},"actorMemberId":who.member_id,"memberIds":crate::records::arr(&record["memberIds"])});
    rows(d, "actions").insert(0, action);
}

const MAX_CACHE_BYTES: usize = 128 * 1024 * 1024;

pub struct Workspace {
    pub data: Collections,
    pub tasks: Arc<TaskIndex>,
    // Each published version owns its cache. A slow read can only refill its own version.
    cache: Mutex<VecDeque<(Selection, Bytes)>>,
}

impl Workspace {
    pub fn bootstrap(&self, selection: Selection) -> Result<Bytes> {
        if let Some((_, bytes)) = self.cache.lock()?.iter().find(|(key, _)| key == &selection) {
            return Ok(bytes.clone());
        }
        let body = Bytes::from(crate::scope::bootstrap(self, &selection)?);
        if body.len() <= MAX_CACHE_BYTES {
            let mut cache = self.cache.lock()?;
            cache.retain(|(key, _)| key != &selection);
            if cache.len() >= 2 {
                cache.pop_front();
            }
            if cache
                .front()
                .is_some_and(|(_, prev)| prev.len() + body.len() > MAX_CACHE_BYTES)
            {
                cache.clear();
            }
            cache.push_back((selection, body.clone()));
        }
        Ok(body)
    }
}

struct Writer {
    db: Connection,
    schemas: BTreeMap<String, jsonschema::Validator>,
}
pub struct Store {
    directory: Option<std::path::PathBuf>,
    writer: Mutex<Writer>,
    current: RwLock<Arc<Workspace>>,
}

fn validate(schema: &jsonschema::Validator, name: &str, value: &Value) -> Result<()> {
    if let Err(error) = schema.validate(value) {
        eprintln!("Invalid {name} at {}", error.instance_path());
        return Err(ApiError::bad("Record violates the workspace contract."));
    }
    // Vendor rows are an ordered, read-only catalog. The public contract permits repeated vendor IDs.
    if name == "vendors" {
        return Ok(());
    }
    let mut ids = HashSet::new();
    for record in value.as_array().ok_or(ApiError::Internal)? {
        if let Some(id) = record["id"].as_str() {
            if id.trim().is_empty() || !ids.insert(id) {
                return Err(ApiError::bad("Invalid or duplicate record ID."));
            }
        }
    }
    Ok(())
}

impl Store {
    pub fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }
    pub fn open(path: &Path, seed: Option<&Path>) -> Result<Self> {
        Self::initialize(Connection::open(path)?, seed, None)
    }
    fn initial(tutorial: bool) -> Result<Value> {
        let mut seed: Value = serde_json::from_str(include_str!("../catalog.json"))?;
        if tutorial {
            crate::records::merge(
                &mut seed,
                serde_json::from_str(include_str!("../tutorial.json"))?,
            )?
        } else {
            let doc: Value = serde_json::from_str(CONTRACT)?;
            for key in doc["properties"]
                .as_object()
                .ok_or(ApiError::Internal)?
                .keys()
            {
                if seed.get(key).is_none() {
                    seed[key] = json!([])
                }
            }
        }
        Ok(seed)
    }
    pub fn tutorial() -> Result<Self> {
        Self::initialize(
            Connection::open_in_memory()?,
            None,
            Some(Self::initial(true)?),
        )
    }
    fn initialize(mut db: Connection, seed: Option<&Path>, fixture: Option<Value>) -> Result<Self> {
        // One service owns each SQLite file and its in-memory read model.
        db.execute_batch("PRAGMA locking_mode=EXCLUSIVE; PRAGMA synchronous=FULL;")?;
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS collections (name TEXT PRIMARY KEY, body BLOB NOT NULL)",
        )?;
        let contract: Value = serde_json::from_str(CONTRACT)?;
        let mut schemas = BTreeMap::new();
        for (name, part) in contract["properties"]
            .as_object()
            .ok_or(ApiError::Internal)?
        {
            schemas.insert(
                name.clone(),
                jsonschema::options()
                    .should_validate_formats(true)
                    .build(part)
                    .map_err(|e| {
                        eprintln!("Invalid schema {name}: {e}");
                        ApiError::Internal
                    })?,
            );
        }
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM collections", [], |r| r.get(0))?;
        let mut initial = if count == 0 {
            let source = if let Some(data) = fixture {
                data
            } else if let Some(file) = seed {
                serde_json::from_slice(&std::fs::read(file)?)?
            } else {
                Self::initial(false)?
            };
            let Value::Object(map) = source else {
                return Err(ApiError::bad("Expected a bootstrap document."));
            };
            Some(map)
        } else {
            if count != schemas.len() as i64 {
                return Err(ApiError::bad("Unexpected database collections."));
            }
            None
        };
        let mut data = Collections::new();
        for (name, schema) in &schemas {
            let records = if let Some(input) = initial.as_mut() {
                input
                    .remove(name)
                    .ok_or(ApiError::bad("Missing bootstrap collection."))?
            } else {
                let bytes: Vec<u8> = tx.query_row(
                    "SELECT body FROM collections WHERE name=?1",
                    [name],
                    |row| row.get(0),
                )?;
                serde_json::from_slice(&bytes)?
            };
            validate(schema, name, &records)?;
            let Value::Array(items) = records else {
                return Err(ApiError::Internal);
            };
            data.insert(name.clone(), Arc::new(items));
        }
        if initial.as_ref().is_some_and(|m| !m.is_empty()) {
            return Err(ApiError::bad("Unknown bootstrap collections."));
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS auxiliary (name TEXT PRIMARY KEY, body BLOB NOT NULL)",
        )?;
        for &name in PRIVATE {
            let body: Option<Vec<u8>> = tx
                .query_row("SELECT body FROM auxiliary WHERE name=?1", [name], |row| {
                    row.get(0)
                })
                .optional()?;
            let records = body
                .map(|bytes| serde_json::from_slice::<Vec<Value>>(&bytes))
                .transpose()?
                .unwrap_or_default();
            data.insert(name.to_owned(), Arc::new(records));
        }
        if initial.is_some() {
            crate::readiness::refresh(&mut data, None);
            for name in schemas.keys() {
                tx.execute(
                    "INSERT INTO collections VALUES (?1,?2)",
                    (name, serde_json::to_vec(data[name].as_ref())?),
                )?;
            }
        }
        let tasks = Arc::new(TaskIndex::new(&data["tasks"])?);
        tx.commit()?;
        Ok(Self {
            directory: db
                .path()
                .filter(|p| !p.is_empty())
                .and_then(|p| Path::new(p).parent())
                .map(Path::to_owned),
            writer: Mutex::new(Writer { db, schemas }),
            current: RwLock::new(Arc::new(Workspace {
                data,
                tasks,
                cache: Mutex::default(),
            })),
        })
    }

    pub fn read(&self) -> Result<Arc<Workspace>> {
        Ok(self.current.read()?.clone())
    }

    pub fn mutate(&self, change: impl FnOnce(&mut Collections) -> Result<Value>) -> Result<Value> {
        let mut writer = self.writer.lock()?;
        let Writer { db, schemas } = &mut *writer;
        let old = self.read()?;
        let mut data = old.data.clone();
        let item = change(&mut data)?;
        crate::readiness::refresh(&mut data, Some(&old.data));
        crate::tasks::protect_completion(&old.data, &data)?;
        let tx = db.transaction()?;
        for (name, items) in &mut data {
            if Arc::ptr_eq(items, &old.data[name]) {
                continue;
            }
            if is_private(name) {
                tx.execute("INSERT INTO auxiliary VALUES (?1,?2) ON CONFLICT(name) DO UPDATE SET body=excluded.body",(name,serde_json::to_vec(items.as_ref())?))?;
                continue;
            }
            let value = Value::Array(std::mem::take(Arc::make_mut(items)));
            validate(&schemas[name], name, &value)?;
            if tx.execute(
                "UPDATE collections SET body=?1 WHERE name=?2",
                (serde_json::to_vec(&value)?, &*name),
            )? != 1
            {
                return Err(ApiError::Internal);
            }
            let Value::Array(rows) = value else {
                return Err(ApiError::Internal);
            };
            *items = Arc::new(rows);
        }
        let tasks = if Arc::ptr_eq(&data["tasks"], &old.data["tasks"]) {
            old.tasks.clone()
        } else {
            Arc::new(TaskIndex::new(&data["tasks"])?)
        };
        let mut published = self.current.write()?;
        tx.commit()?;
        *published = Arc::new(Workspace {
            data,
            tasks,
            cache: Mutex::default(),
        });
        Ok(item)
    }
}
