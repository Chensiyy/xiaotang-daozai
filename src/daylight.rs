//! 活天光：岛体的光线、颜色和水痕跟着当前时间与天气走。
//! GPU 可用时交给透镜着色器折射桌面，否则在这里画出同样的光线。
use crate::model::Dock;
use eframe::egui::{self, pos2, vec2, Color32, Rect, Vec2};

/// 设置里可以固定看某一种天光，默认跟随实际天气。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scene { #[default] Auto, Clear, Dusk, Rain, Snow, Night }

impl Scene {
    pub const ALL: [Self; 6] = [Self::Auto, Self::Clear, Self::Dusk, Self::Rain, Self::Snow, Self::Night];
    pub fn key(self) -> &'static str { match self { Self::Auto => "auto", Self::Clear => "clear", Self::Dusk => "dusk", Self::Rain => "rain", Self::Snow => "snow", Self::Night => "night" } }
    pub fn parse(key: &str) -> Self { Self::ALL.into_iter().find(|scene| scene.key() == key).unwrap_or_default() }
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => crate::tr!("跟随天气", "Live"), Self::Clear => crate::tr!("晴", "Clear"), Self::Dusk => crate::tr!("日落", "Sunset"),
            Self::Rain => crate::tr!("雨", "Rain"), Self::Snow => crate::tr!("雪", "Snow"), Self::Night => crate::tr!("夜", "Night"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Light {
    /// 从岛体指向光源的方向（屏幕坐标，向下为正）。
    pub direction: [f32; 2],
    /// 光源颜色乘强度。
    pub sun: [f32; 3],
    pub sky: [f32; 3],
    pub rain: f32,
    pub snow: f32,
}

/// 一天中的天空底色：时刻、0..255 颜色。日出固定在 6 点，日落固定在 18 点。
const SKY: [(f32, [f32; 3]); 8] = [
    (0.0, [13.0, 23.0, 56.0]), (5.0, [74.0, 63.0, 120.0]), (7.5, [169.0, 193.0, 221.0]), (12.0, [122.0, 184.0, 232.0]),
    (16.0, [159.0, 191.0, 214.0]), (18.0, [194.0, 89.0, 123.0]), (20.0, [35.0, 42.0, 92.0]), (24.0, [13.0, 23.0, 56.0]),
];

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) }

fn hours(text: Option<&str>) -> Option<f32> {
    let (hour, minute) = text?.split_once(':')?;
    Some(hour.trim().parse::<f32>().ok()? + minute.get(..2)?.parse::<f32>().ok()? / 60.0)
}

/// 把当地时刻换算成「6 点日出、18 点日落」的时刻，冬夏都准。
fn solar_hour(hour: f32, sunrise: f32, sunset: f32) -> f32 {
    if !(1.0..23.0).contains(&(sunset - sunrise)) { return hour; }
    if (sunrise..sunset).contains(&hour) { return 6.0 + 12.0 * (hour - sunrise) / (sunset - sunrise); }
    (18.0 + 12.0 * (hour - sunset).rem_euclid(24.0) / (24.0 - sunset + sunrise)).rem_euclid(24.0)
}

