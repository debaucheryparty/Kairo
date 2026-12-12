use kairo_client_ffi::video::{
    FrameAcceptDecision::{Deliver, DropUntilKeyframeAndRecover},
    SurfaceJitterTracker,
};

#[test]
fn jitter_soak_recovers_and_releases_recycled_surfaces() {
    let mut tracker = SurfaceJitterTracker::new();
    const SURFACES_PER_BATCH: usize = 8;

    for batch in 0..2_000 {
        let ids: Vec<_> = (0..SURFACES_PER_BATCH)
            .map(|slot| format!("surface-{batch}-{slot}"))
            .collect();

        for id in &ids {
            for (codec, sequence, keyframe, expected) in [
                ("h264", 0, true, Deliver),
                ("h264", 2, false, DropUntilKeyframeAndRecover),
                ("h264", 3, true, Deliver),
                ("h264", 4, false, Deliver),
                ("h264", 0, false, DropUntilKeyframeAndRecover),
                ("h264", 1, false, DropUntilKeyframeAndRecover),
                ("h264", 2, true, Deliver),
                ("h264", 2, false, DropUntilKeyframeAndRecover),
                ("h264", u64::MAX, true, Deliver),
                ("h264", 0, false, DropUntilKeyframeAndRecover),
                ("h264", 1, true, Deliver),
                ("raw_rgba", 2, false, Deliver),
                ("h264", 3, false, DropUntilKeyframeAndRecover),
            ] {
                assert_eq!(
                    tracker.evaluate_frame(id, codec, sequence, keyframe),
                    expected
                );
            }
            assert_eq!(tracker.drop_count(id), 6);
            assert!(tracker.tracked_surface_count() <= SURFACES_PER_BATCH);
        }

        for id in ids {
            tracker.reset_surface(&id);
            assert_eq!(tracker.drop_count(&id), 0);
        }
        assert_eq!(tracker.tracked_surface_count(), 0);
    }
}
