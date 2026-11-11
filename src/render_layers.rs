use tiny_skia::{Color, Pixmap, PixmapMut, PixmapPaint, Rect, Transform};

#[derive(Default)]
pub struct RetainedLayers {
    pub enabled: bool,
    // Method B: Combined static cache (dock + outer drawer container + tab strip)
    pub static_cache: Option<Pixmap>,
    pub static_cache_valid: bool,

    // Method A: Separate dock and drawer caches for compositing evaluation
    pub dock_cache: Option<Pixmap>,
    pub dock_cache_valid: bool,
    pub dock_rect: Option<Rect>,

    pub drawer_chrome_cache: Option<Pixmap>,
    pub drawer_chrome_cache_valid: bool,
    pub drawer_rect: Option<Rect>,

    pub last_width: u32,
    pub last_height: u32,
    pub was_settled: bool,
}

impl RetainedLayers {
    pub fn new() -> Self {
        Self {
            enabled: true,
            static_cache: None,
            static_cache_valid: false,
            dock_cache: None,
            dock_cache_valid: false,
            dock_rect: None,
            drawer_chrome_cache: None,
            drawer_chrome_cache_valid: false,
            drawer_rect: None,
            last_width: 0,
            last_height: 0,
            was_settled: false,
        }
    }

    pub fn invalidate_all(&mut self) {
        self.static_cache_valid = false;
        self.dock_cache_valid = false;
        self.drawer_chrome_cache_valid = false;
    }

    pub fn free_caches(&mut self) {
        self.static_cache = None;
        self.dock_cache = None;
        self.drawer_chrome_cache = None;
        self.invalidate_all();
    }

    pub fn is_valid(&self, width: u32, height: u32) -> bool {
        self.enabled
            && self.static_cache_valid
            && self.static_cache.as_ref().map_or(false, |p| p.width() == width && p.height() == height)
    }

    /// Method A: Two draw_pixmap blends of bounded rects into target pixmap
    pub fn composite_method_a(
        target: &mut PixmapMut,
        dock_cache: &Pixmap,
        dock_rect: &Rect,
        drawer_cache: &Pixmap,
        drawer_rect: &Rect,
    ) {
        target.fill(Color::TRANSPARENT);
        let paint = PixmapPaint::default();
        // Bounded dock blit
        target.draw_pixmap(
            dock_rect.left() as i32,
            dock_rect.top() as i32,
            dock_cache.as_ref(),
            &paint,
            Transform::identity(),
            None,
        );
        // Bounded drawer chrome blit
        target.draw_pixmap(
            drawer_rect.left() as i32,
            drawer_rect.top() as i32,
            drawer_cache.as_ref(),
            &paint,
            Transform::identity(),
            None,
        );
    }

    /// Method B: Single plain memory copy (memcpy) of combined static cache into shm canvas slice
    #[inline(always)]
    pub fn composite_method_b(canvas: &mut [u8], static_cache: &Pixmap) {
        canvas.copy_from_slice(static_cache.data());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn test_retained_layers_lifecycle_and_invalidation() {
        let mut layers = RetainedLayers::new();
        assert!(layers.enabled);
        assert!(!layers.is_valid(340, 1080));

        // Allocate static cache
        layers.static_cache = Some(Pixmap::new(340, 1080).unwrap());
        layers.static_cache_valid = true;
        assert!(layers.is_valid(340, 1080));
        assert!(!layers.is_valid(400, 1080)); // mismatched size

        // Invalidate all
        layers.invalidate_all();
        assert!(!layers.is_valid(340, 1080));

        // Free caches
        layers.static_cache = Some(Pixmap::new(340, 1080).unwrap());
        layers.static_cache_valid = true;
        layers.free_caches();
        assert!(layers.static_cache.is_none());
        assert!(!layers.is_valid(340, 1080));
    }

    #[test]
    fn test_benchmark_compositing_method_a_vs_method_b() {
        let width = 340;
        let height = 1080;
        let dock_rect = Rect::from_xywh(0.0, 100.0, 52.0, 404.0).unwrap();
        let drawer_rect = Rect::from_xywh(52.0, 100.0, 288.0, 416.0).unwrap();

        let mut dock_pixmap = Pixmap::new(dock_rect.width() as u32, dock_rect.height() as u32).unwrap();
        dock_pixmap.fill(Color::from_rgba8(255, 100, 50, 200));
        let mut drawer_pixmap = Pixmap::new(drawer_rect.width() as u32, drawer_rect.height() as u32).unwrap();
        drawer_pixmap.fill(Color::from_rgba8(50, 150, 255, 240));
        let mut static_pixmap = Pixmap::new(width, height).unwrap();
        static_pixmap.fill(Color::from_rgba8(30, 30, 30, 255));

        let mut canvas_a = vec![0u8; (width * height * 4) as usize];
        let mut pixmap_a = PixmapMut::from_bytes(&mut canvas_a, width, height).unwrap();
        let mut canvas_b = vec![0u8; (width * height * 4) as usize];

        // Warmup
        RetainedLayers::composite_method_a(&mut pixmap_a, &dock_pixmap, &dock_rect, &drawer_pixmap, &drawer_rect);
        RetainedLayers::composite_method_b(&mut canvas_b, &static_pixmap);

        let iterations = 500;

        // Benchmark Method A (Bounded Blits)
        let start_a = Instant::now();
        for _ in 0..iterations {
            std::hint::black_box(RetainedLayers::composite_method_a(
                &mut pixmap_a,
                std::hint::black_box(&dock_pixmap),
                std::hint::black_box(&dock_rect),
                std::hint::black_box(&drawer_pixmap),
                std::hint::black_box(&drawer_rect),
            ));
            std::hint::black_box(pixmap_a.data_mut()[0]);
        }
        let elapsed_a = start_a.elapsed();
        let avg_a_us = elapsed_a.as_micros() as f64 / iterations as f64;

        // Benchmark Method B (Combined Memcpy)
        let start_b = Instant::now();
        for _ in 0..iterations {
            std::hint::black_box(RetainedLayers::composite_method_b(
                std::hint::black_box(&mut canvas_b),
                std::hint::black_box(&static_pixmap),
            ));
            std::hint::black_box(&canvas_b[0]);
        }
        let elapsed_b = start_b.elapsed();
        let avg_b_us = elapsed_b.as_micros() as f64 / iterations as f64;

        eprintln!("Compositing Benchmark (340x1080, {iterations} iterations):");
        eprintln!("  Method A (Two Bounded Blits): {avg_a_us:.2} us per frame ({:.4} ms)", avg_a_us / 1000.0);
        eprintln!("  Method B (Combined shm Memcpy): {avg_b_us:.2} us per frame ({:.4} ms)", avg_b_us / 1000.0);
        eprintln!("  Speedup: {:.1}x faster", avg_a_us / avg_b_us.max(0.001));

        // Both methods must execute non-zero time when black_box is used
        assert!(avg_a_us > 0.0, "Method A time must be > 0");
        assert!(avg_b_us > 0.0, "Method B time must be > 0");
    }
}
