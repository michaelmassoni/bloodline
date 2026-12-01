//! Preparing profile photos: any common image is checked, downscaled to at most
//! [`MAX_SIDE`] pixels on its long side, and stored as JPEG. See `docs/format.md` ("Media").

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader, imageops::FilterType};

pub const MAX_SIDE: u32 = 1024;
const JPEG_QUALITY: u8 = 85;

#[derive(Debug, thiserror::Error)]
#[error("this isn't a picture Bloodline can read ({0})")]
pub struct PhotoError(String);

/// A photo ready to store: its bytes and MIME type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Decodes a JPEG, PNG, WebP or GIF image and returns it ready to store. A JPEG that is
/// already small enough is kept byte for byte; anything else is re-encoded as JPEG, flattened
/// onto white if it has transparency.
pub fn prepare(bytes: &[u8]) -> Result<Prepared, PhotoError> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| PhotoError(e.to_string()))?;
    let format = reader.format();
    let img = reader.decode().map_err(|e| PhotoError(e.to_string()))?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(PhotoError("the image is empty".into()));
    }
    if format == Some(ImageFormat::Jpeg) && w.max(h) <= MAX_SIDE {
        return Ok(Prepared {
            bytes: bytes.to_vec(),
            mime: "image/jpeg",
            width: w,
            height: h,
        });
    }
    let img = if w.max(h) > MAX_SIDE {
        img.resize(MAX_SIDE, MAX_SIDE, FilterType::Lanczos3)
    } else {
        img
    };
    let rgb = flatten(img);
    let (width, height) = (rgb.width(), rgb.height());
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY);
    rgb.write_with_encoder(encoder)
        .map_err(|e| PhotoError(e.to_string()))?;
    Ok(Prepared {
        bytes: out,
        mime: "image/jpeg",
        width,
        height,
    })
}

fn flatten(img: DynamicImage) -> DynamicImage {
    if !img.color().has_alpha() {
        return DynamicImage::ImageRgb8(img.to_rgb8());
    }
    let rgba = img.to_rgba8();
    let mut rgb = image::RgbImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = u16::from(p[3]);
        let blend = |c: u8| ((u16::from(c) * a + 255 * (255 - a)) / 255) as u8;
        rgb.put_pixel(x, y, image::Rgb([blend(p[0]), blend(p[1]), blend(p[2])]));
    }
    DynamicImage::ImageRgb8(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, alpha: bool) -> Vec<u8> {
        let img = if alpha {
            DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                w,
                h,
                image::Rgba([255, 0, 0, 0]),
            ))
        } else {
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, h, image::Rgb([0, 128, 255])))
        };
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn downscales_large_images() {
        let p = prepare(&png(3000, 1500, false)).unwrap();
        assert_eq!((p.width, p.height, p.mime), (1024, 512, "image/jpeg"));
        assert_eq!(&p.bytes[..2], b"\xff\xd8");
    }

    #[test]
    fn keeps_small_jpegs_and_flattens_transparency() {
        let jpeg = prepare(&png(40, 30, false)).unwrap().bytes;
        assert_eq!(prepare(&jpeg).unwrap().bytes, jpeg, "small JPEG kept as is");
        let flat = prepare(&png(10, 10, true)).unwrap();
        let img = image::load_from_memory(&flat.bytes).unwrap().to_rgb8();
        assert!(img.get_pixel(5, 5)[0] > 240, "transparent becomes white");
    }

    #[test]
    fn rejects_non_images() {
        assert!(prepare(b"not an image").is_err());
    }
}
