use super::grayscale::rgb_to_gray;
use super::pool::match_pool;
use crate::core::CoreError;
use image::RgbaImage;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchResult {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub score: f32,
}

impl MatchResult {
    pub fn center_x(&self) -> u32 {
        self.x + self.width / 2
    }

    pub fn center_y(&self) -> u32 {
        self.y + self.height / 2
    }
}

/// Maximum pyramid depth for the coarse-to-fine search.
const MAX_PYRAMID_LEVELS: usize = 4;
/// Smallest template side (px) allowed at the coarsest pyramid level. Below this the
/// shrunken template carries too little detail and real matches get missed.
const MIN_COARSE_SIDE: u32 = 8;
/// Largest pattern (pixels) whose window dot product fits in i32.
const ROW_DOT_MAX_PIXELS: i64 = (i32::MAX / (255 * 255)) as i64;
/// Largest pattern (pixels) whose ZNCC terms fit in i64 (`n^2 * 255^2 < 2^63`).
const EXACT_I64_PIXELS: i64 = 11_000_000;
/// Search radius (in pixels of the level) when refining a candidate on the next finer
/// level. The first step from the coarse level gets one more pixel of slack.
const REFINE_RADIUS: usize = 2;
/// Bytes of padding after every image row, so the kernel can read whole 16-byte chunks.
const ROW_PAD: usize = 16;

/// Coarse peaks followed down to full resolution: many for small templates, whose
/// shrunken form is easily confused with repeated screen content (text, icons), fewer
/// for big ones, which are distinctive and costly to refine.
fn candidate_limit(pixels: usize) -> usize {
    ((1usize << 22) / pixels.max(1)).clamp(16, 1024)
}

/// Deepest pyramid that keeps the template's shorter side at least `MIN_COARSE_SIDE`
/// pixels at the coarsest level: 64 px -> 4 levels, 32 -> 3, 16 -> 2, smaller -> 1.
pub(crate) fn pyramid_levels(width: u32, height: u32) -> usize {
    let side = width.min(height) / MIN_COARSE_SIDE;
    let levels = if side == 0 {
        1
    } else {
        side.ilog2() as usize + 1
    };
    levels.clamp(1, MAX_PYRAMID_LEVELS)
}

/// A grayscale image with padded rows (`stride >= width + ROW_PAD`).
struct Plane {
    data: Vec<u8>,
    width: usize,
    height: usize,
    stride: usize,
}

impl Plane {
    /// `parallel` runs on the current rayon pool; templates are built without one.
    fn copy_from(
        src: &[u8],
        width: usize,
        height: usize,
        src_stride: usize,
        parallel: bool,
    ) -> Self {
        let stride = width + ROW_PAD;
        let mut data = vec![0u8; stride * height];
        let copy = |(dst, src): (&mut [u8], &[u8])| dst[..width].copy_from_slice(&src[..width]);
        if parallel {
            data.par_chunks_mut(stride)
                .zip(src.par_chunks(src_stride))
                .for_each(copy);
        } else {
            data.chunks_mut(stride)
                .zip(src.chunks(src_stride))
                .for_each(copy);
        }
        Self {
            data,
            width,
            height,
            stride,
        }
    }

    /// Halves the plane with a 2x2 box filter (odd last row/column dropped).
    fn downsample(&self, parallel: bool) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let stride = width + ROW_PAD;
        let mut data = vec![0u8; stride * height];
        let shrink_row = |(y, dst): (usize, &mut [u8])| {
            let row0 = &self.data[2 * y * self.stride..];
            let row1 = &self.data[(2 * y + 1) * self.stride..];
            for (x, out) in dst[..width].iter_mut().enumerate() {
                let sum = u16::from(row0[2 * x])
                    + u16::from(row0[2 * x + 1])
                    + u16::from(row1[2 * x])
                    + u16::from(row1[2 * x + 1]);
                *out = ((sum + 2) / 4) as u8;
            }
        };
        if parallel {
            data.par_chunks_mut(stride).enumerate().for_each(shrink_row);
        } else {
            data.chunks_mut(stride).enumerate().for_each(shrink_row);
        }
        Self {
            data,
            width,
            height,
            stride,
        }
    }
}

