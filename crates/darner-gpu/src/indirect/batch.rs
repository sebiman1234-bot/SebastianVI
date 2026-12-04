//! Clamps of many executions in one pass: the arguments of every indirect
//! execution between two points where they may change are bounded together,
//! at the first of them.
//!
//! The executions that come after it are not known yet when the pass is
//! recorded, so it reads what to clamp from a table of jobs in upload
//! memory, which the CPU goes on filling while the list is recorded: the
//! pass is as wide as the table and its threads past the count do nothing.
//! An execution that asks for a record already in the table (the title's
//! tile classes) reads the same clamped one.
//!
//! What the records charge the list's budget is as for records clamped
//! alone, times the executions that read them.
//!
//! Two switches change the pass's shape ([`Shape`]), not what it bounds
//! (ported from ReVIctory, ReVictory-RDNA3 `indirect/batch.rs`, GPL-3.0; with
//! both off the pass is [`SOURCE`], byte for byte):
//!
//! - `DARNER_CLAMP_SCAN=1`: one group charges the budget with a prefix sum
//!   of its records' costs. The pass of 256 jobs in groups of 64 waited, one
//!   after the other, for the table's count (upload memory, across the bus),
//!   then for the job, then for the records, then for an atomic read of the
//!   budget and a compare and swap per group: some five trips to memory
//!   between two full waits, 218 times a frame in capture-2 (1.26 ms of the
//!   card's time and the waits around it, ReVIctory's docs/card-time.md).
//!   Here the count and the job are read at once. A record that does not fit
//!   takes the rest (`DARNER_INDIRECT_REST=1`; without it the passes of 64
//!   stay). Replayed there (`--clamp-scan`): 0.7-1.1 ms of the frame.
//!   (ReVIctory reads and writes the budget plainly, as the passes of a list
//!   are ordered by the full waits before each there. Here a pass may go
//!   without that wait (`crate::draw::State::wait_needed`,
//!   `DARNER_INDIRECT_BATCH=3`), so the one group charges the budget with
//!   one compare and swap of its total, as the passes of 64 do.)
//! - `DARNER_INDIRECT_BATCH_WIDE=1`: tables of 1,024 jobs read from up to 8
//!   host copies, where 256 and 4 ended batches with nothing of the title
//!   between them: in capture-2 24 of the 218 passes followed a full table
//!   and 7 a fifth source. Replayed there without the 30 passes it saves
//!   (`--join-clamps`): 0.8 ms.

use windows::Win32::Graphics::Direct3D12::*;

use super::{Clamp, pre_clamp_barriers};
use crate::host::transition;

/// The jobs of a pass of the default shape.
pub(crate) const JOBS: u32 = 256;
/// The jobs of a wide one (`DARNER_INDIRECT_BATCH_WIDE=1`).
pub(crate) const WIDE_JOBS: u32 = 1024;
/// The bytes of a default table in upload memory: the count, then the jobs.
#[cfg(test)]
pub(crate) const TABLE: u64 = table_bytes(JOBS);
/// The bytes of a clamped record's place in the scratch buffer.
pub(crate) const SLOT: u32 = 32;
/// The source buffers a pass of the default shape can read.
pub(crate) const SOURCES: usize = 4;
/// The most a pass of any shape reads.
pub(crate) const MOST_SOURCES: usize = 8;
/// The most executions charged by one job: the most a record costs (2^26)
/// as often still fits 32 bits.
pub(crate) const TIMES: u32 = 31;

