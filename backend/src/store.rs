use crate::{
    ApiError, Result,
    commands::Command,
    scope::{Selection, TaskIndex},
};
use axum::body::Bytes;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::Path,
    sync::{Arc, Mutex, RwLock},
};

pub(crate) type Collections = BTreeMap<String, Arc<Vec<Value>>>;
const CONTRACT: &str = include_str!("../../contracts/platform/bootstrap/v1/contract.json");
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
    pub fn open(path: &Path, seed: Option<&Path>) -> Result<Self> {
        let mut db = Connection::open(path)?;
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
            let source = if let Some(file) = seed {
                serde_json::from_slice(&std::fs::read(file)?)?
            } else {
                Value::Object(schemas.keys().map(|k| (k.clone(), json!([]))).collect())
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
                let collection = input
                    .remove(name)
                    .ok_or(ApiError::bad("Missing bootstrap collection."))?;
                tx.execute(
                    "INSERT INTO collections VALUES (?1,?2)",
                    (name, serde_json::to_vec(&collection)?),
                )?;
                collection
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
        if initial.is_some_and(|m| !m.is_empty()) {
            return Err(ApiError::bad("Unknown bootstrap collections."));
        }
        let tasks = Arc::new(TaskIndex::new(&data["tasks"])?);
        tx.commit()?;
        Ok(Self {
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

    pub fn execute(&self, cmd: Command) -> Result<Value> {
        let mut writer = self.writer.lock()?;
        let Writer { db, schemas } = &mut *writer;
        let old = self.read()?;
        let mut data = old.data.clone();
        let item = cmd.apply(&mut data)?;
        let tx = db.transaction()?;
        for (name, items) in &mut data {
            if Arc::ptr_eq(items, &old.data[name]) {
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
        // Planning commands cannot mutate task records.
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
