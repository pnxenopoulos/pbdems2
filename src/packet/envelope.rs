//! Borrow common Source 2 protobuf envelopes. Unsupported layouts return
//! None so the adapter can use its generated decoder, including its errors.
use crate::entity::PacketEntities;
use crate::io::ByteReader;

// ByteReader permits truncated high bits for some engine varints. Protobuf
// requires a terminating tenth byte no greater than one.
fn varint(input: &mut ByteReader<'_>) -> Option<u64> {
    let start = input.position();
    let n = input.read_uvarint64().ok()?;
    (input.position() - start < 10 || input.data()[start + 9] <= 1).then_some(n)
}

fn bytes<'a>(input: &mut ByteReader<'a>) -> Option<&'a [u8]> {
    let size = usize::try_from(varint(input)?).ok()?;
    input.read_bytes(size).ok()
}

/// Borrow field 3 of a `CDemoPacket` without allocating its data vector.
/// Returns `None` for malformed or extended envelopes. In that case decode
/// the original command using the adapter's generated protobuf implementation.
pub fn demo_packet_data(body: &[u8]) -> Option<&[u8]> {
    let mut input = ByteReader::new(body);
    let mut data = &[][..];
    while !input.is_empty() {
        if varint(&mut input)? != (3 << 3 | 2) {
            return None;
        }
        data = bytes(&mut input)?;
    }
    Some(data)
}

impl<'a> PacketEntities<'a> {
    /// Borrow the entity bitstream and update lengths of a common
    /// `CSVCMsg_PacketEntities` message. Returns `None` on unsupported
    /// fields or invalid framing. Adapters must fall back to their generated
    /// decoder in that case. Apply the adapter's usual message size limits
    /// before calling this function. To ignore update lengths, call
    /// [Self::with_update_lengths] with an empty slice.
    pub fn from_protobuf(body: &'a [u8]) -> Option<Self> {
        let mut input = ByteReader::new(body);
        let mut packet = Self::new(0, &[], 0);
        while !input.is_empty() {
            let tag = varint(&mut input)?;
            match (tag >> 3, tag & 7) {
                (2, 0) => packet.updated_entries = varint(&mut input)? as i32,
                (7, 2) => packet.entity_data = bytes(&mut input)?,
                (13, 2) => packet = packet.with_update_lengths(bytes(&mut input)?),
                (16, 0) => packet.has_pvs_vis_bits = varint(&mut input)? as u32,
                (1 | 3..=6 | 8..=12 | 17 | 20 | 21, 0) => {
                    varint(&mut input)?;
                }
                // Non-transmitted entities and out-of-PVS updates both
                // contain an optional count and length-delimited data.
                (19 | 23, 2) => {
                    let mut nested = ByteReader::new(bytes(&mut input)?);
                    while !nested.is_empty() {
                        match varint(&mut nested)? {
                            8 => {
                                varint(&mut nested)?;
                            }
                            18 => {
                                bytes(&mut nested)?;
                            }
                            _ => return None,
                        }
                    }
                }
                _ => return None,
            }
        }
        Some(packet)
    }
}
