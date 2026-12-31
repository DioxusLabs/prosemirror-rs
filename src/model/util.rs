use std::ops::{Bound, RangeBounds};

pub fn from<R: RangeBounds<usize>>(range: &R) -> usize {
    match range.start_bound() {
        Bound::Unbounded => 0,
        Bound::Included(x) => *x,
        Bound::Excluded(x) => x + 1,
    }
}

pub fn to<R: RangeBounds<usize>>(range: &R, max: usize) -> usize {
    let raw = match range.end_bound() {
        Bound::Unbounded => max,
        Bound::Included(x) => x + 1,
        Bound::Excluded(x) => *x,
    };
    raw.min(max)
}

/// The byte offset of the given UTF-16 offset, and whether it lies on a character boundary.
/// Offsets inside a character are rounded down, and offsets past the end are clamped.
fn utf16_to_byte_offset(text: &str, utf16_offset: usize) -> (usize, bool) {
    let mut pos = 0;
    for (byte_offset, c) in text.char_indices() {
        if pos == utf16_offset {
            return (byte_offset, true);
        }
        pos += c.len_utf16();
        if pos > utf16_offset {
            return (byte_offset, false);
        }
    }
    (text.len(), pos == utf16_offset)
}

/// Whether the UTF-16 offset lies between two characters of `text`, or at either end of it.
pub fn is_utf16_boundary(text: &str, utf16_offset: usize) -> bool {
    utf16_to_byte_offset(text, utf16_offset).1
}

/// The part of `text` between two UTF-16 offsets. Offsets inside a character are rounded down.
pub fn slice_utf16(text: &str, from: usize, to: usize) -> &str {
    let start = utf16_to_byte_offset(text, from).0;
    let end = utf16_to_byte_offset(text, to).0;
    &text[start..end.max(start)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slicing_inside_a_character_keeps_all_text() {
        let text = "a😀b";
        assert_eq!(slice_utf16(text, 0, 2), "a");
        assert_eq!(slice_utf16(text, 2, 4), "😀b");
        assert_eq!(slice_utf16(text, 1, 3), "😀");
        assert_eq!(slice_utf16(text, 3, 9), "b");
        let boundaries: Vec<_> = (0..=5).filter(|&i| is_utf16_boundary(text, i)).collect();
        assert_eq!(boundaries, [0, 1, 3, 4]);
    }
}
