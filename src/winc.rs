mod protocol;

use crate::{
    camera::Camera,
    model,
    renderer::{GpuModel, Renderer},
};
use protocol::{error, render, Frame, View};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{
        mpsc::{self, Sender},
        Arc, Weak,
    },
    thread,
};

#[derive(Default)]
struct Page {
    path: Arc<PathBuf>,
    model: Option<Arc<GpuModel>>,
    view: View,
    pending: Option<(u64, Arc<Frame>)>,
}

impl Page {
    fn request(&mut self, tab: u64, id: u64, params: Value, jobs: &Sender<Job>) -> io::Result<()> {
        let Some(model) = self.model.as_ref() else {
            return error(id, -32603, "模型尚未加载");
        };
        let Ok(mut frame) = serde_json::from_value::<Frame>(params) else {
            return error(id, -32602, "缺少画布参数");
        };
        if !(1..=8192).contains(&frame.width)
            || !(1..=8192).contains(&frame.height)
            || frame.width * frame.height > 16 << 20
            || frame.scale <= 0.0
        {
            return error(id, -32602, "画布尺寸无效");
        }
        if self.pending.is_some() {
            return error(id, -32603, "画布忙");
        }
        self.view.apply(&frame);
        frame.adjust_for_input(tab)?;
        let frame = Arc::new(frame);
        let job = Job::Draw {
            tab,
            frame: Arc::downgrade(&frame),
            model: Arc::clone(model),
            camera: self.view.camera,
        };
        if jobs.send(job).is_err() {
            return error(id, -32603, "渲染线程已退出");
        }
        self.pending = Some((id, frame));
        Ok(())
    }

    fn cancel(&mut self) -> io::Result<()> {
        if let Some((id, _)) = self.pending.take() {
            error(id, -32800, "已取消")?;
        }
        Ok(())
    }
}

enum Message {
    Host(Value),
    Loaded(u64, Weak<PathBuf>, Result<GpuModel, String>),
    Drawn(u64, Weak<Frame>, Result<Vec<u8>, String>),
    Exit,
}

enum Job {
    Upload {
        tab: u64,
        path: Weak<PathBuf>,
        model: model::Model,
    },
    Draw {
        tab: u64,
        frame: Weak<Frame>,
        model: Arc<GpuModel>,
        camera: Camera,
    },
}

fn gpu_worker(messages: Sender<Message>) -> Sender<Job> {
    let (jobs, queue) = mpsc::channel();
    thread::spawn(move || {
        // 没有有效模型时无需启动 GPU 驱动，首次上传后各标签共用渲染器。
        let mut renderer = None;
        for job in queue {
            if matches!(&job, Job::Upload { path, .. } if path.strong_count() == 0) {
                continue;
            }
            let renderer =
                renderer.get_or_insert_with(|| Renderer::new(&wgpu::Instance::default(), None));
            let device = renderer.as_mut().map_err(|reason| reason.clone());
            let message = match job {
                Job::Upload { tab, path, model } => {
                    let uploaded = device.and_then(|gpu| gpu.upload(&model));
                    Message::Loaded(tab, path, uploaded)
                }
                Job::Draw {
                    tab,
                    frame,
                    model,
                    camera,
                } => {
                    let Some(request) = frame.upgrade() else {
                        continue;
                    };
                    let pixels = device.and_then(|gpu| {
                        gpu.render(&model, &camera, request.width as u32, request.height as u32)
                    });
                    Message::Drawn(tab, frame, pixels)
                }
            };
            if messages.send(message).is_err() {
                break;
            }
        }
    });
    jobs
}

struct Load {
    tab: u64,
    path: Weak<PathBuf>,
}

