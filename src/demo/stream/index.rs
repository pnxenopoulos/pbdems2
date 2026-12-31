use super::{CommandIter, CommandPosition, Demo, DemoIndex, command};
use crate::Result;

const MIN_CHUNK: usize = 8 << 20;

#[derive(Default)]
struct Chunk {
    index: DemoIndex,
    first: Option<i32>,
    last: Option<i32>,
    tick_start: usize,
    stopped: bool,
}

impl Demo<'_> {
    /// Build the header-only seek index. Large demos use a bounded number
    /// of parallel header scans. Use [Self::index_with_workers] to set a budget.
    pub fn index(&self) -> Result<DemoIndex> {
        self.index_with_workers(self.index_workers())
    }

    pub(crate) fn index_workers(&self) -> usize {
        if self.data.len() >= 2 * MIN_CHUNK {
            std::thread::available_parallelism().map_or(1, usize::from)
        } else {
            1
        }
    }

    /// Build the same index with at most `workers` concurrent scans.
    /// Zero and one select serial scanning. Candidate splits are speculative:
    /// failure to verify any boundary retries the original continuous walk.
    pub fn index_with_workers(&self, workers: usize) -> Result<DemoIndex> {
        for frame in self.commands() {
            let frame = frame?;
            match frame.header().cmd {
                command::STOP => break,
                command::SYNC_TICK => {
                    let start = frame.end_offset();
                    let n = workers.min(16).min((self.data.len() - start) / MIN_CHUNK);
                    let mut index = if n > 1
                        && let Some(index) = self.parallel_index(start, n)
                    {
                        index
                    } else {
                        self.scan(start, self.data.len())?.index
                    };
                    index.stream_start = Some(start);
                    return Ok(index);
                }
                _ => {}
            }
        }
        Ok(DemoIndex::default())
    }

    // Each iterator sees a slice ending at the next proposed start. It must
    // exhaust it exactly, or encounter STOP. Thus by induction from SyncTick,
    // no command parsed from the middle of a payload can enter the result.
    fn parallel_index(&self, start: usize, n: usize) -> Option<DemoIndex> {
        let stride = (self.data.len() - start) / n;
        let mut cuts = vec![start];
        for i in 1..n {
            let lo = start + stride * i;
            if let Some(offset) = self.candidate(lo) {
                cuts.push(offset);
            }
        }
        cuts.push(self.data.len());
        if cuts.len() == 2 {
            return None;
        }
        std::thread::scope(|scope| {
            let mut jobs = Vec::new();
            for pair in cuts[1..].windows(2) {
                jobs.push(
                    std::thread::Builder::new()
                        .spawn_scoped(scope, || self.scan(pair[0], pair[1]))
                        .ok()?,
                );
            }
            let mut all = self.scan(start, cuts[1]).ok()?;
            for (job, &cut) in jobs.into_iter().zip(&cuts[1..]) {
                if all.stopped {
                    break;
                }
                all.append(job.join().ok()?.ok()?, cut);
            }
            Some(all.index)
        })
    }

    // This heuristic only avoids expensive retries. Neither the command
    // kinds nor the number of consecutive frames is a validity requirement.
    fn candidate(&self, start: usize) -> Option<usize> {
        // A split can land deep inside a large snapshot. Abandon that split
        // quickly instead of scanning the payload byte by byte.
        let end = self.data.len().min(start + (16 << 10));
        (start..end).find(|&offset| {
            let id = (u32::from(self.data[offset]) & !super::COMPRESSED_FLAG) as i32;
            if !matches!(id, command::PACKET | command::FULL_PACKET) {
                return false;
            }
            let mut frames = CommandIter::new(&self.data[offset..], offset, self.limits);
            (0..8).all(|_| {
                matches!(frames.next(), Some(Ok(f))
                if (1..=command::RECOVERY).contains(&f.header().cmd))
            })
        })
    }

    fn scan(&self, start: usize, end: usize) -> Result<Chunk> {
        let mut chunk = Chunk::default();
        let index = &mut chunk.index;
        for frame in CommandIter::new(&self.data[start..end], start, self.limits) {
            let frame = frame?;
            let header = frame.header();
            let tick = header.tick;
            chunk.first.get_or_insert(tick);
            if chunk.last != Some(tick) {
                index.tick_regression |= chunk.last.is_some_and(|last| tick < last);
                chunk.tick_start = frame.offset();
                chunk.last = Some(tick);
            }
            match header.cmd {
                command::SYNC_TICK => continue,
                command::STOP => {
                    chunk.stopped = true;
                    break;
                }
                command::SEND_TABLES | command::CLASS_INFO => index.schema_changes = true,
                command::FULL_PACKET => index.full_packets.push(CommandPosition {
                    tick,
                    offset: frame.offset(),
                    tick_start: chunk.tick_start,
                }),
                _ => {}
            }
            if tick >= 0 && index.distinct_ticks.last() != Some(&tick) {
                index.distinct_ticks.push(tick);
            }
        }
        Ok(chunk)
    }
}

impl Chunk {
    fn append(&mut self, mut next: Self, cut: usize) {
        self.index.tick_regression |= next.index.tick_regression || self.last > next.first;
        if self.last == next.first {
            for packet in &mut next.index.full_packets {
                if packet.tick_start != cut {
                    break;
                }
                packet.tick_start = self.tick_start;
            }
            if next.tick_start == cut {
                next.tick_start = self.tick_start;
            }
        }
        self.last = next.last;
        self.tick_start = next.tick_start;
        self.stopped = next.stopped;
        self.index.schema_changes |= next.index.schema_changes;
        self.index.full_packets.append(&mut next.index.full_packets);
        let ticks = &mut self.index.distinct_ticks;
        let more = &next.index.distinct_ticks;
        let duplicate = !more.is_empty() && ticks.last() == more.first();
        ticks.extend_from_slice(&more[usize::from(duplicate)..]);
    }
}
