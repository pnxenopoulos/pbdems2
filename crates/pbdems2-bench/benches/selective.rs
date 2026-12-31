use std::collections::HashSet;
use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use pbdems2::PropertyFilter;
use pbdems2::demo::{Demo, MAGIC};
use pbdems2::entity::field_path::read_field_paths;
use pbdems2::entity::{EntityContainer, FieldDecodeContext, PacketEntities, StringTableContainer};
use pbdems2::io::BitReader;
use pbdems2_bench::{
    BENCH_CLASS, bench_class_info, bool_serializer_container, packet_entity_creates,
    packet_entity_updates, sequential_field_paths,
};

fn index(c: &mut Criterion) {
    let mut data = MAGIC.to_vec();
    data.resize(16, 0);
    data.extend([3, 0, 0]);
    for tick in 0..32_768 {
        data.extend([7, (tick / 512) as u8, 0xfc, 7]);
        data.resize(data.len() + 1020, 0);
    }
    let demo = Demo::new(&data).unwrap();
    for workers in [1, 4] {
        c.bench_function(&format!("index_32_mib/{workers}"), |b| {
            b.iter(|| black_box(demo.index_with_workers(workers).unwrap()));
        });
    }
}

fn projections(c: &mut Criterion) {
    const COUNT: usize = 512;
    let classes = bench_class_info();
    let serializers = bool_serializer_container(64);
    let tables = StringTableContainer::new();
    let filter = HashSet::from([BENCH_CLASS]);
    let creates = packet_entity_creates(COUNT, 64);
    for (name, fields) in [("short_miss", 8), ("long_miss", 60), ("selected", 61)] {
        let updates = packet_entity_updates(COUNT, fields);
        let paths = sequential_field_paths(fields);
        let mut reader = BitReader::new(&paths);
        read_field_paths(&mut reader, &mut Vec::new()).unwrap();
        let bits = reader.position() + fields;
        assert!(bits < 128);
        let lengths = vec![bits as u8; COUNT];
        let projection =
            PropertyFilter::for_tracked_query(&serializers, &[(BENCH_CLASS, "m_bField60", 1)]);
        let mut entities = EntityContainer::with_properties(projection);
        let mut ctx = FieldDecodeContext::new(1.0 / 64.0);
        let mut scratch = Vec::new();
        entities
            .handle_packet_entities(
                PacketEntities::new(COUNT as i32, &creates, 0),
                &classes,
                &serializers,
                &tables,
                &mut ctx,
                &mut scratch,
            )
            .unwrap();
        entities.clear_tick_changes();
        c.bench_function(&format!("framed_query/{name}"), |b| {
            b.iter(|| {
                entities
                    .handle_packet_entities_filtered(
                        PacketEntities::new(COUNT as i32, black_box(&updates), 0)
                            .with_update_lengths(&lengths),
                        &classes,
                        &serializers,
                        &tables,
                        &mut ctx,
                        &filter,
                        &mut scratch,
                    )
                    .unwrap();
                black_box(entities.field_changes());
                entities.clear_tick_changes();
            });
        });
    }
}

criterion_group!(benches, index, projections);
criterion_main!(benches);
