// 内置暗色透镜。棚灯光学移植自 Brooklyn Nicholson 的 Lumen Glass Lens（MIT，见第三方许可）。
const LENS_BASE: vec3<f32> = vec3<f32>(16.0, 17.0, 22.0) / 255.0;
const LENS_PEARL: vec3<f32> = vec3<f32>(244.0, 236.0, 230.0) / 255.0;
const LENS_ICE: vec3<f32> = vec3<f32>(172.0, 202.0, 245.0) / 255.0;
const LENS_HEIGHT: f32 = 600.0;

fn studio_surface(p: vec2<f32>, extent: vec2<f32>, corner: f32) -> vec3<f32> {
    let q = abs(p) - extent * 0.5 + vec2<f32>(corner);
    let outside = max(q, vec2<f32>(0.0));
    let outside_length = length(outside);
    if (outside_length > 0.0) {
        return vec3<f32>(outside_length - corner, outside / outside_length * sign(p));
    }
    // 平面交接处用光滑的内部光学深度和法线，折射会在角部聚成亮斑。
    let gap = max(-q, vec2<f32>(0.0));
    let span = max(length(gap), 0.0001);
    let weight = gap.yx / span;
    let slope = weight * weight * weight;
    let normal = slope / max(length(slope), 0.0001) * sign(p);
    return vec3<f32>(-corner - gap.x * gap.y / span, normal);
}

fn studio_profile(depth: f32, height: f32) -> f32 {
    let t = clamp(depth / height, 0.0, 1.0);
    return 1.0 - sqrt(t * (2.0 - t));
}

fn studio_light(p: vec2<f32>, extent: vec2<f32>, angle: f32, wave: f32, drift: f32) -> vec3<f32> {
    let x = p.x / extent.x;
    let y = p.y / LENS_HEIGHT;
    let crest = -0.29 + 0.10 * cos(x * 6.0 + 0.82 * wave) + 0.05 * sin(13.0 * x - angle) + 0.019 * drift;
    let foot = 0.265 + 0.11 * sin(6.0 * x + 0.6 * drift) - 0.06 * cos(12.0 * x + angle) + 0.017 * wave;
    let a = y - crest;
    let b = y - foot;
    let left = x + 0.28 - 0.08 * wave;
    let right = x - 0.28 - 0.07 * drift;
    let top = exp(-19.0 * left * left)
        * (0.45 * exp(-a * a * 140.0) + 0.64 * exp(-abs(a - 0.018) * 100.0) + 0.28 * exp(-abs(a + 0.046) * 94.0));
    let bottom = exp(-21.0 * right * right)
        * (0.29 * exp(-b * b * 145.0) + 0.72 * exp(-abs(b) * 87.0) + 0.38 * exp(-abs(b - 0.06) * 100.0));
    let side = abs(x) - (0.412 + 0.025 * sin(5.0 * y + angle));
    let edge = exp(-abs(side) * 112.0) * (0.34 + 0.35 * cos(4.8 * y + 1.2 * wave));
    let veil_y = y + 0.35;
    let veil = 0.035 + 0.052 * exp(-8.0 * veil_y * veil_y);
    return (LENS_PEARL - LENS_BASE) * veil + LENS_PEARL * (top + edge * 0.6) + LENS_ICE * (bottom + edge * 0.4);
}

fn studio_highlight(distance: f32, aa: f32, angle: f32, height: f32, cutoff: f32, amount: f32, taper: f32) -> f32 {
    let depth = -distance;
    let falloff = mix(select(0.0, 1.0, depth < height), 1.0 - clamp(depth / height, 0.0, 1.0), taper);
    let band = clamp(0.5 + depth / aa, 0.0, 1.0) * clamp(0.5 + (height - depth) / aa, 0.0, 1.0);
    let angular = clamp((angle - cutoff) / (1.0 - cutoff), 0.0, 1.0);
    let h = falloff * band * angular;
    return h / (1.0 + (1.0 / amount - 2.0) * (1.0 - h));
}

