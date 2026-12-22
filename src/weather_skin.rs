//! 落雪和细雨皮肤。雪积在下沿、雨落到下沿的水面，岛停靠在哪一边都一样。
use crate::animated_skin::{halo_coverage, noise, shade_body};
use crate::model::{Dock, Skin};
use eframe::egui::{self, pos2, vec2, Color32, Mesh, Pos2, Rect, Vec2};

/// 雨丝的倾斜程度：每下落一点，向左偏多少。
const SLANT: f32 = 0.17;

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(painter: &egui::Painter, rect: Rect, radius: f32, notch: Option<(Dock, f32, f32)>, skin: Skin, time: f64, brightness: f32, feather: f32) {
    let floor = Floor::new(rect, radius, notch.map(|(dock, ..)| dock));
    // 展开后文字多，天气退到后面一些。
    let quiet = 1.0 - 0.55 * ((rect.height() - 40.0) / 100.0).clamp(0.0, 1.0);
    let tone = brightness * quiet;
    let mix = |top: [f32; 3], bottom: [f32; 3], t: f32| {
        let channel = |i: usize| (top[i] + (bottom[i] - top[i]) * t).round() as u8;
        Color32::from_rgb(channel(0), channel(1), channel(2))
    };
    let mut mesh = Mesh::default();
    if skin == Skin::Snow {
        shade_body(painter, rect, radius, notch, feather, &|x, y| {
            let drift = 0.10 * ((x * 5.0) + time as f32 * 0.12).sin();
            mix([13.0, 16.0, 27.0], [37.0, 47.0, 72.0], ((y - 0.15) / 0.85 + drift * y).clamp(0.0, 1.0).powf(1.5) * brightness.max(0.6))
        });
        snowfall(&mut mesh, rect, radius, time, tone);
        settled_snow(&mut mesh, &floor, brightness.max(0.6));
    } else {
        shade_body(painter, rect, radius, notch, feather, &|x, y| {
            let haze = 0.12 * ((x * 4.0) - time as f32 * 0.18).sin();
            mix([11.0, 15.0, 22.0], [27.0, 43.0, 58.0], ((y - 0.1) / 0.9 + haze * y).clamp(0.0, 1.0).powf(1.4) * brightness.max(0.6))
        });
        water(&mut mesh, &floor, time, brightness.max(0.6));
        rainfall(&mut mesh, rect, radius, &floor, time, tone);
    }
    if !mesh.is_empty() { painter.add(egui::Shape::mesh(mesh)); }
}

