//! Remembers the window's size, position and maximized state between runs (window.json in the data folder).
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct WinState {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub maximized: bool,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("window.json")
}

/// The saved state, if there is one and it looks sane.
pub fn load(dir: &Path) -> Option<WinState> {
    let s: WinState = serde_json::from_str(&std::fs::read_to_string(file(dir)).ok()?).ok()?;
    let sane = (400.0..20000.0).contains(&s.w) && (300.0..20000.0).contains(&s.h) && (-10000.0..20000.0).contains(&s.x) && (-10000.0..20000.0).contains(&s.y);
    sane.then_some(s)
}

pub fn save(dir: &Path, s: &WinState) {
    let _ = std::fs::create_dir_all(dir);
    if let Ok(j) = serde_json::to_string(s) {
        let _ = std::fs::write(file(dir), j);
    }
}

/// Reads the current window state; while maximized, keeps the last normal size and position from `prev`.
pub fn current(ctx: &eframe::egui::Context, prev: Option<WinState>) -> Option<WinState> {
    ctx.input(|i| {
        let v = i.viewport();
        if v.minimized == Some(true) || v.fullscreen == Some(true) {
            return prev;
        }
        let maximized = v.maximized == Some(true);
        if maximized {
            if let Some(p) = prev {
                return Some(WinState { maximized: true, ..p });
            }
        }
        let (outer, inner) = (v.outer_rect?, v.inner_rect?);
        Some(WinState { x: outer.min.x, y: outer.min.y, w: inner.width(), h: inner.height(), maximized })
    })
}
