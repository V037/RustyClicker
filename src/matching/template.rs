use super::grayscale::rgb_to_gray;
use super::pool::match_pool;
use crate::core::CoreError;
use image::RgbaImage;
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

/// A hit this good ends the search early: nothing else could be a clearly better match.
const CERTAIN_SCORE: f32 = 0.99;
/// Maximum pyramid depth for the coarse-to-fine search.
const MAX_PYRAMID_LEVELS: usize = 4;
/// Smallest template side (px) allowed at the coarsest pyramid level. Below this the
/// shrunken template carries too little detail and real matches get missed.
const MIN_COARSE_SIDE: u32 = 8;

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

/// One compiled search pattern: the whole template, or the template minus its first
/// `dx` columns / `dy` rows (alignment retries, see `find_match_detailed`).
struct Variant {
    matcher: corrmatch::Matcher,
    dx: u32,
    dy: u32,
}

impl Variant {
    fn build(
        gray: &[u8],
        width: u32,
        height: u32,
        dx: u32,
        dy: u32,
        levels: usize,
    ) -> Result<Option<Self>, CoreError> {
        let (w, h) = (width - dx, height - dy);
        let mut pixels = Vec::with_capacity((w * h) as usize);
        for row in dy..height {
            let start = (row * width + dx) as usize;
            pixels.extend_from_slice(&gray[start..start + w as usize]);
        }
        if pixels.iter().all(|&p| p == pixels[0]) {
            return Ok(None);
        }
        let w_usize =
            usize::try_from(w).map_err(|_| CoreError::DimensionsTooLarge("Image width"))?;
        let h_usize =
            usize::try_from(h).map_err(|_| CoreError::DimensionsTooLarge("Image height"))?;
        let template = corrmatch::Template::new(pixels, w_usize, h_usize)
            .map_err(|error| CoreError::TemplateCreation(error.to_string()))?;
        let mut compile_config = corrmatch::CompileConfigNoRot::default();
        compile_config.max_levels = levels;
        let compiled = corrmatch::CompiledTemplate::compile_unrotated(&template, compile_config)
            .map_err(|error| CoreError::TemplateCompilation(error.to_string()))?;
        let mut match_config = corrmatch::MatchConfig::default();
        match_config.parallel = true;
        match_config.max_image_levels = levels;
        Ok(Some(Self {
            matcher: corrmatch::Matcher::new(compiled).with_config(match_config),
            dx,
            dy,
        }))
    }
}

pub struct PreparedTemplate {
    pub width: u32,
    pub height: u32,
    gray_energy: f64,
    /// Grayscale pixels, kept to score alignment-retry hits exactly.
    gray: Vec<u8>,
    main: Option<Variant>,
    shifted: Vec<Variant>,
}

