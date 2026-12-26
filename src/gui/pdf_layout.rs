//! Where each PDF page goes in the page view: one page per row, or two side by side (two-page view).
//!
//! Only numbers, no drawing, so the pairing rules can be tested without a window.
//! Lengths are in screen points; vertical positions are from the top of the whole content.

/// Gap above, below and beside pages.
pub(super) const PAGE_GAP: f32 = 12.0;
/// A page this many times wider than the middle page of the document is a spread scanned as one page, so it gets its own row.
const WIDE_PAGE: f32 = 1.5;

/// How pages are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Arrangement {
    /// Two pages side by side
    pub two_pages: bool,
    /// The earlier page on the right (books in vertical Japanese, manga)
    pub right_to_left: bool,
    /// The first page alone, as the cover of a book, so later pages pair up as in the printed book
    pub cover_alone: bool,
}

/// Pages that share a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Group {
    first: usize,
    count: usize,
    /// In the middle, not one half of an open book
    centered: bool,
}

/// Which pages go side by side in a document, and the room (in PDF points) that any row fits in.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pairing {
    how: Arrangement,
    groups: Vec<Group>,
    /// Width and height of the largest row. The fold stays in the middle, so a row takes twice its wider half
    pub extent: [f32; 2],
    /// Width of the widest page
    pub page_width: f32,
}

impl Pairing {
    pub fn new(sizes: &[[f32; 2]], how: Arrangement) -> Self {
        let mut widths: Vec<f32> = sizes.iter().map(|s| s[0]).collect();
        widths.sort_by(f32::total_cmp);
        let limit = widths.get(widths.len() / 2).map_or(0.0, |w| w * WIDE_PAGE);
        let wide = |i: usize| sizes[i][0] > limit;
        let alone = |i: usize| (i == 0 && how.cover_alone) || wide(i);
        let mut groups = Vec::with_capacity(sizes.len());
        let mut extent = [1.0f32, 1.0f32];
        let mut first = 0;
        while first < sizes.len() {
            let two =
                how.two_pages && first + 1 < sizes.len() && !alone(first) && !alone(first + 1);
            let count = if two { 2 } else { 1 };
            let centered = !two && (!how.two_pages || sizes.len() == 1 || wide(first));
            for s in &sizes[first..first + count] {
                let w = if centered { s[0] } else { s[0] * 2.0 };
                extent = [extent[0].max(w), extent[1].max(s[1])];
            }
            groups.push(Group {
                first,
                count,
                centered,
            });
            first += count;
        }
        Pairing {
            how,
            groups,
            extent,
            page_width: widths.last().copied().unwrap_or(1.0).max(1.0),
        }
    }

    pub fn how(&self) -> Arrangement {
        self.how
    }

    /// Place every page at `scale` (screen points per PDF point), centered in `avail` or wider.
    pub fn place(&self, sizes: &[[f32; 2]], scale: f32, avail: f32) -> PageLayout {
        let width = (self.extent[0] * scale + 2.0 * PAGE_GAP).max(avail);
        let fold = width / 2.0;
        let mut rows = Vec::with_capacity(self.groups.len());
        let mut pages = Vec::with_capacity(sizes.len());
        let mut top = PAGE_GAP;
        for g in &self.groups {
            let members = &sizes[g.first..g.first + g.count];
            let height = members.iter().map(|s| s[1]).fold(0.0, f32::max) * scale;
            for (n, s) in members.iter().enumerate() {
                let (w, h) = (s[0] * scale, s[1] * scale);
                // The cover is the right half of a book read from left to right; any other single page is the earlier half
                let later = n == 1 || (g.count == 1 && g.first == 0 && self.how.cover_alone);
                let x = if g.centered {
                    fold - w / 2.0
                } else if later != self.how.right_to_left {
                    fold
                } else {
                    fold - w
                };
                pages.push([x, top + (height - h) / 2.0, w, h]);
            }
            rows.push(Row {
                first: g.first,
                count: g.count,
                top,
                height,
            });
            top += height + PAGE_GAP;
        }
        PageLayout {
            rows,
            pages,
            width,
            height: top,
            avail,
            right_to_left: self.how.two_pages && self.how.right_to_left,
        }
    }
}

/// Pages shown side by side: `first`, and the next one if `count` is 2.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Row {
    pub first: usize,
    pub count: usize,
    pub top: f32,
    pub height: f32,
}

/// Positions of all pages at one size.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PageLayout {
    pub rows: Vec<Row>,
    /// Left, top, width and height of each page
    pub pages: Vec<[f32; 4]>,
    pub width: f32,
    pub height: f32,
    /// Visible width it was laid out for
    avail: f32,
    right_to_left: bool,
}

impl PageLayout {
    /// Row at vertical position `y`. The gap above a row belongs to it.
    pub fn row_at(&self, y: f32) -> usize {
        self.rows
            .partition_point(|r| r.top <= y + PAGE_GAP + 0.5)
            .saturating_sub(1)
    }

    /// Row that holds `page` (the last row for pages past the end).
    pub fn row_of(&self, page: usize) -> usize {
        self.rows
            .partition_point(|r| r.first <= page)
            .saturating_sub(1)
    }

    /// First page of the row at `y`, and how far down that row `y` is (0-1), to remember the position.
    pub fn position(&self, y: f32) -> (usize, f32) {
        let Some(r) = self.rows.get(self.row_at(y)) else {
            return (0, 0.0);
        };
        let frac = (y - r.top) / (r.height + PAGE_GAP);
        (r.first, frac.clamp(0.0, 1.0))
    }

