//! Procedural UV-sphere and inverted-cone meshes for GPU instanced rendering.

use std::f32::consts::PI;

/// Interleaved `[px, py, pz, nx, ny, nz]` vertex buffer + `u16` triangle indices.
pub struct MeshData {
    pub vertices: Vec<f32>,
    pub indices: Vec<u16>,
}

/// Builds a UV sphere matching `THREE.SphereGeometry(radius, width_segs, height_segs)`.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn build_sphere(radius: f32, width_segs: u16, height_segs: u16) -> MeshData {
    let w = width_segs.max(3);
    let h = height_segs.max(2);
    let mut vertices = Vec::with_capacity(((w + 1) * (h + 1) * 6) as usize);
    let mut indices = Vec::with_capacity((w * h * 6) as usize);

    for iy in 0..=h {
        let v = f32::from(iy) / f32::from(h);
        let theta = v * PI;
        let sin_t = theta.sin();
        let cos_t = theta.cos();
        for ix in 0..=w {
            let u = f32::from(ix) / f32::from(w);
            let phi = u * 2.0 * PI;
            let nx = -phi.cos() * sin_t;
            let ny = cos_t;
            let nz = phi.sin() * sin_t;
            vertices.extend_from_slice(&[nx * radius, ny * radius, nz * radius, nx, ny, nz]);
        }
    }

    let row = w + 1;
    for iy in 0..h {
        for ix in 0..w {
            let a = iy * row + ix + 1;
            let b = iy * row + ix;
            let c = (iy + 1) * row + ix;
            let d = (iy + 1) * row + ix + 1;
            if iy != 0 {
                indices.extend_from_slice(&[a, b, d]);
            }
            if iy != h - 1 {
                indices.extend_from_slice(&[b, c, d]);
            }
        }
    }

    MeshData { vertices, indices }
}

/// Builds an inverted funnel cone matching `THREE.ConeGeometry(radius, height, radial_segs)`
/// followed by `rotateX(Math.PI)`: apex points straight down to `(0, -height/2, 0)` and
/// the circular rim sits at `y = +height/2`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn build_inverted_cone(radius: f32, height: f32, radial_segs: u16) -> MeshData {
    let segs = radial_segs.max(8);
    let half_h = height * 0.5;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    // Slope normal component: side vector from apex (0, -half_h) to rim (radius, +half_h)
    // is (radius, height), so outward normal is proportional to (height, -radius).
    let slope_len = (height * height + radius * radius).sqrt();
    let nr = height / slope_len;
    let ny = -radius / slope_len;

    // Slanted cone side surface: each segment uses its own apex vertex for accurate shading.
    for i in 0..segs {
        let a0 = (f32::from(i) / f32::from(segs)) * 2.0 * PI;
        let a1 = (f32::from(i + 1) / f32::from(segs)) * 2.0 * PI;
        let amid = (a0 + a1) * 0.5;

        let base = (vertices.len() / 6) as u16;
        // Apex at bottom
        vertices.extend_from_slice(&[
            0.0,
            -half_h,
            0.0,
            amid.cos() * nr,
            ny,
            amid.sin() * nr,
        ]);
        // Rim vertex 0
        vertices.extend_from_slice(&[
            a0.cos() * radius,
            half_h,
            a0.sin() * radius,
            a0.cos() * nr,
            ny,
            a0.sin() * nr,
        ]);
        // Rim vertex 1
        vertices.extend_from_slice(&[
            a1.cos() * radius,
            half_h,
            a1.sin() * radius,
            a1.cos() * nr,
            ny,
            a1.sin() * nr,
        ]);
        // Counter-clockwise when viewed from outside
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    // Top circular cap at y = +half_h with upward +Y normal.
    let cap_center = (vertices.len() / 6) as u16;
    vertices.extend_from_slice(&[0.0, half_h, 0.0, 0.0, 1.0, 0.0]);
    for i in 0..=segs {
        let a = (f32::from(i) / f32::from(segs)) * 2.0 * PI;
        vertices.extend_from_slice(&[a.cos() * radius, half_h, a.sin() * radius, 0.0, 1.0, 0.0]);
    }
    for i in 0..segs {
        let v0 = cap_center + 1 + i;
        let v1 = cap_center + 2 + i;
        indices.extend_from_slice(&[cap_center, v1, v0]);
    }

    MeshData { vertices, indices }
}
