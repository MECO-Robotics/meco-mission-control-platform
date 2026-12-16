mod cache;
mod documents;
mod rows;
pub(crate) use rows::Rows;

use crate::db_error;
use crate::{
    ApiError, Result,
    scope::{Selection, TaskIndex},
};
use axum::body::Bytes;
use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition, TableHandle};
const COLLECTIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("collections_v1");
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
    db: Database,
    positions: Mutex<Vec<u64>>,
    pub(crate) edits: crate::tasks::EditQueue,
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
        let db = Database::builder()
            .set_cache_size(64 << 20)
            .create(path)
            .map_err(db_error)?;
        Self::initialize(db, seed, path.parent())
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
        let db = Database::builder()
            .create_with_backend(redb::backends::InMemoryBackend::new())
            .map_err(db_error)?;
        Self::initialize(db, None, None)
    }

    fn initialize(db: Database, seed: Option<&Path>, directory: Option<&Path>) -> Result<Self> {
        let tx = db.begin_write().map_err(db_error)?;
        let schemas = &*SCHEMAS;
        let names = tx
            .list_tables()
            .map_err(db_error)?
            .map(|t| t.name().to_owned())
            .collect::<HashSet<_>>();
        let mut initial = if names.is_empty() {
            let source = if let Some(file) = seed {
                serde_json::from_slice(&std::fs::read(file)?)?
            } else {
                Self::initial(directory.is_none())?
            };
            let Value::Object(map) = source else {
                return Err(ApiError::bad("Expected a bootstrap document."));
            };
            Some(map)
        } else {
            let expected = [
                COLLECTIONS.name(),
                documents::TASKS.name(),
                documents::ACTIONS.name(),
                documents::ACTION_IDS.name(),
            ];
            if names.len() != expected.len() || expected.iter().any(|&n| !names.contains(n)) {
                return Err(ApiError::bad("Unexpected workspace database tables."));
            }
            None
        };
        let mut positions = Vec::new();
        let mut table = tx.open_table(COLLECTIONS).map_err(db_error)?;
        let mut data = Collections::new();
        for (name, schema) in schemas {
            let records = if let Some(input) = initial.as_mut() {
                input
                    .remove(name)
                    .ok_or(ApiError::bad("Missing bootstrap collection."))?
            } else if is_document(name) {
                documents::load(&tx, name, &mut positions)?
            } else {
                let bytes = table
                    .get(name.as_str())
                    .map_err(db_error)?
                    .ok_or(ApiError::bad("Missing collection."))?;
                serde_json::from_slice(bytes.value())?
            };
            if !is_document(name) {
                validate(schema, name, &records)?;
            }
            let Value::Array(items) = records else {
                return Err(ApiError::bad("Expected a collection array."));
            };
            if name == "tasks" || (initial.is_none() && name == "actions") {
                for item in &items {
                    documents::validate(name, item)?;
                }
            }
            data.insert(name.clone(), items.into());
        }
        if initial.as_ref().is_some_and(|m| !m.is_empty()) {
            return Err(ApiError::bad("Unknown bootstrap collections."));
        }
        for &name in PRIVATE {
            let records = if initial.is_some() {
                Vec::new()
            } else {
                let bytes = table
                    .get(name)
                    .map_err(db_error)?
                    .ok_or(ApiError::bad("Missing private collection."))?;
                serde_json::from_slice::<Vec<Value>>(bytes.value())?
            };
            data.insert(name.to_owned(), records.into());
        }
        if initial.is_some() {
            crate::readiness::refresh(&mut data, None);
            for (name, items) in data.iter().filter(|(n, _)| !is_document(n)) {
                table
                    .insert(name.as_str(), serde_json::to_vec(items)?.as_slice())
                    .map_err(db_error)?;
            }
        }
        if table.len().map_err(db_error)? != (data.len() - 2) as u64 {
            return Err(ApiError::bad("Unexpected database collections."));
        }
        drop(table);
        let tasks = Arc::new(TaskIndex::new(&data["tasks"])?);
        if initial.is_some() {
            documents::append_actions(&tx, &data["actions"], &Rows::default())?;
            positions = documents::save_tasks(&tx, &data["tasks"], &tasks, None, &[])?
                .ok_or(ApiError::Internal)?;
            tx.commit().map_err(db_error)?;
        } else {
            tx.abort().map_err(db_error)?;
        }
        rows(&mut data, "tasks").index_tasks(&tasks);
        Ok(Self {
            directory: directory.map(Path::to_owned),
            db,
            positions: Mutex::new(positions),
            edits: Default::default(),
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
        let mut positions = self.positions.lock()?;
        let schemas = &*SCHEMAS;
        let old = self.read()?;
        let mut data = old.data.clone();
        let item = change(&mut data)?;
        crate::readiness::refresh(&mut data, Some(&old.data));
        crate::tasks::protect_completion(&old.data, &data)?;
        // Replays can return an existing receipt without touching durable state or caches.
        if data.iter().all(|(name, rows)| rows.same(&old.data[name])) {
            return Ok(item);
        }
        let tx = self.db.begin_write().map_err(db_error)?;
        for (name, items) in &mut data {
            if name == "tasks" || items.same(&old.data[name]) {
                continue;
            }
            if name == "actions" {
                documents::append_actions(&tx, items, &old.data[name])?;
                continue;
            }
            if !is_private(name) {
                let value = Value::Array(std::mem::take(items).into_values());
                validate(&schemas[name], name, &value)?;
                let Value::Array(records) = value else {
                    return Err(ApiError::Internal);
                };
                *items = records.into();
            }
            tx.open_table(COLLECTIONS)
                .map_err(db_error)?
                .insert(name.as_str(), serde_json::to_vec(items)?.as_slice())
                .map_err(db_error)?;
        }
        enum PositionChange {
            None,
            Remove(usize),
            Append(u64),
            Replace(Vec<u64>),
        }
        let mut updated = PositionChange::None;
        let items = &data["tasks"];
        let prior = &old.data["tasks"];
        let tasks = if items.same(prior) {
            old.tasks.clone()
        } else if let Some(i) = items.single_removal(prior) {
            tx.open_table(documents::TASKS)
                .map_err(db_error)?
                .remove(positions[i])
                .map_err(db_error)?;
            updated = PositionChange::Remove(i);
            Arc::new(old.tasks.without(i))
        } else if items.single_append(prior) {
            let index = Arc::new(old.tasks.appended(items)?);
            let i = prior.len();
            documents::validate("tasks", &items[i])?;
            let key = positions.last().map_or(0, |n| n + 1);
            tx.open_table(documents::TASKS)
                .map_err(db_error)?
                .insert(key, index.encoded_at(i).ok_or(ApiError::Internal)?)
                .map_err(db_error)?;
            updated = PositionChange::Append(key);
            index
        } else {
            let index = Arc::new(TaskIndex::build(items, Some((prior, &old.tasks)))?);
            if let Some(keys) =
                documents::save_tasks(&tx, items, &index, Some((prior, &old.tasks)), &positions)?
            {
                updated = PositionChange::Replace(keys);
            }
            index
        };
        rows(&mut data, "tasks").index_tasks(&tasks);
        // Keep the position map locked through durable commit and publication.
        tx.commit().map_err(db_error)?;
        match updated {
            PositionChange::None => {}
            PositionChange::Remove(i) => {
                positions.remove(i);
            }
            PositionChange::Append(key) => positions.push(key),
            PositionChange::Replace(keys) => *positions = keys,
        }
        let pages = old.pages.after_edit(&old.data, &data);
        let mut published = self.current.write().unwrap_or_else(|e| e.into_inner());
        *published = Arc::new(Workspace {
            data,
            tasks,
            pages,
            cache: Default::default(),
        });
        Ok(item)
    }
}
