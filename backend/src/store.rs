mod cache;
mod documents;
mod rows;
pub(crate) use rows::Rows;

use crate::{
    ApiError, Result,
    scope::{Selection, TaskIndex},
};
use axum::body::Bytes;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::{Arc, LazyLock, Mutex, RwLock},
};

pub(crate) type Collections = BTreeMap<String, Rows>;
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
pub fn rows<'a>(d: &'a mut Collections, key: &str) -> &'a mut Rows {
    d.get_mut(key).expect("registered collection")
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

const MAX_CACHE_BYTES: usize = 192 * 1024 * 1024;

pub struct Workspace {
    pub data: Collections,
    pub tasks: Arc<TaskIndex>,
    // Each published version owns its cache. A slow read can only refill its own version.
    pub(crate) pages: cache::PageCache,
    cache: cache::ResponseCache<Selection, 4, MAX_CACHE_BYTES>,
}

impl Workspace {
    pub fn bootstrap(&self, selection: Selection) -> Result<Bytes> {
        self.cache
            .get_or_try_insert_with(selection, |key| crate::scope::bootstrap(self, key))
    }
}

fn is_document(name: &str) -> bool {
    matches!(name, "tasks" | "actions")
}

static SCHEMAS: LazyLock<BTreeMap<String, jsonschema::Validator>> = LazyLock::new(|| {
    let contract: Value = serde_json::from_str(CONTRACT).expect("embedded contract");
    contract["properties"]
        .as_object()
        .expect("collection schemas")
        .iter()
        .map(|(name, part)| {
            let schema = if is_document(name) {
                &part["items"]
            } else {
                part
            };
            (
                name.clone(),
                jsonschema::options()
                    .should_validate_formats(true)
                    .build(schema)
                    .expect("embedded collection schema"),
            )
        })
        .collect()
});
pub struct Store {
    directory: Option<std::path::PathBuf>,
    writer: Mutex<Connection>,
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
        if let Some(id) = record["id"].as_str()
            && (id.trim().is_empty() || !ids.insert(id))
        {
            return Err(ApiError::bad("Invalid or duplicate record ID."));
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
        db.execute_batch(
            "PRAGMA locking_mode=EXCLUSIVE; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;",
        )?;
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS collections (name TEXT PRIMARY KEY, body BLOB NOT NULL)",
        )?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if !(0..=1).contains(&version) {
            return Err(ApiError::bad("Unsupported workspace database version."));
        }
        let schemas = &*SCHEMAS;
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM collections", [], |r| r.get(0))?;
        let mut initial = if count == 0 && version == 0 {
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
            let stored_collections = if version == 1 {
                schemas.keys().filter(|n| !is_document(n)).count()
            } else {
                schemas.len()
            };
            if count != stored_collections as i64 {
                return Err(ApiError::bad("Unexpected database collections."));
            }
            None
        };
        let mut data = Collections::new();
        for (name, schema) in schemas {
            let records = if let Some(input) = initial.as_mut() {
                input
                    .remove(name)
                    .ok_or(ApiError::bad("Missing bootstrap collection."))?
            } else if is_document(name) && version == 1 {
                documents::load(&tx, name)?
            } else {
                let bytes: Vec<u8> = tx.query_row(
                    "SELECT body FROM collections WHERE name=?1",
                    [name],
                    |row| row.get(0),
                )?;
                serde_json::from_slice(&bytes)?
            };
            if !is_document(name) {
                validate(schema, name, &records)?;
            }
            let Value::Array(items) = records else {
                return Err(ApiError::bad("Expected a collection array."));
            };
            match name.as_str() {
                "tasks" => {
                    for task in &items {
                        documents::validate_task(schema, task)?;
                    }
                }
                "actions" if version == 1 => {
                    for action in &items {
                        documents::validate_action(schema, action)?;
                    }
                }
                _ => {}
            }
            data.insert(name.clone(), items.into());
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
            data.insert(name.to_owned(), records.into());
        }
        if initial.is_some() {
            crate::readiness::refresh(&mut data, None);
            for name in schemas.keys().filter(|n| !is_document(n)) {
                tx.execute(
                    "INSERT INTO collections VALUES (?1,?2)",
                    (name, serde_json::to_vec(&data[name])?),
                )?;
            }
        }
        let tasks = Arc::new(TaskIndex::new(&data["tasks"])?);
        if version == 0 {
            documents::create(&tx)?;
            documents::append_actions(
                &tx,
                &data["actions"],
                &Rows::default(),
                &schemas["actions"],
            )?;
            documents::save_tasks(&tx, &data["tasks"], &tasks, None, &schemas["tasks"])?;
        }
        rows(&mut data, "tasks").index_tasks(&tasks);
        tx.commit()?;
        Ok(Self {
            directory: db
                .path()
                .filter(|p| !p.is_empty())
                .and_then(|p| Path::new(p).parent())
                .map(Path::to_owned),
            writer: Mutex::new(db),
            current: RwLock::new(Arc::new(Workspace {
                data,
                tasks,
                pages: Default::default(),
                cache: Default::default(),
            })),
        })
    }

    pub fn read(&self) -> Result<Arc<Workspace>> {
        Ok(self.current.read()?.clone())
    }

    pub fn mutate(&self, change: impl FnOnce(&mut Collections) -> Result<Value>) -> Result<Value> {
        let mut db = self.writer.lock()?;
        let schemas = &*SCHEMAS;
        let old = self.read()?;
        let mut data = old.data.clone();
        let item = change(&mut data)?;
        crate::readiness::refresh(&mut data, Some(&old.data));
        crate::tasks::protect_completion(&old.data, &data)?;
        let tx = db.transaction()?;
        for (name, items) in &mut data {
            if name == "tasks" || items.same(&old.data[name]) {
                continue;
            }
            if name == "actions" {
                documents::append_actions(&tx, items, &old.data[name], &schemas[name])?;
                continue;
            }
            if is_private(name) {
                tx.execute("INSERT INTO auxiliary VALUES (?1,?2) ON CONFLICT(name) DO UPDATE SET body=excluded.body",(name,serde_json::to_vec(items)?))?;
                continue;
            }
            let value = Value::Array(std::mem::take(items).into_values());
            validate(&schemas[name], name, &value)?;
            if tx.execute(
                "UPDATE collections SET body=?1 WHERE name=?2",
                (serde_json::to_vec(&value)?, name),
            )? != 1
            {
                return Err(ApiError::Internal);
            }
            let Value::Array(rows) = value else {
                return Err(ApiError::Internal);
            };
            *items = rows.into();
        }
        let tasks = if data["tasks"].same(&old.data["tasks"]) {
            old.tasks.clone()
        } else if let Some(i) = data["tasks"].single_removal(&old.data["tasks"]) {
            documents::remove_task(&tx, &old.data["tasks"][i])?;
            Arc::new(old.tasks.without(i))
        } else if data["tasks"].single_append(&old.data["tasks"]) {
            let index = Arc::new(old.tasks.appended(&data["tasks"])?);
            let i = old.data["tasks"].len();
            documents::append_task(
                &tx,
                &data["tasks"][i],
                index.encoded_at(i).ok_or(ApiError::Internal)?,
                &schemas["tasks"],
            )?;
            index
        } else {
            let index = Arc::new(TaskIndex::build(
                &data["tasks"],
                Some((&old.data["tasks"], &old.tasks)),
            )?);
            documents::save_tasks(
                &tx,
                &data["tasks"],
                &index,
                Some(&old.tasks),
                &schemas["tasks"],
            )?;
            index
        };
        rows(&mut data, "tasks").index_tasks(&tasks);
        // Readers can use the previous snapshot while SQLite syncs the commit.
        // The writer mutex serializes commit and publication together.
        tx.commit()?;
        let mut published = self.current.write().unwrap_or_else(|e| e.into_inner());
        *published = Arc::new(Workspace {
            data,
            tasks,
            pages: Default::default(),
            cache: Default::default(),
        });
        Ok(item)
    }
}
