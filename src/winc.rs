mod protocol;

use crate::{
    camera::Camera,
    model,
    renderer::{GpuModel, Renderer},
};
use protocol::{error, render, Frame, Snapshot, View};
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
    read_id: Option<u64>,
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
    Parsed(u64, Weak<PathBuf>, model::Model),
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
    snapshot: Option<Snapshot>,
}

fn loader(messages: Sender<Message>) -> Sender<Load> {
    let (requests, queue) = mpsc::channel::<Load>();
    thread::spawn(move || {
        for request in queue {
            let Load {
                tab,
                path,
                snapshot,
            } = request;
            let Some(file) = path.upgrade() else { continue };
            let result = match snapshot {
                Some(snapshot) => model::load_from(&file, &snapshot.path, Some(snapshot.bytes)),
                None => model::load(&file),
            };
            drop(file);
            let message = match result {
                Ok(model) => Message::Parsed(tab, path, model),
                Err(reason) => Message::Loaded(tab, path, Err(reason)),
            };
            if messages.send(message).is_err() {
                break;
            }
        }
    });
    requests
}

struct Plugin {
    pages: HashMap<u64, Page>,
    animated_progress: bool,
    next_read_id: u64,
    loads: Sender<Load>,
    jobs: Sender<Job>,
}

impl Plugin {
    fn progress(&self, tab: u64, text: &str) -> io::Result<()> {
        // 旧版协议只接受数值进度，无法确定比例时显示阶段文字。
        let node = if self.animated_progress {
            json!({"type":"progress", "kind":"bar", "value":null, "text":text})
        } else {
            json!({"type":"text", "text":text})
        };
        render(tab, node)
    }

    fn load(&self, tab: u64, snapshot: Option<Snapshot>) -> io::Result<()> {
        let Some(page) = self.pages.get(&tab) else {
            return Ok(());
        };
        self.loads
            .send(Load {
                tab,
                path: Arc::downgrade(&page.path),
                snapshot,
            })
            .map_err(|_| io::Error::other("模型加载线程已退出"))?;
        self.progress(tab, "正在解析 3D 模型…")
    }

    fn close(&mut self, tab: u64) -> io::Result<()> {
        if let Some(mut page) = self.pages.remove(&tab) {
            if let Some(id) = page.read_id {
                protocol::cancel_read(id)?;
            }
            page.cancel()?;
        }
        Ok(())
    }

    fn open(&mut self, tab: u64, params: &Value) -> io::Result<()> {
        self.close(tab)?;
        let remote = &params["remote"];
        let path = if remote.is_null() {
            params["path"].as_str()
        } else {
            remote["path"].as_str()
        };
        let Some(path) = path.filter(|path| !path.is_empty()) else {
            return render(tab, json!({"type":"text","text":"缺少模型文件路径"}));
        };
        let read_id = if remote.is_null() {
            None
        } else {
            self.next_read_id += 1;
            Some(self.next_read_id)
        };
        let page = Page {
            path: Arc::new(path.into()),
            read_id,
            ..Page::default()
        };
        self.pages.insert(tab, page);
        if let Some(id) = read_id {
            protocol::read_remote(id, tab, remote)?;
            self.progress(tab, "正在下载远程模型…")
        } else {
            self.load(tab, None)
        }
    }

    fn read_reply(&mut self, id: u64, reply: &Value) -> io::Result<()> {
        // 同一标签重开后只接受新请求的快照。
        let Some((&tab, page)) = self
            .pages
            .iter_mut()
            .find(|(_, page)| page.read_id == Some(id))
        else {
            return Ok(());
        };
        page.read_id = None;
        match Snapshot::from_reply(reply) {
            Ok(snapshot) => self.load(tab, Some(snapshot)),
            Err(reason) => render(tab, json!({"type":"text", "text":reason})),
        }
    }

