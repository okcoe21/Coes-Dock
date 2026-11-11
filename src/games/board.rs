use tiny_skia::{FillRule, Paint, PixmapMut, Rect, Stroke, Transform};
use crate::widgets::draw::build_rounded_rect;

pub const BOARD_SIZE: f32 = 246.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn opposite(&self) -> Self {
        match self {
            Direction::Up => Direction::Down,
            Direction::Down => Direction::Up,
            Direction::Left => Direction::Right,
            Direction::Right => Direction::Left,
        }
    }
}

pub struct Rng64 {
    state: u64,
}

impl Rng64 {
    pub fn new_seeded(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x853c49e6748fea9b } else { seed },
        }
    }

    pub fn from_entropy() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1234567);
        let pid = std::process::id() as u64;
        Self::new_seeded(nanos ^ (pid << 32))
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    pub fn next_bounded(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % (bound as u64)) as usize
    }

    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        let len = slice.len();
        if len <= 1 {
            return;
        }
        for i in (1..len).rev() {
            let j = self.next_bounded(i + 1);
            slice.swap(i, j);
        }
    }
}

pub fn compute_board_rect(card_left_x: f32, card_top: f32) -> Rect {
    Rect::from_xywh(card_left_x, card_top + 38.0, BOARD_SIZE, BOARD_SIZE).unwrap()
}

pub fn compute_back_button_rect(card_left_x: f32, card_top: f32) -> Rect {
    Rect::from_xywh(card_left_x, card_top + 6.0, 64.0, 24.0).unwrap()
}

pub fn compute_restart_button_rect(card_left_x: f32, card_top: f32) -> Rect {
    let footer_y = card_top + 38.0 + BOARD_SIZE + 8.0;
    Rect::from_xywh(card_left_x, footer_y, 74.0, 24.0).unwrap()
}

pub fn compute_retry_button_rect(board_rect: &Rect) -> Rect {
    let b_y = board_rect.top() + BOARD_SIZE / 2.0 + 8.0;
    Rect::from_xywh(board_rect.left() + (BOARD_SIZE - 96.0) / 2.0, b_y, 96.0, 26.0).unwrap()
}

pub fn draw_board_frame(
    pixmap: &mut PixmapMut,
    board_rect: &Rect,
    c_alpha: f32,
) {
    if let Some(bp) = build_rounded_rect(
        board_rect.left(),
        board_rect.top(),
        board_rect.width(),
        board_rect.height(),
        6.0,
    ) {
        let mut p = Paint::default();
        p.anti_alias = true;
        p.set_color_rgba8(20, 24, 34, (240.0 * c_alpha) as u8);
        pixmap.fill_path(&bp, &p, FillRule::Winding, Transform::identity(), None);

        let mut stroke = Stroke::default();
        stroke.width = 1.0;
        let mut sp = Paint::default();
        sp.anti_alias = true;
        sp.set_color_rgba8(255, 255, 255, (25.0 * c_alpha) as u8);
        pixmap.stroke_path(&bp, &sp, &stroke, Transform::identity(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_direction_opposites() {
        assert_eq!(Direction::Up.opposite(), Direction::Down);
        assert_eq!(Direction::Down.opposite(), Direction::Up);
        assert_eq!(Direction::Left.opposite(), Direction::Right);
        assert_eq!(Direction::Right.opposite(), Direction::Left);
    }

    #[test]
    fn test_rng64_determinism_and_shuffle() {
        let mut rng1 = Rng64::new_seeded(42);
        let mut rng2 = Rng64::new_seeded(42);
        assert_eq!(rng1.next_u64(), rng2.next_u64());
        assert_eq!(rng1.next_bounded(100), rng2.next_bounded(100));

        let mut items = [1, 2, 3, 4, 5, 6, 7, 8];
        rng1.shuffle(&mut items);
        // All elements preserved
        let mut sorted = items;
        sorted.sort();
        assert_eq!(sorted, [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn test_shared_board_rect_helpers() {
        let b = compute_board_rect(50.0, 100.0);
        assert_eq!(b.left(), 50.0);
        assert_eq!(b.top(), 138.0);
        assert_eq!(b.width(), 246.0);
        assert_eq!(b.height(), 246.0);

        let back = compute_back_button_rect(50.0, 100.0);
        assert_eq!(back.left(), 50.0);
        assert_eq!(back.top(), 106.0);
        assert_eq!(back.width(), 64.0);
        assert_eq!(back.height(), 24.0);

        let retry = compute_retry_button_rect(&b);
        assert_eq!(retry.width(), 96.0);
        assert_eq!(retry.height(), 26.0);
        assert!(retry.left() > b.left());
        assert!(retry.right() < b.right());
    }
}
