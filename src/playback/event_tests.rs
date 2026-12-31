use super::tests::{Adapter, push, signon};
use super::*;
use crate::PropertyFilter;
use crate::entity::{BareCharEncoding, EntityChangeKind, PreciseQAngleMode};
use crate::test_utils::{scalar_packet, two_field_schema};

#[derive(Default)]
struct Events {
    descriptor: u8,
    events: Vec<u8>,
}

impl DemoAdapter for Events {
    type Error = Error;
    fn handle_command(
        &mut self,
        frame: &CommandFrame<'_>,
        body: &[u8],
        ctx: &mut CommandContext<'_, '_>,
    ) -> Result<()> {
        match frame.header().cmd {
            command::SEND_TABLES => ctx.install_serializers(
                two_field_schema(),
                DecodeProfile::new(
                    BareCharEncoding::NullTerminatedString,
                    PreciseQAngleMode::Centered,
                ),
            ),
            command::SIGNON_PACKET => {
                ctx.create_string_table(CreateStringTable::new("instancebaseline", 0, vec![]))
            }
            command::PACKET if body[0] == 99 => {
                // Change the baseline outside a full packet. The next keyframe
                // omits the table, so a cold restart uses a stale baseline.
                use crate::entity::field_path::test_support::{FINISH, PLUS_ONE, emit_op};
                let mut bits = crate::test_utils::BitWriter::default();
                emit_op(&mut bits, PLUS_ONE);
                emit_op(&mut bits, PLUS_ONE);
                emit_op(&mut bits, FINISH);
                bits.push_uvarint32(0);
                bits.push_uvarint32(42);
                ctx.apply_full_string_tables([(
                    "instancebaseline".into(),
                    vec![StringTableEntry::new(Some("0".into()), Some(bits.finish()))],
                )])
            }
            command::CUSTOM_DATA => {
                self.descriptor = body[0];
                Ok(())
            }
            command::PACKET | command::FULL_PACKET => {
                self.events.push(body[0] + self.descriptor);
                if body.len() > 1 {
                    ctx.apply_packet_entities(PacketEntities::new(1, &body[1..], 0))?;
                }
                Ok(())
            }
            _ => Adapter.handle_command(frame, body, ctx),
        }
    }
}

impl CheckpointAdapter for Events {
    type Checkpoint = u8;
    fn checkpoint(&self) -> u8 {
        self.descriptor
    }
    fn from_checkpoint(&descriptor: &u8) -> Self {
        Self {
            descriptor,
            events: vec![],
        }
    }
}

fn fixture(change: bool) -> Vec<u8> {
    let mut bytes = signon(None);
    if change {
        push(&mut bytes, command::CUSTOM_DATA, 1, &[10]);
    }
    for (tick, event, create, second) in [
        (1, 1, true, Some(1)),
        (2, 2, false, None),
        (2, 3, true, Some(2)),
        (3, 4, false, Some(2)),
        (4, 5, false, None),
    ] {
        let mut body = vec![event];
        body.extend(scalar_packet(create, event.into(), second));
        let kind = if event == 3 {
            command::FULL_PACKET
        } else {
            command::PACKET
        };
        push(&mut bytes, kind, tick, &body);
    }
    push(&mut bytes, command::STOP, 5, &[]);
    bytes
}

fn collect(change: bool, accept: bool) -> Vec<Vec<u8>> {
    let bytes = fixture(change);
    let parser = DemoParser::new(&bytes).unwrap();
    let prepared = parser.prepare(Events::default(), 1.0).unwrap();
    prepared
        .session(parser)
        .unwrap()
        .collect_event_segments(
            2,
            &HashSet::from(["CTest"]),
            Vec::new,
            |rows, _, adapter| rows.append(&mut adapter.events),
            |_| accept,
        )
        .unwrap()
}

#[test]
fn prefix_events_belong_to_the_new_worker_but_entity_deltas_need_the_warm_state() {
    assert_eq!(collect(false, true), [vec![1], vec![2, 3, 4, 5]]);
}

#[test]
fn changed_descriptor_replays_events_from_signon() {
    assert_eq!(collect(true, true), [vec![11, 12, 13, 14, 15]]);
}

#[test]
fn failed_event_continuity_discards_speculative_output() {
    assert_eq!(collect(false, false), [vec![1, 2, 3, 4, 5]]);
}

#[test]
fn field_notifications_cover_replacements_and_equal_writes_but_ignore_unwatched_fields() {
    let bytes = fixture(false);
    let parser = DemoParser::new(&bytes).unwrap();
    let prepared = parser.prepare(Events::default(), 1.0).unwrap();
    let filter = PropertyFilter::for_tracked_query(
        prepared.initial_state().serializers(),
        &[
            ("CTest", "m_first", 0),
            ("CTest", "m_second", 1),
            ("CTest", "m_second", 4),
        ],
    );
    let mut seen = Vec::new();
    prepared
        .session_with_properties(parser, filter)
        .unwrap()
        .run_to_end(|s| {
            for change in s.entities().field_changes() {
                seen.push((s.tick(), change.kind, change.groups, change.id.serial));
            }
        })
        .unwrap();
    use EntityChangeKind::{Created, Deleted, Updated};
    assert_eq!(
        seen,
        [
            (1, Created, 5, 7),
            (2, Deleted, 5, 7),
            (2, Created, 5, 7),
            (3, Updated, 5, 7)
        ]
    );
}

#[test]
fn ordinary_packet_baseline_omitted_from_keyframe_forces_safe_event_replay() {
    let mut bytes = signon(Some(&[]));
    push(&mut bytes, command::PACKET, 1, &[99]);
    let mut body = vec![1];
    body.extend(scalar_packet(true, 12, None));
    push(&mut bytes, command::FULL_PACKET, 2, &body);
    push(&mut bytes, command::STOP, 3, &[]);
    let parser = DemoParser::new(&bytes).unwrap();
    let prepared = parser.prepare(Events::default(), 1.0).unwrap();
    let rows = prepared
        .session(parser)
        .unwrap()
        .collect_event_segments(
            2,
            &HashSet::from(["CTest"]),
            Vec::new,
            |out, s, a| {
                for event in a.events.drain(..) {
                    out.push((event, s.entities().get(0).unwrap().get_u64(Some(1))));
                }
            },
            |_| true,
        )
        .unwrap();
    assert_eq!(rows, [vec![(1, Some(42))]]);
}
