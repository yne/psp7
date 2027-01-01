//! RGBA8 raster image and integer rectangles.

/// Straight (non-premultiplied) sRGB colour with alpha.
pub type Rgba = [u8; 4];

/// Largest width or height accepted for new and imported images.
pub const MAX_SIDE: u32 = 30_000;
/// Largest pixel count accepted, chosen so that one image stays under 1 GiB.
pub const MAX_PIXELS: u64 = 250_000_000;

/// Half-open pixel rectangle: `x0..x1`, `y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }
    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    pub fn width(&self) -> i32 {
        (self.x1 - self.x0).max(0)
    }
    pub fn height(&self) -> i32 {
        (self.y1 - self.y0).max(0)
    }
    pub fn intersect(&self, o: Rect) -> Rect {
        Rect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1))
    }
    pub fn union(&self, o: Rect) -> Rect {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
    pub fn expand(&self, n: i32) -> Rect {
        Rect::new(self.x0 - n, self.y0 - n, self.x1 + n, self.y1 + n)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    pixels: Vec<Rgba>,
}

impl Image {
    pub fn new(width: u32, height: u32, fill: Rgba) -> Self {
        assert!(width > 0 && height > 0, "image must not be empty");
        Self { width, height, pixels: vec![fill; width as usize * height as usize] }
    }

    pub fn from_pixels(width: u32, height: u32, pixels: Vec<Rgba>) -> Self {
        assert!(width > 0 && height > 0, "image must not be empty");
        assert_eq!(pixels.len(), width as usize * height as usize);
        Self { width, height, pixels }
    }

    /// Explains why an image of this size is refused, if it is.
    pub fn check_size(width: u32, height: u32) -> Result<(), String> {
        if width == 0 || height == 0 {
            return Err("The image has no pixels.".into());
        }
        if width > MAX_SIDE || height > MAX_SIDE || width as u64 * height as u64 > MAX_PIXELS {
            return Err(format!("{width} × {height} pixels is too large."));
        }
        Ok(())
    }

    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width as i32, self.height as i32)
    }
    pub fn pixels(&self) -> &[Rgba] {
        &self.pixels
    }
    pub fn pixels_mut(&mut self) -> &mut [Rgba] {
        &mut self.pixels
    }
    /// Raw RGBA bytes, row by row.
    pub fn bytes(&self) -> &[u8] {
        self.pixels.as_flattened()
    }
    pub fn get(&self, x: i32, y: i32) -> Option<Rgba> {
        let inside = x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32;
        inside.then(|| self.pixels[y as usize * self.width as usize + x as usize])
    }
    pub fn set(&mut self, x: i32, y: i32, c: Rgba) {
        let i = y as usize * self.width as usize + x as usize;
        self.pixels[i] = c;
    }
    /// The pixels `x0..x1` of row `y`.
    pub fn span(&self, y: i32, x0: i32, x1: i32) -> &[Rgba] {
        let row = y as usize * self.width as usize;
        &self.pixels[row + x0 as usize..row + x1 as usize]
    }
    pub fn span_mut(&mut self, y: i32, x0: i32, x1: i32) -> &mut [Rgba] {
        let row = y as usize * self.width as usize;
        &mut self.pixels[row + x0 as usize..row + x1 as usize]
    }

    /// Copies out `r`, which must be non-empty and inside the image.
    pub fn crop(&self, r: Rect) -> Image {
        let mut pixels = Vec::with_capacity(r.width() as usize * r.height() as usize);
        for y in r.y0..r.y1 {
            pixels.extend_from_slice(self.span(y, r.x0, r.x1));
        }
        Image::from_pixels(r.width() as u32, r.height() as u32, pixels)
    }

    pub fn has_transparency(&self) -> bool {
        self.pixels.iter().any(|p| p[3] != 255)
    }

    /// Composites over an opaque colour.
    pub fn flatten(&self, matte: [u8; 3]) -> Image {
        let m = [matte[0], matte[1], matte[2], 255];
        let pixels = self.pixels.iter().map(|&p| over(m, p, 255)).collect();
        Image::from_pixels(self.width, self.height, pixels)
    }

    /// Averages `r` down by `2^level` for display, as premultiplied RGBA.
    pub fn downsample_premultiplied(&self, r: Rect, level: u32) -> (usize, usize, Vec<Rgba>) {
        let step = 1i32 << level;
        let w = (r.width() + step - 1) >> level;
        let h = (r.height() + step - 1) >> level;
        let mut out = Vec::with_capacity(w as usize * h as usize);
        for by in 0..h {
            let (y0, y1) = (r.y0 + by * step, (r.y0 + (by + 1) * step).min(r.y1));
            for bx in 0..w {
                let (x0, x1) = (r.x0 + bx * step, (r.x0 + (bx + 1) * step).min(r.x1));
                let mut sum = [0u64; 4];
                for y in y0..y1 {
                    for p in self.span(y, x0, x1) {
                        let a = p[3] as u64;
                        sum[0] += p[0] as u64 * a;
                        sum[1] += p[1] as u64 * a;
                        sum[2] += p[2] as u64 * a;
                        sum[3] += a;
                    }
                }
                let n = ((x1 - x0) * (y1 - y0)) as u64;
                let c = |s: u64| ((s + n * 255 / 2) / (n * 255)) as u8;
                out.push([c(sum[0]), c(sum[1]), c(sum[2]), ((sum[3] + n / 2) / n) as u8]);
            }
        }
        (w as usize, h as usize, out)
    }
}