fn studio_reflections(uv: vec2<f32>, size: vec2<f32>, phase: f32, open: f32, distance: f32, body_normal: vec2<f32>) -> vec3<f32> {
    let horizontal = size.x >= size.y;
    let oriented_size = select(size.yx, size, horizontal);
    let aspect = oriented_size.x / oriented_size.y;
    let extent = vec2<f32>(LENS_HEIGHT * mix(clamp(aspect, 2.35, 5.0), aspect, open), LENS_HEIGHT);
    let scale = LENS_HEIGHT / oriented_size.y;
    let corner = mix(175.0, clamp(frame.shape.x * scale, 0.0, LENS_HEIGHT * 0.5), open);
    let p = (select(uv.yx, uv, horizontal) - vec2<f32>(0.5)) * extent;
    let surface = studio_surface(p, extent, corner);
    // 刘海常驻时也用宿主的距离和法线，避免光学圆角截断肩部的反光。
    let body_depth = distance * scale;
    let outline_weight = select(open, 1.0, frame.notch.z > 0.5);
    let edge = outline_weight * (1.0 - smoothstep(12.0, clamp(corner * 0.8, 32.0, 96.0), -body_depth));
    let d = mix(surface.x, body_depth, edge);
    let direction = mix(surface.yz, select(body_normal.yx, body_normal, horizontal), edge);
    let normal = direction / max(length(direction), 0.0001);
    let angle = phase - 1.5707963;
    let wave = sin(angle);
    let drift = cos(angle);
    let source = p - normal * (190.0 * studio_profile(max(-d, 0.0), 100.0));
    let spread = normal.yx * (4.0 * studio_profile(-d - 50.0, 300.0));
    var light = vec3<f32>(0.0);
    // 把同一组折叠灯带按七个波段沿光学法线取样。
    for (var i = 0; i < 7; i += 1) {
        let band = 1.0 - f32(i) / 3.0;
        let weights = vec3<f32>(max(band, 0.0) * 0.5, (1.0 - abs(band)) / 3.0, max(-band, 0.0) * 0.5);
        light += studio_light(source + spread * band, extent, angle, wave, drift) * weights;
    }
    let aa = max(dot(abs(normal), extent / oriented_size), 0.3);
    let key_angle = -0.68 + 0.56 * wave;
    let key = vec2<f32>(sin(key_angle), -cos(key_angle));
    let key_alignment = dot(normal, key);
    let side_alignment = dot(normal, vec2<f32>(key.y, -key.x));
    let bevel = studio_highlight(d, aa, side_alignment, 54.0, -0.5, 0.02, 0.75)
        + studio_highlight(d, aa, -side_alignment, 54.0, -0.5, 0.02, 0.75);
    let sharp = studio_highlight(d, aa, key_alignment, 6.0, 0.5, 0.08, 1.0)
        + studio_highlight(d, aa, -key_alignment, 6.0, 0.5, 0.08, 1.0);
    let diffuse = studio_highlight(d, aa, key_alignment, 108.0, -0.5, 0.018, 1.0)
        + studio_highlight(d, aa, -key_alignment, 108.0, -0.5, 0.018, 1.0);
    let shaped = light * (1.0 - 0.65 * bevel * (vec3<f32>(3.0) - 2.0 * (LENS_BASE + light)))
        + vec3<f32>(0.65 * sharp + diffuse - sharp * diffuse);
    // 宿主轮廓负责裁剪，光学轮廓外的柔光自行消退。
    return shaped * (1.0 - smoothstep(0.0, 24.0, d));
}

