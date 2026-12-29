use super::{PreviewFailure as Error, PIXELS, SIDE};

#[cfg(target_os = "macos")]
pub(crate) const LIMIT: u64 = 32 * super::TEXT_LIMIT;
const MIN_WIDTH: u32 = 128;

pub(crate) fn validate(page: u32, width: u32) -> Result<(), Error> {
    if page == 0 || !(MIN_WIDTH..=4096).contains(&width) {
        return Err(Error::Invalid);
    }
    Ok(())
}

// Choose the widest admissible raster, including the last rounded row in
// the budget. The dimensions are in page coordinates after rotation.
pub(crate) fn size(requested: u32, width: f64, height: f64) -> Result<(u32, u32), Error> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(Error::Invalid);
    }
    let ratio = height / width;
    let rows = |w: u32| (f64::from(w) * ratio).round() as u32;
    let fits = |w: u32| {
        let h = rows(w);
        h <= SIDE && u64::from(w) * u64::from(h) <= PIXELS
    };
    let mut lo = MIN_WIDTH;
    let mut hi = requested;
    if !fits(lo) {
        return Err(Error::TooLarge);
    }
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let rows = rows(lo);
    if rows == 0 {
        return Err(Error::TooLarge);
    }
    Ok((lo, rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_bounds_before_bitmap_allocation() {
        for (page, width) in [(0, 128), (1, 127), (1, 4097)] {
            assert_eq!(validate(page, width), Err(Error::Invalid));
        }
        assert_eq!(validate(1, 128), Ok(()));
        assert_eq!(validate(2, 4096), Ok(()));
        assert_eq!(size(4096, 1., 1.), Ok((2828, 2828)));
        assert_eq!(size(1024, 1., 64.), Ok((128, 8192)));
        assert_eq!(size(1024, 1., 65.), Err(Error::TooLarge));
        assert_eq!(size(1024, 1., f64::NAN), Err(Error::Invalid));
    }
}
