use pbdems2::demo::{Demo, MAGIC, command};
use pbdems2::entity::PacketEntities;
use pbdems2::packet::demo_packet_data;

fn recording() -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.resize(16, 0);
    bytes.extend([command::SYNC_TICK as u8, 0, 0]);
    bytes
}

#[test]
fn parallel_index_carries_tick_start_across_splits() {
    let mut bytes = recording();
    let tick_start = bytes.len();
    // Each packet is 1024 bytes. At least two index cuts are on the
    // same tick as the full packet, including a chunk with no tick change.
    for i in 0..24 * 1024 {
        let cmd = if i == 17 * 1024 {
            command::FULL_PACKET
        } else {
            command::PACKET
        };
        bytes.extend([cmd as u8, 9, 0xfc, 7]);
        bytes.resize(bytes.len() + 1020, 0);
    }
    bytes.extend([command::CLASS_INFO as u8, 10, 0, 0, 11, 0, 0xff]);
    let demo = Demo::new(&bytes).unwrap();
    let expected = demo.index_with_workers(1).unwrap();
    let actual = demo.index_with_workers(3).unwrap();
    assert_eq!(actual.full_packets(), expected.full_packets());
    assert_eq!(actual.full_packets()[0].tick_start(), tick_start);
    assert_eq!(actual.distinct_ticks(), [9, 10]);
    assert!(actual.has_schema_changes());
}

#[test]
fn plausible_headers_inside_a_payload_are_never_trusted() {
    let mut bytes = recording();
    let start = bytes.len();
    // A single 16 MiB body enclosing a fake sequence of complete packets.
    bytes.extend([7, 1, 0x80, 0x80, 0x80, 8]);
    bytes.resize(start + (8 << 20) + 32, 0);
    bytes.extend([13, 9, 0].repeat(16));
    bytes.resize(start + 6 + (16 << 20), 0);
    bytes.extend([7, 2, 0, 0, 3, 0]);
    let demo = Demo::new(&bytes).unwrap();
    let index = demo.index_with_workers(2).unwrap();
    assert_eq!(index.distinct_ticks(), [1, 2]);
    assert!(index.full_packets().is_empty());
    bytes.pop();
    let demo = Demo::new(&bytes).unwrap();
    assert_eq!(
        demo.index_with_workers(2).unwrap_err().to_string(),
        demo.index_with_workers(1).unwrap_err().to_string()
    );
}

#[test]
fn packet_views_borrow_the_input_and_respect_last_field_wins() {
    let body = [26, 1, 0, 26, 2, 71, 42];
    let data = demo_packet_data(&body).unwrap();
    assert!(std::ptr::eq(data, &body[5..]));
    let msg = [
        16, 1, 58, 2, 9, 8, 106, 1, 16, 128, 1, 3, 16, 2, 154, 1, 2, 8, 0,
    ];
    let entities = PacketEntities::from_protobuf(&msg).unwrap();
    assert!(std::ptr::eq(entities.entity_data, &msg[4..6]));
    assert!(std::ptr::eq(entities.update_lengths(), &msg[8..9]));
    assert_eq!(entities.updated_entries, 2);
    assert_eq!(entities.has_pvs_vis_bits, 3);
}

#[test]
fn unsupported_and_malformed_protobufs_request_adapter_fallback() {
    assert!(demo_packet_data(&[26, 5, 0]).is_none());
    assert!(demo_packet_data(&[26, 0, 8, 0]).is_none());
    for bad in [
        &[16, 0x80][..],
        &[58, 3, 1],
        &[154, 1, 1, 8],
        &[0, 0],
        &[16, 255, 255, 255, 255, 255, 255, 255, 255, 255, 2],
        &[122, 0],
    ] {
        assert!(PacketEntities::from_protobuf(bad).is_none());
    }
}
