// One thread follows one camera ray. Slice i stores the integral through
// (i + 1) / depth of the range, so surfaces can interpolate along the ray.
struct Camera {
    world_from_clip: mat4x4<f32>,
    eye_and_range: vec4<f32>,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var volume: texture_storage_3d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(volume);
    if any(id.xy >= size.xy) {
        return;
    }

    // Bevy uses reverse Z. Use an interior depth to avoid subtracting
    // nearly equal positions at the eye or dividing by zero at infinity.
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size.xy);
    let ndc = vec2<f32>(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y);
    let point = camera.world_from_clip * vec4<f32>(ndc, 0.005, 1.0);
    let eye = camera.eye_and_range.xyz;
    let ray = normalize(point.xyz / point.w - eye);
    let step_length = camera.eye_and_range.w / f32(size.z);

    let ambient = vec3<f32>(0.036, 0.049, 0.064); // linear blue-gray
    var transmission = 1.0;
    for (var i = 0u; i < size.z; i++) {
        let distance = (f32(i) + 0.5) * step_length;
        let p = eye + ray * distance;
        // Anchor the broad patches to the world so they stay put on camera turns.
        let variation = sin(dot(p, vec3<f32>(0.047, 0.021, 0.031)))
                      * cos(dot(p, vec3<f32>(-0.029, 0.038, 0.055)));
        let density = 0.00115 * (1.0 + 0.15 * variation) * smoothstep(12.0, 56.0, distance);
        transmission *= exp(-density * step_length);

        // Constant incident light lets us integrate scattering directly.
        let scattered = ambient * (1.0 - transmission);
        textureStore(volume, vec3<u32>(id.xy, i), vec4<f32>(scattered, transmission));
    }
}
