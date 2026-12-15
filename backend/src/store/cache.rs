use crate::{ApiError, Page, Result, scope::Selection};
use axum::body::Bytes;
use std::{collections::VecDeque, sync::Mutex};

pub(crate) type PageCache = ResponseCache<(&'static str, Selection, Page), 16, { 4 * 1024 * 1024 }>;

pub(crate) struct ResponseCache<K, const ENTRIES: usize, const BYTES: usize>(
    Mutex<VecDeque<(K, Bytes)>>,
);

impl<K, const ENTRIES: usize, const BYTES: usize> Default for ResponseCache<K, ENTRIES, BYTES> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq, const ENTRIES: usize, const BYTES: usize> ResponseCache<K, ENTRIES, BYTES> {
    pub(crate) fn get_or_try_insert_with(
        &self,
        key: K,
        encode: impl FnOnce(&K) -> Result<Vec<u8>>,
    ) -> Result<Bytes> {
        {
            let mut entries = self.0.lock()?;
            if let Some(i) = entries.iter().position(|(k, _)| *k == key) {
                let (_, body) = entries.remove(i).ok_or(ApiError::Internal)?;
                entries.push_back((key, body.clone()));
                return Ok(body);
            }
        }
        // Encode outside the lock so an expensive miss cannot stall other readers.
        let body = Bytes::from(encode(&key)?.into_boxed_slice());
        if ENTRIES > 0 && body.len() <= BYTES {
            let mut entries = self.0.lock()?;
            entries.retain(|(k, _)| *k != key);
            while entries.len() >= ENTRIES
                || entries.iter().map(|(_, v)| v.len()).sum::<usize>() + body.len() > BYTES
            {
                entries.pop_front();
            }
            entries.push_back((key, body.clone()));
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_responses_survive_eviction_and_oversized_bodies_are_not_cached() {
        let cache = ResponseCache::<u8, 2, 4>::default();
        let read = |key, bytes| {
            cache
                .get_or_try_insert_with(key, |_| Ok(vec![0; bytes]))
                .unwrap()
                .len()
        };
        assert_eq!(read(1, 2), 2);
        assert_eq!(read(2, 1), 1);
        assert_eq!(read(1, 0), 2);
        assert_eq!(read(3, 1), 1);
        assert_eq!(read(1, 0), 2);
        assert_eq!(read(4, 5), 5);
        assert_eq!(read(1, 0), 2);
        assert_eq!(read(4, 3), 3);
        assert_eq!(read(1, 1), 1);
    }
}
