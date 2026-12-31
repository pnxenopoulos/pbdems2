use super::*;
use crate::demo::{CommandFrame, command};
use crate::entity::{BareCharEncoding, DecodeProfile, PacketEntities, PreciseQAngleMode};
use crate::playback::CommandContext;
use crate::playback::tests::{self, push, signon};
use crate::test_utils::{scalar_packet, two_field_schema};

struct Adapter;
impl DemoAdapter for Adapter {
    type Error = Error;
    fn handle_command(
        &mut self,
        frame: &CommandFrame<'_>,
        body: &[u8],
        context: &mut CommandContext<'_, '_>,
    ) -> crate::Result<()> {
        match frame.header().cmd {
            command::SEND_TABLES => context.install_serializers(
                two_field_schema(),
                DecodeProfile::new(
                    BareCharEncoding::NullTerminatedString,
                    PreciseQAngleMode::Centered,
                ),
            ),
            command::PACKET | command::SIGNON_PACKET | command::FULL_PACKET => {
                context.apply_packet_entities(PacketEntities::new(1, body, 0))
            }
            _ => tests::Adapter.handle_command(frame, body, context),
        }
    }
}
impl CheckpointAdapter for Adapter {
    type Checkpoint = ();
    fn checkpoint(&self) {}
    fn from_checkpoint(_: &()) -> Self {
        Self
    }
}

fn fixture_with_schema_change(change: bool) -> Vec<u8> {
    let mut bytes = signon(Some(&scalar_packet(true, 300, Some(42))));
    push(
        &mut bytes,
        command::PACKET,
        1,
        &scalar_packet(false, 301, Some(43)),
    );
    push(
        &mut bytes,
        command::FULL_PACKET,
        2,
        &scalar_packet(true, 302, Some(44)),
    );
    push(
        &mut bytes,
        command::PACKET,
        3,
        &scalar_packet(false, 303, None),
    );
    if change {
        push(&mut bytes, command::SEND_TABLES, 3, &[]);
    }
    push(&mut bytes, command::STOP, 4, &[]);
    bytes
}

fn fixture() -> Vec<u8> {
    fixture_with_schema_change(false)
}

fn prepare(bytes: &[u8]) -> (DemoParser<'_>, PreparedPlayback<Adapter>) {
    let parser = DemoParser::new(bytes).unwrap();
    let prepared = parser.prepare(Adapter, 1.0 / 64.0).unwrap();
    (parser, prepared)
}

fn filter(prepared: &PreparedPlayback<Adapter>, path: &str) -> PropertyFilter {
    PropertyFilter::new(prepared.initial_state().serializers(), [("CTest", [path])])
}
fn second(state: &ParserState) -> u64 {
    let key = state
        .serializers()
        .get("CTest")
        .unwrap()
        .resolve_field_key("m_second");
    state.entities().get(0).unwrap().get_u64(key).unwrap()
}
fn has_first(state: &ParserState) -> bool {
    let key = state
        .serializers()
        .get("CTest")
        .unwrap()
        .resolve_field_key("m_first");
    state.entities().get(0).unwrap().field_value(key).is_some()
}
#[test]
fn prepared_projection_removes_unselected_signon_values() {
    let bytes = fixture();
    let (parser, prepared) = prepare(&bytes);
    let session = prepared
        .session_with_properties(parser, filter(&prepared, "m_second"))
        .unwrap();
    assert!(!has_first(session.state()));
}
#[test]
fn projected_playback_matches_full_requested_values_at_each_tick() {
    let bytes = fixture();
    let (parser, prepared) = prepare(&bytes);
    let mut full = Vec::new();
    let mut projected = Vec::new();
    prepared
        .session(parser)
        .unwrap()
        .run_to_end(|state| full.push((state.tick(), second(state))))
        .unwrap();
    prepared
        .session_with_properties(parser, filter(&prepared, "m_second"))
        .unwrap()
        .run_to_end(|state| projected.push((state.tick(), second(state))))
        .unwrap();
    assert_eq!(projected, full);
}
#[test]
fn projected_seek_matches_the_full_pass() {
    let bytes = fixture();
    let (parser, prepared) = prepare(&bytes);
    let mut expected = 0;
    prepared
        .session(parser)
        .unwrap()
        .run_to_end(|state| {
            if state.tick() == 3 {
                expected = second(state);
            }
        })
        .unwrap();
    let seek = prepared
        .session_with_properties(parser, filter(&prepared, "m_second"))
        .unwrap()
        .parse_to_tick(3)
        .unwrap();
    assert_eq!(second(&seek), expected);
}
#[test]
fn projected_keyframe_segments_do_not_revive_unselected_fields() {
    let bytes = fixture();
    let (parser, prepared) = prepare(&bytes);
    let state = prepared
        .session_with_properties(parser, filter(&prepared, "m_second"))
        .unwrap()
        .decode_segment(
            Some(prepared.index().full_packets()[0].offset()),
            4,
            &HashSet::from(["CTest"]),
            |_| {},
        )
        .unwrap();
    assert!(!has_first(&state));
}
#[test]
fn checkpoint_continuation_keeps_the_original_property_selection() {
    let bytes = fixture();
    let (parser, prepared) = prepare(&bytes);
    let checkpoint = prepared
        .session_with_properties(parser, filter(&prepared, "m_second"))
        .unwrap()
        .checkpoint_through(1, &HashSet::from(["CTest"]), |_, _| Ok(()))
        .unwrap();
    let continued = checkpoint.replay_through(parser, 3, |_, _| Ok(())).unwrap();
    assert!(!has_first(continued.state()));
}
#[test]
fn independent_sessions_can_use_different_filters_in_parallel() {
    let bytes = fixture();
    let (parser, prepared) = prepare(&bytes);
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = ["m_first", "m_second"]
            .into_iter()
            .map(|path| {
                let prepared = &prepared;
                scope.spawn(move || {
                    let state = prepared
                        .session_with_properties(parser, filter(prepared, path))
                        .unwrap()
                        .run_to_end(|_| {})
                        .unwrap();
                    let key = state
                        .serializers()
                        .get("CTest")
                        .unwrap()
                        .resolve_field_key(path);
                    state.entities().get(0).unwrap().get_u64(key).unwrap()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results, [303, 44]);
}
#[test]
fn an_unfiltered_session_remains_complete_after_a_filtered_session() {
    let bytes = fixture();
    let (parser, prepared) = prepare(&bytes);
    prepared
        .session_with_properties(parser, filter(&prepared, "m_second"))
        .unwrap()
        .run_to_end(|_| {})
        .unwrap();
    let state = prepared
        .session(parser)
        .unwrap()
        .run_to_end(|_| {})
        .unwrap();
    assert!(has_first(&state));
}
#[test]
fn the_header_index_detects_post_signon_schema_changes() {
    let bytes = fixture_with_schema_change(true);
    let (_, prepared) = prepare(&bytes);
    assert!(prepared.index().has_schema_changes());
}
#[test]
fn projected_playback_rejects_later_schema_replacement() {
    let bytes = fixture_with_schema_change(true);
    let (parser, prepared) = prepare(&bytes);
    assert!(
        prepared
            .session_with_properties(parser, filter(&prepared, "m_second"))
            .unwrap()
            .run_to_end(|_| {})
            .is_err()
    );
}
