use std::borrow::Cow;

use base64::{engine::general_purpose, Engine};
use glam::{DMat3, DMat4, DVec3};
use gltf::{
    accessor::{sparse::IndexType, DataType, Dimensions},
    buffer::{Source, View},
    mesh::{Mode, Primitive, Semantic},
    Accessor,
};

use super::{mesh, normalized, Mesh, Model, Texture, Vertex};

const INVALID_ACCESSOR: &str = "GLB 顶点数据超出缓冲区范围或格式无效";
const EXTERNAL_RESOURCE: &str = "请使用内嵌纹理和缓冲区的 GLB 文件";

pub(super) fn parse(bytes: &[u8]) -> Result<Model, String> {
    let length = bytes
        .get(8..12)
        .and_then(|size| size.try_into().ok())
        .map(u32::from_le_bytes);
    if !bytes.starts_with(b"glTF") || length.map(|length| length as usize) != Some(bytes.len()) {
        return Err("GLB 文件头无效".into());
    }
    let document =
        gltf::Gltf::from_slice(bytes).map_err(|error| format!("GLB 解析失败（{error}）"))?;
    let buffers = document
        .buffers()
        .map(|buffer| {
            let length = buffer.length();
            match buffer.source() {
                Source::Bin => document
                    .blob
                    .as_deref()
                    .and_then(|blob| blob.get(..length))
                    .map(Cow::Borrowed)
                    .ok_or_else(|| INVALID_ACCESSOR.into()),
                Source::Uri(uri) => {
                    let mut data = data_uri(uri)?;
                    if data.len() < length {
                        return Err(INVALID_ACCESSOR.into());
                    }
                    data.truncate(length);
                    Ok(Cow::Owned(data))
                }
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    if document.images().any(|image| {
        matches!(image.source(), gltf::image::Source::Uri { uri, .. } if !uri.starts_with("data:"))
    }) {
        return Err(EXTERNAL_RESOURCE.into());
    }
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .ok_or("GLB 缺少场景")?;
    let mut result = Model {
        meshes: Vec::new(),
        textures: Vec::new(),
    };
    let mut images = vec![None; document.images().count()];
    let mut visited = vec![false; document.nodes().count()];
    let mut nodes: Vec<_> = scene.nodes().map(|node| (node, DMat4::IDENTITY)).collect();
    while let Some((node, parent)) = nodes.pop() {
        if std::mem::replace(&mut visited[node.index()], true) {
            return Err("GLB 场景节点重复或存在循环".into());
        }
        let local = node
            .transform()
            .matrix()
            .map(|column| column.map(f64::from));
        let world = parent * DMat4::from_cols_array_2d(&local);
        if !world.is_finite() {
            return Err("GLB 节点变换无效".into());
        }
        nodes.extend(node.children().map(|child| (child, world)));
        if let Some(source) = node.mesh() {
            for primitive in source.primitives() {
                if let Some(part) = read_primitive(
                    primitive,
                    world,
                    &buffers,
                    &mut images,
                    &mut result.textures,
                )? {
                    result.meshes.push(part);
                }
            }
        }
    }
    Ok(result)
}

fn read_primitive(
    primitive: Primitive<'_>,
    world: DMat4,
    buffers: &[Cow<'_, [u8]>],
    images: &mut [Option<usize>],
    textures: &mut Vec<Texture>,
) -> Result<Option<Mesh>, String> {
    let mode = primitive.mode();
    if !matches!(
        mode,
        Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
    ) {
        return Ok(None);
    }
    let material = primitive.material().pbr_metallic_roughness();
    let texture_info = material.base_color_texture();
    let texcoord_set = texture_info
        .as_ref()
        .map_or(0, gltf::texture::Info::tex_coord);
    let positions = primitive
        .get(&Semantic::Positions)
        .ok_or(INVALID_ACCESSOR)?;
    let count = positions.count();
    let normals = primitive.get(&Semantic::Normals);
    let texcoords = primitive.get(&Semantic::TexCoords(texcoord_set));
    let colors = primitive.get(&Semantic::Colors(0));
    let indices = primitive.indices();
    for (accessor, types, dimensions) in [
        (
            Some(positions),
            &[DataType::F32][..],
            &[Dimensions::Vec3][..],
        ),
        (
            normals.clone(),
            &[DataType::F32][..],
            &[Dimensions::Vec3][..],
        ),
        (
            texcoords.clone(),
            &[DataType::U8, DataType::U16, DataType::F32][..],
            &[Dimensions::Vec2][..],
        ),
        (
            colors.clone(),
            &[DataType::U8, DataType::U16, DataType::F32][..],
            &[Dimensions::Vec3, Dimensions::Vec4][..],
        ),
    ] {
        if let Some(accessor) = accessor {
            if accessor.count() != count {
                return Err(INVALID_ACCESSOR.into());
            }
            validate_accessor(accessor, types, dimensions, buffers)?;
        }
    }
    if let Some(accessor) = &indices {
        validate_accessor(
            accessor.clone(),
            &[DataType::U8, DataType::U16, DataType::U32],
            &[Dimensions::Scalar],
            buffers,
        )?;
    }
    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Cow::as_ref));
    let positions = reader.read_positions().ok_or(INVALID_ACCESSOR)?;
    let mut normals = reader.read_normals();
    let mut texcoords = reader
        .read_tex_coords(texcoord_set)
        .map(|coords| coords.into_f32());
    let mut colors = reader.read_colors(0).map(|colors| colors.into_rgba_f32());
    let indices = match reader.read_indices() {
        Some(indices) => indices.into_u32().collect(),
        None if indices.is_none() => (0..count as u32).collect(),
        None => return Err(INVALID_ACCESSOR.into()),
    };
    if texture_info.is_some() && texcoords.is_none() {
        return Err("GLB 基础色纹理缺少纹理坐标".into());
    }
    let linear = DMat3::from_cols(
        world.x_axis.truncate(),
        world.y_axis.truncate(),
        world.z_axis.truncate(),
    );
    let determinant = linear.determinant();
    let normal_matrix = if determinant.is_finite() && determinant != 0.0 {
        linear.inverse().transpose()
    } else {
        DMat3::ZERO
    };
    let factor = material.base_color_factor();
    let vertices = positions
        .map(|position| {
            let position = world.transform_point3(DVec3::from_array(position.map(f64::from)));
            let normal = normals
                .as_mut()
                .and_then(Iterator::next)
                .unwrap_or([0.0; 3]);
            let color = colors.as_mut().and_then(Iterator::next).unwrap_or([1.0; 4]);
            Vertex {
                position: position.as_vec3().to_array(),
                normal: normalized(normal_matrix * DVec3::from_array(normal.map(f64::from))),
                uv: texcoords
                    .as_mut()
                    .and_then(Iterator::next)
                    .unwrap_or([0.0; 2]),
                color: std::array::from_fn(|channel| factor[channel] * color[channel]),
            }
        })
        .collect();
    let mut indices = triangle_indices(mode, indices);
    if determinant < 0.0 {
        let (triangles, _) = indices.as_chunks_mut::<3>();
        for triangle in triangles {
            triangle.swap(1, 2);
        }
    }
    let Some(mut part) = mesh(vertices, indices, None)? else {
        return Ok(None);
    };
    if let Some(info) = texture_info {
        let source = info.texture().source();
        let image_index = source.index();
        let index = match images[image_index] {
            Some(index) => index,
            None => {
                let index = textures.len();
                textures.push(read_texture(source, buffers)?);
                images[image_index] = Some(index);
                index
            }
        };
        part.texture = Some(index);
    }
    Ok(Some(part))
}

fn triangle_indices(mode: Mode, indices: Vec<u32>) -> Vec<u32> {
    match mode {
        Mode::TriangleStrip => indices
            .windows(3)
            .enumerate()
            .flat_map(|(offset, corners)| {
                if offset.is_multiple_of(2) {
                    [corners[0], corners[1], corners[2]]
                } else {
                    [corners[1], corners[0], corners[2]]
                }
            })
            .collect(),
        Mode::TriangleFan if !indices.is_empty() => indices[1..]
            .windows(2)
            .flat_map(|corners| [indices[0], corners[0], corners[1]])
            .collect(),
        _ => indices,
    }
}

fn validate_accessor(
    accessor: Accessor<'_>,
    types: &[DataType],
    dimensions: &[Dimensions],
    buffers: &[Cow<'_, [u8]>],
) -> Result<(), String> {
    let count = accessor.count();
    if count == 0
        || u32::try_from(count).is_err()
        || !types.contains(&accessor.data_type())
        || !dimensions.contains(&accessor.dimensions())
    {
        return Err(INVALID_ACCESSOR.into());
    }
    let size = accessor.size();
    if let Some(view) = accessor.view() {
        accessor_bytes(buffers, view, accessor.offset(), count, size)?;
    } else if count > (256 * 1024 * 1024) / std::mem::size_of::<Vertex>() {
        return Err("GLB 稀疏顶点数据过大".into());
    }
    if let Some(sparse) = accessor.sparse() {
        let changed = sparse.count();
        if changed > count {
            return Err(INVALID_ACCESSOR.into());
        }
        let values = sparse.values();
        accessor_bytes(buffers, values.view(), values.offset(), changed, size)?;
        let indices = sparse.indices();
        let kind = indices.index_type();
        let size = kind.size();
        let stride = indices.view().stride().unwrap_or(size);
        let bytes = accessor_bytes(buffers, indices.view(), indices.offset(), changed, size)?;
        let mut previous = None;
        for offset in (0..bytes.len()).step_by(stride) {
            let index = match kind {
                IndexType::U8 => u32::from(bytes[offset]),
                IndexType::U16 => u32::from(u16::from_le_bytes([bytes[offset], bytes[offset + 1]])),
                IndexType::U32 => u32::from_le_bytes([
                    bytes[offset],
                    bytes[offset + 1],
                    bytes[offset + 2],
                    bytes[offset + 3],
                ]),
            };
            if index as usize >= count || previous.is_some_and(|previous| previous >= index) {
                return Err(INVALID_ACCESSOR.into());
            }
            previous = Some(index);
        }
    }
    Ok(())
}

fn accessor_bytes<'data>(
    buffers: &'data [Cow<'_, [u8]>],
    view: View<'_>,
    offset: usize,
    count: usize,
    size: usize,
) -> Result<&'data [u8], String> {
    let stride = view.stride().unwrap_or(size);
    if stride < size {
        return Err(INVALID_ACCESSOR.into());
    }
    let end = count
        .checked_sub(1)
        .and_then(|steps| stride.checked_mul(steps))
        .and_then(|length| length.checked_add(offset))
        .and_then(|end| end.checked_add(size));
    let buffer = view_data(buffers, view)?;
    end.and_then(|end| buffer.get(offset..end))
        .ok_or_else(|| INVALID_ACCESSOR.into())
}

