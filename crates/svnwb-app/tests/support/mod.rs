//! 多窗口 CPUI 测试辅助：每个窗口拥有独立的 `Context`/`Offscreen`，模拟宿主对窗口请求的回写。
//!
//! 现有单窗口 `cpui_test::Harness` 只管理一个窗口；独立差异窗口需要同时驱动主窗口与差异窗口，
//! 并模拟打开、关闭、聚焦、最大化、尺寸/位置回写以及 `close_requested`，因此在此实现精简版。

#![allow(dead_code)]

use std::time::{Duration, Instant};

use cpui::accesskit::{Node, NodeId, Role};
use cpui::{
    App, Context, FontSet, FrameOutput, Key, KeyCode, Length, Mods, Offscreen, Options, Rect,
    Shortcut, Snapshot, TextAntialias, Theme, Window,
};
use cpui_test::fonts;

const REFRESH: Duration = Duration::from_nanos(1_000_000_000 / 60);
const SCREEN_WIDTH: f32 = 1680.0;
const SCREEN_HEIGHT: f32 = 1020.0;
const SCREEN_SIZE: (f32, f32) = (SCREEN_WIDTH, SCREEN_HEIGHT);
const MAIN_SIZE: (f32, f32) = (1120.0, 780.0);
const MAIN_POSITION: (f32, f32) = (80.0, 60.0);

/// 从无障碍树中取出的控件快照（与 `cpui_test::Element` 类似）。
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub id: NodeId,
    pub node: Node,
}

impl Element {
    pub fn name(&self) -> Option<&str> {
        let words = (self.node.role() == Role::Label).then(|| self.node.value());
        self.node.label().or(words.flatten())
    }

    pub fn rect(&self) -> Rect {
        let b = self.node.bounds().unwrap_or_default();
        Rect::new(
            b.x0 as f32,
            b.y0 as f32,
            (b.x1 - b.x0) as f32,
            (b.y1 - b.y0) as f32,
        )
    }

    pub fn center(&self) -> (f32, f32) {
        let r = self.rect();
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
}

fn names(elements: &[Element]) -> String {
    let name = |e: &Element| {
        e.name()
            .map_or("(unnamed)".to_owned(), |n| format!("{n:?}"))
    };
    elements.iter().map(name).collect::<Vec<_>>().join(", ")
}

struct WindowState {
    key: Window,
    ctx: Context,
    target: Offscreen,
    target_size: (f32, f32),
    size: (f32, f32),
    normal_size: (f32, f32),
    position: Option<(f32, f32)>,
    normal_position: Option<(f32, f32)>,
    maximized: bool,
    fullscreen: bool,
    title: String,
    min_size: Option<(f32, f32)>,
    max_size: Option<(f32, f32)>,
    output: Option<FrameOutput>,
}

impl WindowState {
    fn clamp_size(&self, (width, height): (f32, f32)) -> (f32, f32) {
        let (mut width, mut height) = (width.max(1.0), height.max(1.0));
        if let Some((min_w, min_h)) = self.min_size {
            width = width.max(min_w);
            height = height.max(min_h);
        }
        if let Some((max_w, max_h)) = self.max_size {
            width = width.min(max_w);
            height = height.min(max_h);
        }
        (width, height)
    }
}

fn make_target(size: (f32, f32), fonts: &FontSet) -> Offscreen {
    match Offscreen::with_fonts(size.0, size.1, 1.0, fonts) {
        Ok(target) => target,
        Err(problem) => panic!("the harness has nothing to draw with: {problem}"),
    }
}

/// 管理主窗口与独立子窗口的测试驱动器。
pub struct Harness<A: App> {
    /// 被测应用，可直接读取状态，改动后调用 [`Harness::frame`] 重绘。
    pub app: A,
    windows: Vec<WindowState>,
    active: Window,
    now: Instant,
    fonts: FontSet,
    quit: bool,
}

impl<A: App> Harness<A> {
    /// 以 `width × height` 的主窗口和 `theme` 创建测试；主窗口先绘制首帧。
    pub fn with_size_theme(width: f32, height: f32, mut theme: Theme, app: A) -> Harness<A> {
        theme.motion = 0.0;
        let fonts = fonts();
        let size = (width, height);
        let mut ctx = Context::new(theme);
        ctx.set_text_antialias(TextAntialias::Grayscale);
        ctx.set_windows(Window::MAIN, &[Window::MAIN]);
        ctx.set_window_position(Some(MAIN_POSITION));
        ctx.set_window_focused(true);
        let target = make_target(size, &fonts);
        let state = WindowState {
            key: Window::MAIN,
            ctx,
            target,
            target_size: size,
            size,
            normal_size: size,
            position: Some(MAIN_POSITION),
            normal_position: Some(MAIN_POSITION),
            maximized: false,
            fullscreen: false,
            title: String::new(),
            min_size: None,
            max_size: None,
            output: None,
        };
        let mut harness = Harness {
            app,
            windows: vec![state],
            active: Window::MAIN,
            now: Instant::now(),
            fonts,
            quit: false,
        };
        harness.frame_window(Window::MAIN);
        harness
    }