pub(crate) const SOURCE: &str = r#"
#define RS "SRV(t0), SRV(t1), SRV(t2), SRV(t3), SRV(t4), UAV(u0), UAV(u1)"
ByteAddressBuffer src0 : register(t0);
ByteAddressBuffer src1 : register(t1);
ByteAddressBuffer src2 : register(t2);
ByteAddressBuffer src3 : register(t3);
// The count, 12 bytes of nothing, then per job: source (bits 0-1), kind
// (4-7), words (8-11) and the executions that read it (16-31); the
// record's offset in the source; its place in the scratch buffer; nothing.
ByteAddressBuffer jobs : register(t4);
RWByteAddressBuffer dst_args : register(u0);
RWByteAddressBuffer budget : register(u1);
static const uint BUDGET = 1u << 27;
static const uint GROUPS = 1u << 20;
groupshared uint costs[64];
groupshared uint fits[64];
groupshared uint largest_asked;
groupshared uint all_asked;
uint load(uint source, uint at) {
    if (source == 0) return src0.Load(at);
    if (source == 1) return src1.Load(at);
    if (source == 2) return src2.Load(at);
    return src3.Load(at);
}
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint count = jobs.Load(0);
    bool active = id.x < count;
    uint4 job = uint4(0, 0, 0, 0);
    uint record[5] = {0, 0, 0, 0, 0};
    uint cost = 0;
    uint asked = 0;
    uint kind = 0;
    uint words = 0;
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
    }
    // As the clamp of one execution (`super::SOURCE`) bounds them.
    if (active) {
        job = jobs.Load4(16 + id.x * 16);
        kind = (job.x >> 4) & 15;
        words = min((job.x >> 8) & 15, 5);
        for (uint w = 0; w < words; w++) {
            record[w] = load(job.x & 3, job.y + w * 4);
        }
        if (kind <= 1) {
            if (record[0] >= 1u << 23) {
                record[0] = 0;
                record[1] = 0;
            }
            record[1] = min(record[1], (1u << 26) / max(record[0], 1u));
            cost = record[0] * record[1];
        } else if (kind == 2) {
            uint3 g = uint3(record[0], record[1], record[2]);
            g = min(g, uint3(g.x <= WIDEST ? WIDEST : 65535u, 65535u, 65535u));
            if ((g.y != 0 && g.x > GROUPS / g.y) || (g.z != 0 && g.x * g.y > GROUPS / g.z)) {
                g = uint3(0, 0, 0);
            }
            cost = g.x * g.y * g.z * 64u;
            record[0] = g.x;
            record[1] = g.y;
            record[2] = g.z;
        } else {
            // The console supplies only X for mesh dispatches.
            if (record[0] > 65535u) {
                record[0] = 0;
                record[1] = 0;
                record[2] = 0;
            } else {
                record[1] = 1;
                record[2] = 1;
            }
            asked = record[0];
            cost = record[0] * 128u;
        }
        cost *= job.x >> 16;
    }
    costs[gi] = cost;
    GroupMemoryBarrierWithGroupSync();
    if (active && kind > 2) {
        uint was;
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    uint first = id.x - gi;
    uint n = count > first ? min(64u, count - first) : 0u;
    if (gi == 0 && n > 0) {
        uint before;
        budget.InterlockedOr(0, 0, before);
        [allow_uav_condition]
        while (before < BUDGET) {
            uint next = before;
            for (uint j = 0; j < n; j++) {
                uint c = costs[j];
                if (c > 0 && next < BUDGET) {
                    next = (BUDGET - next < c) ? (REST ? BUDGET : next) : (next + c);
                }
            }
            if (next == before) break;
            uint prev;
            budget.InterlockedCompareExchange(0, before, next, prev);
            if (prev == before) break;
            before = prev;
        }
        uint at = before;
        uint refused = 0;
        uint biggest = 0;
        for (uint k = 0; k < n; k++) {
            uint c = costs[k];
            uint fit = 1;
            if (c > 0) {
                fit = (at < BUDGET && BUDGET - at >= c) ? 1u : 0u;
                at = (at >= BUDGET || BUDGET - at < c) ? (REST ? BUDGET : at) : (at + c);
                refused += 1 - fit;
                biggest = max(biggest, c);
            }
            fits[k] = fit;
        }
        // Diagnostics: the records that run empty for want of budget, and
        // the largest cost there was (small ones are not told).
        uint told;
        if (refused > 0) {
            budget.InterlockedAdd(12, refused, told);
        }
        if (biggest >= (1u << 22)) {
            budget.InterlockedMax(16, biggest, told);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && n > 0 && all_asked > 0) {
        uint was;
        budget.InterlockedMax(4, largest_asked, was);
        budget.InterlockedAdd(8, all_asked, was);
    }
    if (!active) {
        return;
    }
    if (fits[gi] == 0) {
        record[0] = 0;
        record[1] = 0;
        if (kind > 1) {
            record[2] = 0;
        }
    }
    for (uint s = 0; s < words; s++) {
        dst_args.Store(job.z + s * 4, record[s]);
    }
}
"#;

/// The bytes of a table of `jobs` jobs.
pub(crate) const fn table_bytes(jobs: u32) -> u64 {
    16 + 16 * jobs as u64
}

/// What a pass looks like: its jobs, the sources it reads, and how it charges
/// the budget. (From ReVIctory.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub(crate) jobs: u32,
    pub(crate) sources: usize,
    /// One group, with a prefix sum ([`SCAN_BODY`]); else groups of 64.
    pub(crate) scan: bool,
}

