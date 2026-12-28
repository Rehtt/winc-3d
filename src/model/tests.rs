use std::borrow::Cow;

use base64::{engine::general_purpose, Engine};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use serde_json::{json, Value};

use super::{demo, glb, normalize, parse_obj, parse_stl};

#[test]
fn obj_normalizes_mesh_and_ignores_material_libraries() {
    let sample = b"mtllib missing.mtl\nv 1 1 0 0 0 1\nv 3 1 0\nv 1 3 0\nf -3 -2 -1 # triangle\n";
    let model = normalize(parse_obj(sample).unwrap()).unwrap();
    let mesh = &model.meshes[0];
    assert_eq!(mesh.indices, [0, 1, 2]);
    assert_eq!(mesh.vertices[0].normal, [0.0, 0.0, 1.0]);
    assert_eq!(mesh.vertices[0].color, [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(mesh.vertices[1].color, [1.0; 4]);
    assert!((mesh.vertices[0].position[0] + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert_eq!(demo().meshes[0].indices.len(), 36);
    assert!(parse_obj(b"v 0 0 0\nvt 0 0\nf 1/-5 1/-5 1/-5").is_err());
}

#[test]
fn stl_accepts_ascii_and_binary_with_solid_header() {
    let sample = b"solid test\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 2 0\nendloop\nendfacet\nendsolid test\n";
    let ascii = normalize(parse_stl(sample).unwrap()).unwrap();
    let mut binary = vec![0; 80];
    binary[..11].copy_from_slice(b"solid test\n");
    binary.extend(1_u32.to_le_bytes());
    binary.extend(
        [
            0.0_f32, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0,
        ]
        .into_iter()
        .flat_map(f32::to_le_bytes),
    );
    binary.extend([0; 2]);
    let binary = normalize(parse_stl(&binary).unwrap()).unwrap();
    assert_eq!(
        ascii.meshes[0].vertices[2].position,
        binary.meshes[0].vertices[2].position
    );
    assert_eq!(binary.meshes[0].vertices[2].normal, [0.0, 0.0, 1.0]);
    assert_eq!(
        parse_stl(&sample.repeat(2)).unwrap().meshes[0]
            .indices
            .len(),
        6
    );
}

fn glb_fixture() -> (Value, Vec<u8>) {
    let pixel = [10, 120, 210, 255];
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&pixel, 1, 1, ExtendedColorType::Rgba8)
        .unwrap();
    let mut buffer = Vec::new();
    buffer.extend(
        [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    buffer.extend(
        [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    buffer.extend(
        [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    buffer.extend(
        [0.5_f32, 1.0, 0.75, 1.0]
            .repeat(3)
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    buffer.extend(&png);
    let document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"translation": [3, 0, 0], "children": [1]}, {"scale": [-2, 1, 1], "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "COLOR_0": 3}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorFactor": [0.5, 0.25, 1, 0.8], "baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}],
        "images": [{"bufferView": 4, "mimeType": "image/png"}],
        "buffers": [{"byteLength": buffer.len()}],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36},
            {"buffer": 0, "byteOffset": 72, "byteLength": 24},
            {"buffer": 0, "byteOffset": 96, "byteLength": 48},
            {"buffer": 0, "byteOffset": 144, "byteLength": png.len()}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4"}
        ]
    });
    (document, buffer)
}

fn encode(document: &Value, buffer: &[u8]) -> Vec<u8> {
    gltf::binary::Glb {
        header: gltf::binary::Header {
            magic: *b"glTF",
            version: 2,
            length: 0,
        },
        json: Cow::Owned(serde_json::to_vec(document).unwrap()),
        bin: Some(Cow::Borrowed(buffer)),
    }
    .to_vec()
    .unwrap()
}

#[test]
fn glb_preserves_transforms_winding_vertex_color_and_embedded_texture() {
    let (document, buffer) = glb_fixture();
    let model = glb::parse(&encode(&document, &buffer)).unwrap();
    let mesh = &model.meshes[0];
    assert_eq!(mesh.indices, [0, 2, 1]);
    assert_eq!(mesh.vertices[1].position, [1.0, 0.0, 0.0]);
    assert_eq!(mesh.vertices[1].normal, [0.0, 0.0, 1.0]);
    assert_eq!(mesh.vertices[1].uv, [1.0, 0.0]);
    assert_eq!(mesh.vertices[1].color, [0.25, 0.25, 0.75, 0.8]);
    assert_eq!(mesh.texture, Some(0));
    assert_eq!(model.textures[0].rgba, [10, 120, 210, 255]);
}

#[test]
fn glb_rejects_external_resources_and_invalid_accessors() {
    let (mut document, buffer) = glb_fixture();
    document["images"][0] = json!({"uri": "external.png"});
    assert!(glb::parse(&encode(&document, &buffer)).is_err());
    let (mut document, buffer) = glb_fixture();
    document["accessors"][0]["count"] = json!(300);
    assert!(glb::parse(&encode(&document, &buffer)).is_err());
    let (mut document, buffer) = glb_fixture();
    document["accessors"][3]["type"] = json!("SCALAR");
    assert!(glb::parse(&encode(&document, &buffer)).is_err());
}

#[test]
fn glb_accepts_data_uri_buffers() {
    let (mut document, buffer) = glb_fixture();
    document["buffers"][0]["uri"] = json!(format!(
        "data:application/octet-stream;base64,{}",
        general_purpose::STANDARD.encode(buffer)
    ));
    let model = glb::parse(&encode(&document, &[])).unwrap();
    assert_eq!(model.meshes[0].indices, [0, 2, 1]);
    assert_eq!(model.textures[0].rgba, [10, 120, 210, 255]);
}

#[test]
#[ignore = "需要本地 wgpu 适配器"]
fn gpu_preview_renders_obj_stl_and_textured_glb() {
    use crate::{camera::Camera, renderer::Renderer};
    let mut renderer = Renderer::new(&wgpu::Instance::default(), None).unwrap();
    let camera = Camera::default();
    let (document, buffer) = glb_fixture();
    let textured = normalize(glb::parse(&encode(&document, &buffer)).unwrap()).unwrap();
    let stl = normalize(parse_stl(b"solid test\nfacet normal 0 0 1\nouter loop\nvertex -1 -1 0\nvertex 1 -1 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid test\n").unwrap()).unwrap();
    for (model, width, height, min_blue) in [
        (demo(), 351, 205, 0),
        (stl, 197, 313, 40),
        (textured, 253, 201, 80),
    ] {
        let uploaded = renderer.upload(&model).unwrap();
        let pixels = renderer.render(&uploaded, &camera, width, height).unwrap();
        assert_eq!(pixels.len(), (width * height * 4) as usize);
        let (rgba, _) = pixels.as_chunks::<4>();
        let foreground = rgba
            .iter()
            .filter(|pixel| {
                pixel[3] == 255 && pixel[2] > 100 && pixel[2].saturating_sub(pixel[0]) >= min_blue
            })
            .count();
        assert!(
            foreground > pixels.len() / 400,
            "{foreground} visible pixels"
        );
        assert_eq!(
            pixels,
            renderer.render(&uploaded, &camera, width, height).unwrap()
        );
    }
}
