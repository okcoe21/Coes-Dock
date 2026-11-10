use tiny_skia::Rect;
use super::card::Card;

pub const DRAWER_PADDING: f32 = 10.0;
pub const CARD_GAP: f32 = 8.0;

pub struct Layout;

impl Layout {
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
