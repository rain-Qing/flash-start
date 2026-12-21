pub const W: f32 = 227.0;
pub const H: f32 = 480.0;
pub const SEARCH_H: f32 = 58.0;
pub const MAIN_LIST_TOP: f32 = 58.0;
pub const MAIN_ROW_H: f32 = 42.0;
pub const MAIN_ROWS: usize = 9;
pub const FOOTER_TOP: f32 = 450.0;

pub const SIDEBAR_W: f32 = 22.0;
pub const SIDEBAR_LETTERS: usize = 27;

pub const MANAGE_TOOLBAR_TOP: f32 = 64.0;
pub const MANAGE_LIST_TOP: f32 = 246.0;
pub const MANAGE_ROW_H: f32 = 48.0;
pub const MANAGE_ROWS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center_y(&self) -> f32 {
        self.y + self.h * 0.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarAction {
    AddProgram,
    AddUrl,
    Hotkey,
    Autostart,
    Refresh,
    IncludeUwp,
    CustomMode,
    CustomPaths,
    RecentTop,
    SortMode,
    PinReorder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Alias,
    ToggleHide,
    Rename,
    Delete,
    Pin,
    MoveUp,
    MoveDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitAction {
    Gear,
    Back,
    MainRow(usize),
    SidebarLetter(usize),
    Toolbar(ToolbarAction),
    ManageRow(usize),
    RowButton(usize, RowAction),
}

/// 工具栏按钮：(动作, x, 宽度, y)，统一高度 TOOLBAR_BTN_H（窄版竖向网格）
pub const TOOLBAR_ITEMS: [(ToolbarAction, f32, f32, f32); 11] = [
    (ToolbarAction::AddProgram, 6.0, 105.0, 64.0),
    (ToolbarAction::AddUrl, 116.0, 105.0, 64.0),
    (ToolbarAction::Hotkey, 6.0, 215.0, 94.0),
    (ToolbarAction::Autostart, 6.0, 105.0, 124.0),
    (ToolbarAction::Refresh, 116.0, 105.0, 124.0),
    (ToolbarAction::IncludeUwp, 6.0, 105.0, 154.0),
    (ToolbarAction::CustomMode, 116.0, 105.0, 154.0),
    (ToolbarAction::CustomPaths, 6.0, 215.0, 184.0),
    (ToolbarAction::RecentTop, 6.0, 68.0, 214.0),
    (ToolbarAction::SortMode, 78.0, 68.0, 214.0),
    (ToolbarAction::PinReorder, 150.0, 71.0, 214.0),
];
pub const TOOLBAR_BTN_H: f32 = 26.0;

pub fn gear_rect() -> Rect {
    Rect::new(W - 54.0, 14.0, 46.0, 30.0)
}

pub fn search_rect() -> Rect {
    Rect::new(0.0, 0.0, W, SEARCH_H)
}

pub fn main_row_rect(visible_pos: usize) -> Rect {
    Rect::new(
        5.0,
        MAIN_LIST_TOP + visible_pos as f32 * MAIN_ROW_H + 1.0,
        W - 30.0,
        MAIN_ROW_H - 2.0,
    )
}

pub fn pinyin_sidebar_rect() -> Rect {
    Rect::new(
        W - SIDEBAR_W + 1.0,
        MAIN_LIST_TOP + 2.0,
        SIDEBAR_W - 3.0,
        FOOTER_TOP - MAIN_LIST_TOP - 4.0,
    )
}

pub fn sidebar_letter_rect(index: usize) -> Rect {
    let bar = pinyin_sidebar_rect();
    let h = bar.h / SIDEBAR_LETTERS as f32;
    Rect::new(bar.x, bar.y + index as f32 * h, bar.w, h)
}

pub fn sidebar_letter_at(y: f32) -> usize {
    let bar = pinyin_sidebar_rect();
    let idx = ((y - bar.y) / bar.h * SIDEBAR_LETTERS as f32).floor();
    idx.clamp(0.0, (SIDEBAR_LETTERS - 1) as f32) as usize
}

pub fn manage_row_rect(visible_pos: usize) -> Rect {
    Rect::new(
        5.0,
        MANAGE_LIST_TOP + visible_pos as f32 * MANAGE_ROW_H + 1.0,
        W - 10.0,
        MANAGE_ROW_H - 2.0,
    )
}

pub fn toolbar_btn_rect(x: f32, w: f32, y: f32) -> Rect {
    Rect::new(x, y, w, TOOLBAR_BTN_H)
}

/// 管理行底部的小按钮矩形，按从左到右顺序返回 (动作, 矩形)
pub fn manage_row_buttons(visible_pos: usize, manual: bool, reorder: bool) -> Vec<(RowAction, Rect)> {
    let top = MANAGE_LIST_TOP + visible_pos as f32 * MANAGE_ROW_H + 24.0;
    let h = 20.0;
    let right = W - 6.0;
    let mut out = Vec::with_capacity(4);
    let specs: &[(RowAction, f32)] = if reorder {
        &[
            (RowAction::MoveUp, 42.0),
            (RowAction::MoveDown, 42.0),
            (RowAction::Pin, 44.0),
        ]
    } else if manual {
        &[
            (RowAction::Pin, 34.0),
            (RowAction::Rename, 32.0),
            (RowAction::Alias, 32.0),
            (RowAction::Delete, 34.0),
        ]
    } else {
        &[
            (RowAction::Pin, 36.0),
            (RowAction::Alias, 38.0),
            (RowAction::ToggleHide, 40.0),
        ]
    };
    let total: f32 = specs.iter().map(|(_, w)| *w).sum::<f32>() + 2.0 * (specs.len() - 1) as f32;
    let mut x = right - total;
    for &(action, w) in specs {
        out.push((action, Rect::new(x, top, w, h)));
        x += w + 2.0;
    }
    out
}