/// One template level, laid out for `window_sums`: rows padded with zeros to a whole
/// number of 16-byte chunks.
struct Pattern {
    data: Vec<u8>,
    /// Template columns `(2k, 2k + 1)` of every row packed as two i16 in an i32 and
    /// repeated four times, for `row_dots`. Empty unless built `with_pairs`.
    pairs: Vec<[i32; 4]>,
    width: usize,
    height: usize,
    stride: usize,
    /// Keeps the image bytes that fall under the zero padding of the last chunk out of
    /// the window sums.
    tail_mask: [u8; 16],
    /// Rows after which the 32-bit SIMD accumulators are flushed to 64 bits.
    flush_rows: usize,
    count: i64,
    sum: i64,
    /// `count * sum(t^2) - sum(t)^2`, always > 0.
    var_f64: f64,
}

impl Pattern {
    /// The template minus its first `dx` columns and `dy` rows, shrunk `level` times.
    /// `None` when that leaves nothing or a flat pattern.
    fn build(gray: &[u8], width: u32, height: u32, dx: u32, dy: u32, level: usize) -> Option<Self> {
        let (width, height) = (width as usize, height as usize);
        let (dx, dy) = (dx as usize, dy as usize);
        if dx >= width || dy >= height {
            return None;
        }
        let (w, h) = (width - dx, height - dy);
        let mut pixels = Vec::with_capacity(w * h);
        for row in dy..height {
            pixels.extend_from_slice(&gray[row * width + dx..(row + 1) * width]);
        }
        let mut plane = Plane::copy_from(&pixels, w, h, w, false);
        for _ in 0..level {
            plane = plane.downsample(false);
        }
        let (w, h) = (plane.width, plane.height);
        if w == 0 || h == 0 {
            return None;
        }
        let stride = w.div_ceil(16) * 16;
        let mut data = vec![0u8; stride * h];
        let (mut sum, mut sum_sq) = (0i64, 0i64);
        for row in 0..h {
            let src = &plane.data[row * plane.stride..row * plane.stride + w];
            data[row * stride..row * stride + w].copy_from_slice(src);
            for &p in src {
                sum += i64::from(p);
                sum_sq += i64::from(p) * i64::from(p);
            }
        }
        let count = (w * h) as i64;
        let var = i128::from(count) * i128::from(sum_sq) - i128::from(sum) * i128::from(sum);
        if var <= 0 {
            return None;
        }
        let mut tail_mask = [0u8; 16];
        tail_mask[..w % 16].fill(0xFF);
        // Per row and 32-bit lane: at most 4 products of 255 * 255 per chunk.
        let per_row = (stride / 16) as u64 * 4 * 255 * 255;
        let flush_rows = (i32::MAX as u64 / per_row).max(1) as usize;
        Some(Self {
            pairs: Vec::new(),
            data,
            width: w,
            height: h,
            stride,
            tail_mask,
            flush_rows,
            count,
            sum,
            var_f64: var as f64,
        })
    }

    /// Adds the layout for the exhaustive `row_dots` scan, if the pattern is small
    /// enough for its 32-bit sums.
    fn with_pairs(mut self) -> Self {
        if self.count <= ROW_DOT_MAX_PIXELS {
            let used = self.width.div_ceil(2) * 2;
            self.pairs = self
                .data
                .chunks(self.stride)
                .flat_map(|row| {
                    row[..used]
                        .chunks(2)
                        .map(|pair| [i32::from(pair[0]) | (i32::from(pair[1]) << 16); 4])
                })
                .collect();
        }
        self
    }

    /// ZNCC of the pattern placed at `(x, y)` on `image` (same pyramid level).
    #[inline]
    fn score_at(&self, image: &Plane, x: usize, y: usize) -> f32 {
        let (dot, sum, sum_sq) = window_sums(self, image, x, y);
        self.zncc(dot, sum, sum_sq)
    }

    /// ZNCC from the window's `sum(t * i)`, `sum(i)` and `sum(i^2)`.
    #[inline(always)]
    fn zncc(&self, dot: i64, sum: i64, sum_sq: i64) -> f32 {
        let (var_i, cov) = if self.count <= EXACT_I64_PIXELS {
            // Both terms stay below n^2 * 255^2 < 2^63, so wrapping i64 math is exact.
            let n = self.count;
            (
                n.wrapping_mul(sum_sq).wrapping_sub(sum.wrapping_mul(sum)) as f64,
                n.wrapping_mul(dot).wrapping_sub(self.sum.wrapping_mul(sum)) as f64,
            )
        } else {
            let n = i128::from(self.count);
            let sum = i128::from(sum);
            (
                (n * i128::from(sum_sq) - sum * sum) as f64,
                (n * i128::from(dot) - i128::from(self.sum) * sum) as f64,
            )
        };
        if var_i <= 0.0 {
            return 0.0;
        }
        (cov / (self.var_f64 * var_i).sqrt()) as f32
    }
}

