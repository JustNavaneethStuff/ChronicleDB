//! Microbenchmarks for slotted page insert/get.

#![allow(missing_docs)]

use chronicle_common::PageId;
use chronicle_storage::SlottedPage;
use criterion::{black_box, criterion_group, criterion_main, Criterion};

fn slotted_insert_get(c: &mut Criterion) {
    c.bench_function("slotted_insert_get_256", |b| {
        b.iter(|| {
            let mut page = SlottedPage::new_heap(PageId(1), 256).expect("page");
            let mut slots = Vec::with_capacity(32);
            for i in 0..32_u8 {
                let payload = [i; 8];
                if let Ok(slot) = page.insert(&payload) {
                    slots.push(slot);
                }
            }
            for slot in &slots {
                let _ = black_box(page.get(*slot));
            }
        });
    });
}

criterion_group!(benches, slotted_insert_get);
criterion_main!(benches);
