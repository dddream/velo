//! Justified photo rows. Unseen blocks share a single estimated layout.
//! Learning a thumbnail's size reflows only its block, never the whole folder.
use eframe::egui::{pos2, vec2, Rect};
use std::ops::Range;

const INSET: f32 = 3.0;
const CAPTION: f32 = 34.0;
const GAP: f32 = 8.0;
const PAD: f32 = 8.0;
const TARGET: f32 = 186.0;
const BLOCK: usize = 48;

/// Contain the entire oriented texture, including extreme panoramas.
pub(super) fn fit_image(frame: Rect, width: usize, height: usize) -> Rect {
    let size = vec2(width.max(1) as f32, height.max(1) as f32);
    let scale = (frame.width() / size.x).min(frame.height() / size.y);
    Rect::from_center_size(frame.center(), size * scale)
}

#[derive(Clone, Default, Debug)]
struct Block {
    ratios: Vec<f32>,
    cards: Vec<Rect>,
    height: f32,
    dirty: bool,
}

impl Block {
    fn new(count: usize, width: f32) -> Self {
        let mut block = Self {
            ratios: vec![1.2; count],
            ..Default::default()
        };
        block.reflow(width);
        block
    }

    fn reflow(&mut self, width: f32) {
        self.cards.clear();
        self.height = 0.0;
        self.dirty = false;
        let mut start = 0;
        while start < self.ratios.len() {
            // Group neighbours until adding one more would move the common
            // image height farther from the target. Keep file order intact.
            let mut end = start + 1;
            let mut sum = self.ratios[start];
            let mut height = (width - 2.0 * INSET) / sum;
            while end < self.ratios.len() && height > TARGET {
                let total = sum + self.ratios[end];
                let fixed = (end - start) as f32 * (GAP + 2.0 * INSET) + 2.0 * INSET;
                let candidate = (width - fixed) / total;
                if candidate < 105.0 || (candidate - TARGET).abs() > height - TARGET {
                    break;
                }
                sum = total;
                height = candidate;
                end += 1;
            }
            // Never stretch the last few files to fill an entire wide window.
            height = height.min(if end == self.ratios.len() {
                TARGET
            } else {
                TARGET * 1.35
            });
            let card_h = height + INSET + CAPTION;
            let mut x = PAD;
            for &ratio in &self.ratios[start..end] {
                let card_w = height * ratio + 2.0 * INSET;
                self.cards.push(Rect::from_min_size(
                    pos2(x, self.height + GAP * 0.5),
                    vec2(card_w, card_h),
                ));
                x += card_w + GAP;
            }
            self.height += card_h + GAP;
            start = end;
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct PhotoLayout {
    revision: u64,
    count: usize,
    width: f32,
    estimate: Block,
    blocks: Vec<Option<Box<Block>>>,
    // Content-space top of each block, followed by the end of the last.
    offsets: Vec<f32>,
    dirty: Vec<usize>,
}

impl PhotoLayout {
    pub(super) fn active(&self) -> bool {
        self.count != 0
    }

    pub(super) fn height(&self) -> f32 {
        self.offsets.last().copied().unwrap_or_default()
    }

    fn block(&self, index: usize) -> &Block {
        self.blocks[index].as_deref().unwrap_or(&self.estimate)
    }

    /// Returns a corrected scroll offset to keep the first visible file in place.
    pub(super) fn prepare(
        &mut self,
        revision: u64,
        count: usize,
        pane_width: f32,
        scroll: f32,
        freeze: bool,
    ) -> Option<f32> {
        let width = (pane_width - 2.0 * PAD - 12.0).max(64.0);
        let reset = self.count != count || self.revision != revision;
        let resized = (self.width - width).abs() > 0.5;
        if !reset && (freeze || (!resized && self.dirty.is_empty())) {
            return None;
        }
        let anchor = if !reset && scroll > 0.0 {
            self.visible(scroll, scroll + GAP + 1.0)
                .next()
                .map(|item| (item, self.card(item).top() - scroll))
        } else {
            None
        };
        if reset {
            self.count = count;
            self.revision = revision;
            self.blocks.clear();
            self.blocks.resize_with(count.div_ceil(BLOCK), || None);
            self.offsets.resize(self.blocks.len() + 1, 0.0);
            if !count.is_multiple_of(BLOCK) {
                self.blocks[count / BLOCK] = Some(Box::new(Block::new(count % BLOCK, width)));
            }
        }
        if reset || resized {
            self.width = width;
            self.estimate = Block::new(BLOCK, width);
            for block in self.blocks.iter_mut().flatten() {
                block.reflow(width);
            }
        } else {
            for &idx in &self.dirty {
                if let Some(block) = &mut self.blocks[idx] {
                    block.reflow(self.width);
                }
            }
        }
        self.dirty.clear();
        for i in 0..self.blocks.len() {
            self.offsets[i + 1] = self.offsets[i] + self.block(i).height;
        }
        anchor.map(|(item, offset)| (self.card(item).top() - offset).max(0.0))
    }

    /// Record oriented thumbnail dimensions. Geometry stays immutable throughout
    /// the current pointer interaction, including marquee selection and drag/drop.
    pub(super) fn observe(&mut self, item: usize, width: usize, height: usize) -> bool {
        if width == 0 || height == 0 || item >= self.count {
            return false;
        }
        // Only bound the tile. Image fitting always uses the true ratio.
        let ratio = (width as f32 / height as f32).clamp(0.52, 3.6);
        let idx = item / BLOCK;
        if self.block(idx).ratios[item % BLOCK] == ratio {
            return false;
        }
        let block = self.blocks[idx].get_or_insert_with(|| Box::new(self.estimate.clone()));
        block.ratios[item % BLOCK] = ratio;
        if !block.dirty {
            block.dirty = true;
            self.dirty.push(idx);
        }
        true
    }

    pub(super) fn card(&self, item: usize) -> Rect {
        let idx = item / BLOCK;
        self.block(idx).cards[item % BLOCK].translate(vec2(0.0, self.offsets[idx]))
    }

    pub(super) fn preview(card: Rect) -> Rect {
        Rect::from_min_max(
            card.min + vec2(INSET, INSET),
            card.max - vec2(INSET, CAPTION),
        )
    }

    pub(super) fn visible(&self, top: f32, bottom: f32) -> Range<usize> {
        if self.count == 0 || top >= self.height() || bottom < 0.0 {
            return 0..0;
        }
        let block_at = |y| {
            self.offsets
                .partition_point(|&offset| offset <= y)
                .saturating_sub(1)
                .min(self.blocks.len() - 1)
        };
        let first = block_at(top);
        let last = block_at(bottom);
        let start = first * BLOCK
            + self
                .block(first)
                .cards
                .partition_point(|r| r.bottom() < top - self.offsets[first]);
        let end = last * BLOCK
            + self
                .block(last)
                .cards
                .partition_point(|r| r.top() <= bottom - self.offsets[last]);
        start..end
    }

    /// Move to the closest horizontal centre in the adjacent visual row.
    pub(super) fn vertical_neighbor(&self, item: usize, direction: isize) -> Option<usize> {
        if item >= self.count || direction == 0 {
            return None;
        }
        let current = self.card(item);
        let y = if direction > 0 {
            current.bottom() + GAP + 1.0
        } else {
            current.top() - GAP - 1.0
        };
        self.visible(y, y).min_by(|&a, &b| {
            let distance = |i| (self.card(i).center().x - current.center().x).abs();
            distance(a).total_cmp(&distance(b))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portraits_and_landscapes_share_a_height_without_cropping() {
        let mut layout = PhotoLayout::default();
        layout.prepare(1, 4, 760.0, 0.0, false);
        for (i, (w, h)) in [(2, 3), (3, 2), (4, 3), (100, 1)].into_iter().enumerate() {
            assert!(layout.observe(i, w, h));
        }
        layout.prepare(1, 4, 760.0, 0.0, false);
        let portrait = PhotoLayout::preview(layout.card(0));
        let landscape = PhotoLayout::preview(layout.card(1));
        assert_eq!(portrait.top(), landscape.top());
        assert_eq!(portrait.height(), landscape.height());
        assert!((portrait.aspect_ratio() - 2.0 / 3.0).abs() < 0.001);
        assert!((landscape.aspect_ratio() - 1.5).abs() < 0.001);
        let panorama = PhotoLayout::preview(layout.card(3));
        let image = fit_image(panorama, 100, 1);
        assert!((image.aspect_ratio() - 100.0).abs() < 0.01);
        assert!(panorama.expand(0.01).contains_rect(image));
        assert!(layout.card(2).right() <= 760.0 - PAD);
    }

    #[test]
    fn scrolling_a_large_folder_only_materializes_the_visited_block() {
        let mut layout = PhotoLayout::default();
        let count = BLOCK * 10_000;
        layout.prepare(1, count, 900.0, 0.0, false);
        assert!(layout.blocks.iter().all(Option::is_none));
        let half = layout.card(count / 2).top();
        let visible = layout.visible(half, half + 720.0);
        assert!(visible.contains(&(count / 2)));
        assert!(visible.len() < BLOCK);
        assert!(layout.observe(count / 2, 5, 3));
        assert_eq!(layout.blocks.iter().flatten().count(), 1);
        assert_eq!(
            layout.visible(layout.height(), layout.height() + 1.0).len(),
            0
        );
    }

    #[test]
    fn reflow_waits_for_drag_and_preserves_the_first_visible_item() {
        let mut layout = PhotoLayout::default();
        layout.prepare(2, 60, 840.0, 0.0, false);
        let before = layout.card(0);
        let top = layout.card(BLOCK).top() + 20.0;
        for item in 0..BLOCK {
            layout.observe(item, 2, 1);
        }
        layout.prepare(2, 60, 840.0, top, true);
        assert_eq!(layout.card(0), before);
        let adjusted = layout.prepare(2, 60, 840.0, top, false).unwrap();
        assert_ne!(layout.card(0), before);
        assert!((layout.card(BLOCK).top() + 20.0 - adjusted).abs() < 0.01);
        layout.prepare(3, 60, 840.0, adjusted, false);
        assert_eq!(layout.card(0), before);
    }

    #[test]
    fn mixed_ratios_stay_in_order_and_inside_narrow_and_wide_panes() {
        let mut layout = PhotoLayout::default();
        let count = 123;
        layout.prepare(4, count, 480.0, 0.0, false);
        for i in (0..count).step_by(2) {
            layout.observe(i, i % 9 + 1, i % 7 + 1);
        }
        for width in [255.0, 730.0, 1580.0] {
            layout.prepare(4, count, width, 0.0, false);
            assert_eq!(layout.visible(0.0, layout.height()), 0..count);
            assert_eq!(layout.vertical_neighbor(0, -1), None);
            assert_eq!(layout.vertical_neighbor(count - 1, 1), None);
            for i in 0..count {
                let card = layout.card(i);
                assert!(card.left() >= PAD && card.right() < width);
                assert!(layout
                    .visible(card.center().y, card.center().y)
                    .contains(&i));
                if i > 0 {
                    let prev = layout.card(i - 1);
                    assert!(prev.bottom() < card.top() || prev.right() < card.left());
                }
            }
            assert!(layout.vertical_neighbor(BLOCK - 1, 1).unwrap() >= BLOCK);
        }
    }
}
