use tiny_skia::{FillRule, Paint, Path, PathBuilder, PixmapMut, Rect, Stroke, Transform};
use crate::sampler::RingBuffer;
use crate::theme::NeobrutalistPalette;

#[derive(Clone, Debug, Default)]
pub struct SparklineRenderer {
    pub cached_line_path: Option<Path>,
    pub cached_fill_path: Option<Path>,
    pub last_sample_count: usize,
    pub last_generation: u64,
    pub smoothed_max: f32,
    pub latest_point: Option<(f32, f32)>,
}

impl SparklineRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear_cache(&mut self) {
        self.cached_line_path = None;
        self.cached_fill_path = None;
        self.last_sample_count = 0;
        self.last_generation = 0;
        self.smoothed_max = 0.0;
        self.latest_point = None;
    }

    pub fn update_paths<const N: usize>(
        &mut self,
        buffer: &RingBuffer<f32, N>,
        rect: &Rect,
        fixed_scale: Option<f32>,
        generation: u64,
    ) {
        if self.last_generation == generation && self.last_sample_count == buffer.len() && self.cached_line_path.is_some() {
            return;
        }

        self.last_generation = generation;
        self.last_sample_count = buffer.len();

        let samples = buffer.to_vec();
        if samples.is_empty() {
            self.cached_line_path = None;
            self.cached_fill_path = None;
            self.latest_point = None;
            return;
        }

        // Determine vertical scale
        let scale = match fixed_scale {
            Some(s) => s.max(1.0),
            None => {
                let current_max = samples.iter().copied().fold(0.0f32, f32::max);
                let target_max = current_max.max(102400.0); // min ceiling 100 KB/s
                if self.smoothed_max <= 0.0 {
                    self.smoothed_max = target_max;
                } else {
                    self.smoothed_max += (target_max - self.smoothed_max) * 0.25;
                }
                self.smoothed_max.max(1.0)
            }
        };

        let w = rect.width();
        let h = rect.height();
        let cap = N as f32;
        let step_x = if cap > 1.0 { w / (cap - 1.0) } else { w };

        // Right-align partial buffers: latest sample at rect.right()
        let k = samples.len();
        let start_x = rect.right() - (k - 1) as f32 * step_x;

        let compute_y = |val: f32| -> f32 {
            let pct = (val / scale).clamp(0.0, 1.0);
            rect.bottom() - pct * h
        };

        if k == 1 {
            let x = rect.right();
            let y = compute_y(samples[0]);
            self.latest_point = Some((x, y));

            let mut pb = PathBuilder::new();
            pb.move_to(rect.left(), y);
            pb.line_to(x, y);
            self.cached_line_path = pb.finish();

            let mut fpb = PathBuilder::new();
            fpb.move_to(rect.left(), rect.bottom());
            fpb.line_to(rect.left(), y);
            fpb.line_to(x, y);
            fpb.line_to(x, rect.bottom());
            fpb.close();
            self.cached_fill_path = fpb.finish();
            return;
        }

        let mut line_builder = PathBuilder::new();
        let mut fill_builder = PathBuilder::new();

        let first_x = start_x;
        let first_y = compute_y(samples[0]);

        line_builder.move_to(first_x, first_y);
        fill_builder.move_to(first_x, rect.bottom());
        fill_builder.line_to(first_x, first_y);

        let mut last_pt = (first_x, first_y);

        for (i, &val) in samples.iter().enumerate().skip(1) {
            let x = start_x + i as f32 * step_x;
            let y = compute_y(val);
            line_builder.line_to(x, y);
            fill_builder.line_to(x, y);
            last_pt = (x, y);
        }

        fill_builder.line_to(last_pt.0, rect.bottom());
        fill_builder.close();

        self.latest_point = Some(last_pt);
        self.cached_line_path = line_builder.finish();
        self.cached_fill_path = fill_builder.finish();
    }

    pub fn render(
        &self,
        pixmap: &mut PixmapMut,
        palette: &NeobrutalistPalette,
        alpha: f32,
        mask: Option<&tiny_skia::Mask>,
    ) {
        let ar = (palette.accent_primary.red() * 255.0) as u8;
        let ag = (palette.accent_primary.green() * 255.0) as u8;
        let ab = (palette.accent_primary.blue() * 255.0) as u8;

        // 1. Soft translucent fill under the line
        if let Some(ref fill_path) = self.cached_fill_path {
            let mut fill_paint = Paint::default();
            fill_paint.anti_alias = true;
            fill_paint.set_color_rgba8(ar, ag, ab, (40.0 * alpha) as u8);
            pixmap.fill_path(fill_path, &fill_paint, FillRule::Winding, Transform::identity(), mask);
        }

        // 2. Stroke upper contour
        if let Some(ref line_path) = self.cached_line_path {
            let mut stroke = Stroke::default();
            stroke.width = 1.5;
            let mut stroke_paint = Paint::default();
            stroke_paint.anti_alias = true;
            stroke_paint.set_color_rgba8(ar, ag, ab, (220.0 * alpha) as u8);
            pixmap.stroke_path(line_path, &stroke_paint, &stroke, Transform::identity(), mask);
        }

        // 3. Highlight dot on rightmost sample
        if let Some((lx, ly)) = self.latest_point {
            if let Some(dot_path) = PathBuilder::from_circle(lx, ly, 2.0) {
                let mut dot_paint = Paint::default();
                dot_paint.anti_alias = true;
                dot_paint.set_color_rgba8(255, 255, 255, (245.0 * alpha) as u8);
                pixmap.fill_path(&dot_path, &dot_paint, FillRule::Winding, Transform::identity(), mask);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sparkline_empty_flat_partial() {
        let rect = Rect::from_xywh(10.0, 10.0, 100.0, 40.0).unwrap();
        let mut renderer = SparklineRenderer::new();

        // 1. Empty buffer
        let empty_buf: RingBuffer<f32, 60> = RingBuffer::new();
        renderer.update_paths(&empty_buf, &rect, Some(100.0), 1);
        assert!(renderer.cached_line_path.is_none());
        assert!(renderer.cached_fill_path.is_none());

        // 2. Single sample
        let mut single_buf: RingBuffer<f32, 60> = RingBuffer::new();
        single_buf.push(50.0);
        renderer.update_paths(&single_buf, &rect, Some(100.0), 2);
        assert!(renderer.cached_line_path.is_some());
        assert!(renderer.cached_fill_path.is_some());
        assert_eq!(renderer.latest_point.unwrap().0, rect.right());

        // 3. Partial buffer right-aligned check
        let mut partial_buf: RingBuffer<f32, 60> = RingBuffer::new();
        partial_buf.push(20.0);
        partial_buf.push(40.0);
        partial_buf.push(60.0);
        renderer.update_paths(&partial_buf, &rect, Some(100.0), 3);
        assert!(renderer.cached_line_path.is_some());
        assert!(renderer.cached_fill_path.is_some());
        assert_eq!(renderer.latest_point.unwrap().0, rect.right());

        // 4. Flat buffer (all zeros)
        let mut flat_buf: RingBuffer<f32, 60> = RingBuffer::new();
        for _ in 0..10 {
            flat_buf.push(0.0);
        }
        renderer.update_paths(&flat_buf, &rect, Some(100.0), 4);
        assert!(renderer.cached_line_path.is_some());
        assert_eq!(renderer.latest_point.unwrap().1, rect.bottom());
    }
}
