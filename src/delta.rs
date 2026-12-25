// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Lossless patches in the coordinate space of the displayed grayscale image.

/// Both images must have the same dimensions and transformation.
/// Return the smallest changed rectangle (x, y, width, height), or None for a match.
pub fn changed_bounds(
    previous: &[u8],
    current: &[u8],
    width: u32,
    height: u32,
) -> Option<(u32, u32, u32, u32)> {
    let stride = width as usize;
    debug_assert_eq!(previous.len(), current.len());
    debug_assert_eq!(current.len(), stride * height as usize);
    if stride == 0 || current.is_empty() {
        return None;
    }

    let rows = previous
        .chunks_exact(stride)
        .zip(current.chunks_exact(stride));
    let top = rows.clone().position(|(a, b)| a != b)?;
    let bottom = rows.clone().rposition(|(a, b)| a != b).unwrap();
    let (mut left, mut right) = (stride, 0);
    for (a, b) in rows.skip(top).take(bottom - top + 1) {
        // Whole-slice equality skips unchanged margins. Only scan individual
        // pixels where this row expands the rectangle.
        if a[..left] != b[..left] {
            left = a.iter().zip(b).position(|(x, y)| x != y).unwrap();
        }
        if a[right..] != b[right..] {
            right = a.iter().zip(b).rposition(|(x, y)| x != y).unwrap() + 1;
        }
        if left == 0 && right == stride {
            break;
        }
    }
    Some((
        left as u32,
        top as u32,
        (right - left) as u32,
        (bottom - top + 1) as u32,
    ))
}

/// Pack a rectangle from changed_bounds into contiguous PNG scanlines.
pub fn extract(pixels: &[u8], width: u32, rect: (u32, u32, u32, u32)) -> Vec<u8> {
    let (x, y, w, h) = rect;
    let mut patch = Vec::with_capacity((w * h) as usize);
    for row in y..y + h {
        let start = (row * width + x) as usize;
        patch.extend_from_slice(&pixels[start..start + w as usize]);
    }
    patch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_and_single_pixel_images() {
        assert_eq!(changed_bounds(&[], &[], 0, 0), None);
        assert_eq!(changed_bounds(&[], &[], 0, 1), None);
        assert_eq!(changed_bounds(&[7; 9], &[7; 9], 3, 3), None);
        assert_eq!(changed_bounds(&[1], &[0], 1, 1), Some((0, 0, 1, 1)));
    }

    #[test]
    fn every_change_pattern_reconstructs_with_minimal_bounds() {
        // Includes isolated corners, disjoint edits, gaps and full-frame changes.
        let previous = [255; 12];
        for mask in 1..(1 << 12) {
            let mut current = previous;
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (4, 3, 0, 0);
            for (i, pixel) in current.iter_mut().enumerate() {
                if mask & (1 << i) != 0 {
                    *pixel = i as u8;
                    let (x, y) = (i as u32 % 4, i as u32 / 4);
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
            let rect = changed_bounds(&previous, &current, 4, 3).unwrap();
            assert_eq!(rect, (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1));
            let mut restored = previous;
            let patch = extract(&current, 4, rect);
            let (x, y, w, h) = rect;
            assert_eq!(patch.len(), (w * h) as usize);
            for (i, row) in patch.chunks_exact(w as usize).enumerate() {
                let start = (y as usize + i) * 4 + x as usize;
                restored[start..start + row.len()].copy_from_slice(row);
            }
            assert_eq!(restored, current);
        }
    }
}
