mod glb;

use std::{fs, io::Cursor, path::Path};

use glam::{DVec3, Vec3};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub texture: Option<usize>,
}

pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct Model {
    pub meshes: Vec<Mesh>,
    pub textures: Vec<Texture>,
}

pub fn load(path: &Path) -> Result<Model, String> {
    load_from(path, path, None)
}

// Winc 的临时快照没有原文件的扩展名，格式由标签页中的文件名决定。
pub fn load_from(name: &Path, source: &Path, expected_bytes: Option<u64>) -> Result<Model, String> {
    let extension = name.extension().and_then(|extension| extension.to_str());
    let parse = match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("obj") => parse_obj,
        Some("stl") => parse_stl,
        Some("glb") => glb::parse,
        _ => return Err("请选择 OBJ、STL 或 GLB 文件".into()),
    };
    let bytes = fs::read(source).map_err(|error| format!("无法读取模型（{error}）"))?;
    if expected_bytes.is_some_and(|size| size != bytes.len() as u64) {
        return Err("远程模型快照大小不符，请重新打开文件".into());
    }
    normalize(parse(&bytes)?)
}

pub fn demo() -> Model {
    parse_obj(include_bytes!("../examples/cube.obj"))
        .and_then(normalize)
        .expect("内置示例必须包含有效三角面")
}

fn normalize(mut model: Model) -> Result<Model, String> {
    let positions = || {
        model.meshes.iter().flat_map(|mesh| {
            mesh.vertices
                .iter()
                .map(|vertex| Vec3::from_array(vertex.position).as_dvec3())
        })
    };
    let (minimum, maximum) = positions().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(minimum, maximum), point| (minimum.min(point), maximum.max(point)),
    );
    let center = (minimum + maximum) * 0.5;
    let radius = positions()
        .map(|position| (position - center).length())
        .fold(0.0, f64::max)
        * (1.0 + f64::from(f32::EPSILON));
    if !radius.is_finite() || radius == 0.0 {
        return Err("模型缺少有效三角面".into());
    }
    for vertex in model.meshes.iter_mut().flat_map(|mesh| &mut mesh.vertices) {
        vertex.position = ((Vec3::from_array(vertex.position).as_dvec3() - center) / radius)
            .as_vec3()
            .to_array();
    }
    Ok(model)
}

fn mesh(
    mut vertices: Vec<Vertex>,
    mut indices: Vec<u32>,
    texture: Option<usize>,
) -> Result<Option<Mesh>, String> {
    if !indices.len().is_multiple_of(3)
        || indices
            .iter()
            .any(|&index| index as usize >= vertices.len())
    {
        return Err("三角面索引无效".into());
    }
    if vertices.iter().any(|vertex| {
        !Vec3::from_array(vertex.position).is_finite()
            || !vertex
                .color
                .into_iter()
                .chain(vertex.uv)
                .all(f32::is_finite)
    }) {
        return Err("顶点包含无效数值".into());
    }

    for vertex in &mut vertices {
        vertex.normal = normalized(Vec3::from_array(vertex.normal).as_dvec3());
    }
    let flat = vertices.iter().any(|vertex| vertex.normal == [0.0; 3]);
    let mut flat_vertices = Vec::new();
    let mut index_count = 0;
    for offset in (0..indices.len()).step_by(3) {
        let corners = [indices[offset], indices[offset + 1], indices[offset + 2]];
        let triangle = corners.map(|index| vertices[index as usize]);
        let [first, second, third] =
            triangle.map(|vertex| Vec3::from_array(vertex.position).as_dvec3());
        let normal = normalized((second - first).cross(third - first));
        if normal == [0.0; 3] {
            continue;
        }
        if flat {
            flat_vertices.extend(triangle.map(|mut vertex| {
                if vertex.normal == [0.0; 3] {
                    vertex.normal = normal;
                }
                vertex
            }));
        } else {
            indices[index_count..index_count + 3].copy_from_slice(&corners);
            index_count += 3;
        }
    }
    if flat {
        let count = u32::try_from(flat_vertices.len()).map_err(|_| "模型顶点过多")?;
        vertices = flat_vertices;
        indices = (0..count).collect();
    } else {
        indices.truncate(index_count);
    }
    Ok((!indices.is_empty()).then_some(Mesh {
        vertices,
        indices,
        texture,
    }))
}

fn normalized(direction: DVec3) -> [f32; 3] {
    direction.normalize_or_zero().as_vec3().to_array()
}

