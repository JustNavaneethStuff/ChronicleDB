//! Disk-backed B+ tree indexes for ChronicleDB.
//!
//! Phase 7 provides unique (and non-unique) single-column indexes with leaf
//! splits, internal splits, equality lookup, and range scans. Pages use the
//! slotted layout with [`PageType::IndexLeaf`] / [`PageType::IndexInternal`].

#![forbid(unsafe_code)]

mod btree;
mod key;
mod node;

pub use btree::{create_empty_index, delete_key, insert_key, lookup_key, range_scan};
pub use key::{compare_encoded_keys, decode_key_prefix, encode_key};

/// Human-readable phase banner.
#[must_use]
pub fn phase_status() -> &'static str {
    "chronicle-index: Phase 7 B+ tree indexes"
}

#[cfg(test)]
mod tests {
    use chronicle_common::{RecordId, SlotId, Value};
    use chronicle_storage::{BufferPool, FileManager};
    use tempfile::TempDir;

    use super::*;

    fn open_pool() -> (TempDir, BufferPool) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("idx.cdb");
        let file = FileManager::create(&path, 256).unwrap();
        let pool = BufferPool::new(file, 32).unwrap();
        (dir, pool)
    }

    #[test]
    fn phase_status_is_set() {
        assert!(phase_status().contains("Phase 7"));
    }

    #[test]
    fn insert_lookup_and_range() {
        let (_dir, mut pool) = open_pool();
        let mut root = create_empty_index(&mut pool).unwrap();
        for i in [5_i64, 1, 9, 3, 7] {
            let rid = RecordId::new(
                chronicle_common::PageId(1),
                SlotId(u16::try_from(i).unwrap()),
            );
            root = insert_key(&mut pool, root, true, &Value::Integer(i), rid).unwrap();
        }
        let found = lookup_key(&mut pool, root, &Value::Integer(3))
            .unwrap()
            .unwrap();
        assert_eq!(found.slot_id.0, 3);

        let rows = range_scan(
            &mut pool,
            root,
            Some(&Value::Integer(3)),
            Some(&Value::Integer(7)),
        )
        .unwrap();
        let keys: Vec<i64> = rows
            .iter()
            .map(|(k, _)| match decode_key_prefix(k).unwrap() {
                Value::Integer(v) => v,
                _ => panic!("int"),
            })
            .collect();
        assert_eq!(keys, vec![3, 5, 7]);
    }

    #[test]
    fn unique_rejects_duplicates() {
        let (_dir, mut pool) = open_pool();
        let mut root = create_empty_index(&mut pool).unwrap();
        let rid = RecordId::new(chronicle_common::PageId(1), SlotId(0));
        root = insert_key(&mut pool, root, true, &Value::Integer(1), rid).unwrap();
        let err = insert_key(&mut pool, root, true, &Value::Integer(1), rid).unwrap_err();
        assert!(matches!(err, chronicle_common::Error::Constraint(_)));
    }

    #[test]
    fn splits_under_many_inserts() {
        let (_dir, mut pool) = open_pool();
        let mut root = create_empty_index(&mut pool).unwrap();
        for i in 0..40_i64 {
            let rid = RecordId::new(
                chronicle_common::PageId(2),
                SlotId(u16::try_from(i).unwrap()),
            );
            root = insert_key(&mut pool, root, true, &Value::Integer(i), rid).unwrap();
        }
        for i in 0..40_i64 {
            let found = lookup_key(&mut pool, root, &Value::Integer(i))
                .unwrap()
                .expect("present");
            assert_eq!(found.slot_id.0, u16::try_from(i).unwrap());
        }
        let all = range_scan(&mut pool, root, None, None).unwrap();
        assert_eq!(all.len(), 40);
    }

    #[test]
    fn delete_removes_key() {
        let (_dir, mut pool) = open_pool();
        let mut root = create_empty_index(&mut pool).unwrap();
        let rid = RecordId::new(chronicle_common::PageId(1), SlotId(1));
        root = insert_key(&mut pool, root, true, &Value::Text("a".into()), rid).unwrap();
        root = delete_key(&mut pool, root, true, &Value::Text("a".into()), rid).unwrap();
        assert!(lookup_key(&mut pool, root, &Value::Text("a".into()))
            .unwrap()
            .is_none());
    }
}
