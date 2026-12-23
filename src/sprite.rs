//! Decodes animated GIFs and prepares their frames for a layered window:
//! background removal, trimming of empty space, scaling and premultiplied BGRA conversion.

use std::io::Cursor;
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::imageops::{self, FilterType};
use image::{AnimationDecoder, Delay, RgbaImage};

/// Browsers treat GIF delays this short as "unset" and use [`DEFAULT_DELAY`].
const MIN_DELAY: Duration = Duration::from_millis(10);
const DEFAULT_DELAY: Duration = Duration::from_millis(100);

/// Allowed range for [`Processing::scale`].
pub const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.1..=8.0;

/// What to do with a solid background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    /// Remove the background only if the GIF has no transparent pixels at all.
    Auto,
    /// Never remove anything.
    Keep,
    /// Always remove this RGB color.
    Color([u8; 3]),
}

/// How to turn GIF frames into pet frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Processing {
    pub background: Background,
    /// Largest per-channel difference that still counts as the background color.
    pub background_tolerance: u8,
    /// Pixels with alpha at or below this count as empty.
    pub alpha_threshold: u8,
    pub scale: f32,
}

impl Default for Processing {
    fn default() -> Self {
        Self {
            background: Background::Auto,
            background_tolerance: 24,
            alpha_threshold: 8,
            scale: 1.0,
        }
    }
}

/// One animation frame.
#[derive(Clone, Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// Top-down rows of premultiplied BGRA pixels, the layout `UpdateLayeredWindow` expects.
    pub pixels: Vec<u8>,
    pub delay: Duration,
}

/// An ordered list of same-sized frames that loops forever.
#[derive(Clone, Debug)]
pub struct Animation {
    pub frames: Vec<Frame>,
}

impl Animation {
    /// Decodes and processes every frame of a GIF.
    pub fn from_gif(bytes: &[u8], processing: &Processing) -> Result<Self, String> {
        let decoder = GifDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let raw_frames = decoder
            .into_frames()
            .collect_frames()
            .map_err(|e| e.to_string())?;
        if raw_frames.is_empty() {
            return Err("the GIF has no frames".into());
        }

        let delays: Vec<Duration> = raw_frames
            .iter()
            .map(|f| normalize_delay(f.delay()))
            .collect();
        let mut images: Vec<RgbaImage> = raw_frames
            .into_iter()
            .map(image::Frame::into_buffer)
            .collect();

        if let Some(color) = background_color(&images, processing.background) {
            for image in &mut images {
                remove_background(image, color, processing.background_tolerance);
            }
        }
        for image in &mut images {
            clear_faint(image, processing.alpha_threshold);
        }

        let (x, y, width, height) =
            visible_bounds(&images).ok_or("the GIF has no visible pixels")?;
        let (scaled_width, scaled_height) = scaled_size(width, height, processing.scale);

        let frames = images
            .iter()
            .zip(delays)
            .map(|(image, delay)| {
                let mut image = imageops::crop_imm(image, x, y, width, height).to_image();
                if (scaled_width, scaled_height) != (width, height) {
                    image =
                        imageops::resize(&image, scaled_width, scaled_height, FilterType::Nearest);
                }
                Frame {
                    width: image.width(),
                    height: image.height(),
                    pixels: to_premultiplied_bgra(&image),
                    delay,
                }
            })
            .collect();
        Ok(Self { frames })
    }

    /// Returns a copy with every frame flipped left to right.
    pub fn mirrored(&self) -> Self {
        let frames = self
            .frames
            .iter()
            .map(|frame| {
                let row_len = frame.width as usize * 4;
                let mut pixels = Vec::with_capacity(frame.pixels.len());
                for row in frame.pixels.chunks_exact(row_len) {
                    for pixel in row.as_chunks::<4>().0.iter().rev() {
                        pixels.extend_from_slice(pixel);
                    }
                }
                Frame {
                    pixels,
                    ..frame.clone()
                }
            })
            .collect();
        Self { frames }
    }

    /// Returns a copy turned a quarter turn anticlockwise: the right side ends up on top and
    /// the bottom on the right. A right-facing pet then climbs a wall on its right.
    pub fn rotated_anticlockwise(&self) -> Self {
        let frames = self
            .frames
            .iter()
            .map(|frame| {
                let (width, height) = (frame.width as usize, frame.height as usize);
                let mut pixels = vec![0; frame.pixels.len()];
                for y in 0..height {
                    for x in 0..width {
                        // (x, y) moves to (y, width - 1 - x) in a `height` wide image.
                        let from = (y * width + x) * 4;
                        let to = ((width - 1 - x) * height + y) * 4;
                        pixels[to..to + 4].copy_from_slice(&frame.pixels[from..from + 4]);
                    }
                }
                Frame {
                    width: frame.height,
                    height: frame.width,
                    pixels,
                    delay: frame.delay,
                }
            })
            .collect();
        Self { frames }
    }