    fn host(&mut self, mut input: Value) -> io::Result<()> {
        let params = input["params"].take();
        let Some(method) = input["method"].as_str() else {
            if let Some(id) = input["id"].as_u64() {
                return self.read_reply(id, &input);
            }
            return Ok(());
        };
        // 宿主发来的请求只有画布帧。未知请求可能没有页面参数，须先应答。
        if let Some(id) = input.get("id") {
            if method != "winc/canvasFrame" {
                return error(id, -32601, "未知请求方法");
            }
        }
        if method == "winc/initialize" {
            self.animated_progress = params["capabilities"]["nodeProperties"]["progress"]
                .as_array()
                .is_some_and(|fields| fields.iter().any(|field| field == "kind"));
            return Ok(());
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

    fn current_page(&mut self, tab: u64, path: &Weak<PathBuf>) -> Option<&mut Page> {
        self.pages
            .get_mut(&tab)
            .filter(|page| path.ptr_eq(&Arc::downgrade(&page.path)))
    }

    fn parsed(&mut self, tab: u64, path: Weak<PathBuf>, model: model::Model) -> io::Result<()> {
        if self.current_page(tab, &path).is_none() {
            return Ok(());
        }
        self.jobs
            .send(Job::Upload { tab, path, model })
            .map_err(|_| io::Error::other("渲染线程已退出"))?;
        self.progress(tab, "正在准备渲染…")
    }

    fn loaded(
        &mut self,
        tab: u64,
        path: Weak<PathBuf>,
        result: Result<GpuModel, String>,
    ) -> io::Result<()> {
        let Some(page) = self.current_page(tab, &path) else {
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
        animated_progress: true,
        next_read_id: 0,
        loads: loader(sender.clone()),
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
            Message::Parsed(tab, path, model) => plugin.parsed(tab, path, model)?,
            Message::Loaded(tab, path, result) => plugin.loaded(tab, path, result)?,
            Message::Drawn(tab, frame, result) => plugin.drawn(tab, frame, result)?,
            Message::Exit => break,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_same_file_discards_previous_parse_before_upload() {
        let (jobs, queue) = mpsc::channel();
        let previous = Arc::new(PathBuf::from("cube.obj"));
        let reopened = Page {
            path: Arc::new(PathBuf::from("cube.obj")),
            ..Page::default()
        };
        let mut plugin = Plugin {
            pages: HashMap::from([(7, reopened)]),
            animated_progress: true,
            next_read_id: 0,
            loads: mpsc::channel().0,
            jobs,
        };
        plugin
            .parsed(7, Arc::downgrade(&previous), model::demo())
            .unwrap();
        assert!(queue.try_recv().is_err());
    }

    #[test]
    fn remote_reply_only_loads_the_current_request_once() {
        let (loads, queue) = mpsc::channel();
        let page = Page {
            path: Arc::new("/模型/dragon idle.glb".into()),
            read_id: Some(2),
            ..Page::default()
        };
        let mut plugin = Plugin {
            pages: HashMap::from([(7, page)]),
            animated_progress: true,
            next_read_id: 2,
            loads,
            jobs: mpsc::channel().0,
        };
        let snapshot = std::env::temp_dir().join("winc-view-test");
        let reply = |id| {
            json!({"id":id, "result":{"content":{
                "path":snapshot, "remote":null, "bytes":123, "token":9
            }}})
        };
        plugin.host(reply(1)).unwrap();
        assert!(queue.try_recv().is_err());
        plugin.host(reply(2)).unwrap();
        let load = queue.try_recv().unwrap();
        assert_eq!(load.tab, 7);
        assert_eq!(load.path.upgrade().unwrap(), plugin.pages[&7].path);
        let content = load.snapshot.unwrap();
        assert_eq!(content.path, snapshot);
        assert_eq!(content.bytes, 123);
        plugin.host(reply(2)).unwrap();
        assert!(queue.try_recv().is_err());
    }
}
