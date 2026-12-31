use super::field_path::test_support::{FINISH, PLUS_ONE, emit_op};
use super::*;
use crate::io::BitReader;
use crate::test_utils::{BitWriter, two_field_schema};

fn schema() -> SerializerContainer {
    SerializerContainer::parse(
        two_field_schema(),
        DecodeProfile::new(
            BareCharEncoding::NullTerminatedString,
            PreciseQAngleMode::Centered,
        ),
    )
    .unwrap()
}

#[test]
fn cached_skip_is_bound_to_the_query_and_checks_the_complete_path_list() {
    let schema = schema();
    let second = PropertyFilter::for_query(&schema, vec![("CTest", vec!["m_second".into()])]);
    let first = PropertyFilter::for_query(&schema, vec![("CTest", vec!["m_first".into()])]);
    let mut ctx = FieldDecodeContext::new(1.0);
    let mut paths = Vec::new();
    let mut bits = BitWriter::default();
    emit_op(&mut bits, PLUS_ONE);
    emit_op(&mut bits, FINISH);
    let length = bits.bit_len() as u32 + 8;
    bits.push_uvarint32(5);
    let mut data = bits.finish();
    data.resize(32, 0);
    for hit in [false, true] {
        let mut br = BitReader::new(&data);
        assert_eq!(
            ctx.projected_paths(&mut br, &mut paths, second.get("CTest").unwrap(), length)
                .unwrap(),
            0
        );
        assert_eq!(paths.is_empty(), hit);
        assert_eq!(br.position() == length as usize, hit);
    }
    let mut br = BitReader::new(&data);
    assert_eq!(
        ctx.projected_paths(&mut br, &mut paths, first.get("CTest").unwrap(), length)
            .unwrap(),
        1
    );
    assert_eq!(br.read_bits(8).unwrap(), 5);
}

#[test]
fn skip_cache_covers_long_unaligned_lists_and_rejects_near_matches() {
    let mut flattened = two_field_schema();
    flattened.serializers[0].fields_index = vec![0; 84];
    flattened.serializers[0].fields_index.push(1);
    let schema = SerializerContainer::parse(
        flattened,
        DecodeProfile::new(
            BareCharEncoding::NullTerminatedString,
            PreciseQAngleMode::Centered,
        ),
    )
    .unwrap();
    let filter = PropertyFilter::for_query(&schema, vec![("CTest", vec!["m_second".into()])]);
    let selected = filter.get("CTest").unwrap();
    let mut ctx = FieldDecodeContext::new(1.0);
    let mut paths = Vec::new();
    for (count, hit, prefix) in [(84, false, 0), (84, true, 0), (85, false, 85)] {
        let mut bits = BitWriter::default();
        bits.push_bits(0, 7);
        for _ in 0..count {
            emit_op(&mut bits, PLUS_ONE);
        }
        emit_op(&mut bits, FINISH);
        assert!((57..=120).contains(&(bits.bit_len() - 7)));
        let mut data = bits.finish();
        data.resize(128, 0);
        let mut br = BitReader::new(&data);
        br.skip_bits(7).unwrap();
        assert_eq!(
            ctx.projected_paths(&mut br, &mut paths, selected, 800)
                .unwrap(),
            prefix
        );
        assert_eq!(paths.is_empty(), hit);
        assert_eq!(br.position() == 807, hit);
    }
}

#[test]
fn tracked_subtrees_include_siblings_but_element_masks_do_not() {
    use super::field_path::FieldPath;
    let mut flattened = two_field_schema();
    flattened
        .symbols
        .push("CNetworkUtlVectorBase< uint32 >".into());
    flattened.fields[0].var_type_sym = Some(4);
    let schema = SerializerContainer::parse(
        flattened,
        DecodeProfile::new(
            BareCharEncoding::NullTerminatedString,
            PreciseQAngleMode::Centered,
        ),
    )
    .unwrap();
    let filter = PropertyFilter::for_tracked_query(
        &schema,
        &[
            ("CTest", "m_first", 1),
            ("CTest", "m_first.1", 2),
            ("CTest", "m_second", 4),
        ],
    );
    let selected = filter.get("CTest").unwrap();
    let change = EntityChange {
        kind: EntityChangeKind::Updated,
        index: 1,
        serial: 10,
        class_id: 0,
        class_name: "CTest".into(),
    };
    for (path, expected) in [
        ("m_first.0", 1),
        ("m_first.1", 3),
        ("m_first", 3),
        ("m_second", 4),
    ] {
        let key = schema
            .get("CTest")
            .unwrap()
            .resolve_field_key(path)
            .unwrap();
        let mut out = Vec::new();
        selected.notify(&change, &[FieldPath::unpack(key)], &mut out);
        assert_eq!(out[0].groups, expected);
    }
    for kind in [EntityChangeKind::LeftPvs, EntityChangeKind::Reactivated] {
        let mut out = Vec::new();
        selected.notify(
            &EntityChange {
                kind,
                ..change.clone()
            },
            &[],
            &mut out,
        );
        assert_eq!(out[0].groups, 7);
    }
}

#[test]
fn class_projection_follows_schema_remapping_and_manual_entities() {
    use super::serializer_bindings::SerializerBindings;
    use std::sync::Arc;
    let schema = schema();
    let filter = PropertyFilter::for_query(&schema, vec![("CTest", vec!["m_second".into()])]);
    let selected = filter.get("CTest").unwrap();
    let name: Arc<str> = "CTest".into();
    let mut bindings = SerializerBindings::default();
    for id in [0, 1] {
        let classes = ClassInfo::try_from_entries([ClassEntry::new(id, "CTest", "")]).unwrap();
        assert!(bindings.refresh(&classes, &schema));
        bindings.select(&filter);
        assert!(!bindings.refresh(&classes, &schema));
        for slot in [id, 1 - id, -1] {
            let (_, projection) = bindings
                .resolve(slot, &name, &schema, Some(&filter))
                .unwrap();
            assert!(std::ptr::eq(projection.unwrap(), selected));
        }
    }
}