    fn index(&self, key: Window) -> Option<usize> {
        self.windows.iter().position(|w| w.key == key)
    }

    fn active_index(&self) -> usize {
        self.index(self.active)
            .unwrap_or_else(|| panic!("active window is not open"))
    }

    /// 当前活动窗口（接收键盘/指针输入并被查询的窗口）。
    pub fn active_window(&self) -> Window {
        self.active
    }

    /// 当前打开的全部窗口。
    pub fn window_keys(&self) -> Vec<Window> {
        self.windows.iter().map(|w| w.key).collect()
    }

    /// 窗口是否仍打开。
    pub fn is_window_open(&self, key: Window) -> bool {
        self.index(key).is_some()
    }

    /// 将指定窗口设为活动窗口；下一帧起它以拥有焦点绘制。
    pub fn activate(&mut self, key: Window) {
        assert!(self.index(key).is_some(), "window {key:?} is not open");
        self.active = key;
    }

    /// 某窗口的逻辑内容尺寸。
    pub fn window_size_of(&self, key: Window) -> Option<(f32, f32)> {
        self.index(key).map(|i| self.windows[i].size)
    }

    /// 某窗口的位置。
    pub fn window_position_of(&self, key: Window) -> Option<(f32, f32)> {
        self.index(key).and_then(|i| self.windows[i].position)
    }

    /// 某窗口的标题栏标题。
    pub fn window_title_of(&self, key: Window) -> Option<&str> {
        self.index(key).map(|i| self.windows[i].title.as_str())
    }

    /// 某窗口是否处于最大化状态。
    pub fn window_maximized_of(&self, key: Window) -> Option<bool> {
        self.index(key).map(|i| self.windows[i].maximized)
    }

    /// 某窗口是否处于全屏状态。
    pub fn window_fullscreen_of(&self, key: Window) -> Option<bool> {
        self.index(key).map(|i| self.windows[i].fullscreen)
    }

    /// 某窗口的矩形（窗口本地坐标）。
    pub fn window_rect_of(&self, key: Window) -> Option<Rect> {
        self.index(key).map(|i| {
            let (w, h) = self.windows[i].size;
            Rect::new(0.0, 0.0, w, h)
        })
    }

    /// 当前活动窗口的矩形（窗口本地坐标）。
    pub fn active_rect(&self) -> Rect {
        let i = self.active_index();
        let (w, h) = self.windows[i].size;
        Rect::new(0.0, 0.0, w, h)
    }

    /// 当前活动窗口的标题。
    pub fn active_title(&self) -> &str {
        let i = self.active_index();
        self.windows[i].title.as_str()
    }

    /// 当前活动窗口是否最大化。
    pub fn active_maximized(&self) -> bool {
        let i = self.active_index();
        self.windows[i].maximized
    }

    /// 当前活动窗口是否全屏。
    pub fn active_fullscreen(&self) -> bool {
        let i = self.active_index();
        self.windows[i].fullscreen
    }

    /// 应用是否请求退出。
    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// 模拟用户拖动窗口位置（宿主移动窗口并在下一帧告知应用）。
    pub fn move_window_to(&mut self, key: Window, x: f32, y: f32) -> FrameOutput {
        if let Some(i) = self.index(key) {
            let st = &mut self.windows[i];
            st.position = Some((x, y));
            if !st.maximized {
                st.normal_position = Some((x, y));
            }
        }
        self.frame_window(key)
    }

