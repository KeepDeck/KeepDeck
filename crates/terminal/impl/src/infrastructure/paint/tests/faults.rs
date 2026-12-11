//! The GPU's faults reach the painter's sink as codes, and none of them
//! panics.

use std::sync::mpsc;
use std::time::Duration;

use super::*;
use crate::infrastructure::macos::fonts::sf_mono;

/// A painter of its own, whose faults arrive on the returned channel.
fn painter_reporting() -> (Painter, mpsc::Receiver<GpuFault>) {
    let (sink, faults) = mpsc::channel();
    let painter = Painter::new(sf_mono(), move |fault| {
        let _ = sink.send(fault);
    })
    .expect("a painter of SF Mono");
    (painter, faults)
}

#[test]
fn destroying_the_device_reports_it_lost() {
    let (painter, faults) = painter_reporting();
    painter.gpu.device.destroy();
    painter
        .gpu
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the device is polled");
    assert_eq!(
        faults.recv_timeout(Duration::from_secs(2)),
        Ok(GpuFault::Lost(LostReason::Destroyed))
    );
}

#[test]
fn an_uncaptured_error_is_reported_and_nothing_panics() {
    let (painter, faults) = painter_reporting();
    // A buffer both mapped for reading and for writing is invalid.
    let _invalid = painter.gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test/invalid"),
        size: 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::MAP_WRITE,
        mapped_at_creation: false,
    });
    let fault = faults
        .recv_timeout(Duration::from_secs(2))
        .expect("the error is reported");
    assert!(
        matches!(
            fault,
            GpuFault::Error {
                kind: ErrorKind::Validation,
                ..
            }
        ),
        "{fault:?}"
    );
}
