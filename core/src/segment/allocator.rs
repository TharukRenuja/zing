use crate::constants;
use crate::segment::manager::SegmentManager;

pub struct SlowStartAllocator;

impl SlowStartAllocator {
    /// Given the total file size, split into chunks for the initial batch.
    /// Returns the total number of connections for the first batch (always 1),
    /// and the segment info for that batch.
    pub fn initial_split(mgr: &mut SegmentManager, total_size: u64) -> (usize, Option<usize>) {
        // First connection gets the entire file as one segment
        let conn_id = mgr.add_connection().unwrap_or(0);
        let seg_id = mgr.allocate_segment(0, total_size, conn_id);
        (conn_id, seg_id)
    }

    /// Split an existing segment in half, assigning the second half to a new connection.
    /// Returns the new connection id and new segment id.
    /// Returns None if at max_connections or segment too small.
    pub fn split_segment(
        mgr: &mut SegmentManager,
        existing_conn_id: usize,
        steal_threshold_bytes: u64,
    ) -> Option<(usize, Option<usize>)> {
        // Check if we're at the connection limit
        if let Some(max) = mgr.max_connections {
            if mgr.connections.len() >= max {
                return None;
            }
        }

        let seg_id = mgr.active_segment_for(existing_conn_id).map(|s| s.id)?;
        let remaining = mgr
            .active_segment_for(existing_conn_id)
            .map(|s| s.remaining())?;
        if remaining < steal_threshold_bytes {
            return None;
        }

        let (offset, length) = {
            let seg = mgr.active_segment_for(existing_conn_id)?;
            let half_point = seg.offset + seg.length - remaining / 2;
            let second_half_length = seg.offset + seg.length - half_point;
            if second_half_length < mgr.min_segment_size {
                return None;
            }
            (half_point, second_half_length)
        };

        // Shrink the existing segment
        if let Some(seg) = mgr.segments.iter_mut().find(|s| s.id == seg_id) {
            seg.length = offset - seg.offset;
            if seg.downloaded > seg.length {
                seg.downloaded = seg.length;
            }
        }

        // Create new connection and assign second half
        let new_conn_id = mgr.add_connection()?;
        let new_seg_id = mgr.allocate_segment(offset, length, new_conn_id);
        Some((new_conn_id, new_seg_id))
    }

    /// Calculate the number of connections from a measured single-stream rate,
    /// an independent probe estimate, and a size-based lower bound.
    pub fn calculate_optimal_conns(
        total_size: u64,
        measured_speed: f64,
        probe_bandwidth: f64,
        max_connections: Option<usize>,
    ) -> usize {
        let cap = max_connections
            .unwrap_or(constants::MAX_AUTO_CONNECTIONS)
            .max(1);
        if measured_speed <= 0.0 {
            return 2.min(cap);
        }

        let size_mb = total_size as f64 / 1048576.0;
        let speed_mbps = (measured_speed / 1048576.0).max(0.1);
        let size_based = (size_mb / 128.0 / speed_mbps).ceil() as usize;
        let probe_based = if probe_bandwidth > 0.0 {
            (probe_bandwidth / measured_speed).ceil() as usize
        } else {
            0
        };

        let optimal = size_based.max(probe_based).max(2);
        optimal.min(cap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: f64 = 1024.0 * 1024.0;

    #[test]
    fn low_probe_estimate_does_not_force_single_connection() {
        let total = (500.0 * MIB) as u64;
        assert_eq!(
            SlowStartAllocator::calculate_optimal_conns(total, MIB, 0.1 * MIB, Some(4)),
            4
        );
    }

    #[test]
    fn a_probe_estimate_dominates_the_size_based_term() {
        // This is the arithmetic behind the bug, recorded so it cannot drift:
        // a probe reading of 34.5 MB/s against a 1 MB/s transfer divides to 35,
        // which clamps to the cap and overrides what the size term had chosen.
        // With a rate limit active the caller zeroes the estimate instead, which
        // leaves the size-based term standing alone at 4.
        let total = (500.0 * MIB) as u64;
        assert_eq!(
            SlowStartAllocator::calculate_optimal_conns(total, MIB, 34.5 * MIB, None),
            constants::MAX_AUTO_CONNECTIONS,
            "a large probe estimate should reach the cap"
        );
        assert_eq!(
            SlowStartAllocator::calculate_optimal_conns(total, MIB, 0.0, None),
            4,
            "with no usable estimate the size-based term should stand alone"
        );
    }

    #[test]
    fn automatic_mode_is_bounded() {
        let total = (8.0 * 1024.0 * MIB) as u64;
        assert_eq!(
            SlowStartAllocator::calculate_optimal_conns(total, MIB, 0.1 * MIB, None),
            constants::MAX_AUTO_CONNECTIONS
        );
    }

    #[test]
    fn explicit_single_connection_is_respected() {
        let total = (500.0 * MIB) as u64;
        assert_eq!(
            SlowStartAllocator::calculate_optimal_conns(total, MIB, 0.1 * MIB, Some(1)),
            1
        );
    }

    #[test]
    fn missing_measurement_starts_with_two_connections() {
        assert_eq!(
            SlowStartAllocator::calculate_optimal_conns(500, 0.0, MIB, Some(4)),
            2
        );
    }

    #[test]
    fn missing_measurement_respects_single_connection_cap() {
        assert_eq!(
            SlowStartAllocator::calculate_optimal_conns(500, 0.0, MIB, Some(1)),
            1
        );
    }
}
