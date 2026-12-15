use super::{ApiError, Result, TaskIndex, Value};
use crate::scope::id;
use jsonschema::Validator;
use rusqlite::Transaction;

// Task deletions leave gaps in insertion order. Audit entries are append-only and contiguous.
pub(super) fn load(tx: &Transaction<'_>, name: &str) -> Result<Value> {
    let mut stmt = tx.prepare(match name {
        "tasks" => "SELECT position, body, id FROM task_rows ORDER BY position",
        "actions" => "SELECT position, body, id FROM action_rows ORDER BY position",
        _ => return Err(ApiError::Internal),
    })?;
    let mut rows = stmt.query([])?;
    let mut records = Vec::new();
    while let Some(row) = rows.next()? {
        if name == "actions" && row.get::<_, i64>(0)? != records.len() as i64 {
            return Err(ApiError::bad("Missing workspace row."));
        }
        let record =
            serde_json::from_slice(row.get_ref(1)?.as_blob().map_err(|_| ApiError::Internal)?)?;
        if row.get_ref(2)?.as_str().map_err(|_| ApiError::Internal)? != id(&record) {
            return Err(ApiError::bad("Mismatched workspace row ID."));
        }
        records.push(record);
    }
    if name == "actions" {
        records.reverse();
    }
    Ok(Value::Array(records))
}

pub(super) fn create(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE task_rows(position INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, body BLOB NOT NULL);
         CREATE TABLE action_rows(position INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, body BLOB NOT NULL);
         DELETE FROM collections WHERE name IN ('tasks','actions');
         PRAGMA user_version=1;",
    )?;
    Ok(())
}

pub(super) fn validate_action(schema: &Validator, action: &Value) -> Result<()> {
    if id(action).trim().is_empty() || !schema.is_valid(action) {
        return Err(ApiError::bad("Invalid audit entry."));
    }
    Ok(())
}

pub(super) fn append_actions(
    tx: &Transaction<'_>,
    actions: &super::Rows,
    previous: &super::Rows,
    schema: &Validator,
) -> Result<()> {
    if !actions.ends_with(previous) {
        return Err(ApiError::bad("Existing audit entries are immutable."));
    }
    let mut add = tx.prepare("INSERT INTO action_rows(position,id,body) VALUES (?1,?2,?3)")?;
    for (position, action) in actions.iter().rev().enumerate().skip(previous.len()) {
        validate_action(schema, action)?;
        add.execute((position as i64, id(action), serde_json::to_vec(action)?))?;
    }
    Ok(())
}

pub(super) fn validate_task(schema: &Validator, task: &Value) -> Result<()> {
    if !schema.is_valid(task) {
        return Err(ApiError::bad("Task violates the workspace contract."));
    }
    Ok(())
}

pub(super) fn remove_task(tx: &Transaction<'_>, task: &Value) -> Result<()> {
    if tx.execute("DELETE FROM task_rows WHERE id=?1", [id(task)])? != 1 {
        return Err(ApiError::Internal);
    }
    Ok(())
}

pub(super) fn append_task(
    tx: &Transaction<'_>,
    task: &Value,
    body: &[u8],
    schema: &Validator,
) -> Result<()> {
    validate_task(schema, task)?;
    tx.execute(
        "INSERT INTO task_rows(id,body) VALUES (?1,?2)",
        (id(task), body),
    )?;
    Ok(())
}

// Existing IDs must stay in relative order, with new IDs appended after them.
fn retains_order(tasks: &super::Rows, old: &TaskIndex) -> bool {
    let mut next = 0;
    for task in tasks.iter() {
        match old.position(id(task)) {
            Some(position) if position >= next => next = position + 1,
            Some(_) => return false,
            None => next = usize::MAX,
        }
    }
    true
}

pub(super) fn save_tasks(
    tx: &Transaction<'_>,
    tasks: &super::Rows,
    index: &TaskIndex,
    previous: Option<&TaskIndex>,
    schema: &Validator,
) -> Result<()> {
    let same_layout = previous.is_some_and(|old| index.same_layout(old));
    let mut rebuild = previous.is_none();
    if let Some(old) = previous.filter(|_| !same_layout) {
        if retains_order(tasks, old) {
            let mut delete = tx.prepare("DELETE FROM task_rows WHERE id=?1")?;
            for removed in old.ids().filter(|key| index.position(key).is_none()) {
                delete.execute([removed])?;
            }
        } else {
            tx.execute("DELETE FROM task_rows", [])?;
            rebuild = true;
        }
    }

    // SQLite assigns appended rows a new integer key. Updates keep the original key.
    let mut put = tx.prepare(
        "INSERT INTO task_rows(position,id,body) VALUES (?1,?2,?3)
         ON CONFLICT(id) DO UPDATE SET body=excluded.body",
    )?;
    for (position, task) in tasks.iter().enumerate() {
        let bytes = index.encoded_at(position).ok_or(ApiError::Internal)?;
        if let Some(old) = previous {
            let original = if same_layout {
                Some(position)
            } else {
                old.position(id(task))
            };
            if !rebuild
                && original
                    .and_then(|i| old.encoded_at(i))
                    .is_some_and(|prior| std::ptr::eq(prior, bytes) || prior == bytes)
            {
                continue;
            }
            validate_task(schema, task)?;
        }
        put.execute((rebuild.then_some(position as i64), id(task), bytes))?;
    }
    Ok(())
}

#[test]
fn deleting_a_task_keeps_other_rows_and_their_order() {
    use super::Rows;
    use serde_json::json;

    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch("CREATE TABLE collections(name TEXT)")
        .unwrap();
    create(&tx).unwrap();
    let schema = jsonschema::validator_for(&Value::Bool(true)).unwrap();
    let mut tasks = Rows::from(vec![
        json!({"id":"a"}),
        json!({"id":"b"}),
        json!({"id":"c"}),
    ]);
    let original = TaskIndex::new(&tasks).unwrap();
    save_tasks(&tx, &tasks, &original, None, &schema).unwrap();

    let before = tx.total_changes();
    tasks.remove(0);
    let shifted = TaskIndex::new(&tasks).unwrap();
    save_tasks(&tx, &tasks, &shifted, Some(&original), &schema).unwrap();
    assert_eq!(tx.total_changes() - before, 1);
    tasks[0]["title"] = json!("Changed after deletion");
    tasks.push(json!({"id":"d"}));
    let appended = TaskIndex::new(&tasks).unwrap();
    save_tasks(&tx, &tasks, &appended, Some(&shifted), &schema).unwrap();
    assert_eq!(tx.total_changes() - before, 3);
    assert_eq!(load(&tx, "tasks").unwrap(), json!(tasks));
}
