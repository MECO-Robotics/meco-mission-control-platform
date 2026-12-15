// Published snapshots share both the row order and each JSON document. A draft
// copies the pointer list on its first write and detaches only the edited rows.
use serde::{Serialize, Serializer};
use serde_json::Value;
use std::{
    collections::HashMap,
    ops::{Index, IndexMut},
    sync::Arc,
};

type RowIter<'a> = std::iter::Map<std::slice::Iter<'a, Arc<Value>>, fn(&Arc<Value>) -> &Value>;

#[derive(Clone, Default, Debug)]
pub(crate) struct Rows {
    values: Arc<Vec<Arc<Value>>>,
    positions: Option<Arc<HashMap<String, usize>>>,
}
impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

impl From<Vec<Value>> for Rows {
    fn from(values: Vec<Value>) -> Self {
        Self {
            values: Arc::new(values.into_iter().map(Arc::new).collect()),
            positions: None,
        }
    }
}

impl Serialize for Rows {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.iter())
    }
}

impl Index<usize> for Rows {
    type Output = Value;
    fn index(&self, i: usize) -> &Value {
        &self.values[i]
    }
}
impl IndexMut<usize> for Rows {
    fn index_mut(&mut self, i: usize) -> &mut Value {
        Arc::make_mut(&mut Arc::make_mut(&mut self.values)[i])
    }
}
impl Rows {
    pub(super) fn index_tasks(&mut self, index: &super::TaskIndex) {
        self.positions = Some(index.positions());
    }
    pub fn has_index(&self) -> bool {
        self.positions.is_some()
    }
    // Drafts share the last published index. Deletions or moves can shift a row.
    pub fn position(&self, id: &str) -> Option<usize> {
        self.positions
            .as_ref()
            .and_then(|map| map.get(id).copied())
            .filter(|&i| self.values.get(i).is_some_and(|row| row["id"] == id))
            .or_else(|| self.iter().position(|row| row["id"] == id))
    }
    pub fn single_append(&self, prior: &Self) -> bool {
        self.len() == prior.len() + 1 && (0..prior.len()).all(|i| self.unchanged(prior, i))
    }
    // Pointer identity proves that the surviving documents were neither edited nor reordered.
    pub fn single_removal(&self, prior: &Self) -> Option<usize> {
        if self.len() + 1 != prior.len() {
            return None;
        }
        let removed = (0..self.len())
            .find(|&i| !self.unchanged(prior, i))
            .unwrap_or(self.len());
        (removed..self.len())
            .all(|i| self.same_row(i, prior, i + 1))
            .then_some(removed)
    }
    pub fn same_row(&self, i: usize, prior: &Self, j: usize) -> bool {
        Arc::ptr_eq(&self.values[i], &prior.values[j])
    }
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.values, &other.values)
    }
    pub fn unchanged(&self, other: &Self, i: usize) -> bool {
        other
            .values
            .get(i)
            .is_some_and(|r| Arc::ptr_eq(&self.values[i], r))
    }
    pub fn ends_with(&self, previous: &Self) -> bool {
        self.len() >= previous.len()
            && self
                .values
                .iter()
                .rev()
                .zip(previous.values.iter().rev())
                .all(|(a, b)| Arc::ptr_eq(a, b))
    }
    pub fn first(&self) -> Option<&Value> {
        self.iter().next()
    }
    #[cfg(test)]
    pub fn last_mut(&mut self) -> Option<&mut Value> {
        self.iter_mut().next_back()
    }
    pub fn extend(&mut self, values: impl IntoIterator<Item = Value>) {
        Arc::make_mut(&mut self.values).extend(values.into_iter().map(Arc::new))
    }
    pub fn fields_changed(&self, prior: &Self, keys: &[&str]) -> bool {
        !self.same(prior)
            && (self.len() != prior.len()
                || self.iter().enumerate().any(|(i, r)| {
                    !self.unchanged(prior, i) && keys.iter().any(|k| r[*k] != prior[i][*k])
                }))
    }
    pub fn len(&self) -> usize {
        self.values.len()
    }
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
    pub fn iter(&self) -> RowIter<'_> {
        self.values.iter().map(Arc::as_ref)
    }
    pub fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut Value> {
        Arc::make_mut(&mut self.values)
            .iter_mut()
            .map(Arc::make_mut)
    }
    pub fn retain(&mut self, test: impl Fn(&Value) -> bool) {
        if self.iter().any(|row| !test(row)) {
            self.positions = None;
            Arc::make_mut(&mut self.values).retain(|v| test(v));
        }
    }
    pub fn push(&mut self, value: Value) {
        Arc::make_mut(&mut self.values).push(Arc::new(value))
    }
    pub fn insert(&mut self, i: usize, value: Value) {
        self.positions = None;
        Arc::make_mut(&mut self.values).insert(i, Arc::new(value))
    }
    pub fn remove(&mut self, i: usize) -> Value {
        self.positions = None;
        Arc::unwrap_or_clone(Arc::make_mut(&mut self.values).remove(i))
    }
    pub fn into_values(self) -> Vec<Value> {
        Arc::unwrap_or_clone(self.values)
            .into_iter()
            .map(Arc::unwrap_or_clone)
            .collect()
    }
    #[cfg(test)]
    pub fn swap(&mut self, i: usize, j: usize) {
        self.positions = None;
        Arc::make_mut(&mut self.values).swap(i, j)
    }
    #[cfg(test)]
    pub fn clear(&mut self) {
        *self = Self::default()
    }
    #[cfg(test)]
    pub fn pop(&mut self) -> Option<Value> {
        self.positions = None;
        Arc::make_mut(&mut self.values)
            .pop()
            .map(Arc::unwrap_or_clone)
    }
}