// ---------- 活天光：同一块透镜，光线、水珠和积雪由时间与天气给出 ----------
fn day_hash(q: vec2<f32>) -> f32 {
    var v = fract(q * vec2<f32>(123.34, 456.21));
    v += dot(v, v + 45.32);
    return fract(v.x * v.y);
}
fn day_hash3(q: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(day_hash(q), day_hash(q + 17.1), day_hash(q + 41.7));
}
fn day_noise(q: vec2<f32>) -> f32 {
    let i = floor(q);
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(mix(day_hash(i), day_hash(i + vec2<f32>(1.0, 0.0)), s.x),
        mix(day_hash(i + vec2<f32>(0.0, 1.0)), day_hash(i + 1.0), s.x), s.y);
}
fn fall(high: f32, low: f32, v: f32) -> f32 {
    return 1.0 - smoothstep(low, high, v);
}
fn day_pick(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return select(a, b, b.z > a.z);
}
// 停在玻璃上的小水珠：xy 为珠内坐标，z 为覆盖，w 为半径。
fn day_bead(q: vec2<f32>, s: f32, k: f32, t: f32) -> vec4<f32> {
    let h = day_hash3(floor(q / s) + k);
    let life = fract(t * 0.045 + h.z);
    let r = (0.11 + 0.2 * h.x) * smoothstep(0.0, 0.12, life) * fall(1.0, 0.85, life);
    var v = fract(q / s) - 0.5 - (h.xy - 0.5) * 0.55;
    v.y *= 0.88;
    return vec4<f32>(v / max(r, 0.01), fall(r, r * 0.72, length(v)) * step(0.02, r) * step(0.3, h.y), r * s);
}
// 顺着玻璃滑下来的水珠和它留下的细小水迹。
fn day_run(q: vec2<f32>, w: f32, height: f32, t: f32) -> vec4<f32> {
    let id = floor(q.x / w);
    let h = day_hash3(vec2<f32>(id, 2.0));
    var y = fract(t * (0.045 + 0.05 * h.x) + h.y);
    y = (y + 0.035 * sin(y * 31.0)) * (height + 90.0) - 30.0;
    let x = (id + 0.5) * w + (h.z - 0.5) * w * 0.5 + sin(q.y * 0.09 + h.x * 9.0) * 1.6;
    var v = q - vec2<f32>(x, y);
    let r = 2.6 + 1.8 * h.z;
    v.y *= select(1.0, 0.62, v.y < 0.0);
    let head = vec4<f32>(v / r, fall(r, r * 0.72, length(v)), r);
    let above = y - q.y;
    let s = 1.7 * fall(110.0, 0.0, above) * step(5.0, above);
    let z = vec2<f32>(q.x - x, (q.y - floor(q.y / 12.0) * 12.0) - 6.0);
    return day_pick(head, vec4<f32>(z / max(s, 0.01), select(0.0, fall(s, s * 0.6, length(z)), s > 0.3), s));
}
fn day_blur(p: vec2<f32>, r: f32) -> vec3<f32> {
    var sum = sample_backdrop(p) * 2.0;
    for (var i = 0; i < 8; i += 1) {
        let a = f32(i) * 0.7853982;
        sum += sample_backdrop(p + vec2<f32>(cos(a), sin(a)) * r * (0.55 + 0.45 * f32(i % 2)));
    }
    return sum * 0.1;
}
fn daylight(p: vec2<f32>, distance: f32, normal: vec2<f32>, ppp: f32, seam: f32) -> vec4<f32> {
    let t = frame.env.x * param(0u);
    let toward = normalize(vec2<f32>(param(3u), param(4u)) + vec2<f32>(0.0001, 0.0));
    let sun = vec3<f32>(param(5u), param(6u), param(7u));
    let rain = param(8u);
    let snow = param(9u);
    let half_size = max(frame.body.zw * 0.5, vec2<f32>(1.0));
    let local = (p - frame.body.xy) / ppp;
    let relative = (p - frame.body.xy - half_size) / half_size;
    let depth = max(-distance, 0.0) / ppp;
    let middle = min(half_size.x, half_size.y) / ppp;
    // 法线在中轴处会突变，宽光在到达中轴前收完。
    let inward = 1.0 - smoothstep(middle * 0.15, middle * 0.92, depth);
    let edge = exp(-depth / 6.0) * seam * inward;
    let open = smoothstep(0.0, 1.0, frame.shape.y);
    let base = mix(vec3<f32>(0.050, 0.060, 0.088), vec3<f32>(param(10u), param(11u), param(12u)), 0.09);
    let alpha = 1.0 - smoothstep(-0.65, 0.65, distance);
    let plate = param(1u) < 0.5;

    var color = base;
    if (plate) {
        let bent = day_blur(p - normal * edge * 15.0 * ppp, 7.0 * ppp);
        let bright = dot(bent, vec3<f32>(0.2126, 0.7152, 0.0722));
        color = mix(bent, base, clamp(0.70 + 0.14 * smoothstep(0.3, 1.0, bright) - edge * 0.16, 0.0, 1.0));
    }
    let lit = max(dot(normal, toward), 0.0);
    let back = max(-dot(normal, toward), 0.0);
    let along = dot(relative, toward) * 0.8;
    color += sun * seam * (lit * lit * exp(-depth / 1.5) * 0.95 + lit * exp(-depth / 15.0) * inward * 0.30
        + back * back * exp(-depth / 1.1) * 0.32 + 0.05 * exp(-depth));
    let glow = (along - 0.68 - 0.05 * sin(t * 0.35)) * 2.7;
    let sheen = (along + 0.12 + 0.05 * sin(t * 0.27)) * 9.0;
    color += sun * (0.13 * exp(-glow * glow) + 0.045 * exp(-sheen * sheen));

    if (rain > 0.0) {
        let drop = day_pick(day_pick(day_bead(local, 13.0, 1.0, t), day_bead(local + 5.0, 23.0, 4.0, t)),
            day_run(local, 37.0, half_size.y * 2.0 / ppp, t));
        let q = drop.xy;
        let cover = drop.z * rain * smoothstep(0.0, 3.0, depth);
        if (cover > 0.001) {
            let z = sqrt(max(1.0 - dot(q, q), 0.0));
            var lens = base;
            if (plate) { lens = mix(sample_backdrop(p - q * drop.w * 6.0 * ppp), base, 0.45); }
            let glint = pow(max(dot(normalize(vec3<f32>(q, z + 0.2)), normalize(vec3<f32>(toward, 0.9))), 0.0), 22.0);
            lens = (lens + sun * glint + 0.12 * smoothstep(0.2, 1.0, q.y)) * (0.62 + 0.38 * z);
            // 展开后给文字让路，水珠主要留在边缘。
            color = mix(color, lens, cover * mix(0.8, mix(0.24, 0.7, exp(-depth / 10.0)), open));
        }
    }
    if (snow > 0.0) {
        color = mix(color, vec3<f32>(0.86, 0.92, 1.0), snow * 0.20 * day_noise(local * 0.05 + t * 0.08) * exp(-depth / 26.0) * seam);
        for (var i = 0; i < 2; i += 1) {
            let f = f32(i);
            let s = 30.0 + f * 22.0;
            let q = local + vec2<f32>(sin(t * 0.5 + local.y * 0.02 + f) * 5.0, -t * (7.0 + f * 5.0));
            let h = day_hash3(floor(q / s) + f * 9.0);
            let r = 0.7 + f * 0.5 + 0.5 * h.z;
            color = mix(color, vec3<f32>(1.0), snow * 0.42 * fall(r, r * 0.3, length(fract(q / s) * s - s * (0.2 + 0.6 * h.xy))) * smoothstep(1.0, 4.0, depth));
        }
        // 看得见的那条边积一层雪。
        let ledge = smoothstep(0.35, 0.9, normal.y * param(13u));
        let height = 1.0 + 3.0 * day_noise(vec2<f32>(local.x * 0.06, 2.0)) + 1.0 * day_noise(vec2<f32>(local.x * 0.2, 5.0));
        color = mix(color, mix(vec3<f32>(0.97, 0.98, 1.0), vec3<f32>(0.70, 0.80, 0.93), clamp(depth / height, 0.0, 1.0)),
            snow * ledge * seam * fall(height + 0.7, height - 0.7, depth));
    }
    // 细微颗粒避免暗部渐变出现色带。
    color += (day_hash(p + fract(t)) - 0.5) * 0.010;
    color = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    let opacity = select(0.90, 1.0, plate) * alpha;
    return vec4<f32>(color * opacity, opacity);
}

