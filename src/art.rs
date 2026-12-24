//! Small pictures drawn in code: hearts, sleep "Z"s and treats. Each is pixel art from a
//! text mask, with a dark outline so it shows on any background, scaled up for sharp pixels.

use crate::window::Image;

/// Screen pixels per art pixel.
const SCALE: i32 = 2;

const HEART: [&str; 6] = [
    ".##.##.", //
    "#######", //
    "#######", //
    ".#####.", //
    "..###..", //
    "...#...", //
];

const Z: [&str; 5] = [
    "#####", //
    "...#.", //
    "..#..", //
    ".#...", //
    "#####", //
];

const TREAT: [&str; 9] = [
    "..######..", //
    ".##o#####.", //
    "########o#", //
    "#o########", //
    "#####o####", //
    "##########", //
    "#o######o#", //
    ".####o###.", //
    "..######..", //
];

pub fn heart() -> Image {
    draw(&HEART, &[('#', [232, 56, 80])], [110, 20, 40])
}

pub fn z() -> Image {
    draw(&Z, &[('#', [245, 245, 255])], [40, 44, 70])
}

/// A cookie with chocolate chips.
pub fn treat() -> Image {
    draw(
        &TREAT,
        &[('#', [214, 152, 80]), ('o', [92, 52, 24])],
        [70, 40, 18],
    )
}

/// Draws a mask: each character in `colors` is an opaque pixel of that RGB color; anything
/// else is empty. Opaque pixels get a one-pixel `outline` around them.
fn draw(rows: &[&str], colors: &[(char, [u8; 3])], outline: [u8; 3]) -> Image {
    let art_h = rows.len() as i32;
    let art_w = rows.iter().map(|r| r.len()).max().unwrap_or(0) as i32;
    // One art pixel of room on every side for the outline.
    let (w, h) = (art_w + 2, art_h + 2);
    let color_at = |x: i32, y: i32| -> Option<[u8; 3]> {
        let row = rows.get(usize::try_from(y - 1).ok()?)?;
        let ch = row.chars().nth(usize::try_from(x - 1).ok()?)?;
        colors.iter().find(|(c, _)| *c == ch).map(|(_, rgb)| *rgb)
    };
    let mut art = vec![None; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            art[(y * w + x) as usize] = color_at(x, y).or_else(|| {
                let near = [(-1, 0), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .any(|(dx, dy)| color_at(x + dx, y + dy).is_some());
                near.then_some(outline)
            });
        }
    }
    let (width, height) = (w * SCALE, h * SCALE);
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            if let Some([r, g, b]) = art[((y / SCALE) * w + x / SCALE) as usize] {
                let at = ((y * width + x) * 4) as usize;
                pixels[at..at + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
    }
    Image {
        width,
        height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_outlined_and_scaled() {
        let heart = heart();
        assert_eq!((heart.width, heart.height), (9 * SCALE, 8 * SCALE));
        let at = |x: i32, y: i32| &heart.pixels[((y * heart.width + x) * 4) as usize..][..4];
        assert_eq!(at(0, 0), &[0, 0, 0, 0], "corner is empty");
        // Art pixel (1, 1) is the outline left of the top of the first bump.
        assert_eq!(at(SCALE, SCALE), &[40, 20, 110, 255]);
        assert_eq!(at(SCALE * 2, SCALE), &[80, 56, 232, 255], "fill");
    }

    #[test]
    fn treat_has_chips() {
        let treat = treat();
        let chip = [24, 52, 92, 255];
        assert!(treat.pixels.chunks(4).any(|p| p == chip));
    }
}