impl Shape {
    /// The shape lists were recorded with before the switches: [`SOURCE`].
    pub(crate) const OLD: Shape = Shape { jobs: JOBS, sources: SOURCES, scan: false };

    /// The shape this run's passes have (`DARNER_CLAMP_SCAN`,
    /// `DARNER_INDIRECT_BATCH_WIDE`).
    pub(crate) fn current() -> Shape {
        static SHAPE: std::sync::OnceLock<Shape> = std::sync::OnceLock::new();
        *SHAPE.get_or_init(|| {
            let on = |name: &str| std::env::var_os(name).is_some_and(|v| v == "1");
            let wide = on("DARNER_INDIRECT_BATCH_WIDE");
            let scan = on("DARNER_CLAMP_SCAN") && super::rest() == 1;
            if on("DARNER_CLAMP_SCAN") && !scan {
                tracing::warn!("DARNER_CLAMP_SCAN needs DARNER_INDIRECT_REST=1: the passes of 64 stay");
            }
            let shape = Shape {
                jobs: if wide { WIDE_JOBS } else { JOBS },
                sources: if wide { MOST_SOURCES } else { SOURCES },
                scan,
            };
            if shape != Shape::OLD {
                tracing::info!(
                    jobs = shape.jobs,
                    sources = shape.sources,
                    scan = shape.scan,
                    "batched argument clamps: wider tables (DARNER_INDIRECT_BATCH_WIDE) / one group with a prefix sum (DARNER_CLAMP_SCAN)"
                );
            }
            shape
        })
    }

    /// The bytes of its table.
    pub(crate) fn table(&self) -> u64 {
        table_bytes(self.jobs)
    }

    /// The groups the pass is dispatched with.
    pub(crate) fn groups(&self) -> u32 {
        if self.scan { 1 } else { self.jobs.div_ceil(64) }
    }

    /// Its HLSL: [`SOURCE`] itself for [`Shape::OLD`].
    pub(crate) fn source(&self) -> String {
        if *self == Shape::OLD {
            return SOURCE.to_string();
        }
        let n = self.sources;
        let srvs: Vec<String> = (0..=n).map(|i| format!("SRV(t{i})")).collect();
        let mut s = format!("#define RS \"{}, UAV(u0), UAV(u1)\"\n#define JOBS {}u\n", srvs.join(", "), self.jobs);
        for i in 0..n {
            s += &format!("ByteAddressBuffer src{i} : register(t{i});\n");
        }
        s += &format!(
            "// The count, 12 bytes of nothing, then per job: source (bits 0-3), kind\n\
             // (4-7), words (8-11) and the executions that read it (16-31); the\n\
             // record's offset in the source; its place in the scratch buffer; nothing.\n\
             ByteAddressBuffer jobs : register(t{n});\n"
        );
        s += "uint load(uint source, uint at) {\n";
        for i in 0..n - 1 {
            s += &format!("    if (source == {i}) return src{i}.Load(at);\n");
        }
        s += &format!("    return src{}.Load(at);\n}}\n", n - 1);
        s += OUT;
        s += BOUND;
        s += if self.scan { SCAN_BODY } else { BODY };
        s
    }
}

