// The surface of the rock: grey stone with a grain, and moss where it faces the sky. The
// parameters are those of materials/rock.material-type.atl; the pattern is read from the point in
// the rock's own space, so it stays on the rock and needs no picture.
import atlas::surface;

// A number from 0 to 1 for each cell of a grid, the same on every graphics card.
fn cell_value(cell: vec3<i32>) -> f32 {
    var h = u32(cell.x) * 73856093u ^ u32(cell.y) * 19349663u ^ u32(cell.z) * 83492791u;
    h = (h ^ (h >> 15u)) * 2246822519u;
    return f32((h ^ (h >> 13u)) & 65535u) / 65535.0;
}

// The values of the eight cells around `p`, blended.
fn noise(p: vec3<f32>) -> f32 {
    let base = floor(p);
    let cell = vec3<i32>(base);
    let t = smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), p - base);
    var rows: array<f32, 4>;
    for (var i = 0; i < 4; i++) {
        let row = cell + vec3<i32>(0, i & 1, i >> 1u);
        rows[i] = mix(cell_value(row), cell_value(row + vec3<i32>(1, 0, 0)), t.x);
    }
    return mix(mix(rows[0], rows[1], t.y), mix(rows[2], rows[3], t.y), t.z);
}

fn surface(input: SurfaceInput) -> SurfaceOutput {
    var out = surface_defaults(input);
    let p = input.position * params_grain();
    let coarse = noise(p);
    let fine = noise(p * 4.0);
    let stone = params_stone().rgb * (0.55 + 0.6 * coarse + 0.3 * fine);
    // Moss grows from the top down as `moss` rises, with an edge as rough as the stone.
    let height = input.normal.y + 0.5 * (coarse - 0.5) + 0.3 * (fine - 0.5);
    let edge = 1.0 - 1.4 * params_moss();
    let moss = smoothstep(edge, edge + 0.25, height);
    out.base_color = mix(stone, params_moss_color().rgb * (0.6 + 0.8 * fine), moss);
    out.roughness = mix(0.75, 0.95, moss);
    out.occlusion = 0.6 + 0.4 * coarse;
    return out;
}