pub(crate) fn light(scene: Scene, clock: &str, weather: Option<&crate::weather::Snapshot>) -> Light {
    use crate::weather::Kind;
    let (hour, kind) = match scene {
        Scene::Auto => {
            let hour = hours(Some(clock)).unwrap_or(12.0);
            let rise = weather.and_then(|now| hours(now.sunrise.as_deref())).unwrap_or(6.0);
            let set = weather.and_then(|now| hours(now.sunset.as_deref())).unwrap_or(18.0);
            (solar_hour(hour, rise, set), weather.map(|now| crate::weather::kind(now.code, now.day)))
        }
        Scene::Clear => (10.0, None),
        Scene::Dusk => (17.4, None),
        Scene::Rain => (15.0, Some(Kind::Rain)),
        Scene::Snow => (10.0, Some(Kind::Snow)),
        Scene::Night => (22.5, None),
    };
    let rain = match kind { Some(Kind::Rain | Kind::Shower | Kind::Thunder) => 1.0, Some(Kind::Drizzle) => 0.55, _ => 0.0 };
    let snow = if kind == Some(Kind::Snow) { 1.0 } else { 0.0 };
    let gray = match kind { Some(Kind::Cloud | Kind::Fog) => 0.6, _ => f32::max(rain, snow) };

    let next = SKY.iter().position(|key| key.0 > hour).unwrap_or(SKY.len() - 1).max(1);
    let (from, to) = (SKY[next - 1], SKY[next]);
    let day = ((hour - 5.0).min(19.5 - hour) / 2.0).clamp(0.0, 1.0);
    let sky = mix(mix(from.1, to.1, (hour - from.0) / (to.0 - from.0)), if snow > 0.0 { mix([42.0, 53.0, 80.0], [176.0, 193.0, 211.0], day) } else { mix([29.0, 37.0, 54.0], [108.0, 124.0, 140.0], day) }, 0.8 * gray);

    let up = hour > 6.0 && hour < 18.0;
    let travel = if up { (hour - 6.0) / 12.0 } else { ((hour + 6.0) % 24.0) / 12.0 };
    let height = (std::f32::consts::PI * travel).sin();
    let mut sun = if up { mix([255.0, 250.0, 240.0], [255.0, 150.0, 74.0], (1.0 - height).powf(1.3)) } else { [150.0, 180.0, 235.0] };
    let mut power = if up { 1.0 } else { 0.62 };
    if snow > 0.0 { sun = mix(sun, [235.0, 243.0, 255.0], 0.8); power *= 0.8; }
    else if gray > 0.0 { sun = mix(sun, [190.0, 210.0, 230.0], 0.8 * gray); power *= 1.0 - 0.4 * gray; }
    let toward = vec2((0.1 + 0.8 * travel - 0.5) * 1.78, 0.62 - 0.5 * height - 0.48).normalized();
    Light { direction: [toward.x, toward.y], sun: sun.map(|v| v / 255.0 * power), sky: sky.map(|v| v / 255.0), rain, snow }
}

impl Light {
    /// 贴着屏幕边缘的岛只有朝内的一侧看得见，光从那一侧进来。
    fn facing(self, dock: Dock, pill: bool) -> [f32; 2] {
        let [x, y] = self.direction;
        match dock { Dock::Top if !pill => [x, y.abs().max(0.18)], Dock::Bottom if !pill => [x, -y.abs().max(0.18)], _ => [x, y] }
    }

