use crate::camera::Camera;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::OpenOptions,
    io::{self, BufRead, Write},
    path::PathBuf,
};

pub fn receive(reader: &mut impl BufRead) -> io::Result<Value> {
    let mut length = None;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("Content-Length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let length = length
        .filter(|size| *size <= 16 << 20)
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

fn send(message: Value) -> io::Result<()> {
    let body = message.to_string();
    let mut output = io::stdout().lock();
    write!(output, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    output.flush()
}

pub fn render(tab: u64, node: Value) -> io::Result<()> {
    send(
        json!({"jsonrpc": "2.0", "method": "winc/render", "params": {
            "page": "model", "tab": tab, "nodes": [node]
        }}),
    )
}

pub fn error(id: impl serde::Serialize, code: i32, message: &str) -> io::Result<()> {
    send(json!({"jsonrpc":"2.0", "id":id, "error":{"code":code, "message":message}}))
}

pub fn read_remote(id: u64, tab: u64, remote: &Value) -> io::Result<()> {
    send(
        json!({"jsonrpc":"2.0", "id":id, "method":"winc/readFile", "params":{
            "tab":tab, "remote":remote, "staged":true
        }}),
    )
}

pub fn cancel_read(id: u64) -> io::Result<()> {
    send(json!({"jsonrpc":"2.0", "method":"$/cancelRequest", "params":{"id":id}}))
}

#[derive(Deserialize)]
pub struct Snapshot {
    pub path: PathBuf,
    pub bytes: u64,
}

impl Snapshot {
    pub fn from_reply(reply: &Value) -> Result<Self, String> {
        if let Some(error) = reply.get("error") {
            let reason = error["message"].as_str().unwrap_or("Winc 未能读取文件");
            return Err(format!("读取远程模型失败：{reason}"));
        }
        let content = &reply["result"]["content"];
        let snapshot = Self::deserialize(content).map_err(|_| "Winc 未提供有效的远程模型快照")?;
        if !content["remote"].is_null() || !snapshot.path.is_absolute() {
            return Err("Winc 返回的模型快照路径无效".into());
        }
        Ok(snapshot)
    }
}

#[derive(Deserialize)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub scale: f64,
    events: Vec<Input>,
    target: Target,
}

#[derive(Deserialize)]
struct Target {
    path: PathBuf,
    token: u64,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Input {
    Down {
        x: f32,
        y: f32,
        button: String,
        clicks: u32,
    },
    Move {
        x: f32,
        y: f32,
    },
    Up,
    Cancel,
    Wheel {
        dy: f32,
    },
    Pinch {
        factor: f32,
    },
    Key {
        key: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Default)]
pub struct View {
    pub camera: Camera,
    drag: Option<Drag>,
}

struct Drag {
    last_x: f32,
    last_y: f32,
    rotate: bool,
}

impl View {
    pub fn apply(&mut self, frame: &Frame) {
        let unit = frame.scale as f32 / frame.width.min(frame.height) as f32;
        for event in &frame.events {
            match event {
                Input::Down {
                    x,
                    y,
                    button,
                    clicks,
                } => {
                    if *clicks == 2 {
                        self.camera.reset();
                    }
                    self.drag = Some(Drag {
                        last_x: *x,
                        last_y: *y,
                        rotate: button == "left",
                    });
                }
                Input::Move { x, y } => {
                    if let Some(drag) = &mut self.drag {
                        let dx = (x - drag.last_x) * unit;
                        let dy = (y - drag.last_y) * unit;
                        if drag.rotate {
                            self.camera.rotate(dx, dy);
                        } else {
                            self.camera.pan(dx, dy);
                        }
                        drag.last_x = *x;
                        drag.last_y = *y;
                    }
                }
                Input::Up | Input::Cancel => self.drag = None,
                Input::Wheel { dy } => self.camera.zoom((-dy * 0.002).clamp(-1.0, 1.0).exp()),
                Input::Pinch { factor } => self.camera.zoom(*factor),
                Input::Key { key } if key.eq_ignore_ascii_case("r") || key == "Home" => {
                    self.camera.reset()
                }
                _ => {}
            }
        }
    }
}

impl Frame {
    pub fn adjust_for_input(&mut self, tab: u64) -> io::Result<()> {
        let action = self.events.last();
        let longest = self.width.max(self.height);
        if longest <= 900
            || !matches!(
                action,
                Some(
                    Input::Down { .. }
                        | Input::Move { .. }
                        | Input::Wheel { .. }
                        | Input::Pinch { .. }
                )
            )
        {
            return Ok(());
        }
        let ratio = 900.0 / longest as f64;
        self.width = (self.width as f64 * ratio).round().max(1.0) as usize;
        self.height = (self.height as f64 * ratio).round().max(1.0) as usize;
        self.scale *= ratio;
        if matches!(action, Some(Input::Wheel { .. } | Input::Pinch { .. })) {
            send(
                json!({"jsonrpc":"2.0", "method":"winc/redrawCanvas", "params":{
                    "page":"model", "tab":tab, "id":"viewport"
                }}),
            )?;
        }
        Ok(())
    }

    pub fn reply(&self, id: u64, pixels: Vec<u8>) -> io::Result<()> {
        let stride = self.width * 4;
        if pixels.len() != stride * self.height {
            return error(id, -32603, "画布像素长度不匹配");
        }
        let write_frame = || -> io::Result<()> {
            let mut file = OpenOptions::new().write(true).open(&self.target.path)?;
            let info = file.metadata()?;
            if !info.is_file() || info.len() != 0 {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            file.write_all(&pixels)
        };
        if let Err(reason) = write_frame() {
            return error(id, -32603, &format!("写入画布失败：{reason}"));
        }
        send(json!({"jsonrpc":"2.0", "id":id, "result":{
            "width":self.width, "height":self.height, "bytes":pixels.len(), "token":self.target.token
        }}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn pan_tracks_pointer_at_high_dpi_and_stops_on_cancel() {
        for (width, height) in [(1200, 1800), (1800, 1200)] {
            let mut frame: Frame = serde_json::from_value(json!({
                "width":width, "height":height, "scale":1.5,
                "target":{"path":"unused", "token":5},
                "events":[
                    {"type":"down", "button":"right", "clicks":1, "x":30, "y":50},
                    {"type":"move", "x":130, "y":100}, {"type":"cancel"},
                    {"type":"move", "x":320, "y":400}
                ]
            }))
            .unwrap();
            let mut view = View::default();
            view.apply(&frame);
            let origin = view
                .camera
                .view_projection(width as f32 / height as f32)
                .project_point3(Vec3::ZERO);
            assert!((origin.x * width as f32 * 0.5 - 150.0).abs() < 0.001);
            assert!((origin.y * height as f32 * 0.5 + 75.0).abs() < 0.001);
            frame.adjust_for_input(1).unwrap();
            assert_eq!(frame.width.max(frame.height), 900);
        }
    }
}
