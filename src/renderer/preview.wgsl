struct SceneUniform {
    view_projection: mat4x4f,
    camera_position: vec4f,
}

struct ModelVertex {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
}

struct ModelFragment {
    @builtin(position) clip_position: vec4f,
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
}

struct BackgroundFragment {
    @builtin(position) clip_position: vec4f,
    @location(0) uv: vec2f,
}

@group(0) @binding(0) var<uniform> scene: SceneUniform;
@group(1) @binding(0) var base_texture: texture_2d<f32>;
@group(1) @binding(1) var base_sampler: sampler;

override manual_srgb: bool = false;

fn output_color(linear: vec3f) -> vec3f {
    let color = clamp(linear, vec3f(0.0), vec3f(1.0));
    if manual_srgb {
        return select(12.92 * color, 1.055 * pow(color, vec3f(1.0 / 2.4)) - 0.055, color > vec3f(0.0031308));
    }
    return color;
}

fn unit_vector(direction: vec3f) -> vec3f {
    return direction * inverseSqrt(max(dot(direction, direction), 0.00000001));
}

@vertex
fn model_vertex(input: ModelVertex) -> ModelFragment {
    var output: ModelFragment;
    output.clip_position = scene.view_projection * vec4f(input.position, 1.0);
    output.position = input.position;
    output.normal = input.normal;
    output.uv = input.uv;
    output.color = input.color;
    return output;
}

@fragment
fn model_fragment(input: ModelFragment) -> @location(0) vec4f {
    let base = textureSample(base_texture, base_sampler, input.uv) * input.color;
    if base.a < 0.004 {
        discard;
    }

    let view_direction = unit_vector(scene.camera_position.xyz - input.position);
    let mesh_normal = unit_vector(input.normal);
    let normal = select(-mesh_normal, mesh_normal, dot(mesh_normal, view_direction) >= 0.0);
    let key_direction = normalize(vec3f(-0.72, 1.0, 0.87));
    let fill_direction = normalize(vec3f(0.92, 0.08, -0.77));
    let key = max(dot(normal, key_direction), 0.0);
    let fill = max(dot(normal, fill_direction), 0.0);
    let facing = clamp(dot(normal, view_direction), 0.0, 1.0);
    let rim = pow(1.0 - facing, 3.0) * (0.24 + 0.76 * fill);
    let hemi = mix(vec3f(0.27, 0.29, 0.33), vec3f(0.45, 0.48, 0.53), 0.5 + 0.5 * normal.y);
    let diffuse = hemi + key * vec3f(0.52, 0.47, 0.42) + fill * vec3f(0.22, 0.30, 0.41);
    let halfway = unit_vector(key_direction + view_direction);
    let specular = 0.12 * key * pow(max(dot(normal, halfway), 0.0), 24.0);
    let color = base.rgb * diffuse + specular + rim * vec3f(0.045, 0.066, 0.091);
    return vec4f(output_color(color), base.a);
}

@vertex
fn background_vertex(@builtin(vertex_index) vertex_index: u32) -> BackgroundFragment {
    let uv = vec2f(f32((vertex_index << 1u) & 2u), f32(vertex_index & 2u));
    var output: BackgroundFragment;
    output.clip_position = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 1.0, 1.0);
    output.uv = uv;
    return output;
}

@fragment
fn background_fragment(input: BackgroundFragment) -> @location(0) vec4f {
    let distance = length((input.uv - vec2f(0.48, 0.40)) * vec2f(0.90, 1.0));
    let blend = smoothstep(0.04, 0.72, distance);
    let color = mix(vec3f(0.0295, 0.0437, 0.0666), vec3f(0.0097, 0.0137, 0.0212), blend);
    return vec4f(output_color(color), 1.0);
}
