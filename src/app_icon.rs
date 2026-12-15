//! Rigview's icon, drawn in code: a gauge on a dark rounded square.
//! Used by build.rs for the .exe icon and by main.rs for the window icon.

/// RGBA pixels, `size` x `size`, smoothed with 4x4 supersampling.
pub fn rgba(size: u32) -> Vec<u8> {
    const SS: u32 = 4;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32;
                    if let Some([r, g, b]) = sample(x, y) {
                        acc[0] += r as f32;
                        acc[1] += g as f32;
                        acc[2] += b as f32;
                        acc[3] += 1.0;
                    }
                }
            }
            let a = acc[3];
            let n = (SS * SS) as f32;
            if a == 0.0 {
                out.extend([0, 0, 0, 0]);
            } else {
                out.extend([
                    (acc[0] / a) as u8,
                    (acc[1] / a) as u8,
                    (acc[2] / a) as u8,
                    (a / n * 255.0) as u8,
                ]);
            }
        }
    }
    out
}

/// Color at a point in the unit square, or `None` where the icon is transparent.
fn sample(x: f32, y: f32) -> Option<[u8; 3]> {
    const BG: [u8; 3] = [0x0E, 0x12, 0x23];
    const TRACK: [u8; 3] = [0x1E, 0x29, 0x3B];
    const GREEN: [u8; 3] = [0x22, 0xC5, 0x5E];
    const WHITE: [u8; 3] = [0xF8, 0xFA, 0xFC];

    // Rounded square.
    let (lo, hi, radius) = (0.03, 0.97, 0.22);
    let cx = x.clamp(lo + radius, hi - radius);
    let cy = y.clamp(lo + radius, hi - radius);
    if !(lo..=hi).contains(&x) || !(lo..=hi).contains(&y) || (x - cx).hypot(y - cy) > radius {
        return None;
    }

    let (gx, gy) = (0.5, 0.57);
    let (dx, dy) = (x - gx, gy - y); // y up
    let dist = dx.hypot(dy);
    let angle = dy.atan2(dx).to_degrees(); // 0° = right, 90° = up
    let needle_deg: f32 = 50.0;

    // Needle from the center toward `needle_deg`, with a round hub.
    let (nx, ny) = (
        needle_deg.to_radians().cos() * 0.25,
        needle_deg.to_radians().sin() * 0.25,
    );
    let t = ((dx * nx + dy * ny) / (nx * nx + ny * ny)).clamp(0.0, 1.0);
    if (dx - nx * t).hypot(dy - ny * t) < 0.032 || dist < 0.065 {
        return Some(WHITE);
    }

    // Gauge arc from 210° (lower left) round the top to -30° (lower right); green up to the needle.
    if (0.27..=0.35).contains(&dist) && !(-150.0..-30.0).contains(&angle) {
        let along = if angle < -90.0 { angle + 360.0 } else { angle }; // 210 → -30, decreasing
        return Some(if along >= needle_deg { GREEN } else { TRACK });
    }
    Some(BG)
}