    pub fn width(&self) -> u32 {
        self.frames[0].width
    }

    pub fn height(&self) -> u32 {
        self.frames[0].height
    }
}

fn normalize_delay(delay: Delay) -> Duration {
    let delay = Duration::from(delay);
    if delay <= MIN_DELAY {
        DEFAULT_DELAY
    } else {
        delay
    }
}

/// Picks the color to remove, if any.
fn background_color(images: &[RgbaImage], mode: Background) -> Option<[u8; 3]> {
    match mode {
        Background::Keep => None,
        Background::Color(color) => Some(color),
        Background::Auto => {
            let has_transparency = images.iter().any(|im| im.pixels().any(|p| p.0[3] < 255));
            if has_transparency {
                None
            } else {
                Some(corner_color(&images[0]))
            }
        }
    }
}

/// The most common color among the four corners. Ties go to the top-left corner.
fn corner_color(image: &RgbaImage) -> [u8; 3] {
    let (right, bottom) = (image.width() - 1, image.height() - 1);
    let corners = [(0, 0), (right, 0), (0, bottom), (right, bottom)].map(|(x, y)| {
        let [red, green, blue, _] = image.get_pixel(x, y).0;
        [red, green, blue]
    });
    let count = |c: &[u8; 3]| corners.iter().filter(|o| *o == c).count();
    let mut best = corners[0];
    for corner in &corners[1..] {
        if count(corner) > count(&best) {
            best = *corner;
        }
    }
    best
}

fn color_matches(pixel: [u8; 4], color: [u8; 3], tolerance: u8) -> bool {
    pixel[..3]
        .iter()
        .zip(color)
        .all(|(&a, b)| a.abs_diff(b) <= tolerance)
}

/// Clears background-colored pixels that connect to the image edge, through either
/// background-colored or already transparent pixels. Matching colors enclosed by the
/// animal, such as eyes, stay.
fn remove_background(image: &mut RgbaImage, color: [u8; 3], tolerance: u8) {
    let (width, height) = image.dimensions();
    let passable = |p: [u8; 4]| p[3] == 0 || color_matches(p, color, tolerance);
    let mut seen = vec![false; (width * height) as usize];
    let mut stack: Vec<(u32, u32)> = Vec::new();

    let mut visit = |x: u32, y: u32, image: &RgbaImage, stack: &mut Vec<(u32, u32)>| {
        let index = (y * width + x) as usize;
        if !seen[index] && passable(image.get_pixel(x, y).0) {
            seen[index] = true;
            stack.push((x, y));
        }
    };

    for x in 0..width {
        visit(x, 0, image, &mut stack);
        visit(x, height - 1, image, &mut stack);
    }
    for y in 0..height {
        visit(0, y, image, &mut stack);
        visit(width - 1, y, image, &mut stack);
    }

    while let Some((x, y)) = stack.pop() {
        image.get_pixel_mut(x, y).0 = [0, 0, 0, 0];
        if x > 0 {
            visit(x - 1, y, image, &mut stack);
        }
        if x + 1 < width {
            visit(x + 1, y, image, &mut stack);
        }
        if y > 0 {
            visit(x, y - 1, image, &mut stack);
        }
        if y + 1 < height {
            visit(x, y + 1, image, &mut stack);
        }
    }
}

/// Makes nearly invisible pixels fully transparent, so they do not count when trimming.
fn clear_faint(image: &mut RgbaImage, threshold: u8) {
    for pixel in image.pixels_mut() {
        if pixel.0[3] <= threshold {
            pixel.0 = [0, 0, 0, 0];
        }
    }
}

/// One box `(x, y, width, height)` that holds the visible pixels of every frame,
/// so the pet does not jitter between frames.
fn visible_bounds(images: &[RgbaImage]) -> Option<(u32, u32, u32, u32)> {
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for image in images {
        for (x, y, pixel) in image.enumerate_pixels() {
            if pixel.0[3] == 0 {
                continue;
            }
            bounds = Some(match bounds {
                None => (x, y, x, y),
                Some((l, t, r, b)) => (l.min(x), t.min(y), r.max(x), b.max(y)),
            });
        }
    }
    bounds.map(|(l, t, r, b)| (l, t, r - l + 1, b - t + 1))
}

