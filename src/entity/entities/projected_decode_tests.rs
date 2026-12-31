use super::*;
use crate::entity::field_path::test_support::{FINISH, PLUS_ONE, emit_op};
use crate::entity::{BareCharEncoding, DecodeProfile, PreciseQAngleMode};
use crate::test_utils::{BitWriter, two_field_schema};

fn schema(inner: &str) -> SerializerContainer {
    let mut schema = two_field_schema();
    schema
        .symbols
        .push(format!("CNetworkUtlVectorBase< {inner} >"));
    schema.fields[0].var_type_sym = Some(4);
    SerializerContainer::parse(
        schema,
        DecodeProfile::new(
            BareCharEncoding::NullTerminatedString,
            PreciseQAngleMode::Centered,
        ),
    )
    .unwrap()
}

// Indices 0..=6 and 8, followed by a scalar on the next root.
fn array_paths(bits: &mut BitWriter) {
    emit_op(bits, 7); // PushOneLeftDeltaOneRightZero
    for _ in 0..6 {
        emit_op(bits, PLUS_ONE);
    }
    emit_op(bits, 1); // PlusTwo
    emit_op(bits, 27); // PopOnePlusOne
    emit_op(bits, FINISH);
}

#[test]
fn array_runs_preserve_selected_siblings_and_the_following_scalar() {
    let mut bits = BitWriter::default();
    array_paths(&mut bits);
    for value in [0, 300, 5, 128, 1, u32::MAX, 7, 888, 999] {
        bits.push_uvarint32(value);
    }
    let end = bits.bit_len();
    let bytes = bits.finish();
    for (inner, expected) in [("uint32", 888), ("int32", 444)] {
        let schemas = schema(inner);
        let serializer = schemas.get("CTest").unwrap();
        let mut ctx = FieldDecodeContext::new(1.0 / 64.0);
        let mut paths = Vec::new();
        for (selection, count) in [("", 0), ("m_first.8", 1), ("m_first", 8)] {
            let mut fields = vec!["m_second".to_owned()];
            if !selection.is_empty() {
                fields.push(selection.to_owned());
            }
            let filter = PropertyFilter::for_query(&schemas, vec![("CTest", fields)]);
            let mut entity = Entity::new(0, 0, "CTest".into());
            let mut br = BitReader::new(&bytes);
            entity
                .apply_framed_update::<true>(
                    &mut br,
                    serializer,
                    &mut ctx,
                    &mut paths,
                    filter.get("CTest"),
                    Some(end as u32),
                )
                .unwrap();
            assert_eq!(br.position(), end);
            assert_eq!(entity.fields.len(), count + 1);
            assert_eq!(
                entity.get_u32(serializer.resolve_field_key("m_second")),
                999
            );
            if count != 0 {
                assert_eq!(
                    entity.get_i64(serializer.resolve_field_key("m_first.8")),
                    expected
                );
            }
        }
    }
}

