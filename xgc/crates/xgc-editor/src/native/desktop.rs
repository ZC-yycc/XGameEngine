//! 正式入口。每个进程维护一份编辑状态、个人布局和共享设备。
mod bar;
mod camera;
mod game_display;
mod game_input;
mod panels;
mod playback;
mod shot;
use super::fonts;
use crate::{
    native,
    workspace::{Desktop, Dock, Kind, LayoutAction, LayoutFile, Workspace, MAIN},
    EditorState,
};
use bar::{Bar, Command};
use panels::{Document, Panel};
use playback::{Control, Playback};
pub use shot::shot;
use std::path::PathBuf;
use std::time::Instant;
use xgc_host::native::NativePluginTrust;
use xgc_render::GpuContext;
use xgc_ui::{
    draw::{Icon, Painter},
    native::{Application, Event, Frame, LogicalSize, Window, WindowEvent, WindowKey, Windows},
    text::Fonts,
    visual::{ControlPainter, Face, Look},
    WidgetId as Id, WidgetTree as Tree,
};

pub fn open(path: Option<PathBuf>, trust: NativePluginTrust<'_>) -> Result<(), String> {
    let state = match path {
        Some(path) => EditorState::open(path)?,
        None => EditorState::demo(),
    };
    let fonts = fonts::install(fonts::Sources::WithSystem)?;
    native::run(&mut Editor {
        state: Some(state),
        trust,
        view: None,
        fonts: &fonts,
        controls: ControlPainter::new(&fonts),
    })
}

struct Editor<'a> {
    state: Option<EditorState>,
    trust: NativePluginTrust<'a>,
    view: Option<View<'a>>,
    fonts: &'a Fonts,
    controls: ControlPainter<'a>,
}

struct View<'a> {
    workspace: Workspace<Panel>,
    doc: Document<'a>,
    desktop: Desktop,
    bar: Bar,
    file: LayoutFile,
    painter: Painter,
    return_scene: bool,
    focus_changed: bool,
}

impl<'a> View<'a> {
    fn start(
        windows: &mut Windows<'_, ()>,
        state: EditorState,
        trust: NativePluginTrust<'a>,
        fonts: &Fonts,
    ) -> Result<Self, String> {
        let file = LayoutFile::local()?;
        let (workspace, warning) = file.start(|_, _| Panel::default());
        let key = windows.open(
            Window::default_attributes()
                .with_title("XGC Editor")
                .with_inner_size(LogicalSize::new(1280., 720.))
                .with_min_inner_size(LogicalSize::new(720., 420.)),
        )?;
        let doc = Document::new(state, native::scene_gpu(windows.graphics().unwrap()), trust)?;
        let painter = Painter::new(doc.gpu.device());
        let tree = windows.tree(key).unwrap();
        let root = tree.root();
        let mut bar = Bar::mount(tree, &doc.state, warning)?;
        let desktop = Desktop::attach(windows, key, root, &workspace)?;
        bar.footer(windows.tree(key).unwrap())?;
        let mut view = Self {
            workspace,
            doc,
            desktop,
            bar,
            file,
            painter,
            return_scene: false,
            focus_changed: false,
        };
        view.refresh(windows, fonts)?;
        Ok(view)
    }
    fn refresh(&mut self, windows: &mut Windows<'_, ()>, fonts: &Fonts) -> Result<(), String> {
        self.doc.game.cancel();
        self.desktop
            .refresh(windows, &mut self.workspace, &mut |s, h| {
                fonts.measure(s, h)
            })
    }
    fn exit(&self, windows: &mut Windows<'_, ()>) {
        for id in self.workspace.windows() {
            if let Some(key) = self.desktop.key(id) {
                windows.close(key);
            }
        }
    }

    fn command(&mut self, windows: &mut Windows<'_, ()>, cmd: Command) -> Result<(), String> {
        self.bar.feedback = None;
        let main = self.desktop.key(MAIN).ok_or("The editor window closed.")?;
        match cmd {
            Command::Windows => self
                .desktop
                .dock_mut(MAIN)
                .unwrap()
                .toggle_windows(windows.tree(main).unwrap(), &self.workspace)?,
            Command::Layout(action) => {
                let message = self.desktop.layout_command(
                    windows,
                    &mut self.workspace,
                    &self.file,
                    action,
                    |_, _| Panel::default(),
                )?;
                self.bar.feedback = Some(Ok(message.into()));
            }
            Command::ZoomGame => {
                self.workspace
                    .toggle_zoom(self.workspace.primary(Kind::Game))?;
            }
            Command::Playback(control) => {
                self.doc.control(control)?;
                if control == Control::PlayStop {
                    let scene = self.workspace.primary(Kind::Scene);
                    let game = self.workspace.primary(Kind::Game);
                    if self.doc.state.is_playing() {
                        self.return_scene = self
                            .workspace
                            .owner(scene)
                            .and_then(|w| self.workspace.root(w))
                            .is_some_and(|n| n.visible().contains(&scene));
                        self.workspace.show(game)?;
                    } else if self.return_scene && self.workspace.open(scene) {
                        self.workspace.show(scene)?;
                    }
                }
            }
            Command::Save | Command::Undo | Command::Redo if self.doc.state.is_playing() => {
                return Err("Stop Play before editing the scene.".into());
            }
            Command::Undo | Command::Redo => {
                let changed = if matches!(cmd, Command::Undo) {
                    self.doc.state.undo()?
                } else {
                    self.doc.state.redo()?
                };
                if changed {
                    self.doc.changed();
                }
            }
            Command::Save => {
                self.doc.state.save()?;
                self.bar.feedback = Some(Ok("Scene saved".into()));
            }
            Command::Stay | Command::Discard => {}
        }
        Ok(())
    }

