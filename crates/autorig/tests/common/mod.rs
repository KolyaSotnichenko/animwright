//! Low-poly shapes, and a model file made of them.

use std::path::Path;

use glam::DVec3;
use serde_json::json;

#[derive(Default, Clone)]
pub struct Mesh {
    pub points: Vec<DVec3>,
    pub triangles: Vec<[u32; 3]>,
}

/// A closed tube of flat faces along a path. Each place of it has a middle and two half widths,
/// across `u` and `v`, which with the way along the path make a right hand.
pub fn loft(mesh: &mut Mesh, sides: u32, path: &[(DVec3, f64, f64)], u: DVec3, v: DVec3, closed: bool) {
    let start = mesh.points.len() as u32;
    for (middle, a, b) in path {
        for k in 0..sides {
            let turn = (f64::from(k) + 0.5) / f64::from(sides) * std::f64::consts::TAU;
            mesh.points.push(*middle + u * turn.cos() * *a + v * turn.sin() * *b);
        }
    }
    let at = |row: u32, k: u32| start + row * sides + k % sides;
    let rows = path.len() as u32;
    for row in 0..rows - 1 {
        for k in 0..sides {
            mesh.triangles.push([at(row, k), at(row, k + 1), at(row + 1, k + 1)]);
            mesh.triangles.push([at(row, k), at(row + 1, k + 1), at(row + 1, k)]);
        }
    }
    if closed {
        for (row, place, first) in [(0, path[0].0, true), (rows - 1, path[path.len() - 1].0, false)] {
            let middle = mesh.points.len() as u32;
            mesh.points.push(place);
            for k in 0..sides {
                let (a, b) = (at(row, k), at(row, k + 1));
                mesh.triangles.push(if first { [middle, b, a] } else { [middle, a, b] });
            }
        }
    }
}

/// Adds the mirror image on the other side.
pub fn both(mesh: &mut Mesh, one: &Mesh) {
    for side in [1.0, -1.0] {
        let start = mesh.points.len() as u32;
        mesh.points.extend(one.points.iter().map(|p| DVec3::new(p.x * side, p.y, p.z)));
        let turned = one.triangles.iter().map(|t| if side > 0.0 { *t } else { [t[0], t[2], t[1]] });
        mesh.triangles.extend(turned.map(|t| t.map(|i| i + start)));
    }
}

pub fn write(path: &Path, meshes: &[(&str, [f32; 3], Mesh)]) {
    let mut data: Vec<u8> = Vec::new();
    let (mut views, mut accessors, mut shapes, mut nodes, mut materials) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (i, (name, [r, g, b], mesh)) in meshes.iter().enumerate() {
        let from = data.len();
        data.extend(mesh.points.iter().flat_map(|p| (*p * 0.017).as_vec3().to_array()).flat_map(f32::to_le_bytes));
        let split = data.len();
        data.extend(mesh.triangles.iter().flatten().flat_map(|v| v.to_le_bytes()));
        views.push(json!({"buffer": 0, "byteOffset": from, "byteLength": split - from}));
        views.push(json!({"buffer": 0, "byteOffset": split, "byteLength": data.len() - split}));
        accessors.push(json!({"bufferView": 2 * i, "componentType": 5126, "count": mesh.points.len(), "type": "VEC3",
                              "min": [-9, -9, -9], "max": [9, 9, 9]}));
        accessors.push(json!({"bufferView": 2 * i + 1, "componentType": 5125, "count": mesh.triangles.len() * 3,
                              "type": "SCALAR"}));
        materials.push(json!({"pbrMetallicRoughness": {"baseColorFactor": [r, g, b, 1.0]}}));
        shapes.push(json!({"primitives": [{"attributes": {"POSITION": 2 * i}, "indices": 2 * i + 1, "material": i}]}));
        nodes.push(json!({"name": name, "mesh": i}));
    }
    let mut text = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": (0..meshes.len()).collect::<Vec<_>>()}],
        "nodes": nodes, "meshes": shapes, "materials": materials, "buffers": [{"byteLength": data.len()}],
        "bufferViews": views, "accessors": accessors
    })
    .to_string();
    while !text.len().is_multiple_of(4) {
        text.push(' ');
    }
    let mut out = b"glTF".to_vec();
    out.extend([2, (28 + text.len() + data.len()) as u32, text.len() as u32].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"JSON");
    out.extend(text.as_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(data);
    std::fs::write(path, out).unwrap();
}