fn view_data<'data>(
    buffers: &'data [Cow<'_, [u8]>],
    view: View<'_>,
) -> Result<&'data [u8], String> {
    buffers
        .get(view.buffer().index())
        .and_then(|buffer| {
            let start = view.offset();
            start
                .checked_add(view.length())
                .and_then(|end| buffer.get(start..end))
        })
        .ok_or_else(|| INVALID_ACCESSOR.into())
}

fn read_texture(source: gltf::Image<'_>, buffers: &[Cow<'_, [u8]>]) -> Result<Texture, String> {
    let bytes = match source.source() {
        gltf::image::Source::View { view, .. } => Cow::Borrowed(view_data(buffers, view)?),
        gltf::image::Source::Uri { uri, .. } => Cow::Owned(data_uri(uri)?),
    };
    let image = image::load_from_memory(&bytes)
        .map_err(|error| format!("GLB 纹理解析失败（{error}）"))?
        .into_rgba8();
    Ok(Texture {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

fn data_uri(uri: &str) -> Result<Vec<u8>, String> {
    let (header, data) = uri
        .strip_prefix("data:")
        .and_then(|uri| uri.split_once(','))
        .ok_or(EXTERNAL_RESOURCE)?;
    let mut decoded = Vec::with_capacity(data.len());
    let mut bytes = data.bytes();
    let hex = |byte| char::from(byte).to_digit(16).map(|digit| digit as u8);
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = bytes.next().and_then(hex).ok_or("GLB 内嵌资源编码无效")?;
            let low = bytes.next().and_then(hex).ok_or("GLB 内嵌资源编码无效")?;
            decoded.push(high << 4 | low);
        } else {
            decoded.push(byte);
        }
    }
    if header
        .split(';')
        .any(|part| part.eq_ignore_ascii_case("base64"))
    {
        general_purpose::STANDARD
            .decode(decoded)
            .map_err(|error| format!("GLB 内嵌资源编码无效（{error}）"))
    } else {
        Ok(decoded)
    }
}