    fn input(
        &mut self,
        windows: &mut Windows<'_, ()>,
        key: WindowKey,
        fonts: &Fonts,
    ) -> Result<(), String> {
        let Some(id) = self.desktop.id(key) else {
            return Ok(());
        };
        let tree = windows.tree(key).ok_or("Window unavailable.")?;
        let result = self.doc.input(
            tree,
            self.desktop.dock(id).unwrap(),
            &mut self.workspace,
            fonts,
        );
        let mut refresh = !matches!(result, Ok(false));
        if refresh {
            self.bar.feedback = result.err().map(Err);
            self.bar.closing = false;
        }
        // 检索框在同一批输入内需要由 Dock 排版，其他命令等停靠操作完成再执行。
        let command = self.bar.take();
        if let Some(Command::Windows) = command {
            if let Err(err) = self.command(windows, Command::Windows) {
                self.bar.feedback = Some(Err(err));
            }
        }
        self.desktop.input(
            windows,
            &mut self.workspace,
            key,
            &mut |s, h| fonts.measure(s, h),
            |_, _| true,
        )?;
        if let Some(cmd) = command.filter(|cmd| !matches!(cmd, Command::Windows)) {
            if self.bar.closing && matches!(cmd, Command::Discard) {
                self.exit(windows);
                return Ok(());
            }
            self.bar.closing = false;
            if let Err(err) = self.command(windows, cmd) {
                self.bar.feedback = Some(Err(err));
            }
            refresh = true;
        }
        if refresh {
            self.refresh(windows, fonts)?;
        }
        let start = self.doc.state.is_playing()
            && !self.doc.state.is_paused()
            && matches!(
                command,
                Some(Command::Playback(Control::PlayStop | Control::PauseResume))
            );
        if self.doc.state.is_playing() || matches!(command, Some(Command::Playback(_))) {
            self.sync_game(windows, start);
        }
        Ok(())
    }
}

impl Application for Editor<'_> {
    type Message = ();
    fn event(&mut self, windows: &mut Windows<'_, ()>, event: Event<()>) -> Result<(), String> {
        if let Event::Started = event {
            let state = self.state.take().ok_or("The editor is already running.")?;
            self.view = Some(View::start(windows, state, self.trust, self.fonts)?);
            return Ok(());
        }
        let Some(view) = self.view.as_mut() else {
            return Ok(());
        };
        match event {
            Event::Input(key) => view.input(windows, key, self.fonts)?,
            Event::Window(key, event) => {
                let Some(id) = view.desktop.id(key) else {
                    return Ok(());
                };
                match event {
                    WindowEvent::Focused(false) | WindowEvent::Destroyed => {
                        if view.workspace.owner(view.workspace.primary(Kind::Game)) == Some(id) {
                            view.doc.game.cancel();
                        }
                        if view.doc.playback.input.owner == Some(id) {
                            view.doc.playback.input.release();
                            view.focus_changed = true;
                        }
                    }
                    WindowEvent::CloseRequested if id != MAIN => {
                        view.workspace.recall(id)?;
                        view.refresh(windows, self.fonts)?;
                    }
                    WindowEvent::CloseRequested if view.doc.state.is_dirty() => {
                        if view.doc.state.is_playing() {
                            view.command(windows, Command::Playback(Control::PlayStop))?;
                        }
                        view.bar.closing = true;
                        view.refresh(windows, self.fonts)?;
                    }
                    WindowEvent::CloseRequested => view.exit(windows),
                    WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_) => {
                        view.refresh(windows, self.fonts)?
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn route_input(
        &mut self,
        key: WindowKey,
        tree: &mut Tree,
        input: xgc_ui::native::ViewInput,
    ) -> bool {
        self.view
            .as_mut()
            .is_some_and(|v| v.route(key, tree, input))
    }

    fn update(
        &mut self,
        windows: &mut Windows<'_, ()>,
        now: Instant,
    ) -> Result<Option<Instant>, String> {
        let Some(view) = self.view.as_mut().filter(|v| v.doc.state.is_playing()) else {
            return Ok(None);
        };
        view.sync_game(windows, false);
        if std::mem::take(&mut view.focus_changed) {
            windows.redraw(view.desktop.key(MAIN).unwrap());
        }
        let (deadline, changed) = view.doc.update(now, &mut view.bar.feedback);
        if changed {
            for id in view.workspace.windows() {
                if let Some(key) = view.desktop.key(id) {
                    windows.redraw(key);
                }
            }
        }
        Ok(deadline)
    }

    fn draw(&mut self, mut frame: Frame<'_>) -> Result<(), String> {
        let view = self.view.as_mut().unwrap();
        let id = view
            .desktop
            .id(frame.key)
            .ok_or("The panel window is unavailable.")?;
        let dock = view.desktop.dock(id).unwrap();
        view.doc.prepare(
            frame.tree,
            dock,
            &mut view.workspace,
            self.fonts,
            (id == MAIN).then_some(&mut view.bar),
            &view.painter,
        )?;
        let mut list = view.doc.draw(
            &mut self.controls,
            frame.tree,
            dock,
            &view.workspace,
            (id == MAIN).then_some(&view.bar),
            &view.painter,
        )?;
        if let Some(hint) = view.desktop.hint(id) {
            hint.paint(frame.tree, &mut list);
        }
        frame.paint(&mut view.painter, &list)?;
        Ok(())
    }
}