fn loader(jobs: Sender<Job>, messages: Sender<Message>) -> Sender<Load> {
    let (requests, queue) = mpsc::channel::<Load>();
    thread::spawn(move || {
        for Load { tab, path } in queue {
            let Some(file) = path.upgrade() else { continue };
            let result = model::load(&file);
            drop(file);
            match result {
                Ok(model) => {
                    if jobs.send(Job::Upload { tab, path, model }).is_err() {
                        break;
                    }
                }
                Err(reason) => {
                    if messages
                        .send(Message::Loaded(tab, path, Err(reason)))
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
    requests
}

struct Plugin {
    pages: HashMap<u64, Page>,
    loads: Sender<Load>,
    jobs: Sender<Job>,
}

impl Plugin {
    fn close(&mut self, tab: u64) -> io::Result<()> {
        if let Some(mut page) = self.pages.remove(&tab) {
            page.cancel()?;
        }
        Ok(())
    }

    fn open(&mut self, tab: u64, params: &Value) -> io::Result<()> {
        self.close(tab)?;
        let Some(path) = params["path"]
            .as_str()
            .filter(|_| params["remote"].is_null())
        else {
            return render(
                tab,
                json!({"type":"text","text":"仅支持本地模型，请先下载文件。"}),
            );
        };
        let page = Page {
            path: Arc::new(path.into()),
            ..Page::default()
        };
        self.loads
            .send(Load {
                tab,
                path: Arc::downgrade(&page.path),
            })
            .map_err(|_| io::Error::other("模型加载线程已退出"))?;
        self.pages.insert(tab, page);
        render(tab, json!({"type":"text","text":"正在加载 3D 模型…"}))
    }

    fn host(&mut self, mut input: Value) -> io::Result<()> {
        let params = input["params"].take();
        let Some(method) = input["method"].as_str() else {
            return Ok(());
        };
        // 只有画布帧使用请求/响应。未知请求可能没有页面参数，须先应答。
        if let Some(id) = input.get("id") {
            if method != "winc/canvasFrame" {
                return error(id, -32601, "未知请求方法");
            }
        }
        if method == "$/cancelRequest" {
            for page in self.pages.values_mut() {
                if page
                    .pending
                    .as_ref()
                    .is_some_and(|(id, _)| params["id"] == *id)
                {
                    page.cancel()?;
                }
            }
            return Ok(());
        }
        let Some(tab) = params["tab"].as_u64() else {
            return Ok(());
        };
        if params["page"] != "model" {
            return Ok(());
        }
        match method {
            "winc/pageOpened" => self.open(tab, &params),
            "winc/pageClosed" => self.close(tab),
            "winc/canvasFrame" => {
                let Some(id) = input["id"].as_u64() else {
                    return Ok(());
                };
                let Some(page) = self.pages.get_mut(&tab) else {
                    return error(id, -32602, "标签已关闭");
                };
                page.request(tab, id, params, &self.jobs)
            }
            _ => Ok(()),
        }
    }

    fn loaded(
        &mut self,
        tab: u64,
        path: Weak<PathBuf>,
        result: Result<GpuModel, String>,
    ) -> io::Result<()> {
        let Some(page) = self
            .pages
            .get_mut(&tab)
            .filter(|page| path.ptr_eq(&Arc::downgrade(&page.path)))
        else {
            return Ok(());
        };
        let node = match result {
            Ok(model) => {
                page.model = Some(Arc::new(model));
                json!({
                    "type":"canvas", "version":1, "id":"viewport", "formats":["rgbaFile"],
                    "label":"3D 模型，左键旋转，右键平移，滚轮缩放，双击复位"
                })
            }
            Err(reason) => json!({"type":"text", "text":format!("模型加载失败：{reason}")}),
        };
        render(tab, node)
    }

    fn drawn(
        &mut self,
        tab: u64,
        request: Weak<Frame>,
        result: Result<Vec<u8>, String>,
    ) -> io::Result<()> {
        let Some((id, frame)) = self.pages.get_mut(&tab).and_then(|page| {
            page.pending
                .take_if(|(_, frame)| request.ptr_eq(&Arc::downgrade(frame)))
        }) else {
            return Ok(());
        };
        match result {
            Ok(bytes) => frame.reply(id, bytes),
            Err(reason) => error(id, -32603, &reason),
        }
    }
}

pub fn run() -> io::Result<()> {
    let (sender, receiver) = mpsc::channel();
    let jobs = gpu_worker(sender.clone());
    let mut plugin = Plugin {
        pages: HashMap::new(),
        loads: loader(jobs.clone(), sender.clone()),
        jobs,
    };
    thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(message) = protocol::receive(&mut input) {
            if message["method"] == "winc/exit" || sender.send(Message::Host(message)).is_err() {
                break;
            }
        }
        let _ = sender.send(Message::Exit);
    });
    for message in receiver {
        match message {
            Message::Host(input) => plugin.host(input)?,
            Message::Loaded(tab, path, result) => plugin.loaded(tab, path, result)?,
            Message::Drawn(tab, frame, result) => plugin.drawn(tab, frame, result)?,
            Message::Exit => break,
        }
    }
    Ok(())
}