fn tint([r, g, b]: [u8; 3], alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

/// 岛体的下沿。左右圆角处向上收，雪和水面顺着这条线铺开。
struct Floor { left: f32, right: f32, bottom: f32, round_left: f32, round_right: f32 }

impl Floor {
    fn new(rect: Rect, radius: f32, dock: Option<Dock>) -> Self {
        // 贴着屏幕边的那一侧没有圆角。
        let (round_left, round_right) = match dock {
            Some(Dock::Bottom) => (0.0, 0.0),
            Some(Dock::Left) => (0.0, radius),
            Some(Dock::Right) => (radius, 0.0),
            _ => (radius, radius),
        };
        Self { left: rect.left(), right: rect.right(), bottom: rect.bottom(), round_left, round_right }
    }
    fn at(&self, x: f32) -> f32 {
        let lift = |inside: f32, radius: f32| if inside >= radius { 0.0 } else { radius - (radius * radius - (radius - inside.max(0.0)).powi(2)).max(0.0).sqrt() };
        self.bottom - lift(x - self.left, self.round_left).max(lift(self.right - x, self.round_right))
    }
    /// 从左到右逐点给出 `(x, 下沿, 到两端的距离占比)`。
    fn walk(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        let steps = ((self.right - self.left) / 2.0).ceil().max(4.0) as u32;
        (0..=steps).map(move |i| {
            let x = self.left + 0.6 + (self.right - self.left - 1.2) * i as f32 / steps as f32;
            (x, self.at(x) - 0.4)
        })
    }
}

/// 一条横向的带子，每个 x 给出从上到下的若干 `(y, 颜色)`。
fn ribbon<const N: usize>(mesh: &mut Mesh, columns: impl Iterator<Item = (f32, [(f32, Color32); N])>) {
    let base = mesh.vertices.len() as u32;
    let mut count = 0;
    for (x, rows) in columns {
        for (y, color) in rows { mesh.colored_vertex(pos2(x, y), color); }
        if count > 0 {
            for row in 0..N as u32 - 1 {
                let (a, b) = (base + (count - 1) * N as u32 + row, base + count * N as u32 + row);
                mesh.add_triangle(a, a + 1, b);
                mesh.add_triangle(a + 1, b + 1, b);
            }
        }
        count += 1;
    }
}

/// 中心亮、边缘淡出的圆点，近处的雪花因此像是虚焦。
fn soft_dot(mesh: &mut Mesh, center: Pos2, radius: Vec2, core: f32, color: Color32) {
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(center, color);
    const SIDES: u32 = 12;
    for i in 0..SIDES {
        let (sin, cos) = (std::f32::consts::TAU * i as f32 / SIDES as f32).sin_cos();
        mesh.colored_vertex(center + vec2(cos, sin) * radius * core, color);
        mesh.colored_vertex(center + vec2(cos, sin) * radius, Color32::TRANSPARENT);
    }
    for i in 0..SIDES {
        let (a, b) = (base + 1 + i * 2, base + 1 + (i + 1) % SIDES * 2);
        mesh.add_triangle(base, a, b);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(a + 1, b + 1, b);
    }
}

fn snowfall(mesh: &mut Mesh, rect: Rect, radius: f32, time: f64, tone: f32) {
    // 每层：面积密度、下落速度、大小、清晰程度、亮度、摆幅。
    for (layer, (density, speed, size, core, light, sway)) in [
        (900.0, 7.0, 0.75, 0.55, 0.42, 2.0),
        (1700.0, 12.0, 1.25, 0.45, 0.70, 4.5),
        (4600.0, 19.0, 2.5, 0.15, 0.55, 8.0),
    ].into_iter().enumerate() {
        let count = (rect.area() / density).clamp(3.0, 90.0) as u32;
        for i in 0..count {
            let seed = i * 6 + layer as u32 * 4001 + 17;
            let span = rect.height() + 8.0;
            let travel = time * f64::from(speed * (0.75 + 0.5 * noise(seed))) / f64::from(span) + f64::from(noise(seed + 1));
            let (round, fall) = (travel.floor(), travel.fract() as f32);
            // 每次落下换一个横向位置，不会一直沿同一条竖线。
            let column = noise(seed.wrapping_add((round as i64 as u32).wrapping_mul(977)));
            let swing = (time * (0.5 + 0.5 * f64::from(noise(seed + 3))) + f64::from(noise(seed + 4) * 6.3)).sin() as f32;
            let center = pos2(rect.left() + column * rect.width() + sway * swing, rect.top() - 4.0 + fall * span);
            let size = size * (0.75 + 0.5 * noise(seed + 5));
            let alpha = light * tone * halo_coverage(rect, radius, center, size);
            if alpha > 0.02 { soft_dot(mesh, center, Vec2::splat(size + 0.5), core, tint([232, 240, 255], alpha)); }
        }
    }
}

/// 下沿的积雪，两层起伏，后面一层偏蓝。
fn settled_snow(mesh: &mut Mesh, floor: &Floor, tone: f32) {
    // 面板底部有页码点，积雪始终比它矮。
    let thick = ((floor.right - floor.left) * 0.03).clamp(1.6, 3.6);
    for (phase, scale, top, body) in [(0.0, 1.35, 0.34, 0.30), (2.4, 0.95, 0.96, 0.80)] {
        ribbon(mesh, floor.walk().map(|(x, ground)| {
            let u = x - floor.left;
            let wave = 0.5 + 0.30 * (u * 0.047 + phase).sin() + 0.20 * (u * 0.131 + phase * 1.7).sin();
            // 雪面大体是平的，圆角处自然收成一角。
            let surface = floor.bottom - thick * scale * (0.55 + 0.75 * wave);
            let end = ((x - floor.left).min(floor.right - x) / 5.0).clamp(0.0, 1.0);
            let surface = surface.min(ground - 0.9 * thick * end);
            (x, [(surface - 0.7, Color32::TRANSPARENT), (surface, tint([240, 246, 255], top * tone * end)), (ground.max(surface), tint([184, 204, 236], body * tone * end))])
        }));
    }
}

const WATER: f32 = 2.6;

fn water(mesh: &mut Mesh, floor: &Floor, time: f64, tone: f32) {
    ribbon(mesh, floor.walk().map(|(x, ground)| {
        let u = f64::from(x - floor.left);
        let wave = (0.6 * (u * 0.09 + time * 1.3).sin() + 0.4 * (u * 0.21 - time * 1.9).sin()) as f32;
        let end = ((x - floor.left).min(floor.right - x) / 14.0).clamp(0.0, 1.0);
        let surface = ground - (WATER + 0.35 * wave) * end;
        let gleam = 0.24 + 0.16 * wave;
        (x, [(surface - 0.8, Color32::TRANSPARENT), (surface, tint([176, 212, 236], gleam * tone * end)), (ground.max(surface), tint([72, 116, 150], 0.20 * tone * end))])
    }));
}

/// 从透明的尾到亮的头，两侧向外淡出。
fn streak(mesh: &mut Mesh, head: Pos2, length: f32, width: f32, color: Color32) {
    let tail = head + vec2(SLANT, -1.0) * length;
    let side = vec2(width, 0.0);
    let base = mesh.vertices.len() as u32;
    for (pos, color) in [(tail, Color32::TRANSPARENT), (head - side, Color32::TRANSPARENT), (head, color), (head + side, Color32::TRANSPARENT), (head + vec2(-SLANT, 1.0) * width, Color32::TRANSPARENT)] { mesh.colored_vertex(pos, color); }
    for [a, b, c] in [[0, 1, 2], [0, 2, 3], [1, 4, 2], [2, 4, 3]] { mesh.add_triangle(base + a, base + b, base + c); }
}

fn rainfall(mesh: &mut Mesh, rect: Rect, radius: f32, floor: &Floor, time: f64, tone: f32) {
    let small = (rect.height() / 60.0).clamp(0.55, 1.0);
    // 每层：每条雨丝占的宽度、速度、长度、粗细、亮度。只有最近一层会溅起水花。
    for (layer, (every, speed, length, width, light)) in [
        (6.5, 105.0, 9.0, 0.55, 0.26),
        (11.0, 165.0, 15.0, 0.75, 0.40),
        (24.0, 235.0, 24.0, 1.0, 0.62),
    ].into_iter().enumerate() {
        let (length, speed) = (length * small, speed * small);
        // 面板高时同一列需要多条雨丝，密度才和收起时接近。
        let rows = (rect.height() / 60.0).ceil().clamp(1.0, 4.0);
        let count = (rect.width() / every * rows).clamp(5.0, 170.0) as u32;
        for i in 0..count {
            let seed = i * 5 + layer as u32 * 7001 + 53;
            let fall_time = (rect.height() + length) / (speed * (0.9 + 0.2 * noise(seed)));
            // 落地后留出时间给涟漪，再隔一会儿落下一滴。
            let cycle = fall_time.max(0.25) + 0.45 + 0.5 * noise(seed + 1);
            let clock = time / f64::from(cycle) + f64::from(noise(seed + 2));
            let (round, elapsed) = (clock.floor(), clock.fract() as f32 * cycle);
            let land_x = rect.left() + rect.width() * (0.02 + 0.96 * noise(seed.wrapping_add((round as i64 as u32).wrapping_mul(1543))));
            let ground = floor.at(land_x) - WATER * 0.7;
            let head = pos2(land_x, ground) - vec2(-SLANT, 1.0) * (fall_time - elapsed) * ((ground - rect.top() + length) / fall_time);
            if elapsed < fall_time {
                let middle = head + vec2(SLANT, -1.0) * length * 0.4;
                let alpha = light * tone * halo_coverage(rect, radius, middle, width).min((ground - head.y + 6.0).clamp(0.0, 6.0) / 6.0);
                if alpha > 0.015 && head.y > rect.top() {
                    let length = length.min(head.y - rect.top());
                    streak(mesh, head, length, width, tint([186, 214, 238], alpha));
                }
            } else if layer > 0 {
                let age = (elapsed - fall_time) / 0.45;
                if age >= 1.0 || land_x < rect.left() + (radius * 0.6).max(8.0) || land_x > rect.right() - (radius * 0.6).max(8.0) { continue; }
                let near = layer == 2;
                splash(mesh, pos2(land_x, ground), age, if near { 1.0 } else { 0.55 } * small, tone.max(0.45) * if near { 0.75 } else { 0.4 }, seed);
            }
        }
    }
}

/// 雨滴落到水面：一圈扁的涟漪向外散开，几粒水珠弹起再落下。
fn splash(mesh: &mut Mesh, at: Pos2, age: f32, scale: f32, light: f32, seed: u32) {
    let fade = (1.0 - age).powi(2) * light;
    let reach = vec2(1.0 + 7.0 * age.sqrt(), 0.35 + 1.2 * age.sqrt()) * scale;
    let base = mesh.vertices.len() as u32;
    const SIDES: u32 = 16;
    for i in 0..SIDES {
        let (sin, cos) = (std::f32::consts::TAU * i as f32 / SIDES as f32).sin_cos();
        let around = vec2(cos, sin);
        for (grow, alpha) in [(-0.55, 0.0), (0.0, fade), (0.55, 0.0)] { mesh.colored_vertex(at + around * (reach + Vec2::splat(grow)).max(Vec2::ZERO), tint([206, 230, 246], alpha)); }
    }
    for i in 0..SIDES {
        let (a, b) = (base + i * 3, base + (i + 1) % SIDES * 3);
        for row in 0..2 { mesh.add_triangle(a + row, a + row + 1, b + row); mesh.add_triangle(a + row + 1, b + row + 1, b + row); }
    }
    for drop in 0..3 {
        let side = (drop as f32 - 1.0) * 0.8 + noise(seed + 11 + drop) - 0.5;
        let height = (4.5 + 4.0 * noise(seed + 21 + drop)) * scale;
        let pos = at + vec2(side * 6.0 * age * scale, -height * 4.0 * age * (1.0 - age));
        soft_dot(mesh, pos, Vec2::splat(0.95 * scale + 0.25), 0.4, tint([222, 238, 250], light * (1.0 - age)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_follows_the_corners_that_are_actually_round() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 100.0));
        let free = Floor::new(rect, 20.0, None);
        assert_eq!((free.at(110.0), free.at(10.0)), (120.0, 100.0));
        let taskbar = Floor::new(rect, 20.0, Some(Dock::Bottom));
        assert_eq!(taskbar.at(10.0), 120.0, "贴着屏幕下边时没有下圆角");
        let left = Floor::new(rect, 20.0, Some(Dock::Left));
        assert!(left.at(10.0) == 120.0 && left.at(210.0) == 100.0);
    }

    #[test]
    fn snow_and_water_rest_on_the_bottom_for_every_dock() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(180.0, 34.0));
        for dock in [None, Some(Dock::Top), Some(Dock::Bottom), Some(Dock::Left), Some(Dock::Right)] {
            let floor = Floor::new(rect, 15.0, dock);
            for snow in [true, false] {
                let mut mesh = Mesh::default();
                if snow { settled_snow(&mut mesh, &floor, 1.0); } else { water(&mut mesh, &floor, 3.0, 1.0); }
                let middle: Vec<_> = mesh.vertices.iter().filter(|v| (60.0..120.0).contains(&v.pos.x) && v.color.a() > 0).collect();
                assert!(!middle.is_empty() && middle.iter().all(|v| v.pos.y > 25.0 && v.pos.y <= 34.0), "{dock:?}");
            }
        }
    }

    #[test]
    fn rain_keeps_moving() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(180.0, 34.0));
        let floor = Floor::new(rect, 15.0, None);
        let frame = |time| { let mut mesh = Mesh::default(); rainfall(&mut mesh, rect, 15.0, &floor, time, 1.0); mesh.vertices };
        let (a, b) = (frame(5.0), frame(5.05));
        assert!(!a.is_empty() && a != b);
    }
}
