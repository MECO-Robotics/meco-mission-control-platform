// Published snapshots share both the row order and each JSON document. A draft
// detaches only the edited leaves of the persistent vector.
use imbl::Vector;
use serde::{Serialize, Serializer};
use serde_json::Value;
use std::{
    collections::HashMap,
    ops::{Index, IndexMut},
    sync::{Arc, OnceLock},
};

// Serial numbers are allocated per primary subsystem. Keep counts because
// several tasks in a seed can legally share the same visible serial.
#[derive(Clone, Default, Debug)]
struct Serials(HashMap<Option<String>, imbl::OrdMap<u64, usize>>);

impl Serials {
    fn add(&mut self, task: &Value) {
        if let Some(n) = task["serialNumber"].as_u64() {
            let numbers = self
                .0
                .entry(task["subsystemIds"][0].as_str().map(str::to_owned))
                .or_default();
            *numbers.entry(n).or_default() += 1;
        }
    }
    fn remove(&mut self, task: &Value) {
        if let Some(n) = task["serialNumber"].as_u64() {
            let key = task["subsystemIds"][0].as_str().map(str::to_owned);
            let numbers = self.0.get_mut(&key).expect("indexed task subsystem");
            let count = numbers.get_mut(&n).expect("indexed task serial");
            *count -= 1;
            if *count == 0 {
                numbers.remove(&n);
            }
        }
    }
}

#[derive(Clone, Default, Debug)]
pub(crate) struct Rows {
    values: Arc<Vector<Arc<Value>>>,
    positions: Option<Arc<crate::scope::TaskPositions>>,
    // Only published tasks have a serial cache. Insertions and removals update it,
    // arbitrary draft edits invalidate it until the next publication.
    serials: Option<Arc<OnceLock<Serials>>>,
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
            serials: None,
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
        self.serials = None;
        Arc::make_mut(&mut Arc::make_mut(&mut self.values)[i])
    }
}
impl Rows {
    pub(super) fn index_tasks(&mut self, index: &super::TaskIndex) {
        self.positions = Some(index.positions());
        self.serials.get_or_insert_with(Default::default);
    }
    pub fn has_index(&self) -> bool {
        self.positions.is_some()
    }
    // Drafts share the last published index. Deletions or moves can shift a row.
    pub fn position(&self, id: &str) -> Option<usize> {
        self.positions
            .as_ref()
            .and_then(|map| map.position(id))
            .filter(|&i| self.values.get(i).is_some_and(|row| row["id"] == id))
            .or_else(|| self.iter().position(|row| row["id"] == id))
    }
    pub fn single_append(&self, prior: &Self) -> bool {
        self.len() == prior.len() + 1 && self.changed_indices(prior).next() == Some(prior.len())
    }
    // Pointer identity proves that the surviving documents were neither edited nor reordered.
    pub fn single_removal(&self, prior: &Self) -> Option<usize> {
        if self.len() + 1 != prior.len() {
            return None;
        }
        let removed = self.changed_indices(prior).next().unwrap_or(self.len());
        self.values
            .iter()
            .rev()
            .zip(prior.values.iter().rev())
            .take(self.len() - removed)
            .all(|(a, b)| Arc::ptr_eq(a, b))
            .then_some(removed)
    }
    pub(crate) fn next_serial(&self, subsystem: &Value) -> u64 {
        let key = subsystem.as_str().map(str::to_owned);
        let max = if let Some(cache) = &self.serials {
            let serials = cache.get_or_init(|| {
                let mut serials = Serials::default();
                for row in self.iter() {
                    serials.add(row)
                }
                serials
            });
            serials
                .0
                .get(&key)
                .and_then(|m| m.get_max())
                .map(|&(n, _)| n)
        } else {
            self.iter()
                .filter(|t| t["subsystemIds"][0] == *subsystem)
                .filter_map(|t| t["serialNumber"].as_u64())
                .max()
        };
        max.unwrap_or_default().saturating_add(1)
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
        self.serials = None;
        Arc::make_mut(&mut self.values).extend(values.into_iter().map(Arc::new))
    }
    // Unmodified vector leaves share their backing storage. A shift can
    // change leaf boundaries, so compare positions in that case.
    pub(crate) fn changed_indices<'a>(
        &'a self,
        prior: &'a Self,
    ) -> impl Iterator<Item = usize> + 'a {
        let mut old = prior.values.focus();
        let mut start = 0;
        self.values.leaves().flat_map(move |leaf| {
            let i = start;
            start += leaf.len();
            let shared = i < prior.len() && {
                let (range, previous) = old.chunk_at(i);
                range.start == i && std::ptr::eq(leaf, previous)
            };
            (i..if shared { i } else { start }).filter(move |&j| !self.unchanged(prior, j))
        })
    }
    pub fn fields_changed(&self, prior: &Self, keys: &[&str]) -> bool {
        !self.same(prior)
            && (self.len() != prior.len()
                || self
                    .changed_indices(prior)
                    .any(|i| keys.iter().any(|k| self[i][*k] != prior[i][*k])))
    }
    pub fn len(&self) -> usize {
        self.values.len()
    }
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Value> + ExactSizeIterator + Clone {
        self.values.iter().map(Arc::as_ref)
    }
    pub fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut Value> {
        self.serials = None;
        Arc::make_mut(&mut self.values)
            .iter_mut()
            .map(Arc::make_mut)
    }
    pub fn retain(&mut self, test: impl Fn(&Value) -> bool) {
        if self.iter().any(|row| !test(row)) {
            self.positions = None;
            self.serials = None;
            Arc::make_mut(&mut self.values).retain(|v| test(v));
        }
    }
    fn warm_serials(&mut self) -> Option<&mut Serials> {
        Arc::make_mut(self.serials.as_mut()?).get_mut()
    }
    pub fn replace(&mut self, i: usize, value: Value) {
        if self.serials.is_some()
            && (self[i]["serialNumber"] != value["serialNumber"]
                || self[i]["subsystemIds"][0] != value["subsystemIds"][0])
        {
            let old = self.values[i].clone();
            if let Some(cache) = self.warm_serials() {
                cache.remove(&old);
                cache.add(&value);
            }
        }
        Arc::make_mut(&mut self.values)[i] = Arc::new(value);
    }
    pub fn push(&mut self, value: Value) {
        if let Some(cache) = self.warm_serials() {
            cache.add(&value)
        }
        Arc::make_mut(&mut self.values).push_back(Arc::new(value))
    }
    pub fn insert(&mut self, i: usize, value: Value) {
        self.positions = None;
        self.serials = None;
        Arc::make_mut(&mut self.values).insert(i, Arc::new(value))
    }
    pub fn remove(&mut self, i: usize) -> Value {
        self.positions = None;
        let old = Arc::make_mut(&mut self.values).remove(i);
        if let Some(cache) = self.warm_serials() {
            cache.remove(&old)
        }
        Arc::unwrap_or_clone(old)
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
        self.serials = None;
        Arc::make_mut(&mut self.values).swap(i, j)
    }
    #[cfg(test)]
    pub fn clear(&mut self) {
        *self = Self::default()
    }
    #[cfg(test)]
    pub fn pop(&mut self) -> Option<Value> {
        self.positions = None;
        self.serials = None;
        Arc::make_mut(&mut self.values)
            .pop_back()
            .map(Arc::unwrap_or_clone)
    }
}