/// What a record of `kind` becomes and costs, as [`SOURCE`] (and the clamp
/// of one execution, `super::SOURCE`) bounds them: `record`, `kind` and
/// `words` set, `cost` and `asked` out. (ReVIctory's, with this tree's
/// bounds of a mesh dispatch.)
const BOUND: &str = r#"
static const uint BUDGET = 1u << 27;
static const uint GROUPS = 1u << 20;
void bound(uint kind, inout uint record[5], out uint cost, out uint asked) {
    cost = 0;
    asked = 0;
    if (kind <= 1) {
        if (record[0] >= 1u << 23) {
            record[0] = 0;
            record[1] = 0;
        }
        record[1] = min(record[1], (1u << 26) / max(record[0], 1u));
        cost = record[0] * record[1];
    } else if (kind == 2) {
        uint3 g = uint3(record[0], record[1], record[2]);
        g = min(g, uint3(g.x <= WIDEST ? WIDEST : 65535u, 65535u, 65535u));
        if ((g.y != 0 && g.x > GROUPS / g.y) || (g.z != 0 && g.x * g.y > GROUPS / g.z)) {
            g = uint3(0, 0, 0);
        }
        cost = g.x * g.y * g.z * 64u;
        record[0] = g.x;
        record[1] = g.y;
        record[2] = g.z;
    } else {
        // The console supplies only X for mesh dispatches.
        if (record[0] > 65535u) {
            record[0] = 0;
            record[1] = 0;
            record[2] = 0;
        } else {
            record[1] = 1;
            record[2] = 1;
        }
        asked = record[0];
        cost = record[0] * 128u;
    }
}
"#;

/// The views the passes write.
const OUT: &str = r#"
RWByteAddressBuffer dst_args : register(u0);
RWByteAddressBuffer budget : register(u1);
"#;