/// `(sum(t * i), sum(i), sum(i^2))` over the window of `image` at `(x, y)`.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn window_sums(p: &Pattern, image: &Plane, x: usize, y: usize) -> (i64, i64, i64) {
    use std::arch::x86_64::*;
    debug_assert!(x + p.width <= image.width && y + p.height <= image.height);
    let (mut dot64, mut sq64) = (0i64, 0i64);
    let hsum = |v: __m128i| -> i64 {
        let mut lanes = [0i32; 4];
        // SAFETY: `lanes` is 16 writable bytes.
        unsafe { _mm_storeu_si128(lanes.as_mut_ptr().cast(), v) };
        lanes.iter().map(|&l| i64::from(l)).sum()
    };
    // SAFETY: SSE2 is part of the x86_64 baseline. Every read starts inside a row and
    // stays within `x + stride` of it: pattern rows are `stride` (a multiple of 16) long,
    // and `x + p.width <= image.width` with `ROW_PAD` bytes after every image row.
    unsafe {
        let zero = _mm_setzero_si128();
        let mask = _mm_loadu_si128(p.tail_mask.as_ptr().cast());
        let full = p.width / 16;
        let tail = p.width % 16;
        let mut sum = zero;
        let (mut dot, mut sq) = (zero, zero);
        let mut rows = 0;
        for row in 0..p.height {
            let ip = image.data.as_ptr().add((y + row) * image.stride + x);
            let tp = p.data.as_ptr().add(row * p.stride);
            let mut chunk16 = |iv: __m128i, tv: __m128i| {
                let ilo = _mm_unpacklo_epi8(iv, zero);
                let ihi = _mm_unpackhi_epi8(iv, zero);
                let tlo = _mm_unpacklo_epi8(tv, zero);
                let thi = _mm_unpackhi_epi8(tv, zero);
                dot = _mm_add_epi32(
                    dot,
                    _mm_add_epi32(_mm_madd_epi16(ilo, tlo), _mm_madd_epi16(ihi, thi)),
                );
                sq = _mm_add_epi32(
                    sq,
                    _mm_add_epi32(_mm_madd_epi16(ilo, ilo), _mm_madd_epi16(ihi, ihi)),
                );
                sum = _mm_add_epi64(sum, _mm_sad_epu8(iv, zero));
            };
            for c in 0..full {
                chunk16(
                    _mm_loadu_si128(ip.add(c * 16).cast()),
                    _mm_loadu_si128(tp.add(c * 16).cast()),
                );
            }
            if tail > 8 {
                chunk16(
                    _mm_and_si128(_mm_loadu_si128(ip.add(full * 16).cast()), mask),
                    _mm_loadu_si128(tp.add(full * 16).cast()),
                );
            } else if tail > 0 {
                // Narrow tail: 8 bytes are enough, halving the work for it.
                let iv = _mm_and_si128(_mm_loadl_epi64(ip.add(full * 16).cast()), mask);
                let tv = _mm_loadl_epi64(tp.add(full * 16).cast());
                let ilo = _mm_unpacklo_epi8(iv, zero);
                let tlo = _mm_unpacklo_epi8(tv, zero);
                dot = _mm_add_epi32(dot, _mm_madd_epi16(ilo, tlo));
                sq = _mm_add_epi32(sq, _mm_madd_epi16(ilo, ilo));
                sum = _mm_add_epi64(sum, _mm_sad_epu8(iv, zero));
            }
            rows += 1;
            if rows == p.flush_rows {
                dot64 += hsum(dot);
                sq64 += hsum(sq);
                dot = zero;
                sq = zero;
                rows = 0;
            }
        }
        dot64 += hsum(dot);
        sq64 += hsum(sq);
        let mut sums = [0i64; 2];
        _mm_storeu_si128(sums.as_mut_ptr().cast(), sum);
        (dot64, sums[0] + sums[1], sq64)
    }
}

#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
fn window_sums(p: &Pattern, image: &Plane, x: usize, y: usize) -> (i64, i64, i64) {
    let (mut dot, mut sum, mut sum_sq) = (0i64, 0i64, 0i64);
    for row in 0..p.height {
        let t = &p.data[row * p.stride..row * p.stride + p.width];
        let start = (y + row) * image.stride + x;
        for (&a, &b) in t.iter().zip(&image.data[start..start + p.width]) {
            let (a, b) = (i64::from(a), i64::from(b));
            dot += a * b;
            sum += b;
            sum_sq += b * b;
        }
    }
    (dot, sum, sum_sq)
}

