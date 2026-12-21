pub const W: f32 = 680.0;
pub const H: f32 = 480.0;
pub const SEARCH_H: f32 = 68.0;
pub const MAIN_LIST_TOP: f32 = 68.0;
pub const MAIN_ROW_H: f32 = 44.0;
pub const MAIN_ROWS: usize = 8;
pub const FOOTER_TOP: f32 = 424.0;

pub const MANAGE_TOOLBAR_TOP: f32 = 68.0;
pub const MANAGE_LIST_TOP: f32 = 144.0;
pub const MANAGE_ROW_H: f32 = 42.0;
pub const MANAGE_ROWS: usize = 6;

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Alias,
    ToggleHide,
    Rename,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitAction {
    Gear,
    Back,
    MainRow(usize),
    Toolbar(ToolbarAction),
    ManageRow(usize),
    RowButton(usize, RowAction),
}

/// 工具栏按钮：(动作, x, 宽度, y)，统一高度 TOOLBAR_BTN_H（两行布局）
pub const TOOLBAR_ITEMS: [(ToolbarAction, f32, f32, f32); 8] = [
    // 第一行：添加与常规设置
    (ToolbarAction::AddProgram, 16.0, 104.0, 72.0),
    (ToolbarAction::AddUrl, 126.0, 104.0, 72.0),
    (ToolbarAction::Hotkey, 236.0, 200.0, 72.0),
    (ToolbarAction::Autostart, 442.0, 106.0, 72.0),
    (ToolbarAction::Refresh, 554.0, 92.0, 72.0),
    // 第二行：发现模式设置
    (ToolbarAction::IncludeUwp, 16.0, 118.0, 106.0),
    (ToolbarAction::CustomMode, 140.0, 132.0, 106.0),
    (ToolbarAction::CustomPaths, 278.0, 150.0, 106.0),
];
pub const TOOLBAR_BTN_H: f32 = 28.0;

pub fn gear_rect() -> Rect {
    Rect::new(W - 92.0, 19.0, 72.0, 30.0)
}

pub fn search_rect() -> Rect {
    Rect::new(0.0, 0.0, W, SEARCH_H)
}

pub fn main_row_rect(visible_pos: usize) -> Rect {
    Rect::new(
        10.0,
        MAIN_LIST_TOP + visible_pos as f32 * MAIN_ROW_H + 1.0,
        W - 20.0,
        MAIN_ROW_H - 2.0,
    )
}

pub fn manage_row_rect(visible_pos: usize) -> Rect {
    Rect::new(
        10.0,
        MANAGE_LIST_TOP + visible_pos as f32 * MANAGE_ROW_H + 1.0,
        W - 20.0,
        MANAGE_ROW_H - 2.0,
    )
}

pub fn toolbar_btn_rect(x: f32, w: f32, y: f32) -> Rect {
    Rect::new(x, y, w, TOOLBAR_BTN_H)
}

/// 管理行右侧按钮矩形，按从左到右顺序返回 (动作, 矩形)
pub fn manage_row_buttons(visible_pos: usize, manual: bool) -> Vec<(RowAction, Rect)> {
    let y = MANAGE_LIST_TOP + visible_pos as f32 * MANAGE_ROW_H + 8.0;
    let h = 26.0;
    if manual {
        vec![
            (RowAction::Rename, Rect::new(478.0, y, 56.0, h)),
            (RowAction::Alias, Rect::new(540.0, y, 56.0, h)),
            (RowAction::Delete, Rect::new(602.0, y, 62.0, h)),
        ]
    } else {
        vec![
            (RowAction::Alias, Rect::new(540.0, y, 56.0, h)),
            (RowAction::ToggleHide, Rect::new(602.0, y, 62.0, h)),
        ]
    }
}