fn parse_obj(bytes: &[u8]) -> Result<Model, String> {
    let source = String::from_utf8_lossy(bytes);
    let source = source
        .trim_start_matches('\u{feff}')
        .replace("\\\r\n", "")
        .replace("\\\n", "");
    let without_comment = |line: &str| line.find('#').unwrap_or(line.len());
    let has_colors = source.lines().any(|line| {
        let mut words = line[..without_comment(line)].split_whitespace();
        words.next() == Some("v") && words.count() == 6
    });
    let mut prepared = String::with_capacity(source.len());
    let mut counts = [0_usize; 3];
    for line in source.lines() {
        let data = &line[..without_comment(line)];
        let mut words = data.split_whitespace();
        match words.next() {
            Some("v") => {
                counts[0] += 1;
                if has_colors {
                    let fields: Vec<_> = words.collect();
                    match fields.as_slice() {
                        [_, _, _] => {
                            prepared.push_str(data);
                            prepared.push_str(" 1 1 1\n");
                            continue;
                        }
                        [point_x, point_y, point_z, weight] => {
                            let weight = weight.parse::<f32>().map_err(|_| "OBJ 顶点权重无效")?;
                            if !weight.is_finite() || weight == 0.0 {
                                return Err("OBJ 顶点权重无效".into());
                            }
                            let coordinate = |field: &str| {
                                field
                                    .parse::<f32>()
                                    .map(|value| value / weight)
                                    .map_err(|_| "OBJ 顶点坐标无效")
                            };
                            prepared.push_str(&format!(
                                "v {} {} {} 1 1 1\n",
                                coordinate(point_x)?,
                                coordinate(point_y)?,
                                coordinate(point_z)?
                            ));
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            Some("vt") => counts[1] += 1,
            Some("vn") => counts[2] += 1,
            Some("f" | "l" | "p") => {
                for vertex in words {
                    for (kind, index) in vertex.split('/').enumerate() {
                        if index.is_empty() {
                            continue;
                        }
                        let bound = counts.get(kind).ok_or("OBJ 面索引无效")?;
                        let value = index.parse::<isize>().map_err(|_| "OBJ 面索引无效")?;
                        if value == 0
                            || (value < 0 && value.unsigned_abs() > *bound)
                            || value.unsigned_abs() > source.len()
                        {
                            return Err("OBJ 面索引超出范围".into());
                        }
                    }
                }
            }
            _ => {}
        }
        prepared.push_str(data);
        prepared.push('\n');
    }
    let options = tobj::LoadOptions {
        single_index: true,
        triangulate: true,
        ignore_points: true,
        ignore_lines: true,
    };
    let (objects, _) = tobj::load_obj_buf(&mut Cursor::new(prepared.as_bytes()), &options, |_| {
        Ok((Vec::new(), Default::default()))
    })
    .map_err(|error| format!("OBJ 解析失败（{error}）"))?;
    let mut meshes = Vec::new();
    for object in objects {
        let source = object.mesh;
        let normals = (source.normals.len() == source.positions.len()).then_some(source.normals);
        let (positions, _) = source.positions.as_chunks::<3>();
        let vertices = positions
            .iter()
            .enumerate()
            .map(|(index, &position)| {
                let offset = index * 3;
                let color = source
                    .vertex_color
                    .get(offset..offset + 3)
                    .map_or([1.0; 4], |rgb| {
                        [linear(rgb[0]), linear(rgb[1]), linear(rgb[2]), 1.0]
                    });
                Vertex {
                    position,
                    normal: normals.as_ref().map_or([0.0; 3], |normals| {
                        [normals[offset], normals[offset + 1], normals[offset + 2]]
                    }),
                    uv: [0.0; 2],
                    color,
                }
            })
            .collect();
        if let Some(part) = mesh(vertices, source.indices, None)? {
            meshes.push(part);
        }
    }
    Ok(Model {
        meshes,
        textures: Vec::new(),
    })
}

fn parse_stl(bytes: &[u8]) -> Result<Model, String> {
    let color = [
        linear(121.0 / 255.0),
        linear(203.0 / 255.0),
        linear(208.0 / 255.0),
        1.0,
    ];
    let mut vertices = Vec::new();
    let binary_count = bytes
        .get(80..84)
        .and_then(|count| count.try_into().ok())
        .map(u32::from_le_bytes);
    if binary_count.is_some_and(|count| 84 + u64::from(count) * 50 == bytes.len() as u64) {
        let (faces, _) = bytes[84..].as_chunks::<50>();
        for face in faces {
            let vector = |offset: usize| {
                std::array::from_fn(|axis| {
                    let start = offset + axis * 4;
                    f32::from_le_bytes([
                        face[start],
                        face[start + 1],
                        face[start + 2],
                        face[start + 3],
                    ])
                })
            };
            vertices.extend([12, 24, 36].map(|offset| Vertex {
                position: vector(offset),
                normal: vector(0),
                uv: [0.0; 2],
                color,
            }));
        }
    } else {
        let prepared = ascii_stl(bytes);
        let mut reader = Cursor::new(prepared.as_ref().map_or(bytes, |source| source.as_bytes()));
        let faces = stl_io::create_stl_reader(&mut reader)
            .map_err(|error| format!("STL 解析失败（{error}）"))?;
        for face in faces {
            let face = face.map_err(|error| format!("STL 解析失败（{error}）"))?;
            vertices.extend(face.vertices.map(|position| Vertex {
                position: position.0,
                normal: face.normal.0,
                uv: [0.0; 2],
                color,
            }));
        }
    }
    let count = u32::try_from(vertices.len()).map_err(|_| "模型顶点过多")?;
    let meshes = mesh(vertices, (0..count).collect(), None)?
        .into_iter()
        .collect();
    Ok(Model {
        meshes,
        textures: Vec::new(),
    })
}

fn ascii_stl(bytes: &[u8]) -> Option<String> {
    let source = std::str::from_utf8(bytes)
        .ok()?
        .trim_start_matches('\u{feff}');
    if source.split_whitespace().next() != Some("solid")
        || source
            .lines()
            .rev()
            .find_map(|line| line.split_whitespace().next())
            != Some("endsolid")
    {
        return None;
    }
    let mut prepared = String::from("solid model\n");
    for line in source.lines() {
        if !matches!(line.split_whitespace().next(), Some("solid" | "endsolid")) {
            prepared.push_str(line);
            prepared.push('\n');
        }
    }
    prepared.push_str("endsolid model\n");
    Some(prepared)
}

fn linear(component: f32) -> f32 {
    if component <= 0.04045 {
        component / 12.92
    } else {
        ((component + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests;