/// Groups of 64, each charging the budget with a compare and swap (after
/// [`OUT`] and [`BOUND`]): [`SOURCE`]'s, of any number of jobs and sources.
const BODY: &str = r#"
groupshared uint costs[64];
groupshared uint fits[64];
groupshared uint largest_asked;
groupshared uint all_asked;
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint count = jobs.Load(0);
    bool active = id.x < count;
    uint4 job = uint4(0, 0, 0, 0);
    uint record[5] = {0, 0, 0, 0, 0};
    uint cost = 0;
    uint asked = 0;
    uint kind = 0;
    uint words = 0;
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
    }
    if (active) {
        job = jobs.Load4(16 + id.x * 16);
        kind = (job.x >> 4) & 15;
        words = min((job.x >> 8) & 15, 5);
        for (uint w = 0; w < words; w++) {
            record[w] = load(job.x & 15, job.y + w * 4);
        }
        bound(kind, record, cost, asked);
        cost *= job.x >> 16;
    }
    costs[gi] = cost;
    GroupMemoryBarrierWithGroupSync();
    if (active && kind > 2) {
        uint was;
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    uint first = id.x - gi;
    uint n = count > first ? min(64u, count - first) : 0u;
    if (gi == 0 && n > 0) {
        uint before;
        budget.InterlockedOr(0, 0, before);
        [allow_uav_condition]
        while (before < BUDGET) {
            uint next = before;
            for (uint j = 0; j < n; j++) {
                uint c = costs[j];
                if (c > 0 && next < BUDGET) {
                    next = (BUDGET - next < c) ? (REST ? BUDGET : next) : (next + c);
                }
            }
            if (next == before) break;
            uint prev;
            budget.InterlockedCompareExchange(0, before, next, prev);
            if (prev == before) break;
            before = prev;
        }
        uint at = before;
        uint refused = 0;
        uint biggest = 0;
        for (uint k = 0; k < n; k++) {
            uint c = costs[k];
            uint fit = 1;
            if (c > 0) {
                fit = (at < BUDGET && BUDGET - at >= c) ? 1u : 0u;
                at = (at >= BUDGET || BUDGET - at < c) ? (REST ? BUDGET : at) : (at + c);
                refused += 1 - fit;
                biggest = max(biggest, c);
            }
            fits[k] = fit;
        }
        // Diagnostics: the records that run empty for want of budget, and
        // the largest cost there was (small ones are not told).
        uint told;
        if (refused > 0) {
            budget.InterlockedAdd(12, refused, told);
        }
        if (biggest >= (1u << 22)) {
            budget.InterlockedMax(16, biggest, told);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && n > 0 && all_asked > 0) {
        uint was;
        budget.InterlockedMax(4, largest_asked, was);
        budget.InterlockedAdd(8, all_asked, was);
    }
    if (!active) {
        return;
    }
    if (fits[gi] == 0) {
        record[0] = 0;
        record[1] = 0;
        if (kind > 1) {
            record[2] = 0;
        }
    }
    for (uint s = 0; s < words; s++) {
        dst_args.Store(job.z + s * 4, record[s]);
    }
}
"#;

/// One group: a prefix sum of the costs says which records fit (after
/// [`OUT`] and [`BOUND`]). Sums saturate at `SAT`, one past the budget: two
/// of them still fit 32 bits. Only with `REST` (a record that does not fit
/// takes the rest, so none with a cost after it fits): what the passes of 64
/// charge, in one compare and swap of the total.
const SCAN_BODY: &str = r#"
static const uint SAT = BUDGET + 1u;
groupshared uint sums[JOBS];
groupshared uint before_all;
groupshared uint largest_asked;
groupshared uint all_asked;
groupshared uint refused_all;
groupshared uint biggest_all;
[RootSignature(RS)]
[numthreads(JOBS, 1, 1)]
void main(uint3 group : SV_GroupID, uint gi : SV_GroupIndex) {
    // The count and the job at once (the table is JOBS jobs long, so the
    // job is there to read whatever the count). One group charges: lists
    // recorded for passes of groups of 64 dispatch more, which do nothing.
    uint count = jobs.Load(0);
    uint4 job = jobs.Load4(16 + gi * 16);
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
        refused_all = 0;
        biggest_all = 0;
    }
    bool active = group.x == 0 && gi < count;
    uint record[5] = {0, 0, 0, 0, 0};
    uint cost = 0;
    uint asked = 0;
    uint kind = (job.x >> 4) & 15;
    uint words = active ? min((job.x >> 8) & 15, 5) : 0;
    for (uint w = 0; w < words; w++) {
        record[w] = load(job.x & 15, job.y + w * 4);
    }
    if (active) {
        bound(kind, record, cost, asked);
        cost *= job.x >> 16;
    }
    sums[gi] = min(cost, SAT);
    GroupMemoryBarrierWithGroupSync();
    uint was;
    if (active && kind > 2) {
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    // Inclusive prefix sums, in lane order.
    [unroll]
    for (uint d = 1; d < JOBS; d <<= 1) {
        uint add = gi >= d ? sums[gi - d] : 0u;
        GroupMemoryBarrierWithGroupSync();
        sums[gi] = min(sums[gi] + add, SAT);
        GroupMemoryBarrierWithGroupSync();
    }
    if (gi == 0) {
        // The total charged in one compare and swap: what was there plus
        // all of it, or the whole budget if that does not fit.
        uint total = sums[JOBS - 1];
        uint before;
        budget.InterlockedOr(0, 0, before);
        [allow_uav_condition]
        while (before < BUDGET) {
            uint next = before + total > BUDGET ? BUDGET : before + total;
            if (next == before) break;
            uint prev;
            budget.InterlockedCompareExchange(0, before, next, prev);
            if (prev == before) break;
            before = prev;
        }
        before_all = before;
    }
    GroupMemoryBarrierWithGroupSync();
    uint before = before_all;
    // A record fits whole after those before it, or runs empty; the first
    // that does not fit takes the rest, so none with a cost after it fits.
    bool fit = cost == 0 || (before < BUDGET && before + sums[gi] <= BUDGET);
    if (active && !fit) {
        InterlockedAdd(refused_all, 1u, was);
    }
    if (active && cost > 0) {
        InterlockedMax(biggest_all, cost, was);
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && group.x == 0) {
        // Diagnostics as the passes of 64 note them: the records that run
        // empty for want of budget, the largest cost (2^22 or more), the
        // largest group count a mesh record asked for and the groups asked.
        uint told;
        if (refused_all > 0) {
            budget.InterlockedAdd(12, refused_all, told);
        }
        if (biggest_all >= (1u << 22)) {
            budget.InterlockedMax(16, biggest_all, told);
        }
        if (all_asked > 0) {
            budget.InterlockedMax(4, largest_asked, told);
            budget.InterlockedAdd(8, all_asked, told);
        }
    }
    if (!active) {
        return;
    }
    if (!fit) {
        record[0] = 0;
        record[1] = 0;
        if (kind > 1) {
            record[2] = 0;
        }
    }
    for (uint s = 0; s < words; s++) {
        dst_args.Store(job.z + s * 4, record[s]);
    }
}
"#;

/// The words of a record of `kind` (PC argument numbering).
pub(crate) fn words(kind: u32) -> Option<u32> {
    super::min_stride(kind).map(|bytes| bytes / 4)
}

/// A job's first word.
pub(crate) fn job(source: u32, kind: u32, times: u32) -> u32 {
    source | (kind << 4) | (words(kind).unwrap_or(0) << 8) | (times << 16)
}

/// The jobs of a pass as the CPU fills them ([`SOURCE`]), and where it
/// keeps which record is where.
#[derive(Default)]
pub(crate) struct Table {
    /// The table in upload memory ([`table_bytes`] of `jobs` bytes).
    at: usize,
    /// The jobs it has room for.
    jobs: u32,
    /// How many of `sources` the pass reads.
    nsources: usize,
    /// The place of the first clamped record in the scratch buffer.
    base: u32,
    /// The host copies it can read, by number ([`crate::shadow::Shadow::id`];
    /// 0: none).
    sources: [u64; MOST_SOURCES],
    /// How many executions each job is charged for so far.
    times: Vec<u32>,
    /// The job of a record (source, offset, kind).
    known: std::collections::HashMap<(u32, u32, u32), u32>,
}

impl Table {
    /// A table at `at`, with no job yet.
    ///
    /// # Safety
    /// `at` is [`TABLE`] bytes of mapped upload memory, 4-byte aligned, that
    /// live until the list that reads them is recorded and is not run
    /// before.
    #[cfg(test)]
    pub(crate) unsafe fn new(at: *mut u8, base: u32, sources: [u64; SOURCES]) -> Table {
        // SAFETY: the caller's.
        unsafe { Table::with_jobs(at, base, &sources, JOBS) }
    }

    /// A table of `jobs` jobs at `at` that names `sources` (at most
    /// [`MOST_SOURCES`]), with no job yet.
    ///
    /// # Safety
    /// `at` is [`table_bytes`] of `jobs` bytes of mapped upload memory,
    /// 4-byte aligned, that live until the list that reads them is recorded
    /// and is not run before.
    pub(crate) unsafe fn with_jobs(at: *mut u8, base: u32, sources: &[u64], jobs: u32) -> Table {
        // SAFETY: the caller's.
        unsafe { at.cast::<u32>().write_volatile(0) };
        let mut named = [0; MOST_SOURCES];
        for (to, from) in named.iter_mut().zip(sources) {
            *to = *from;
        }
        Table { at: at as usize, base, jobs, nsources: sources.len().min(MOST_SOURCES), sources: named, ..Table::default() }
    }

    /// The place in the scratch buffer of the record of `kind` at `offset`
    /// of the host copy `id`, once the pass has run: a job of it is added if
    /// there is none. `None` if the pass cannot read that copy or has no
    /// room for another job.
    pub(crate) fn place(&mut self, id: u64, offset: u64, kind: u32) -> Option<u64> {
        let source = self.sources[..self.nsources].iter().position(|&s| s == id)? as u32;
        let offset = u32::try_from(offset).ok().filter(|o| o.is_multiple_of(4))?;
        offset.checked_add(words(kind)? * 4)?;
        let key = (source, offset, kind);
        let table = self.at as *mut u32;
        let place = |i: u32| u64::from(self.base + i * SLOT);
        if let Some(&i) = self.known.get(&key)
            && self.times[i as usize] < TIMES
        {
            self.times[i as usize] += 1;
            // SAFETY: the job's own word of the table ([`Table::new`]).
            unsafe { table.add(4 + 4 * i as usize).write_volatile(job(source, kind, self.times[i as usize])) };
            return Some(place(i));
        }
        let i = self.times.len() as u32;
        if i == self.jobs {
            return None;
        }
        self.times.push(1);
        self.known.insert(key, i);
        // SAFETY: inside the table: fewer than `jobs` jobs before it.
        unsafe {
            let to = table.add(4 + 4 * i as usize);
            to.write_volatile(job(source, kind, 1));
            to.add(1).write_volatile(offset);
            to.add(2).write_volatile(self.base + i * SLOT);
            to.add(3).write_volatile(0);
            table.write_volatile(i + 1);
        }
        Some(place(i))
    }
}

/// Title ranges shaders were declared to write since a pass was recorded
/// (`DARNER_INDIRECT_BATCH=3`): a record in none of them is as the pass
/// read it. Past [`WriteLog::MOST`] ranges every record counts as written.
#[derive(Default)]
pub(crate) struct WriteLog {
    /// Start and end of each range.
    ranges: Vec<(u64, u64)>,
    full: bool,
}

impl WriteLog {
    const MOST: usize = 4096;

    /// Shaders may write `len` bytes from `address` on.
    pub(crate) fn note(&mut self, address: u64, len: u64) {
        let end = address.saturating_add(len);
        if self.full || end == address {
            return;
        }
        // The same views are declared by dispatch after dispatch.
        if let Some(last) = self.ranges.last_mut()
            && address <= last.1
            && last.0 <= end
        {
            *last = (last.0.min(address), last.1.max(end));
            return;
        }
        if self.ranges.iter().any(|&(a, b)| a <= address && end <= b) {
            return;
        }
        if self.ranges.len() == Self::MOST {
            self.ranges = Vec::new();
            self.full = true;
            return;
        }
        self.ranges.push((address, end));
    }

    /// Whether shaders may have written any of `len` bytes from `address` on.
    pub(crate) fn touches(&self, address: u64, len: u64) -> bool {
        let end = address.saturating_add(len);
        self.full || self.ranges.iter().any(|&(a, b)| address < b && a < end)
    }
}

/// Records the pass over the table at `jobs` (a host address) into `dst`,
/// which is in state `before` and left in `INDIRECT_ARGUMENT`: ordered after
/// earlier shader writes to `source_bufs` (the title's argument passes) and
/// `budget.0` (earlier clamps on this list) when `wait` is set, before what
/// reads the clamped records.
#[cfg(test)]
pub(super) fn record(
    c: &Clamp,
    l: &ID3D12GraphicsCommandList,
    (dst, before): (&ID3D12Resource, D3D12_RESOURCE_STATES),
    budget: (&ID3D12Resource, u64),
    (source_bufs, sources): (&[&ID3D12Resource], [u64; SOURCES]),
    jobs: u64,
    wait: bool,
) {
    record_shaped(c, Shape::OLD, l, (dst, before), budget, (source_bufs, &sources), jobs, wait);
}

/// [`record`] of a pass of `shape` (`sources`: as many as it reads).
#[allow(clippy::too_many_arguments)]
pub(super) fn record_shaped(
    c: &Clamp,
    shape: Shape,
    l: &ID3D12GraphicsCommandList,
    (dst, before): (&ID3D12Resource, D3D12_RESOURCE_STATES),
    (budget_buf, budget_gpu): (&ID3D12Resource, u64),
    (source_bufs, sources): (&[&ID3D12Resource], &[u64]),
    jobs: u64,
    wait: bool,
) {
    #[cfg(feature = "diagnostics")]
    let waits = crate::copystat::barrier_test() & 2 == 0;
    #[cfg(not(feature = "diagnostics"))]
    let waits = true;
    let mut uavs: [&ID3D12Resource; MOST_SOURCES + 1] = [budget_buf; MOST_SOURCES + 1];
    let n = source_bufs.len().min(shape.sources);
    uavs[..n].copy_from_slice(&source_bufs[..n]);
    uavs[n] = budget_buf;
    let (first, first_len) =
        pre_clamp_barriers::<{ MOST_SOURCES + 2 }>(&uavs[..=n], dst, before, wait && waits);
    let after = transition(
        dst,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
    );
    // SAFETY: an open list; our root signature and pipeline; live buffers:
    // the sources and the table are read in the common state (promoted).
    unsafe {
        crate::barstat::rb(l, &first[..first_len]);
        l.SetComputeRootSignature(&c.root);
        l.SetPipelineState(&c.pso);
        for i in 0..shape.sources {
            l.SetComputeRootShaderResourceView(i as u32, sources.get(i).or(sources.first()).copied().unwrap_or(0));
        }
        let n = shape.sources as u32;
        l.SetComputeRootShaderResourceView(n, jobs);
        l.SetComputeRootUnorderedAccessView(n + 1, dst.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(n + 2, budget_gpu);
        l.Dispatch(shape.groups(), 1, 1);
        // `dst`'s transition makes the clamped records visible to
        // `ExecuteIndirect`; `budget_buf` is ordered by the next clamp's
        // scoped UAV barrier or `card_budget_out`'s copy transition.
        crate::barstat::rb(l, &[after]);
    }
}

#[cfg(test)]
mod tests {
    use super::{Shape, WriteLog};

    #[test]
    fn the_default_shape_is_the_old_source() {
        assert_eq!(Shape::OLD.source(), super::SOURCE);
        assert_eq!(Shape::OLD.groups(), 4);
        assert_eq!(Shape::OLD.table(), super::TABLE);
        let wide = Shape { jobs: super::WIDE_JOBS, sources: super::MOST_SOURCES, scan: true };
        let s = wide.source();
        assert!(s.contains("SRV(t8), UAV(u0), UAV(u1)") && s.contains("#define JOBS 1024u") && s.contains("return src7.Load(at);"));
        assert_eq!(wide.groups(), 1);
    }

    #[test]
    fn write_log() {
        let mut log = WriteLog::default();
        assert!(!log.touches(0x1000, 16));
        log.note(0x1000, 0x100);
        log.note(0x1000, 0x100);
        log.note(0x1080, 0x100);
        assert_eq!(log.ranges, [(0x1000, 0x1180)]);
        assert!(log.touches(0x1170, 16));
        assert!(log.touches(0xff8, 16));
        assert!(!log.touches(0x1180, 16));
        assert!(!log.touches(0xff0, 16));
        log.note(0x8000, 0);
        assert!(!log.touches(0x8000, 4));
        log.note(0x9000, 0x10);
        log.note(0x1010, 0x10);
        assert_eq!(log.ranges, [(0x1000, 0x1180), (0x9000, 0x9010)]);
    }

    #[test]
    fn write_log_full() {
        let mut log = WriteLog::default();
        for i in 0..WriteLog::MOST as u64 {
            log.note(i * 0x100, 0x10);
        }
        assert!(!log.touches(0x80, 16));
        log.note(u64::MAX - 0x100, 0x10);
        assert!(log.full);
        assert!(log.touches(0x80, 16));
    }
}
