use super::*;
use crate::infrastructure::paint::Gpu;

#[test]
fn a_buffer_grows_to_a_power_of_two_of_at_least_1024_and_never_shrinks() {
    assert_eq!(capacity_for(0, 1), Some(1024));
    assert_eq!(capacity_for(1024, 1024), None);
    assert_eq!(capacity_for(1024, 1025), Some(2048));
    assert_eq!(capacity_for(2048, 10), None);
}

#[test]
fn a_kind_s_buffer_is_kept_across_frames_until_one_outgrows_it() {
    let gpu = Gpu::new().expect("a Metal device");
    let rects = |count| {
        vec![
            RectInstance {
                pos: [0.0, 0.0],
                size: [1.0, 1.0],
                color: [1.0, 1.0, 1.0, 1.0],
            };
            count
        ]
    };
    let mut kind = Instances::new("test/rects");

    kind.upload(&gpu.device, &gpu.queue, &[]);
    assert!(kind.buffer().is_none(), "nothing to draw makes no buffer");

    kind.upload(&gpu.device, &gpu.queue, &rects(100));
    let first = kind.buffer().cloned().expect("a buffer for 100");
    kind.upload(&gpu.device, &gpu.queue, &rects(60));
    assert_eq!(kind.buffer(), Some(&first), "fewer reuse the buffer");
    kind.upload(&gpu.device, &gpu.queue, &rects(100));
    assert_eq!(kind.buffer(), Some(&first), "as many reuse the buffer");

    kind.upload(&gpu.device, &gpu.queue, &rects(3000));
    let grown = kind.buffer().expect("a buffer for 3000");
    assert_ne!(grown, &first, "more than it holds grows it");
    assert_eq!(grown.size(), 4096 * size_of::<RectInstance>() as u64);
}