impl PreparedTemplate {
    /// Prepares a grayscale, mean-centered template for normalized correlation.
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
        let levels = pyramid_levels(width, height);
        let (main, shifted) = if gray_energy > 1e-12 {
            let main = Variant::build(&gray, width, height, 0, 0, levels)?;
            let mut shifted = Vec::new();
            // Without a pyramid the search is exhaustive; alignment cannot hide a target.
            if levels > 1 {
                // One level shallower than the main pass (deeper levels misalign in steps
                // of 4 or 8 px too), but never below 2, which would be a slow full search.
                let retry_levels = (levels - 1).max(2);
                for (dx, dy) in [(1, 0), (0, 1), (1, 1)] {
                    if let Some(variant) =
                        Variant::build(&gray, width, height, dx, dy, retry_levels)?
                    {
                        shifted.push(variant);
                    }
                }
            }
            (main, shifted)
        } else {
            (None, Vec::new())
        };
        Ok(Self {
            width,
            height,
            gray_energy,
            gray,
            main,
            shifted,
        })
    }

    pub fn is_valid(&self) -> bool {
        self.width > 0 && self.height > 0 && self.gray_energy > 1e-12 && self.main.is_some()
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
        if !self.is_valid()
            || self.width > screen_width
            || self.height > screen_height
            || stop.is_some_and(|flag| flag.load(Ordering::Acquire))
        {
            return Ok(None);
        }
        let Some(main) = &self.main else {
            return Ok(None);
        };
        let width = usize::try_from(screen_width)
            .map_err(|_| CoreError::DimensionsTooLarge("Screenshot width"))?;
        let height = usize::try_from(screen_height)
            .map_err(|_| CoreError::DimensionsTooLarge("Screenshot height"))?;
        let image = corrmatch::ImageView::from_slice(screen_gray, width, height)
            .map_err(|error| CoreError::MatcherInput(error.to_string()))?;
        let pool = match_pool(thread_count)?;

        // The search runs on shrunken copies first (an image pyramid). Shrinking averages
        // 2x2 blocks, so a target at an odd x/y lines up differently with the blocks than
        // the template does and can be missed. Without a near-perfect hit, retry with the
        // template shifted by one pixel and keep the best result.
        let mut best: Option<MatchResult> = None;
        for variant in std::iter::once(main).chain(&self.shifted) {
            if stop.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Ok(None);
            }
            let result = match pool.install(|| variant.matcher.match_image(image)) {
                Ok(result) => result,
                Err(corrmatch::CorrMatchError::NoCandidates { .. }) => continue,
                Err(error) => {
                    let msg = error.to_string();
                    if msg.contains("no candidates") {
                        continue;
                    }
                    return Err(CoreError::MatcherExecution(msg));
                }
            };
            if let Some(hit) = self.accept(
                variant,
                result,
                screen_gray,
                screen_width,
                screen_height,
                confidence,
            ) && best.is_none_or(|b| hit.score > b.score)
            {
                best = Some(hit);
            }
            if best.is_some_and(|b| b.score >= CERTAIN_SCORE) {
                break;
            }
        }
        if stop.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            return Ok(None);
        }
        Ok(best)
    }

    /// Converts a raw candidate into a match for the full template, or `None` when it
    /// does not beat `confidence`. Shifted-variant hits are re-scored with the full
    /// template so every score means the same thing.
    fn accept(
        &self,
        variant: &Variant,
        found: corrmatch::Match,
        screen_gray: &[u8],
        screen_width: u32,
        screen_height: u32,
        confidence: f32,
    ) -> Option<MatchResult> {
        if found.score.is_nan() || found.score < confidence - 0.05 {
            return None;
        }
        let max_x = (screen_width - self.width) as f32;
        let max_y = (screen_height - self.height) as f32;
        let x = (found.x.round() - variant.dx as f32).clamp(0.0, max_x) as u32;
        let y = (found.y.round() - variant.dy as f32).clamp(0.0, max_y) as u32;
        let score = if variant.dx == 0 && variant.dy == 0 {
            found.score
        } else {
            zncc_at(
                &self.gray,
                self.width,
                self.height,
                screen_gray,
                screen_width,
                x,
                y,
            )
        };
        if score.is_nan() || score <= confidence {
            return None;
        }
        Some(MatchResult {
            x,
            y,
            width: self.width,
            height: self.height,
            score,
        })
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
}

/// Exact zero-mean normalized cross-correlation of the template placed at `(x, y)`.
fn zncc_at(template: &[u8], tw: u32, th: u32, image: &[u8], iw: u32, x: u32, y: u32) -> f32 {
    let n = f64::from(tw * th);
    let (mut st, mut si, mut stt, mut sii, mut sti) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for row in 0..th {
        let t = &template[(row * tw) as usize..((row + 1) * tw) as usize];
        let start = ((y + row) * iw + x) as usize;
        for (&a, &b) in t.iter().zip(&image[start..start + tw as usize]) {
            let (a, b) = (u64::from(a), u64::from(b));
            st += a;
            si += b;
            stt += a * a;
            sii += b * b;
            sti += a * b;
        }
    }
    let (st, si) = (st as f64, si as f64);
    let cov = sti as f64 - st * si / n;
    let var_t = stt as f64 - st * st / n;
    let var_i = sii as f64 - si * si / n;
    if var_t <= 0.0 || var_i <= 0.0 {
        return 0.0;
    }
    (cov / (var_t * var_i).sqrt()) as f32
}
