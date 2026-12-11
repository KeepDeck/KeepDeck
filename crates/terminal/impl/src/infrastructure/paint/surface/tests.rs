use super::*;

#[test]
fn a_surface_that_does_not_take_the_painter_s_format_is_refused() {
    assert!(
        takes_the_painter_s_format(&[wgpu::TextureFormat::Bgra8UnormSrgb, Painter::FORMAT,])
            .is_ok()
    );
    assert!(matches!(
        takes_the_painter_s_format(&[
            wgpu::TextureFormat::Bgra8UnormSrgb,
            wgpu::TextureFormat::Rgba16Float,
        ]),
        Err(PaintError::SurfaceFormat)
    ));
}

#[test]
fn a_drawable_is_drawn_and_a_suboptimal_one_leaves_the_surface_to_configure_again() {
    assert!(matches!(
        next(Answer::Success('d'), false),
        Next::Draw {
            drawable: 'd',
            stale: false
        }
    ));
    assert!(matches!(
        next(Answer::Suboptimal('d'), false),
        Next::Draw {
            drawable: 'd',
            stale: true
        }
    ));
}

#[test]
fn an_outdated_surface_is_configured_again_once_and_then_is_an_error() {
    assert!(matches!(next(Answer::<char>::Outdated, false), Next::Retry));
    assert!(matches!(
        next(Answer::<char>::Outdated, true),
        Next::Fail(PaintError::SurfaceOutdated)
    ));
    assert!(matches!(
        next(Answer::Success('d'), true),
        Next::Draw {
            drawable: 'd',
            stale: false
        }
    ));
}

#[test]
fn a_lost_or_invalid_surface_is_an_error_and_a_hidden_or_late_one_skips_the_frame() {
    assert!(matches!(
        next(Answer::<char>::Lost, false),
        Next::Fail(PaintError::SurfaceLost)
    ));
    assert!(matches!(
        next(Answer::<char>::Validation, false),
        Next::Fail(PaintError::SurfaceInvalid)
    ));
    assert!(matches!(
        next(Answer::<char>::Occluded, false),
        Next::Occluded
    ));
    assert!(matches!(
        next(Answer::<char>::Timeout, false),
        Next::TimedOut
    ));
}
