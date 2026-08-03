//! Microbenchmarks for small SQL create/insert/select loops.

#![allow(missing_docs)]

use chronicle_db::Database;
use chronicle_test_support::temp_db_dir;
use criterion::{black_box, criterion_group, criterion_main, Criterion};

fn insert_and_select(c: &mut Criterion) {
    c.bench_function("insert_100_select_count", |b| {
        b.iter(|| {
            let tmp = temp_db_dir();
            let path = tmp.db_path("bench.cdb");
            let mut db = Database::open(&path).expect("open");
            db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL);")
                .expect("create");
            for i in 0..100 {
                db.execute(&format!("INSERT INTO t VALUES ({i}, 'n{i}');"))
                    .expect("insert");
            }
            let result = db.query("SELECT COUNT(*) FROM t;").expect("count");
            black_box(result.rows.len());
        });
    });
}

criterion_group!(benches, insert_and_select);
criterion_main!(benches);
