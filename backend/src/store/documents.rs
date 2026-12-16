use super::{ApiError, Result, Rows, TaskIndex, Value};
use crate::{db_error, scope::id};
use redb::{ReadableTable, ReadableTableMetadata, TableDefinition, WriteTransaction};

pub(super) const TASKS: TableDefinition<u64, &[u8]> = TableDefinition::new("tasks");
pub(super) const ACTIONS: TableDefinition<u64, &[u8]> = TableDefinition::new("actions");
pub(super) const ACTION_IDS: TableDefinition<&str, u64> = TableDefinition::new("action_ids");

// Keys are stable insertion positions. Deleting a task never renumbers later rows.
pub(super) fn load(tx: &WriteTransaction, name: &str, positions: &mut Vec<u64>) -> Result<Value> {
    let audit = name == "actions";
    let table = tx
        .open_table(if audit { ACTIONS } else { TASKS })
        .map_err(db_error)?;
    let len = table.len().map_err(db_error)?;
    let ids = if audit {
        let ids = tx.open_table(ACTION_IDS).map_err(db_error)?;
        if ids.len().map_err(db_error)? != len {
            return Err(ApiError::bad("Missing audit index entries."));
        }
        Some(ids)
    } else {
        None
    };
    let mut records = Vec::with_capacity(len as usize);
    for row in table.iter().map_err(db_error)? {
        let (key, bytes) = row.map_err(db_error)?;
        let record = serde_json::from_slice(bytes.value())?;
        if let Some(ids) = &ids {
            if key.value() != records.len() as u64
                || ids.get(id(&record)).map_err(db_error)?.map(|v| v.value()) != Some(key.value())
            {
                return Err(ApiError::bad("Mismatched audit entry."));
            }
        } else {
            positions.push(key.value());
        }
        records.push(record);
    }
    if audit {
        records.reverse();
    }
    Ok(Value::Array(records))
}

pub(super) fn validate(name: &str, item: &Value) -> Result<()> {
    if id(item).trim().is_empty() || !super::SCHEMAS[name].is_valid(item) {
        return Err(ApiError::bad("Invalid workspace document."));
    }
    Ok(())
}

pub(super) fn append_actions(tx: &WriteTransaction, actions: &Rows, previous: &Rows) -> Result<()> {
    if !actions.ends_with(previous) {
        return Err(ApiError::bad("Existing audit entries are immutable."));
    }
    let mut rows = tx.open_table(ACTIONS).map_err(db_error)?;
    let mut ids = tx.open_table(ACTION_IDS).map_err(db_error)?;
    for i in previous.len()..actions.len() {
        let action = &actions[actions.len() - 1 - i];
        validate("actions", action)?;
        if ids
            .insert(id(action), i as u64)
            .map_err(db_error)?
            .is_some()
        {
            return Err(ApiError::bad("Duplicate audit ID."));
        }
        rows.insert(i as u64, serde_json::to_vec(action)?.as_slice())
            .map_err(db_error)?;
    }
    Ok(())
}

pub(super) fn save_tasks(
    tx: &WriteTransaction,
    tasks: &Rows,
    index: &TaskIndex,
    previous: Option<(&Rows, &TaskIndex)>,
    positions: &[u64],
) -> Result<Option<Vec<u64>>> {
    let mut table = tx.open_table(TASKS).map_err(db_error)?;
    if let Some((prior, old)) = previous
        && tasks.len() == prior.len()
        && index.same_layout(old)
    {
        for i in tasks.changed_indices(prior) {
            validate("tasks", &tasks[i])?;
            table
                .insert(positions[i], index.encoded_at(i).ok_or(ApiError::Internal)?)
                .map_err(db_error)?;
        }
        return Ok(None);
    }
    let previous = previous.map(|(_, index)| index);
    let mut updated = Vec::with_capacity(tasks.len());
    let mut next = positions.last().map_or(0, |n| n + 1);
    let mut last = None;
    if let Some(old) = previous {
        for removed in old.ids().filter(|key| index.position(key).is_none()) {
            let i = old.position(removed).ok_or(ApiError::Internal)?;
            table.remove(positions[i]).map_err(db_error)?;
        }
    }
    for (i, task) in tasks.iter().enumerate() {
        let original = previous.and_then(|old| old.position(id(task)));
        let position = original.map(|j| positions[j]);
        // Moving a row behind a later key only requires re-appending that row.
        let key = match position {
            Some(p) if last.is_none_or(|k| p > k) => p,
            _ => {
                if let Some(p) = position {
                    table.remove(p).map_err(db_error)?;
                }
                next += 1;
                next - 1
            }
        };
        last = Some(key);
        updated.push(key);
        let bytes = index.encoded_at(i).ok_or(ApiError::Internal)?;
        if position == Some(key)
            && original
                .and_then(|j| previous?.encoded_at(j))
                .is_some_and(|prior| std::ptr::eq(prior, bytes) || prior == bytes)
        {
            continue;
        }
        validate("tasks", task)?;
        table.insert(key, bytes).map_err(db_error)?;
    }
    Ok(Some(updated))
}