    /// 模拟宿主（系统标题栏/窗口管理器）切换最大化状态并回写尺寸、位置。
    pub fn simulate_window_maximized(&mut self, key: Window, maximized: bool) -> FrameOutput {
        if let Some(index) = self.index(key) {
            let st = &mut self.windows[index];
            if maximized && !st.maximized {
                if !st.fullscreen {
                    st.normal_size = st.size;
                    st.normal_position = st.position;
                }
                st.fullscreen = false;
                st.maximized = true;
                st.size = SCREEN_SIZE;
            } else if !maximized && st.maximized {
                st.maximized = false;
                st.size = st.normal_size;
                if st.normal_position.is_some() {
                    st.position = st.normal_position;
                }
            }
        }
        self.frame_window(key)
    }

    /// 模拟宿主（窗口管理器/快捷键）切换全屏状态并回写尺寸、位置。
    pub fn simulate_window_fullscreen(&mut self, key: Window, fullscreen: bool) -> FrameOutput {
        if let Some(index) = self.index(key) {
            let st = &mut self.windows[index];
            if fullscreen && !st.fullscreen {
                if !st.maximized {
                    st.normal_size = st.size;
                    st.normal_position = st.position;
                }
                st.maximized = false;
                st.fullscreen = true;
                st.size = SCREEN_SIZE;
            } else if !fullscreen && st.fullscreen {
                st.fullscreen = false;
                st.size = st.normal_size;
                if st.normal_position.is_some() {
                    st.position = st.normal_position;
                }
            }
        }
        self.frame_window(key)
    }

    /// 模拟系统标题栏关闭按钮：先询问 `App::close_requested`，同意才移除窗口。
    pub fn simulate_system_close(&mut self, key: Window) -> bool {
        if self.index(key).is_none() {
            return false;
        }
        let agreed = self.app.close_requested(key);
        if agreed {
            self.remove_window(key);
        }
        agreed
    }

    fn remove_window(&mut self, key: Window) {
        let Some(index) = self.index(key) else {
            return;
        };
        self.windows.remove(index);
        if self.active == key {
            self.active = if self.index(Window::MAIN).is_some() {
                Window::MAIN
            } else {
                self.windows.first().map(|w| w.key).unwrap_or(Window::MAIN)
            };
        }
        if self.windows.is_empty() {
            self.quit = true;
        }
    }

    fn open_window(&mut self, key: Window, options: Options) {
        let min_size = options.min_size;
        let max_size = options.max_size;
        let mut size = (options.size.0.max(1.0), options.size.1.max(1.0));
        if let Some((min_w, min_h)) = min_size {
            size.0 = size.0.max(min_w);
            size.1 = size.1.max(min_h);
        }
        if let Some((max_w, max_h)) = max_size {
            size.0 = size.0.min(max_w);
            size.1 = size.1.min(max_h);
        }
        let position = options.position.or_else(|| {
            options.centered.then(|| {
                (
                    ((SCREEN_WIDTH - size.0) / 2.0).max(0.0),
                    ((SCREEN_HEIGHT - size.1) / 2.0).max(0.0),
                )
            })
        });
        let normal_size = size;
        let normal_position = position;
        let fullscreen = options.fullscreen;
        let maximized = options.maximized && !fullscreen;
        if maximized || fullscreen {
            size = SCREEN_SIZE;
        }
        let theme = self
            .windows
            .first()
            .map(|w| *w.ctx.theme())
            .unwrap_or_else(Theme::light);
        let mut ctx = Context::new(theme);
        ctx.set_text_antialias(TextAntialias::Grayscale);
        let target = make_target(size, &self.fonts);
        self.windows.push(WindowState {
            key,
            ctx,
            target,
            target_size: size,
            size,
            normal_size,
            position,
            normal_position,
            maximized,
            fullscreen,
            title: options.title,
            min_size,
            max_size,
            output: None,
        });
        self.active = key;
        self.frame_window(key);
    }