    /// Vertical position of what `position` returned, also with other pairs or another size.
    pub fn offset(&self, page: usize, frac: f32) -> f32 {
        let Some(r) = self.rows.get(self.row_of(page)) else {
            return 0.0;
        };
        if frac > 0.0 {
            r.top + frac * (r.height + PAGE_GAP)
        } else {
            r.top - PAGE_GAP
        }
    }

    /// Horizontal position to start from when this layout replaces `old`, so that the page read first is seen.
    /// None to stay where the view is.
    pub fn start_x(&self, old: Option<&PageLayout>) -> Option<f32> {
        let overflow = self.width - self.avail;
        let stay = old.is_some_and(|o| o.width > o.avail && o.right_to_left == self.right_to_left);
        (overflow > 0.0 && !stay).then_some(if self.right_to_left { overflow } else { 0.0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: [f32; 2] = [600.0, 800.0];
    const SINGLE: Arrangement = Arrangement {
        two_pages: false,
        right_to_left: false,
        cover_alone: true,
    };
    const BOOK: Arrangement = Arrangement {
        two_pages: true,
        ..SINGLE
    };

    fn rows(sizes: &[[f32; 2]], how: Arrangement) -> Vec<(usize, usize)> {
        let p = Pairing::new(sizes, how);
        p.groups.iter().map(|g| (g.first, g.count)).collect()
    }

    fn lefts(sizes: &[[f32; 2]], how: Arrangement) -> Vec<f32> {
        let l = Pairing::new(sizes, how).place(sizes, 1.0, 0.0);
        l.pages.iter().map(|p| p[0] - PAGE_GAP).collect()
    }

    #[test]
    fn pages_pair_up_with_or_without_the_cover() {
        let sizes = [A4; 5];
        assert_eq!(rows(&sizes, SINGLE).len(), 5);
        assert_eq!(rows(&sizes, BOOK), [(0, 1), (1, 2), (3, 2)]);
        let no_cover = Arrangement {
            cover_alone: false,
            ..BOOK
        };
        assert_eq!(rows(&sizes, no_cover), [(0, 2), (2, 2), (4, 1)]);
        assert!(rows(&[], BOOK).is_empty());
    }

    #[test]
    fn swapping_puts_the_earlier_page_on_the_right() {
        let sizes = [A4; 4];
        // Cover on the right half, then 2 | 3, and the last page alone where the earlier page goes
        assert_eq!(lefts(&sizes, BOOK), [600.0, 0.0, 600.0, 0.0]);
        let rtl = Arrangement {
            right_to_left: true,
            ..BOOK
        };
        assert_eq!(lefts(&sizes, rtl), [0.0, 600.0, 0.0, 600.0]);
        // One page per row does not depend on the direction
        let single = Arrangement {
            right_to_left: true,
            ..SINGLE
        };
        assert_eq!(lefts(&sizes, single), [0.0; 4]);
    }

    #[test]
    fn a_spread_scanned_as_one_page_gets_its_own_row() {
        let sizes = [A4, A4, A4, [1200.0, 800.0], A4, A4];
        assert_eq!(rows(&sizes, BOOK), [(0, 1), (1, 2), (3, 1), (4, 2)]);
        let p = Pairing::new(&sizes, BOOK);
        // It takes the same width as two pages
        assert_eq!(p.extent, [1200.0, 800.0]);
        assert_eq!(p.page_width, 1200.0);
        assert_eq!(lefts(&sizes, BOOK)[3], 0.0);
        // Slides are all wide, so they pair up
        assert_eq!(rows(&[[960.0, 540.0]; 3], BOOK), [(0, 1), (1, 2)]);
    }

    #[test]
    fn a_document_of_one_page_stays_in_the_middle() {
        let p = Pairing::new(&[A4], BOOK);
        assert_eq!(p.extent, A4);
        assert_eq!(p.place(&[A4], 1.0, 1000.0).pages[0][0], 200.0);
    }

    #[test]
    fn positions_survive_a_change_of_pairs_and_size() {
        let sizes = [A4; 9];
        let one = Pairing::new(&sizes, SINGLE).place(&sizes, 1.0, 0.0);
        let two = Pairing::new(&sizes, BOOK).place(&sizes, 0.5, 0.0);
        // Halfway down page 6 (index 5), which shares a row with page 7
        let (page, frac) = one.position(one.rows[5].top + 406.0);
        assert_eq!((page, frac), (5, 0.5));
        let (page, frac) = two.position(two.offset(page, frac));
        assert_eq!(page, 5);
        assert!((frac - 0.5).abs() < 0.001);
        assert_eq!(two.position(two.offset(6, 0.0)), (5, 0.0));
        // The gap above a row already counts as that row
        assert_eq!(two.row_at(two.rows[3].top - PAGE_GAP), 3);
        assert_eq!(two.row_at(two.rows[3].top - PAGE_GAP - 2.0), 2);
        assert_eq!(one.position(f32::MAX), (8, 1.0));
        assert_eq!(one.row_of(99), 8);
    }

    #[test]
    fn a_zoomed_book_starts_at_the_page_read_first() {
        let sizes = [A4; 4];
        let rtl = Arrangement {
            right_to_left: true,
            ..BOOK
        };
        let at = |how, scale| Pairing::new(&sizes, how).place(&sizes, scale, 1300.0);
        let (fit, zoomed) = (at(rtl, 1.0), at(rtl, 2.0));
        assert_eq!(fit.start_x(None), None);
        assert_eq!(zoomed.start_x(Some(&fit)), Some(2400.0 + 24.0 - 1300.0));
        // Zooming further stays where the reader is; swapping goes to the other side
        assert_eq!(at(rtl, 3.0).start_x(Some(&zoomed)), None);
        assert_eq!(at(BOOK, 2.0).start_x(Some(&zoomed)), Some(0.0));
    }
}
