#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandMode {
    Collapsed,
    Expanded,
    TransientHud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    VolDown,
    VolUp,
    ClearShelf,
    Quit,
}

#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Button {
    pub rect: Rect,
    pub action: Action,
    pub label: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct MemoryBudget {
    pub max_shelf_items: usize,
    pub pause_animations_when_idle: bool,
}

impl Default for MemoryBudget {
    fn default() -> Self {
        Self {
            max_shelf_items: 6,
            pause_animations_when_idle: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NotchState {
    pub mode: IslandMode,
    pub pill_w: i32,
    pub pill_h: i32,
    pub expanded_w: i32,
    pub expanded_h: i32,
    pub expand_t: f32,
    pub velocity: f32,
    pub hovered_action: Option<Action>,
    pub battery_pct: u8,
    pub is_charging: bool,
    pub shelf: Vec<String>,
    pub notice: Option<(String, u32)>,
    pub budget: MemoryBudget,
}

impl Default for NotchState {
    fn default() -> Self {
        Self {
            mode: IslandMode::Collapsed,
            pill_w: 196,
            pill_h: 32,
            expanded_w: 440,
            expanded_h: 136,
            expand_t: 0.0,
            velocity: 0.0,
            hovered_action: None,
            battery_pct: 100,
            is_charging: false,
            shelf: Vec::new(),
            notice: None,
            budget: MemoryBudget::default(),
        }
    }
}

impl NotchState {
    pub fn canvas_size(&self) -> (i32, i32) {
        (self.expanded_w + 16, self.expanded_h + 16)
    }

    pub fn target_t(&self) -> f32 {
        match self.mode {
            IslandMode::Collapsed => 0.0,
            IslandMode::TransientHud => 0.35,
            IslandMode::Expanded => 1.0,
        }
    }

    /// Advances critically-damped spring + HUD notice countdown.
    /// Returns true if another frame is needed, false when idle (0 Hz).
    pub fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;

        if let Some((_, ticks)) = &mut self.notice {
            if *ticks > 1 {
                *ticks -= 1;
                active = true;
            } else {
                self.notice = None;
                if self.mode == IslandMode::TransientHud {
                    self.mode = IslandMode::Collapsed;
                }
            }
        }

        let target = self.target_t();
        let stiffness = 260.0;
        let damping = 28.0;
        let force = (target - self.expand_t) * stiffness - self.velocity * damping;
        self.velocity += force * dt;
        self.expand_t = (self.expand_t + self.velocity * dt).clamp(0.0, 1.0);

        if (target - self.expand_t).abs() < 0.002 && self.velocity.abs() < 0.01 {
            self.expand_t = target;
            self.velocity = 0.0;
        } else {
            active = true;
        }

        active || !self.budget.pause_animations_when_idle
    }

    pub fn show_notice(&mut self, msg: impl Into<String>, frames: u32) {
        self.notice = Some((msg.into(), frames.max(1)));
        if self.mode == IslandMode::Collapsed {
            self.mode = IslandMode::TransientHud;
        }
    }

    pub fn push_shelf_file(&mut self, name: String) {
        if let Some(pos) = self.shelf.iter().position(|f| f == &name) {
            self.shelf.remove(pos);
        }
        self.shelf.insert(0, name);
        self.shelf.truncate(self.budget.max_shelf_items);
        let count = self.shelf.len();
        self.show_notice(format!("SHELF: {count} FILE{}", if count == 1 { "" } else { "S" }), 90);
    }

    /// Current animated notch rect centered inside the fixed window canvas.
    pub fn island_rect(&self) -> Rect {
        let (cw, _) = self.canvas_size();
        let t = self.expand_t;
        let w = (self.pill_w as f32 + (self.expanded_w - self.pill_w) as f32 * t).round() as i32;
        let h = (self.pill_h as f32 + (self.expanded_h - self.pill_h) as f32 * t).round() as i32;
        Rect::new((cw - w) / 2, 0, w, h)
    }

    /// Single source of truth for button positions (reused by renderer & click hit-testing).
    pub fn buttons(&self) -> [Button; 7] {
        let r = self.island_rect();
        let by = r.y + r.h - 44;
        let left = r.x + 18;
        [
            Button { rect: Rect::new(left, by, 44, 30), action: Action::MediaPrev, label: "<<" },
            Button { rect: Rect::new(left + 52, by, 54, 30), action: Action::MediaPlayPause, label: "PLAY" },
            Button { rect: Rect::new(left + 114, by, 44, 30), action: Action::MediaNext, label: ">>" },
            Button { rect: Rect::new(left + 174, by, 42, 30), action: Action::VolDown, label: "V-" },
            Button { rect: Rect::new(left + 224, by, 42, 30), action: Action::VolUp, label: "V+" },
            Button { rect: Rect::new(r.x + r.w - 116, by, 62, 30), action: Action::ClearShelf, label: "CLEAR" },
            Button { rect: Rect::new(r.x + r.w - 46, by, 28, 30), action: Action::Quit, label: "X" },
        ]
    }

    pub fn hit_test_button(&self, x: i32, y: i32) -> Option<Action> {
        if self.expand_t < 0.85 {
            return None;
        }
        self.buttons()
            .into_iter()
            .find(|b| b.rect.contains(x, y))
            .map(|b| b.action)
    }
}