    /// 着色器参数 2..=13，0 和 1 由透镜本身使用。
    pub(crate) fn params(self, motion: bool, dock: Dock, pill: bool) -> [f32; 32] {
        let direction = self.facing(dock, pill);
        let mut params = [0.0; 32];
        params[0] = f32::from(u8::from(motion));
        params[2] = 1.0;
        params[3..5].copy_from_slice(&direction);
        params[5..8].copy_from_slice(&self.sun);
        params[8] = self.rain;
        params[9] = self.snow;
        params[10..13].copy_from_slice(&self.sky);
        params[13] = if dock == Dock::Top && !pill { 1.0 } else { -1.0 };
        params
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(self, painter: &egui::Painter, rect: Rect, radius: f32, notch: Option<(Dock, f32, f32)>, dock: Dock, time: f64, brightness: f32, feather: f32) {
        use crate::animated_skin::{halo_coverage, noise, shade_body};
        let radius = radius.min(rect.width().min(rect.height()) * 0.5);
        let [dx, dy] = self.facing(dock, notch.is_none());
        let sway = 0.03 * (time * 0.35).sin() as f32;
        // 展开后面积大，光斑收着点，文字始终压得住底色。
        let strength = brightness * if rect.height() > 60.0 { 62.0 } else { 92.0 };
        shade_body(painter, rect, radius, notch, feather, &|x, y| {
            let (u, v) = (x - 0.5 - 0.40 * dx - sway, y - 0.5 - 0.62 * dy);
            let pool = (-(u * u / 0.075 + v * v / 0.30)).exp();
            let bounce = 0.16 * (-((x - 0.5 + 0.42 * dx).powi(2) / 0.03 + (y - 0.5 + 0.55 * dy).powi(2) / 0.20)).exp();
            let edge = 0.30 * ((y - 0.5) * dy.signum() * 2.0).max(0.0).powi(8);
            let channel = |base: f32, i: usize| (base + 20.0 * self.sky[i] * brightness + strength * self.sun[i] * (pool + bounce + edge * pool.sqrt())).clamp(0.0, 255.0) as u8;
            Color32::from_rgb(channel(12.0, 0), channel(14.0, 1), channel(20.0, 2))
        });
        let white = |alpha: f32| Color32::from_rgba_unmultiplied(235, 243, 255, (alpha.clamp(0.0, 1.0) * 255.0) as u8);
        if self.rain > 0.0 {
            let count = (rect.area() / 420.0 * self.rain).clamp(8.0, 150.0) as u32;
            for i in 0..count {
                let seed = i * 5 + 901;
                let runs = i % 9 == 0;
                let life = ((time * if runs { 0.11 } else { 0.045 }) + f64::from(noise(seed))).fract() as f32;
                let y = if runs { life * 1.1 } else { noise(seed + 2) };
                let center = rect.min + vec2(noise(seed + 1) * rect.width(), y * rect.height());
                let size = (0.7 + 1.5 * noise(seed + 3)) * if runs { 1.25 } else { (life * 8.0).min(1.0) * ((1.0 - life) * 7.0).min(1.0) };
                let cover = halo_coverage(rect, radius, center, size + 0.8) * self.rain;
                if cover < 0.05 || size < 0.3 { continue; }
                if runs { painter.line_segment([center - vec2(0.0, (rect.height() * 0.22).min(18.0)), center], egui::Stroke::new(size * 0.7, white(0.05 * cover))); }
                painter.circle_filled(center, size, white(0.13 * cover));
                painter.circle_filled(center + Vec2::new(dx, dy) * size * 0.42, size * 0.42, white(0.55 * cover));
            }
        }
        if self.snow > 0.0 {
            let count = (rect.area() / 700.0).clamp(8.0, 90.0) as u32;
            for i in 0..count {
                let seed = i * 5 + 1301;
                let fall = (time * f64::from(0.035 + 0.05 * noise(seed)) + f64::from(noise(seed + 1))).fract() as f32;
                let drift = ((time * 0.6) as f32 + noise(seed + 2) * 6.3).sin() * 4.0;
                let center = pos2(rect.left() + noise(seed + 3) * rect.width() + drift, rect.top() + fall * rect.height());
                let size = 0.5 + 0.8 * noise(seed + 4);
                let cover = halo_coverage(rect, radius, center, size + 0.6);
                if cover > 0.05 { painter.circle_filled(center, size, white(0.42 * cover)); }
            }
            // 看得见的那条边积一层薄雪。
            let bottom = dock == Dock::Top && notch.is_some();
            let (left, right) = (rect.left() + radius * 0.7, rect.right() - radius * 0.7);
            let edge = if bottom { rect.bottom() } else { rect.top() };
            let steps = ((right - left) / 3.0).max(2.0) as u32;
            let wave = |x: f32| 0.5 + 0.28 * (x * 0.11).sin() + 0.22 * (x * 0.31 + 1.7).sin();
            let mut mesh = egui::Mesh::default();
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let x = left + (right - left) * t;
                let depth = (1.0 + 2.6 * wave(x - rect.left())) * (t.min(1.0 - t) * 8.0).min(1.0);
                mesh.colored_vertex(pos2(x, edge), white(0.82 * brightness.max(0.7)));
                mesh.colored_vertex(pos2(x, if bottom { edge - depth } else { edge + depth }), white(0.30));
                if i > 0 { let v = i * 2; mesh.add_triangle(v - 2, v - 1, v); mesh.add_triangle(v - 1, v, v + 1); }
            }
            painter.add(egui::Shape::mesh(mesh));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(scene: Scene) -> Light { light(scene, "12:00:00", None) }

    #[test]
    fn light_follows_time_and_weather() {
        let (dusk, night, noon) = (at(Scene::Dusk), at(Scene::Night), at(Scene::Clear));
        assert!(dusk.sun[0] > dusk.sun[2] * 1.8, "日落偏橙：{dusk:?}");
        assert!(night.sun[2] > night.sun[0], "月光偏蓝");
        assert!(noon.sky.iter().sum::<f32>() > night.sky.iter().sum::<f32>() * 2.0);
        assert!(at(Scene::Rain).rain > 0.9 && at(Scene::Snow).snow > 0.9 && noon.rain + noon.snow == 0.0);
        // 上午光从左边来，下午从右边来。
        assert!(light(Scene::Auto, "08:00:00", None).direction[0] < -0.2 && light(Scene::Auto, "16:00:00", None).direction[0] > 0.2);
        let weather = crate::weather::Snapshot { code: 63, day: true, sunrise: Some("07:50".into()), sunset: Some("16:40".into()), ..Default::default() };
        let winter = light(Scene::Auto, "17:30:00", Some(&weather));
        assert!(winter.rain > 0.9 && winter.sun[2] > winter.sun[0], "冬天五点半已经入夜");
    }

    #[test]
    fn solar_time_is_continuous_and_scene_keys_round_trip() {
        for (hour, expected) in [(7.0, 6.0), (17.0, 18.0), (12.0, 12.0), (0.0, 0.0)] { assert!((solar_hour(hour, 7.0, 17.0) - expected).abs() < 0.01, "{hour}"); }
        for scene in Scene::ALL { assert_eq!(Scene::parse(scene.key()), scene); }
    }
}
