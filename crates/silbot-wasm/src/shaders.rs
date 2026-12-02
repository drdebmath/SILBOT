//! GLSL ES 3.00 instanced PBR shader matching Three.js MeshStandardMaterial + FogExp2,
//! with live 3D cutaway clipping planes and X-Ray alpha blending.
//!
//! Colours come from the page's design tokens: an instance whose `i_color.x` is negative names a
//! slot of `u_palette` (`-(slot + 1)`), with `i_color.y` a brightness factor and `i_color.z` an
//! emissive boost. The palette is a uniform, so a theme change re-colours the scene without
//! re-uploading a single instance.

/// Number of `u_palette` slots (see `scene::Slot`).
pub const PALETTE_SLOTS: usize = 32;

pub const VERTEX_SHADER: &str = r#"#version 300 es
precision highp float;

// Per-vertex attributes
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_norm;

// Per-instance attributes (15 floats = 60 bytes stride)
layout(location = 2) in vec3 i_pos;
layout(location = 3) in vec4 i_quat;
layout(location = 4) in vec3 i_scale;
layout(location = 5) in vec3 i_color;
layout(location = 6) in vec2 i_rough_metal;

uniform mat4 u_view;
uniform mat4 u_view_proj;
uniform vec3 u_palette[32];

out vec3 v_world_pos;
out vec3 v_normal;
out vec3 v_color;
out vec2 v_rough_metal;
out float v_fog_depth;
out float v_emissive;

vec3 quat_rotate(vec4 q, vec3 v) {
    vec3 t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

void main() {
    vec3 scaled = a_pos * i_scale;
    vec3 world_pos = i_pos + quat_rotate(i_quat, scaled);
    vec3 inv_scaled_norm = a_norm / max(i_scale, vec3(0.001));
    v_normal = normalize(quat_rotate(i_quat, inv_scaled_norm));
    v_world_pos = world_pos;
    if (i_color.x < -0.5) {
        int slot = clamp(int(-i_color.x - 0.5), 0, 31);
        v_color = u_palette[slot] * i_color.y;
        v_emissive = i_color.z;
    } else {
        v_color = i_color;
        v_emissive = 0.0;
    }
    v_rough_metal = i_rough_metal;

    vec4 mv_pos = u_view * vec4(world_pos, 1.0);
    v_fog_depth = -mv_pos.z;
    gl_Position = u_view_proj * vec4(world_pos, 1.0);
}
"#;

pub const FRAGMENT_SHADER: &str = r#"#version 300 es
precision highp float;

in vec3 v_world_pos;
in vec3 v_normal;
in vec3 v_color;
in vec2 v_rough_metal;
in float v_fog_depth;
in float v_emissive;

uniform vec3 u_camera_pos;
uniform vec3 u_light_dir;
uniform vec3 u_fog_color;
uniform float u_fog_density;
uniform vec3 u_clip_max;
uniform float u_clip_enabled;
uniform float u_alpha;

out vec4 frag_color;

const float PI = 3.14159265359;

float ggx_d(float ndoth, float alpha) {
    float a2 = alpha * alpha;
    float denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / max(PI * denom * denom, 0.0001);
}

float ggx_g1(float ndotx, float k) {
    return ndotx / max(ndotx * (1.0 - k) + k, 0.0001);
}

void main() {
    if (u_clip_enabled > 0.5) {
        if (v_world_pos.x > u_clip_max.x || v_world_pos.y > u_clip_max.y || v_world_pos.z > u_clip_max.z) {
            discard;
        }
    }

    vec3 N = normalize(v_normal);
    vec3 V = normalize(u_camera_pos - v_world_pos);
    vec3 L = normalize(u_light_dir);
    vec3 H = normalize(V + L);

    float roughness = clamp(v_rough_metal.x, 0.0525, 1.0);
    float metalness = clamp(v_rough_metal.y, 0.0, 1.0);

    vec3 diffuse_albedo = v_color * (1.0 - metalness);
    vec3 f0 = mix(vec3(0.04), v_color, metalness);

    float ndotl = max(dot(N, L), 0.0);
    float ndotv = max(dot(N, V), 0.001);
    float ndoth = max(dot(N, H), 0.0);
    float vdoth = max(dot(V, H), 0.0);

    // Three.js r128 AmbientLight(0xffffff, 0.8) + subtle specular ambient fill for metallic cones
    vec3 ambient = 0.8 * diffuse_albedo + 0.14 * f0 * (1.0 - roughness * 0.5);

    // Three.js r128 DirectionalLight(0xffffff, 0.5) (non-physically-correct intensity = 0.5 * PI)
    float direct_intensity = 0.5;
    vec3 diffuse = diffuse_albedo * (direct_intensity * ndotl);

    float alpha = roughness * roughness;
    float D = ggx_d(ndoth, alpha);
    float r1 = roughness + 1.0;
    float k = (r1 * r1) * 0.125;
    float G = ggx_g1(ndotv, k) * ggx_g1(ndotl, k);
    vec3 F = f0 + (vec3(1.0) - f0) * pow(1.0 - vdoth, 5.0);
    vec3 specular = (D * G * F) / max(4.0 * ndotv * ndotl, 0.001);
    specular *= (direct_intensity * PI) * ndotl;

    vec3 color = ambient + diffuse + specular + v_color * v_emissive;

    // Three.js FogExp2(color, 0.015)
    float d = u_fog_density * v_fog_depth;
    float fog_factor = clamp(1.0 - exp(-d * d), 0.0, 1.0);
    color = mix(color, u_fog_color, fog_factor);

    frag_color = vec4(clamp(color, 0.0, 1.0), u_alpha);
}
"#;
