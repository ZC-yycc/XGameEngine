struct Material {
    color: vec4<f32>,
    mvp: mat4x4<f32>,
};

@group(0) @binding(0)
var<uniform> material: Material;

@vertex
fn vs(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return material.mvp * vec4<f32>(position, 1.0);
}

@fragment
fn fs() -> @location(0) vec4<f32> {
    return material.color;
}
