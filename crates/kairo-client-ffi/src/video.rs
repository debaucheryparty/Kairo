use std::collections::HashMap;

/// Tracks per-surface H.264 sync & sequence continuity on the mobile receiver.
#[derive(Debug, Default)]
pub struct SurfaceJitterTracker {
    surfaces: HashMap<String, SurfaceSyncState>,
}

#[derive(Debug, Default)]
struct SurfaceSyncState {
    last_sequence: Option<u64>,
    synced: bool,
    drops: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameAcceptDecision {
    Deliver,
    DropUntilKeyframeAndRecover,
}

impl SurfaceJitterTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_surface(&mut self, surface_id: &str) {
        self.surfaces.remove(surface_id);
    }

    pub fn evaluate_frame(
        &mut self,
        surface_id: &str,
        codec: &str,
        sequence: u64,
        is_keyframe: bool,
    ) -> FrameAcceptDecision {
        if codec != "h264" {
            if let Some(state) = self.surfaces.get_mut(surface_id) {
                state.last_sequence = None;
                state.synced = false;
            }
            return FrameAcceptDecision::Deliver;
        }

        let state = if let Some(state) = self.surfaces.get_mut(surface_id) {
            state
        } else {
            self.surfaces.entry(surface_id.to_owned()).or_default()
        };
        let previous = state.last_sequence.replace(sequence);
        if is_keyframe {
            state.synced = true;
            return FrameAcceptDecision::Deliver;
        }

        if !state.synced || previous.and_then(|last| last.checked_add(1)) != Some(sequence) {
            state.synced = false;
            state.drops = state.drops.saturating_add(1);
            return FrameAcceptDecision::DropUntilKeyframeAndRecover;
        }

        FrameAcceptDecision::Deliver
    }

    #[must_use]
    pub fn drop_count(&self, surface_id: &str) -> u64 {
        self.surfaces.get(surface_id).map_or(0, |state| state.drops)
    }

    /// Number of surfaces with retained decoder sync state.
    #[must_use]
    pub fn tracked_surface_count(&self) -> usize {
        self.surfaces.len()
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
