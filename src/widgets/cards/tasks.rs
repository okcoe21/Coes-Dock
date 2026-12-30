use std::path::PathBuf;
use std::time::{Instant, SystemTime};
use serde::{Deserialize, Serialize};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{
    build_rounded_rect, rect_contains, render_card_background, SliderBar,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SysTask {
    pub text: String,
    #[serde(default)]
    pub progress: u8,
    #[serde(default)]
    pub done: bool,
}

pub struct TasksCard {
    pub tasks: Vec<SysTask>,
    pub last_mtime: Option<SystemTime>,
    pub last_check: Instant,
    pub is_dragging: bool,
}

impl TasksCard {
    pub fn new() -> Self {
        let mut card = Self {
            tasks: Vec::new(),
            last_mtime: None,
            last_check: Instant::now() - std::time::Duration::from_secs(10),
            is_dragging: false,
        };
        card.reload_if_changed(true);
        card
    }

    fn tasks_path() -> Option<PathBuf> {
        let home = std::env::var("HOME").ok()?;
        Some(PathBuf::from(home).join(".config/plasma_systasks.json"))
    }

    pub fn reload_if_changed(&mut self, force: bool) -> bool {
        let Some(path) = Self::tasks_path() else {
            return false;
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            return false;
        };
        let Ok(mtime) = meta.modified() else {
            return false;
        };
        if !force && self.last_mtime == Some(mtime) {
            return false;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return false;
        };
        if let Ok(parsed) = serde_json::from_str::<Vec<SysTask>>(&raw) {
            self.tasks = parsed;
            self.last_mtime = Some(mtime);
            return true;
        }
        false
    }

    fn save_tasks(&mut self) {
        let Some(path) = Self::tasks_path() else {
            return;
        };
        if let Ok(json) = serde_json::to_string(&self.tasks) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json.as_bytes()).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
                if let Ok(meta) = std::fs::metadata(&path) {
                    self.last_mtime = meta.modified().ok();
                }
            }
        }
    }
}