    /// 绘制指定窗口的一帧，并处理该帧向宿主发出的窗口级请求。
    fn frame_window(&mut self, key: Window) -> FrameOutput {
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        let keys: Vec<Window> = self.windows.iter().map(|w| w.key).collect();
        let active = self.active;
        let now = self.now;
        {
            let st = &mut self.windows[index];
            if st.target_size != st.size {
                st.target = make_target(st.size, &self.fonts);
                st.target_size = st.size;
            }
            st.ctx.set_windows(key, &keys);
            st.ctx.set_window_position(st.position);
            st.ctx.set_window_maximized(st.maximized);
            st.ctx.set_window_fullscreen(st.fullscreen);
            st.ctx.set_window_focused(key == active);
            st.ctx.input.time = Some(now);
        }
        let output = {
            let st = &mut self.windows[index];
            st.ctx.frame(&mut st.target, &mut self.app)
        };
        self.windows[index].output = Some(output.clone());

        // 宿主回写该窗口自身的标题、位置、尺寸与最大化状态。
        {
            let st = &mut self.windows[index];
            if let Some(title) = &output.title {
                st.title = title.clone();
            }
            if let Some((x, y)) = output.window_position {
                st.position = Some((x, y));
                if !st.maximized {
                    st.normal_position = Some((x, y));
                }
            }
            if let Some((w, h)) = output.window_size {
                let size = st.clamp_size((w, h));
                st.size = size;
                if !st.maximized {
                    st.normal_size = size;
                }
            }
            if let Some(maximized) = output.window_maximized {
                if maximized {
                    if !st.maximized {
                        if !st.fullscreen {
                            st.normal_size = st.size;
                            st.normal_position = st.position;
                        }
                        st.maximized = true;
                        st.fullscreen = false;
                        st.size = SCREEN_SIZE;
                    }
                } else if st.maximized {
                    st.maximized = false;
                    st.size = st.normal_size;
                    if st.normal_position.is_some() {
                        st.position = st.normal_position;
                    }
                }
            }
            if let Some(fullscreen) = output.fullscreen {
                if fullscreen {
                    if !st.fullscreen {
                        if !st.maximized {
                            st.normal_size = st.size;
                            st.normal_position = st.position;
                        }
                        st.fullscreen = true;
                        st.maximized = false;
                        st.size = SCREEN_SIZE;
                    }
                } else if st.fullscreen {
                    st.fullscreen = false;
                    st.size = st.normal_size;
                    if st.normal_position.is_some() {
                        st.position = st.normal_position;
                    }
                }
            }
        }
        if output.focus_window && self.index(key).is_some() {
            self.active = key;
        }

        // 打开新窗口，或将已打开窗口抬到前台（与 runner 一致：已打开只聚焦）。
        for (window, options) in output.open_windows.clone() {
            if self.index(window).is_some() {
                self.active = window;
                if window != key {
                    // 共享应用状态可能已改变，重绘已存在的目标窗口。
                    self.frame_window(window);
                }
            } else {
                self.open_window(window, options);
            }
        }
        if output.close_window && self.index(key).is_some() {
            self.remove_window(key);
        }
        if output.request_close && self.index(key).is_some() {
            let agreed = self.app.close_requested(key);
            if agreed {
                self.remove_window(key);
            }
        }
        if output.quit {
            self.quit = true;
        }
        output
    }

    /// 按当前时间绘制活动窗口的一帧。
    pub fn frame(&mut self) -> FrameOutput {
        let key = self.active;
        self.frame_window(key)
    }

    /// 上一帧（活动窗口）向宿主返回的输出。
    pub fn output(&self) -> &FrameOutput {
        let i = self.active_index();
        self.windows[i]
            .output
            .as_ref()
            .expect("the harness has not drawn a frame yet")
    }

    /// 时间流逝并按需重绘活动窗口。
    pub fn advance(&mut self, time: Duration) -> FrameOutput {
        let end = self.now + time;
        loop {
            let refresh = self.now + REFRESH;
            let output = self.output();
            let next = match (output.repaint, output.wake) {
                (true, _) => refresh,
                (false, Some(wake)) => wake.max(refresh),
                (false, None) => break,
            };
            if next + REFRESH > end {
                break;
            }
            self.now = next;
            self.frame();
        }
        self.now = end;
        self.frame()
    }

