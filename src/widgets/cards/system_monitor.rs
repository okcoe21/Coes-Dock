use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::SysStatsData;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{render_card_background, SliderBar};

#[derive(Clone, Debug, PartialEq)]
pub struct SysStats {
    pub last_total: u64,
    pub last_idle: u64,
    pub cpu_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_pct: f32,
    pub last_check: Instant,
}

impl SysStats {
    pub fn new() -> Self {
        Self {
            last_total: 0,
            last_idle: 0,
            cpu_pct: 0.0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            ram_pct: 0.0,
            last_check: Instant::now() - Duration::from_secs(10),
        }
    }

    #[allow(dead_code)]
    pub fn update(&mut self) {
        let data = crate::services::read_proc_sys_stats(self.last_total, self.last_idle);
        self.last_total = data.last_total;
        self.last_idle = data.last_idle;
        self.cpu_pct = data.cpu_pct;
        self.ram_used_gb = data.ram_used_gb;
        self.ram_total_gb = data.ram_total_gb;
        self.ram_pct = data.ram_pct;
        self.last_check = Instant::now();
    }
}

pub struct SystemMonitorCard {
    pub sys_stats: SysStats,
    pub animated_cpu: f32,
    pub animated_ram: f32,
    pub in_flight: bool,
    pub needs_fetch: bool,
}

impl SystemMonitorCard {
    pub fn new() -> Self {
        Self {
            sys_stats: SysStats::new(),
            animated_cpu: 0.0,
            animated_ram: 0.0,
            in_flight: false,
            needs_fetch: true,
        }
    }

    pub fn reset_baseline(&mut self) {
        self.sys_stats.last_total = 0;
        self.sys_stats.last_idle = 0;
    }

    pub fn update_sys_stats(&mut self, data: SysStatsData) {
        self.in_flight = false;
        self.sys_stats.last_total = data.last_total;
        self.sys_stats.last_idle = data.last_idle;
        self.sys_stats.cpu_pct = data.cpu_pct;
        self.animated_cpu = (data.cpu_pct / 100.0).clamp(0.0, 1.0);
        self.sys_stats.ram_used_gb = data.ram_used_gb;
        self.sys_stats.ram_total_gb = data.ram_total_gb;
        self.sys_stats.ram_pct = data.ram_pct;
        self.animated_ram = (data.ram_pct / 100.0).clamp(0.0, 1.0);
    }
}

impl Default for SystemMonitorCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for SystemMonitorCard {
    fn id(&self) -> &'static str {
        "system_monitor"
    }

    fn height(&self) -> f32 {
        85.0
    }

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible {
            return false;
        }
        if !self.in_flight && now.duration_since(self.sys_stats.last_check).as_millis() >= 750 {
            self.needs_fetch = true;
            self.sys_stats.last_check = now;
            true
        } else {
            false
        }
    }

    fn step_animation(&mut self) -> bool {
        let mut still = false;
        let target_cpu = (self.sys_stats.cpu_pct / 100.0).clamp(0.0, 1.0);
        let cpu_diff = target_cpu - self.animated_cpu;
        if cpu_diff.abs() > 0.004 {
            self.animated_cpu += cpu_diff * 0.14;
            still = true;
        } else {
            self.animated_cpu = target_cpu;
        }

        let target_ram = (self.sys_stats.ram_pct / 100.0).clamp(0.0, 1.0);
        let ram_diff = target_ram - self.animated_ram;
        if ram_diff.abs() > 0.004 {
            self.animated_ram += ram_diff * 0.14;
            still = true;
        } else {
            self.animated_ram = target_ram;
        }

        still
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let c3_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let sys_y = rect.top();
        let sys_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;
        let bar_w = card_w - 24.0;

        render_card_background(pixmap, card_x, sys_y, card_w, sys_h, c3_alpha, ctx.mask);

        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c3_alpha) as u8);
            f.draw_text(pixmap, "SYSTEM MONITOR", left_x, sys_y + 17.0, 9.5, header_color, true);

            // CPU Label & Exact Right-Aligned Value
            let cpu_label_color = Color::from_rgba8(255, 255, 255, (235.0 * c3_alpha) as u8);
            f.draw_text(pixmap, "CPU", left_x, sys_y + 33.0, 11.0, cpu_label_color, true);
            let cpu_val = format!("{:.0}%", self.sys_stats.cpu_pct);
            let val_color = Color::from_rgba8(225, 232, 242, (230.0 * c3_alpha) as u8);
            f.draw_text_right(pixmap, &cpu_val, right_x, sys_y + 33.0, 11.0, val_color, false);
        }

        // CPU Meter Bar (Load-responsive color shift, 7.5px height)
        let cpu_bar_y = sys_y + 39.0;
        SliderBar::render_load_bar(
            pixmap,
            left_x,
            cpu_bar_y,
            bar_w,
            7.5,
            self.animated_cpu,
            ctx.palette,
            c3_alpha,
            ctx.mask,
        );

        if let Some(f) = ctx.font {
            // RAM Label & Exact Right-Aligned Value
            let ram_label_color = Color::from_rgba8(255, 255, 255, (235.0 * c3_alpha) as u8);
            f.draw_text(pixmap, "RAM", left_x, sys_y + 61.0, 11.0, ram_label_color, true);
            let ram_val = format!("{:.1} / {:.1} GB", self.sys_stats.ram_used_gb, self.sys_stats.ram_total_gb);
            let val_color = Color::from_rgba8(225, 232, 242, (230.0 * c3_alpha) as u8);
            f.draw_text_right(pixmap, &ram_val, right_x, sys_y + 61.0, 10.5, val_color, false);
        }

        // RAM Meter Bar (Load-responsive color shift, 7.5px height)
        let ram_bar_y = sys_y + 67.0;
        SliderBar::render_load_bar(
            pixmap,
            left_x,
            ram_bar_y,
            bar_w,
            7.5,
            self.animated_ram,
            ctx.palette,
            c3_alpha,
            ctx.mask,
        );
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_sys(&mut self) -> Option<&mut SystemMonitorCard> {
        Some(self)
    }
}
