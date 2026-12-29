use crate::{
    camera::Camera,
    model::{self, Model},
    renderer::{GpuModel, Renderer},
};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};
use tao::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, Event, MouseButton, MouseScrollDelta, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    keyboard::{KeyCode, ModifiersState},
    window::{Window, WindowBuilder},
};

const OPEN_SHORTCUT: &str = if cfg!(target_os = "macos") {
    "Cmd+O"
} else {
    "Ctrl+O"
};

// Linux 文件选择器将扩展名转成区分大小写的 glob，与 Winc 的 opens 保持一致。
#[cfg(target_os = "linux")]
const MODEL_EXTENSIONS: &[&str] = &[
    "obj", "obJ", "oBj", "oBJ", "Obj", "ObJ", "OBj", "OBJ", "stl", "stL", "sTl", "sTL", "Stl",
    "StL", "STl", "STL", "glb", "glB", "gLb", "gLB", "Glb", "GlB", "GLb", "GLB",
];
#[cfg(not(target_os = "linux"))]
const MODEL_EXTENSIONS: &[&str] = &["obj", "stl", "glb"];

struct LoadedModel {
    request: u64,
    path: PathBuf,
    result: Result<Model, String>,
}

struct Preview {
    surface: wgpu::Surface<'static>,
    window: Arc<Window>,
    renderer: Renderer,
    model: GpuModel,
    camera: Camera,
    size: PhysicalSize<u32>,
    status: String,
    render_failed: bool,
    files: mpsc::Sender<(u64, PathBuf)>,
    request: u64,
    modifiers: ModifiersState,
    cursor: Option<PhysicalPosition<f64>>,
    drag: Option<MouseButton>,
    last_click: Option<(Instant, PhysicalPosition<f64>)>,
}

impl Preview {
    fn set_title(&self, status: &str) {
        self.window.set_title(&format!(
            "Winc 3D · {status} · {OPEN_SHORTCUT} 打开 · 左键旋转 · 右键/中键平移 · 滚轮缩放 · R/Home/双击复位"
        ));
    }

    fn set_status(&mut self, status: String) {
        self.status = status;
        self.set_title(&self.status);
    }

    fn open(&mut self, path: PathBuf) {
        self.request += 1;
        let name = file_name(&path).into_owned();
        self.set_status(format!("正在加载 {name}"));
        if self.files.send((self.request, path)).is_err() {
            self.set_status(format!("加载失败 · {name} · 文件读取线程已退出"));
        }
    }

    fn choose_file(&mut self) {
        let path = rfd::FileDialog::new()
            .set_parent(self.window.as_ref())
            .set_title("打开 3D 模型")
            .add_filter("3D 模型", MODEL_EXTENSIONS)
            .pick_file();
        if let Some(path) = path {
            self.open(path);
        }
    }

    fn loaded(&mut self, loaded: LoadedModel) {
        if loaded.request != self.request {
            return;
        }
        let name = file_name(&loaded.path);
        let result = loaded.result.and_then(|model| {
            let gpu = self.renderer.upload(&model)?;
            Ok((gpu, model_title(&name, &model)))
        });
        match result {
            Ok((model, title)) => {
                self.model = model;
                self.set_status(title);
                self.reset();
            }
            Err(error) => self.set_status(format!("加载失败 · {name} · {error}")),
        }
    }

    fn draw(&mut self) {
        if self.size.width == 0 || self.size.height == 0 {
            return;
        }
        match self.renderer.present(
            &self.surface,
            &self.model,
            &self.camera,
            self.size.width,
            self.size.height,
        ) {
            Ok(()) if self.render_failed => {
                self.render_failed = false;
                self.set_title(&self.status);
            }
            Ok(()) => {}
            Err(error) => {
                self.render_failed = true;
                self.set_title(&format!("绘制失败 · {} · {error}", self.status));
            }
        }
    }

    fn reset(&mut self) {
        self.camera.reset();
        self.window.request_redraw();
    }

    fn nearby(&self, first: PhysicalPosition<f64>, second: PhysicalPosition<f64>) -> bool {
        (first.x - second.x).hypot(first.y - second.y) <= 5.0 * self.window.scale_factor()
    }

    fn cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        if self
            .last_click
            .is_some_and(|(_, previous)| !self.nearby(position, previous))
        {
            self.last_click = None;
        }
        if let (Some(button), Some(previous)) = (self.drag, self.cursor.replace(position)) {
            let span = f64::from(self.size.width.min(self.size.height).max(1));
            let dx = ((position.x - previous.x) / span) as f32;
            let dy = ((position.y - previous.y) / span) as f32;
            if dx != 0.0 || dy != 0.0 {
                if button == MouseButton::Left {
                    self.camera.rotate(dx, dy);
                } else {
                    self.camera.pan(dx, dy);
                }
                self.window.request_redraw();
            }
        }
    }

    fn mouse_input(&mut self, button: MouseButton, state: ElementState) {
        if state == ElementState::Released {
            if self.drag == Some(button) {
                self.drag = None;
            }
            return;
        }
        if matches!(
            button,
            MouseButton::Left | MouseButton::Right | MouseButton::Middle
        ) {
            self.drag = Some(button);
        }
        if button != MouseButton::Left {
            self.last_click = None;
            return;
        }
        let Some(position) = self.cursor else {
            return;
        };
        let now = Instant::now();
        if self.last_click.is_some_and(|(when, previous)| {
            now.duration_since(when) <= Duration::from_millis(500)
                && self.nearby(position, previous)
        }) {
            self.last_click = None;
            self.reset();
        } else {
            self.last_click = Some((now, position));
        }
    }

    fn scroll(&mut self, delta: MouseScrollDelta) {
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, vertical) => vertical,
            MouseScrollDelta::PixelDelta(position) => {
                (position.y / self.window.scale_factor() / 40.0) as f32
            }
            _ => return,
        };
        if lines.is_finite() && lines != 0.0 {
            self.camera.zoom(1.12_f32.powf(lines.clamp(-8.0, 8.0)));
            self.window.request_redraw();
        }
    }
}

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