    /// 将活动窗口调整为 `width × height` 逻辑像素并绘制一帧。
    pub fn resize(&mut self, width: impl Length, height: impl Length) -> FrameOutput {
        let key = self.active;
        let index = self.active_index();
        let size = self.windows[index].clamp_size((width.px(), height.px()));
        {
            let st = &mut self.windows[index];
            st.size = size;
            if !st.maximized {
                st.normal_size = size;
            }
        }
        let _ = key;
        self.frame_window(key)
    }

    /// 活动窗口最后一帧的像素快照。
    pub fn snapshot(&self) -> &Snapshot {
        let i = self.active_index();
        self.windows[i].target.snapshot()
    }

    fn point(&self, role: Role, name: &str) -> (f32, f32) {
        let (x, y) = self.get(role, name).center();
        let (width, height) = self.windows[self.active_index()].size;
        assert!(
            (0.0..width).contains(&x) && (0.0..height).contains(&y),
            "the {role:?} named {name:?} is outside the active window, at ({x}, {y})"
        );
        (x, y)
    }

    /// 当前活动窗口中满足角色的控件；多个/缺失时 panic。
    pub fn get(&self, role: Role, name: &str) -> Element {
        if let Some(element) = self.find(role, name) {
            return element;
        }
        let there = self.all(role);
        if there.is_empty() {
            panic!("no {role:?} is shown");
        }
        panic!(
            "no {role:?} is named {name:?}: those shown are {}",
            names(&there)
        );
    }

    /// 查找控件；不存在返回 `None`，多于一个 panic。
    pub fn find(&self, role: Role, name: &str) -> Option<Element> {
        let mut found = self.all(role);
        found.retain(|element| element.name() == Some(name));
        assert!(
            found.len() <= 1,
            "{} widgets with the role {role:?} are named {name:?}: tell them apart with `all`",
            found.len()
        );
        found.pop()
    }

    /// 当前活动窗口中指定角色的唯一控件。
    pub fn only(&self, role: Role) -> Element {
        let mut found = self.all(role);
        match found.len() {
            1 => found.remove(0),
            0 => panic!("no {role:?} is shown"),
            n => panic!(
                "{n} widgets with the role {role:?} are shown: {}",
                names(&found)
            ),
        }
    }

    /// 当前活动窗口中指定角色的全部控件。
    pub fn all(&self, role: Role) -> Vec<Element> {
        let i = self.active_index();
        let nodes = self.windows[i].ctx.accessibility().nodes.into_iter();
        nodes
            .filter(|(_, node)| node.role() == role)
            .map(|(id, node)| Element { id, node })
            .collect()
    }

    /// 当前活动窗口中拥有键盘焦点的控件。
    pub fn focused(&self) -> Option<Element> {
        let i = self.active_index();
        let tree = self.windows[i].ctx.accessibility();
        let mut nodes = tree.nodes.into_iter();
        let (id, node) = nodes.find(|(id, _)| *id == tree.focus)?;
        (node.role() != Role::Window).then_some(Element { id, node })
    }

    fn press_at_in(&mut self, key: Window, at: (f32, f32)) -> FrameOutput {
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        let input = &mut self.windows[index].ctx.input;
        input.pointer = Some(at);
        (input.pressed, input.down) = (true, true);
        self.frame_window(key)
    }

    fn release_at_in(&mut self, key: Window, at: (f32, f32)) -> FrameOutput {
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        let input = &mut self.windows[index].ctx.input;
        input.pointer = Some(at);
        (input.released, input.down) = (true, false);
        self.frame_window(key)
    }

    fn click_at_in(&mut self, key: Window, at: (f32, f32)) -> FrameOutput {
        self.press_at_in(key, at);
        self.release_at_in(key, at)
    }

    /// 在当前活动窗口内点击指定控件。
    pub fn click(&mut self, role: Role, name: &str) -> FrameOutput {
        let at = self.point(role, name);
        self.click_at(at)
    }

    /// 在当前活动窗口内双击指定控件（两次点击都落在开始时的窗口上）。
    pub fn double_click(&mut self, role: Role, name: &str) -> FrameOutput {
        let key = self.active;
        let at = self.point(role, name);
        self.click_at_in(key, at);
        self.click_at_in(key, at)
    }