fn material(i : MaterialIn) -> vec4<f32> {
    let p = i.px;
    let distance = body_sdf_exact(p);
    if (distance >= 0.65) {
        return vec4<f32>(0.0);
    }
    let ppp = max(frame.env.z, 0.01);
    let size = max(frame.body.zw, vec2<f32>(1.0));
    let short_side = min(size.x, size.y) / ppp;
    let local = p - frame.body.xy;
    let uv = local / size;
    let phase = frame.env.x * (6.2831853 / 7.0) * param(0u);
    let open = smoothstep(0.0, 1.0, frame.shape.y);

    // 展开时，紧贴屏幕的这一边是接缝，反光和背景折射向接缝逐渐消退。
    var bevel_strength = 1.0;
    if (frame.notch.z > 0.5 && open > 0.0) {
        let distances = vec4<f32>(local.y, local.x, size.x - local.x, size.y - local.y);
        let seam_distance = distances[frame.count.y];
        let fade_width = min(34.0, short_side * 0.22) * ppp;
        bevel_strength = mix(1.0, smoothstep(0.0, fade_width, seam_distance), open);
    }

    let step_x = vec2<f32>(1.0, 0.0);
    let step_y = vec2<f32>(0.0, 1.0);
    let gradient = vec2<f32>(
        body_sdf_exact(p + step_x) - body_sdf_exact(p - step_x),
        body_sdf_exact(p + step_y) - body_sdf_exact(p - step_y)
    );
    let normal = gradient / max(length(gradient), 0.001);

    if (param(2u) > 0.5) {
        return daylight(p, distance, normal, ppp, bevel_strength);
    }

    // 极简横竖条使用同一条沿长边滑动的反光。
    let axis = select(uv.y, uv.x, size.x >= size.y);
    let strip = 1.0 - smoothstep(5.0, 9.0, short_side);
    let offset = (axis - (0.5 + 0.34 * sin(phase))) / 0.17;
    let trail = (0.10 + 0.70 * exp(-offset * offset))
        * smoothstep(0.0, 0.12, axis) * (1.0 - smoothstep(0.88, 1.0, axis));
    let stripe_light = mix(LENS_PEARL, LENS_ICE, axis) * trail;
    var light = stripe_light;
    if (strip < 1.0) {
        let reflection = studio_reflections(uv, size, phase, open, distance, normal)
            * (mix(1.0, 0.88, open) * bevel_strength);
        light = mix(reflection / (vec3<f32>(1.0) - LENS_BASE), stripe_light, strip);
    }
    light = clamp(light, vec3<f32>(0.0), vec3<f32>(1.0));
    let alpha = 1.0 - smoothstep(-0.65, 0.65, distance);
    if (param(1u) > 0.5) {
        // 等首张干净底片时先画透明反光，宿主仍提供半透明底色。
        return vec4<f32>(light * alpha, max(light.r, max(light.g, light.b)) * alpha);
    }

    // 折射位移在轮廓处归零，着色仍覆盖完整岛体。
    let refraction_width = min(18.0, short_side * 0.27) * ppp;
    let refraction = mix(1.0, smoothstep(0.0, refraction_width, -distance), open);
    let band = clamp(short_side * 0.40, 5.0, 34.0);
    let bevel = pow(clamp(1.0 + distance / (band * ppp), 0.0, 1.0), 1.65);
    let bend = band * 0.46 * ppp;
    let centered = uv - vec2<f32>(0.5);
    let magnify = 0.14 - 0.06 * min(dot(centered, centered) * 2.0, 1.0);
    let displacement = centered * size * magnify + normal * (bevel * bend * bevel_strength);
    let desktop = sample_backdrop(p - displacement * refraction);
    let brightness = dot(desktop, vec3<f32>(0.2126, 0.7152, 0.0722));
    let transmission = 0.60 - 0.24 * smoothstep(0.28, 1.0, brightness);
    let base = mix(LENS_BASE, desktop, transmission);
    let color = base + light * (vec3<f32>(1.0) - base);
    return vec4<f32>(color * alpha, alpha);
}