fn model_title(name: &str, model: &Model) -> String {
    let triangles: usize = model.meshes.iter().map(|mesh| mesh.indices.len() / 3).sum();
    format!("{name} · {triangles} 个三角面")
}

pub fn run(path: Option<PathBuf>) -> Result<(), String> {
    let events = EventLoopBuilder::<LoadedModel>::with_user_event().build();
    let window = Arc::new(
        WindowBuilder::new()
            .with_title("Winc 3D")
            .with_inner_size(LogicalSize::new(1040, 720))
            .with_min_inner_size(LogicalSize::new(420, 320))
            .build(&events)
            .map_err(|error| format!("无法创建预览窗口：{error}"))?,
    );
    let instance = wgpu::Instance::default();
    let surface = instance
        .create_surface(Arc::clone(&window))
        .map_err(|error| format!("无法创建预览画布：{error}"))?;
    let renderer = Renderer::new(&instance, Some(&surface))?;
    let demo = model::demo();
    let model = renderer.upload(&demo)?;
    let (files, incoming) = mpsc::channel::<(u64, PathBuf)>();
    let proxy = events.create_proxy();
    thread::Builder::new()
        .name("winc-3d-model-loader".into())
        .spawn(move || {
            while let Ok(first) = incoming.recv() {
                let (request, path) = incoming.try_iter().last().unwrap_or(first);
                let result = model::load(&path);
                if proxy
                    .send_event(LoadedModel {
                        request,
                        path,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .map_err(|error| format!("无法启动文件读取线程：{error}"))?;
    let mut preview = Preview {
        size: window.inner_size(),
        surface,
        window,
        renderer,
        model,
        camera: Camera::default(),
        status: model_title("示例模型", &demo),
        render_failed: false,
        files,
        request: 0,
        modifiers: ModifiersState::empty(),
        cursor: None,
        drag: None,
        last_click: None,
    };
    if let Some(path) = path {
        preview.open(path);
    } else {
        preview.set_title(&preview.status);
    }
    preview.window.request_redraw();

    events.run(move |event, _, flow| match event {
        Event::NewEvents(StartCause::Init) => *flow = ControlFlow::Wait,
        Event::UserEvent(loaded) => preview.loaded(loaded),
        Event::RedrawRequested(window_id) if window_id == preview.window.id() => {
            preview.draw();
        }
        Event::WindowEvent {
            event, window_id, ..
        } if window_id == preview.window.id() => match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => *flow = ControlFlow::Exit,
            WindowEvent::Resized(size) => {
                preview.size = size;
                preview.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { new_inner_size, .. } => {
                preview.size = *new_inner_size;
                preview.window.request_redraw();
            }
            WindowEvent::DroppedFile(path) => preview.open(path),
            WindowEvent::ModifiersChanged(modifiers) => preview.modifiers = modifiers,
            WindowEvent::Focused(false) => {
                preview.modifiers = ModifiersState::empty();
                preview.cursor = None;
                preview.drag = None;
                preview.last_click = None;
            }
            WindowEvent::CursorLeft { .. } => {
                preview.cursor = None;
                preview.last_click = None;
            }
            WindowEvent::CursorMoved { position, .. } => preview.cursor_moved(position),
            WindowEvent::MouseInput { state, button, .. } => preview.mouse_input(button, state),
            WindowEvent::MouseWheel { delta, .. } => preview.scroll(delta),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state == ElementState::Pressed && !event.repeat => {
                match event.physical_key {
                    KeyCode::KeyO
                        if preview.modifiers.control_key()
                            || (cfg!(target_os = "macos") && preview.modifiers.super_key()) =>
                    {
                        preview.choose_file();
                    }
                    KeyCode::KeyR | KeyCode::Home => preview.reset(),
                    _ => {}
                }
            }
            _ => {}
        },
        _ => {}
    });
}

#[test]
fn model_filters_cover_all_extension_cases() {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../plugins/winc-3d/plugin.json")).unwrap();
    let opens = manifest["contributes"]["pages"][0]["opens"]
        .as_array()
        .unwrap();
    for ext in ["obj", "stl", "glb"] {
        for mask in 0..8 {
            let mut variant = ext.to_string();
            for i in 0..3 {
                if mask & (1 << i) != 0 {
                    variant[i..=i].make_ascii_uppercase();
                }
            }
            assert!(
                opens.contains(&serde_json::json!(format!("*.{variant}"))),
                "{variant}"
            );
            #[cfg(target_os = "linux")]
            assert!(MODEL_EXTENSIONS.contains(&variant.as_str()), "{variant}");
        }
    }
}