/// Summed-area tables of an image and its squares. Wrapping 32-bit arithmetic is exact
/// for any window whose true sums fit in 32 bits, which `ROW_DOT_MAX_PIXELS` ensures.
struct Integral {
    sum: Vec<u32>,
    sum_sq: Vec<u32>,
    stride: usize,
}

impl Integral {
    fn new(image: &Plane) -> Self {
        let stride = image.width + 1;
        let mut sum = vec![0u32; stride * (image.height + 1)];
        let mut sum_sq = vec![0u32; stride * (image.height + 1)];
        // Prefix sums along each row (in parallel), then accumulated down the rows.
        sum[stride..]
            .par_chunks_mut(stride)
            .zip(sum_sq[stride..].par_chunks_mut(stride))
            .enumerate()
            .for_each(|(y, (sum, sum_sq))| {
                let row = &image.data[y * image.stride..y * image.stride + image.width];
                let (mut run, mut run_sq) = (0u32, 0u32);
                for ((&p, s), q) in row.iter().zip(&mut sum[1..]).zip(&mut sum_sq[1..]) {
                    let p = u32::from(p);
                    run = run.wrapping_add(p);
                    run_sq = run_sq.wrapping_add(p * p);
                    *s = run;
                    *q = run_sq;
                }
            });
        for table in [&mut sum, &mut sum_sq] {
            for y in 1..image.height {
                let (above, here) = table[y * stride..(y + 2) * stride].split_at_mut(stride);
                for (h, &a) in here.iter_mut().zip(above.iter()) {
                    *h = h.wrapping_add(a);
                }
            }
        }
        Self {
            sum,
            sum_sq,
            stride,
        }
    }

    /// `(sum(i), sum(i^2))` over the `w` x `h` window at `(x, y)`.
    #[inline(always)]
    fn window(&self, x: usize, y: usize, w: usize, h: usize) -> (i64, i64) {
        let at = |table: &[u32]| {
            let (top, bottom) = (y * self.stride, (y + h) * self.stride);
            table[bottom + x + w]
                .wrapping_sub(table[bottom + x])
                .wrapping_sub(table[top + x + w])
                .wrapping_add(table[top + x])
        };
        (i64::from(at(&self.sum)), i64::from(at(&self.sum_sq)))
    }
}

