use tiny_skia::Rect;
use super::card::Card;

pub const DRAWER_PADDING: f32 = 10.0;
pub const CARD_GAP: f32 = 8.0;
pub const TAB_STRIP_HEIGHT: f32 = 38.0;

// Controls page: 10 (top padding) + 66 (clock) + 8 + 62 (quick actions) + 8 + 120 (media) + 8 + 78 (volume) = 360 content.
// Total height = 360 (content + top pad) + 8 (gap) + 38 (tab strip) + 10 (bottom pad) = 416.0.
pub const CONTROLS_CONTENT_HEIGHT: f32 = 360.0;
pub const MIN_DRAWER_HEIGHT: f32 = CONTROLS_CONTENT_HEIGHT + CARD_GAP + TAB_STRIP_HEIGHT + DRAWER_PADDING;

pub struct Layout;

impl Layout {
    pub fn compute_page_content_height(cards: &[Box<dyn Card>]) -> f32 {
        let visible_cards: Vec<&Box<dyn Card>> = cards
            .iter()
            .filter(|c| c.is_visible() && c.height() > 0.0)
            .collect();
        if visible_cards.is_empty() {
            return 0.0;
        }
        let total_card_h: f32 = visible_cards.iter().map(|c| c.height()).sum();
        let total_gaps = (visible_cards.len().saturating_sub(1)) as f32 * CARD_GAP;
        total_card_h + total_gaps
    }

    pub fn compute_viewport_rect(drawer_bounds: &Rect) -> Rect {
        let x = drawer_bounds.left() + DRAWER_PADDING;
        let w = drawer_bounds.width() - (2.0 * DRAWER_PADDING);
        let y = drawer_bounds.top() + DRAWER_PADDING;
        let h = (drawer_bounds.height() - (DRAWER_PADDING * 2.0 + CARD_GAP + TAB_STRIP_HEIGHT)).max(10.0);
        Rect::from_xywh(x, y, w, h).expect("Valid viewport rectangle")
    }

    pub fn compute_tab_strip_rect(drawer_bounds: &Rect) -> Rect {
        let x = drawer_bounds.left() + DRAWER_PADDING;
        let w = drawer_bounds.width() - (2.0 * DRAWER_PADDING);
        let y = drawer_bounds.bottom() - DRAWER_PADDING - TAB_STRIP_HEIGHT;
        Rect::from_xywh(x, y, w, TAB_STRIP_HEIGHT).expect("Valid tab strip rectangle")
    }

    pub fn compute_card_rects(
        viewport_rect: &Rect,
        cards: &[Box<dyn Card>],
        scroll_offset: f32,
    ) -> Vec<Rect> {
        let card_x = viewport_rect.left();
        let card_w = viewport_rect.width();
        let mut current_y = viewport_rect.top() - scroll_offset;

        let mut rects = Vec::with_capacity(cards.len());
        for card in cards {
            let h = card.height();
            if card.is_visible() && h > 0.0 {
                let rect = Rect::from_xywh(card_x, current_y, card_w, h)
                    .expect("Valid card layout rectangle");
                rects.push(rect);
                current_y += h + CARD_GAP;
            } else {
                rects.push(Rect::from_xywh(card_x, current_y, card_w, 0.0).unwrap());
            }
        }
        rects
    }

    pub fn compute_ideal_drawer_height(cards: &[Box<dyn Card>], screen_height: f32) -> f32 {
        let content_h = Self::compute_page_content_height(cards);
        let needed = DRAWER_PADDING + content_h + CARD_GAP + TAB_STRIP_HEIGHT + DRAWER_PADDING;
        let max_allowed = (screen_height - 40.0).max(MIN_DRAWER_HEIGHT);
        needed.max(MIN_DRAWER_HEIGHT).min(max_allowed)
    }

    #[allow(dead_code)]
    pub fn clamp_scroll(scroll: f32, content_h: f32, viewport_h: f32) -> f32 {
        let max_scroll = (content_h - viewport_h).max(0.0);
        scroll.clamp(0.0, max_scroll)
    }

    // Backwards-compatible layout helper for non-scrolled layout tests
    #[allow(dead_code)]
    pub fn compute(drawer_bounds: &Rect, cards: &[Box<dyn Card>]) -> Vec<Rect> {
        let card_x = drawer_bounds.left() + DRAWER_PADDING;
        let card_w = drawer_bounds.width() - (2.0 * DRAWER_PADDING);
        let mut current_y = drawer_bounds.top() + DRAWER_PADDING;

        let mut rects = Vec::with_capacity(cards.len());
        for card in cards {
            let h = card.height();
            let rect = Rect::from_xywh(card_x, current_y, card_w, h)
                .expect("Valid card layout rectangle");
            rects.push(rect);
            current_y += h + CARD_GAP;
        }
        rects
    }
}