#[test]
fn full_and_skipped_updates_share_paths_without_reusing_field_types() {
    let mut bits = BitWriter::default();
    array_paths(&mut bits);
    bits.push_bytes(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    let end = bits.bit_len();
    let bytes = bits.finish();
    let mut ctx = FieldDecodeContext::new(1.0 / 64.0);
    let mut paths = Vec::new();
    let unsigned = schema("uint32");
    let mut br = BitReader::new(&bytes);
    Entity::skip_update(
        &mut br,
        unsigned.get("CTest").unwrap(),
        &mut ctx,
        &mut paths,
    )
    .unwrap();
    assert_eq!(br.position(), end);

    for (schemas, expected) in [(schema("int32"), -1), (unsigned, 1)] {
        let serializer = schemas.get("CTest").unwrap();
        let mut entity = Entity::new(0, 0, "CTest".into());
        let mut br = BitReader::new(&bytes);
        entity
            .apply_update::<false>(&mut br, serializer, &mut ctx, &mut paths, None)
            .unwrap();
        assert_eq!(br.position(), end);
        assert_eq!(
            entity.get_i64(serializer.resolve_field_key("m_first.0")),
            expected
        );
    }
}

#[test]
fn truncated_array_run_reports_the_same_field_and_cursor_as_scalar_skips() {
    let schemas = schema("uint32");
    let mut bits = BitWriter::default();
    array_paths(&mut bits);
    bits.push_bytes(&[1, 2, 3, 4, 5, 6, 0x80, 0x80]);
    let bytes = bits.finish();
    let decode = |filter: PropertyFilter| {
        let mut br = BitReader::new(&bytes);
        let error = Entity::new(0, 0, "CTest".into())
            .apply_update::<true>(
                &mut br,
                schemas.get("CTest").unwrap(),
                &mut FieldDecodeContext::new(1.0 / 64.0),
                &mut Vec::new(),
                filter.get("CTest"),
            )
            .unwrap_err();
        (error.to_string(), br.position())
    };
    let scalar = decode(PropertyFilter::new(&schemas, [("CTest", ["m_second"])]));
    let grouped = decode(PropertyFilter::for_query(
        &schemas,
        vec![("CTest", vec!["m_second".into()])],
    ));
    assert!(scalar.0.contains("skipped field #6"));
    assert_eq!(grouped, scalar);
}

#[test]
fn batched_varints_match_scalar_skips_at_every_bit_offset_and_byte_limit() {
    for offset in 0..8 {
        let mut bits = BitWriter::default();
        bits.push_bits(0, offset);
        bits.push_bytes(&[1, 2, 3, 4, 5, 6]);
        bits.push_bytes(&[0x80; 10]);
        bits.push_bytes(&[1, 0x81, 2, 3, 4, 5, 6, 7, 8, 9]);
        let bytes = bits.finish();
        for stop in 1..=bytes.len() {
            let mut scalar = BitReader::new(&bytes[..stop]);
            scalar.skip_bits(offset).unwrap();
            for count in 0..=18 {
                let mut grouped = BitReader::new(&bytes[..stop]);
                grouped.skip_bits(offset).unwrap();
                assert_eq!(grouped.skip_varints(count), count);
                assert_eq!(grouped.position(), scalar.position());
                if scalar.skip_varint().is_err() {
                    let mut truncated = BitReader::new(&bytes[..stop]);
                    truncated.skip_bits(offset).unwrap();
                    assert_eq!(truncated.skip_varints(count + 1), count);
                    assert_eq!(truncated.position(), grouped.position());
                    break;
                }
            }
        }
    }
}

#[test]
fn cached_paths_check_the_entire_list_and_consume_only_the_finish_code() {
    let mut ctx = FieldDecodeContext::new(1.0 / 64.0);
    let mut paths = Vec::new();
    // The differing index bits occur past the 16-bit slot hash.
    for (index, value) in [(1024, 10), (1024, 20), (3072, 30), (1024, 40)] {
        let mut bits = BitWriter::default();
        emit_op(&mut bits, 8);
        bits.push_ubitvarfp(index);
        emit_op(&mut bits, FINISH);
        let end = bits.bit_len();
        bits.push_bits(value, 64);
        let bytes = bits.finish();
        let mut br = BitReader::new(&bytes);
        ctx.read_entity_paths(&mut br, &mut paths).unwrap();
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].get(1), index as usize);
        assert_eq!(br.position(), end);
        assert_eq!(br.read_bits(64).unwrap(), value);
    }
}

#[test]
fn path_errors_keep_partial_results_and_respect_the_context_limit() {
    let mut bits = BitWriter::default();
    emit_op(&mut bits, PLUS_ONE);
    emit_op(&mut bits, PLUS_ONE);
    emit_op(&mut bits, FINISH);
    bits.push_bits(0, 64);
    let bytes = bits.finish();
    let mut paths = Vec::new();
    let mut ctx = FieldDecodeContext::new(1.0 / 64.0);
    ctx.read_entity_paths(&mut BitReader::new(&bytes), &mut paths)
        .unwrap();
    assert_eq!(paths.len(), 2);
    let limits = DecodeLimits::default().with_max_field_paths(1);
    let mut limited = FieldDecodeContext::with_limits(1.0 / 64.0, limits);
    for len in [bytes.len(), bytes.len(), 1] {
        let mut br = BitReader::new(&bytes[..len]);
        assert!(matches!(
            limited.read_entity_paths(&mut br, &mut paths),
            Err(Error::LimitExceeded {
                limit: 1,
                actual: 2,
                ..
            })
        ));
        assert_eq!(paths.len(), 1);
        assert_eq!(br.position(), 2);
    }
}
