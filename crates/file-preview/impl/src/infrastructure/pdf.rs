//! Quartz draws just the page content into an opaque surface. No viewer,
//! annotation actions, document URL or retained page cache.
use super::{domain::pdf, raster, Error, PreviewRender, Request, Result};
use image::RgbaImage;
use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDataProvider, CGImageAlphaInfo,
    CGImageByteOrderInfo, CGPDFBox, CGPDFDocument, CGPDFPage, CGRectIntersection,
};

pub(super) fn render(
    bytes: Vec<u8>,
    page: u32,
    width: u32,
    request: &Request,
) -> Result<PreviewRender> {
    let (bitmap, pages) = draw(bytes, page, width, request)?;
    request.check()?;
    let image = raster::encode(bitmap)?;
    Ok(PreviewRender::Pdf {
        src: image.src,
        width: image.width,
        height: image.height,
        page,
        pages,
    })
}

fn draw(bytes: Vec<u8>, number: u32, width: u32, request: &Request) -> Result<(RgbaImage, u32)> {
    let data = CFData::from_bytes(&bytes);
    drop(bytes);
    let provider = CGDataProvider::with_cf_data(Some(&data)).ok_or(Error::Unavailable)?;
    let doc = CGPDFDocument::with_provider(Some(&provider)).ok_or(Error::Invalid)?;
    if CGPDFDocument::is_encrypted(Some(&doc)) && !CGPDFDocument::is_unlocked(Some(&doc)) {
        return Err(Error::Locked);
    }
    let pages =
        u32::try_from(CGPDFDocument::number_of_pages(Some(&doc))).map_err(|_| Error::TooLarge)?;
    if number > pages {
        return Err(Error::Invalid);
    }
    let page = CGPDFDocument::page(Some(&doc), number as usize).ok_or(Error::Invalid)?;
    let bounds = CGRectIntersection(
        CGPDFPage::box_rect(Some(&page), CGPDFBox::MediaBox),
        CGPDFPage::box_rect(Some(&page), CGPDFBox::CropBox),
    );
    let (w, h) = (bounds.size.width, bounds.size.height);
    let (w, h) = match CGPDFPage::rotation_angle(Some(&page)).rem_euclid(180) {
        0 => (w, h),
        90 => (h, w),
        _ => return Err(Error::Invalid),
    };
    let (width, height) = pdf::size(width, w, h)?;
    // Quartz can centre a smaller page without enlarging it. Ask it only
    // for the rotation and crop translation, then scale points to pixels.
    let rect = CGRect::new(CGPoint::ZERO, CGSize::new(w, h));
    let t = CGPDFPage::drawing_transform(Some(&page), CGPDFBox::CropBox, rect, 0, true);
    let sx = f64::from(width) / w;
    let sy = f64::from(height) / h;
    if ![sx, sy, t.a, t.b, t.c, t.d, t.tx, t.ty]
        .into_iter()
        .all(f64::is_finite)
    {
        return Err(Error::Invalid);
    }
    request.check()?;
    let space = CGColorSpace::new_device_rgb().ok_or(Error::Unavailable)?;
    let mut bitmap = RgbaImage::from_pixel(width, height, image::Rgba([255; 4]));
    // SAFETY: tightly packed, bounded RGBA8 rows. The context exclusively
    // borrows the allocation until dropped before the bitmap leaves here.
    let context = unsafe {
        CGBitmapContextCreate(
            bitmap.as_mut_ptr().cast(),
            width as usize,
            height as usize,
            8,
            4 * width as usize,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0,
        )
    }
    .ok_or(Error::Unavailable)?;
    CGContext::scale_ctm(Some(&context), sx, sy);
    CGContext::concat_ctm(Some(&context), t);
    CGContext::clip_to_rect(Some(&context), bounds);
    CGContext::draw_pdf_page(Some(&context), Some(&page));
    drop(context);
    Ok((bitmap, pages))
}
