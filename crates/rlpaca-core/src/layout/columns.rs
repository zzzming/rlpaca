/// Column detection via x-projection histogram.
///
/// Algorithm:
///   1. Build a 1-pt-resolution histogram of character x-coverage across the page.
///   2. Smooth with a 3-bucket moving average to suppress jagged edges.
///   3. Find "valleys" — contiguous runs of near-zero density wider than
///      `MIN_GAP_PTS` — those are inter-column gutters.
///   4. Return the resulting column bands sorted left to right.
use crate::types::RawChar;

/// A horizontal band on the page that constitutes one column.
#[derive(Clone, Debug)]
pub struct ColumnBand {
    pub x0: f32,
    pub x1: f32,
}

/// Minimum gutter width (in points) to be counted as a column separator.
const MIN_GAP_PTS: f32 = 18.0; // ≈ 6.35 mm — a typical multi-column gutter

/// Density threshold: a bucket is considered "empty" if it holds fewer than
/// this fraction of the average character density.
const VALLEY_THRESHOLD: f32 = 0.05;

pub fn detect(chars: &[RawChar], page_width: f32) -> Vec<ColumnBand> {
    if chars.is_empty() || page_width <= 0.0 {
        return vec![ColumnBand {
            x0: 0.0,
            x1: page_width,
        }];
    }

    let buckets = page_width.ceil() as usize + 1;
    let mut hist = vec![0u32; buckets];

    // Count how many character bounding boxes cover each 1-pt bucket.
    for c in chars {
        let left = c.bbox.x0.max(0.0) as usize;
        let right = (c.bbox.x1.ceil() as usize).min(buckets - 1);
        for slot in &mut hist[left..=right] {
            *slot += 1;
        }
    }

    // 3-bucket moving average (smoothing).
    let smoothed: Vec<f32> = (0..buckets)
        .map(|i| {
            let l = if i > 0 { hist[i - 1] } else { hist[i] };
            let r = if i + 1 < buckets {
                hist[i + 1]
            } else {
                hist[i]
            };
            (l + hist[i] + r) as f32 / 3.0
        })
        .collect();

    let avg: f32 = smoothed.iter().sum::<f32>() / buckets as f32;
    let threshold = avg * VALLEY_THRESHOLD;

    // Find gutter intervals: contiguous runs of buckets below `threshold`
    // that span at least MIN_GAP_PTS.
    let mut gutters: Vec<(f32, f32)> = Vec::new(); // (gutter_start, gutter_end) in pts
    let mut gap_start: Option<usize> = None;

    for (i, &density) in smoothed.iter().enumerate() {
        match (density <= threshold, gap_start) {
            (true, None) => gap_start = Some(i),
            (false, Some(s)) => {
                let width = (i - s) as f32;
                if width >= MIN_GAP_PTS {
                    gutters.push((s as f32, i as f32));
                }
                gap_start = None;
            }
            _ => {}
        }
    }
    // Handle a gap that runs to the page edge.
    if let Some(s) = gap_start {
        let width = (buckets - s) as f32;
        if width >= MIN_GAP_PTS {
            gutters.push((s as f32, buckets as f32));
        }
    }

    if gutters.is_empty() {
        // Single-column document.
        return vec![ColumnBand {
            x0: 0.0,
            x1: page_width,
        }];
    }

    // Build column bands from the inverse of the gutter intervals.
    let mut bands: Vec<ColumnBand> = Vec::new();
    let mut cursor = 0.0_f32;

    for (g0, g1) in &gutters {
        if *g0 > cursor {
            bands.push(ColumnBand {
                x0: cursor,
                x1: *g0,
            });
        }
        cursor = *g1;
    }
    if cursor < page_width {
        bands.push(ColumnBand {
            x0: cursor,
            x1: page_width,
        });
    }

    if bands.is_empty() {
        bands.push(ColumnBand {
            x0: 0.0,
            x1: page_width,
        });
    }

    // Sanity check: a column band must contain at least 3 % of all characters.
    // This filters phantom columns created by a handful of marginal chars
    // (e.g. rotated watermarks that slipped through, page-number ornaments).
    let min_chars = (chars.len() as f32 * 0.03) as usize;
    if min_chars > 0 {
        bands.retain(|band| {
            let count = chars
                .iter()
                .filter(|c| {
                    let cx = (c.bbox.x0 + c.bbox.x1) * 0.5;
                    cx >= band.x0 && cx < band.x1
                })
                .count();
            count >= min_chars
        });
    }

    if bands.is_empty() {
        bands.push(ColumnBand {
            x0: 0.0,
            x1: page_width,
        });
    }

    bands
}
