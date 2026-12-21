use std::io::Cursor;
use std::path::Path;

use vello_cpu::peniko::ImageAlphaType;
use vello_cpu::{PixelMetadata, Pixmap};

use crate::look::Color;
use crate::Error;

/// Larger files are refused before they're read: a picture in a graphic is
/// a screenshot or a photo.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// A PNG or JPEG file, made no more than about twice as large as `shown`
/// (its box in frame pixels): sampling a much larger picture down every
/// frame shimmers and costs time.
pub(crate) fn load(path: &Path, shown: (f64, f64)) -> Result<Pixmap, Error> {
    let fail = |why: String| {
        Error::Invalid(format!(
            "couldn't read the picture {}: {why}",
            path.display()
        ))
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        return Err(fail("a picture is a .png, .jpg, .jpeg or .svg file".into()));
    }
    let size = std::fs::metadata(path)
        .map_err(|e| fail(e.to_string()))?
        .len();
    if size > MAX_BYTES {
        return Err(fail("it's over 64 MB".into()));
    }
    let bytes = std::fs::read(path).map_err(|e| fail(e.to_string()))?;
    let pixmap = if ext == "png" {
        Pixmap::from_png(Cursor::new(bytes)).map_err(|e| fail(e.to_string()))?
    } else {
        jpeg(&bytes).map_err(fail)?
    };
    Ok(shrunk(pixmap, shown))
}

pub(crate) fn tinted(image: &Pixmap, tint: Color) -> Pixmap {
    let mut out = image.data_as_u8_slice().to_vec();
    for px in out.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        let premultiplied = |c: u8| ((c as u32 * a + 127) / 255) as u8;
        *px = [
            premultiplied(tint.r),
            premultiplied(tint.g),
            premultiplied(tint.b),
            px[3],
        ];
    }
    let metadata = PixelMetadata {
        may_have_transparency: image.may_have_transparency(),
        alpha_type: ImageAlphaType::AlphaPremultiplied,
    };
    Pixmap::from_parts(out, image.width(), image.height(), metadata)
}

/// `deviation` is in the picture's own pixels.
pub(crate) fn blurred(image: &Pixmap, deviation: f64) -> Pixmap {
    use vello_cpu::filter_effects::{EdgeMode, Filter, FilterPrimitive};
    use vello_cpu::kurbo::Rect;
    use vello_cpu::peniko::ImageSampler;
    use vello_cpu::{Image, ImageSource, RenderContext, Resources};
    let (w, h) = (image.width(), image.height());
    let mut ctx = RenderContext::new(w, h);
    ctx.push_filter_layer(Filter::from_primitive(FilterPrimitive::gaussian_blur(
        deviation as f32,
        EdgeMode::Duplicate,
    )));
    ctx.set_paint(Image {
        image: ImageSource::Pixmap(std::sync::Arc::new(image.clone())),
        sampler: ImageSampler::new(),
    });
    ctx.fill_rect(&Rect::new(0.0, 0.0, w as f64, h as f64));
    ctx.pop_layer();
    ctx.flush();
    let mut out = Pixmap::new(w, h);
    ctx.render(&mut out, &mut Resources::new());
    out
}

fn jpeg(bytes: &[u8]) -> Result<Pixmap, String> {
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(Cursor::new(bytes), options);
    let rgba = decoder.decode().map_err(|e| e.to_string())?;
    let info = decoder
        .info()
        .ok_or_else(|| "its size couldn't be read".to_string())?;
    if rgba.len() != info.width as usize * info.height as usize * 4 {
        return Err("it didn't decode to its own size".into());
    }
    let metadata = PixelMetadata {
        may_have_transparency: false,
        alpha_type: ImageAlphaType::Alpha,
    };
    Ok(Pixmap::from_parts(rgba, info.width, info.height, metadata))
}

fn shrunk(image: Pixmap, (w, h): (f64, f64)) -> Pixmap {
    let (iw, ih) = (image.width() as usize, image.height() as usize);
    let step = ((iw as f64 / (2.0 * w.max(1.0))).min(ih as f64 / (2.0 * h.max(1.0)))).floor();
    if step < 2.0 {
        return image;
    }
    let step = step as usize;
    let (ow, oh) = (iw / step, ih / step);
    let from = image.data_as_u8_slice();
    let mut out = vec![0u8; ow * oh * 4];
    let n = (step * step) as u32;
    for y in 0..oh {
        for x in 0..ow {
            let mut sum = [0u32; 4];
            for dy in 0..step {
                let row = ((y * step + dy) * iw + x * step) * 4;
                for px in from[row..row + step * 4].as_chunks::<4>().0 {
                    for (s, v) in sum.iter_mut().zip(px) {
                        *s += *v as u32;
                    }
                }
            }
            let at = (y * ow + x) * 4;
            for (o, s) in out[at..at + 4].iter_mut().zip(sum) {
                *o = (s / n) as u8;
            }
        }
    }
    let metadata = PixelMetadata {
        may_have_transparency: image.may_have_transparency(),
        alpha_type: ImageAlphaType::AlphaPremultiplied,
    };
    Pixmap::from_parts(out, ow as u16, oh as u16, metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_picture_is_shrunk_to_about_twice_its_box_by_averaging() {
        let mut big = Pixmap::new(400, 200);
        for (i, px) in big
            .data_as_u8_slice_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            let v = if i % 2 == 0 { 255 } else { 0 };
            px.copy_from_slice(&[v, v, v, 255]);
        }
        let small = shrunk(big, (50.0, 25.0));
        assert_eq!((small.width(), small.height()), (100, 50));
        assert_eq!(&small.data_as_u8_slice()[..4], &[127, 127, 127, 255]);
        let kept = shrunk(Pixmap::new(120, 60), (100.0, 50.0));
        assert_eq!((kept.width(), kept.height()), (120, 60));
    }

    #[test]
    fn only_pictures_are_read() {
        let e = load(Path::new("notes.txt"), (10.0, 10.0)).unwrap_err();
        assert!(e.to_string().contains(".png, .jpg, .jpeg or .svg"), "{e}");
    }
}