fn scaled_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    let scale = scale.clamp(*SCALE_RANGE.start(), *SCALE_RANGE.end());
    let resize = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    (resize(width), resize(height))
}

fn to_premultiplied_bgra(image: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::with_capacity(image.as_raw().len());
    for pixel in image.pixels() {
        let [r, g, b, a] = pixel.0;
        let premultiply = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
        out.extend_from_slice(&[premultiply(b), premultiply(g), premultiply(r), a]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const PETS: [&[u8]; 4] = [
        include_bytes!("../assets/pets/duck/walk.gif"),
        include_bytes!("../assets/pets/dog/walk.gif"),
        include_bytes!("../assets/pets/goat/walk.gif"),
        include_bytes!("../assets/pets/goose/walk.gif"),
    ];

    const WHITE: Rgba<u8> = Rgba([255, 255, 255, 255]);
    const RED: Rgba<u8> = Rgba([255, 0, 0, 255]);

    /// 5x5 white image with a red ring around one white pixel in the middle.
    fn ringed() -> RgbaImage {
        let mut image = RgbaImage::from_pixel(5, 5, WHITE);
        for (x, y) in [
            (1, 1),
            (2, 1),
            (3, 1),
            (1, 2),
            (3, 2),
            (1, 3),
            (2, 3),
            (3, 3),
        ] {
            image.put_pixel(x, y, RED);
        }
        image
    }

    #[test]
    fn premultiplies_and_swaps_to_bgra() {
        let image = RgbaImage::from_raw(2, 1, vec![255, 128, 0, 255, 200, 100, 50, 0]).unwrap();
        assert_eq!(
            to_premultiplied_bgra(&image),
            vec![0, 128, 255, 255, 0, 0, 0, 0]
        );
    }

    #[test]
    fn half_alpha_halves_color() {
        let image = RgbaImage::from_raw(1, 1, vec![200, 100, 50, 128]).unwrap();
        assert_eq!(to_premultiplied_bgra(&image), vec![25, 50, 100, 128]);
    }

    #[test]
    fn mirror_flips_each_row() {
        let frame = Frame {
            width: 2,
            height: 1,
            pixels: vec![1, 1, 1, 1, 2, 2, 2, 2],
            delay: DEFAULT_DELAY,
        };
        let animation = Animation {
            frames: vec![frame],
        }
        .mirrored();
        assert_eq!(animation.frames[0].pixels, vec![2, 2, 2, 2, 1, 1, 1, 1]);
    }

    #[test]
    fn rotation_puts_the_right_side_on_top() {
        // 2x1: A on the left, B on the right. Turned anticlockwise: 1x2, B above A.
        let frame = Frame {
            width: 2,
            height: 1,
            pixels: vec![1, 1, 1, 1, 2, 2, 2, 2],
            delay: DEFAULT_DELAY,
        };
        let turned = Animation {
            frames: vec![frame],
        }
        .rotated_anticlockwise();
        assert_eq!((turned.width(), turned.height()), (1, 2));
        assert_eq!(turned.frames[0].pixels, vec![2, 2, 2, 2, 1, 1, 1, 1]);

        // 2x2: a b / c d becomes b d / a c.
        let frame = Frame {
            width: 2,
            height: 2,
            pixels: [1u8, 2, 3, 4].iter().flat_map(|&v| [v; 4]).collect(),
            delay: DEFAULT_DELAY,
        };
        let turned = Animation {
            frames: vec![frame],
        }
        .rotated_anticlockwise();
        let order: Vec<u8> = turned.frames[0].pixels.chunks(4).map(|p| p[0]).collect();
        assert_eq!(order, [2, 4, 1, 3]);
    }

    #[test]
    fn zero_delay_uses_default() {
        assert_eq!(
            normalize_delay(Delay::from_numer_denom_ms(0, 1)),
            DEFAULT_DELAY
        );
        assert_eq!(
            normalize_delay(Delay::from_numer_denom_ms(80, 1)),
            Duration::from_millis(80)
        );
    }

    #[test]
    fn background_removal_keeps_enclosed_pixels() {
        let mut image = ringed();
        remove_background(&mut image, [255, 255, 255], 0);
        assert_eq!(image.get_pixel(0, 0).0[3], 0, "outer white removed");
        assert_eq!(image.get_pixel(1, 1).0[3], 255, "red ring kept");
        assert_eq!(image.get_pixel(2, 2).0[3], 255, "enclosed white kept");
    }

    #[test]
    fn background_tolerance_allows_near_colors() {
        let mut image = RgbaImage::from_pixel(3, 1, Rgba([250, 250, 250, 255]));
        image.put_pixel(2, 0, RED);
        remove_background(&mut image, [255, 255, 255], 8);
        assert_eq!(image.get_pixel(0, 0).0[3], 0);
        assert_eq!(image.get_pixel(2, 0).0[3], 255);
    }

    #[test]
    fn auto_background_only_for_opaque_gifs() {
        let opaque = ringed();
        assert_eq!(
            background_color(std::slice::from_ref(&opaque), Background::Auto),
            Some([255, 255, 255])
        );

        let mut transparent = ringed();
        transparent.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        assert_eq!(background_color(&[transparent], Background::Auto), None);
        assert_eq!(background_color(&[opaque], Background::Keep), None);
    }

    #[test]
    fn corner_color_picks_majority() {
        let mut image = RgbaImage::from_pixel(3, 3, WHITE);
        image.put_pixel(0, 0, RED);
        assert_eq!(corner_color(&image), [255, 255, 255]);
    }

    #[test]
    fn bounds_cover_all_frames() {
        let mut a = RgbaImage::new(10, 10);
        a.put_pixel(2, 3, RED);
        let mut b = RgbaImage::new(10, 10);
        b.put_pixel(7, 8, RED);
        assert_eq!(visible_bounds(&[a, b]), Some((2, 3, 6, 6)));
        assert_eq!(visible_bounds(&[RgbaImage::new(4, 4)]), None);
    }

    #[test]
    fn faint_pixels_are_cleared() {
        let mut image = RgbaImage::from_pixel(2, 1, Rgba([9, 9, 9, 5]));
        image.put_pixel(1, 0, Rgba([9, 9, 9, 50]));
        clear_faint(&mut image, 8);
        assert_eq!(image.get_pixel(0, 0).0, [0, 0, 0, 0]);
        assert_eq!(image.get_pixel(1, 0).0[3], 50);
    }

    #[test]
    fn scale_is_clamped_and_never_zero() {
        assert_eq!(scaled_size(100, 50, 2.0), (200, 100));
        assert_eq!(scaled_size(100, 50, 100.0), (800, 400));
        assert_eq!(scaled_size(3, 3, 0.0), (1, 1));
    }

    #[test]
    fn bundled_pets_are_trimmed() {
        // Bottom padding measured in the source GIFs: duck 23, dog 14, goat 2, goose 19.
        for bytes in PETS {
            let animation = Animation::from_gif(bytes, &Processing::default()).unwrap();
            assert!(animation.frames.len() > 1);
            assert!(animation.height() < 100);
            for frame in &animation.frames {
                assert_eq!(
                    frame.pixels.len(),
                    (frame.width * frame.height * 4) as usize
                );
            }
            let touches_bottom = animation.frames.iter().any(|frame| {
                let row = (frame.height - 1) as usize * frame.width as usize * 4;
                frame.pixels[row..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] > 0)
            });
            assert!(
                touches_bottom,
                "some frame reaches the bottom edge after trimming"
            );
        }
    }

    /// Re-encodes the duck on a solid white background, as an opaque GIF.
    fn duck_on_white() -> Vec<u8> {
        use image::codecs::gif::{GifEncoder, Repeat};
        let frames = GifDecoder::new(Cursor::new(PETS[0]))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder.set_repeat(Repeat::Infinite).unwrap();
            for frame in frames {
                let delay = frame.delay();
                let mut image =
                    RgbaImage::from_pixel(frame.buffer().width(), frame.buffer().height(), WHITE);
                imageops::overlay(&mut image, frame.buffer(), 0, 0);
                encoder
                    .encode_frame(image::Frame::from_parts(image, 0, 0, delay))
                    .unwrap();
            }
        }
        bytes
    }

    #[test]
    fn opaque_gif_background_is_removed() {
        let opaque = duck_on_white();
        let original = Animation::from_gif(PETS[0], &Processing::default()).unwrap();

        let cleaned = Animation::from_gif(&opaque, &Processing::default()).unwrap();
        assert_eq!(
            (cleaned.width(), cleaned.height()),
            (original.width(), original.height()),
            "white removed, so trimming finds the same duck"
        );

        let kept = Processing {
            background: Background::Keep,
            ..Processing::default()
        };
        let untouched = Animation::from_gif(&opaque, &kept).unwrap();
        assert_eq!((untouched.width(), untouched.height()), (102, 102));
    }
}