/// `a * b / 255`, rounded.
pub fn mul255(a: u8, b: u8) -> u8 {
    ((a as u32 * b as u32 + 127) / 255) as u8
}

/// Source-over blend of `src` on `dst`, with `src` scaled by `coverage`.
pub fn over(dst: Rgba, src: Rgba, coverage: u8) -> Rgba {
    let sa = mul255(src[3], coverage) as u32;
    if sa == 0 {
        return dst;
    }
    if sa == 255 {
        return src;
    }
    let da = dst[3] as u32;
    // Alpha scaled by 255 to keep the division exact.
    let oa = sa * 255 + da * (255 - sa);
    let mix =
        |s: u8, d: u8| ((s as u32 * sa * 255 + d as u32 * da * (255 - sa) + oa / 2) / oa) as u8;
    [mix(src[0], dst[0]), mix(src[1], dst[1]), mix(src[2], dst[2]), ((oa + 127) / 255) as u8]
}

/// Moves from `a` to `b` by `t`/255, weighting colour by alpha so that
/// invisible colours never bleed into the result.
pub fn lerp(a: Rgba, b: Rgba, t: u8) -> Rgba {
    match t {
        0 => return a,
        255 => return b,
        _ => {}
    }
    let (wa, wb) = (a[3] as u32 * (255 - t as u32), b[3] as u32 * t as u32);
    let sum = wa + wb;
    if sum == 0 {
        return if t < 128 { a } else { b };
    }
    let mix = |x: u8, y: u8| ((x as u32 * wa + y as u32 * wb + sum / 2) / sum) as u8;
    [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2]), ((sum + 127) / 255) as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn over_handles_opaque_and_transparent() {
        assert_eq!(over([0, 0, 0, 255], [255, 255, 255, 255], 128), [128, 128, 128, 255]);
        assert_eq!(over([9, 9, 9, 0], [200, 100, 50, 255], 128), [200, 100, 50, 128]);
        assert_eq!(over([1, 2, 3, 77], [200, 100, 50, 255], 0), [1, 2, 3, 77]);
    }

    #[test]
    fn lerp_ignores_invisible_colour() {
        assert_eq!(lerp([255, 0, 0, 0], [0, 0, 255, 255], 100), [0, 0, 255, 100]);
        assert_eq!(lerp([0, 0, 0, 255], [255, 255, 255, 255], 51), [51, 51, 51, 255]);
    }

    #[test]
    fn downsample_averages_and_handles_partial_blocks() {
        let mut img = Image::new(3, 1, [0, 0, 0, 255]);
        img.set(0, 0, [255, 255, 255, 255]);
        img.set(2, 0, [255, 0, 0, 0]);
        let (w, h, px) = img.downsample_premultiplied(img.bounds(), 1);
        assert_eq!((w, h), (2, 1));
        assert_eq!(px, vec![[128, 128, 128, 255], [0, 0, 0, 0]]);
    }
}