#[test]
fn changed_indices_follow_edits_and_shifted_leaves() {
    let prior = Rows::from((0..4096).map(Value::from).collect::<Vec<_>>());
    let mut draft = prior.clone();
    draft[0] = Value::Null;
    draft[1300] = Value::Null;
    draft[4095] = Value::Null;
    assert_eq!(
        draft.changed_indices(&prior).collect::<Vec<_>>(),
        [0, 1300, 4095]
    );
    draft.remove(99);
    draft.insert(800, Value::Null);
    let expected: Vec<_> = (0..draft.len()).filter(|&i| draft[i] != prior[i]).collect();
    assert_eq!(draft.changed_indices(&prior).collect::<Vec<_>>(), expected);
}

#[test]
fn serial_maxima_follow_appends_moves_and_deletions_without_mutating_snapshots() {
    use serde_json::json;
    let a = json!("a");
    let b = json!("b");
    let mut tasks = Rows::from(vec![
        json!({"id":"first","subsystemIds":["a"],"serialNumber":8}),
        json!({"id":"second","subsystemIds":[],"serialNumber":4}),
    ]);
    let index = super::TaskIndex::new(&tasks).unwrap();
    tasks.index_tasks(&index);
    assert_eq!(tasks.next_serial(&a), 9);
    assert_eq!(tasks.next_serial(&Value::Null), 5);
    let mut draft = tasks.clone();
    draft.push(json!({"id":"third","subsystemIds":["a"],"serialNumber":9}));
    assert_eq!(draft.next_serial(&a), 10);
    assert_eq!(tasks.next_serial(&a), 9);
    draft.push(json!({"id":"duplicate","subsystemIds":["a"],"serialNumber":9}));
    draft.remove(3);
    assert_eq!(draft.next_serial(&a), 10);
    draft.replace(
        2,
        json!({"id":"third","subsystemIds":["b"],"serialNumber":9}),
    );
    assert_eq!(draft.next_serial(&a), 9);
    assert_eq!(draft.next_serial(&b), 10);
    draft.index_tasks(&super::TaskIndex::new(&draft).unwrap());
    assert_eq!(draft.next_serial(&b), 10);
    draft.remove(2);
    assert_eq!(draft.next_serial(&b), 1);
}

#[test]
fn single_removal_rejects_an_extra_change_on_either_side_of_the_gap() {
    let prior = Rows::from((0..4096).map(Value::from).collect::<Vec<_>>());
    for i in [0, 1, 512, 2077, 4095] {
        let mut draft = prior.clone();
        draft.remove(i);
        assert_eq!(draft.single_removal(&prior), Some(i));
        for j in [0, 4094] {
            let mut modified = draft.clone();
            modified[j] = Value::Null;
            assert_eq!(modified.single_removal(&prior), None);
        }
    }
}