    /// 在当前活动窗口内右键点击指定控件。
    pub fn secondary_click(&mut self, role: Role, name: &str) -> FrameOutput {
        let at = self.point(role, name);
        self.secondary_click_at(at)
    }

    /// 在当前活动窗口内左键点击指定坐标。
    pub fn click_at(&mut self, at: (f32, f32)) -> FrameOutput {
        let key = self.active;
        self.click_at_in(key, at)
    }

    /// 在当前活动窗口内右键点击指定坐标。
    pub fn secondary_click_at(&mut self, at: (f32, f32)) -> FrameOutput {
        let key = self.active;
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        let input = &mut self.windows[index].ctx.input;
        input.pointer = Some(at);
        input.secondary = true;
        self.frame_window(key)
    }

    /// 在当前活动窗口按下主键并保持。
    pub fn press_at(&mut self, at: (f32, f32)) -> FrameOutput {
        let key = self.active;
        self.press_at_in(key, at)
    }

    /// 在当前活动窗口释放主键。
    pub fn release_at(&mut self, at: (f32, f32)) -> FrameOutput {
        let key = self.active;
        self.release_at_in(key, at)
    }

    /// 在当前活动窗口移动指针。
    pub fn move_to(&mut self, at: (f32, f32)) -> FrameOutput {
        let key = self.active;
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        self.windows[index].ctx.input.pointer = Some(at);
        self.frame_window(key)
    }

    /// 在当前活动窗口拖拽。
    pub fn drag_at(&mut self, from: (f32, f32), to: (f32, f32)) -> FrameOutput {
        self.press_at(from);
        self.move_to(to);
        self.release_at(to)
    }

    /// 在当前活动窗口按下并释放。
    pub fn press(&mut self) -> FrameOutput {
        let key = self.active;
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        let input = &mut self.windows[index].ctx.input;
        (input.pressed, input.down) = (true, true);
        self.frame_window(key)
    }

    /// 在当前活动窗口释放主键。
    pub fn release(&mut self) -> FrameOutput {
        let key = self.active;
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        let input = &mut self.windows[index].ctx.input;
        (input.released, input.down) = (true, false);
        self.frame_window(key)
    }

    /// 在当前活动窗口按下单个键。
    pub fn key(&mut self, key: Key) -> FrameOutput {
        self.shortcut(Shortcut::new(key))
    }

    /// 在当前活动窗口发送快捷键。
    pub fn shortcut(&mut self, shortcut: Shortcut) -> FrameOutput {
        let key = self.active;
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        let input = &mut self.windows[index].ctx.input;
        let held = (input.shift, input.command);
        let mods = shortcut.mods;
        let command = Shortcut::command(shortcut.key).mods;
        input.shift |= mods.shift;
        input.command |= (command.cmd && mods.cmd) || (command.ctrl && mods.ctrl);
        input.push_shortcut(shortcut);
        if let KeyCode::Char(c) = shortcut.key
            && mods == Mods::default()
        {
            input.text.push(c);
        }
        let output = self.frame_window(key);
        // 快捷键可能关闭窗口（例如独立差异窗口的 Escape），此时无需恢复输入状态。
        if let Some(index) = self.index(key) {
            let input = &mut self.windows[index].ctx.input;
            (input.shift, input.command) = held;
        }
        output
    }

    /// 在当前活动窗口输入文本。
    pub fn type_text(&mut self, text: &str) -> FrameOutput {
        let key = self.active;
        let index = self
            .index(key)
            .unwrap_or_else(|| panic!("window {key:?} is not open"));
        let input = &mut self.windows[index].ctx.input;
        input.preedit.clear();
        input.preedit_cursor = None;
        input.text.push_str(text);
        self.frame_window(key)
    }

    /// 在当前活动窗口保持/释放 Shift（影响后续点击选区扩展）。
    pub fn hold_shift(&mut self, held: bool) {
        let index = self.active_index();
        self.windows[index].ctx.input.shift = held;
    }

    /// 在当前活动窗口保持/释放 Command 键。
    pub fn hold_command(&mut self, held: bool) {
        let index = self.active_index();
        self.windows[index].ctx.input.command = held;
    }
}