impl Default for TasksCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for TasksCard {
    fn id(&self) -> &'static str {
        "sys_tasks"
    }

    fn is_visible(&self) -> bool {
        !self.tasks.is_empty()
    }

    fn height(&self) -> f32 {
        if self.tasks.is_empty() {
            0.0
        } else {
            let shown = self.tasks.len().min(6);
            26.0 + shown as f32 * 34.0 + 8.0
        }
    }

    fn tick(&mut self, now: Instant, drawer_visible: bool) -> bool {
        if !drawer_visible || self.is_dragging {
            return false;
        }
        if now.duration_since(self.last_check).as_millis() >= 1000 {
            self.last_check = now;
            return self.reload_if_changed(false);
        }
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn release_press(&mut self) {
        if self.is_dragging {
            self.is_dragging = false;
            self.save_tasks();
        }
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        if self.tasks.is_empty() {
            return;
        }
        let alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let card_y = rect.top();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;
        let row_w = card_w - 24.0;

        render_card_background(pixmap, card_x, card_y, card_w, rect.height(), alpha, ctx.mask);

        let done_count = self.tasks.iter().filter(|t| t.done).count();
        let total_count = self.tasks.len();

        if let Some(f) = ctx.font {
            let title_c = Color::from_rgba8(148, 156, 172, (235.0 * alpha) as u8);
            f.draw_text(pixmap, "SYS.TASKS", left_x, card_y + 17.0, 9.5, title_c, true);

            let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
            let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
            let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
            let count_c = Color::from_rgba8(ar, ag, ab, (220.0 * alpha) as u8);
            f.draw_text_right(
                pixmap,
                &format!("{done_count}/{total_count}"),
                right_x,
                card_y + 17.0,
                9.5,
                count_c,
                true,
            );
        }

        let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
        let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
        let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;

        for (i, task) in self.tasks.iter().take(6).enumerate() {
            let ry = card_y + 24.0 + i as f32 * 34.0;

            // Checkbox indicator
            if let Some(cb) = build_rounded_rect(left_x, ry + 2.0, 12.0, 12.0, 3.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                if task.done {
                    p.set_color_rgba8(ar, ag, ab, (235.0 * alpha) as u8);
                    pixmap.fill_path(&cb, &p, FillRule::Winding, Transform::identity(), ctx.mask);
                } else {
                    p.set_color_rgba8(180, 190, 210, (160.0 * alpha) as u8);
                    let mut st = Stroke::default();
                    st.width = 1.2;
                    pixmap.stroke_path(&cb, &p, &st, Transform::identity(), ctx.mask);
                }
            }

            if let Some(f) = ctx.font {
                let max_chars = 22;
                let title = if task.text.chars().count() > max_chars {
                    let s: String = task.text.chars().take(max_chars - 3).collect();
                    format!("{s}...")
                } else {
                    task.text.clone()
                };
                let tc = if task.done {
                    Color::from_rgba8(150, 160, 175, (180.0 * alpha) as u8)
                } else {
                    Color::from_rgba8(235, 240, 250, (240.0 * alpha) as u8)
                };
                f.draw_text(pixmap, &title, left_x + 17.0, ry + 12.0, 9.5, tc, false);

                let pct_c = if task.done {
                    Color::from_rgba8(ar, ag, ab, (235.0 * alpha) as u8)
                } else {
                    Color::from_rgba8(200, 210, 225, (215.0 * alpha) as u8)
                };
                f.draw_text_right(
                    pixmap,
                    &format!("{}%", task.progress),
                    right_x,
                    ry + 12.0,
                    9.0,
                    pct_c,
                    true,
                );
            }

            // Progress slider bar
            let bar_y = ry + 18.0;
            let s_act = WidgetAction::SlideSysTask(i);
            let s_hover = ctx.hover_opacities.get(&s_act).copied().unwrap_or(0.0);
            let s_scale = ctx.button_press_states.get(&s_act).map(|s| s.scale).unwrap_or(1.0);
            SliderBar::render_slider(
                pixmap,
                left_x,
                bar_y,
                row_w,
                6.0,
                (task.progress as f32 / 100.0).clamp(0.0, 1.0),
                5.0,
                None,
                ctx.palette,
                alpha,
                s_hover,
                s_scale,
                ctx.mask,
            );
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        let left_x = rect.left() + 12.0;
        let row_w = rect.width() - 24.0;
        for i in 0..self.tasks.len().min(6) {
            let ry = rect.top() + 24.0 + i as f32 * 34.0;
            let slider_r = Rect::from_xywh(left_x, ry + 14.0, row_w, 16.0).unwrap();
            if rect_contains(&slider_r, cx, cy) {
                return Some(WidgetAction::SlideSysTask(i));
            }
            let toggle_r = Rect::from_xywh(left_x, ry, row_w, 14.0).unwrap();
            if rect_contains(&toggle_r, cx, cy) {
                return Some(WidgetAction::ToggleSysTask(i));
            }
        }
        None
    }

    fn on_event(&mut self, action: WidgetAction, cursor_x: f32, rect: &Rect) {
        match action {
            WidgetAction::ToggleSysTask(idx) => {
                if let Some(task) = self.tasks.get_mut(idx) {
                    task.done = !task.done;
                    task.progress = if task.done { 100 } else { 0 };
                    self.save_tasks();
                }
            }
            WidgetAction::SlideSysTask(idx) => {
                if let Some(task) = self.tasks.get_mut(idx) {
                    let bar_x = rect.left() + 12.0;
                    let bar_w = rect.width() - 24.0;
                    let pct = ((cursor_x - bar_x) / bar_w).clamp(0.0, 1.0);
                    let p_u8 = (pct * 100.0).round() as u8;
                    task.progress = p_u8;
                    task.done = p_u8 == 100;
                    self.is_dragging = true;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tasks_card_toggle_and_height() {
        let mut card = TasksCard {
            tasks: vec![
                SysTask { text: "Task A".into(), progress: 0, done: false },
                SysTask { text: "Task B".into(), progress: 100, done: true },
            ],
            last_mtime: None,
            last_check: Instant::now(),
            is_dragging: false,
        };
        assert!(card.is_visible());
        assert_eq!(card.height(), 26.0 + 2.0 * 34.0 + 8.0);
        let r = Rect::from_xywh(0.0, 0.0, 270.0, card.height()).unwrap();
        card.on_event(WidgetAction::SlideSysTask(0), 12.0 + (270.0 - 24.0) * 0.5, &r);
        assert_eq!(card.tasks[0].progress, 50);
        assert!(!card.tasks[0].done);
    }
}