/// Fills `out[x]` with `sum(t * i)` for the windows at `(x, y)`, `x` in `0..out.len()`.
/// Eight neighbouring windows are computed together: each step multiplies two template
/// columns with the image at eight offsets at once.
#[cfg(target_arch = "x86_64")]
fn row_dots(p: &Pattern, image: &Plane, y: usize, out: &mut [i32]) {
    use std::arch::x86_64::*;
    debug_assert!(out.len() + p.width <= image.width + 1 && y + p.height <= image.height);
    debug_assert!(!p.pairs.is_empty() && p.count <= ROW_DOT_MAX_PIXELS);
    let pairs = p.width.div_ceil(2);
    for (group, chunk) in out.chunks_mut(8).enumerate() {
        let x = group * 8;
        let mut lanes = [0i32; 8];
        // SAFETY: SSE2 is part of the x86_64 baseline. The furthest read starts at
        // `x + 2 * pairs - 1 <= x + p.width` and is 8 bytes long; with `x < image.width -
        // p.width + 8` that ends before `image.width + ROW_PAD`, inside the padded row.
        // `p.pairs` holds `pairs` entries per row. Each lane sums at most
        // `ROW_DOT_MAX_PIXELS` products of 255 * 255, which fits in i32.
        unsafe {
            let zero = _mm_setzero_si128();
            let (mut lo, mut hi) = (zero, zero);
            for row in 0..p.height {
                let ip = image.data.as_ptr().add((y + row) * image.stride + x);
                let tp = p.pairs.as_ptr().add(row * pairs);
                for pair in 0..pairs {
                    let a = _mm_loadl_epi64(ip.add(2 * pair).cast());
                    let b = _mm_loadl_epi64(ip.add(2 * pair + 1).cast());
                    let ab = _mm_unpacklo_epi8(a, b);
                    let t = _mm_loadu_si128(tp.add(pair).cast());
                    lo = _mm_add_epi32(lo, _mm_madd_epi16(_mm_unpacklo_epi8(ab, zero), t));
                    hi = _mm_add_epi32(hi, _mm_madd_epi16(_mm_unpackhi_epi8(ab, zero), t));
                }
            }
            _mm_storeu_si128(lanes.as_mut_ptr().cast(), lo);
            _mm_storeu_si128(lanes.as_mut_ptr().add(4).cast(), hi);
        }
        chunk.copy_from_slice(&lanes[..chunk.len()]);
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn row_dots(p: &Pattern, image: &Plane, y: usize, out: &mut [i32]) {
    for (x, out) in out.iter_mut().enumerate() {
        *out = window_sums(p, image, x, y).0 as i32;
    }
}

/// A pattern built from the template minus its first `dx` columns and `dy` rows, so
/// on a shrunken level it lines up with targets at another phase of the blocks.
struct Phase {
    pattern: Pattern,
    dx: usize,
    dy: usize,
}

impl Phase {
    /// The patterns of one pyramid level, empty if the whole template is flat there.
    ///
    /// Shrinking averages blocks of `2^level` pixels, so a target whose position is not
    /// a multiple of the block size lines up differently with the blocks than the
    /// template does and scores lower. A second pattern shifted by half a block
    /// diagonally halves the worst misalignment.
    fn build_all(gray: &[u8], width: u32, height: u32, level: usize) -> Vec<Self> {
        let Some(pattern) = Pattern::build(gray, width, height, 0, 0, level) else {
            return Vec::new();
        };
        let mut phases = vec![Self {
            pattern,
            dx: 0,
            dy: 0,
        }];
        let half = (1u32 << level) / 2;
        if half > 0
            && let Some(pattern) = Pattern::build(gray, width, height, half, half, level)
        {
            phases.push(Self {
                pattern,
                dx: half as usize,
                dy: half as usize,
            });
        }
        phases
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    /// Estimated top-left corner at full resolution.
    x: usize,
    y: usize,
    score: f32,
}

pub struct PreparedTemplate {
    pub width: u32,
    pub height: u32,
    gray_energy: f64,
    /// Pyramid level of the exhaustive search.
    coarse_level: usize,
    /// The phase patterns of levels `0..coarse_level`, for refining candidates.
    levels: Vec<Vec<Phase>>,
    /// The phase patterns of `coarse_level`, searched exhaustively.
    phases: Vec<Phase>,
    /// Coarse candidates refined per scan.
    candidates: usize,
}

impl PreparedTemplate {
    /// Prepares a grayscale template pyramid for normalized correlation.
    pub fn new(source: RgbaImage) -> Result<Self, CoreError> {
        let (width, height) = source.dimensions();
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidImageDimensions);
        }
        let rgb: Vec<u8> = source
            .pixels()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect();
        let gray = rgb_to_gray(&rgb, width, height)?;
        let pixel_count = gray.len() as i64;
        let gray_sum: i64 = gray.iter().map(|&pixel| i64::from(pixel)).sum();
        let integer_mean = gray_sum / pixel_count;
        let gray_energy: i64 = gray
            .iter()
            .map(|&pixel| {
                let centered = i64::from(pixel) - integer_mean;
                centered * centered
            })
            .sum();
        let gray_energy = gray_energy as f64;

        let mut levels = Vec::new();
        if gray_energy > 1e-12 {
            for level in 0..pyramid_levels(width, height) {
                let phases = Phase::build_all(&gray, width, height, level);
                // A template whose detail vanishes when shrunk is searched less deep.
                if phases.is_empty() {
                    break;
                }
                levels.push(phases);
            }
        }
        let coarse_level = levels.len().saturating_sub(1);
        let phases = levels.pop().unwrap_or_default();
        let phases = phases
            .into_iter()
            .map(|phase| Phase {
                pattern: phase.pattern.with_pairs(),
                ..phase
            })
            .collect();
        Ok(Self {
            width,
            height,
            gray_energy,
            coarse_level,
            levels,
            phases,
            candidates: candidate_limit(width as usize * height as usize),
        })
    }

    pub fn is_valid(&self) -> bool {
        self.width > 0 && self.height > 0 && self.gray_energy > 1e-12 && !self.phases.is_empty()
    }

    pub fn find_match_detailed(
        &self,
        screen_gray: &[u8],
        screen_width: u32,
        screen_height: u32,
        confidence: f32,
        stop: Option<&AtomicBool>,
        thread_count: usize,
    ) -> Result<Option<MatchResult>, CoreError> {
        Ok(self
            .scan(screen_gray, screen_width, screen_height, stop, thread_count)?
            .into_iter()
            .next()
            .filter(|best| best.score > confidence))
    }

    /// Every place that scores above `confidence`, best first. Of overlapping places only
    /// the best one is kept.
    pub fn find_all(
        &self,
        screen_gray: &[u8],
        screen_width: u32,
        screen_height: u32,
        confidence: f32,
        stop: Option<&AtomicBool>,
        thread_count: usize,
    ) -> Result<Vec<MatchResult>, CoreError> {
        let mut kept: Vec<MatchResult> = Vec::new();
        for hit in self.scan(screen_gray, screen_width, screen_height, stop, thread_count)? {
            if hit.score > confidence
                && kept.iter().all(|k| {
                    k.x.abs_diff(hit.x) * 2 >= self.width || k.y.abs_diff(hit.y) * 2 >= self.height
                })
            {
                kept.push(hit);
            }
        }
        Ok(kept)
    }

    /// All refined candidates, best first.
    fn scan(
        &self,
        screen_gray: &[u8],
        screen_width: u32,
        screen_height: u32,
        stop: Option<&AtomicBool>,
        thread_count: usize,
    ) -> Result<Vec<MatchResult>, CoreError> {
        let stopped = || stop.is_some_and(|flag| flag.load(Ordering::Acquire));
        if !self.is_valid() || self.width > screen_width || self.height > screen_height || stopped()
        {
            return Ok(Vec::new());
        }
        let width = usize::try_from(screen_width)
            .map_err(|_| CoreError::DimensionsTooLarge("Screenshot width"))?;
        let height = usize::try_from(screen_height)
            .map_err(|_| CoreError::DimensionsTooLarge("Screenshot height"))?;
        let expected = width
            .checked_mul(height)
            .ok_or(CoreError::DimensionsTooLarge("Screenshot"))?;
        if screen_gray.len() < expected {
            return Err(CoreError::MatcherInput(format!(
                "screenshot buffer has {} bytes, expected {expected}",
                screen_gray.len()
            )));
        }
        let pool = match_pool(thread_count)?;
        let found = pool.install(|| self.search(screen_gray, width, height, &stopped));
        if stopped() {
            return Ok(Vec::new());
        }
        Ok(found
            .into_iter()
            .filter(|hit| !hit.score.is_nan())
            .map(|hit| MatchResult {
                x: hit.x as u32,
                y: hit.y as u32,
                width: self.width,
                height: self.height,
                score: hit.score,
            })
            .collect())
    }

    pub fn find_match(
        &self,
        screen_gray: &[u8],
        screen_width: u32,
        screen_height: u32,
        confidence: f32,
        stop: Option<&AtomicBool>,
        thread_count: usize,
    ) -> Result<Option<(u32, u32, u32, u32)>, CoreError> {
        self.find_match_detailed(
            screen_gray,
            screen_width,
            screen_height,
            confidence,
            stop,
            thread_count,
        )
        .map(|opt| opt.map(|m| (m.x, m.y, m.width, m.height)))
    }

    /// Coarse-to-fine search: every phase pattern is scored at every position of the
    /// shrunken screen, the best distinct peaks are then followed down the pyramid with
    /// small local searches, and the final score is the exact full-resolution ZNCC.
    fn search(
        &self,
        screen: &[u8],
        width: usize,
        height: usize,
        stopped: &dyn Fn() -> bool,
    ) -> Vec<Candidate> {
        // The screen pyramid is built once and shared by all patterns.
        let mut pyramid = vec![Plane::copy_from(screen, width, height, width, true)];
        for _ in 0..self.coarse_level {
            let next = pyramid
                .last()
                .expect("pyramid is not empty")
                .downsample(true);
            pyramid.push(next);
        }
        let coarse = &pyramid[self.coarse_level];
        let scale = 1usize << self.coarse_level;

        let integral = self
            .phases
            .iter()
            .any(|phase| !phase.pattern.pairs.is_empty())
            .then(|| Integral::new(coarse));

        let mut candidates = Vec::new();
        for phase in &self.phases {
            if stopped() {
                return Vec::new();
            }
            let peaks = coarse_peaks(&phase.pattern, coarse, integral.as_ref(), self.candidates);
            for (score, cx, cy) in peaks {
                candidates.push(Candidate {
                    x: (cx * scale).saturating_sub(phase.dx),
                    y: (cy * scale).saturating_sub(phase.dy),
                    score,
                });
            }
        }
        // Peaks of different phases for the same spot land within a block of each other.
        let mut candidates = suppress(candidates, scale, self.candidates);

        for level in (0..self.coarse_level).rev() {
            if stopped() {
                return Vec::new();
            }
            let phases = &self.levels[level];
            let image = &pyramid[level];
            // Shrunken levels are still misaligned, so their best spot can be off by more.
            let radius = if level > 0 || level + 1 == self.coarse_level {
                REFINE_RADIUS + 1
            } else {
                REFINE_RADIUS
            };
            candidates.par_iter_mut().for_each(|candidate| {
                let mut best = Candidate {
                    score: f32::NEG_INFINITY,
                    ..*candidate
                };
                for phase in phases {
                    let (x, y, score) = refine(
                        &phase.pattern,
                        image,
                        (candidate.x + phase.dx) >> level,
                        (candidate.y + phase.dy) >> level,
                        radius,
                    );
                    if score > best.score {
                        best = Candidate {
                            x: (x << level).saturating_sub(phase.dx),
                            y: (y << level).saturating_sub(phase.dy),
                            score,
                        };
                    }
                }
                *candidate = best;
            });
            // Refinement can pull several candidates onto the same spot. No other pruning:
            // the intermediate levels are misaligned too and can rank the target low.
            candidates = suppress(candidates, 0, self.candidates);
        }
        candidates
    }
}

/// The `limit` best local maxima of the pattern's ZNCC over the whole image, best first.
fn coarse_peaks(
    pattern: &Pattern,
    image: &Plane,
    integral: Option<&Integral>,
    limit: usize,
) -> Vec<(f32, usize, usize)> {
    if pattern.width > image.width || pattern.height > image.height {
        return Vec::new();
    }
    let (ow, oh) = (
        image.width - pattern.width + 1,
        image.height - pattern.height + 1,
    );
    let mut scores = vec![0f32; ow * oh];
    scores.par_chunks_mut(ow).enumerate().for_each(|(y, row)| {
        match integral.filter(|_| !pattern.pairs.is_empty()) {
            Some(integral) => {
                let mut dots = vec![0i32; row.len()];
                row_dots(pattern, image, y, &mut dots);
                for (x, (out, &dot)) in row.iter_mut().zip(&dots).enumerate() {
                    let (sum, sum_sq) = integral.window(x, y, pattern.width, pattern.height);
                    *out = pattern.zncc(i64::from(dot), sum, sum_sq);
                }
            }
            None => {
                for (x, out) in row.iter_mut().enumerate() {
                    *out = pattern.score_at(image, x, y);
                }
            }
        }
    });
    let mut peaks: Vec<(f32, usize, usize)> = (0..oh)
        .into_par_iter()
        .flat_map_iter(|y| {
            let scores = &scores;
            (0..ow).filter_map(move |x| {
                let s = scores[y * ow + x];
                if s <= 0.0 {
                    return None;
                }
                for ny in y.saturating_sub(1)..(y + 2).min(oh) {
                    for nx in x.saturating_sub(1)..(x + 2).min(ow) {
                        if scores[ny * ow + nx] > s {
                            return None;
                        }
                    }
                }
                Some((s, x, y))
            })
        })
        .collect();
    let by_score = |a: &(f32, usize, usize), b: &(f32, usize, usize)| {
        b.0.total_cmp(&a.0).then((a.2, a.1).cmp(&(b.2, b.1)))
    };
    // Plateaus yield several equal maxima; keep headroom for them before suppression.
    let keep = limit * 4;
    if peaks.len() > keep {
        peaks.select_nth_unstable_by(keep, by_score);
        peaks.truncate(keep);
    }
    peaks.sort_unstable_by(by_score);
    let mut kept: Vec<(f32, usize, usize)> = Vec::with_capacity(limit);
    for peak in peaks {
        if kept
            .iter()
            .all(|k| k.1.abs_diff(peak.1) > 1 || k.2.abs_diff(peak.2) > 1)
        {
            kept.push(peak);
            if kept.len() == limit {
                break;
            }
        }
    }
    kept
}

/// Best position of the pattern within `radius` of `(cx, cy)`.
fn refine(
    pattern: &Pattern,
    image: &Plane,
    cx: usize,
    cy: usize,
    radius: usize,
) -> (usize, usize, f32) {
    let max_x = image.width - pattern.width;
    let max_y = image.height - pattern.height;
    let (cx, cy) = (cx.min(max_x), cy.min(max_y));
    let mut best = (cx, cy, f32::NEG_INFINITY);
    for y in cy.saturating_sub(radius)..=(cy + radius).min(max_y) {
        for x in cx.saturating_sub(radius)..=(cx + radius).min(max_x) {
            let score = pattern.score_at(image, x, y);
            if score > best.2 {
                best = (x, y, score);
            }
        }
    }
    best
}

/// Sorts best first and drops candidates within `radius` (Chebyshev) of a better one.
fn suppress(mut candidates: Vec<Candidate>, radius: usize, limit: usize) -> Vec<Candidate> {
    candidates.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then((a.y, a.x).cmp(&(b.y, b.x)))
    });
    let mut kept: Vec<Candidate> = Vec::with_capacity(limit);
    for candidate in candidates {
        if kept
            .iter()
            .all(|k| k.x.abs_diff(candidate.x) > radius || k.y.abs_diff(candidate.y) > radius)
        {
            kept.push(candidate);
            if kept.len() == limit {
                break;
            }
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize, mut state: u64) -> Vec<u8> {
        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (state >> 56) as u8
            })
            .collect()
    }

    fn naive_zncc(t: &[u8], tw: usize, img: &[u8], iw: usize, x: usize, y: usize) -> f64 {
        let n = t.len() as f64;
        let (mut st, mut si, mut stt, mut sii, mut sti) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, &a) in t.iter().enumerate() {
            let b = f64::from(img[(y + i / tw) * iw + x + i % tw]);
            let a = f64::from(a);
            st += a;
            si += b;
            stt += a * a;
            sii += b * b;
            sti += a * b;
        }
        let var_i = sii - si * si / n;
        if var_i <= 0.0 {
            return 0.0;
        }
        (sti - st * si / n) / ((stt - st * st / n) * var_i).sqrt()
    }

    #[test]
    fn kernels_match_naive_zncc() {
        let (iw, ih) = (97, 61);
        let img = noise(iw * ih, 7);
        let plane = Plane::copy_from(&img, iw, ih, iw, false);
        let integral = Integral::new(&plane);
        for (tw, th) in [
            (1, 2),
            (5, 3),
            (8, 8),
            (9, 4),
            (16, 5),
            (17, 6),
            (24, 9),
            (40, 3),
        ] {
            let t = noise(tw * th, (tw * 31 + th) as u64);
            let pattern = Pattern::build(&t, tw as u32, th as u32, 0, 0, 0)
                .unwrap()
                .with_pairs();
            let ow = iw - tw + 1;
            for y in [0, 1, ih - th] {
                let mut dots = vec![0i32; ow];
                row_dots(&pattern, &plane, y, &mut dots);
                for (x, &dot) in dots.iter().enumerate() {
                    let expected = naive_zncc(&t, tw, &img, iw, x, y);
                    let direct = pattern.score_at(&plane, x, y);
                    let (sum, sum_sq) = integral.window(x, y, tw, th);
                    let rows = pattern.zncc(i64::from(dot), sum, sum_sq);
                    assert!(
                        (f64::from(direct) - expected).abs() < 1e-5,
                        "{tw}x{th} at {x},{y}"
                    );
                    assert!(
                        (f64::from(rows) - expected).abs() < 1e-5,
                        "{tw}x{th} at {x},{y}"
                    );
                }
            }
        }
    }

    #[test]
    fn finds_every_copy_once() {
        let (w, h) = (640u32, 400u32);
        let mut screen = noise((w * h) as usize, 5);
        let tile = noise(24 * 24, 99);
        let spots = [(10u32, 13u32), (300, 77), (301, 240), (601, 370)];
        for (x, y) in spots {
            for row in 0..24u32 {
                let at = ((y + row) * w + x) as usize;
                screen[at..at + 24]
                    .copy_from_slice(&tile[(row * 24) as usize..(row * 24 + 24) as usize]);
            }
        }
        let template = PreparedTemplate::new(RgbaImage::from_fn(24, 24, |x, y| {
            let g = tile[(y * 24 + x) as usize];
            image::Rgba([g, g, g, 255])
        }))
        .unwrap();
        let mut hits: Vec<_> = template
            .find_all(&screen, w, h, 0.9, None, 2)
            .unwrap()
            .iter()
            .map(|hit| (hit.x, hit.y))
            .collect();
        hits.sort_unstable();
        assert_eq!(hits, spots);
    }

    #[test]
    fn finds_template_too_large_for_the_row_kernel() {
        // 1600 px at level 3 is 200 x 200 = 40000 px, beyond `ROW_DOT_MAX_PIXELS`.
        let (w, h) = (1700u32, 1660u32);
        let screen = noise((w * h) as usize, 3);
        let (x, y, size) = (37u32, 45u32, 1600u32);
        let template = RgbaImage::from_fn(size, size, |tx, ty| {
            let g = screen[((y + ty) * w + x + tx) as usize];
            image::Rgba([g, g, g, 255])
        });
        let template = PreparedTemplate::new(template).unwrap();
        assert!(template.phases.iter().all(|p| p.pattern.pairs.is_empty()));
        let hit = template
            .find_match_detailed(&screen, w, h, 0.9, None, 2)
            .unwrap()
            .unwrap();
        assert_eq!((hit.x, hit.y), (x, y));
        assert!(hit.score > 0.999);
    }
}
