use std::collections::{HashMap, HashSet};

/// Tracks per-surface H.264 sync & sequence continuity on the mobile receiver.
#[derive(Debug, Default)]
pub struct SurfaceJitterTracker {
    synced_surfaces: HashSet<String>,
    last_sequences: HashMap<String, u64>,
    drop_counts: HashMap<String, u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameAcceptDecision {
    Deliver,
    DropUntilKeyframeAndRecover,
    DeliverAndRequestKeyframe,
}

impl SurfaceJitterTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_surface(&mut self, surface_id: &str) {
        self.synced_surfaces.remove(surface_id);
        self.last_sequences.remove(surface_id);
        self.drop_counts.remove(surface_id);
    }

    pub fn evaluate_frame(
        &mut self,
        surface_id: &str,
        codec: &str,
        sequence: u64,
        is_keyframe: bool,
    ) -> FrameAcceptDecision {
        let prev = self.last_sequences.insert(surface_id.to_string(), sequence);

        if codec != "h264" {
            self.synced_surfaces.insert(surface_id.to_string());
            return FrameAcceptDecision::Deliver;
        }

        if is_keyframe {
            self.synced_surfaces.insert(surface_id.to_string());
            return FrameAcceptDecision::Deliver;
        }

        if !self.synced_surfaces.contains(surface_id) {
            *self.drop_counts.entry(surface_id.to_string()).or_insert(0) += 1;
            return FrameAcceptDecision::DropUntilKeyframeAndRecover;
        }

        if let Some(prev_seq) = prev {
            if prev_seq > 0 && sequence > prev_seq + 1 {
                *self.drop_counts.entry(surface_id.to_string()).or_insert(0) += 1;
                self.synced_surfaces.remove(surface_id);
                return FrameAcceptDecision::DropUntilKeyframeAndRecover;
            }
        }

        FrameAcceptDecision::Deliver
    }

    #[must_use]
    pub fn drop_count(&self, surface_id: &str) -> u64 {
        self.drop_counts.get(surface_id).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h264_jitter_tracker_enforces_idr_sync_and_recovers_on_gap() {
        let mut tracker = SurfaceJitterTracker::new();
        assert_eq!(
            tracker.evaluate_frame("s1", "h264", 1, false),
            FrameAcceptDecision::DropUntilKeyframeAndRecover
        );
        assert_eq!(
            tracker.evaluate_frame("s1", "h264", 2, true),
            FrameAcceptDecision::Deliver
        );
        assert_eq!(
            tracker.evaluate_frame("s1", "h264", 3, false),
            FrameAcceptDecision::Deliver
        );
        // Sequence gap 3 -> 5 forces IDR recovery
        assert_eq!(
            tracker.evaluate_frame("s1", "h264", 5, false),
            FrameAcceptDecision::DropUntilKeyframeAndRecover
        );
        assert_eq!(tracker.drop_count("s1"), 2);
        assert_eq!(
            tracker.evaluate_frame("s1", "h264", 6, true),
            FrameAcceptDecision::Deliver
        );
    }
}
